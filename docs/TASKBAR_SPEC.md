# Replacement Taskbar Specification

This document describes the lifecycle, high-resolution icon pipeline, GPU Liquid / Frozen Glass compositor, and two-pane Studio integration of the **LappyTools Replacement Taskbar**.

---

## 1. Native Taskbar Replacement Lifecycle (`crates/lappy-win32/src/shell.rs`)

1. **DPI & Restore Hooks**: Calls `init_dpi_awareness()` (Per-Monitor V2) and `install_emergency_restore_hooks()` (`SetConsoleCtrlHandler` + panic hook) on startup.
2. **Hide**: Locates `Shell_TrayWnd` (and `Shell_SecondaryTrayWnd` if enabled) and calls `ShowWindow(hwnd, SW_HIDE)`.
3. **Work Area Reservation**: Captures `MONITORINFO::rcWork` prior to modification and applies `SystemParametersInfoW(SPI_SETWORKAREA, 0, &rect, SPIF_SENDCHANGE)` (**never** `SPIF_UPDATEINIFILE`, zero registry writes).
4. **Guaranteed Restore**: Runs automatically on normal quit, tray exit, Studio **Restore Taskbar & Quit**, `Ctrl+C`, panic, or `lappy-taskbar.exe --restore` (`restore-taskbar.bat`).

---

## 2. High-Resolution `64×64` Icon & Backdrop Pipeline (`crates/lappy-win32`)

- **Apps & Pinned `.lnk` Icons (`windows.rs`)**:
  - Resolves UWP `ApplicationFrameHost.exe` child window PIDs via `EnumChildWindows`.
  - Queries `IShellItemImageFactory::GetImage(128×128, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)` first, falling back to `PrivateExtractIconsW(128×128)` and `SHGetFileInfoW`.
  - Downsamples via premultiplied-alpha box filtering (`downsample_rgba_box`) to crisp `64×64` straight RGBA uploaded to `rune::Pixels`.
- **Live Desktop Backdrop Capture (`backdrop.rs`, `apps/lappy-taskbar/src/main.rs`, `compositor.rs`)**:
  - Overlay toggles `exclude_from_capture` (`WDA_EXCLUDEFROMCAPTURE` vs `WDA_NONE`) live via `OverlayHandle::set_exclude_from_capture` when switching **Hide Taskbar in Screenshots** (`hide_in_screenshots`, default `true`; CLI flag `--show-in-screenshots`).
  - Reuses persistent GDI DCs and a top-down `BGRA8` DIB section (`DesktopStripCapturer`, `COLORONCOLOR`, `BitBlt`/`StretchBlt`), uploading directly as `wgpu::TextureFormat::Bgra8Unorm` with zero `.clone()` copies or CPU swizzle.
  - `BackdropPacer` ramps capture from **125 Hz (`8 ms`)** motion bursts down to `16 ms` coasting and `48 ms` idle (waking immediately on `foreground_window_id()` switches), driving `BarGlassCompositor::animating()` at native display-link VSync with **zero UI/Taffy tree rebuilds** while sliding back to `0%` GPU at rest.
  - When `hide_in_screenshots` is `false` (bar stays visible in screenshots), captures a clean backdrop before showing the overlay (and before auto-hide reveal) while pausing continuous background captures so the visible bar never enters a capture feedback loop.

---

## 3. GPU Liquid & Frozen Glass Compositor (`apps/lappy-taskbar/src/compositor.rs`)

- **`GlassStyle` Presets**:
  - `LiquidGlass`: Optical bevel refraction (`11 pt`), depth (`10 pt`), subtle RGB dispersion (`0.14`), silk Fresnel rim (`0.86`), balanced frost (`46%`), luminance-preserving architectural tint (`14%`).
  - `FrozenGlass`: Heavy Kawase pyramid blur (`90%` frost), soft silk rim (`0.68`), diffused Arctic glass veil.
  - `CrystalPrism`: Higher optical dispersion (`0.24`), curved edge magnification (`1.035×`), crystal body (`14%` frost), crisp rim (`1.08`).
  - `SmokedGlass`: High-legibility smoked translucent surface (`74%` frost, `40%` tint), quiet bevel & low rim (`0.48`).
