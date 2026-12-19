@echo off
setlocal
pushd "%~dp0.."
if not defined VSCMD_VER call "%ProgramFiles%\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 exit /b 1
if not exist target\native mkdir target\native
cl /nologo /O2 /Z7 /EHsc /std:c++17 /MT /utf-8 /DSTREAM_TEST_MOTION windows\scene.cpp /Fotarget\native\motion.obj /link /OUT:target\native\motion.exe d3d11.lib dxgi.lib user32.lib dwmapi.lib
if errorlevel 1 exit /b 1
popd
