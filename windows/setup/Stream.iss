; Instalador unico do Stream para Windows x64. Gerado por ferramentas/pacote.ps1. Veja docs/23-windows.md.
#ifndef Payload
  #error Pass /DPayload=<absolute path to prepared Stream>
#endif

#define VersionFile FileOpen(AddBackslash(Payload) + "versao.txt")
#if VersionFile < 0
  #error Missing versao.txt
#endif
#define StreamVersion Trim(FileRead(VersionFile))
#expr FileClose(VersionFile)
#if StreamVersion == ""
  #error Empty versao.txt
#endif

#define AppIcon "Stream.ico"

[Setup]
AppId=Thize.Stream
AppName=Stream
AppVersion={#StreamVersion}
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
MinVersion=10.0
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Stream
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=no
UsePreviousAppDir=no
UninstallFilesDir={localappdata}\Programs\StreamSetup
UninstallDisplayName=Stream
UninstallDisplayIcon={app}\{#AppIcon}
SetupIconFile={#AddBackslash(Payload)}Stream.ico
OutputDir=..\..\dist\local
OutputBaseFilename=Stream-Setup-x64
Compression=lzma2/max
SolidCompression=yes
CloseApplications=no
RestartApplications=no
WizardStyle=modern
WizardSizePercent=120

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "autostart"; Description: "Abrir o Stream ao entrar no Windows"
Name: "desktopicon"; Description: "Criar atalho na área de trabalho"

[InstallDelete]
Type: files; Name: "{userstartup}\Stream.lnk"; Tasks: not autostart; Check: IsStreamLink('{userstartup}\Stream.lnk')
Type: files; Name: "{userdesktop}\Stream.lnk"; Tasks: not desktopicon; Check: IsStreamLink('{userdesktop}\Stream.lnk')

[Icons]
#define Launch "Filename: ""{app}\Iniciar.cmd""; WorkingDir: ""{app}""; IconFilename: ""{app}\" + AppIcon + """"
Name: "{userprograms}\Stream"; {#Launch}; Flags: runminimized
Name: "{userstartup}\Stream"; {#Launch}; Parameters: "--tray"; Tasks: autostart; Flags: runminimized uninsneveruninstall
Name: "{userdesktop}\Stream"; {#Launch}; Tasks: desktopicon; Flags: runminimized

[Files]
; Usados pelo assistente antes de copiar os arquivos. Precisam vir primeiro.
Source: "{#AddBackslash(Payload)}Preparar.ps1"; Flags: dontcopy noencryption
Source: "{#AddBackslash(Payload)}pacotes.txt"; Flags: dontcopy noencryption

; Never recursively package a user's directory. Identical portable files can
; be adopted while in use and must still be tracked during uninstallation.
#define TotalBytes 0
#define RelativePath ""
#define IncludeFile(str Name) RelativePath = Name, EmitFile
#sub EmitFile
  #define SourceFile AddBackslash(Payload) + RelativePath
  #expr TotalBytes = TotalBytes + FileSize(SourceFile)
[Files]
Source: "{#SourceFile}"; DestDir: "{app}\{#ExtractFileDir(RelativePath)}"; Flags: ignoreversion; Check: NeedsCopy('{#RelativePath}', '{#GetSHA256OfFile(SourceFile)}')
[UninstallDelete]
Type: files; Name: "{app}\{#RelativePath}"
#endsub

; O FFmpeg nao vai dentro do instalador: e baixado durante a instalacao.
#expr IncludeFile("launcher.exe")
#expr IncludeFile("stream.exe")
#expr IncludeFile("engine.dll")
#expr IncludeFile("vcruntime140.dll")
#expr IncludeFile("vcruntime140_1.dll")
#expr IncludeFile("msvcp140.dll")
#expr IncludeFile("Stream.ico")
#expr IncludeFile("Iniciar.cmd")
#expr IncludeFile("Preparar.cmd")
#expr IncludeFile("Preparar.ps1")
#expr IncludeFile("pacotes.txt")
#expr IncludeFile("CONTINUAR.md")
#expr IncludeFile("versao.txt")
#expr IncludeFile("native\capture.exe")
#expr IncludeFile("native\stream_video.dll")
#expr IncludeFile("native\scene.exe")

[UninstallDelete]
; Copiados pelo Preparar.ps1, fora do registro do instalador.
Type: files; Name: "{app}\native\ffmpeg.exe"
Type: files; Name: "{app}\native\ffprobe.exe"
Type: files; Name: "{app}\native\ffplay.exe"
Type: files; Name: "{app}\native\avcodec-63.dll"
Type: files; Name: "{app}\native\avdevice-63.dll"
Type: files; Name: "{app}\native\avfilter-12.dll"
Type: files; Name: "{app}\native\avformat-63.dll"
Type: files; Name: "{app}\native\avutil-61.dll"
Type: files; Name: "{app}\native\swresample-7.dll"
Type: files; Name: "{app}\native\swscale-10.dll"
Type: files; Name: "{app}\native\ffmpeg.sha256"
Type: files; Name: "{localappdata}\Programs\StreamSetup\componentes.log"
Type: dirifempty; Name: "{app}\native"
Type: dirifempty; Name: "{app}"

[Run]
Filename: "{app}\Iniciar.cmd"; WorkingDir: "{app}"; Description: "Abrir o Stream agora"; Flags: postinstall nowait skipifsilent shellexec runminimized

[Setup]
; Include adopted files in the size reported by Windows.
UninstallDisplaySize={#TotalBytes}

[Code]
const
  LastDep = 4;

var
  DepsPage: TInputOptionWizardPage;
  DownloadPage: TDownloadWizardPage;
  ProgressPage: TOutputProgressWizardPage;
  Installed: array of Boolean;
  InventoryDone, RestartNeeded: Boolean;
  Notes: String;

function DepKey(Index: Integer): String;
begin
  case Index of
    0: Result := 'Video';
    1: Result := 'Monitor';
    2: Result := 'Audio';
    3: Result := 'Camera';
  else
    Result := 'Xbox';
  end;
end;

function DepTitle(Index: Integer): String;
begin
  case Index of
    0: Result := 'Vídeo (FFmpeg)';
    1: Result := 'Tela extra (monitor virtual)';
    2: Result := 'Microfone remoto (VB-CABLE)';
    3: Result := 'Câmera remota (OBS Studio)';
  else
    Result := 'Controle de videogame (ViGEmBus)';
  end;
end;

function DepSize(Index: Integer): String;
begin
  case Index of
    0: Result := 'obrigatório, 100 MB';
    1: Result := '3 MB';
    2: Result := '1 MB';
    3: Result := '185 MB';
  else
    Result := '6 MB';
  end;
end;

{ Nomes em pacotes.txt, separados por virgula. }
function DepPackages(Index: Integer): String;
begin
  case Index of
    0: Result := 'ffmpeg.zip';
    1: Result := 'vdd.zip,nefcon.zip';
    2: Result := 'cable.zip';
    3: Result := 'obs.exe';
  else
    Result := 'vigem.exe';
  end;
end;

function Wanted(Index: Integer): Boolean;
begin
  Result := not Installed[Index] and DepsPage.CheckListBox.Checked[Index];
end;

function RunPowerShell(Params: String): Integer;
var
  Code: Integer;
begin
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -ExecutionPolicy RemoteSigned ' + Params,
    '', SW_HIDE, ewWaitUntilTerminated, Code) then
    Code := -1;
  Result := Code;
end;

function HelperScript: String;
begin
  Result := '-File ' + AddQuotes(ExpandConstant('{tmp}\Preparar.ps1'));
end;

function ComponentLog: String;
begin
  Result := ExpandConstant('{localappdata}\Programs\StreamSetup\componentes.log');
end;

procedure LoadInventory;
var
  Lines: TArrayOfString;
  I, J: Integer;
  Report: String;
begin
  if InventoryDone then Exit;
  ExtractTemporaryFile('Preparar.ps1');
  ExtractTemporaryFile('pacotes.txt');
  Report := ExpandConstant('{tmp}\inventario.txt');
  if (RunPowerShell(HelperScript + ' -Acao Inventario -Destino ' + AddQuotes(WizardDirValue) +
      ' -Saida ' + AddQuotes(Report)) = 0) and LoadStringsFromFile(Report, Lines) then
  begin
    for I := 0 to LastDep do
      for J := 0 to GetArrayLength(Lines) - 1 do
        if CompareText(Trim(Lines[J]), DepKey(I) + '=1') = 0 then
          Installed[I] := True;
  end
  else
    Log('Stream: nao foi possivel verificar o que ja esta instalado');
  InventoryDone := True;
end;

procedure FillDepsPage;
var
  I: Integer;
  Preset: String;
begin
  LoadInventory;
  if DepsPage.CheckListBox.Items.Count > 0 then Exit;
  { /DEPS=monitor,audio,camera,xbox marca itens na instalacao silenciosa. }
  Preset := ',' + Lowercase(ExpandConstant('{param:DEPS|}')) + ',';
  for I := 0 to LastDep do
    if Installed[I] then
      DepsPage.CheckListBox.AddCheckBox(DepTitle(I), 'já instalado', 0, True, False, False, True, nil)
    else
      DepsPage.CheckListBox.AddCheckBox(DepTitle(I), DepSize(I), 0,
        (I = 0) or (Pos(',' + Lowercase(DepKey(I)) + ',', Preset) > 0), I > 0, False, True, nil);
end;

procedure InitializeWizard;
begin
  SetArrayLength(Installed, LastDep + 1);
  DepsPage := CreateInputOptionPage(wpSelectTasks,
    'O que instalar neste computador',
    'Marque só o que for usar. O que já existe aparece como instalado.',
    '• Tela extra: um segundo monitor para ver no outro aparelho. Se o Windows perguntar sobre o driver, escolha Instalar.' + #13#10 +
    '• Microfone: usa a voz do outro aparelho aqui. Na janela do VB-CABLE, clique em Install Driver. É um programa mantido por doações (vb-cable.com).' + #13#10 +
    '• Câmera: usa a câmera do outro aparelho em chamadas.' + #13#10 +
    '• Controle: usa o controle do outro aparelho em jogos.',
    False, True);
  DownloadPage := CreateDownloadPage('Baixando o que falta', 'Os arquivos vêm direto dos fabricantes e são conferidos.', nil);
  DownloadPage.ShowBaseNameInsteadOfUrl := True;
  ProgressPage := CreateOutputProgressPage('Instalando componentes', 'Isso pode levar alguns minutos.');
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = DepsPage.ID then FillDepsPage;
end;

function FindPackage(Name: String; var Url, Hash: String): Boolean;
var
  Lines: TArrayOfString;
  I, P: Integer;
  Line: String;
begin
  Result := False;
  if not LoadStringsFromFile(ExpandConstant('{tmp}\pacotes.txt'), Lines) then Exit;
  for I := 0 to GetArrayLength(Lines) - 1 do
  begin
    Line := Trim(Lines[I]);
    if Pos(Name + '|', Line) = 1 then
    begin
      Delete(Line, 1, Length(Name) + 1);
      P := Pos('|', Line);
      Url := Copy(Line, 1, P - 1);
      Hash := Copy(Line, P + 1, Length(Line));
      Result := P > 0;
      Exit;
    end;
  end;
end;

function PackageTitle(Name: String): String;
var
  I: Integer;
begin
  Result := Name;
  for I := 0 to LastDep do
    if (Name <> '') and (Pos(Name, DepPackages(I)) > 0) then Result := DepTitle(I);
end;

function DownloadSelected: Boolean;
var
  I, P, Count: Integer;
  Names, Name, Url, Hash: String;
begin
  Result := True;
  Count := 0;
  DownloadPage.Clear;
  for I := 0 to LastDep do
    if Wanted(I) then
    begin
      Names := DepPackages(I) + ',';
      repeat
        P := Pos(',', Names);
        Name := Copy(Names, 1, P - 1);
        Delete(Names, 1, P);
        if FindPackage(Name, Url, Hash) then
        begin
          DownloadPage.Add(Url, Name, Hash);
          Count := Count + 1;
        end;
      until Names = '';
    end;
  if Count = 0 then Exit;
  DownloadPage.Show;
  try
    try
      DownloadPage.Download;
    except
      if DownloadPage.AbortedByUser then
        Log('Stream: download cancelado')
      else
        SuppressibleMsgBox('Não foi possível baixar ' + PackageTitle(DownloadPage.LastBaseNameOrUrl) + '.' + #13#10 +
          'Confira a internet e tente de novo. Se for um item opcional, clique em Voltar e desmarque.' + #13#10#13#10 +
          GetExceptionMessage, mbCriticalError, MB_OK, IDOK);
      Result := False;
    end;
  finally
    DownloadPage.Hide;
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if CurPageID = DepsPage.ID then
    FillDepsPage
  else if CurPageID = wpReady then
  begin
    FillDepsPage;
    Result := DownloadSelected;
  end;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo,
  MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
var
  I: Integer;
begin
  Result := 'Vai ser instalado:' + NewLine + Space + 'Stream {#StreamVersion}' + NewLine;
  for I := 0 to LastDep do
    if Wanted(I) then
      Result := Result + Space + DepTitle(I) + NewLine;
  if MemoTasksInfo <> '' then
    Result := Result + NewLine + MemoTasksInfo;
end;

{ Fecha o Stream desta pasta, com aviso. Na instalacao, tambem copias portateis abertas. }
function CloseStream(Script, Dir, Extra: String): Boolean;
var
  Command: String;
begin
  Result := True;
  Command := '-File ' + AddQuotes(Script) + ' -Destino ' + AddQuotes(Dir) + Extra + ' -Acao ';
  if RunPowerShell(Command + 'Abertos') <> 10 then Exit;
  if SuppressibleMsgBox('O Stream está aberto. Posso fechar para continuar?', mbConfirmation, MB_YESNO, IDYES) <> IDYES then
  begin
    Result := False;
    Exit;
  end;
  Result := RunPowerShell(Command + 'Fechar') = 0;
end;

function InstallDependency(Index: Integer): Integer;
begin
  Result := RunPowerShell(HelperScript + ' -Acao ' + DepKey(Index) + ' -Instalador -Cache ' +
    AddQuotes(ExpandConstant('{tmp}')) + ' -Destino ' + AddQuotes(WizardDirValue) +
    ' -Saida ' + AddQuotes(ComponentLog));
end;

{ Roda antes de copiar os arquivos, entao NeedRestart ja enxerga o resultado. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  I, Code, Done, Total: Integer;
begin
  Result := '';
  Notes := '';
  LoadInventory;
  if not CloseStream(ExpandConstant('{tmp}\Preparar.ps1'), WizardDirValue, ' -Portatil') then
  begin
    Result := 'Feche o Stream (ícone perto do relógio, Sair do Stream) e abra o instalador de novo.';
    Exit;
  end;
  FillDepsPage;
  Total := 0;
  for I := 0 to LastDep do
    if Wanted(I) then Total := Total + 1;
  if Total = 0 then Exit;
  ForceDirectories(ExtractFileDir(ComponentLog));
  Done := 0;
  ProgressPage.Show;
  try
    for I := 0 to LastDep do
      if Wanted(I) then
      begin
        ProgressPage.SetText('Instalando: ' + DepTitle(I),
          'Se o Windows pedir permissão, escolha Sim. O pedido pode aparecer piscando na barra de tarefas.');
        ProgressPage.SetProgress(Done, Total);
        Code := InstallDependency(I);
        Log(Format('Stream componente %s: codigo %d', [DepKey(I), Code]));
        Done := Done + 1;
        if (Code = 0) or (Code = 3010) then
        begin
          Installed[I] := True;
          if Code = 3010 then RestartNeeded := True;
        end
        else if I = 0 then
        begin
          Result := 'Não foi possível instalar o vídeo (FFmpeg), que é obrigatório. Detalhes em ' + ComponentLog;
          Break;
        end
        else if Code = 2 then
          Notes := Notes + DepTitle(I) + ': não deu para confirmar. Reinicie o computador e abra este instalador de novo para conferir.' + #13#10
        else
          Notes := Notes + DepTitle(I) + ': não foi instalado. Abra este instalador de novo para tentar outra vez.' + #13#10;
      end;
  finally
    ProgressPage.Hide;
  end;
end;

function NeedRestart: Boolean;
begin
  Result := RestartNeeded;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and (Notes <> '') then
    SuppressibleMsgBox('O Stream foi instalado, mas confira:' + #13#10#13#10 + Notes, mbInformation, MB_OK, IDOK);
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseStream(ExpandConstant('{app}\Preparar.ps1'), ExpandConstant('{app}'), '');
end;

function IsStreamLink(Path: String): Boolean;
var
  Shell, Shortcut: Variant;
begin
  Result := False;
  Path := ExpandConstant(Path);
  if not FileExists(Path) then Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Shortcut := Shell.CreateShortcut(Path);
    Result := CompareText(Shortcut.TargetPath, ExpandConstant('{app}\Iniciar.cmd')) = 0;
  except
    Log('Keeping unreadable shortcut ' + Path);
  end;
end;

{ Um Check em [UninstallDelete] so e avaliado na instalacao, quando o atalho ainda nao existe. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usUninstall) and IsStreamLink('{userstartup}\Stream.lnk') then
    DeleteFile(ExpandConstant('{userstartup}\Stream.lnk'));
end;

function NeedsCopy(RelativePath, ExpectedHash: String): Boolean;
var
  Target: String;
begin
  Target := AddBackslash(ExpandConstant('{app}')) + RelativePath;
  Result := not FileExists(Target) or
    (CompareText(GetSHA256OfFile(Target), ExpectedHash) <> 0);
end;
