# LappyTools

**LappyTools** (`v0.3`) is a Seelen-UI-inspired **Windows 11 Replacement Taskbar** and two-pane **LappyTools Studio** written in Rust and powered by [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) & **`rune-fx`** — featuring crisp **`64×64` high-DPI native app icons** and **real GPU Liquid Glass & Frozen Glass** optical shaders over your live desktop, with **zero Windows Registry edits**.

---

## Key Features

1. **Real GPU Liquid Glass & Frozen Glass (`rune-fx` `Fx::lens`)**:
   - Captures the desktop strip directly behind the taskbar (`DesktopStripCapturer`, persistent GDI DCs + `COLORONCOLOR` `BGRA8` -> `wgpu::TextureFormat::Bgra8Unorm`) while excluding the overlay itself (`WDA_EXCLUDEFROMCAPTURE`, zero feedback loop).
   - `BackdropPacer` ramps capture from **125 Hz (`8 ms`)** bursts down to idle with **zero UI rebuilds**, driving `BarGlassCompositor::animating()` at native VSync and `0%` GPU when idle.
   - 4 Optical Presets: **Liquid Glass**, **Frozen Glass**, **Crystal Prism**, and **Smoked**.
2. **True High-Resolution Native Icons (`64×64` Supersampled)**:
   - Uses Windows Shell's `IShellItemImageFactory::GetImage(128×128)`, `PrivateExtractIconsW(128×128)`, and UWP `ApplicationFrameHost` child-PID resolution, premultiplied-alpha box-downsampled to crisp `64×64` RGBA.
3. **Native Ergonomics — Drag-to-Reorder, Auto-Hide Floating Bar & Global `Win + 1..0` Shortcuts**:
   - Drag taskbar icons horizontally to rearrange slots smoothly (or right-click an icon for **Move Left** / **Move Right**), persisted locally in `%LOCALAPPDATA%\LappyTools\taskbar_order.txt`.
   - **Auto-Hide Floating Taskbar**: slides smoothly off-screen, releases screen work area to maximized apps, pauses captures while collapsed, and pops up cleanly on edge approach or when the Windows Start Menu / Search flyout opens.
   - **Global `Win + 1..0`** (`Win + Shift + 1..0` for new instances) with live hover shortcut badges.
4. **Two-Pane LappyTools Studio Shell (`940 × 640 pt`)**:
   - Spacious grouped sidebar navigation (`Appearance`, `Dimensions`, `Shell & Privacy`, `Shortcuts`, `Diagnostics`), live adaptive Dark & Daylight preview stage, quick keycap reference, zero-registry audit status, and instant recovery controls.
5. **Pure In-Memory Windows 11 Replacement (`Zero Registry Edits`)**:
   - Hides `Shell_TrayWnd` via `ShowWindow(SW_HIDE)` and reserves work area via `SPI_SETWORKAREA` (`SPIF_SENDCHANGE` only). Restores automatically on quit, tray exit, `Ctrl+C`, panic, or `--restore`.

---

## Quickstart

### Launch the Replacement Taskbar & Studio
```powershell
.\run-studio.bat
```
- Click **`⚙`** on the right island (or right-click any island / tray icon) to open **LappyTools Studio**.
- Launch directly with Studio open: `.\run-studio.bat --settings` (optional flags: `--auto-hide`, `--show-in-screenshots`).

### Restore Native Windows Taskbar Anytime
- Click **Restore Taskbar & Quit** in Studio, right-click the bar/tray icon, or run:
```powershell
.\restore-taskbar.bat
```

### Verification, CI Guardrails & Headless Snapshots
```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\msys64\ucrt64\bin;$env:PATH"
powershell -ExecutionPolicy Bypass -File scripts/check-registry-guard.ps1
$env:RUSTFLAGS = "-D warnings"; cargo check --workspace --all-targets; Remove-Item Env:RUSTFLAGS
cargo test --workspace
cargo build --workspace
```

Render 2× headless Studio & taskbar previews (`liquid`, `frozen`, `prism`, `light`, `shell`, `shortcuts`):
```powershell
cargo run --bin lappy-taskbar -- --snap studio-liquid.png --scene liquid --scale 2
cargo run --bin lappy-taskbar -- --snap studio-light.png --scene light --scale 2
cargo run --bin lappy-taskbar -- --snap studio-shell.png --scene shell --scale 2
cargo run --bin lappy-taskbar -- --snap studio-shortcuts.png --scene shortcuts --scale 2
```

---

## Documentation Index

- **[AGENTS.md](AGENTS.md)** — AI agent operating manual, hard invariants, anti-hallucination rules & verification workflow
- **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)** — Crate dependency DAG, threads & runtime dataflow
- **[docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md)** — Two-pane Studio shell tokens, typography ramp & Liquid Glass calibration
- **[docs/TASKBAR_SPEC.md](docs/TASKBAR_SPEC.md)** — Detailed specification of shell lifecycle, backdrop streaming, auto-hide & hotkeys
- **[docs/ROADMAP.md](docs/ROADMAP.md)** — Completed milestones & upcoming multi-monitor / customizer phases
