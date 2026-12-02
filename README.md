# LappyTools

**LappyTools** is a focused, Seelen-UI-inspired **Windows 11 Replacement Taskbar** written in Rust and powered by [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) — a 120 Hz GPU-rendered native UI framework — paired with pure **in-memory** Win32 shell APIs (**zero Windows Registry edits**).

---

## How It Works (And Why Nothing Persists After Exit)

1. **Pure In-Memory Replacement (`lappy-win32`)**:
   - Hides Windows Explorer's native taskbar via `ShowWindow(Shell_TrayWnd, SW_HIDE)`.
   - Reserves screen space along the bottom or top edge via `SystemParametersInfoW(SPI_SETWORKAREA, ..., SPIF_SENDCHANGE)` so maximized windows fit cleanly without overlapping the bar.
   - **Never modifies the Windows Registry** (`no StuckRects3`, `no startup keys`, `no SPIF_UPDATEINIFILE`).
   - Automatically restores `Shell_TrayWnd` and your original desktop work area on quit, tray exit, `Ctrl+C`, panic, or via `restore-taskbar.bat` / `--restore`.
2. **Real Desktop Integration**:
   - Reads real pinned taskbar `.lnk` shortcuts (`User Pinned\TaskBar`) and merges them with live open desktop windows (`EnumWindows` + `DWMWA_CLOAKED`).
   - Extracts native `32×32` RGBA application icons (`WM_GETICON` / `SHGetFileInfoW` → `rune::Pixels`).
   - Click app tiles to focus, restore, or minimize windows; launch closed pinned apps; right-click any app tile or island for a native context menu.
   - Working **Start** (`Win`), **Search** (`Win+S`), **Task View** (`Win+Tab`), **Quick Settings** (`Win+A`), **Notifications & Calendar** (`Win+N`), **Show Desktop** (`Win+D`), live **CPU/RAM**, **Battery**, **Clock**, and **System Tray icon**.
3. **Seelen-UI-Inspired Layouts & Themes (`lappy-taskbar` + `apps/lappy-taskbar`)**:
   - **Layouts**: **Split Islands** (3 floating glass islands), **Floating Dock**, and **Full Bar**.
   - **Themes**: **Obsidian**, **Frost Blue**, **Emerald**, and **Daylight**.
   - **Click-Through Transparency**: Uses Rune's `OverlayInput::Regions` so clicks on gaps between islands or transparent areas pass directly through to windows underneath.

---

## Quickstart

### Replace Your Taskbar
```powershell
.\run-studio.bat
```
- Click the **`⚙`** gear icon on the right island (or right-click any island / tray icon) to open **Taskbar Settings**.
- Launch directly with Settings open: `.\run-studio.bat --settings`.

### Restore Native Windows Taskbar Anytime
- Click **Restore Taskbar & Quit** in Settings, right-click the bar/tray icon, or run:
```powershell
.\restore-taskbar.bat
```

### Tests & Headless Previews
```powershell
cargo test --workspace
cargo run --bin lappy-taskbar -- --snap taskbar-islands.png --scene islands --scale 2
cargo run --bin lappy-taskbar -- --snap taskbar-dock.png --scene dock --scale 2
```
