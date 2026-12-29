; FastRec Setup, made with Inno Setup 7 (https://jrsoftware.org/isinfo.php):
;   ISCC.exe /DVersion=2.5.6 installer\setup.iss
; Takes the two programs from dist and writes dist\FastRec-Setup-x64.exe.
;
; FastRec updates itself with
;   FastRec-Setup-x64.exe /SILENT /NOCANCEL --dir "<its folder>"
; and up to 2.5.5 with --dir alone. Then there is nothing to choose, and FastRec
; opens again when it is done.

#ifndef Version
  #error Say which version it is: /DVersion=2.5.6
#endif

[Setup]
AppId=FastRec
AppName=FastRec
AppVersion={#Version}
AppVerName=FastRec {#Version}
AppPublisher=FastRec
AppPublisherURL=https://github.com/infinite667/FastRec
AppSupportURL=https://github.com/infinite667/FastRec/issues
AppUpdatesURL=https://github.com/infinite667/FastRec/releases
VersionInfoVersion={#Version}
VersionInfoDescription=FastRec Setup
VersionInfoCopyright=Copyright 2026 reqonn, BioBuch, infinite667 and contributors. GPL-3.0-only
VersionInfoOriginalFileName=FastRec-Setup-x64.exe
SourceDir=..
OutputDir=dist
OutputBaseFilename=FastRec-Setup-x64
Compression=lzma2/max
SolidCompression=yes
SetupLogging=yes

; Only for this user, so Windows never asks for an administrator.
PrivilegesRequired=lowest
; It guards an administrator's Setup. FastRec would have it too when Setup starts
; it, and not get into a clips folder behind a link.
RedirectionGuard=no
; Only for 64-bit Windows like FastRec. Setup itself is a 32-bit program: that one
; is a quarter smaller, and so is the program that removes FastRec.
SetupArchitecture=x86
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041

DefaultDirName={code:ProgramFolder}
UsePreviousAppDir=no
DirExistsWarning=no
; It closes FastRec itself, and nothing else.
CloseApplications=no
Uninstallable=not IsPortable
UninstallDisplayName=FastRec
UninstallDisplayIcon={app}\FastRec.exe

; One page before it starts and none after it, see installer\window.pas.
DisableDirPage=no
DisableProgramGroupPage=yes
DisableFinishedPage=yes

; The colours of the app.
WizardStyle=modern dark hidebevels
WizardBackColor=#0c1b1e
WizardImageFile=
WizardSmallImageFile=assets\setup-mark.png
SetupIconFile=assets\icon.ico

[Messages]
SetupAppTitle=FastRec Setup
SetupWindowTitle=FastRec Setup
ErrorTitle=FastRec Setup
ExitSetupMessage=FastRec is not installed yet. Exit Setup?
UninstallAppTitle=FastRec
UninstallAppFullTitle=Remove FastRec
ConfirmUninstall=Remove FastRec? Your clips stay on this PC.
WizardUninstalling=Removing FastRec
UninstallStatusLabel=This takes a few seconds.
StatusUninstalling=Removing FastRec
UninstalledAll=FastRec is removed. Your clips are still there.

[Files]
Source: "dist\FastRec-Codecs.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "dist\FastRec-Codecs.txt"; DestDir: "{app}"; Flags: ignoreversion
; The app last. Until then it is the old one, which offers the update again.
Source: "dist\fastrec-recorder.exe"; DestDir: "{app}"; DestName: "FastRec-Recorder.exe"; Flags: ignoreversion
Source: "dist\fastrec.exe"; DestDir: "{app}"; DestName: "FastRec.exe"; Flags: ignoreversion

[Icons]
; The name is TASKBAR_NAME in src/bin/fastrec/app.rs.
Name: "{autodesktop}\FastRec"; Filename: "{app}\FastRec.exe"; WorkingDir: "{app}"; AppUserModelID: "infinite667.FastRec"; Check: OnDesktop
Name: "{autoprograms}\FastRec\FastRec"; Filename: "{app}\FastRec.exe"; WorkingDir: "{app}"; AppUserModelID: "infinite667.FastRec"; Check: InStartMenu

[Registry]
; The same entry as the switch in FastRec's settings makes.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "FastRecCaptureDaemon"; ValueData: """{app}\FastRec-Recorder.exe"""; Check: StartsWithWindows

[Run]
Filename: "{app}\FastRec-Recorder.exe"; Flags: nowait; Check: CanStart
Filename: "{app}\FastRec.exe"; Flags: nowait; Check: CanStart and OpensFastRec

[UninstallDelete]
; The icon of the shortcuts up to 2.5.5.
Type: files; Name: "{app}\fastrec.ico"
Type: dirifempty; Name: "{app}"
Type: dirifempty; Name: "{autoprograms}\FastRec"

[Code]
const
  { The window and the recorder hold these while they run. }
  WindowRuns = 'Local\FastRecUiSingleInstance';
  RecorderRuns = 'Local\FastRecCaptureDaemonSingleton';
  { Up to 2.5.5 a hidden window as well, which goes after 20 seconds. }
  HiddenWindowRuns = 'Local\FastRecUiShow';
  { The entry that starts the recorder with Windows, and the task up to 2.5.1. }
  StartName = 'FastRecCaptureDaemon';
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  AppsKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\';
  { Setup starts itself with this and the folder to remove that task. }
  RemovesTask = '--remove-task';
  SetupRuns = 'Local\FastRecSetup';

  EditorIsOpen = 'The screenshot editor is open. Close it first.';
  StillRuns = 'FastRec is still running. Right-click its icon in the taskbar and choose Quit FastRec first.';

  EVENT_MODIFY_STATE = 2;
  WM_CLOSE = $0010;
  WM_COMMAND = $0111;

var
  { FastRec is there already. }
  Updates: Boolean;
  { Why it can't go on. }
  Problem: String;
  { When removing: the settings go too. }
  Forgets: Boolean;
  { Never seen. The window only reacts during a wait while this page is up. }
  Closing: TOutputMarqueeProgressWizardPage;

#include "window.pas"

function OpenEvent(Access: Cardinal; Inherit: Boolean; Name: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(Event: THandle): Boolean;
  external 'SetEvent@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Boolean;
  external 'CloseHandle@kernel32.dll stdcall';

{ ---- Which FastRec it is about ---- }

function HasFastRec(Folder: String): Boolean;
begin
  Result := (Folder <> '') and FileExists(AddBackslash(Folder) + 'FastRec.exe');
end;

{ The folder of the FastRec that started this Setup, to be updated. }
function AskedFor: String;
var
  I: Integer;
begin
  Result := '';
  for I := 1 to ParamCount - 1 do
    if CompareText(ParamStr(I), '--dir') = 0 then
      Result := RemoveBackslashUnlessRoot(ParamStr(I + 1));
end;

{ Where the list of installed apps says that it is. }
function Registered(Key: String): String;
begin
  Result := '';
  if RegQueryStringValue(HKCU, AppsKey + Key, 'InstallLocation', Result) then
    Result := RemoveBackslashUnlessRoot(Result);
end;

{ Of the FastRec that is there, or the usual place. The one that asks may have
  lost its programs to a virus scanner. }
function ProgramFolder(Param: String): String;
begin
  Result := AskedFor;
  if not DirExists(Result) then
    Result := Registered('FastRec_is1');
  if not DirExists(Result) then
    Result := Registered('FastRec');
  if not DirExists(Result) then
    Result := ExpandConstant('{autopf}\FastRec');
end;

{ Keeps its settings in its own folder and leaves nothing in Windows. }
function IsPortable: Boolean;
begin
  Result := FileExists(AddBackslash(WizardDirValue) + 'portable.flag');
end;

{ ---- What it gets ---- }

{ An update does not bring back a shortcut somebody removed. }
function GetsShortcut(Switch: Integer; Shortcut: String): Boolean;
begin
  if IsPortable then
    Result := False
  else if Updates then
    Result := FileExists(ExpandConstant(Shortcut))
  else
    Result := IsOn[Switch];
end;

function OnDesktop: Boolean;
begin
  Result := GetsShortcut(DesktopSwitch, '{autodesktop}\FastRec.lnk');
end;

function InStartMenu: Boolean;
begin
  Result := GetsShortcut(StartMenuSwitch, '{autoprograms}\FastRec\FastRec.lnk');
end;

{ An update leaves the entry as it is. }
function StartsWithWindows: Boolean;
begin
  Result := not IsPortable and not Updates and IsOn[StartupSwitch];
end;

function OpensFastRec: Boolean;
begin
  Result := not WizardSilent or (AskedFor <> '');
end;

{ FastRec must not run as administrator only because Setup does. Where Windows
  never asks for permission, everything does. }
function CanStart: Boolean;
var
  Asks: Cardinal;
begin
  Result := not IsAdmin or
    (RegQueryDWordValue(HKLM, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System', 'EnableLUA', Asks) and (Asks = 0));
end;

{ ---- Closing the FastRec that runs ---- }

{ Whether a program holds the mutex or the event with this name. }
function IsHeld(Name: String): Boolean;
var
  Event: THandle;
begin
  Event := OpenEvent(EVENT_MODIFY_STATE, False, Name);
  if Event <> 0 then
    CloseHandle(Event);
  Result := (Event <> 0) or CheckForMutexes(Name);
end;

function IsGone(Name: String; Seconds: Integer): Boolean;
var
  Left: Integer;
begin
  Left := Seconds * 10;
  while IsHeld(Name) and (Left > 0) do begin
    if Closing <> nil then
      Closing.Animate;
    Sleep(100);
    Left := Left - 1;
  end;
  Result := not IsHeld(Name);
end;

{ False while it is only just starting, and if it runs as administrator and
  Setup does not. }
function AskToClose(Mutex: String): Boolean;
var
  Quit: THandle;
  Recorder: HWND;
begin
  if Mutex = WindowRuns then begin
    Quit := OpenEvent(EVENT_MODIFY_STATE, False, 'Local\FastRecUiQuit');
    Result := Quit <> 0;
    if Result then begin
      SetEvent(Quit);
      CloseHandle(Quit);
    end;
  end else begin
    Recorder := FindWindowByClassName('FastRecTrayHostWnd');
    Result := (Recorder <> 0) and PostMessage(Recorder, WM_CLOSE, 0, 0);
  end;
end;

{ Tries to ask for ten seconds, and then waits for as long as it may take. }
function CloseOne(Mutex: String; Seconds: Integer): Boolean;
var
  Asked: Boolean;
  Tries: Integer;
begin
  Tries := 10;
  repeat
    Asked := AskToClose(Mutex);
    if Asked then
      Result := IsGone(Mutex, Seconds)
    else
      Result := IsGone(Mutex, 1);
    Tries := Tries - 1;
  until Result or Asked or (Tries = 0);
end;

{ Windows lets nobody write into a program that runs. }
function RunsFrom(Name: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(Name) then
    try
      Stream := TFileStream.Create(Name, fmOpenReadWrite or fmShareDenyNone);
      Stream.Free;
    except
      Result := True;
    end;
end;

{ Whether nothing runs from this folder, after at most a second. }
function IsQuiet(Folder: String): Boolean;
var
  Left: Integer;
begin
  Left := 10;
  repeat
    Result := not RunsFrom(AddBackslash(Folder) + 'FastRec.exe') and not RunsFrom(AddBackslash(Folder) + 'FastRec-Recorder.exe');
    if not Result then begin
      if Closing <> nil then
        Closing.Animate;
      Sleep(100);
    end;
    Left := Left - 1;
  until Result or (Left = 0);
end;

{ The window goes first, as it would start a new recorder. The recorder saves
  what it works on. A window that is only just opening has no mutex yet and
  starts a recorder a moment later, so this goes on until nothing runs. A virus
  scanner can hold the files as well, so it does not go on for ever. }
function CloseFastRec(Folder: String): Boolean;
var
  Tries: Integer;
  Quiet: Boolean;
begin
  Tries := 10;
  repeat
    Quiet := False;
    Result := CloseOne(WindowRuns, 10);
    if Result then
      Result := CloseOne(RecorderRuns, 120);
    if Result then
      Quiet := IsQuiet(Folder);
    Tries := Tries - 1;
  until Quiet or not Result or (Tries = 0);
  if Result then
    Result := IsGone(HiddenWindowRuns, 22);
end;

{ ---- The task up to 2.5.1 ---- }

{ It started FastRec as administrator. Only an administrator can close that one
  and remove the task. }

{ Whether the program this command starts is right in the folder. }
function IsIn(Folder, Command: String): Boolean;
begin
  if Copy(Command, 1, 1) = '"' then begin
    Delete(Command, 1, 1);
    Command := Copy(Command, 1, Pos('"', Command + '"') - 1);
  end;
  Result := CompareText(ExtractFileDir(Command), RemoveBackslashUnlessRoot(Folder)) = 0;
end;

function AllTasks: Variant;
var
  Service: Variant;
begin
  Service := CreateOleObject('Schedule.Service');
  Service.Connect();
  Result := Service.GetFolder('\');
end;

{ There is one for the whole PC, so it may be that of somebody else. }
function HasTask(Folder: String): Boolean;
begin
  Result := False;
  if FileExists(ExpandConstant('{sys}\Tasks\') + StartName) then
    try
      Result := IsIn(Folder, AllTasks.GetTask(StartName).Definition.Actions.Item(1).Path);
    except
      Log('The task can''t be read: ' + GetExceptionMessage);
    end;
end;

procedure RemoveTask(Folder: String);
begin
  if HasTask(Folder) and CloseFastRec(Folder) then
    try
      AllTasks.DeleteTask(StartName, 0);
    except
      Log('The task stays: ' + GetExceptionMessage);
    end;
end;

{ So Setup starts once more for that, and Windows asks for permission. }
procedure RemoveTaskAsAdmin(Folder: String);
var
  Code: Integer;
begin
  if IsAdmin then
    RemoveTask(Folder)
  else begin
    SuppressibleMsgBox('Your version of FastRec starts through a Windows task. The new one does not need it.' + #13#10#13#10 +
      'Windows will now ask for permission to remove the task.', mbInformation, MB_OK, IDOK);
    if not ShellExec('runas', ExpandConstant('{srcexe}'), RemovesTask + ' "' + Folder + '" /REDIRECTIONGUARD', '', SW_SHOW, ewWaitUntilTerminated, Code) then
      Log('No permission to remove the task: ' + SysErrorMessage(Code));
  end;
end;

{ The usual entry takes its place. It comes first, so that FastRec starts with
  Windows whatever goes wrong. }
procedure ReplaceTask(Folder: String);
var
  Before: String;
begin
  if not RegQueryStringValue(HKCU, RunKey, StartName, Before) then
    Before := '';
  if RegWriteStringValue(HKCU, RunKey, StartName, '"' + AddBackslash(Folder) + 'FastRec-Recorder.exe"') then begin
    RemoveTaskAsAdmin(Folder);
    if HasTask(Folder) then begin
      if Before = '' then
        RegDeleteValue(HKCU, RunKey, StartName)
      else
        RegWriteStringValue(HKCU, RunKey, StartName, Before);
    end;
  end;
end;

{ ---- Setup ---- }

function InitializeSetup: Boolean;
begin
  Result := False;
  if ParamStr(1) = RemovesTask then
    RemoveTask(ParamStr(2))
  else if CheckForMutexes(SetupRuns) then
    SuppressibleMsgBox('FastRec Setup is already open.', mbInformation, MB_OK, IDOK)
  else if not FileExists(ExpandConstant('{sys}\mfplat.dll')) or not FileExists(ExpandConstant('{sys}\mfreadwrite.dll')) then
    SuppressibleMsgBox('Windows media features are missing on this PC.' + #13#10#13#10 +
      'Add the Media Feature Pack in the Windows settings under Optional features, then start Setup again.',
      mbError, MB_OK, IDOK)
  else begin
    CreateMutex(SetupRuns);
    Result := True;
  end;
end;

procedure InitializeWizard;
begin
  Updates := HasFastRec(WizardDirValue) or (CompareText(WizardDirValue, AskedFor) = 0);
  Closing := CreateOutputMarqueeProgressPage('', '');
  MakeWindow;
end;

{ Of the pages before it starts, the one that checks the folder, or for an
  update the last one. }
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := ((PageID = wpSelectDir) and Updates) or ((PageID = wpReady) and not Updates);
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  case CurPageID of
    wpSelectDir, wpReady: begin
      Problem := '';
      ShowStart;
      { FastRec asked for it, so nobody has to click. This is what a click on
        Next sends. }
      if (AskedFor <> '') and Updates and not WizardSilent then
        PostMessage(WizardForm.NextButton.Parent.Handle, WM_COMMAND, 0, WizardForm.NextButton.Handle);
    end;
    wpPreparing:
      if Problem = '' then
        ShowWork('Closing FastRec')
      else
        ShowProblem(Problem);
    wpInstalling:
      ShowWork('This takes a few seconds');
  end;
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
begin
  ShowProgress(CurProgress, MaxProgress);
end;

{ Nothing is done yet, so there is nothing to ask either. }
procedure CancelButtonClick(CurPageID: Integer; var Cancel, Confirm: Boolean);
begin
  if CurPageID <> wpInstalling then
    Confirm := False;
end;

{ Whether files can be made in the folder, or in the one it will be in. }
function CanWrite(Folder: String): Boolean;
var
  Probe: String;
begin
  while not DirExists(Folder) and (ExtractFileDir(Folder) <> Folder) do
    Folder := ExtractFileDir(Folder);
  Probe := GenerateUniqueName(Folder, '.tmp');
  Result := SaveStringToFile(Probe, '', False);
  DeleteFile(Probe);
end;

{ It is a program of its own and not closed from here, as the picture in it may
  not be saved. }
function EditsPicture: Boolean;
begin
  Result := FindWindowByWindowName('FastRec Photo') <> 0;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CanWrite(WizardDirValue) then
    Result := 'Only an administrator can change this folder. Choose another one, or right-click Setup and choose "Run as administrator".'
  else if EditsPicture then
    Result := EditorIsOpen
  else begin
    Closing.Show;
    try
      if HasTask(WizardDirValue) then
        ReplaceTask(WizardDirValue);
      if not CloseFastRec(WizardDirValue) then
        Result := StillRuns;
    finally
      Closing.Hide;
    end;
  end;
  Problem := Result;
end;

{ What the Setup of 2.5.5 and before left. }
procedure RemoveOldSetup;
begin
  if CompareText(Registered('FastRec'), ExpandConstant('{app}')) = 0 then
    RegDeleteKeyIncludingSubkeys(HKCU, AppsKey + 'FastRec');
  DeleteFile(ExpandConstant('{app}\FastRec-Uninstall.exe'));
  DelTree(ExpandConstant('{app}\fastrec*.exe.*.replaced'), False, True, False);
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    RemoveOldSetup;
  if (CurStep = ssDone) and OpensFastRec and not CanStart then
    SuppressibleMsgBox('FastRec is installed. You can open it now.', mbInformation, MB_OK, IDOK);
end;

{ ---- Removing FastRec ---- }

function IsOurs(Command: String): Boolean;
begin
  Result := IsIn(ExpandConstant('{app}'), Command);
end;

{ What FastRec itself put into Windows, if it was the one in this folder. }
procedure ForgetInWindows;
var
  Command: String;
begin
  if RegQueryStringValue(HKCU, RunKey, StartName, Command) and IsOurs(Command) then
    RegDeleteValue(HKCU, RunKey, StartName);
  if RegQueryStringValue(HKCU, 'Software\Classes\FastRec.Screenshot\shell\open\command', '', Command) and IsOurs(Command) then begin
    RegDeleteValue(HKCU, 'Software\RegisteredApplications', 'FastRec');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\FastRec');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Classes\FastRec.Screenshot');
  end;
end;

{ Whether the clips are in there as well. No other folder is in the settings. }
function HoldsClips(Data: String): Boolean;
var
  Lines: TArrayOfString;
  I: Integer;
begin
  Result := False;
  if LoadStringsFromFile(Data + 'settings.toml', Lines) or LoadStringsFromFile(Data + 'config.toml', Lines) then
    for I := 0 to GetArrayLength(Lines) - 1 do begin
      StringChangeEx(Lines[I], '\\', '\', True);
      StringChangeEx(Lines[I], '/', '\', True);
      if Pos(Lowercase(RemoveBackslash(Data)), Lowercase(Lines[I])) > 0 then
        Result := True;
    end;
end;

{ Only what FastRec made. }
procedure ForgetSettings;
var
  Data: String;
  Names: TArrayOfString;
  I: Integer;
begin
  Data := ExpandConstant('{userappdata}\FastRec\');
  if HoldsClips(Data) then
    exit;
  Names := StringSplit('edits|game_icons|logs|replay|small|sounds|text|updates', ['|'], stExcludeEmpty);
  for I := 0 to GetArrayLength(Names) - 1 do
    DelTree(Data + Names[I], True, True, True);
  { Of the videos in there only the compressed copies: Ace_7_10mb.mp4,
    Ace_7_10mb_720p.mp4, and Ace_7_10mb.1-1.tmp.mp4 if one was not finished. }
  Names := StringSplit('exports\*_*_*mb.mp4|exports\*_*_*mb_*.mp4|exports\*_*_*mb.*.mp4|settings.*|config.*|clips.db*|screenshots.json|snip.json|seen_version|report_id|show_screenshots|recording-folders.txt|.fullscreen_active', ['|'], stExcludeEmpty);
  for I := 0 to GetArrayLength(Names) - 1 do
    DelTree(Data + Names[I], False, True, False);
  RemoveDir(Data + 'exports');
  RemoveDir(Data);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then begin
    if EditsPicture then
      Problem := EditorIsOpen
    else if not CloseFastRec(ExpandConstant('{app}')) then
      Problem := StillRuns;
    if Problem <> '' then begin
      SuppressibleMsgBox(Problem, mbError, MB_OK, IDOK);
      Abort;
    end;
    Forgets := not UninstallSilent and (MsgBox('Keep your settings and projects for the next time?', mbConfirmation, MB_YESNO) = IDNO);
    ForgetInWindows;
  end;
  if (CurUninstallStep = usPostUninstall) and Forgets then
    ForgetSettings;
end;
