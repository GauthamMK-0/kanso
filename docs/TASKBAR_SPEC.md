# Replacement Taskbar Specification

This document describes the architecture and Win32 behavior of the **LappyTools Replacement Taskbar**.

---

## 1. Native Taskbar Replacement Lifecycle (`crates/lappy-win32/src/shell.rs`)

1. **Hide**: Locates `Shell_TrayWnd` (and `Shell_SecondaryTrayWnd` if enabled) and calls `ShowWindow(hwnd, SW_HIDE)`. A lightweight check in the 250 ms poller ensures Explorer does not force the native bar visible unexpectedly.
2. **Work Area Reservation**: Captures `MONITORINFO::rcWork` prior to modification and applies `SystemParametersInfoW(SPI_SETWORKAREA, 0, &rect, SPIF_SENDCHANGE)` (**never** `SPIF_UPDATEINIFILE`).
3. **Guaranteed Restore**:
   - Normal quit (`Tray -> Restore Windows Taskbar & Quit`, right-click context menu, or Settings `Restore Taskbar & Quit`).
   - OS/Console close or `Ctrl+C` (`SetConsoleCtrlHandler`).
   - Panic hook (`std::panic::set_hook`).
   - Standalone CLI/batch recovery: `lappy-taskbar.exe --restore` (`restore-taskbar.bat`).

---

## 2. Live Desktop Window & Icon Pipeline (`crates/lappy-win32/src/windows.rs`)

- **Pinned Apps**: Scans `%APPDATA%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\*.lnk` and parses target `.exe` stems (`extract_exe_stem_from_lnk_bytes`).
- **Open Windows**: Runs `EnumWindows`, requiring `IsWindowVisible != 0`, `GW_OWNER == null`, `DWMWA_CLOAKED == 0`, non-toolwindow (`!WS_EX_TOOLWINDOW || WS_EX_APPWINDOW`), and skips internal system hosts (`searchhost`, `startmenuexperiencehost`, `shellexperiencehost`).
- **32×32 RGBA Icons**: Queries `WM_GETICON` (`ICON_BIG` / `ICON_SMALL2` / `ICON_SMALL`), class icons, or `SHGetFileInfoW`, renders onto a 32-bit DIB section (`DrawIconEx`), handles both alpha-channel and legacy mask icons, and uploads straight RGBA to `rune::Pixels`.

---

## 3. Layouts & Themes (`crates/lappy-taskbar/src/lib.rs`)

- **Layouts (`BarLayout`)**:
  - `SplitIslands` *(default)*: 3 separate glass islands (Start/Search/TaskView left pill, dead-center App Dock, System/Battery/Clock/Settings right pill).
  - `FloatingDock`: Single centered SeelenWeg dock pill.
  - `FullBar`: Edge-to-edge full-width taskbar.
- **Themes (`BarTheme`)**: `ObsidianGlass`, `MidnightFrost`, `EmeraldCarbon`, `DaylightGlass`.
- **Positions (`BarPosition`)**: `Bottom` or `Top`.
