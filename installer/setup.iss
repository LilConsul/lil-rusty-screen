; The installer, for Inno Setup. `xtask/src/package.rs` passes Version, Programs, Pictures and Output.

#if Ver < EncodeVer(6, 7, 1)
  #error Update Inno Setup: winget upgrade JRSoftware.InnoSetup
#endif

#define Name "lil-rusty-screen"
#define Monitor "lil-rusty-screen-monitor.exe"
#define Editor "lil-rusty-screen-editor.exe"
#define Id "{A21AAAB4-7D6C-4B69-9C0B-6D1E0E2C8F53}"
#define CurrentVersion "Software\Microsoft\Windows\CurrentVersion"
#define Needed (FileSize(Programs + "\" + Monitor) + FileSize(Programs + "\" + Editor)) / 1024

[Setup]
; Windows and later versions know the program by this id: never change it.
AppId={{#Id}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=LilConsul
AppPublisherURL=https://github.com/LilConsul/lil-rusty-screen
AppSupportURL=https://github.com/LilConsul/lil-rusty-screen/issues
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
; An update goes to the folder that the user chose at first.
DisableDirPage=auto
DisableWelcomePage=no
DisableProgramGroupPage=yes
DisableReadyPage=yes
; By the language of Windows.
ShowLanguageDialog=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; The user closes the editor, which may have unsaved changes. The code below stops the monitor.
AppMutex=Local\lil-rusty-screen-editor-open
CloseApplications=no
SetupIconFile=setup.ico
UninstallDisplayIcon={app}\{#Editor}
OutputDir={#Output}
OutputBaseFilename={#Name}-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
; Without a style: those of Inno Setup also paint over the folder window of Windows.
WizardStyle=modern light

#include "texts.iss"

[Files]
; First and together, because the code needs them before the others.
Source: "{#Pictures}\100-*.bmp"; Flags: dontcopy
Source: "{#Pictures}\150-*.bmp"; Flags: dontcopy
Source: "{#Pictures}\200-*.bmp"; Flags: dontcopy
Source: "{#Programs}\{#Monitor}"; DestDir: "{app}"; Flags: ignoreversion solidbreak
Source: "{#Programs}\{#Editor}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Editor}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#Editor}"; Check: WantsShortcut

[Run]
Filename: "{app}\{#Monitor}"; Flags: nowait; Check: WasStopped
Filename: "{app}\{#Editor}"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall; Check: OpensEditor

[Code]
const
  { The exit codes of the monitor's --stop. }
  Stopped = 0;
  NotRunning = 3;

var
  MonitorWasStopped: Boolean;
  IsInstalled: Boolean;
  { Where the programs are. Not known at the end if the setup stops early. }
  Folder: String;
  { Start with Windows, and a shortcut on the desktop. The drawn check boxes only show and change these values. }
  Settings: TInputOptionWizardPage;
  { False if it is off in Task Manager, and only that can turn it on again. }
  CanAutostart: Boolean;
  IsUpdate: Boolean;
  { Decided once: high contrast can be switched while the window is open. }
  IsDrawn: Boolean;
  HadShortcut: Boolean;
  { Why PrepareToInstall refused. }
  Problem: String;

#include "folder.iss"
#include "look.iss"

function WasStopped: Boolean;
begin
  Result := MonitorWasStopped;
end;

{ Whether no monitor runs any more. It is never killed: the display would keep the last picture. }
function StopMonitor(const Program_: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(Program_, '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code)
    and ((Code = Stopped) or (Code = NotRunning));
  if Result and (Code = Stopped) then
    MonitorWasStopped := True;
end;

{ The program that started this update and wants to come back. Empty if it was not the editor. }
function UpdatedEditor: String;
begin
  Result := ExpandConstant('{param:EDITOR}');
end;

{ An update from the menu next to the clock does not open the editor. }
function OpensEditor: Boolean;
begin
  Result := not WizardSilent or (UpdatedEditor <> '');
end;

{ Whether the file can be replaced: a program lives a little longer than its mutex. }
function IsFree(const File: String): Boolean;
var
  Attempt: Integer;
  Stream: TFileStream;
begin
  Result := not FileExists(File);
  for Attempt := 1 to 60 do
  begin
    if Result then
      Exit;
    try
      Stream := TFileStream.Create(File, fmOpenReadWrite or fmShareExclusive);
      Stream.Free;
      Result := True;
    except
      Sleep(250);
    end;
  end;
end;

{ How the editor writes it too. It adds --data for another folder with settings. }
function AutostartCommand(const Folder: String): String;
begin
  Result := '"' + Folder + '\{#Monitor}"';
end;

{ A copy in another folder may have its own. }
function HasAutostart(const Folder: String): Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKCU, '{#CurrentVersion}\Run', '{#Name}', Command)
    and (Pos(Lowercase(AutostartCommand(Folder)), Lowercase(Command)) = 1);
end;

function IsOffInTaskManager: Boolean;
var
  Approved: AnsiString;
begin
  { Odd means off; the rest is the time of it. }
  { Without the entry it is a rest of an earlier installation. }
  Result := RegValueExists(HKCU, '{#CurrentVersion}\Run', '{#Name}')
    and RegQueryBinaryValue(HKCU, '{#CurrentVersion}\Explorer\StartupApproved\Run', '{#Name}', Approved)
    and (Length(Approved) > 0) and (Ord(Approved[1]) mod 2 = 1);
end;

procedure SetAutostart(const Folder: String; IsOn: Boolean);
begin
  if IsOn = HasAutostart(Folder) then
    Exit;
  RegDeleteValue(HKCU, '{#CurrentVersion}\Explorer\StartupApproved\Run', '{#Name}');
  if IsOn then
    RegWriteStringValue(HKCU, '{#CurrentVersion}\Run', '{#Name}', AutostartCommand(Folder))
  else
    RegDeleteValue(HKCU, '{#CurrentVersion}\Run', '{#Name}');
end;

function ShortcutFile: String;
begin
  Result := ExpandConstant('{autodesktop}\{#Name}.lnk');
end;

function WantsShortcut: Boolean;
begin
  Result := Settings.Values[1];
end;

procedure InitializeWizard;
begin
  IsDrawn := not IsPlain;
  IsUpdate := RegValueExists(HKA, '{#CurrentVersion}\Uninstall\{#Id}_is1', 'Inno Setup: App Path');
  CanAutostart := not IsOffInTaskManager;
  Settings := CreateInputOptionPage(wpSelectDir, CustomMessage('Settings'), CustomMessage('SettingsText'), '', False, False);
  if CanAutostart then
    Settings.Add(CustomMessage('Autostart'))
  else
    Settings.Add(CustomMessage('AutostartIsOff'));
  Settings.Add(CustomMessage('Shortcut'));
  Settings.Values[0] := CanAutostart and (not IsUpdate or HasAutostart(WizardDirValue));
  HadShortcut := IsUpdate and FileExists(ShortcutFile);
  Settings.Values[1] := HadShortcut;
  Settings.CheckListBox.ItemEnabled[0] := CanAutostart;
  if IsDrawn then
    DrawPages(IsUpdate, CanAutostart);
end;

{ The drawn first page has the folder and the settings. }
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := IsDrawn and ((PageID = wpSelectDir) or (PageID = Settings.ID));
end;

{ Setup checks only what is chosen on its own page. }
function CanUseFolder(const Path: String): Boolean;
var
  Free, All: Int64;
begin
  Result := False;
  if FileExists(AddBackslash(Path) + 'portable.txt') then
    MsgBox(CustomMessage('FolderIsPortable'), mbError, MB_OK)
  else if not IsDrawn then
    Result := True
  else if Length(Path) > 240 then
    MsgBox(SetupMessage(msgDirNameTooLong), mbError, MB_OK)
  else if GetSpaceOnDisk64(ExtractFileDrive(Path), Free, All) and (Free div 1024 < {#Needed}) then
    MsgBox(FmtMessage(SetupMessage(msgDiskSpaceWarning), ['{#Needed}', IntToStr(Free div 1024)]), mbError, MB_OK)
  else
    Result := not DirExists(Path)
      or (MsgBox(FmtMessage(SetupMessage(msgDirExists), [Path]), mbConfirmation, MB_YESNO) = IDYES);
end;

function NextButtonClick(PageID: Integer): Boolean;
begin
  Result := True;
  if not IsUpdate and not WizardSilent
    and ((IsDrawn and (PageID = wpWelcome)) or (not IsDrawn and (PageID = wpSelectDir))) then
    Result := CanUseFolder(WizardDirValue);
end;

procedure CurPageChanged(PageID: Integer);
begin
  if IsDrawn then
    ShowDrawnPage(PageID)
  else if PageID = Settings.ID then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;

procedure CurInstallProgressChanged(Done, All: Integer);
begin
  if IsDrawn and (All > 0) then
    ShowProgress(Done div (All div 100 + 1));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Problem := '';
  Folder := ExpandConstant('{app}');
  { The new one, because an old installation may be missing or broken. }
  ExtractTemporaryFile('{#Monitor}');
  if not StopMonitor(ExpandConstant('{tmp}\{#Monitor}')) then
    Result := CustomMessage('MonitorRuns')
  else if not IsFree(Folder + '\{#Monitor}') or not IsFree(Folder + '\{#Editor}') then
    Result := CustomMessage('FilesInUse');
  Problem := Result;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then
    Exit;
  IsInstalled := True;
  { An update from the program keeps what is set. }
  if not WizardSilent then begin
    if CanAutostart then
      SetAutostart(Folder, Settings.Values[0]);
    if HadShortcut and not WantsShortcut then
      DeleteFile(ShortcutFile);
  end;
  if IsDrawn then
    FinishProgress;
end;

{ After a failure, what ran before runs again. The programs then tell about it. }
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if IsInstalled then
    Exit;
  if MonitorWasStopped then
    Exec(Folder + '\{#Monitor}', '', '', SW_HIDE, ewNoWait, Code);
  if UpdatedEditor <> '' then
    Exec(UpdatedEditor, '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and not StopMonitor(ExpandConstant('{app}\{#Monitor}')) do
    Result := SuppressibleMsgBox(
      CustomMessage('RemoveMonitorRuns'),
      mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

procedure InitializeUninstallProgressForm;
begin
  if not IsPlain then
    DrawUninstall;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    SetAutostart(ExpandConstant('{app}'), False);
end;
