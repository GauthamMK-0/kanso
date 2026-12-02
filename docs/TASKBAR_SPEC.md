# Replacement Taskbar Specification

This document describes the architecture, high-resolution icon pipeline, and GPU Liquid / Frozen Glass compositor of the **LappyTools Replacement Taskbar**.

---

## 1. Native Taskbar Replacement Lifecycle (`crates/lappy-win32/src/shell.rs`)

1. **Hide**: Locates `Shell_TrayWnd` (and `Shell_SecondaryTrayWnd` if enabled) and calls `ShowWindow(hwnd, SW_HIDE)`.
2. **Work Area Reservation**: Captures `MONITORINFO::rcWork` prior to modification and applies `SystemParametersInfoW(SPI_SETWORKAREA, 0, &rect, SPIF_SENDCHANGE)` (**never** `SPIF_UPDATEINIFILE`, zero registry writes).
3. **Guaranteed Restore**: Runs automatically on normal quit, tray exit, `Ctrl+C`/`SetConsoleCtrlHandler`, panic, or `lappy-taskbar.exe --restore` (`restore-taskbar.bat`).

---

## 2. High-Resolution `64×64` Icon & Backdrop Pipeline (`crates/lappy-win32`)

- **Apps & Pinned `.lnk` Icons (`windows.rs`)**:
  - Resolves UWP `ApplicationFrameHost.exe` child window PIDs via `EnumChildWindows`.
  - Queries `IShellItemImageFactory::GetImage(128×128, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)` first, falling back to `PrivateExtractIconsW(128×128)` and `SHGetFileInfoW`.
  - Downsamples via premultiplied-alpha box filtering (`downsample_rgba_box`) to crisp `64×64` straight RGBA uploaded to `rune::Pixels`.
- **Live Desktop Backdrop Capture (`backdrop.rs`)**:
  - Overlay sets `OverlayOptions { exclude_from_capture: true, .. }` (`WDA_EXCLUDEFROMCAPTURE`).
  - Captures the desktop strip beneath the bar using `GetDC(NULL)` + `StretchBlt(..., HALFTONE)` at half resolution, uploading to a GPU `wgpu::Texture` only when background pixels change.

---

## 3. GPU Liquid & Frozen Glass Compositor (`apps/lappy-taskbar/src/compositor.rs`)

- **`GlassStyle` Presets**:
  - `LiquidGlass`: Curved bevel refraction (`14 pt`), depth (`16 pt`), RGB dispersion (`0.22`), Fresnel rim (`2.15`), light frost (`36%`).
  - `FrozenGlass`: Heavy Kawase pyramid blur (`92%` frost), soft rim (`1.75`), diffused Arctic glass tint.
  - `CrystalPrism`: High dispersion (`0.36`), curved edge magnification (`1.06×`), clear optical body (`8%` frost).
  - `SmokedGlass`: High legibility smoked dark tint (`62%`), subtle bevel & calm rim.
- **Layouts (`BarLayout`) & Themes (`BarTheme`)**:
  - `SplitIslands`, `FloatingDock`, `FullBar` across `ObsidianGlass`, `MidnightFrost`, `EmeraldCarbon`, `DaylightGlass`.
