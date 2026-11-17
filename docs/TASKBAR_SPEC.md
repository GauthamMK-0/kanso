# Taskbar Customizer Specification (Phase 1)

This document specifies the technical behavior, Win32/DWM protocol, visual parameters, and Rune UI structure of the **LappyTools Taskbar Customizer** (`crates/lappy-taskbar` & `apps/lappy-taskbar`).

---

## 1. Hybrid Customization Model

The Taskbar Customizer operates in a **Hybrid** architecture combining two complementary layers:

1. **Native Windows Taskbar Layer (`lappy-win32`)**:
   - Directly styles Windows Explorer's native taskbar windows (`Shell_TrayWnd` on the primary display and `Shell_SecondaryTrayWnd` on secondary displays).
   - Preserves native Windows taskbar behaviors (pinned apps, system tray, notification center, jump lists, Win+number shortcuts) while replacing the DWM composition backdrop, tint, border, and corner rounding.
2. **Rune GPU Overlay Layer (`apps/lappy-taskbar`)**:
   - Supplements or replaces regions of the desktop edge with a 120 Hz GPU-rendered Rune bar (`OverlayBarMode`: `Off`, `TopPill`, `BottomDock`, `CompactHud`).
   - Uses Rune's dual-filter kawase pyramid `El::backdrop_blur(sigma)`, OKLCH color interpolation, and analytic springs (`Spring::new(duration, bounce)`).
   - **Live System Widgets (`rune::LiveText` & `rune::Live`)**:
     - `active_window`: Foreground window title sampled via Win32 `GetForegroundWindow` + `GetWindowTextW`, rendered with `.truncate_fade()`.
     - `cpu_ram_short` / `cpu_ram_detailed`: Real-time delta CPU load (`GetSystemTimes`) and physical RAM usage (`GlobalMemoryStatusEx`) with tabular numerals (`'tnum' 1`).
     - `cpu_bar_rect` / `ram_bar_rect`: Spring-smoothed (`Spring::new(0.24, 0.0)`) `Live<[f32; 4]>` progress bars that animate without view rebuilds.
     - `clock_hm` / `clock_hms`: Local wall-clock time (`GetLocalTime`) bound via `LiveText`.

---

## 2. Win32 Composition & DWM Protocol

### 2.1 `SetWindowCompositionAttribute` (`user32.dll`)

Windows 10 and Windows 11 expose window composition attributes through the undocumented-but-stable `SetWindowCompositionAttribute(HWND, *mut WINDOWCOMPOSITIONATTRIBDATA)` entry point in `user32.dll`.

```rust
#[repr(C)]
pub struct AccentPolicy {
    pub accent_state: u32,
    pub accent_flags: u32,
    pub gradient_color: u32, // 0xAABBGGRR
    pub animation_id: u32,
}

#[repr(C)]
pub struct WindowCompositionAttribData {
    pub attrib: u32, // WCA_ACCENT_POLICY = 19
    pub pv_data: *mut AccentPolicy,
    pub cb_data: usize,
}
```

| `BackdropKind` | `accent_state` | `accent_flags` | `gradient_color` (`0xAABBGGRR`) | Notes |
| :--- | :--- | :--- | :--- | :--- |
| `Native` | `0` (`ACCENT_DISABLED`) | `0` | `0x00000000` | Restores stock Windows taskbar backdrop. |
| `Solid` | `1` (`ACCENT_ENABLE_GRADIENT`) | `2` | `0xFFBBGGRR` | Solid tint color (alpha forced to `0xFF`). |
| `Clear` | `2` (`ACCENT_ENABLE_TRANSPARENTGRADIENT`) | `2` | `0xAABBGGRR` | Crystal-clear transparency with optional tint overlay. |
| `Blur` | `3` (`ACCENT_ENABLE_BLURBEHIND`) | `2` | `0xAABBGGRR` | DWM Gaussian blur behind taskbar with tint. |
| `Acrylic` | `4` (`ACCENT_ENABLE_ACRYLICBLURBEHIND`) | `2` | `0xAABBGGRR` | Frosted Acrylic blur; alpha `0x00` is clamped to `0x01` to avoid a known Win32 bug where `0x00` disables Acrylic. |

