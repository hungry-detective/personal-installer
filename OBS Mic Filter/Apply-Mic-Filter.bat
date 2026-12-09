@echo off
title Back Office Mic Filter Setup
cd /d "%~dp0"

:: Re-launch elevated if not already running as administrator.
:: End users can just double-click this file - no right-click needed.
net session >nul 2>&1
if %errorlevel% neq 0 (
    powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
    exit /b
)

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Apply-Mic-Filter.ps1"
echo.
echo ============================================
echo  Press any key to close this window.
echo ============================================
pause >nul
