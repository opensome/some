@echo off
rem Builds the widget to target\cpp\some-mini.exe, with the C++ tools of Visual Studio.
setlocal
for /f "usebackq delims=" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath`) do set VS=%%i
call "%VS%\VC\Auxiliary\Build\vcvars64.bat" > nul
cd /d "%~dp0"
set OUT=..\target\cpp
if not exist %OUT% mkdir %OUT%
rc /nologo /fo %OUT%\some-mini.res some-mini.rc || exit /b 1
rem The C++ library is linked in, as in the Rust widget. /O1 is for size, and /GL with /LTCG is over all files.
cl /nologo /std:c++20 /utf-8 /O1 /GL /Gy /MT /EHsc /W4 /DUNICODE /D_UNICODE /DNOMINMAX /DWIN32_LEAN_AND_MEAN /DNDEBUG ^
  /Fo%OUT%\ /Fe%OUT%\some-mini.exe *.cpp %OUT%\some-mini.res ^
  /link /LTCG /OPT:REF /OPT:ICF /SUBSYSTEM:WINDOWS /MANIFEST:NO ^
  user32.lib gdi32.lib dwmapi.lib ole32.lib shell32.lib shlwapi.lib propsys.lib windowscodecs.lib ^
  mfplat.lib mfreadwrite.lib mfuuid.lib runtimeobject.lib oleaut32.lib
