# Kanso

**Kanso** (`v0.3`) is a modular, zero-registry **Windows 10/11 desktop customization framework** written in Rust.

The active workspace provides the pure Rust domain and in-memory Win32 shell crates (`kanso-core`, `kanso-win32`, `kanso-taskbar`), while the previous Rune + `wgpu` DX12 prototype is archived under `legacy/`.

---

## Workspace Crates

- **`crates/kanso-core`** — Framework primitives (`RgbaColor`, `ThemeAccent`, `ApplyReport`, `CustomizerModule`).
- **`crates/kanso-win32`** — Pure in-memory Win32 backend: Per-Monitor V2 DPI, `Shell_TrayWnd` hide/restore, `SPI_SETWORKAREA` work-area reservation, `EnumWindows` + UWP `ApplicationFrameHost` resolution, `64×64` supersampled icon extraction, `DesktopStripCapturer`, global `Win+1..0` hook, and live CPU/RAM/battery/clock telemetry.
- **`crates/kanso-taskbar`** — Pure domain logic: layouts (`SplitIslands`, `FloatingDock`, `FullBar`), themes, optical glass presets, `AutoHideController`, `BackdropPacer`, and local icon ordering (`%LOCALAPPDATA%\Kanso\taskbar_order.txt`).
- **`legacy/`** — Archived Rune + `wgpu` DX12 replacement taskbar & Studio prototype (excluded from the active workspace).

---

## Verification & CI Guardrails

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\msys64\ucrt64\bin;$env:PATH"
powershell -ExecutionPolicy Bypass -File scripts/check-registry-guard.ps1
$env:RUSTFLAGS = "-D warnings"; cargo check --workspace --all-targets; Remove-Item Env:RUSTFLAGS
cargo test --workspace
cargo build --workspace
```

---

## Documentation Index

- **[AGENTS.md](AGENTS.md)** — AI agent operating manual, hard invariants, anti-hallucination rules & verification workflow
- **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)** — Crate dependency DAG and runtime architecture
- **[docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md)** — Visual tokens, typography ramp & glass calibration
- **[docs/TASKBAR_SPEC.md](docs/TASKBAR_SPEC.md)** — Detailed specification of shell lifecycle, backdrop streaming, auto-hide & hotkeys
- **[docs/ROADMAP.md](docs/ROADMAP.md)** — Completed milestones & upcoming customization phases
