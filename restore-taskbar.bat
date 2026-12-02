@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

taskkill /IM lappy-taskbar.exe /F >nul 2>&1
if exist "%~dp0target\debug\lappy-taskbar.exe" (
    "%~dp0target\debug\lappy-taskbar.exe" --restore
) else (
    cargo run --bin lappy-taskbar -- --restore
)
