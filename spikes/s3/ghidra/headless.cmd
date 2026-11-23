@echo off
rem Ghidra headless wrapper. Tools and state live on E:. Usage:
rem   headless.cmd <project-dir> <project-name> <analyzeHeadless args...>
set JAVA_HOME=E:\Applications\Ghidra\jdk-25.0.5.1+2
set PATH=%JAVA_HOME%\bin;%PATH%
rem Keep Ghidra settings, cache and logs off C:.
set APPDATA=E:\Applications\Ghidra\home\roaming
set LOCALAPPDATA=E:\Applications\Ghidra\home\local
set TEMP=E:\Applications\Ghidra\home\tmp
set TMP=E:\Applications\Ghidra\home\tmp
call "E:\Applications\Ghidra\ghidra_12.2_PUBLIC\support\analyzeHeadless.bat" %*
