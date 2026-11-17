# LappyTools

**LappyTools** is a modular Windows UI and desktop shell customizer framework written in Rust and built on [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) & **`rune-fx`** — a 120 Hz GPU-rendered native UI and optical shader framework with analytic spring motion and deterministic headless agent tooling.

---

## Architecture & Workspace Layout

```text
LappyTools/
├── Cargo.toml                 # Workspace root, Rune + rune-fx rev pin & crates.io vendor patches
├── .cargo/config.toml         # Windows GNU/UCRT dlltool configuration for Rune
├── run-studio.bat             # One-click Windows desktop launcher for LappyTools Studio
├── assets/
│   └── wallpapers/            # Bundled looping MP4 (cyber-neon-loop.mp4) & GIF (synthwave-pulse.gif)
├── crates/
│   ├── lappy-core/            # CustomizerModule trait, RgbaColor, ThemeAccent & LiquidGlassConfig
│   ├── lappy-xaml-tap/        # In-process XAML Diagnostics TAP DLL (lappy_xaml_tap.dll) for explorer.exe & StartMenuExperienceHost.exe
│   ├── lappy-win32/           # InitializeXamlDiagnosticsEx injector, WCA/DWM, SetWindowRgn & SPI_SETDESKWALLPAPER
│   ├── lappy-taskbar/         # Taskbar & Start Menu Liquid Glass engine & presets
│   └── lappy-wallpaper/       # Linux-style Wallpaper Switcher (Shaders, GIF, MP4, Images & Transitions)
├── apps/
│   └── lappy-taskbar/         # Modular Rune Studio app:
│       └── src/
│           ├── main.rs        # Single-instance background daemon, GIF streamer & Win11 enforcer
│           ├── state.rs       # Modular state (StudioTab, LiveWidgets, MediaWallpaperRuntime)
│           ├── compositor.rs  # rune-fx GPU Compositor (Fx::lens Liquid Glass & Shader Wallpapers)
│           └── ui.rs          # Design-system UI (Sidebar rail + Live Stage + 4 Contextual Tabs)
└── docs/
    ├── ARCHITECTURE.md        # Framework design, crate graph & lifecycle contracts
    ├── TASKBAR_SPEC.md        # Liquid Glass optics, Win32/DWM protocol & Wallpaper Switcher spec
    └── ROADMAP.md             # Multi-phase roadmap for the Windows UI customizer suite
```

---

## Key Capabilities

### 1. Native In-Process **Liquid Glass** for Windows 11 Taskbar & Start Menu (`lappy-xaml-tap` + `lappy-win32` + `rune-fx`)
- **Direct XAML Visual Tree Styling (`InitializeXamlDiagnosticsEx` + `IVisualTreeService2`)**: Rather than drawing a fake floating overlay bar, `lappy-win32` injects [`lappy_xaml_tap.dll`](crates/lappy-xaml-tap/src/lib.rs) directly into `explorer.exe` (`Taskbar.View.dll`) and `StartMenuExperienceHost.exe` / `SearchHost.exe` (`StartDocked`). It hooks `Rectangle#BackgroundFill`, `Rectangle#BackgroundStroke`, `Border#AcrylicBorder`, `Border#AcrylicOverlay`, and `Border#AppBorder` on the target XAML UI thread to apply real translucent glass fills, specular Fresnel borders (`Stroke` / `BorderBrush`), rounded pill geometry (`RadiusX` / `RadiusY` / `CornerRadius`), and floating margins (`Margin`).
- **Hardware DWM Backdrop & Region Clipping**: Combines in-process XAML styling with `SetWindowCompositionAttribute` (`ACCENT_ENABLE_BLURBEHIND`, `ACCENT_ENABLE_ACRYLICBLURBEHIND`, `ACCENT_ENABLE_TRANSPARENTGRADIENT`), `DwmSetWindowAttribute` (`DWMWA_SYSTEMBACKDROP_TYPE`, `DWMWA_WINDOW_CORNER_PREFERENCE`, `DWMWA_BORDER_COLOR`), and DPI-aware `CreateRoundRectRgn` / `SetWindowRgn` across `Shell_TrayWnd` and `Shell_SecondaryTrayWnd`.
- **Thin-Surface Optical Lens Preview (`Fx::lens`)**: Interactive Studio stage previews superellipse bevel refraction (`n = 1.5`), chromatic RGB dispersion, sky Fresnel rim highlights, and dual-filter pyramid frost blur over your live wallpaper.

### 2. Linux-Style Wallpaper Switcher & Live Wallpapers (`lappy-wallpaper`)
- **4 Media & Procedural Sources**:
  - **120 Hz GPU Shaders (`rune-fx`)**: *Aurora Borealis*, *Cyber Mesh Dusk*, *Liquid Chrome*, *Fluted Glass Prism*, and *Solar Plasma*.
  - **Looping `.MP4` Video Wallpapers**: Hardware-accelerated via Rune's Windows Media Foundation + DXVA D3D11/D3D12 zero-copy `Player`.
  - **Animated `.GIF` Live Wallpapers**: Frame-accurate background decoder streaming into `rune::Pixels` + OS desktop sync.
  - **Windows 11 HD & Custom Images**: Auto-discovers `C:\Windows\Web\Wallpaper` themes and supports native file picking (`GetOpenFileNameW`) or drag-and-drop onto the Studio window.
- **Smooth Transitions (`swww` / `hyprpaper` inspired)**: Choose between *Dissolve Crossfade* (`El::dissolve()`), *Zoom Morph*, *Slide Push*, and *Instant* transitions.

### 3. Background Daemon & Single-Instance Lifecycle
- Built with `rune::single_instance("com.lappytools.studio")` and `App::keep_running()`: closing the Studio window hides it to the background while keeping your Taskbar/Start Menu Liquid Glass, desktop overlay bar, and live wallpaper running. Re-running `.\run-studio.bat` immediately brings the Studio window back to the foreground.

---

## Quickstart & Commands

### 1. Launch the Interactive Desktop Studio
Run from your terminal or double-click [`run-studio.bat`](run-studio.bat):
```powershell
.\run-studio.bat
```

### 2. Run Automated Tests
```powershell
cargo test --workspace
```

### 3. Headless Snapshot & Element Tree Inspection
```powershell
cargo run -p lappy-taskbar-app -- --snap studio-liquid-glass.png --scene liquid-glass --scale 2
cargo run -p lappy-taskbar-app -- --snap studio-glass-tab.png --scene glass-tab --scale 2
cargo run -p lappy-taskbar-app -- --snap studio-wallpapers.png --scene wallpapers-tab --scale 2
cargo run -p lappy-taskbar-app -- --tree tree.json
```
