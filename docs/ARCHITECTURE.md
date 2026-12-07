# Kanso Architecture

**Kanso** (`v0.3`) is a modular, zero-registry **Windows 10/11 desktop customization framework** written in Rust.

---

## Workspace Structure & Crate Graph

```mermaid
flowchart LR
    subgraph Domain["crates/kanso-taskbar"]
        TB["lib.rs (BarLayout, BarTheme, GlassStyle, AutoHideController, BackdropPacer, Order Store)"]
    end

    subgraph Win32["crates/kanso-win32 (Zero Registry)"]
        SHELL["shell.rs (Per-Monitor V2 DPI, ShowWindow SW_HIDE/SW_SHOW, SPI_SETWORKAREA)"]
        WINS["windows.rs (EnumWindows, DWMWA_CLOAKED, UWP Child PID, 64x64 RGBA Icons)"]
        BKG["backdrop.rs (Persistent DesktopStripCapturer BGRA8 DIB + COLORONCOLOR StretchBlt)"]
        ACT["actions.rs (SetForegroundWindow, ShellExecuteW, SendInput Chords)"]
        HK["hotkeys.rs (Background WH_KEYBOARD_LL Hook for Win+1..0 & Win+Shift+1..0)"]
        TEL["telemetry.rs (GetSystemTimes, GlobalMemoryStatusEx, GetSystemPowerStatus)"]
    end

    CORE["crates/kanso-core (RgbaColor, ThemeAccent, CustomizerModule)"]

    TB --> CORE
    TB --> Win32
```

- **Strict Acyclic DAG**: `kanso-core` and `kanso-taskbar` remain free of raw Win32 FFI so domain logic, state machines, and invariants run headlessly in unit tests.
- **Zero-Registry Safety**: `kanso-win32` performs all shell visibility and work-area mutations strictly in memory (`ShowWindow` + `SPI_SETWORKAREA` with `SPIF_SENDCHANGE` only), enforced by `scripts/check-registry-guard.ps1`.
- **Legacy Archive (`legacy/`)**: The earlier Rune + `wgpu` DX12 prototype (`legacy/lappy-taskbar/`, `legacy/run-studio.bat`, `legacy/restore-taskbar.bat`) is preserved outside the active workspace for reference.
