@echo off
setlocal
cd /d "%~dp0"
if not exist "native\ffmpeg.exe" (
 echo Execute Preparar.cmd primeiro.
 pause
 exit /b 1
)
set "PATH=%~dp0native;%PATH%"
set "STREAM_CPU_FALLBACK=0"
"native\ffmpeg.exe" -nostdin -v error -f lavfi -i "color=size=640x360:rate=30" -frames:v 1 -c:v h264_nvenc -f null - >nul 2>&1
if errorlevel 1 set "STREAM_CPU_FALLBACK=1"
start "" "%~dp0launcher.exe"