- **Luxury Geometry & Surface Discipline (`apps/lappy-taskbar/src/bar_ui.rs`)**:
  - Zero double shadows (`shadow: 0.0` in `Fx::lens`, single wide ambient shadow + `0.5 pt` hairline border on `island_shell`).
  - Box-free dock tiles with concentric corner radii (`(outer_radius - 6 pt).clamp(9.0, 13.0)`), native uncropped icon silhouettes, subtle hover lift (`scale 1.09`, `-1.5 pt`), and delicate hairline dividers (`0.75 pt`) in the right system cluster.
- **Layouts (`BarLayout`) & Themes (`BarTheme`)**:
  - `SplitIslands`, `FloatingDock`, `FullBar` across `ObsidianGlass`, `MidnightFrost`, `EmeraldCarbon`, `DaylightGlass`.

---

## 4. Drag-to-Reorder & Global `Win + 1..0` Shortcuts

- **Custom Icon Ordering (`crates/lappy-taskbar/src/lib.rs`, `apps/lappy-taskbar/src/bar_ui.rs`)**:
  - Pinned apps receive position-independent IDs (`pin:<lowercase_name>`) alongside running group IDs (`exe:<stem>` / `hwnd:<hwnd>`).
  - Dock tiles handle `El::on_drag` gestures (`Phase::Down`, `Phase::Move`, `Phase::Up`): movement `>= 6 pt` dynamically reorders slots with `tx.animated()` (`motion::SNAPPY`) while clicks (`< 6 pt`) activate via `resolve_entry_activation`.
  - Context menus expose **Move Left** / **Move Right** per icon and **Reset Icon Order** on the bar (and **Reset Order** in Studio -> Dimensions).
  - Custom order persists strictly to `%LOCALAPPDATA%\LappyTools\taskbar_order.txt` (`load_custom_order` / `save_custom_order`) with **zero Windows Registry edits**.
- **Global `Win + 1..0` Hook (`crates/lappy-win32/src/hotkeys.rs`)**:
  - Dedicated background `WH_KEYBOARD_LL` thread intercepts `Win + 1..9` / `Win + 0` (plus `Shift` for new instances) off-thread via an `mpsc` channel, suppresses accidental Start Menu popups with `LLKHF_INJECTED` `VK_NONAME`, and leaves all other chords (`Win+D`, `Win+Tab`, `Ctrl+Win+*`, `Alt+Win+*`) untouched.
  - Cycles focus across grouped windows, restores/toggles single windows, or launches pinned `.lnk` paths against the current custom-ordered `entries` vector; cleanly unhooks on app quit (`stop_win_number_hook()`).

---

## 5. Auto-Hide Floating Taskbar (`AutoHideController`)

- **Edge Proximity & Hysteresis (`crates/lappy-taskbar/src/lib.rs`, `crates/lappy-win32/src/shell.rs`)**:
  - Polls global cursor coordinates every `16 ms` against live monitor geometry (`AUTO_HIDE_REVEAL_ZONE_PT = 4 pt` including slight negative overshoot, `AUTO_HIDE_KEEP_OPEN_PAD_PT = 10 pt`, collapse delay `AUTO_HIDE_DELAY_MS = 220 ms`).
  - Re-entering the keep-open zone cancels any pending collapse timer, and both an interaction hold counter (`hold_open_count`) and live foreground detection (`is_windows_shell_flyout_open()` for `StartMenuExperienceHost`, `SearchHost`, `SearchApp`, and `ShellExperienceHost`) reveal and hold the taskbar open while the Start Menu, Search, Quick Settings, or Notifications flyout is active or while dragging/browsing context menus.
- **Spring Slide, Pre-Reveal Backdrop & Click-Through (`apps/lappy-taskbar/src/bar_ui.rs`, `compositor.rs`)**:
  - Pre-captures live desktop pixels immediately before triggering `AutoHideTransition::Reveal` so the rising glass refracts cleanly on frame 1 without stale backdrop flash or DX12 offscreen-opacity layer glitches.
  - `bar_overlay_view` animates `.offset(0.0, slide_y)` cleanly beyond shadow bounds (`+64 pt`) on `motion::SNAPPY` and marks `bar_row.inert()` when hidden so desktop apps beneath remain clickable.
  - `BarGlassCompositor` skips offscreen `KIND_EFFECT` slots and `spawn_backdrop_capturer` pauses screen captures while collapsed (`0%` idle GPU); `effective_reserve_work_area()` releases `SPI_SETWORKAREA` so windows expand edge-to-edge.
