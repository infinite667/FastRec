{ The window of Setup, in the look of the app: a stopwatch on the left that runs
  while it works, and what there is to choose on the right. It covers the pages
  Inno Setup has, which go on behind it and do the work: the buttons here press
  theirs. }

const
  { The colours of the app (src/ui_kit/theme.rs), as $BBGGRR. }
  ColorBack = $1E1B0C;
  ColorSide = $141106;
  ColorDial = $292512;
  ColorDialLine = $47422A;
  ColorTick = $5D5829;
  ColorLine = $35301B;
  ColorText = $E0ECF0;
  ColorMuted = $B1B2A0;
  ColorAccent = $3880FF;
  ColorOnAccent = $080E14;

  { The choices, from top to bottom. }
  DesktopSwitch = 0;
  StartMenuSwitch = 1;
  StartupSwitch = 2;

  WindowWidth = 760;
  WindowHeight = 440;
  SideWidth = 300;
  { What is on the right. }
  RightLeft = 344;
  RightWidth = 372;

  { The stopwatch. It is drawn this much larger and scaled down, which makes its
    edges smooth. }
  Fine = 3;
  DialX = 150;
  DialY = 188;
  Seconds = 60;
  { Before it starts, the hand has just gone through these. }
  JustHappened = 12;

var
  Cover, Side, Choices, FolderLine, Facts: TPanel;
  Watch: TBitmapImage;
  Heading, Detail, FolderPath, Change: TNewStaticText;
  Go: TBitmapButton;
  Switches: array[0..2] of TBitmapButton;
  SwitchNames: array[0..2] of TNewStaticText;
  IsOn: array[0..2] of Boolean;
  { The percent the stopwatch shows. }
  DrawnTo: Integer;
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

{ A box with a tick in it. }
procedure DrawSwitch(Index: Integer);
var
  Button: TBitmapButton;
  Canvas: TCanvas;
  Size: Integer;
begin
  Button := Switches[Index];
  Size := Button.Width - 4;
  if IsOn[Index] then begin
    DrawBox(Button.Bitmap, Size, Size, Px(5), ColorAccent, ColorBack);
    Canvas := Button.Bitmap.Canvas;
    Canvas.Pen.Color := ColorOnAccent;
    Canvas.Pen.Width := Size * 4 div 9;
    Canvas.MoveTo(Size * 4 * 27 div 100, Size * 4 * 52 div 100);
    Canvas.LineTo(Size * 4 * 43 div 100, Size * 4 * 68 div 100);
    Canvas.LineTo(Size * 4 * 74 div 100, Size * 4 * 34 div 100);
    Canvas.Pen.Width := 1;
    Button.Caption := SwitchNames[Index].Caption + ', on';
  end else begin
    DrawBox(Button.Bitmap, Size, Size, Px(5), ColorDialLine, ColorBack);
    Canvas := Button.Bitmap.Canvas;
    Canvas.Brush.Color := ColorSide;
    Canvas.Pen.Color := ColorSide;
    Canvas.RoundRect(Px(2) * 4, Px(2) * 4, (Size - Px(2)) * 4, (Size - Px(2)) * 4, Px(3) * 8, Px(3) * 8);
    Button.Caption := SwitchNames[Index].Caption + ', off';
  end;
end;

{ ---- The stopwatch ---- }

function Big(Size: Integer): Integer;
begin
  Result := Px(Size * Fine);
end;

procedure Disc(Radius: Integer; Color: TColor);
begin
  Watch.Bitmap.Canvas.Brush.Color := Color;
  Watch.Bitmap.Canvas.Pen.Color := Color;
  Watch.Bitmap.Canvas.Ellipse(Big(DialX - Radius), Big(DialY - Radius), Big(DialX + Radius), Big(DialY + Radius));
end;

{ A line away from the middle, at this second. }
procedure Ray(Second: Extended; Inner, Outer, Width: Integer; Color: TColor);
var
  Turn: Extended;
  Canvas: TCanvas;
begin
  Turn := Second * 2 * Pi / Seconds;
  Canvas := Watch.Bitmap.Canvas;
  Canvas.Pen.Color := Color;
  Canvas.Pen.Width := Width;
  Canvas.MoveTo(Big(DialX) + Round(Big(Inner) * Sin(Turn)), Big(DialY) - Round(Big(Inner) * Cos(Turn)));
  Canvas.LineTo(Big(DialX) + Round(Big(Outer) * Sin(Turn)), Big(DialY) - Round(Big(Outer) * Cos(Turn)));
  Canvas.Pen.Width := 1;
end;

