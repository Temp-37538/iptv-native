; Installateur Windows : un seul exe, sans droits d'administrateur.
; Les donnees de l'appli sont dans {localappdata}\iptv-native : ni la mise a
; jour ni la desinstallation n'y touchent.
; Usage : ISCC /DVersion=0.1.25 iptv.iss, apres avoir rempli ..\out

[Setup]
; Ne jamais changer AppId : c'est lui qui fait d'une nouvelle version une mise a jour.
AppId=fr.temp37538.iptv-native
AppName=IPTV
AppVersion={#Version}
AppPublisher=Temp-37538
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\IPTV
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\crates\iptv-app\assets\iptv.ico
UninstallDisplayIcon={app}\iptv-native.exe
WizardStyle=modern
SolidCompression=yes
OutputDir=..\installateur-pret
OutputBaseFilename=IPTV-Setup-{#Version}

[Tasks]
Name: desktopicon; Description: "{cm:CreateDesktopIcon}"

[Files]
Source: "..\out\iptv-native.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\out\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\IPTV"; Filename: "{app}\iptv-native.exe"
Name: "{autodesktop}\IPTV"; Filename: "{app}\iptv-native.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\iptv-native.exe"; Description: "{cm:LaunchProgram,IPTV}"; Flags: nowait postinstall skipifsilent
