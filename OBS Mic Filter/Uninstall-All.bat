@echo off
title Back Office Mic Filter - Uninstaller
echo.
echo  ================================================
echo   Back Office Mic Filter - Full Uninstaller
echo  ================================================
echo.
echo  Running full zero-config uninstall...
echo.

powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Uninstall-All.ps1"

if %ERRORLEVEL% NEQ 0 (
    echo.
    echo  [!] Uninstaller exited with an error.
    echo.
    pause
)
