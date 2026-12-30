<#
.SYNOPSIS
    Build the gcalendar InnoSetup installer from a staged release folder.

.DESCRIPTION
    Takes the staged release folder produced by scripts\package.ps1
    (release\gcalendar-<version>-win-x64\ containing the Tauri GUI shell
    gcalendar.exe + README.md + LICENSE, plus deskband11lib.dll when present),
    passes it to ISCC via /DStagedir and compiles packaging\installer.iss into
    release\gcalendar-<version>-win-x64-setup.exe. The release exe itself is
    never built or re-staged here - run package.ps1 (or an equivalent build)
    first.

    Compatible with Windows PowerShell 5.1 and PowerShell 7 (pwsh): no `&&`
    operators, no pwsh-only encoding names.

.PARAMETER Stagedir
    Staged release folder (the one package.ps1 creates). Defaults to
    <OutDir>\gcalendar-<version>-win-x64 where <version> is resolved the same
    way package.ps1 does (the -Version override or the root Cargo.toml).

.PARAMETER Version
    Override the version detected from Cargo.toml. Only affects the default
    staged folder name and the setup.exe name.

.PARAMETER OutDir
    Output directory for the setup.exe. Defaults to 'release' (relative paths
    resolve against the repo root; absolute paths are used as given).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\package.ps1 -SkipBuild
    powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -Stagedir C:\build\staged
#>
[CmdletBinding()]
param(
    [string]$Stagedir,
    [string]$Version,
    [string]$OutDir = 'release'
)

$ErrorActionPreference = 'Stop'

# Repo root = parent of the scripts directory.
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

function Get-CrateVersion {
    <#
    Resolve the version of the root package from a Cargo.toml:
      * scans the [package] section explicitly - section order and blank lines
        do not matter, full-line comments are skipped;
      * tolerates inline comments and single- or double-quoted values;
      * honours `version.workspace = true` by falling back to
        [workspace.package];
      * fails loudly if [package] and [workspace.package] declare conflicting
        versions, which would make the packaged version ambiguous.
    Returns a hashtable with .Version and .Source.
    #>
    param([Parameter(Mandatory = $true)][string]$Path)

    $section = $null
    $packageVersion = $null
    $packageInherits = $false
    $workspaceVersion = $null

    foreach ($rawLine in (Get-Content -LiteralPath $Path)) {
        $line = $rawLine.Trim()
        if ($line.Length -eq 0 -or $line.StartsWith('#')) { continue }

        if ($line.StartsWith('[')) {
            if ($line -match '^\[([^\]]+)\]') { $section = $Matches[1].Trim() }
            else { $section = $null }
            continue
        }

        if ($section -eq 'package') {
            if     ($line -match '^version\s*=\s*"([^"]+)"') { $packageVersion = $Matches[1] }
            elseif ($line -match "^version\s*=\s*'([^']+)'") { $packageVersion = $Matches[1] }
            elseif ($line -match '^version\.workspace\s*=\s*true\b') { $packageInherits = $true }
        }
        elseif ($section -eq 'workspace.package') {
            if     ($line -match '^version\s*=\s*"([^"]+)"') { $workspaceVersion = $Matches[1] }
            elseif ($line -match "^version\s*=\s*'([^']+)'") { $workspaceVersion = $Matches[1] }
        }
    }

    if ($packageInherits -or -not $packageVersion) {
        if (-not $workspaceVersion) {
            if ($packageInherits) {
                throw "Cargo.toml: [package] sets version.workspace = true, but [workspace.package] declares no version."
            }
            throw "Cargo.toml: could not find a version in the [package] section."
        }
        return @{ Version = $workspaceVersion; Source = '[workspace.package] (inherited)' }
    }

    if ($workspaceVersion -and ($workspaceVersion -ne $packageVersion)) {
        throw ("Cargo.toml version mismatch: [package] version = `"$packageVersion`" " +
               "but [workspace.package] version = `"$workspaceVersion`". " +
               "Align both before packaging.")
    }

    return @{ Version = $packageVersion; Source = '[package] in Cargo.toml' }
}

