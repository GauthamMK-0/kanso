# LappyTools Architecture

**LappyTools** is a modular Windows UI & shell customization framework written in Rust and powered by [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune).

---

## 1. Design Principles

1. **Modular Customizer Architecture**: Every Windows shell target (Taskbar, Window Frames/DWM, Status Bar/Widgets, App Launcher) is implemented as an independent crate conforming to the `lappy_core::CustomizerModule` trait.
2. **Hybrid Customization Engine**:
   - **Native Win32/DWM Layer (`lappy-win32`)**: Modifies existing Windows Explorer (`explorer.exe`) shell surfaces in-place with zero polling overhead and restores stock Windows state cleanly on reset or exit.
   - **GPU Overlay Layer (`rune`)**: Renders 120 Hz GPU-accelerated custom bars, pills, and widgets directly via Rune's `wgpu` D3D12 uber-shader pipeline and `WindowOptions::overlay`.
3. **Deterministic Headless Verification**: Every Rune view and customizer state can be rendered offscreen (`--snap <path>.png`), inspected as an accessibility/layout element tree (`--tree`), or driven via unit tests (`rune::Runtime`) without mutating the host desktop during automated tests.
4. **Zero-Cost Idle**: Following Rune's performance rules, windows draw zero frames when idle, use analytic springs (`rune::tok::motion`) for transitions, and keep all state deterministic.

---

## 2. Crate Graph & Responsibilities

```mermaid
flowchart LR
    subgraph Apps["Applications (apps/)"]
        APP["apps/lappy-taskbar"]
    end

    subgraph Modules["Customizer Modules (crates/)"]
        MOD_TB["crates/lappy-taskbar"]
    end

    subgraph Foundation["Core Framework (crates/)"]
        CORE["crates/lappy-core"]
        WIN["crates/lappy-win32"]
    end

    subgraph External["External Dependencies"]
        RUNE["anomalyco/rune (GPU UI & Overlays)"]
        WINSYS["Win32 / DWM (user32, dwmapi)"]
    end

    APP --> MOD_TB
    APP --> CORE
    APP --> RUNE
    MOD_TB --> CORE
    MOD_TB --> WIN
    WIN --> CORE
    WIN --> WINSYS
```

### `crates/lappy-core`
- Defines the core traits and value types shared across all LappyTools customizers:
  - `CustomizerModule`: Lifecycle contract (`id`, `name`, `description`, `is_enabled`, `apply`, `restore_default`, `status`).
  - `RgbaColor`: Straight-alpha RGBA color representation with conversions to Win32 `COLORREF` (`0x00BBGGRR`), `ACCENT_POLICY` `ABGR` (`0xAABBGGRR`), CSS hex strings, and normalized `[f32; 4]` floats for Rune.
  - `ThemeAccent`: Curated palette metadata matching Rune's 6 semantic accents plus custom tint recipes.
  - `ApplyReport`: Structured diagnostic output from applying or resetting a module (handles modified, dry-run status, platform messages).

### `crates/lappy-win32`
- Encapsulates all Windows-specific FFI (`user32.dll` and `dwmapi.dll`) behind safe Rust APIs:
  - **Window Discovery**: Locates primary (`Shell_TrayWnd`) and secondary (`Shell_SecondaryTrayWnd`) taskbar `HWND`s.
  - **Composition Attributes**: Calls `SetWindowCompositionAttribute` with `WCA_ACCENT_POLICY` (`19`) and `ACCENT_POLICY` structs to configure `ACCENT_DISABLED`, `ACCENT_ENABLE_GRADIENT`, `ACCENT_ENABLE_TRANSPARENTGRADIENT`, `ACCENT_ENABLE_BLURBEHIND`, and `ACCENT_ENABLE_ACRYLICBLURBEHIND`.
  - **DWM Attributes**: Calls `DwmSetWindowAttribute` for `DWMWA_WINDOW_CORNER_PREFERENCE` (`33`) and `DWMWA_BORDER_COLOR` (`34`).
  - **Safe Dry-Run / Headless Backend**: Provides `TaskbarBackendMode::{LiveWin32, Simulated}` so unit tests and headless `--snap` runs never mutate the developer's active Windows taskbar unless triggered interactively.

### `crates/lappy-taskbar`
- Implements the Phase 1 **Taskbar Customizer Module**:
  - `TaskbarConfig`: Complete declarative configuration for native taskbar styling and hybrid Rune overlay bar parameters:
    - `backdrop`: `BackdropKind` (`Native`, `Clear`, `Blur`, `Acrylic`, `Solid`)
    - `accent_index`: Index into the 6 curated LappyTools / Rune accents
    - `tint_opacity`: `0.0..=1.0` tint strength
    - `blur_sigma`: `0.0..=32.0` Gaussian blur sigma (in points)
    - `corner_radius`: `0.0..=24.0` corner rounding (in points)
    - `floating_margin`: `0.0..=16.0` dock inset margin (in points)
    - `show_border`: Top specular hairline border toggle
    - `secondary_monitors`: Whether to style `Shell_SecondaryTrayWnd` instances
    - `overlay_mode`: `OverlayBarMode` (`Off`, `TopPill`, `BottomDock`, `CompactHud`)
  - `TaskbarPreset`: Built-in one-click presets (`Acrylic Cyber`, `Crystal Clear`, `Aero Blur`, `Obsidian Dock`, `Emerald Float`, `Windows Native`).
  - `TaskbarModule`: Stateful manager implementing `CustomizerModule`, tracking applied count, last `ApplyReport`, and Win32 `ACCENT_POLICY` translation.

### `apps/lappy-taskbar`
- The Rune desktop application for configuring, previewing, and running the Taskbar Customizer:
  - **Interactive Live Preview Canvas**: Simulates a desktop wallpaper and window stack with a live taskbar rendered using Rune's GPU `El::backdrop_blur(sigma)`, dynamic corner radius, floating margins, pinned app icons, system tray, and optional hybrid Rune overlay pill.
  - **Studio Control Deck**: Spring-animated segmented controls, color swatch radio group, continuous drag sliders (`opacity`, `blur_sigma`, `corner_radius`, `floating_margin`), toggle switches, and preset cards.
  - **Desktop Overlay Mode**: Supports launching with `--overlay` or toggling the hybrid Rune overlay bar inside the Studio.
  - **Headless Scenes**: Built-in scenes (`acrylic`, `clear`, `blur`, `solid`, `light`, `overlay`) for instant visual regression and agent inspection.
