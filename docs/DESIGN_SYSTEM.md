# LappyTools Design System

LappyTools pairs **optical Liquid / Frozen Glass** desktop overlays with a **two-pane Studio shell** drawn from modern desktop ergonomics (macOS System Settings, Raycast, Linear, and Fluent 2).

---

## 1. Studio Window Shell (`apps/lappy-taskbar/src/settings_ui.rs`)

- **Viewport Sizing**: `940 × 640 pt` default (`860 × 560 pt` minimum) so the entire shell fits comfortably on 13"–16" laptops scaled at `125%`–`150%` DPI without vertical clipping.
- **Two-Pane Architecture**:
  - **Left Navigation Rail (`216 pt`)**:
    - Stepped subtle surface (`oklch(0.145, 0.006, 255)` dark / `oklch(0.955, 0.004, 240)` light) separated by a `1 px` physical hairline divider (`hair = 1.0 / scale`).
    - Compact brand mark (`28 × 28 pt`, `8 pt` radius, 2×2 glass grid) + title (`LappyTools` / `Studio · v0.3`).
    - Grouped uppercase labels (`TASKBAR`, `WORKSPACE`) above restrained monochrome geometric icons and active `3 × 14 pt` accent bar indicators (avoiding saturated icon tile clutter).
    - Pinned footer displaying live **`Zero Registry / In-Memory`** status and destructive **`Restore Taskbar & Quit`** safety escape.
  - **Right Detail Pane (`grow(1.0)`)**:
    - Header bar with page title (`18 pt`, weight `680`), explanatory subtitle (`10.5 pt`), live optical chip (`{Layout} · {Glass}`), and **`Close Settings`** action.
    - Scrollable single-column body with `24 pt` horizontal gutter, `14 pt` section spacing, `12 pt` rounded grouped inset cards, and inset horizontal hairline dividers (`px(14.0)`).
    - Consistent bottom hairline status bar with `status-line` feedback.
- **Theme & Dark/Light Parity**:
  - Dark mode activates for `ObsidianGlass`, `MidnightFrost`, and `EmeraldCarbon`.
  - Light mode (`DaylightGlass`) switches the Studio shell to `tok::theme(false)` and renders bright airy pastel wallpaper orbs behind `preview-stage` so translucent frosted cards evaluate over authentic light surfaces.
- **Typography & Controls**:
  - Row height: `44 pt` with subtitle, `38 pt` single-line; `'tnum' 1` tabular numerals on all slider readouts, keycaps, telemetry, and clocks.
  - Interactive switches (`38 × 22 pt`), sliding-indicator segmented pills (`motion::LEAD`), sliders (`156 pt` track + `44 pt` aligned readout), and tactile keyboard keycaps (`6 pt` radius, crisp border).

---

## 2. Taskbar Glass & Geometry (`bar_ui.rs`, `compositor.rs`, `lappy-taskbar`)

- **Luxurious `Fx::lens` Calibration**:
  - Every `GlassStyle` preset enforces controlled specular rim (`rim <= 1.45`), luminance-preserving architectural tint (`tint_amount <= 0.45`), smooth Kawase frost (`frost`), and Snell bevel refraction (`bevel_pt`, `depth_pt`, `dispersion`).
  - Zero double shadows: `Fx::lens` internal shadow stays `0.0`; elevation relies on a single wide soft ambient shadow + `0.5 pt` hairline border on `island_shell`.
- **Concentric Dock Geometry**:
  - Island radius clamps within `6.0 .. bar_height / 2.0` (`17 pt` default).
  - Box-free dock icon tiles use concentric inner radius `(outer_radius - 6.0).clamp(9.0, 13.0)`, uncropped `64 × 64` native icons, subtle hover magnification (`scale 1.09`, `-1.5 pt` vertical lift), and quiet `0.75 pt` hairline dividers in the right telemetry cluster.
- **Layout Modes (`BarLayout`)**:
  - `SplitIslands`: Left Start/Search/Task View pill, centered App Dock pill, right Telemetry/Clock/Settings pill.
  - `FloatingDock`: Single unified floating centered glass dock.
  - `FullBar`: Edge-to-edge full-width taskbar (`margin = 0`, `radius = 0`).
