{ The drawn pages. They lie over those of Inno Setup, which still does the work: our buttons press its hidden ones. In high
  contrast nothing is drawn. All places are in points, for a window of 640 x 390, as in art/page.html. }

const
  PAGE_WIDTH = 640;
  PAGE_HEIGHT = 390;
  LAST_FRAME = 50;
  FRAME_MS = 50;
  { Blue, green, red. }
  Light = $EEF0FF;
  Pink = $AA9AFF;
  Dark = $10051C;
  Night = $0A0312;

  GWL_EXSTYLE = -20;
  WS_EX_COMPOSITED = $02000000;
  DWMWA_USE_IMMERSIVE_DARK_MODE = 20;
  HALFTONE = 4;
  SRCCOPY = $00CC0020;

var
  { Of the pictures, in percent. }
  PictureScale: Integer;
  Progress: TBitmapImage;
  Frames: array [0..LAST_FRAME] of TBitmap;
  Shown: Integer;
  WorkStarted: Cardinal;
  FolderText: TLabel;
  { While the monitor stops, this page looks like the one with the progress. }
  WaitImages: array [0..1] of TBitmapImage;
  WaitTexts: array [0..1] of TLabel;
  ProblemTitle, ProblemText: TLabel;
  Boxes: array [0..1] of TBitmapButton;
  BoxNames: array [0..1] of String;
  StartButton, BackButton, EndButton: TBitmapButton;

function DwmSetWindowAttribute(Window: HWND; Attribute: Cardinal; var Value: Integer; Size: Cardinal): HResult;
  external 'DwmSetWindowAttribute@dwmapi.dll stdcall';
function GetWindowLong(Window: HWND; Index: Integer): Integer;
  external 'GetWindowLongW@user32.dll stdcall';
function SetWindowLong(Window: HWND; Index, Value: Integer): Integer;
  external 'SetWindowLongW@user32.dll stdcall';
function SetStretchBltMode(Canvas: THandle; Mode: Integer): Integer;
  external 'SetStretchBltMode@gdi32.dll stdcall';
function StretchBlt(Target: THandle; X, Y, Width, Height: Integer; Source: THandle; FromX, FromY, FromWidth, FromHeight: Integer; Operation: Cardinal): Boolean;
  external 'StretchBlt@gdi32.dll stdcall';
function GetTickCount: Cardinal;
  external 'GetTickCount@kernel32.dll stdcall';

function IsPlain: Boolean;
begin
  Result := HighContrastActive or (ExpandConstant('{param:PLAIN|0}') = '1');
end;

procedure DarkTitle(Form: TForm);
var
  IsDark: Integer;
begin
  IsDark := 1;
  { It fails in the first versions of Windows 10, and the title stays light. }
  DwmSetWindowAttribute(Form.Handle, DWMWA_USE_IMMERSIVE_DARK_MODE, IsDark, 4);
end;

{ In the size that it has on the screen. Controls would stretch it too, but roughly. }
function Picture(const Name: String; Width, Height: Integer): TBitmap;
var
  Source: TBitmap;
