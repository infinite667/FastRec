{ The window of Setup, in the look of the app. It covers the pages Inno Setup has,
  which go on behind it and do the work: the buttons here press theirs. }

const
  { The colours of the app (src/ui_kit/theme.rs), as $BBGGRR. }
  ColorBack = $1E1B0C;
  ColorCard = $292512;
  ColorLine = $35301B;
  ColorButton = $4B452A;
  ColorText = $E0ECF0;
  ColorMuted = $B1B2A0;
  ColorAccent = $3880FF;
  ColorOnAccent = $080E14;
  ColorOff = $433E23;
  ColorOffKnob = $B1B2A0;

  { The switches, from top to bottom. }
  DesktopSwitch = 0;
  StartMenuSwitch = 1;
  StartupSwitch = 2;

  WindowWidth = 440;
  CardLeft = 24;
  CardWidth = 392;

var
  Cover, FolderCard, SwitchCard, Track, Fill: TPanel;
  Heading, Detail, FolderPath: TNewStaticText;
  Change, Go: TBitmapButton;
  Switches: array[0..2] of TBitmapButton;
  SwitchNames: array[0..2] of TNewStaticText;
  IsOn: array[0..2] of Boolean;
  { It stopped, and the button leads back to the start. }
  Stopped: Boolean;

{ Sizes are given as they are at 100 %. }
function Px(Size: Integer): Integer;
begin
  Result := Size * WizardForm.Font.PixelsPerInch div 96;
end;

{ ---- Drawing ---- }

{ Four times as large, as scaling it down makes the edges smooth. }
procedure DrawBox(Picture: TBitmap; Width, Height, Radius: Integer; Color, Behind: TColor);
begin
  Picture.Width := Width * 4;
  Picture.Height := Height * 4;
  Picture.Canvas.Brush.Color := Behind;
  Picture.Canvas.Pen.Color := Behind;
  Picture.Canvas.Rectangle(0, 0, Width * 4, Height * 4);
  Picture.Canvas.Brush.Color := Color;
  Picture.Canvas.Pen.Color := Color;
  Picture.Canvas.RoundRect(0, 0, Width * 4, Height * 4, Radius * 8, Radius * 8);
end;

{ The outer two pixels of a button are for the frame the keyboard shows. }
procedure DrawButton(Button: TBitmapButton; Text: String; Color, TextColor, Behind: TColor);
var
  Width, Height: Integer;
  Canvas: TCanvas;
begin
  Width := Button.Width - 4;
  Height := Button.Height - 4;
  DrawBox(Button.Bitmap, Width, Height, Px(8), Color, Behind);
  Canvas := Button.Bitmap.Canvas;
  Canvas.Font.Name := 'Segoe UI Semibold';
  Canvas.Font.Height := -Px(14) * 4;
  Canvas.Font.Color := TextColor;
  Canvas.TextOut((Width * 4 - Canvas.TextWidth(Text)) div 2, (Height * 4 - Canvas.TextHeight(Text)) div 2, Text);
  Button.Caption := Text;
end;

procedure DrawSwitch(Index: Integer);
var
  Button: TBitmapButton;
  Width, Height, Gap, Left: Integer;
begin
  Button := Switches[Index];
  Width := Button.Width - 4;
  Height := Button.Height - 4;
  Gap := Px(3) * 4;
  if IsOn[Index] then begin
    DrawBox(Button.Bitmap, Width, Height, Height div 2, ColorAccent, ColorCard);
    Button.Bitmap.Canvas.Brush.Color := ColorOnAccent;
    Button.Bitmap.Canvas.Pen.Color := ColorOnAccent;
    Left := (Width - Height) * 4 + Gap;
    Button.Caption := SwitchNames[Index].Caption + ', on';
  end else begin
    DrawBox(Button.Bitmap, Width, Height, Height div 2, ColorOff, ColorCard);
    Button.Bitmap.Canvas.Brush.Color := ColorOffKnob;
    Button.Bitmap.Canvas.Pen.Color := ColorOffKnob;
    Left := Gap;
    Button.Caption := SwitchNames[Index].Caption + ', off';
  end;
  Button.Bitmap.Canvas.Ellipse(Left, Gap, Left + Height * 4 - Gap * 2, Height * 4 - Gap);
end;

{ ---- What is on it ---- }