# --- Version -------------------------------------------------------------------
# The version is only needed to derive default paths (staged folder name,
# setup.exe name); it must match what package.ps1 used when staging.
if (-not [string]::IsNullOrWhiteSpace($Version)) {
    $resolvedVersion = $Version.Trim()
    $versionSource = '-Version override'
    if ($resolvedVersion -notmatch '^\d+\.\d+\.\d+') {
        Write-Warning "-Version '$resolvedVersion' does not look like 'MAJOR.MINOR.PATCH'; using it as given."
    }
}
else {
    $cargoToml = Join-Path $root 'Cargo.toml'
    if (-not (Test-Path -LiteralPath $cargoToml)) {
        throw "Cargo.toml not found: $cargoToml"
    }
    $info = Get-CrateVersion -Path $cargoToml
    $resolvedVersion = $info.Version
    $versionSource = $info.Source
}
Write-Host ("==> Version: $resolvedVersion (from $versionSource)")

# --- Output directory ------------------------------------------------------------
if ([string]::IsNullOrWhiteSpace($OutDir)) { $OutDir = 'release' }
if ([System.IO.Path]::IsPathRooted($OutDir)) { $dist = $OutDir }
else { $dist = Join-Path $root $OutDir }

# --- Staged folder -----------------------------------------------------------------
if ([string]::IsNullOrWhiteSpace($Stagedir)) {
    $staged = Join-Path $dist ('gcalendar-' + $resolvedVersion + '-win-x64')
}
elseif ([System.IO.Path]::IsPathRooted($Stagedir)) {
    $staged = $Stagedir
}
else {
    $staged = Join-Path $root $Stagedir
}
$staged = (Resolve-Path -LiteralPath $staged).Path  # fails if the folder does not exist

$stagedNames = @(Get-ChildItem -LiteralPath $staged -File | ForEach-Object { $_.Name })
foreach ($required in @('gcalendar.exe', 'README.md', 'LICENSE')) {
    if ($stagedNames -notcontains $required) {
        throw ("Staged folder is missing '$required': $staged - " +
               "run scripts\package.ps1 first (it stages gcalendar.exe + README.md + LICENSE).")
    }
}
if ($stagedNames -notcontains 'deskband11lib.dll') {
    Write-Warning 'deskband11lib.dll missing from staged folder; installer will continue without it.'
}
Write-Host ("==> Staged folder: $staged")

# --- ISCC --------------------------------------------------------------------------
$iscc = Get-Command ISCC.exe -ErrorAction SilentlyContinue
if (-not $iscc) {
    throw ('ISCC.exe (InnoSetup 6) not found on PATH. Install InnoSetup 6 ' +
           '(https://jrsoftware.org/isdl.php, "Inno Setup 6") and make sure ' +
           '"compiler:ISCC.exe" is on PATH, e.g.: ' +
           '$env:Path += ";C:\Program Files (x86)\Inno Setup 6".')
}
Write-Host ("==> ISCC: " + $iscc.Source)

$iss = Join-Path $root 'packaging\installer.iss'
if (-not (Test-Path -LiteralPath $iss)) {
    throw "Installer script not found: $iss"
}

# --- Compile ------------------------------------------------------------------------
$setupExe = Join-Path $dist ('gcalendar-' + $resolvedVersion + '-win-x64-setup.exe')
if (Test-Path -LiteralPath $setupExe) {
    Remove-Item -LiteralPath $setupExe -Force
}
New-Item -ItemType Directory -Path $dist -Force | Out-Null

Write-Host '==> ISCC /DStagedir=... /DAppVersion=... packaging\installer.iss'
Push-Location $root
try {
    & $iscc.Source ("/DStagedir=$staged") ("/DAppVersion=$resolvedVersion") $iss
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC failed with exit code $LASTEXITCODE"
    }
}
finally {
    Pop-Location
}

if (-not (Test-Path -LiteralPath $setupExe)) {
    throw "Setup exe was not created: $setupExe (check the ISCC output above)"
}
$setupItem = Get-Item -LiteralPath $setupExe
if ($setupItem.Length -eq 0) {
    throw "Setup exe is 0 bytes: $setupExe"
}

# --- Report -------------------------------------------------------------------------
Write-Host ''
$setupSizeMb = [math]::Round($setupItem.Length / 1MB, 2)
Write-Host ("==> Setup exe: " + $setupItem.FullName + "  (" + $setupSizeMb + " MB)")
