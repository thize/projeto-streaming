@echo off
setlocal
set "PSModulePath="
cd /d "%~dp0"
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy RemoteSigned -File "%~dp0Preparar.ps1"
if errorlevel 1 echo Preparacao incompleta. Confira as mensagens acima.
pause
