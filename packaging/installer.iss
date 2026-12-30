; =============================================================================
; gcalendar - InnoSetup 6 installer script
;
; Builds the Windows installer from the staged release folder produced by
; scripts\package.ps1 (or scripts\build-installer.ps1, which stages for you):
;
;     release\gcalendar-0.1.0-win-x64\
;         gcalendar.exe
;         README.md
;         LICENSE
;
; Build steps (from the repo root, with InnoSetup 6 installed):
;
;   1. Build the release package if you do not have one yet:
;          powershell -ExecutionPolicy Bypass -File scripts\package.ps1
;
;   2. Compile the installer, passing the staged folder via /DStagedir:
;          ISCC /DStagedir=release\gcalendar-0.1.0-win-x64 packaging\installer.iss
;
;      (ISCC.exe is on PATH with a default InnoSetup install; otherwise call
;      the full path, e.g. "C:\Program Files (x86)\Inno Setup 6\ISCC.exe".)
;
;   3. The installer is written to:
;          release\gcalendar-0.1.0-win-x64-setup.exe
;
;    scripts\build-installer.ps1 automates steps 2 and 3.
; =============================================================================

#define AppName "gcalendar"
#ifndef AppVersion
  #define AppVersion "0.50.4"
#endif
#define AppPublisher "gcalendar"
#define UninstallDisplayIcon "{app}\gcalendar.exe"

; Path to the staged release folder (gcalendar.exe + README.md + LICENSE).
; Override at compile time:  ISCC /DStagedir=<path-to>\gcalendar-0.1.0-win-x64 ...
; Fallback: assume the script is run from the repo root (ISCC /DStagedir=... is
; recommended, so the fallback only matters for quick manual runs).
#ifndef Stagedir
  #define Stagedir "release\gcalendar-0.1.0-win-x64"
#endif

[Setup]
; NOTE: AppId is fixed so upgrades and the uninstaller keep working across
; versions. Never change it once a release ships.
AppId={{AF9F846F-059E-4CE6-89E3-7E42F08CEC68}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/shevchukdp/gcalendar
AppSupportURL=https://github.com/shevchukdp/gcalendar/issues
AppComments=gcalendar - local-first calendar
VersionInfoVersion={#AppVersion}.0
VersionInfoCompany={#AppPublisher}
VersionInfoProductName={#AppName}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; Unattended-friendly for CI; users can still change the group.
OutputBaseFilename={#AppName}-{#AppVersion}-win-x64-setup
SetupIconFile={#Stagedir}\gcalendar.exe
UninstallDisplayIcon={#UninstallDisplayIcon}
UninstallDisplayName={#AppName}
ArchitecturesInstallIn64BitMode=x64compatible
ArchitecturesAllowed=x64compatible
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
; The staged exe is the app itself; there are no other files to install, so
; no code signing is configured here yet.
PrivilegesRequiredOverridesAllowed=dialog

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
; The staged files, kept in the root of the install folder.
Source: "{#Stagedir}\gcalendar.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stagedir}\deskband11lib.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#Stagedir}\README.md";    DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stagedir}\LICENSE";      DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}";              Filename: "{app}\gcalendar.exe"
Name: "{group}\Uninstall {#AppName}";    Filename: "{uninstallexe}"
Name: "{autodesktop}\{#AppName}";        Filename: "{app}\gcalendar.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\gcalendar.exe"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
