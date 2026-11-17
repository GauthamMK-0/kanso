@echo off
setlocal
set "PATH=%USERPROFILE%\.cargo\bin;C:\msys64\ucrt64\bin;%PATH%"
cd /d "%~dp0"

if not exist "C:\Users\Public\LappyTools" mkdir "C:\Users\Public\LappyTools"
icacls.exe "C:\Users\Public\LappyTools" /grant "*S-1-15-2-1:(OI)(CI)(RX)" /Q >nul 2>&1
if exist "target\debug\lappy_xaml_tap.dll" (
    copy /Y "target\debug\lappy_xaml_tap.dll" "C:\Users\Public\LappyTools\lappy_xaml_tap.dll" >nul 2>&1
)

if exist "target\debug\lappy-taskbar.exe" (
    echo Launching LappyTools Studio ^(Native XAML Taskbar ^& Start Menu Hook^)...
    start "" "%~dp0target\debug\lappy-taskbar.exe" %*
) else (
    echo Building and launching LappyTools Studio...
    cargo build --workspace
    copy /Y "target\debug\lappy_xaml_tap.dll" "C:\Users\Public\LappyTools\lappy_xaml_tap.dll" >nul 2>&1
    cargo run -p lappy-taskbar-app -- %*
)
