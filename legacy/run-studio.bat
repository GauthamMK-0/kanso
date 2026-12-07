@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

echo Building LappyTools Replacement Taskbar...
cargo build --bin lappy-taskbar
if errorlevel 1 (
    echo Build failed.
    exit /b 1
)

echo Starting LappyTools Replacement Taskbar...
start "" "%~dp0target\debug\lappy-taskbar.exe" %*