{ In the middle of the panel. }
procedure Words(Text, FontName: String; Size, Y: Integer; Color, Behind: TColor);
var
  Canvas: TCanvas;
begin
  Canvas := Watch.Bitmap.Canvas;
  Canvas.Font.Name := FontName;
  Canvas.Font.Height := -Big(Size);
  Canvas.Font.Color := Color;
  Canvas.Brush.Color := Behind;
  Canvas.TextOut((Big(SideWidth) - Canvas.TextWidth(Text)) div 2, Big(Y) - Canvas.TextHeight(Text) div 2, Text);
end;

{ The hand stands at Till, and the seconds from From up to it are lit. }
procedure DrawWatch(From, Till: Integer; Middle: String);
var
  I, Inner: Integer;
  Color: TColor;
  Canvas: TCanvas;
begin
  if Watch.Bitmap.Width <> Big(SideWidth) then begin
    Watch.Bitmap.Width := Big(SideWidth);
    Watch.Bitmap.Height := Big(WindowHeight);
  end;
  Canvas := Watch.Bitmap.Canvas;
  Canvas.Brush.Color := ColorSide;
  Canvas.Pen.Color := ColorSide;
  Canvas.Rectangle(0, 0, Big(SideWidth), Big(WindowHeight));
  { The button on top, and the case. }
  Canvas.Brush.Color := ColorDialLine;
  Canvas.Pen.Color := ColorDialLine;
  Canvas.Rectangle(Big(DialX - 8), Big(DialY - 132), Big(DialX + 8), Big(DialY - 110));
  Canvas.Brush.Color := ColorAccent;
  Canvas.Pen.Color := ColorAccent;
  Canvas.RoundRect(Big(DialX - 17), Big(DialY - 142), Big(DialX + 17), Big(DialY - 130), Big(6), Big(6));
  Disc(118, ColorDialLine);
  Disc(116, ColorBack);
  for I := 0 to Seconds - 1 do begin
    Inner := 97;
    if I mod 5 = 0 then
      Inner := 90;
    Color := ColorTick;
    if I mod 5 = 0 then
      Color := ColorMuted;
    if (I >= From) and (I < Till) then
      Color := ColorAccent;
    if I mod 5 = 0 then
      Ray(I, Inner, 106, Big(3), Color)
    else
      Ray(I, Inner, 106, Big(2), Color);
  end;
  Disc(78, ColorDial);
  Ray(Till, 60, 110, Big(4), ColorText);
  Words(Middle, 'Bahnschrift SemiBold', 40, DialY, ColorText, ColorDial);
  Words('FastRec', 'Bahnschrift SemiBold', 30, 350, ColorText, ColorSide);
  Words('Something happened? Press F8.', 'Segoe UI', 13, 380, ColorMuted, ColorSide);
  Watch.Invalidate;
end;

{ Before it starts: what has just happened is what a clip keeps. }
procedure RestWatch;
begin
  DrawnTo := -1;
  DrawWatch(Seconds - JustHappened, Seconds, '');
  WizardForm.WizardSmallBitmapImage.Visible := True;
end;

procedure RunWatch(Percent: Integer);
begin
  if Percent = DrawnTo then
    exit;
  DrawnTo := Percent;
  WizardForm.WizardSmallBitmapImage.Visible := False;
  DrawWatch(0, Percent * Seconds div 100, IntToStr(Percent));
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

procedure ShowChoices(Shown: Boolean);
begin
  FolderLine.Visible := Shown;
  Choices.Visible := Shown;
  Facts.Visible := False;
end;

{ Before it starts. }
procedure ShowStart;
begin
  Stopped := False;
  if Updates then begin
    Heading.Caption := 'A new FastRec is here';
    Detail.Caption := 'Version {#Version}. Your clips and settings stay as they are.';
    DrawButton(Go, 'Update now', ColorAccent, ColorOnAccent, ColorBack);
  end else begin
    Heading.Caption := 'Never miss the moment';
    Detail.Caption := 'FastRec records quietly while you play, and keeps only what you want. Version {#Version}.';
    DrawButton(Go, 'Install FastRec', ColorAccent, ColorOnAccent, ColorBack);
  end;
  Detail.Height := Px(44);
  ShowChoices(not Updates);
  Go.Visible := True;
  RestWatch;
  WizardForm.ActiveControl := Go;
end;

{ While it works. The stopwatch tells how far it is. }
procedure ShowWork(Text: String);
begin
  if Updates then
    Heading.Caption := 'Updating'
  else
    Heading.Caption := 'Setting up';
  Detail.Caption := Text;
  ShowChoices(False);
  Facts.Visible := not Updates;
  Go.Visible := False;
  RunWatch(0);