function AddPanel(Parent: TWinControl; X, Y, Width, Height: Integer; Color: TColor): TPanel;
begin
  Result := TPanel.Create(WizardForm);
  Result.Parent := Parent;
  Result.StyleElements := [];
  Result.ParentBackground := False;
  Result.BevelOuter := bvNone;
  Result.Color := Color;
  Result.SetBounds(Px(X), Px(Y), Px(Width), Px(Height));
end;

function AddCard(Y, Height: Integer): TPanel;
var
  Picture: TBitmapImage;
begin
  Result := AddPanel(Cover, CardLeft, Y, CardWidth, Height, ColorCard);
  Picture := TBitmapImage.Create(WizardForm);
  Picture.Parent := Result;
  Picture.SetBounds(0, 0, Result.Width, Result.Height);
  Picture.Stretch := True;
  DrawBox(Picture.Bitmap, Result.Width, Result.Height, Px(10), ColorCard, ColorBack);
end;

function AddText(Parent: TPanel; Text, FontName: String; Size: Integer; Color: TColor; X, Y, Width, Height: Integer): TNewStaticText;
begin
  Result := TNewStaticText.Create(WizardForm);
  Result.Parent := Parent;
  Result.StyleElements := [];
  Result.AutoSize := False;
  Result.ShowAccelChar := False;
  Result.WordWrap := True;
  Result.Font.Name := FontName;
  Result.Font.Height := -Px(Size);
  Result.Font.Color := Color;
  Result.Color := Parent.Color;
  Result.Caption := Text;
  Result.SetBounds(Px(X), Px(Y), Px(Width), Px(Height));
end;

function AddButton(Parent: TPanel; X, Y, Width, Height: Integer): TBitmapButton;
begin
  Result := TBitmapButton.Create(WizardForm);
  Result.Parent := Parent;
  Result.SetBounds(Px(X) - 2, Px(Y) - 2, Px(Width) + 4, Px(Height) + 4);
  Result.Stretch := True;
  Result.Cursor := crHand;
end;

{ ---- What it shows ---- }

procedure ShowFolder;
begin
  FolderPath.Caption := MinimizePathName(WizardDirValue, FolderPath.Font, FolderPath.Width);
end;

{ Before it starts. }
procedure ShowStart;
begin
  Stopped := False;
  if Updates then begin
    Heading.Caption := 'Update FastRec';
    Detail.Caption := 'Version {#Version}' + #13#10 + 'Your clips and settings stay.';
    DrawButton(Go, 'Update', ColorAccent, ColorOnAccent, ColorBack);
  end else begin
    Heading.Caption := 'Install FastRec';
    Detail.Caption := 'Version {#Version}';
    DrawButton(Go, 'Install', ColorAccent, ColorOnAccent, ColorBack);
  end;
  Detail.Height := Px(38);
  FolderCard.Visible := not Updates;
  SwitchCard.Visible := not Updates;
  SwitchCard.Enabled := True;
  Change.Visible := True;
  Track.Visible := False;
  Go.Visible := True;
  WizardForm.ActiveControl := Go;
end;

{ While it works. The bar is where the button was. }
procedure ShowWork(Text: String);
begin
  if Updates then
    Heading.Caption := 'Updating FastRec'
  else
    Heading.Caption := 'Installing FastRec';
  Detail.Caption := Text;
  SwitchCard.Enabled := False;
  Change.Visible := False;
  Go.Visible := False;
  Fill.Width := 0;
  Track.Visible := True;
end;

procedure ShowProgress(Current, All: Integer);
begin
  if All > 0 then
    Fill.Width := Round(Track.Width * 1.0 * Current / All);
end;

