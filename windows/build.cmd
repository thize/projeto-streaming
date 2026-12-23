@echo off
setlocal
pushd "%~dp0.."
if not defined VSCMD_VER call "%ProgramFiles%\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 exit /b 1
if not defined STREAM_SDK set "STREAM_SDK=%CD%\target\ffmpeg-sdk\ffmpeg-9.1-full_build-shared"
if not exist "%STREAM_SDK%\include\libavcodec\avcodec.h" exit /b 2
if not exist target\native mkdir target\native
cl /nologo /O2 /Z7 /EHsc /std:c++17 /MT /utf-8 /LD /I"%STREAM_SDK%\include" windows\native.cpp /Fotarget\native\native.obj /link /IMPLIB:target\native\native.lib /OUT:target\native\stream_video.dll /LIBPATH:"%STREAM_SDK%\lib" avcodec.lib avformat.lib avutil.lib user32.lib d3d11.lib dxgi.lib d3dcompiler.lib
if errorlevel 1 exit /b 1
if exist windows\capture.cpp (
cl /nologo /O2 /Z7 /EHsc /std:c++17 /MT /utf-8 /I"%STREAM_SDK%\include" windows\capture.cpp /Fotarget\native\capture.obj /link /OUT:target\native\capture.exe /LIBPATH:"%STREAM_SDK%\lib" avfilter.lib avcodec.lib avutil.lib user32.lib d3d11.lib dxgi.lib d3dcompiler.lib gdi32.lib winmm.lib ole32.lib
if errorlevel 1 exit /b 1
)
if exist windows\scene.cpp (
cl /nologo /O2 /Z7 /EHsc /std:c++17 /MT /utf-8 windows\scene.cpp /Fotarget\native\scene.obj /link /OUT:target\native\scene.exe d3d11.lib dxgi.lib user32.lib dwmapi.lib
if errorlevel 1 exit /b 1
)
popd


