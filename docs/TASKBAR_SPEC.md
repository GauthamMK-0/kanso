# Taskbar Customizer Specification (Phase 1)

This document specifies the technical behavior, Win32/DWM protocol, visual parameters, and Rune UI structure of the **LappyTools Taskbar Customizer** (`crates/lappy-taskbar` & `apps/lappy-taskbar`).

---

## 1. Native In-Process XAML Visual Tree + DWM Architecture (No Fake Overlays)

On Windows 11 24H2 (`Build 26200`), `Shell_TrayWnd` hosts a XAML Island (`Taskbar.View.dll` inside `explorer.exe`) whose `Rectangle#BackgroundFill` paints an opaque/Mica brush over the HWND, while the Start Menu (`StartMenuExperienceHost.exe`) is an AppContainer XAML process whose background is controlled by `Border#AcrylicBorder` and `Border#AcrylicOverlay`. Calling external `SetWindowCompositionAttribute` alone is hidden by these internal XAML brushes.

**LappyTools** modifies the native Windows 11 Taskbar and Start Menu **directly in-place** (with no floating overlay window) by combining two layers:

1. **In-Process XAML Diagnostics Hook (`crates/lappy-xaml-tap` $\rightarrow$ `lappy_xaml_tap.dll`)**:
   - Stage path: `C:\Users\Public\LappyTools\lappy_xaml_tap.dll` (with `ALL APPLICATION PACKAGES` `*S-1-15-2-1:(OI)(CI)(RX)` read/execute ACLs so both `explorer.exe` and AppContainer `StartMenuExperienceHost.exe` / `SearchHost.exe` can load it).
   - Injected via `InitializeXamlDiagnosticsEx` exported by `Windows.UI.Xaml.dll`.
   - Implements `IClassFactory`, `IObjectWithSite`, and `IVisualTreeServiceCallback2` (`IVisualTreeService2`).
   - Directly styles:
     - **Windows 11 Taskbar (`explorer.exe`)**: `Rectangle#BackgroundFill` (`Fill`, `Opacity`, `RadiusX`, `RadiusY`, `Margin`, `Stroke`, `StrokeThickness`) and `Rectangle#BackgroundStroke` (`Opacity = 0.0`).
     - **Windows 11 Start Menu (`StartMenuExperienceHost.exe` / `SearchHost.exe`)**: `Border#AcrylicBorder`, `Border#AppBorder`, `Border#TaskbarSearchBackground` (`Background` `AcrylicBrush` `TintColor`/`TintOpacity`/`TintLuminosityOpacity`, `CornerRadius`, `BorderBrush`, `BorderThickness`), `Border#AcrylicOverlay` (`Opacity = 0.0`), and `Grid#PageRoot` / `Grid#MainMenu`.
   - Polls `C:\Users\Public\LappyTools\lappy_xaml.cfg` on a 150 ms UI-thread timer (`SetTimer`) so slider and preset adjustments in LappyTools Studio update the live Windows 11 Taskbar and Start Menu immediately.
2. **Hardware DWM Composition & Window Region Layer (`crates/lappy-win32`)**:
   - Applies `SetWindowCompositionAttribute` (`ACCENT_ENABLE_BLURBEHIND`, `ACCENT_ENABLE_ACRYLICBLURBEHIND`, `ACCENT_ENABLE_TRANSPARENTGRADIENT`) to `Shell_TrayWnd` and `Shell_SecondaryTrayWnd` so hardware DWM blur/refraction shines directly through the translucent XAML `Rectangle#BackgroundFill`.
   - Applies DPI-aware `CreateRoundRectRgn` + `SetWindowRgn` for rounded floating dock geometry.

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
