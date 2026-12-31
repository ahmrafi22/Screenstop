; Screenstop Rust for Windows — Inno Setup script
;
; Per-user install. Does not replace the C# Screenstop in
; %LOCALAPPDATA%\Programs\Screenstop. Settings stay in %APPDATA%\Screenstop-rs
; and are left alone on uninstall.

#define MyAppName "Screenstop"
#define MyAppVersion "0.3.0"
#define MyAppPublisher "Screenstop"
#define MyAppExeName "Screenstop.exe"

[Setup]
AppId={{A4C8E1B2-7D35-4F19-9A60-6E2B8C4D1F70}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Programs\Screenstop Rust
DefaultGroupName=Screenstop Rust
DisableProgramGroupPage=yes
OutputDir=Output
OutputBaseFilename=Screenstop-Rust-Setup-{#MyAppVersion}
SetupIconFile=..\crates\app\assets\screenstop.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName=Screenstop (Rust)
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "dist\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[Code]
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RegDeleteValue(HKEY_CURRENT_USER,
      'Software\Microsoft\Windows\CurrentVersion\Run', 'Screenstop Rust');
  end;
end;
