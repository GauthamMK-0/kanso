# LappyTools

**LappyTools** is a focused, Seelen-UI-inspired **Windows 11 Replacement Taskbar** written in Rust and powered by [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) & **`rune-fx`** — featuring crisp **`64×64` high-DPI native app icons** and **real GPU Liquid Glass & Frozen Glass** optical shaders over your live desktop, with **zero Windows Registry edits**.

---

## Key Features

1. **Real GPU Liquid Glass & Frozen Glass (`rune-fx` `Fx::lens`)**:
   - Captures the desktop strip directly behind the taskbar at half resolution (`GetDC(NULL)` + `StretchBlt(HALFTONE)`) while excluding the overlay itself (`WDA_EXCLUDEFROMCAPTURE`, zero feedback loop), waking the GPU only when background pixels change (`0%` idle GPU).
   - Executes real Snell's-law superellipse bevel refraction, chromatic RGB dispersion, sky Fresnel rim highlights, and Kawase pyramid frost blur directly on GPU surfaces.
   - 4 Glass Materials: **Liquid Glass**, **Frozen Glass**, **Crystal Prism**, and **Smoked**.
2. **True High-Resolution Native Icons (`64×64` Supersampled)**:
   - Uses Windows Shell's `IShellItemImageFactory::GetImage(128×128)`, `PrivateExtractIconsW(128×128)`, and UWP `ApplicationFrameHost` child-PID resolution, then premultiplied-alpha area-downsamples to `64×64` RGBA for sharp rendering on high-DPI displays.
3. **Native Ergonomics — Drag-to-Reorder, Auto-Hide Floating Bar & Global `Win + 1..0` Shortcuts**:
   - Drag any taskbar icon horizontally to rearrange slots smoothly (or right-click an icon for **Move Left** / **Move Right**, or right-click the bar for **Reset Icon Order**). Custom icon order is saved locally in `%LOCALAPPDATA%\LappyTools\taskbar_order.txt`.
   - Enable **Auto-Hide Floating Taskbar** (via Settings, right-click bar/tray menu, or `--auto-hide`) to slide the bar cleanly off-screen, release screen work area to maximized apps, skip backdrop captures while hidden, and glide back into view whenever your cursor approaches the screen edge or the Windows Start Menu / Search flyout opens.
   - Use **`Win + 1`..`Win + 9`** and **`Win + 0`** to focus, cycle multi-window groups, minimize single windows, or launch pinned shortcuts (`Win + Shift + 1..0` opens a new window), with live `Win+1`..`Win+0` badges shown on hover. Toggle anytime in Settings.
4. **Pure In-Memory Windows 11 Replacement (`zero registry edits`)**:
   - Hides `Shell_TrayWnd` via `ShowWindow(..., SW_HIDE)` and reserves work area via `SystemParametersInfoW(SPI_SETWORKAREA, ..., SPIF_SENDCHANGE)` (never `SPIF_UPDATEINIFILE`).
   - Unhooks the `WH_KEYBOARD_LL` hotkey hook cleanly on quit and restores the native taskbar and original work area automatically on quit, tray exit, `Ctrl+C`, panic, or via `restore-taskbar.bat` / `--restore`.

---

## Quickstart

### Launch the Liquid Glass Replacement Taskbar
```powershell
.\run-studio.bat
```
- Click **`⚙`** on the right island (or right-click any island / tray icon) to open **Taskbar Settings**.
- Launch directly with Settings open: `.\run-studio.bat --settings` (optional flags: `--auto-hide`, `--show-in-screenshots`).
- Toggle **Hide Taskbar in Screenshots** anytime in Settings or the bar/tray right-click menu (`WDA_EXCLUDEFROMCAPTURE` hides it from screenshots while streaming live desktop refraction; turning it off keeps the bar visible in screenshots and pauses continuous capture to avoid feedback).

### Restore Native Windows Taskbar Anytime
- Click **Restore Taskbar & Quit** in Settings, right-click the bar/tray icon, or run:
```powershell
.\restore-taskbar.bat
```

### Tests & Headless Previews
```powershell
cargo test --workspace
cargo run --bin lappy-taskbar -- --snap taskbar-liquid.png --scene liquid --scale 2
cargo run --bin lappy-taskbar -- --snap taskbar-frozen.png --scene frozen --scale 2
cargo run --bin lappy-taskbar -- --snap taskbar-prism.png --scene prism --scale 2
```
