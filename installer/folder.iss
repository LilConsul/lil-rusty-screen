{ The folder window of Explorer. The one of Inno Setup is the small tree of old Windows versions. }

type
  { What has no parameters here is never called. It only holds the place. }
  IShellItem = interface(IUnknown)
    '{43826D1E-E718-42EE-BC55-A1E261C37BFE}'
    procedure BindToHandler;
    procedure GetParent;
    function GetDisplayName(Kind: Cardinal; out Name: Cardinal): HResult;
  end;

  IFileDialog = interface(IUnknown)
    '{42F85136-DB7E-439C-85F1-E4075D135FC8}'
    function Show(Owner: HWND): HResult;
    procedure SetFileTypes;
    procedure SetFileTypeIndex;
    procedure GetFileTypeIndex;
    procedure Advise;
    procedure Unadvise;
    function SetOptions(Options: Cardinal): HResult;
    function GetOptions(out Options: Cardinal): HResult;
    procedure SetDefaultFolder;
    function SetFolder(Item: IShellItem): HResult;
    procedure GetFolder;
    procedure GetCurrentSelection;
    procedure SetFileName;
    procedure GetFileName;
    function SetTitle(Title: String): HResult;
    procedure SetOkButtonLabel;
    procedure SetFileNameLabel;
    function GetResult(out Item: IShellItem): HResult;
  end;

const
  FOS_NOCHANGEDIR = $8;
  FOS_PICKFOLDERS = $20;
  FOS_FORCEFILESYSTEM = $40;
  SIGDN_FILESYSPATH = $80058000;
  LONGEST_PATH = 32767;

function SHCreateItemFromParsingName(Path: String; Context: Cardinal; const Id: TGUID; out Item: IShellItem): HResult;
  external 'SHCreateItemFromParsingName@shell32.dll stdcall';
function CopyText(Target: String; Source: Cardinal; Size: Integer): Cardinal;
  external 'lstrcpynW@kernel32.dll stdcall';
procedure CoTaskMemFree(Memory: Cardinal);
  external 'CoTaskMemFree@ole32.dll stdcall';

{ Our name at the end, once: uninstalling must never be about a folder with other files. }
function WithName(const Path: String): String;
begin
  Result := RemoveBackslashUnlessRoot(Path);
  if CompareText(ExtractFileName(Result), '{#Name}') <> 0 then
    Result := AddBackslash(Result) + '{#Name}';
end;

{ False if the user changed their mind. }
function PickFolder(var Path: String): Boolean;
var
  Dialog: IFileDialog;
  Item: IShellItem;
  Start, Text: String;
  Options, Memory: Cardinal;
begin
  Result := False;
  Dialog := IFileDialog(CreateComObject(StringToGUID('{DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}')));
  OleCheck(Dialog.GetOptions(Options));
  OleCheck(Dialog.SetOptions(Options or FOS_PICKFOLDERS or FOS_FORCEFILESYSTEM or FOS_NOCHANGEDIR));
  Start := Path;
  while not DirExists(Start) and (ExtractFileDir(Start) <> Start) do
    Start := ExtractFileDir(Start);
  if SHCreateItemFromParsingName(Start, 0, StringToGUID('{43826D1E-E718-42EE-BC55-A1E261C37BFE}'), Item) = 0 then
    Dialog.SetFolder(Item);
  Dialog.SetTitle(CustomMessage('ChooseFolder'));
  if Dialog.Show(WizardForm.Handle) <> 0 then
    Exit;
  OleCheck(Dialog.GetResult(Item));
  OleCheck(Item.GetDisplayName(SIGDN_FILESYSPATH, Memory));
  SetLength(Text, LONGEST_PATH);
  CopyText(Text, Memory, LONGEST_PATH);
  CoTaskMemFree(Memory);
  Path := WithName(Copy(Text, 1, Pos(#0, Text) - 1));
  Result := True;
end;
