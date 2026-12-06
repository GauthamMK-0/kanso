# LappyTools Architecture

**LappyTools** (`v0.3`) is a modular, Seelen-UI-inspired **Windows 11 Replacement Taskbar** and extensible desktop **Studio Shell** written in Rust and powered by [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) and **`rune-fx`**.

---

## Workspace Structure & Crate Graph

```mermaid
flowchart LR
    subgraph App["apps/lappy-taskbar (crate: lappy-taskbar-app, bin: lappy-taskbar)"]
        MAIN["main.rs (CLI --restore/--settings/--snap, Tray, Poller, Auto-Hide & Backdrop Threads)"]
        COMP["compositor.rs (BarGlassCompositor & SettingsGlassCompositor + rune-fx Bgra8Unorm)"]
        STATE["state.rs (BarOverlayState, SettingsState, SettingsTab, LiveTelemetry)"]
        BAR["bar_ui.rs (OverlayInput::Regions Glass Islands, Drag-Reorder & Context Menu)"]
        SET["settings_ui.rs (Two-Pane LappyTools Studio Shell + Live Preview Stage)"]
    end

    subgraph Domain["crates/lappy-taskbar"]
        TB["lib.rs (BarLayout, BarTheme, GlassStyle, AutoHideController, BackdropPacer, Order Store)"]
    end

    subgraph Win32["crates/lappy-win32 (Zero Registry)"]
        SHELL["shell.rs (Per-Monitor V2 DPI, ShowWindow SW_HIDE/SW_SHOW, SPI_SETWORKAREA)"]
        WINS["windows.rs (EnumWindows, DWMWA_CLOAKED, UWP Child PID, 64x64 RGBA Icons)"]
        BKG["backdrop.rs (Persistent DesktopStripCapturer BGRA8 DIB + COLORONCOLOR StretchBlt)"]
        ACT["actions.rs (SetForegroundWindow, ShellExecuteW, SendInput Chords)"]
        HK["hotkeys.rs (Background WH_KEYBOARD_LL Hook for Win+1..0 & Win+Shift+1..0)"]
        TEL["telemetry.rs (GetSystemTimes, GlobalMemoryStatusEx, GetSystemPowerStatus)"]
    end

    CORE["crates/lappy-core (RgbaColor, ThemeAccent, CustomizerModule)"]

    MAIN --> COMP
    MAIN --> STATE
    MAIN --> BAR
    MAIN --> SET
    BAR --> TB
    BAR --> Win32
    SET --> TB
    SET --> Win32
    STATE --> TB
    STATE --> Win32
    COMP --> TB
    TB --> CORE
    TB --> Win32
```

---

## Runtime Architecture & Threads

1. **Main UI + Compositor Thread (`rune::App` + `OverlayHandle<BarOverlayState>`)**:
   - Hosts the click-through desktop overlay (`OverlayInput::Regions`) and the optional **LappyTools Studio** window (`windowless()` unless `--settings`, tray click, or `⚙` button opens it).
   - Drives **Liquid Glass** & **Frozen Glass** shaders in `BarGlassCompositor` and `SettingsGlassCompositor`.
2. **Desktop Poller Thread (`spawn_desktop_poller`)**:
   - Polls open windows (`enumerate_taskbar_windows`), pinned shortcuts (`discover_pinned_shortcuts`), custom slot order (`shared_order`), and hardware metrics every `250 ms`.
   - Extracts & caches `64×64` high-DPI icons once per `icon_key`, pushes UI updates **only when `entry_signature` changes**, and updates telemetry through `rune::LiveText` with zero layout rebuilds.
3. **Adaptive Desktop Backdrop Thread (`spawn_backdrop_capturer`)**:
   - Uses persistent GDI DCs + raw `BGRA8` DIB memory (`DesktopStripCapturer`) when `hide_in_screenshots == true` (`WDA_EXCLUDEFROMCAPTURE`) and the bar is visible.
   - `BackdropPacer` adapts from **125 Hz (`8 ms`)** bursts down to `16 ms` and `48 ms` idle, waking Rune's compositor via `BarGlassCompositor::animating()` at VSync with zero Taffy/UI rebuilds.
4. **Auto-Hide Proximity Monitor (`spawn_auto_hide_monitor`)**:
   - Polls cursor position and `is_windows_shell_flyout_open()` every `16 ms`, running `AutoHideController` edge-reveal & `220 ms` hysteresis logic and pre-capturing backdrop pixels cleanly prior to reveal.
5. **Global Hotkey Hook Thread (`hotkeys::start_win_number_hook`)**:
   - Low-overhead `WH_KEYBOARD_LL` pump dispatching `Win+1..0` / `Win+Shift+1..0` activations over an `mpsc` channel, unhooked cleanly on quit.
