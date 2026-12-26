; The Windows installer, built with Inno Setup by .github/workflows/release.yml:
;   ISCC.exe /DVersion=0.1.0 desktop\installer\some.iss
; It needs a release build and libmpv in target\release (scripts\get-libmpv.ps1).

#ifndef Version
  #error Pass the version with /DVersion=
#endif

[Setup]
; Windows knows the installed app by this. It must never change.
AppId={{8E0B6B52-6C0F-4C3B-9E0D-5B1E6C7A2F94}
AppName=Some
AppVersion={#Version}
AppVerName=Some {#Version}
AppPublisher=opensome
AppPublisherURL=https://github.com/opensome/some
AppSupportURL=https://github.com/opensome/some/issues
AppUpdatesURL=https://github.com/opensome/some/releases
VersionInfoVersion={#Version}
; For the current user only, so it asks for no administrator
PrivilegesRequired=lowest
DefaultDirName={autopf}\Some
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
SourceDir=..
OutputDir=target\installer
OutputBaseFilename=Some-v{#Version}-x64-setup
SetupIconFile=assets\icon.ico
UninstallDisplayIcon={app}\some.exe
UninstallDisplayName=Some
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
; The Explorer reads them anew then.
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "target\release\some.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\release\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "target\release\vulkan-1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "installer\libmpv.txt"; DestDir: "{app}"; Flags: ignoreversion

; What the app plays, as in src\local.rs, where a test compares both.
#define Songs "aac ac3 aif aiff ape flac m4a m4b mka mp3 mpc oga ogg opus spx wav wma wv"
#define Videos "3gp avi flv m2ts m4v mkv mov mp4 mpeg mpg mts ogv ts vob webm wmv"

[Registry]
; It offers the app under "Open with" and in Windows' settings, and leaves what files are opened with as it
; is. The types have no name of their own, so the Explorer goes on saying "MP3 File".
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Some"; ValueData: "Software\Some\Capabilities"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Some"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Some\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Some"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Some\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Simple, Opinionated Media Experience"

#define Type
#define Left
#define Ending

#sub RegisterEnding
  #expr Ending = Copy(Left, 1, Pos(" ", Left) - 1)
  #expr Left = Copy(Left, Pos(" ", Left) + 1)
Root: HKA; Subkey: "Software\Classes\.{#Ending}"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\.{#Ending}\OpenWithProgids"; ValueType: string; ValueName: "{#Type}"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Some\Capabilities\FileAssociations"; ValueType: string; ValueName: ".{#Ending}"; ValueData: "{#Type}"
#endsub

#sub RegisterType
Root: HKA; Subkey: "Software\Classes\{#Type}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#Type}\DefaultIcon"; ValueType: string; ValueData: "{app}\some.exe,0"
; More than 15 files can be opened at once.
Root: HKA; Subkey: "Software\Classes\{#Type}\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Player"
Root: HKA; Subkey: "Software\Classes\{#Type}\shell\open\command"; ValueType: string; ValueData: """{app}\some.exe"" ""%1"""
  #for {0; Left != ""; 0} RegisterEnding
#endsub

#expr Type = "Some.Song", Left = Songs + " "
#expr RegisterType
#expr Type = "Some.Video", Left = Videos + " "
#expr RegisterType

[Icons]
Name: "{autoprograms}\Some"; Filename: "{app}\some.exe"
Name: "{autodesktop}\Some"; Filename: "{app}\some.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\some.exe"; Description: "{cm:LaunchProgram,Some}"; Flags: nowait postinstall skipifsilent
