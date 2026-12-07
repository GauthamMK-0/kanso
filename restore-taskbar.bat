@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

taskkill /IM kanso-daemon.exe /F >nul 2>&1
if exist "%~dp0target\release\kanso-daemon.exe" (
    "%~dp0target\release\kanso-daemon.exe" --restore
) else if exist "%~dp0target\debug\kanso-daemon.exe" (
    "%~dp0target\debug\kanso-daemon.exe" --restore
) else (
    cargo run --bin kanso-daemon -- --restore
)
