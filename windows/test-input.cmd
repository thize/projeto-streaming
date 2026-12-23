@echo off
setlocal
pushd "%~dp0.."
if not defined VSCMD_VER call "%ProgramFiles%\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 exit /b 1
if not exist target\native mkdir target\native
cl /nologo /Z7 /EHsc /std:c++17 /MT /utf-8 windows\extra_input_test.cpp /Fotarget\native\extra-input-test.obj /link /OUT:target\native\extra-input-test.exe user32.lib
if errorlevel 1 exit /b 1
cl /nologo /Z7 /EHsc /std:c++17 /MT /utf-8 windows\player_input_test.cpp /Fotarget\native\player-input-test.obj /link /OUT:target\native\player-input-test.exe user32.lib gdi32.lib
if errorlevel 1 exit /b 1
target\native\player-input-test.exe
if errorlevel 1 exit /b 1
cl /nologo /Z7 /EHsc /std:c++17 /MT /utf-8 windows\host_cursor_test.cpp /Fotarget\native\host-cursor-test.obj /link /OUT:target\native\host-cursor-test.exe user32.lib gdi32.lib
if errorlevel 1 exit /b 1
target\native\host-cursor-test.exe
if errorlevel 1 exit /b 1
python ferramentas\m4-input.py
if errorlevel 1 exit /b 1
popd
