# LappyTools Roadmap

LappyTools is structured as a multi-phase Windows UI & shell customization suite built on [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune).

```mermaid
flowchart LR
    P1["Phase 1: Taskbar Backdrop, Appearance & Hybrid Rune Overlay (Current)"] --> P2["Phase 2: Dynamic Window States & Taskbar Geometry"]
    P2 --> P3["Phase 3: Custom Rune Status Bar & Desktop Widgets"]
    P3 --> P4["Phase 4: Window Manager, DWM Frame Styler & Quick Launcher"]
```

---

## Phase 1 — Taskbar Backdrop, Appearance & Hybrid Overlay (Current)
- [x] Establish modular Cargo workspace (`lappy-core`, `lappy-win32`, `lappy-taskbar`, `apps/lappy-taskbar`).
- [x] Integrate `anomalyco/rune` with Windows GPU rendering (`wgpu` D3D12) and headless snapshot/tree tooling.
- [x] Implement safe Win32 taskbar handle discovery (`Shell_TrayWnd`, `Shell_SecondaryTrayWnd`) and composition/DWM styling (`SetWindowCompositionAttribute` + `DwmSetWindowAttribute`).
- [x] Support 5 backdrop modes (`Native`, `Clear`, `Blur`, `Acrylic`, `Solid`), 6 semantic OKLCH/RGBA accent tints, continuous opacity, blur $\sigma$, corner radius, floating margins, and specular borders.
- [x] Build the Rune Studio UI with a live 120 Hz `backdrop_blur` taskbar preview canvas, preset switcher, and hybrid Rune GPU overlay bar modes (`Off`, `TopPill`, `BottomDock`, `CompactHud`).
- [x] Integrate live system telemetry widgets (`clock_hm`, `clock_hms`, `active_window` title, CPU/RAM load via `rune::LiveText` and `rune::Live<[f32; 4]>`) across both the Studio and the desktop `App::overlay` bar.
- [x] Provide comprehensive unit tests and headless PNG/element-tree verification.

---

## Phase 2 — Dynamic Window States & Taskbar Geometry (`v0.2`)
- [ ] **Foreground & Maximized Window Watcher**: Hook `SetWinEventHook` (`EVENT_SYSTEM_FOREGROUND`, `EVENT_OBJECT_LOCATIONCHANGE`) to detect when a window is maximized on a monitor, when the Start Menu or Search flyout is open, or when Battery Saver is active.
- [ ] **State-Driven Backdrop Rules**: Automatically transition taskbar backdrop (e.g., `Clear` on desktop $\rightarrow$ `Acrylic` or `Solid` when a window is maximized).
- [ ] **Taskbar Segmentation & Rounded Regions**: Apply dynamic `SetWindowRgn` / DWM geometry clipping (similar to RoundedTB) to split the native taskbar into independent app-dock and system-tray islands.
- [ ] **Taskbar Icon Centering & Visibility Controls**: Toggle Start button, Search box, Task View button, and system tray clock visibility.

---

## Phase 3 — Custom Rune Status Bar & Desktop Widgets (`v0.3`)
- [ ] **Multi-Monitor Rune Edge Overlays**: Mount persistent non-activating Rune overlay bars (`WS_EX_NOACTIVATE`) with `SHAppBarMessage` work-area reservation.
- [ ] **Built-In Bar Widgets**:
  - Active Window Title & App Icon (`rune::ImageCache::app_icon`)
  - Virtual Desktop / Workspace Switcher with Rune matched-geometry (`El::matched`) pill indicator
  - Live CPU / Memory / GPU / Battery telemetry using `rune::LiveText` & `rune::Live<f32>` (zero view rebuilds)
  - Media Session Controller (Windows `GlobalSystemMediaTransportControlsSessionManager`) with album art & spring play/pause transitions

---

## Phase 4 — Unified Windows Customizer Suite (`v0.4+`)
- [ ] **`crates/lappy-borders`**: Custom DWM active/inactive window border colors, corner rounding overrides, and Mica/Acrylic titlebar injection across third-party Win32 apps.
- [ ] **`crates/lappy-launcher`**: Command-palette style keyboard launcher (`Alt+Space`) built on Rune's `WindowOptions::launcher_panel()` and `rune::Latest<T>` off-thread search indexer.
- [ ] **Profile Import/Export & Hot-Reload**: JSON/TOML theme bundles shareable across machines.
