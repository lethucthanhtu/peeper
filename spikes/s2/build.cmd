@echo off
rem Build spike probes with MSVC from E:. x86 by default; set S2_ARCH=64 for x64 (suffix 64).
rem Output goes to scratch\bin.
set VC=E:\Applications\VSBuildTools\VC\Auxiliary\Build
if "%S2_ARCH%"=="64" (call "%VC%\vcvars64.bat" >nul) else (call "%VC%\vcvars32.bat" >nul)
if not exist "%~dp0scratch\bin" mkdir "%~dp0scratch\bin"
cd /d "%~dp0scratch\bin"
for %%f in (%*) do cl /nologo /W3 /O1 /MT /D_CRT_SECURE_NO_WARNINGS /DUNICODE /D_UNICODE "%~dp0%%f.c" /Fe:%%f%S2_ARCH%.exe || exit /b 1
