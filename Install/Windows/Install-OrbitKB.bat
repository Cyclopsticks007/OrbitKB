@echo off
setlocal
echo Orbit KB - Windows Installer
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0install-orbit-kb.ps1"
echo.
pause
