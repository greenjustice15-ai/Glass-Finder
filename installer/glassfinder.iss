; Glass Finder setup (Inno Setup 6.7 or newer).
;
; Build it with installer\build-installer.ps1, which compiles the programs,
; draws the wizard images and passes the defines below. Output:
; target\installer\GlassFinderSetup-<version>.exe
;
; The setup asks per user (no administrator rights) or for all users, lets you
; choose the folder, optionally adds the folder to PATH, and registers an
; uninstaller under Settings > Apps. Phase 6 (M6.2) replaces it with the
; signed MSI/NSIS packages of the desktop app.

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
UninstallDisplayIcon={app}\gf.exe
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
en.WelcomeLabel2=This will install [name/ver] on your computer.%n%nGlass Finder finds files and folders by name instantly, like voidtools Everything.%n%nIt is in early development: this version installs the command-line client gf. The search window and the background service follow in later versions.
de.WelcomeLabel2=Dieser Assistent installiert [name/ver] auf Ihrem Computer.%n%nGlass Finder findet Dateien und Ordner sofort nach Namen, wie voidtools Everything.%n%nGlass Finder ist in früher Entwicklung: Diese Version installiert das Kommandozeilenprogramm gf. Das Suchfenster und der Hintergrunddienst folgen in späteren Versionen.

[CustomMessages]
en.AddToPath=Add Glass Finder to the PATH (run "gf" in any terminal)
de.AddToPath=Glass Finder zum PATH hinzufügen ("gf" in jedem Terminal aufrufen)
en.OtherTasks=Other:
de.OtherTasks=Sonstiges:

[Tasks]
Name: "addtopath"; Description: "{cm:AddToPath}"; GroupDescription: "{cm:OtherTasks}"

[Files]
Source: "{#BinDir}\gf.exe"; DestDir: "{app}"; Flags: ignoreversion

[Code]
const
  UserEnvKey = 'Environment';
  MachineEnvKey = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';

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
