@echo off
setlocal
title Syntax Uninstaller Pro
cd /d "%~dp0"

set "PATH=C:\Windows\System32;C:\Windows;C:\Windows\System32\Wbem;C:\Windows\System32\WindowsPowerShell\v1.0\;C:\mingw64\bin;%USERPROFILE%\.cargo\bin;%PATH%"

start "" /d "%~dp0" "%~dp0Syntax-Uninstaller.exe"
exit /b 0
