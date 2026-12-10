#define AppName "Intel GPU Overlay"
#define AppVersion "0.1.0"
#define AppPublisher "Rezanur"
#define AppExeName "arc-overlay.exe"
#define BuildRoot AddBackslash(SourcePath) + "..\dist\single-install"
#define OutputRoot AddBackslash(SourcePath) + "..\dist\setup"

[Setup]
AppId={{8EACF95A-3C61-43B0-A778-6D31A39FE5DB}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL=https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay
AppSupportURL=https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay/issues
AppUpdatesURL=https://github.com/Rnrezanur/Intel-Arc-GPU-Overlay/releases
DefaultDirName={localappdata}\Programs\Intel GPU Overlay
DefaultGroupName=Intel GPU Overlay
DisableProgramGroupPage=yes
LicenseFile={#SourcePath}\..\LICENSE
OutputDir={#OutputRoot}
OutputBaseFilename=Intel-GPU-Overlay-Setup-v{#AppVersion}-windows-x64
UninstallDisplayIcon={app}\arc-overlay.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
WizardStyle=modern
Compression=lzma2/ultra64
SolidCompression=yes
CloseApplications=yes
RestartApplications=no
Uninstallable=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked
Name: "startup"; Description: "Start Intel GPU Overlay automatically when I sign in to Windows"; GroupDescription: "Startup options:"

[Files]
Source: "{#BuildRoot}\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildRoot}\arc-overlay.ini"; DestDir: "{app}"; Flags: onlyifdoesntexist
Source: "{#BuildRoot}\NOTICE-PawnIO.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildRoot}\NOTICE-PresentMon.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Intel GPU Overlay"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\Intel GPU Overlay"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"; ValueType: string; ValueName: "{app}\{#AppExeName}"; ValueData: "~ RUNASADMIN"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Intel GPU Overlay"; ValueData: """{app}\{#AppExeName}"""; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch Intel GPU Overlay"; WorkingDir: "{app}"; Flags: postinstall skipifsilent shellexec
