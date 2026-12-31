@echo off
setlocal
cd /d "%~dp0"
if not exist "native\ffmpeg.exe" (
 echo Faltam arquivos de video. Execute o instalador do Stream de novo.
 pause
 exit /b 1
)
set "PATH=%~dp0native;%PATH%"
set "STREAM_CPU_FALLBACK=0"
"native\ffmpeg.exe" -nostdin -v error -f lavfi -i "color=size=640x360:rate=30" -frames:v 1 -c:v h264_nvenc -f null - >nul 2>&1
if not errorlevel 1 (
 set "STREAM_ENCODER_BACKEND=nvenc"
 goto launch
)
"native\ffmpeg.exe" -nostdin -v error -f lavfi -i "color=size=640x360:rate=30" -frames:v 1 -c:v h264_amf -f null - >nul 2>&1
if not errorlevel 1 (
 set "STREAM_ENCODER_BACKEND=amf"
 goto launch
)
"native\ffmpeg.exe" -nostdin -v error -f lavfi -i "color=size=640x360:rate=30" -frames:v 1 -c:v h264_qsv -f null - >nul 2>&1
if not errorlevel 1 (
 set "STREAM_ENCODER_BACKEND=qsv"
 goto launch
)
set "STREAM_ENCODER_BACKEND=cpu"
set "STREAM_CPU_FALLBACK=1"
:launch
if /i "%~1"=="--tray" (
 start "" "%~dp0launcher.exe" --tray
) else (
 start "" "%~dp0launcher.exe"
)
