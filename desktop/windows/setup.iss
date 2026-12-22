; Happy Bot's Setup for one Windows user, without administrator rights.
;
; installer.py compiles this with Inno Setup and passes Package (the folder of
; package.py), Version, Commit and Name (of the resulting program). Fast leaves
; the files uncompressed. Oldest lets tests run on another Windows.
;
; Everything goes to %LOCALAPPDATA%\Programs\Happy Bot, always the same folder, so
; pinned icons and the login entry stay right. `setups` there keeps this Setup and
; the one before it, named in `builds.ini`. Running the older one returns to it.
;
; Before a file changes, `happy-bot quit` of the new build ends the app and the
; daemon. It refuses while work or typed text is unfinished, and then Setup changes
; nothing. Afterwards the new daemon must answer. If it does not, or Setup is
; cancelled halfway, the previous Setup runs again (/GOINGBACK). The exit code is 10
; when the new build did not start.
;
; The command line joins the user's PATH, so that a terminal and other programs find
; `happy-bot`. Uninstalling takes only that entry out again.
;
; Conversations and settings live in %LOCALAPPDATA%\Happy Bot. Setup never touches
; them. Uninstalling asks whether to delete them, and keeps them if nobody answers.
; For scripts: /VERYSILENT /SUPPRESSMSGBOXES, and /PURGE to delete them too.
#if !Defined(Package) || !Defined(Version) || !Defined(Commit) || !Defined(Name)
  #error Run installer.py
#endif
#ifndef Oldest
  #define Oldest "10.0.26100"
#endif

