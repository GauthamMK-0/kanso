@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

if exist "target\debug\lappy-taskbar.exe" (
    echo Launching LappyTools Taskbar Customizer Studio...
    start "" "%~dp0target\debug\lappy-taskbar.exe" %*
) else (
    echo Building and launching LappyTools Taskbar Customizer Studio...
    cargo run -p lappy-taskbar-app -- %*
)
