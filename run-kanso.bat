@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

echo Building Kanso Daemon (release)...
cargo build --release --bin kanso-daemon
if errorlevel 1 (
    echo Build failed.
    exit /b 1
)

echo Starting Kanso Daemon...
start "" "%~dp0target\release\kanso-daemon.exe" %*