[Setup]
AppId={{0590D4AB-EBC9-485F-A4C6-7F038A342501}
AppName=Happy Bot
AppVersion={#Version}
AppVerName=Happy Bot {#Version} ({#Commit})
AppPublisher=Happy Bot
AppPublisherURL=https://github.com/Dragonswithin/happy-bot-rust
AppSupportURL=https://github.com/Dragonswithin/happy-bot-rust/issues
UninstallDisplayName=Happy Bot
UninstallDisplayIcon={app}\libexec\happy-bot-ui.exe
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion={#Oldest}
DefaultDirName={autopf}\Happy Bot
DisableDirPage=yes
DisableProgramGroupPage=yes
; `happy-bot quit` ends the programs, so that unfinished work counts.
CloseApplications=no
ChangesEnvironment=yes
SetupLogging=yes
SetupIconFile=happy-bot.ico
WizardStyle=modern dynamic
OutputBaseFilename={#Name}
#ifdef Fast
Compression=none
#else
Compression=lzma2/max
SolidCompression=yes
LZMAUseSeparateProcess=yes
#endif

[Files]
; First, because Setup needs it before the others.
Source: "{#Package}\bin\happy-bot.exe"; Flags: dontcopy
Source: "{#Package}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{srcexe}"; DestDir: "{app}\setups"; DestName: "{#Name}.exe"; Flags: external ignoreversion; Check: NotKeptYet

[InstallDelete]
; What the build before this one had and this one lacks.
Type: filesandordirs; Name: "{app}\bin"
Type: filesandordirs; Name: "{app}\libexec"
Type: filesandordirs; Name: "{app}\share"
Type: filesandordirs; Name: "{app}\licenses"

[Icons]
; The app and its notifications use the same identity (joinDesktop, notice.rs).
Name: "{autoprograms}\Happy Bot"; Filename: "{app}\libexec\happy-bot-ui.exe"; AppUserModelID: "HappyBot.Assistant"

[Registry]
; Happy Bot writes these itself. They go with it.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\HappyBot.Assistant"; Flags: dontcreatekey uninsdeletekey
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "Happy Bot"; Flags: dontcreatekey uninsdeletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"; ValueType: none; ValueName: "Happy Bot"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\libexec\happy-bot-ui.exe"; Parameters: "open"; Description: "Open Happy Bot"; Flags: nowait postinstall skipifsilent; Check: FirstStart

[UninstallDelete]
Type: filesandordirs; Name: "{app}\setups"

[Code]
var
  { The app ran before Setup ended it. }
  WasOpen: Boolean;
  { Files may have changed, and the new daemon has answered. }
  Changing, Healthy: Boolean;

function Given(const Option: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), Option) = 0 then
      Result := True;
end;

function InSetups(const Name: String): String;
begin
  Result := ExpandConstant('{app}\setups\') + Name;
end;

{ The Setup of a build that worked: Current or Previous. }
function Kept(const Which: String): String;
begin
  Result := GetIniString('Builds', Which, '', InSetups('builds.ini'));
end;

function NotKeptYet: Boolean;
var
  Copy: String;
begin
  Copy := InSetups('{#Name}.exe');
  Result := not FileExists(Copy) or (GetSHA256OfFile(Copy) <> GetSHA256OfFile(ExpandConstant('{srcexe}')));
end;

function Lines(const Found: TArrayOfString): String;
var
  I: Integer;
begin
  Result := '';
  for I := 0 to GetArrayLength(Found) - 1 do
    Result := Result + Found[I] + #13#10;
  Result := Trim(Result);
end;

{ Runs the command line without a window. Answer is what it said, or the reason it failed. }
function Tell(const Client, Word: String; var Answer: String): Boolean;
var
  Code: Integer;
  Output: TExecOutput;
begin
  try
    Result := ExecAndCaptureOutput(Client, Word, '', SW_HIDE, ewWaitUntilTerminated, Code, Output) and (Code = 0);
    if Result then
      Answer := Lines(Output.StdOut)
    else
      Answer := Lines(Output.StdErr);
  except
    Result := False;
    Answer := GetExceptionMessage;
  end;
  StringChangeEx(Answer, 'happy-bot: ', '', True);
  Log(Word + ': ' + Answer);
end;

function Quit(const Client: String; var Answer: String): Boolean;
begin
  repeat
    Result := Tell(Client, 'quit', Answer);
  until Result or (SuppressibleMsgBox(Answer, mbError, MB_RETRYCANCEL, IDCANCEL) = IDCANCEL);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Answer: String;
begin
  Result := '';
  ExtractTemporaryFile('happy-bot.exe');
  if Quit(ExpandConstant('{tmp}\happy-bot.exe'), Answer) then
    WasOpen := Pos('"app": true', Answer) > 0
  else
    Result := Answer;
end;

{ Adds the folder of `happy-bot` to the end of this user's PATH, or takes it out. The rest stays as it is. }
procedure Reachable(const Wanted: Boolean);
var
  Path, Folder: String;
  At: Integer;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then begin
    { Never replace a value that cannot be read. }
    if RegValueExists(HKCU, 'Environment', 'Path') then
      Exit;
    Path := '';
  end;
  Folder := ExpandConstant('{app}\bin');
  At := Pos(';' + Lowercase(Folder) + ';', ';' + Lowercase(Path) + ';');
  if Wanted = (At > 0) then
    Exit;
  if not Wanted then begin
    Path := ';' + Path + ';';
    Delete(Path, At, Length(Folder) + 1);
    Path := Copy(Path, 2, Length(Path) - 2);
  end else if (Path = '') or (Path[Length(Path)] = ';') then
    Path := Path + Folder
  else
    Path := Path + ';' + Folder;
  if Path = '' then
    RegDeleteValue(HKCU, 'Environment', 'Path')
  else
    RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
end;

{ Names this Setup as the current one and deletes all but it and the one before. }
procedure Keep;
var
  Current: String;
  Entry: TFindRec;
begin
  Current := Kept('Current');
  if CompareText(Current, '{#Name}.exe') <> 0 then begin
    SetIniString('Builds', 'Previous', Current, InSetups('builds.ini'));
    SetIniString('Builds', 'Current', '{#Name}.exe', InSetups('builds.ini'));
  end;
  if FindFirst(InSetups('*.exe'), Entry) then
    try
      repeat
        if (CompareText(Entry.Name, Kept('Current')) <> 0) and (CompareText(Entry.Name, Kept('Previous')) <> 0) then
          DeleteFile(InSetups(Entry.Name));
      until not FindNext(Entry);
    finally
      FindClose(Entry);
    end;
end;

{ The build that worked before this one, or nothing. }
function Fallback: String;
begin
  Result := Kept('Current');
  if CompareText(Result, '{#Name}.exe') = 0 then
    Result := Kept('Previous');
  if Given('/GOINGBACK') or (Result = '') or not FileExists(InSetups(Result)) then
    Result := '';
end;

procedure CurStepChanged(Step: TSetupStep);
var
  Answer: String;
  Code: Integer;
begin
  case Step of
    ssInstall:
      Changing := True;
    ssPostInstall: begin
      Healthy := Tell(ExpandConstant('{app}\bin\happy-bot.exe'), 'start', Answer);
      Reachable(True);
      if Healthy then
        Keep
      else if Fallback <> '' then
        WizardForm.FinishedLabel.Caption := 'This build does not start here: ' + Answer + #13#10#13#10 +
          'Setup puts the previous one back when you close this window.'
      else
        WizardForm.FinishedLabel.Caption := 'Happy Bot is installed, but it does not start here: ' + Answer;
    end;
    ssDone:
      if Healthy and (WasOpen or Given('/OPENAPP')) then
        Exec(ExpandConstant('{app}\libexec\happy-bot-ui.exe'), 'start', '', SW_SHOWNORMAL, ewNoWait, Code);
  end;
end;

function FirstStart: Boolean;
begin
  Result := Healthy and not WasOpen;
end;

function GetCustomSetupExitCode: Integer;
begin
  Result := 0;
  if not Healthy then
    Result := 10;
end;

procedure DeinitializeSetup;
var
  Options: String;
  Code: Integer;
begin
  if not Changing or Healthy or (Fallback = '') then
    Exit;
  Options := '/SILENT';
  if WizardSilent then
    Options := '/VERYSILENT';
  if WasOpen then
    Options := Options + ' /OPENAPP';
  Exec(InSetups(Fallback), Options + ' /SUPPRESSMSGBOXES /NORESTART /GOINGBACK', '', SW_SHOWNORMAL,
    ewWaitUntilTerminated, Code);
end;

function InitializeUninstall: Boolean;
var
  Client, Answer: String;
begin
  Client := ExpandConstant('{app}\bin\happy-bot.exe');
  Result := not FileExists(Client) or Quit(Client, Answer);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Storage: String;
begin
  if Step = usUninstall then
    Reachable(False);
  Storage := ExpandConstant('{localappdata}\Happy Bot');
  if (Step <> usPostUninstall) or not DirExists(Storage) then
    Exit;
  if Given('/PURGE') or (SuppressibleMsgBox('Happy Bot is gone. Delete your conversations, settings and saved keys too?'
      + #13#10#13#10 + 'Choose No to keep them for the next time you install it.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES) then
    DelTree(Storage, True, True, True);
end;
