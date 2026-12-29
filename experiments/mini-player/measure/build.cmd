@echo off
rem Builds the measuring tool with the C++ compiler of Visual Studio.
for /f "usebackq delims=" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath`) do call "%%i\VC\Auxiliary\Build\vcvars64.bat" >nul
cd /d "%~dp0"
if not exist ..\target mkdir ..\target
cl /nologo /std:c++20 /O2 /EHsc /W4 /Fo..\target\ /Fe..\target\measure.exe measure.cpp
cl /nologo /std:c++20 /O2 /EHsc /W4 /Fo..\target\ /Fe..\target\regions.exe regions.cpp
cl /nologo /std:c++20 /O2 /EHsc /W4 /Fo..\target\ /Fe..\target\switch.exe switch.cpp
cl /nologo /std:c++20 /O2 /EHsc /W4 /Fo..\target\ /Fe..\target\volume.exe volume.cpp
