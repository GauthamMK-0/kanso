@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

echo Building Legacy LappyTools Replacement Taskbar (Rune + DX12)...
cargo build --manifest-path "%~dp0lappy-taskbar\Cargo.toml" --bin lappy-taskbar
if errorlevel 1 (
    echo Build failed.
    exit /b 1
)

echo Starting Legacy LappyTools Replacement Taskbar...
start "" "%~dp0lappy-taskbar\target\debug\lappy-taskbar.exe" %*