begin
  Source := TBitmap.Create;
  Source.LoadFromFile(ExpandConstant('{tmp}\') + Format('%d-%s.bmp', [PictureScale, Name]));
  Width := ScaleX(Width);
  Height := ScaleY(Height);
  if (Source.Width = Width) and (Source.Height = Height) then begin
    Result := Source;
    Exit;
  end;
  Result := TBitmap.Create;
  Result.Width := Width;
  Result.Height := Height;
  SetStretchBltMode(Result.Canvas.Handle, HALFTONE);
  StretchBlt(Result.Canvas.Handle, 0, 0, Width, Height, Source.Canvas.Handle, 0, 0, Source.Width, Source.Height, SRCCOPY);
  Source.Free;
end;

function AddImage(Page: TWinControl; X, Y: Integer; Bitmap: TBitmap): TBitmapImage;
begin
  Result := TBitmapImage.Create(WizardForm);
  Result.Parent := Page;
  Result.Bitmap := Bitmap;
  Result.SetBounds(ScaleX(X), ScaleY(Y), Bitmap.Width, Bitmap.Height);
end;

function AddBackground(Page: TWinControl; const Name: String): TBitmapImage;
var
  Bitmap: TBitmap;
begin
  Bitmap := Picture(Name, PAGE_WIDTH, PAGE_HEIGHT);
  Result := AddImage(Page, 0, 0, Bitmap);
  Bitmap.Free;
end;

{ With /DMeasure the setup stops at a text that is too long for its place. }
procedure Measure(const Text: String; Needed, Place: Integer);
begin
#ifdef Measure
  Log(Format('measure: %d of %d: %s', [Needed, Place, Text]));
  if Needed > Place then
    RaiseException('Too long: ' + Text);
#endif
end;

{ Labels have no background, so the picture is seen behind them. }
function AddLabel(Page: TWinControl; X, Y, Width, Height, Size, Color: Integer; const Text: String): TLabel;
var
  Needed: Integer;
begin
  Result := TLabel.Create(WizardForm);
  Result.Parent := Page;
  Result.Font.Name := 'Segoe UI';
  Result.Font.Height := -ScaleY(Size);
  Result.Font.Color := Color;
  Result.WordWrap := True;
  Result.Width := ScaleX(Width);
  Result.Caption := Text;
  Result.AutoSize := True;
  Needed := Result.Height;
  Result.AutoSize := False;
  Result.SetBounds(ScaleX(X), ScaleY(Y), ScaleX(Width), ScaleY(Height));
  Measure(Text, Needed, Result.Height);
end;

function AddTitle(Page: TWinControl; Lines: Integer; const Text: String): TLabel;
begin
  Result := AddLabel(Page, 32, 24, 290, 40 * Lines, 29, Light, Text);
  Result.Font.Style := [fsBold];
  Result.AutoSize := True;
  Measure(Text, Result.Height, ScaleY(40 * Lines));
end;

function AddButton(Page: TWinControl; Behind: TBitmapImage; X, Y, Width, Height: Integer; const Name, Text: String; Size, Color: Integer; Click: TNotifyEvent): TBitmapButton;
var
  Bitmap: TBitmap;
begin
  Bitmap := Picture(Name, Width, Height);
  with Bitmap.Canvas do begin
    Font.Name := 'Segoe UI';
    Font.Height := -ScaleY(Size);
    Font.Color := Color;
    if Color = Dark then
      Font.Style := [fsBold];
    Brush.Style := bsClear;
    Measure(Text, TextWidth(Text) + ScaleX(16), Bitmap.Width);
    TextOut((Bitmap.Width - TextWidth(Text)) div 2, (Bitmap.Height - TextHeight(Text)) div 2 - ScaleY(1), Text);
  end;
  Result := TBitmapButton.Create(WizardForm);
  Result.Parent := Page;
  Result.Bitmap := Bitmap;
  { It has 2 pixels around the picture for the frame of the focus. }
  Result.SetBounds(ScaleX(X) - 2, ScaleY(Y) - 2, Bitmap.Width + 4, Bitmap.Height + 4);
  Result.BackColor := Behind.Bitmap.Canvas.Pixels[ScaleX(X) - 1, ScaleY(Y + Height div 2)];
  { For screen readers. }
  Result.Caption := Text;
  Result.Cursor := crHand;
  Result.OnClick := Click;
  Bitmap.Free;
end;

{ An empty text means that nothing is wrong yet. }
procedure ShowProblem(const Text: String);
var
  Index: Integer;
begin
  for Index := 0 to 1 do begin
    WaitImages[Index].Visible := Text = '';
    WaitTexts[Index].Visible := Text = '';
  end;
  ProblemTitle.Visible := Text <> '';
  ProblemText.Visible := Text <> '';
  ProblemText.Caption := Text;
  BackButton.Visible := Text <> '';
end;

procedure PressNext(Sender: TObject);
begin
  WizardForm.NextButton.OnClick(WizardForm.NextButton);
end;

procedure PressBack(Sender: TObject);
begin
  WizardForm.BackButton.OnClick(WizardForm.BackButton);
end;

{ The end without the editor. The cross of the window does nothing there. }
procedure PressClose(Sender: TObject);
begin
  WizardForm.RunList.Checked[0] := False;
  PressNext(Sender);
end;

procedure ShowFolder;
begin
  FolderText.Caption := MinimizePathName(WizardForm.DirEdit.Text, FolderText.Font, FolderText.Width);
  FolderText.Hint := WizardForm.DirEdit.Text;
end;

procedure ChangeFolder(Sender: TObject);
var
  Path: String;
begin
  Path := WizardForm.DirEdit.Text;
  if PickFolder(Path) then begin
    WizardForm.DirEdit.Text := Path;
    ShowFolder;
  end;
end;

procedure ShowBox(Index: Integer);
var
  Name, State: String;
  Bitmap: TBitmap;
begin
  if Settings.Values[Index] then begin
    Name := 'on';
    State := CustomMessage('IsOn');
  end else begin
    Name := 'off';
    State := CustomMessage('IsOff');
  end;
  Bitmap := Picture(Name, 16, 16);
  Boxes[Index].Bitmap := Bitmap;
  Bitmap.Free;
  Boxes[Index].Caption := BoxNames[Index] + ': ' + State;
end;

procedure Toggle(Sender: TObject);
var
  Index: Integer;
begin
  Index := TControl(Sender).Tag;
  Settings.Values[Index] := not Settings.Values[Index];
  ShowBox(Index);
end;

procedure AddBox(Page: TWinControl; Behind: TBitmapImage; Index, Y: Integer; const Text: String; CanChange: Boolean);
var
  Name: TLabel;
begin
  BoxNames[Index] := Text;
  Boxes[Index] := AddButton(Page, Behind, 32, Y, 16, 16, 'off', '', 10, Light, @Toggle);
  Boxes[Index].Tag := Index;
  Boxes[Index].Enabled := CanChange;
  ShowBox(Index);
  Name := AddLabel(Page, 56, Y - 2, 256, 20, 14, Light, Text);
  Name.Tag := Index;
  if CanChange then begin
    Name.Cursor := crHand;
    Name.OnClick := @Toggle;
  end else
    Name.Font.Color := Pink;
end;

{ The drawn buttons know only Space. }
procedure PressEnter(Sender: TObject; var Key: Char);
var
  Control: TWinControl;
begin
  Control := WizardForm.ActiveControl;
  if (Key = #13) and (Control is TBitmapButton) then begin
    Key := #0;
    TBitmapButton(Control).OnClick(Control);
  end;
end;

{ Out of sight. They still do the work. }
procedure HideButtons;
begin
  WizardForm.NextButton.Left := -ScaleX(500);
  WizardForm.BackButton.Left := -ScaleX(500);
  WizardForm.CancelButton.Left := -ScaleX(500);
  { Or Enter would press it, whatever has the focus. }
  WizardForm.NextButton.Default := False;
end;

procedure DrawPages(IsUpdate, CanAutostart: Boolean);
var
  Page: TWinControl;
  Behind: TBitmapImage;
  Text: String;
  Index: Integer;
  Bitmap: TBitmap;
begin
  if ScaleX(100) <= 100 then
    PictureScale := 100
  else if ScaleX(100) <= 150 then
    PictureScale := 150
  else
    PictureScale := 200;
  ExtractTemporaryFiles(Format('{tmp}\%d-*.bmp', [PictureScale]));

  with WizardForm do begin
    ClientWidth := ScaleX(PAGE_WIDTH);
    ClientHeight := ScaleY(PAGE_HEIGHT);
    OuterNotebook.SetBounds(0, 0, ClientWidth, ClientHeight);
    InnerNotebook.SetBounds(0, 0, ClientWidth, ClientHeight);
    Color := Night;
    MainPanel.Visible := False;
    WizardBitmapImage.Visible := False;
    WizardBitmapImage2.Visible := False;
    WelcomeLabel1.Visible := False;
    WelcomeLabel2.Visible := False;
    StatusLabel.Visible := False;
    FilenameLabel.Visible := False;
    ProgressGauge.Visible := False;
    FinishedHeadingLabel.Visible := False;
    FinishedLabel.Visible := False;
    NextButton.TabStop := False;
    BackButton.TabStop := False;
    CancelButton.TabStop := False;
    KeyPreview := True;
    OnKeyPress := @PressEnter;
  end;
  HideButtons;
  DarkTitle(WizardForm);
  { Windows shows the window only when all of it is painted, so nothing flickers. }
  SetWindowLong(WizardForm.Handle, GWL_EXSTYLE, GetWindowLong(WizardForm.Handle, GWL_EXSTYLE) or WS_EX_COMPOSITED);

  Page := WizardForm.WelcomePage;
  Behind := AddBackground(Page, 'start');
  AddTitle(Page, 2, CustomMessage('StartTitle'));
  AddLabel(Page, 32, 161, 160, 18, 13, Pink, CustomMessage('Folder'));
  if not IsUpdate then
    AddButton(Page, Behind, 232, 158, 80, 24, 'change', CustomMessage('Change'), 12, Light, @ChangeFolder);
  AddImage(Page, 32, 190, Picture('folder', 280, 32));
  FolderText := AddLabel(Page, 40, 197, 264, 18, 13, Light, '');
  FolderText.WordWrap := False;
  FolderText.ShowAccelChar := False;
  FolderText.ShowHint := True;
  ShowFolder;
  if CanAutostart then
    Text := CustomMessage('Autostart')
  else
    Text := CustomMessage('AutostartIsOff');
  AddBox(Page, Behind, 0, 242, Text, CanAutostart);
  AddBox(Page, Behind, 1, 274, CustomMessage('Shortcut'), True);
  if IsUpdate then
    Text := CustomMessage('Update')
  else
    Text := CustomMessage('Install');
  StartButton := AddButton(Page, Behind, 32, 318, 160, 40, 'go', Text, 15, Dark, @PressNext);

  Page := WizardForm.PreparingPage;
  Behind := AddBackground(Page, 'start');
  ProblemTitle := AddTitle(Page, 1, CustomMessage('ProblemTitle'));
  ProblemText := AddLabel(Page, 32, 72, 270, 160, 14, Light, '');
  BackButton := AddButton(Page, Behind, 32, 318, 160, 40, 'go', CustomMessage('Back'), 15, Dark, @PressBack);
  WaitImages[0] := AddBackground(Page, 'work');
  Bitmap := Picture('p00', 232, 136);
  WaitImages[1] := AddImage(Page, 380, 108, Bitmap);
  Bitmap.Free;
  WaitTexts[0] := AddTitle(Page, 1, CustomMessage('WorkTitle'));
  WaitTexts[1] := AddLabel(Page, 32, 72, 270, 40, 14, Light, CustomMessage('WorkText'));
  ShowProblem('');

  Page := WizardForm.InstallingPage;
  AddBackground(Page, 'work');
  AddTitle(Page, 1, CustomMessage('WorkTitle'));
  AddLabel(Page, 32, 72, 270, 40, 14, Light, CustomMessage('WorkText'));
  for Index := 0 to LAST_FRAME do
    Frames[Index] := Picture(Format('p%.2d', [Index]), 232, 136);
  Progress := AddImage(Page, 380, 108, Frames[0]);

  Page := WizardForm.FinishedPage;
  Behind := AddBackground(Page, 'end');
  AddTitle(Page, 1, CustomMessage('EndTitle'));
  AddLabel(Page, 32, 72, 270, 40, 14, Light, CustomMessage('EndText'));
  EndButton := AddButton(Page, Behind, 32, 318, 160, 40, 'go', CustomMessage('OpenEditor'), 15, Dark, @PressNext);
  AddButton(Page, Behind, 208, 326, 80, 24, 'change', CustomMessage('Close'), 12, Light, @PressClose);
end;

procedure ShowDrawnPage(PageID: Integer);
var
  Text: String;
begin
  { Setup shows this page before PrepareToInstall, and again if there is a problem, which can also be one of its own. }
  if PageID = wpPreparing then begin
    if WizardForm.PreparingErrorBitmapImage.Visible then begin
      Text := Problem;
      if Text = '' then
        Text := WizardForm.PreparingLabel.Caption;
    end;
    ShowProblem(Text);
  end;
  { Setup places them again on each page. }
  HideButtons;
  { They belong to Inno Setup and come back when it has something to say. }
  WizardForm.PreparingLabel.Visible := False;
  WizardForm.PreparingMemo.Visible := False;
  WizardForm.PreparingErrorBitmapImage.Visible := False;
  WizardForm.PreparingYesRadio.Visible := False;
  WizardForm.PreparingNoRadio.Visible := False;
  WizardForm.RunList.Visible := False;
  if WizardSilent then
    Exit;
  case PageID of
    wpWelcome: WizardForm.ActiveControl := StartButton;
    wpPreparing:
      if BackButton.Visible then
        WizardForm.ActiveControl := BackButton;
    wpFinished: WizardForm.ActiveControl := EndButton;
  end;
end;

{ Every step can be read, also when the files are there at once. An update does not wait for that. }
procedure ShowProgress(Percent: Integer);
var
  Wanted, InTime: Integer;
begin
  if WorkStarted = 0 then
    WorkStarted := GetTickCount;
  Wanted := Percent * LAST_FRAME div 100;
  if not WizardSilent then begin
    InTime := (GetTickCount - WorkStarted) div FRAME_MS;
    if Wanted > InTime then
      Wanted := InTime;
  end;
  if Wanted > Shown then begin
    Shown := Wanted;
    Progress.Bitmap := Frames[Shown];
    WizardForm.Update;
  end;
end;

procedure FinishProgress;
begin
  ShowProgress(100);
  while Shown < LAST_FRAME do begin
    Sleep(FRAME_MS div 2);
    ShowProgress(100);
  end;
end;

procedure DrawUninstall;
begin
  with UninstallProgressForm do begin
    Color := Night;
    Font.Color := Light;
    MainPanel.Color := Night;
    InnerPage.Color := Night;
    InstallingPage.Color := Night;
    PageNameLabel.Font.Color := Light;
    PageDescriptionLabel.Font.Color := Pink;
    StatusLabel.Font.Color := Light;
    Bevel.Visible := False;
  end;
  DarkTitle(UninstallProgressForm);
end;
