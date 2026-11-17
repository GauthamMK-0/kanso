# LappyTools Architecture

**LappyTools** is a modular Windows UI & shell customization framework written in Rust and powered by [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) and **`rune-fx`**.

---

## 1. Design Principles

1. **Spatial Clarity & Modularity (Dieter Rams / Apple HIG / Fluent 2)**:
   - **Left Navigation Rail (`224 pt`)**: Persistent module switcher (`Taskbar & Dock`, `Start Menu & Glass`, `Wallpaper Switcher`, `Background Service`), appearance mode, and live daemon telemetry dock.
   - **Interactive Live Desktop Stage (`236 pt`)**: Real-time composite preview showing the active live wallpaper (`.mp4`, `.gif`, `rune-fx` shader, or HD image) with smooth `El::dissolve()` transitions underneath the refractive **Liquid Glass Start Menu**, **Taskbar**, and **Overlay Bar**.
   - **Contextual Tab Inspector**: Focused, uncluttered controls for the selected module.
2. **True Optical Materials (`LappyCompositor` + `rune-fx`)**:
   - Uses `El::effect(mark).effect_backdrop(true)` and `Renderer::draw_with_backdrop` to execute `rune_fx::Fx::lens(LensParams)` (superellipse Snell's-law refraction, chromatic dispersion, sky fresnel rim, and dual-filter pyramid frost) and 120 Hz procedural wallpaper shaders.
3. **Background Daemon & Zero-Cost Idle**:
   - Uses `rune::single_instance("com.lappytools.studio")` and `App::keep_running()` so closing the window keeps the lightweight background service alive, while resting windows consume 0% GPU.

---

## 2. Crate Graph & Responsibilities

```mermaid
flowchart LR
    subgraph Apps["apps/lappy-taskbar (Modular Studio & Daemon)"]
        MAIN["main.rs (Daemon, GIF Streamer, Enforcer)"]
        STATE["state.rs (AppState, MediaWallpaperRuntime)"]
        COMP["compositor.rs (LappyCompositor + rune-fx)"]
        UI["ui.rs (Rail + Stage + 4 Module Tabs)"]
    end

    subgraph Modules["Pluggable Customizer Modules (crates/)"]
        MOD_TB["crates/lappy-taskbar (Taskbar & Start Menu Glass)"]
        MOD_WP["crates/lappy-wallpaper (Shaders, GIF, MP4, Transitions)"]
    end

    subgraph Foundation["Core Framework & Native Shell Hooks (crates/)"]
        CORE["crates/lappy-core (CustomizerModule, LiquidGlassConfig)"]
        WIN["crates/lappy-win32 (InitializeXamlDiagnosticsEx, WCA/DWM, SetWindowRgn)"]
        TAP["crates/lappy-xaml-tap (In-Process IVisualTreeService2 XAML Hook DLL)"]
    end

    MAIN --> STATE
    MAIN --> COMP
    MAIN --> UI
    STATE --> MOD_TB
    STATE --> MOD_WP
    MOD_TB --> CORE
    MOD_TB --> WIN
    WIN --> TAP
    MOD_WP --> CORE
    MOD_WP --> WIN
```
