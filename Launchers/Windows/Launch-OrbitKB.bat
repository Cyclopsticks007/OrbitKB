@echo off
setlocal

set "ORBIT_BIN=%LOCALAPPDATA%\OrbitKB\bin\orbit-kb.exe"
if not exist "%ORBIT_BIN%" (
    for /f "delims=" %%i in ('where orbit-kb.exe 2^>nul') do set "ORBIT_BIN=%%i"
)

if not exist "%ORBIT_BIN%" (
    echo Orbit KB is not installed yet.
    echo Run Install\Windows\Install-OrbitKB.bat first!
    pause
    exit /b 1
)

where wt.exe >nul 2>&1
if %errorlevel%==0 (
    start "" wt.exe --title "Orbit KB" "%ORBIT_BIN%" %*
) else (
    "%ORBIT_BIN%" %*
)
