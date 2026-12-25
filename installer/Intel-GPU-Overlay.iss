#define AppName "Intel GPU Overlay"
#define AppVersion "0.3.1"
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
DefaultDirName={autopf}\Intel GPU Overlay
UsePreviousAppDir=no
DefaultGroupName=Intel GPU Overlay
DisableProgramGroupPage=yes
LicenseFile={#SourcePath}\..\LICENSE
OutputDir={#OutputRoot}
OutputBaseFilename=Intel-GPU-Overlay-Setup-v{#AppVersion}-windows-x64
UninstallDisplayIcon={app}\arc-overlay.exe
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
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
Name: "pawnio"; Description: "Install PawnIO CPU temperature sensor driver (recommended for desktop CPUs)"; GroupDescription: "Optional sensors:"

[Files]
Source: "{#BuildRoot}\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildRoot}\arc-overlay.ini"; DestDir: "{app}"; Flags: onlyifdoesntexist
Source: "{#BuildRoot}\NOTICE-PawnIO.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\Register-StartupTask.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourcePath}\..\third_party\PawnIO\PawnIO_setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall; Tasks: pawnio; Check: not PawnIOInstalled

[Icons]
Name: "{autoprograms}\Intel GPU Overlay"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\Intel GPU Overlay"; Filename: "{app}\{#AppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers"; ValueType: string; ValueName: "{app}\{#AppExeName}"; ValueData: "~ RUNASADMIN"; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Intel GPU Overlay"; Flags: deletevalue

[Run]
Filename: "{tmp}\PawnIO_setup.exe"; Parameters: "-install -silent"; StatusMsg: "Installing PawnIO CPU temperature sensor driver..."; Flags: runhidden waituntilterminated; Tasks: pawnio; Check: not PawnIOInstalled
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\Register-StartupTask.ps1"""; WorkingDir: "{app}"; StatusMsg: "Configuring automatic startup..."; Flags: runhidden waituntilterminated; Tasks: startup
Filename: "{app}\{#AppExeName}"; Description: "Launch Intel GPU Overlay"; WorkingDir: "{app}"; Flags: postinstall skipifsilent shellexec

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""Intel GPU Overlay"" /F"; Flags: runhidden; RunOnceId: "RemoveIntelGpuOverlayStartupTask"

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\Intel GPU Overlay\Fonts"

[Code]
function PawnIOInstalled: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\PawnIO\PawnIOLib.dll'))
    or FileExists(ExpandConstant('{commonpf32}\PawnIO\PawnIOLib.dll'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  OldDir, OldIni, NewIni, OldUninstaller: String;
  ResultCode: Integer;
begin
  Result := '';
  OldDir := ExpandConstant('{localappdata}\Programs\Intel GPU Overlay');
  OldIni := OldDir + '\arc-overlay.ini';
  NewIni := ExpandConstant('{app}\arc-overlay.ini');
  if FileExists(OldIni) and not FileExists(NewIni) then begin
    if not ForceDirectories(ExpandConstant('{app}')) or not CopyFile(OldIni, NewIni, False) then begin
      Result := 'Could not preserve the existing overlay settings.';
      exit;
    end;
  end;
  OldUninstaller := OldDir + '\unins000.exe';
  if FileExists(OldUninstaller) then begin
    if not Exec(OldUninstaller, '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
      Result := 'Could not remove the previous per-user installation. Close the overlay and try setup again.';
  end;
end;
