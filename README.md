# Kanso

**Kanso** (`v0.3`) is an ultra-lightweight, zero-registry **Windows 10/11 desktop customization framework** written in Rust — powered by native **Direct3D 11 + Direct2D + DirectWrite + DirectComposition** (`kanso-ui`, `~23–37 MB` Private Working Set, `1.79 MB` release binary) with a custom **HLSL Liquid Glass** optical refraction shader and pure in-memory Win32 APIs (`kanso-win32`).

---

## Quickstart

### Launch the Lightweight Kanso Replacement Taskbar
```powershell
.\run-kanso.bat
```
- Right-click any glass island (or the system tray icon) to switch **Layout** (`Split Islands`, `Floating Dock`, `Full Bar`), **Glass Material** (`Liquid Glass`, `Frozen Glass`, `Crystal Prism`, `Smoked Glass`), **Theme** (`Obsidian`, `Midnight Frost`, `Emerald Carbon`, `Daylight`), **Dimensions** (height & corner radius), **Position** (`Top` / `Bottom`), **Auto-Hide** (with spring pop-out transitions), **Screenshot Privacy**, **Pinned Apps**, **`Win + 1..0` Shortcuts**, or **Restore Windows Taskbar & Quit**.
- Hover any dock icon for a Liquid Glass tooltip pill with its `Win + 1..0` shortcut badge; drag icons horizontally to reorder (persisted locally to `%LOCALAPPDATA%\Kanso\taskbar_order.txt`, with automatic migration from legacy `%LOCALAPPDATA%\LappyTools\taskbar_order.txt`).
- Optional CLI flags: `--auto-hide`, `--show-in-screenshots`, `--top`, `--layout split|dock|full`, `--glass liquid|frozen|prism|smoked`, `--theme obsidian|midnight|emerald|daylight`.

### Restore Native Windows Taskbar Anytime
```powershell
.\restore-taskbar.bat
```

---

## Workspace Crates

- **`apps/kanso-daemon`** (`bin: kanso-daemon`) — Always-on lightweight native Windows customization daemon (`~23–37 MB` RAM, `~10–16 MB` GPU commit, `1.79 MB` release exe).
- **`crates/kanso-ui`** — Native D3D11 + Direct2D + DirectWrite + DirectComposition + `taffy` flexbox overlay engine with a real-time **HLSL Liquid Glass** refraction pass (`liquid_glass.rs`), damped spring animations (`anim.rs`), click-through `WM_NCHITTEST` regions, native Win32 popup menus, and system tray support.
- **`crates/kanso-core`** — Framework primitives (`RgbaColor`, `ThemeAccent`, `ApplyReport`, `CustomizerModule`).
- **`crates/kanso-win32`** — Pure in-memory Win32 backend: Per-Monitor V2 DPI, `Shell_TrayWnd` hide/restore, `SPI_SETWORKAREA` work-area reservation, `EnumWindows` + UWP `ApplicationFrameHost` resolution, `64×64` supersampled icon extraction, `DesktopStripCapturer`, global `Win+1..0` hook, and live CPU/RAM/battery/clock telemetry.
- **`crates/kanso-taskbar`** — Pure domain logic: layouts, themes, optical glass presets, `AutoHideController`, `BackdropPacer`, and local icon ordering with automatic legacy migration.
- **`legacy/`** — Standalone archived Rune + `wgpu` DX12 prototype (`legacy/lappy-taskbar/`, `legacy/run-studio.bat`, `legacy/restore-taskbar.bat`; excluded from the root workspace).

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
- **[docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md)** — Visual tokens, typography ramp & HLSL Liquid Glass calibration
- **[docs/TASKBAR_SPEC.md](docs/TASKBAR_SPEC.md)** — Detailed specification of shell lifecycle, backdrop streaming, auto-hide & hotkeys
- **[docs/ROADMAP.md](docs/ROADMAP.md)** — Completed milestones & upcoming customization phases
