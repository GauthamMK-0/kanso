@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

taskkill /IM lappy-taskbar.exe /F >nul 2>&1
if exist "%~dp0lappy-taskbar\target\debug\lappy-taskbar.exe" (
    "%~dp0lappy-taskbar\target\debug\lappy-taskbar.exe" --restore
) else (
    cargo run --manifest-path "%~dp0lappy-taskbar\Cargo.toml" --bin lappy-taskbar -- --restore
)