end;

procedure ShowProgress(Current, All: Integer);
begin
  if All > 0 then
    RunWatch(Round(100.0 * Current / All));
end;

{ It can't go on for this reason. }
procedure ShowProblem(Reason: String);
begin
  Stopped := True;
  Heading.Caption := 'One thing first';
  Detail.Caption := Reason;
  ShowChoices(False);
  Detail.Height := Go.Top - Detail.Top;
  DrawButton(Go, 'Try again', ColorAccent, ColorOnAccent, ColorBack);
  Go.Visible := True;
  RestWatch;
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

{ To read while it works. }
procedure AddFact(Index: Integer; Name, About: String);
begin
  AddPanel(Facts, 0, Index * 76, RightWidth, 1, ColorLine);
  AddText(Facts, Name, 'Segoe UI Semibold', 14, ColorText, 0, Index * 76 + 14, RightWidth, 22);
  AddText(Facts, About, 'Segoe UI', 13, ColorMuted, 0, Index * 76 + 37, RightWidth, 22);
end;

procedure AddSwitch(Index: Integer; Name: String);
var
  Y: Integer;
begin
  Y := Index * 34;
  SwitchNames[Index] := AddText(Choices, Name, 'Segoe UI', 14, ColorText, 32, Y + 1, RightWidth - 32, 22);
  SwitchNames[Index].OnClick := @SwitchClick;
  SwitchNames[Index].Cursor := crHand;
  Switches[Index] := AddButton(Choices, 2, Y, 20, 20);
  Switches[Index].OnClick := @SwitchClick;
  IsOn[Index] := True;
  DrawSwitch(Index);
end;

procedure MakeWindow;
begin
  WizardForm.ClientWidth := Px(WindowWidth);
  WizardForm.ClientHeight := Px(WindowHeight);

  Cover := AddPanel(WizardForm, 0, 0, WindowWidth, WindowHeight, ColorBack);
  Cover.Align := alClient;

  Side := AddPanel(Cover, 0, 0, SideWidth, WindowHeight, ColorSide);
  Watch := TBitmapImage.Create(WizardForm);
  Watch.Parent := Side;
  Watch.SetBounds(0, 0, Side.Width, Side.Height);
  Watch.Stretch := True;
  WizardForm.WizardSmallBitmapImage.Parent := Side;
  WizardForm.WizardSmallBitmapImage.BackColor := clNone;
  WizardForm.WizardSmallBitmapImage.Stretch := True;
  WizardForm.WizardSmallBitmapImage.SetBounds(Px(DialX - 44), Px(DialY - 44), Px(88), Px(88));
  WizardForm.WizardSmallBitmapImage.BringToFront;

  Heading := AddText(Cover, '', 'Bahnschrift SemiBold', 28, ColorText, RightLeft, 48, RightWidth, 36);
  Detail := AddText(Cover, '', 'Segoe UI', 14, ColorMuted, RightLeft, 92, RightWidth, 44);

  FolderLine := AddPanel(Cover, RightLeft, 158, RightWidth, 48, ColorBack);
  FolderPath := AddText(FolderLine, '', 'Segoe UI', 13, ColorText, 0, 12, RightWidth - 80, 20);
  Change := AddText(FolderLine, 'Change', 'Segoe UI Semibold', 13, ColorAccent, RightWidth - 60, 12, 60, 20);
  Change.Alignment := taRightJustify;
  Change.Cursor := crHand;
  Change.OnClick := @ChangeClick;
  AddPanel(FolderLine, 0, 0, RightWidth, 1, ColorLine);
  AddPanel(FolderLine, 0, 46, RightWidth, 1, ColorLine);
  ShowFolder;

  Choices := AddPanel(Cover, RightLeft - 2, 226, RightWidth, 3 * 34, ColorBack);
  AddSwitch(DesktopSwitch, 'Put it on my desktop');
  AddSwitch(StartMenuSwitch, 'Put it in the Start menu');
  AddSwitch(StartupSwitch, 'Be ready as soon as Windows starts');

  Facts := AddPanel(Cover, RightLeft, 158, RightWidth, 3 * 76, ColorBack);
  AddFact(0, 'F8 saves what just happened', 'In a game, in a call or on the desktop.');
  AddFact(1, 'Clips fit Discord', 'They are made small right after you save them.');
  AddFact(2, 'Your game is left alone', 'Nothing is drawn over it, and its memory is never read.');

  Go := AddButton(Cover, RightLeft, 352, RightWidth, 48);
  Go.OnClick := @GoClick;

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
