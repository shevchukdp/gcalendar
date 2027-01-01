<#
.SYNOPSIS
    Stage and zip the gcalendar Windows x64 release package.

.DESCRIPTION
    Builds the Tauri GUI shell release binary (unless -SkipBuild is given),
    reads the package version from the root Cargo.toml, stages
    <OutDir>\gcalendar-<version>-win-x64\ (gcalendar.exe + deskband11lib.dll
    when built + README.md + LICENSE), compresses it to
    <OutDir>\gcalendar-<version>-win-x64.zip and writes
    <OutDir>\SHA256SUMS.txt (SHA-256 of the zip only) for release verification.

    Compatible with Windows PowerShell 5.1 and PowerShell 7 (pwsh): no `&&`
    operators, no pwsh-only encoding names, and checksum files are written via
    .NET so the output bytes are identical on both shells.

.PARAMETER SkipBuild
    Do not run `npm run build` + `cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol`;
    package the existing src-tauri\target\release\gcalendar.exe as-is. The
    build is run at most once per invocation and never combined with a
    pre-build (callers that build first must pass this switch).

.PARAMETER Version
    Override the version detected from Cargo.toml (e.g. when repackaging an
    older commit). The staging folder and zip names use this value.

.PARAMETER OutDir
    Output directory for the staged folder, the zip and SHA256SUMS.txt.
    Defaults to 'release' (relative paths resolve against the repo root;
    absolute paths are used as given).

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\package.ps1 -SkipBuild

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File scripts\package.ps1 -Version 0.2.0 -OutDir C:\dist
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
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

# --- Build -------------------------------------------------------------------
# Runs at most once: entirely skipped when -SkipBuild is set, so a workflow
# that builds first and then calls this script with -SkipBuild never builds
# twice.
if (-not $SkipBuild) {
    Write-Host '==> npm run build'
    Push-Location $root
    try {
        npm run build
        if ($LASTEXITCODE -ne 0) {
            throw "npm run build failed with exit code $LASTEXITCODE"
        }
        Write-Host '==> cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol'
        cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol failed with exit code $LASTEXITCODE"
        }
    }
    finally {
        Pop-Location
    }
}
else {
    Write-Host '==> Skipping build (-SkipBuild)'
}

# --- Version -----------------------------------------------------------------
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

# Cross-check against Cargo.lock (warning only - the lock file may legitimately
# lag a version bump until the next cargo run rewrites it).
$lockFile = Join-Path $root 'Cargo.lock'
if (Test-Path -LiteralPath $lockFile) {
    $lockVersion = $null
    $seenGcalendar = $false
    foreach ($rawLine in (Get-Content -LiteralPath $lockFile)) {
        $line = $rawLine.Trim()
        if ($line -eq '[[package]]') { $seenGcalendar = $false; continue }
        if (-not $seenGcalendar -and $line -match '^name\s*=\s*"gcalendar"$') { $seenGcalendar = $true; continue }
        if ($seenGcalendar -and $line -match '^version\s*=\s*"([^"]+)"') { $lockVersion = $Matches[1]; break }
    }
    if ($lockVersion -and ($lockVersion -ne $resolvedVersion)) {
        Write-Warning ("Cargo.lock lists gcalendar $lockVersion but packaging $resolvedVersion. Run 'cargo build' to refresh Cargo.lock.")
    }
}

# --- Locate the exe ------------------------------------------------------------
$exe = Join-Path $root 'src-tauri\target\release\gcalendar.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    throw "Tauri GUI shell exe not found: $exe - run this script without -SkipBuild (or build src-tauri/Cargo.toml --release) first."
}
if ((Get-Item -LiteralPath $exe).Length -eq 0) {
    throw "Release exe is 0 bytes: $exe"
}

# --- Output directory ------------------------------------------------------------
# (The `dist/` folder belongs to the Vite build of the frontend mirror, which
# empties it on every `npm run build`, so the packaged zip lives in `release/`
# by default; that directory is git-ignored.)
if ([string]::IsNullOrWhiteSpace($OutDir)) { $OutDir = 'release' }
if ([System.IO.Path]::IsPathRooted($OutDir)) { $dist = $OutDir }
else { $dist = Join-Path $root $OutDir }