{ It can't go on for this reason. }
procedure ShowProblem(Reason: String);
begin
  Stopped := True;
  if Updates then
    Heading.Caption := 'FastRec can''t be updated yet'
  else
    Heading.Caption := 'FastRec can''t be installed yet';
  Detail.Caption := Reason;
  FolderCard.Visible := False;
  SwitchCard.Visible := False;
  Detail.Height := Go.Top - Detail.Top;
  Track.Visible := False;
  DrawButton(Go, 'Try again', ColorAccent, ColorOnAccent, ColorBack);
  Go.Visible := True;
  WizardForm.ActiveControl := Go;
end;

{ ---- Clicks ---- }

procedure GoClick(Sender: TObject);
begin
  if Stopped then
    WizardForm.BackButton.OnClick(WizardForm.BackButton)
  else
    WizardForm.NextButton.OnClick(WizardForm.NextButton);
end;

procedure ChangeClick(Sender: TObject);
var
  Folder: String;
begin
  Folder := WizardDirValue;
  while not DirExists(Folder) and (ExtractFileDir(Folder) <> Folder) do
    Folder := ExtractFileDir(Folder);
  if BrowseForFolder('Choose a folder for FastRec', Folder, True) then begin
    if CompareText(ExtractFileName(Folder), 'FastRec') <> 0 then
      Folder := AddBackslash(Folder) + 'FastRec';
    WizardForm.DirEdit.Text := Folder;
    ShowFolder;
  end;
end;

procedure SwitchClick(Sender: TObject);
var
  I: Integer;
begin
  for I := 0 to 2 do
    if (Sender = Switches[I]) or (Sender = SwitchNames[I]) then begin
      IsOn[I] := not IsOn[I];
      DrawSwitch(I);
    end;
end;

{ ---- Making it ---- }

procedure AddSwitch(Index: Integer; Name: String);
var
  Y: Integer;
begin
  Y := Index * 44;
  if Index > 0 then
    AddPanel(SwitchCard, 16, Y, CardWidth - 32, 1, ColorLine);
  SwitchNames[Index] := AddText(SwitchCard, Name, 'Segoe UI', 14, ColorText, 16, Y + 12, 300, 20);
  SwitchNames[Index].OnClick := @SwitchClick;
  Switches[Index] := AddButton(SwitchCard, CardWidth - 16 - 34, Y + 12, 34, 20);
  Switches[Index].OnClick := @SwitchClick;
  IsOn[Index] := True;
  DrawSwitch(Index);
end;

procedure MakeWindow;
var
  GoTop: Integer;
begin
  { An update has no choices, so it needs less room. }
  if Updates then
    GoTop := 216
  else
    GoTop := 392;
  WizardForm.ClientWidth := Px(WindowWidth);
  WizardForm.ClientHeight := Px(GoTop + 40 + 24);

  Cover := AddPanel(WizardForm, 0, 0, WindowWidth, GoTop + 40 + 24, ColorBack);
  Cover.Align := alClient;

  WizardForm.WizardSmallBitmapImage.Parent := Cover;
  WizardForm.WizardSmallBitmapImage.BackColor := clNone;
  WizardForm.WizardSmallBitmapImage.SetBounds(Px((WindowWidth - 72) div 2), Px(28), Px(72), Px(72));
  Heading := AddText(Cover, '', 'Segoe UI Semibold', 20, ColorText, CardLeft, 112, CardWidth, 28);
  Heading.Alignment := taCenter;
  Detail := AddText(Cover, '', 'Segoe UI', 13, ColorMuted, CardLeft, 142, CardWidth, 38);
  Detail.Alignment := taCenter;

  FolderCard := AddCard(180, 52);
  AddText(FolderCard, 'Folder', 'Segoe UI', 14, ColorText, 16, 7, 270, 20);
  FolderPath := AddText(FolderCard, '', 'Segoe UI', 12, ColorMuted, 16, 27, 270, 18);
  Change := AddButton(FolderCard, CardWidth - 12 - 80, 11, 80, 30);
  Change.OnClick := @ChangeClick;
  DrawButton(Change, 'Change', ColorButton, ColorText, ColorCard);
  ShowFolder;

  SwitchCard := AddCard(240, 3 * 44);
  AddSwitch(DesktopSwitch, 'Desktop shortcut');
  AddSwitch(StartMenuSwitch, 'Start menu shortcut');
  AddSwitch(StartupSwitch, 'Start with Windows');

  Go := AddButton(Cover, CardLeft, GoTop, CardWidth, 40);
  Go.OnClick := @GoClick;
  Track := AddPanel(Cover, CardLeft, GoTop + 18, CardWidth, 4, ColorOff);
  Fill := AddPanel(Track, 0, 0, 0, 4, ColorAccent);

  { The covered ones are not for the Tab key. Enter still presses Next, or Back
    where there is no Next. }
  WizardForm.DirEdit.TabStop := False;
  WizardForm.DirBrowseButton.TabStop := False;
  WizardForm.BackButton.TabStop := False;
  WizardForm.NextButton.TabStop := False;
  WizardForm.CancelButton.TabStop := False;
  WizardForm.BackButton.Default := True;
  Cover.BringToFront;
end;
