; Compile against a prepared offline Windows build. See docs/23-windows.md.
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

#if FileExists(AddBackslash(Payload) + "Stream.ico")
  #define AppIcon "Stream.ico"
#else
  #define AppIcon "launcher.exe"
#endif

[Setup]
AppId=Thize.Stream
AppName=Stream
AppVersion={#StreamVersion}
ArchitecturesAllowed=x64compatible
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\Stream
DisableDirPage=yes
DisableProgramGroupPage=yes
UsePreviousAppDir=no
; The ZIP updater replaces the entire application directory.
UninstallFilesDir={localappdata}\Programs\StreamSetup
UninstallDisplayName=Stream
UninstallDisplayIcon={app}\{#AppIcon}
#if AppIcon == "Stream.ico"
SetupIconFile={#AddBackslash(Payload)}Stream.ico
#else
SetupIconFile=..\..\desktop\assets\stream.ico
#endif
OutputDir=..\..\dist\local
OutputBaseFilename=Stream-Setup-x64
Compression=lzma2/fast
SolidCompression=yes
CloseApplications=no
RestartApplications=no
WizardStyle=modern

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

#expr IncludeFile("launcher.exe")
#expr IncludeFile("stream.exe")
#expr IncludeFile("engine.dll")
#if AppIcon == "Stream.ico"
#expr IncludeFile("Stream.ico")
#endif
#expr IncludeFile("Iniciar.cmd")
#expr IncludeFile("Preparar.cmd")
#expr IncludeFile("Preparar.ps1")
#expr IncludeFile("Atualizar.ps1")
#expr IncludeFile("CONTINUAR.md")
#expr IncludeFile("versao.txt")
#expr IncludeFile("native\capture.exe")
#expr IncludeFile("native\stream_video.dll")
#expr IncludeFile("native\scene.exe")
#expr IncludeFile("native\ffmpeg.exe")
#expr IncludeFile("native\ffplay.exe")
#expr IncludeFile("native\ffprobe.exe")
#expr IncludeFile("native\avcodec-63.dll")
#expr IncludeFile("native\avdevice-63.dll")
#expr IncludeFile("native\avfilter-12.dll")
#expr IncludeFile("native\avformat-63.dll")
#expr IncludeFile("native\avutil-61.dll")
#expr IncludeFile("native\swresample-7.dll")
#expr IncludeFile("native\swscale-10.dll")

[UninstallDelete]
Type: files; Name: "{userstartup}\Stream.lnk"; Check: IsStreamLink('{userstartup}\Stream.lnk')
Type: dirifempty; Name: "{app}\native"
Type: dirifempty; Name: "{app}"

[Setup]
; Include adopted files in the size reported by Windows.
UninstallDisplaySize={#TotalBytes}

[Code]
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
function NeedsCopy(RelativePath, ExpectedHash: String): Boolean;
var
  Target: String;
begin
  Target := AddBackslash(ExpandConstant('{app}')) + RelativePath;
  Result := not FileExists(Target) or
    (CompareText(GetSHA256OfFile(Target), ExpectedHash) <> 0);
end;
