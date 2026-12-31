; The installer, for Inno Setup. `xtask/src/package.rs` passes Version, Programs and Output.

#define Name "lil-rusty-screen"
#define Monitor "lil-rusty-screen-monitor.exe"
#define Editor "lil-rusty-screen-editor.exe"
#define RunKey "Software\Microsoft\Windows\CurrentVersion\Run"

[Setup]
; Windows and later versions know the program by this id: never change it.
AppId={{A21AAAB4-7D6C-4B69-9C0B-6D1E0E2C8F53}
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
AlwaysShowDirOnReadyPage=yes
DisableWelcomePage=no
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; The user closes the editor, which may have unsaved changes. The code below stops the monitor.
AppMutex=Local\lil-rusty-screen-editor-open
CloseApplications=no
SetupIconFile=..\crates\lrs-program\icon.ico
UninstallDisplayIcon={app}\{#Editor}
OutputDir={#Output}
OutputBaseFilename={#Name}-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic
WizardSmallImageFile=..\assets\icon.png
WizardSmallImageFileDynamicDark=..\assets\icon.png
; The crab again, in the shape of the first page.
WizardImageFile=welcome.png
WizardImageFileDynamicDark=welcome.png

[Messages]
WelcomeLabel2=This installs [name/ver]: the theme editor, and the monitor that draws on your display.%n%nIt needs no administrator rights. Your themes and settings are kept in another folder, so they stay when you update or remove the program.

[Tasks]
Name: desktop; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
; First, because the code needs it before the others.
Source: "{#Programs}\{#Monitor}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\{#Editor}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\{#Editor}"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\{#Editor}"; Tasks: desktop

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

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Folder := ExpandConstant('{app}');
  { The new one, because an old installation may be missing or broken. }
  ExtractTemporaryFile('{#Monitor}');
  if not StopMonitor(ExpandConstant('{tmp}\{#Monitor}')) then
    Result := 'The monitor is still running. Choose Exit in its menu next to the clock, then go back and try again.'
  else if not IsFree(Folder + '\{#Monitor}') or not IsFree(Folder + '\{#Editor}') then
    Result := 'Another program uses the files. Close the editor, then go back and try again.';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    IsInstalled := True;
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
      'The monitor is still running. Choose Exit in its menu next to the clock, then try again.',
      mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

{ Start with Windows, unless it is for a copy in another folder. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Command: String;
begin
  if (CurUninstallStep = usUninstall)
    and RegQueryStringValue(HKCU, '{#RunKey}', '{#Name}', Command)
    and (Pos(Lowercase(ExpandConstant('"{app}\')), Lowercase(Command)) = 1) then
    RegDeleteValue(HKCU, '{#RunKey}', '{#Name}');
end;