> [!NOTE]
> In `ACCENT_ENABLE_ACRYLICBLURBEHIND` (`4`), passing an alpha byte of `0x00` in `gradient_color` causes Windows DWM to fall back to a broken or completely unblurred surface. `lappy-win32` automatically clamps the alpha channel to a minimum of `0x01` when `BackdropKind::Acrylic` is active.

### 2.2 `DwmSetWindowAttribute` (`dwmapi.dll`)

For Windows 11 (`Build 22000+`), `lappy-win32` additionally configures DWM window attributes on target taskbar handles:
- **`DWMWA_WINDOW_CORNER_PREFERENCE` (`33`)**:
  - `0 pt` radius $\rightarrow$ `DWMWCP_DONOTROUND` (`1`)
  - `1..=8 pt` radius $\rightarrow$ `DWMWCP_ROUNDSMALL` (`3`)
  - `> 8 pt` radius $\rightarrow$ `DWMWCP_ROUND` (`2`)
- **`DWMWA_BORDER_COLOR` (`34`)**:
  - When `show_border == true`, sets a subtle specular/accent `COLORREF` (`0x00BBGGRR`).
  - When `show_border == false` and backdrop is `Clear`, sets `DWMWA_COLOR_NONE` (`0xFFFFFFFE`) to suppress the stock 1px taskbar divider line.

---

## 3. Curated Presets

| Preset ID | Name | Backdrop | Accent | Opacity | Blur $\sigma$ | Radius | Margin | Border |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `acrylic-cyber` | **Acrylic Cyber** | `Acrylic` | Cyan (`1`) | `58%` | `16 pt` | `14 pt` | `6 pt` | On |
| `crystal-clear` | **Crystal Clear** | `Clear` | Obsidian (`0`) | `8%` | `0 pt` | `0 pt` | `0 pt` | Off |
| `aero-glass` | **Aero Glass** | `Blur` | Blue (`2`) | `42%` | `10 pt` | `10 pt` | `4 pt` | On |
| `emerald-dock` | **Emerald Float** | `Acrylic` | Emerald (`3`) | `64%` | `20 pt` | `18 pt` | `10 pt` | On |
| `obsidian-solid` | **Obsidian Solid** | `Solid` | Violet (`4`) | `95%` | `0 pt` | `8 pt` | `2 pt` | On |
| `windows-native` | **Windows Default** | `Native` | Slate (`5`) | `75%` | `6 pt` | `0 pt` | `0 pt` | On |

---

## 4. Studio UI & Headless Verification Contract

The `apps/lappy-taskbar` binary exposes deterministic scenes and element keys for both interactive use and automated headless verification:

- **Element Keys**:
  - `"window"`: Root application container
  - `"preview-stage"`: Live desktop & taskbar simulation viewport
  - `"preview-taskbar"`: Simulated taskbar using `El::backdrop_blur(sigma)`
  - `"preview-overlay-pill"`: Simulated Rune top/bottom hybrid overlay pill
  - `"backdrop-segmented"`: 5-way segmented control (`Native`, `Clear`, `Blur`, `Acrylic`, `Solid`)
  - `"overlay-segmented"`: 4-way segmented control (`Off`, `TopPill`, `BottomDock`, `CompactHud`)
  - `"accent-swatches"`: 6-swatch accent picker
  - `"slider-opacity"`: Tint opacity slider (`0.0..=1.0`)
  - `"slider-blur"`: Backdrop blur sigma slider (`0.0..=32.0`)
  - `"slider-radius"`: Corner radius slider (`0.0..=24.0`)
  - `"slider-margin"`: Floating dock margin slider (`0.0..=16.0`)
  - `"toggle-border"`: Specular top border switch
  - `"toggle-secondary"`: Style secondary monitor taskbars switch
  - `"toggle-auto-apply"`: Live auto-apply to Windows taskbar switch
  - `"btn-apply"`: Apply current configuration to Windows taskbar
  - `"btn-reset"`: Restore stock Windows taskbar appearance
- **Headless CLI Scenes**:
  - `--scene acrylic` (default): Frosted Acrylic dock with 16 pt blur and floating margin
  - `--scene clear`: Crystal-clear minimal taskbar
  - `--scene blur`: Aero Glass blur with top Rune overlay pill active
  - `--scene solid`: High-contrast opaque custom bar
  - `--scene light`: Light appearance theme preview
