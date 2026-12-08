; Glass Finder setup (Inno Setup 6.7 or newer).
;
; Build it with installer\build-installer.ps1, which compiles the programs,
; draws the wizard images and passes the defines below. Output:
; target\installer\GlassFinderSetup-<version>.exe
;
; The setup asks per user (no administrator rights) or for all users, lets you
; choose the folder, installs the desktop app GlassFinder.exe with a Start menu
; shortcut, optionally starts it with Windows (in the tray) and adds the folder
; to PATH for gf.exe, and registers an uninstaller under Settings > Apps.
; Phase 6 (M6.2) replaces it with the signed MSI/NSIS packages.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif
#ifndef OutputDir
  #define OutputDir "..\target\installer"
#endif
#ifndef WizardDir
  #define WizardDir "..\target\installer\wizard"
#endif
#define AppName "Glass Finder"

[Setup]
AppId={{8F3C2A61-5B7E-4E0D-9C41-2B7A6E5D9F10}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName}
AppPublisherURL=https://github.com/greenjustice15-ai/Everything_2.0
AppSupportURL=https://github.com/greenjustice15-ai/Everything_2.0
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
DefaultDirName={autopf}\{#AppName}
DisableWelcomePage=no
DisableProgramGroupPage=yes
ShowLanguageDialog=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
ChangesEnvironment=yes
OutputDir={#OutputDir}
OutputBaseFilename=GlassFinderSetup-{#AppVersion}
SetupIconFile=..\assets\icon\glassfinder.ico
UninstallDisplayIcon={app}\GlassFinder.exe
UninstallDisplayName={#AppName}
WizardStyle=modern dynamic windows11
WizardImageFile={#WizardDir}\wizard-164.png,{#WizardDir}\wizard-328.png
WizardImageFileDynamicDark={#WizardDir}\wizard-164.png,{#WizardDir}\wizard-328.png
WizardSmallImageFile={#WizardDir}\small-55.png,{#WizardDir}\small-110.png
WizardSmallImageFileDynamicDark={#WizardDir}\small-55.png,{#WizardDir}\small-110.png
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[Messages]
en.WelcomeLabel2=This will install [name/ver] on your computer.%n%nGlass Finder finds files and folders by name instantly, like voidtools Everything: type a few letters and every match on your drives shows up while you type.%n%nIt is in early development: the search window indexes your local drives each time it starts. The background service follows in a later version.
de.WelcomeLabel2=Dieser Assistent installiert [name/ver] auf Ihrem Computer.%n%nGlass Finder findet Dateien und Ordner sofort nach Namen, wie voidtools Everything: Ein paar Buchstaben tippen, und jeder Treffer auf Ihren Laufwerken erscheint schon beim Tippen.%n%nGlass Finder ist in früher Entwicklung: Das Suchfenster liest Ihre lokalen Laufwerke bei jedem Start neu ein. Der Hintergrunddienst folgt in einer späteren Version.

[CustomMessages]
en.AddToPath=Add Glass Finder to the PATH (run "gf" in any terminal)
de.AddToPath=Glass Finder zum PATH hinzufügen ("gf" in jedem Terminal aufrufen)
en.StartWithWindows=Start Glass Finder with Windows (in the notification area)
de.StartWithWindows=Glass Finder mit Windows starten (im Infobereich)
en.OtherTasks=Other:
de.OtherTasks=Sonstiges:
en.LaunchApp=Start Glass Finder
de.LaunchApp=Glass Finder starten
en.NoWebView2=Glass Finder needs the Microsoft Edge WebView2 Runtime, which was not found. Windows 10 and 11 normally include it. Install it from https://go.microsoft.com/fwlink/p/?LinkId=2124703 before starting Glass Finder.%n%nContinue with the setup?
de.NoWebView2=Glass Finder braucht die Microsoft Edge WebView2 Runtime, die nicht gefunden wurde. Windows 10 und 11 enthalten sie normalerweise. Installieren Sie sie von https://go.microsoft.com/fwlink/p/?LinkId=2124703, bevor Sie Glass Finder starten.%n%nMit der Installation fortfahren?

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "startup"; Description: "{cm:StartWithWindows}"; GroupDescription: "{cm:OtherTasks}"
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:OtherTasks}"

[Files]
Source: "{#BinDir}\GlassFinder.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\gf.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\GlassFinder.exe"; Comment: "Find files and folders by name instantly"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\GlassFinder.exe"; Tasks: desktopicon

[Registry]
; "Start with Windows": the per-user or all-users Run key, matching the install mode.
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Glass Finder"; ValueData: """{app}\GlassFinder.exe"" --startup"; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\GlassFinder.exe"; Description: "{cm:LaunchApp}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; The app keeps running in the tray after its window closes; stop it first.
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM GlassFinder.exe"; Flags: runhidden; RunOnceId: "StopGlassFinder"

[UninstallDelete]
; The WebView's data folder and the saved index.
Type: filesandordirs; Name: "{localappdata}\GlassFinder\WebView2"
Type: filesandordirs; Name: "{localappdata}\GlassFinder\Default"
Type: dirifempty; Name: "{localappdata}\GlassFinder"

[Code]
const
  UserEnvKey = 'Environment';
  MachineEnvKey = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';

{ WebView2 Runtime: its registry entry (per machine or per user), as
  Microsoft documents for detecting it. }
function HasWebView2: Boolean;
var
  Version: String;
begin
  Result :=
    (RegQueryStringValue(HKLM, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'));
end;

function InitializeSetup: Boolean;
begin
  Result := True;
  if not HasWebView2 then
    Result := SuppressibleMsgBox(CustomMessage('NoWebView2'), mbConfirmation, MB_YESNO, IDYES) = IDYES;
end;

function EnvRoot: Integer;
begin
  if IsAdminInstallMode then Result := HKEY_LOCAL_MACHINE else Result := HKEY_CURRENT_USER;
end;

function EnvKey: String;
begin
  if IsAdminInstallMode then Result := MachineEnvKey else Result := UserEnvKey;
end;

{ Compares PATH entries without case and without a trailing backslash. }
function SamePath(A, B: String): Boolean;
begin
  Result := CompareText(RemoveBackslashUnlessRoot(A), RemoveBackslashUnlessRoot(B)) = 0;
end;

procedure AddToPath(Dir: String);
var
  Path, Rest, Entry: String;
  P: Integer;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Path) then Path := '';
  Rest := Path;
  while Rest <> '' do
  begin
    P := Pos(';', Rest);
    if P = 0 then begin Entry := Rest; Rest := ''; end
    else begin Entry := Copy(Rest, 1, P - 1); Delete(Rest, 1, P); end;
    if SamePath(Entry, Dir) then Exit;
  end;
  if (Path <> '') and (Path[Length(Path)] <> ';') then Path := Path + ';';
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Path + Dir);
end;

procedure RemoveFromPath(Dir: String);
var
  Path, Rest, Entry, Kept: String;
  P: Integer;
  Found, First: Boolean;
begin
  if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Path) then Exit;
  Rest := Path;
  Kept := '';
  Found := False;
  First := True;
  { Every other entry, empty ones included, is kept as it was. }
  while Rest <> '' do
  begin
    P := Pos(';', Rest);
    if P = 0 then begin Entry := Rest; Rest := ''; end
    else begin Entry := Copy(Rest, 1, P - 1); Delete(Rest, 1, P); end;
    if (Entry <> '') and SamePath(Entry, Dir) then
      Found := True
    else
    begin
      if First then Kept := Entry else Kept := Kept + ';' + Entry;
      First := False;
    end;
  end;
  if Found then RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', Kept);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddToPath(ExpandConstant('{app}'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
