# LappyTools Roadmap

**LappyTools** is an in-memory, zero-registry Windows 11 desktop customization suite built on [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) and **`rune-fx`**.

```mermaid
flowchart LR
    P1["Phase 1: Core Architecture & Studio Foundation (Done)"] --> P2["Phase 2: Replacement Taskbar & Liquid Glass (Done)"]
    P2 --> P3["Phase 3: Ergonomics, Performance, Studio Shell & CI (Current)"]
    P3 --> P4["Phase 4: Multi-Monitor & Expanded Desktop Customizers"]
```

---

## Phase 1 — Core Workspace & Glass Foundation (`v0.1` · Completed)
- [x] Modular Cargo workspace (`lappy-core`, `lappy-win32`, `lappy-taskbar`, `apps/lappy-taskbar`) with strict zero-registry discipline.
- [x] Pure in-memory native taskbar hiding (`Shell_TrayWnd`), work-area reservation (`SPI_SETWORKAREA` + `SPIF_SENDCHANGE`), and automatic crash/Ctrl+C/quit restoration.
- [x] `64×64` premultiplied-alpha supersampled icon extraction across Win32, `.lnk` shortcuts, and UWP `ApplicationFrameHost` windows.
- [x] `rune-fx` `Fx::lens` Liquid Glass, Frozen Glass, Crystal Prism, and Smoked presets across Split Islands, Floating Dock, and Full Bar layouts.

---

## Phase 2 — Taskbar Ergonomics & Shell Integration (`v0.2` · Completed)
- [x] **Drag-to-Reorder & Context Menus**: Horizontal slot dragging (`>= 6 pt`), Move Left / Move Right menu actions, and `%LOCALAPPDATA%\LappyTools\taskbar_order.txt` persistence.
- [x] **Global `Win + 1..0` Shortcuts**: Off-thread `WH_KEYBOARD_LL` hook supporting focus, multi-window cycling, minimize toggle, and `Win + Shift + 1..0` new instances with hover key badges.
- [x] **Auto-Hide Floating Taskbar**: Per-Monitor V2 DPI edge proximity (`4 pt`), hysteresis keep-open zone, interaction hold guards, and automatic Start/Search/Quick Settings flyout reveal.
- [x] **Screenshot Privacy Toggle**: Live `WDA_EXCLUDEFROMCAPTURE` vs `WDA_NONE` switching with feedback-loop capture prevention.

---

## Phase 3 — Optical Luxury, Streaming Performance, Studio Shell & Guardrails (`v0.3` · Completed)
- [x] **High-Framerate Zero-Copy Glass**: Persistent `DesktopStripCapturer` (`COLORONCOLOR`, direct `BGRA8` -> `Bgra8Unorm`), `BackdropPacer` (`125 Hz` bursts -> calm idle), and compositor `animating()` VSync streaming.
- [x] **Luxury Optical Calibration**: Luminance-preserving tints, balanced Fresnel rims, single-shadow concentric geometry, and crisp Daylight Glass light-mode legibility.
- [x] **Two-Pane LappyTools Studio UI**: Scalable `(940 × 640 pt)` desktop shell (`Appearance`, `Dimensions`, `Shell & Privacy`, `Shortcuts`, `Diagnostics`) fitting laptops cleanly.
- [x] **AI Agent Guardrails & GitHub Actions CI**: `AGENTS.md`, `DESIGN_SYSTEM.md`, `scripts/check-registry-guard.ps1`, expanded headless tests, and `.github/workflows/ci.yml`.

---

## Phase 4 — Multi-Monitor & Expanded Customizer Suite (`v0.4+` · Planned)
- [ ] **Multi-Monitor Secondary Taskbars**: Independent per-display replacement overlays mounted dynamically per `MONITORINFO`.
- [ ] **Extensible Studio Modules (`crates/lappy-core::CustomizerModule`)**:
  - **`lappy-borders`**: Per-window DWM active/inactive border accents and corner radius overrides.
  - **`lappy-launcher`**: Keyboard command palette (`Alt+Space`) integrated into LappyTools Studio.
- [ ] **Theme Profile Import / Export**: Portable JSON/TOML theme & layout presets plus tray Quick Settings / System Tray overflow flyout improvements.
