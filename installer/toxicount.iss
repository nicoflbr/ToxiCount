; Windows installer and uninstaller for ToxiCount (Inno Setup 6).
; Build: installer\build.ps1 (reads the version from Cargo.toml, output in target\installer).
; Installs per user without admin rights to %LOCALAPPDATA%\Programs\ToxiCount.
; Data and settings stay in Documents\ToxiCount (the program's data folder).

#ifndef AppVersion
  #define AppVersion "0.0.0-dev"
#endif
#define AppExe "toxicount.exe"
#define DataDir "{%USERPROFILE}\Documents\ToxiCount"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
AppId={{6F1C2B7E-4D3A-4E8B-9C5F-2A7D1E0B3C94}
AppName=ToxiCount
AppVersion={#AppVersion}
AppVerName=ToxiCount {#AppVersion}
AppPublisher=nicoflbr
AppPublisherURL=https://github.com/nicoflbr/ToxiCount
AppSupportURL=https://github.com/nicoflbr/ToxiCount/issues
AppUpdatesURL=https://github.com/nicoflbr/ToxiCount/releases
DefaultDirName={autopf}\ToxiCount
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\target\installer
OutputBaseFilename=toxicount-{#AppVersion}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName=ToxiCount
LicenseFile=..\LICENSE
CloseApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"

[CustomMessages]
en.StartSetup=ToxiCount setup (rating, leaderboard, autostart)
de.StartSetup=ToxiCount Einrichtung (Bewertung, Rangliste, Autostart)
en.StartStats=ToxiCount statistics
de.StartStats=ToxiCount Statistik
en.LaunchNow=Start ToxiCount now
de.LaunchNow=ToxiCount jetzt starten
en.RatingCaption=Rating the chat messages
de.RatingCaption=Bewertung der Chatnachrichten
en.RatingDescription=What should the setup prepare? It runs after the installation, with progress.
de.RatingDescription=Was soll die Einrichtung vorbereiten? Sie läuft nach der Installation, mit Fortschritt.
en.RatingSub=ToxiCount rates the messages with Claude (most accurate, needs a Claude subscription) or with a local model on your graphics card. You can change this later in the ToxiCount setup.
de.RatingSub=ToxiCount bewertet die Nachrichten mit Claude (am genauesten, braucht ein Claude-Abo) oder mit einem lokalen Modell auf deiner Grafikkarte. Das lässt sich später in der ToxiCount-Einrichtung ändern.
en.SetupClaude=Set up Claude: install Claude Code if needed and sign in in the browser
de.SetupClaude=Claude einrichten: Claude Code bei Bedarf installieren und im Browser anmelden
en.SetupLocal=Set up the local model: Ollama and up to 7 GB download (needs a graphics card with 6 GB video memory)
de.SetupLocal=Lokales Modell einrichten: Ollama und bis zu 7 GB Download (braucht eine Grafikkarte mit 6 GB Videospeicher)
en.AlreadyReady= (already signed in)
de.AlreadyReady= (schon angemeldet)
en.AskLeave=You take part in the ToxiCount world leaderboard.%n%nAlso delete your entry and all your data there?
de.AskLeave=Du nimmst an der ToxiCount-Weltrangliste teil.%n%nDeinen Eintrag und alle deine Daten dort auch löschen?
en.AskData=Also delete your statistics, games, images and settings?%n%nFolder: %1%n%nChoose No to keep them, for example for a later reinstall.
de.AskData=Auch deine Statistik, Spiele, Bilder und Einstellungen löschen?%n%nOrdner: %1%n%nWähle Nein, um sie zu behalten, zum Beispiel für eine spätere Neuinstallation.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\ToxiCount"; Filename: "{app}\{#AppExe}"
Name: "{autoprograms}\{cm:StartSetup}"; Filename: "{app}\{#AppExe}"; Parameters: "--setup"
Name: "{autoprograms}\{cm:StartStats}"; Filename: "http://127.0.0.1:8770/"
Name: "{autodesktop}\ToxiCount"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
; First start shows the setup window (rating, leaderboard, autostart), then the overlay.
Filename: "{app}\{#AppExe}"; Parameters: "{code:PrepareParams}"; Description: "{cm:LaunchNow}"; Flags: postinstall nowait skipifsilent

[Code]
const
  RunKey = '{#RunKey}';

var
  RatingPage: TInputOptionWizardPage;

function ClaudeReady(): Boolean;
var
  Token: String;
begin
  Result := RegQueryStringValue(HKCU, 'Environment', 'CLAUDE_CODE_OAUTH_TOKEN', Token) and (Length(Token) > 20);
end;

{ Page after the tasks: what the setup window should set up after the installation. Not shown
  for updates (config.json exists), there everything stays as it is. }
procedure InitializeWizard();
var
  ClaudeText, LocalText: String;
begin
  ClaudeText := CustomMessage('SetupClaude');
  if ClaudeReady() then
    ClaudeText := ClaudeText + CustomMessage('AlreadyReady');
  LocalText := CustomMessage('SetupLocal');
  RatingPage := CreateInputOptionPage(wpSelectTasks, CustomMessage('RatingCaption'), CustomMessage('RatingDescription'), CustomMessage('RatingSub'), False, False);
  RatingPage.Add(ClaudeText);
  RatingPage.Add(LocalText);
  { Claude by default; the local model only on request, it is a large download. }
  RatingPage.Values[0] := not ClaudeReady();
  RatingPage.Values[1] := False;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = RatingPage.ID) and FileExists(ExpandConstant('{#DataDir}\config.json'));
end;

{ "--prepare=claude,local" for the first start: the setup window starts these jobs. }
function PrepareParams(Param: String): String;
var
  Jobs: String;
begin
  Jobs := '';
  if not ShouldSkipPage(RatingPage.ID) then
  begin
    if RatingPage.Values[0] then
      Jobs := 'claude';
    if RatingPage.Values[1] then
    begin
      if Jobs <> '' then
        Jobs := Jobs + ',';
      Jobs := Jobs + 'local';
    end;
  end;
  if Jobs = '' then
    Result := ''
  else
    Result := '--prepare=' + Jobs;
end;

function AppPath(): String;
begin
  Result := ExpandConstant('{app}\{#AppExe}');
end;

{ Stops the overlay and the autostart watcher, also an older copy in Documents\ToxiCount\app. }
procedure StopToxiCount();
var
  Code: Integer;
begin
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(500);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopToxiCount();
  Result := '';
end;

{ An update or a switch from the zip version: if autostart was on, point it at the installed
  program (this also removes the old program copy) and start the watcher again. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep = ssPostInstall) and RegValueExists(HKCU, RunKey, 'ToxiCount') then
    Exec(AppPath(), '--install-autostart', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function JoinedLeaderboard(): Boolean;
var
  Text: AnsiString;
begin
  Result := LoadStringFromFile(ExpandConstant('{#DataDir}\leaderboard.json'), Text)
    and (Pos('"registered": true', String(Text)) > 0);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
  DataDir: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    StopToxiCount();
    RegDeleteValue(HKCU, RunKey, 'ToxiCount');
    { Has to run before the program files are removed. }
    if JoinedLeaderboard() and not UninstallSilent() then
      if MsgBox(CustomMessage('AskLeave'), mbConfirmation, MB_YESNO) = IDYES then
        Exec(AppPath(), '--leaderboard-leave', '', SW_HIDE, ewWaitUntilTerminated, Code);
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    DataDir := ExpandConstant('{#DataDir}');
    if DirExists(DataDir) and not UninstallSilent() then
      if MsgBox(FmtMessage(CustomMessage('AskData'), [DataDir]), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
  end;
end;
