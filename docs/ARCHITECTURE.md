# LappyTools Architecture

**LappyTools** is scoped down to a fast, modular, Seelen-UI-inspired **Windows 11 Replacement Taskbar** written in Rust and powered by [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune).

---

## Workspace Structure

```mermaid
flowchart LR
    subgraph App["apps/lappy-taskbar (Rune Replacement Taskbar + GPU Glass + Poller)"]
        MAIN["main.rs (CLI --restore/--settings, Tray, Poller & Backdrop Capturer)"]
        COMP["compositor.rs (BarGlassCompositor & SettingsGlassCompositor + rune-fx)"]
        STATE["state.rs (BarOverlayState, SettingsState, LiveTelemetry)"]
        BAR["bar_ui.rs (OverlayInput::Regions Glass Islands + Static Preview)"]
        SET["settings_ui.rs (Layout, Glass Style, Frost/Refraction, Geometry & Shell)"]
    end

    subgraph Domain["crates/lappy-taskbar"]
        TB["BarLayout, BarTheme, GlassStyle, GlassParams, merge_taskbar_entries()"]
    end

    subgraph Win32["crates/lappy-win32 (Zero Registry)"]
        SHELL["shell.rs (ShowWindow SW_HIDE/SW_SHOW, SPI_SETWORKAREA SPIF_SENDCHANGE)"]
        WINS["windows.rs (EnumWindows, UWP Child PID, 64x64 High-Res RGBA Icons)"]
        BKG["backdrop.rs (GetDC + StretchBlt HALFTONE Strip Capture)"]
        ACT["actions.rs (SetForegroundWindow, ShellExecuteW, SendInput Chords)"]
        TEL["telemetry.rs (GetSystemTimes, GlobalMemoryStatusEx, GetSystemPowerStatus)"]
    end

    CORE["crates/lappy-core (RgbaColor, ThemeAccent, CustomizerModule)"]

    MAIN --> COMP
    MAIN --> STATE
    MAIN --> BAR
    MAIN --> SET
    COMP --> TB
    BAR --> TB
    BAR --> Win32
    SET --> TB
    SET --> Win32
    TB --> CORE
    TB --> Win32
```

---

## Core Design Principles

1. **Zero Persistent OS Mutations**: No registry keys (`StuckRects3`, startup entries, or `SPIF_UPDATEINIFILE`) are ever written. All desktop work-area reservations and taskbar hide states live strictly in memory.
2. **Event-Driven Updates & Zero-Rebuild Telemetry**: Window list updates are pushed to `OverlayHandle` only when the entry signature changes; clock, date, battery, CPU, and RAM stream through `rune::LiveText` with zero layout rebuilds.
3. **True Click-Through Overlay Regions**: The full-width transparent overlay canvas uses `OverlayInput::Regions`, marking only visible islands/bars with `.hit()` so desktop icons and underlying windows receive normal clicks in gaps.
