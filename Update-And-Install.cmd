@echo off
rem Double-click to run. The script asks for Administrator itself.
rem Full log is saved as Update-And-Install.log next to this file.
rem Optional flags: -Yes (no prompts at all)  -UpdateOnly  -InstallOnly  -Force
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Update-And-Install.ps1" %*
