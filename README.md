# Kanso

**Kanso** (`v0.3`) is an ultra-lightweight, zero-registry **Windows 10/11 desktop customization framework** written in Rust — powered by native **Direct3D 11 + Direct2D + DirectWrite + DirectComposition** (`kanso-ui`, `~23 MB` Private Working Set, `1.74 MB` release binary) and pure in-memory Win32 APIs (`kanso-win32`).

---

## Quickstart

### Launch the Lightweight Kanso Replacement Taskbar
```powershell
.\run-kanso.bat
```
- Right-click any glass island (or the system tray icon) to switch **Layout** (`Split Islands`, `Floating Dock`, `Full Bar`), **Glass Material** (`Liquid Glass`, `Frozen Glass`, `Crystal Prism`, `Smoked Glass`), **Theme** (`Obsidian`, `Midnight Frost`, `Emerald Carbon`, `Daylight`), **Position** (`Top` / `Bottom`), **Auto-Hide**, **Screenshot Privacy**, or **Restore Windows Taskbar & Quit**.
- Drag taskbar icons horizontally to reorder (persisted locally to `%LOCALAPPDATA%\Kanso\taskbar_order.txt`), or use `Win + 1..0` (`Win + Shift + 1..0` for new instances).
- Optional CLI flags: `--auto-hide`, `--show-in-screenshots`, `--top`, `--layout split|dock|full`, `--glass liquid|frozen|prism|smoked`, `--theme obsidian|midnight|emerald|daylight`.

### Restore Native Windows Taskbar Anytime
```powershell
.\restore-taskbar.bat
```

---

## Workspace Crates

- **`apps/kanso-daemon`** (`bin: kanso-daemon`) — Always-on lightweight native Windows customization daemon (`~23 MB` RAM, `~10.6 MB` GPU commit, `1.74 MB` release exe).
- **`crates/kanso-ui`** — Native D3D11 + Direct2D + DirectWrite + DirectComposition + `taffy` flexbox overlay engine with hardware `CLSID_D2D1GaussianBlur` glass pills, click-through `WM_NCHITTEST` regions, native Win32 popup menus, and system tray support.
- **`crates/kanso-core`** — Framework primitives (`RgbaColor`, `ThemeAccent`, `ApplyReport`, `CustomizerModule`).
- **`crates/kanso-win32`** — Pure in-memory Win32 backend: Per-Monitor V2 DPI, `Shell_TrayWnd` hide/restore, `SPI_SETWORKAREA` work-area reservation, `EnumWindows` + UWP `ApplicationFrameHost` resolution, `64×64` supersampled icon extraction, `DesktopStripCapturer`, global `Win+1..0` hook, and live CPU/RAM/battery/clock telemetry.
- **`crates/kanso-taskbar`** — Pure domain logic: layouts, themes, optical glass presets, `AutoHideController`, `BackdropPacer`, and local icon ordering.
- **`legacy/`** — Archived Rune + `wgpu` DX12 prototype (excluded from the active workspace).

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
