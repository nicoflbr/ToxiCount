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
SetupIconFile=..\assets\toxicount.ico
WizardSmallImageFile=..\assets\wizard-small.bmp,..\assets\wizard-small-2x.bmp
LicenseFile=..\LICENSE
CloseApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
en.StartSetup=ToxiCount setup (rating, leaderboard, autostart)
en.StartStats=ToxiCount statistics
en.LaunchNow=Start ToxiCount now
en.RatingCaption=Rating the chat messages
en.RatingDescription=What should the setup prepare? It runs after the installation, with progress.
en.RatingSub=ToxiCount rates the messages with a local model on your graphics card (free, everything stays on your PC) or with Claude (most accurate). For Claude you can also enter your own API key in the ToxiCount setup. You can change this later.
en.SetupClaude=Set up Claude with your Claude subscription: install Claude Code if needed, you sign in to it yourself
en.SetupLocal=Set up the local model: Ollama and up to 7 GB download (needs a graphics card with 6 GB video memory)
en.AlreadyReady= (already signed in)
en.AskLeave=You take part in the ToxiCount world leaderboard.%n%nAlso delete your entry and all your data there?
en.AskExtras=The ToxiCount setup installed these programs and data:%n%n%1%n%nRemove them too? Anything that was there before ToxiCount stays.
en.AskData=Also delete your statistics, games, images and settings?%n%nFolder: %1%n%nChoose No to keep them, for example for a later reinstall.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\THIRD_PARTY_LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\PRIVACY.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\ToxiCount"; Filename: "{app}\{#AppExe}"
Name: "{autoprograms}\{cm:StartSetup}"; Filename: "{app}\{#AppExe}"; Parameters: "--setup"
Name: "{autoprograms}\{cm:StartStats}"; Filename: "http://127.0.0.1:8770/"
Name: "{autodesktop}\ToxiCount"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
; First start shows the setup window (rating, leaderboard, autostart), then the overlay.
Filename: "{app}\{#AppExe}"; Parameters: "{code:PrepareParams}"; Description: "{cm:LaunchNow}"; Flags: postinstall nowait skipifsilent
; "Update now" in the program: start it again.
Filename: "{app}\{#AppExe}"; Flags: nowait skipifnotsilent; Check: Relaunch

[Code]
const
  RunKey = '{#RunKey}';

var
  RatingPage: TInputOptionWizardPage;
  Stopped, Installed: Boolean;

function OpenProcess(Access: Cardinal; Inherit: Boolean; Id: Cardinal): THandle; external 'OpenProcess@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: Cardinal): Cardinal; external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean; external 'CloseHandle@kernel32.dll stdcall';

function Relaunch(): Boolean;
begin
  Result := ExpandConstant('{param:RELAUNCH|0}') = '1';
end;

{ An update starts this setup while ToxiCount is about to end: let it finish by itself. }
procedure WaitForProgram();
var
  Handle: THandle;
begin
  Handle := OpenProcess($00100000, False, StrToIntDef(ExpandConstant('{param:WAITPID|0}'), 0));
  if Handle <> 0 then
  begin
    WaitForSingleObject(Handle, 30000);
    CloseHandle(Handle);
  end;
end;

function ClaudeReady(): Boolean;
var
  Token: String;
begin
  { Signed in to Claude Code (its own credentials) or a token the player set up themself. }
  Result := FileExists(ExpandConstant('{%USERPROFILE}\.claude\.credentials.json'))
    or (RegQueryStringValue(HKCU, 'Environment', 'CLAUDE_CODE_OAUTH_TOKEN', Token) and (Length(Token) > 20));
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
  { Nothing ticked by default: the local model is a large download, and Claude through the
    subscription is the player's own choice (an API key can be entered in the setup window). }
  RatingPage.Values[0] := False;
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
  WaitForProgram();
  StopToxiCount();
  Stopped := True;
  Result := '';
end;

{ An update or a switch from the zip version: if autostart was on, point it at the installed
  program (this also removes the old program copy) and start the watcher again. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if CurStep = ssPostInstall then
    Installed := True;
  if (CurStep = ssPostInstall) and RegValueExists(HKCU, RunKey, 'ToxiCount') then
    Exec(AppPath(), '--install-autostart', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

{ An update from inside the program that failed: the old version goes on as before. }
procedure DeinitializeSetup();
var
  Code: Integer;
begin
  if not Stopped or Installed or not WizardSilent() or not FileExists(AppPath()) then
    Exit;
  if RegValueExists(HKCU, RunKey, 'ToxiCount') then
    Exec(AppPath(), '--watch', '', SW_HIDE, ewNoWait, Code);
  if Relaunch() then
    Exec(AppPath(), '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

function JoinedLeaderboard(): Boolean;
var
  Text: AnsiString;
begin
  Result := LoadStringFromFile(ExpandConstant('{#DataDir}\leaderboard.json'), Text)
    and (Pos('"registered": true', String(Text)) > 0);
end;

{ Claude Code, token, Ollama and model that the setup installed, plus old Claude transcripts of
  the ratings: the program lists them (only what is still there) and removes them on request. }
procedure RemoveExtras();
var
  Code: Integer;
  ListFile: String;
  List: AnsiString;
  Items: String;
begin
  ListFile := ExpandConstant('{tmp}\toxicount-extras.txt');
  if not Exec(AppPath(), '--extras-summary "' + ListFile + '"', '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Exit;
  if not LoadStringFromFile(ListFile, List) or (Trim(String(List)) = '') then
    Exit;
  Items := '- ' + Trim(UTF8Decode(List));
  StringChangeEx(Items, #10, #13#10 + '- ', True);
  if MsgBox(FmtMessage(CustomMessage('AskExtras'), [Items]), mbConfirmation, MB_YESNO) = IDYES then
    Exec(AppPath(), '--remove-extras', '', SW_HIDE, ewWaitUntilTerminated, Code);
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
    if not UninstallSilent() then
      RemoveExtras();
  end;
  if CurUninstallStep = usPostUninstall then
  begin
    { Downloaded updates; the player's data is not in there. }
    DelTree(ExpandConstant('{localappdata}\ToxiCount\updates'), True, True, True);
    RemoveDir(ExpandConstant('{localappdata}\ToxiCount'));
    DataDir := ExpandConstant('{#DataDir}');
    if DirExists(DataDir) and not UninstallSilent() then
      if MsgBox(FmtMessage(CustomMessage('AskData'), [DataDir]), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(DataDir, True, True, True);
  end;
end;
