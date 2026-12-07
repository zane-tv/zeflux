; Zeflux Zero-Setup All-in-One Windows Installer (Inno Setup 6)
; Compiled by scripts/package-windows.ps1 via ISCC.exe

#ifndef MyAppVersion
  #define MyAppVersion "0.3.0"
#endif
#ifndef StageDir
  #define StageDir "..\dist\win-stage"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "Zeflux-" + MyAppVersion + "-windows-x86_64"
#endif
#ifndef RepoRoot
  #define RepoRoot ".."
#endif

[Setup]
AppId={{8C9E5A3D-4F21-4B7A-9E6F-2B3C8D1A7E40}
AppName=Zeflux
AppVersion={#MyAppVersion}
AppVerName=Zeflux {#MyAppVersion}
AppPublisher=Zeflux Contributors
AppPublisherURL=https://github.com/zane-tv/zeflux
AppSupportURL=https://github.com/zane-tv/zeflux/issues
AppUpdatesURL=https://github.com/zane-tv/zeflux/releases
DefaultDirName={autopf}\Zeflux
DefaultGroupName=Zeflux
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#RepoRoot}\LICENSE
SetupIconFile={#RepoRoot}\assets\brand\zeflux.ico
UninstallDisplayIcon={app}\Zeflux.exe
UninstallDisplayName=Zeflux
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\Zeflux.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\bin\*"; DestDir: "{app}\bin"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\assets\brand\zeflux.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Zeflux"; Filename: "{app}\Zeflux.exe"; IconFilename: "{app}\zeflux.ico"; Comment: "Zeflux — Native YouTube & Music Studio"
Name: "{autodesktop}\Zeflux"; Filename: "{app}\Zeflux.exe"; IconFilename: "{app}\zeflux.ico"; Tasks: desktopicon; Comment: "Zeflux — Native YouTube & Music Studio"

[Run]
Filename: "{app}\Zeflux.exe"; Description: "{cm:LaunchProgram,Zeflux}"; Flags: nowait postinstall skipifsilent
