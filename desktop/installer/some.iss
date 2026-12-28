; The Windows installer, built with Inno Setup by .github/workflows/release.yml:
;   ISCC.exe /DVersion=0.1.0 desktop\installer\some.iss
; It needs a release build of both programs and libmpv in target\release (scripts\get-libmpv.ps1).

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
; What the app downloads without a window has none to close. It is ended, and goes on with that when it is
; opened. src\background.rs starts none for as long as this is there.
CloseApplications=force
SetupMutex=SomeSetup
; The Explorer reads them anew then.
ChangesAssociations=yes
; So does a terminal that is opened after it.
ChangesEnvironment=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "target\release\some.exe"; DestDir: "{app}"; Flags: ignoreversion
; The one for the terminal has a folder of its own, so that only it is found there.
Source: "target\release\some-cli.exe"; DestDir: "{app}\bin"; DestName: "some.exe"; Flags: ignoreversion
Source: "target\release\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "target\release\vulkan-1.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "installer\libmpv.txt"; DestDir: "{app}"; Flags: ignoreversion
; The browser loads it from here, and anew when it starts after an update.
Source: "..\browser-extension\*"; Excludes: "\tests,\package.json,\CHANGELOG.md"; DestDir: "{app}\extension"; Flags: ignoreversion recursesubdirs createallsubdirs

; What the app plays, as in src\files.rs, where a test compares both.
#define Songs "aac ac3 aif aiff ape flac m4a m4b mka mp3 mpc oga ogg opus spx wav wma wv"
#define Videos "3gp avi flv m2ts m4v mkv mov mp4 mpeg mpg mts ogv ts vob webm wmv"

[Registry]
; It offers the app under "Open with" and in Windows' settings, and leaves what files are opened with as it
; is. The types have no name of their own, so the Explorer goes on saying "MP3 File".
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Some"; ValueData: "Software\Some\Capabilities"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Some"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Some\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Some"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Some\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Simple, Opinionated Media Experience"

; The app writes these when its downloader is opened, for the browsers' extension to find it: src\browser.rs.
Root: HKCU; Subkey: "Software\Google\Chrome\NativeMessagingHosts\dev.some.downloader"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Edge\NativeMessagingHosts\dev.some.downloader"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Chromium\NativeMessagingHosts\dev.some.downloader"; Flags: dontcreatekey uninsdeletekey

; And these for its notifications: src\notices.rs.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\opensome.Some"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\opensome-some"; Flags: dontcreatekey uninsdeletekey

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

[UninstallDelete]
Type: files; Name: "{localappdata}\Some\dev.some.downloader.json"
Type: files; Name: "{localappdata}\Some\notification.png"

[UninstallRun]
; It may be downloading without a window.
Filename: "{app}\some.exe"; Parameters: "--leave"; RunOnceId: "Leave"

[Icons]
Name: "{autoprograms}\Some"; Filename: "{app}\some.exe"
Name: "{autodesktop}\Some"; Filename: "{app}\some.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\some.exe"; Description: "{cm:LaunchProgram,Some}"; Flags: nowait postinstall skipifsilent

[Registry]
; Makes "some" a command in every terminal. The user's own path stays as it is but for this.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{code:PathWithSome}"; Flags: preservestringtype; Check: IsPathWithoutSome

[Code]
{ The folders of the user's path. Those in it that are named by a variable stay so. }
function UserPath: String;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Result) then
    Result := '';
end;

function IsPathWithoutSome: Boolean;
begin
  Result := Pos(Lowercase(ExpandConstant(';{app}\bin;')), Lowercase(';' + UserPath + ';')) = 0;
end;

function PathWithSome(Param: String): String;
begin
  Result := UserPath;
  if (Result <> '') and (Result[Length(Result)] <> ';') then
    Result := Result + ';';
  Result := Result + ExpandConstant('{app}\bin');
end;

{ Takes only its own folder out of the path, to which others may have been added since. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Path, Ours: String;
  At: Integer;
begin
  if (CurUninstallStep <> usUninstall) or IsPathWithoutSome then
    exit;
  Path := ';' + UserPath + ';';
  Ours := ExpandConstant(';{app}\bin;');
  At := Pos(Lowercase(Ours), Lowercase(Path));
  Delete(Path, At, Length(Ours) - 1);
  Path := Copy(Path, 2, Length(Path) - 2);
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
end;