$stage = Join-Path $dist ('gcalendar-' + $resolvedVersion + '-win-x64')

if (Test-Path -LiteralPath $stage) {
    Remove-Item -LiteralPath $stage -Recurse -Force
}
New-Item -ItemType Directory -Path $dist -Force | Out-Null
New-Item -ItemType Directory -Path $stage -Force | Out-Null

# --- Stage the payload ----------------------------------------------------------
$payload = @(
    @{ Source = $exe;                          Name = 'gcalendar.exe' },
    @{ Source = (Join-Path $root 'README.md'); Name = 'README.md' },
    @{ Source = (Join-Path $root 'LICENSE');   Name = 'LICENSE' }
)
# The deskband11lib runtime DLL is produced by the Windows shell build; keep
# it next to the exe when present (skip gracefully on non-Windows dry runs).
$dllCandidates = @(
    (Join-Path $root 'src-tauri\resources\deskband11lib.dll'),
    (Join-Path $root 'src-tauri\target\release\deskband11lib.dll')
)
$dllSource = $null
foreach ($candidate in $dllCandidates) {
    if (Test-Path -LiteralPath $candidate) { $dllSource = $candidate; break }
}
if ($dllSource) {
    $payload += @{ Source = $dllSource; Name = 'deskband11lib.dll' }
}
else {
    Write-Warning 'deskband11lib.dll not found; packaging without the deskband runtime DLL.'
}
foreach ($file in $payload) {
    if (-not (Test-Path -LiteralPath $file.Source)) {
        throw "Cannot stage: required file not found: $($file.Source)"
    }
    Copy-Item -LiteralPath $file.Source -Destination (Join-Path $stage $file.Name) -Force
}

# Fail loudly if anything did not make it into the staging folder.
$expectedNames = @($payload | ForEach-Object { $_.Name })
$stagedNames = @(Get-ChildItem -LiteralPath $stage -File | ForEach-Object { $_.Name })
$missing = @($expectedNames | Where-Object { $stagedNames -notcontains $_ })
if ($missing.Count -gt 0) {
    throw "Staging folder is incomplete - missing: $($missing -join ', ') ($stage)"
}

# --- Zip --------------------------------------------------------------------------
$zip = $stage + '.zip'
if (Test-Path -LiteralPath $zip) {
    Remove-Item -LiteralPath $zip -Force
}
Compress-Archive -Path $stage -DestinationPath $zip -Force
if (-not (Test-Path -LiteralPath $zip)) {
    throw "Zip was not created: $zip"
}
$zipItem = Get-Item -LiteralPath $zip
if ($zipItem.Length -eq 0) {
    throw "Zip is empty (0 bytes): $zip"
}

# --- Checksums (next to the zip only, sha256sum-compatible format) -----------------
$sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
$sumsPath = Join-Path $dist 'SHA256SUMS.txt'
# [System.IO.File]::WriteAllText uses UTF-8 without BOM on both .NET Framework
# (PS 5.1) and .NET (PS 7), avoiding the 5.1/7 `-Encoding utf8` discrepancy.
[System.IO.File]::WriteAllText($sumsPath, ($sha + '  ' + $zipItem.Name + [Environment]::NewLine))

# --- Report -------------------------------------------------------------------------
Write-Host ''
Write-Host ("==> Staged content ($stage):")
foreach ($f in (Get-ChildItem -LiteralPath $stage -Recurse -File | Sort-Object Name)) {
    Write-Host ('    {0,-16} {1,12:N0} bytes' -f $f.Name, $f.Length)
}
$zipSizeMb = [math]::Round($zipItem.Length / 1MB, 2)
Write-Host ''
Write-Host ("==> Zip:       " + $zipItem.FullName + "  (" + $zipSizeMb + " MB)")
Write-Host ("==> SHA-256:   " + $sha)
Write-Host ("==> Checksums: " + $sumsPath)
