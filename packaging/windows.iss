; iscc /DVersion=x /DSource=folder /DOutput=folder packaging\windows.iss
[Setup]
AppId={{7C1E7C2A-9C1B-4E55-A4B0-7B7B0E9C9A11}
AppName=YamAarCut
AppVersion={#Version}
AppPublisher=rktmg
DefaultDirName={autopf}\YamAarCut
DefaultGroupName=YamAarCut
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#Source}\LICENSE.txt
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\yamaarcut.exe
OutputDir={#Output}
OutputBaseFilename=YamAarCut-{#Version}-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Icons]
Name: "{group}\YamAarCut"; Filename: "{app}\yamaarcut.exe"
Name: "{autodesktop}\YamAarCut"; Filename: "{app}\yamaarcut.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.yacut"; ValueType: string; ValueData: "YamAarCut.Project"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\YamAarCut.Project"; ValueType: string; ValueData: "YamAarCut Project"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\YamAarCut.Project\shell\open\command"; ValueType: string; ValueData: """{app}\yamaarcut.exe"" ""%1"""

[Run]
Filename: "{app}\yamaarcut.exe"; Description: "{cm:LaunchProgram,YamAarCut}"; Flags: nowait postinstall skipifsilent
