# LappyTools Agent Guide (`AGENTS.md`)

This document is the authoritative operating manual and guardrail specification for AI coding agents working in `LappyTools`. Follow these rules strictly to prevent hallucinations, silent OS mutations, or GPU/Win32 regressions as the codebase grows.

---

## 1. Project Identity & Scope

- **Name**: LappyTools (`v0.3.0`, Rust Edition `2024`, Cargo resolver `3`)
- **UI & Shader Stack**: [`anomalyco/rune`](https://github.com/anomalyco/rune) + `rune-fx` over `wgpu` (`dx12` backend), built on `windows-sys = 0.59`.
- **Current Product**: Seelen-UI-inspired **Windows 11 Replacement Taskbar** with a two-pane **LappyTools Studio** configuration shell designed to scale cleanly as new desktop modules are added.

---

## 2. Workspace Directory Map & Dependency DAG

Dependency flow is strictly acyclic (`top -> bottom`):

```text
apps/lappy-taskbar (crate `lappy-taskbar-app`, bin `lappy-taskbar`)
  └── crates/lappy-taskbar (domain model, layout/glass config, order & auto-hide state)
        ├── crates/lappy-win32 (pure in-memory Win32 shell, icons, GDI capture, hotkeys)
        └── crates/lappy-core  (RgbaColor, ThemeAccent, CustomizerModule abstractions)
```

| Path | Role |
| :--- | :--- |
| `crates/lappy-core/` | Framework primitives (`RgbaColor`, `ThemeAccent`, `ApplyReport`, `CustomizerModule`) |
| `crates/lappy-win32/` | Win32 APIs: `shell.rs`, `windows.rs`, `backdrop.rs`, `actions.rs`, `telemetry.rs`, `hotkeys.rs` |
| `crates/lappy-taskbar/` | Pure domain logic (`BarLayout`, `BarTheme`, `GlassStyle`, `AutoHideController`, `BackdropPacer`, order persistence) |
| `apps/lappy-taskbar/` | Rune overlay & Studio UI: `main.rs`, `bar_ui.rs`, `settings_ui.rs`, `compositor.rs`, `state.rs` |
| `docs/` | `ARCHITECTURE.md`, `DESIGN_SYSTEM.md`, `TASKBAR_SPEC.md`, `ROADMAP.md` |
| `scripts/` | Automated guardrail & verification scripts (`check-registry-guard.ps1`) |
| `.github/workflows/` | GitHub Actions CI (`ci.yml`) |
| `run-studio.bat` / `restore-taskbar.bat` | One-click Windows launcher and emergency native taskbar restore script |

Never add circular dependencies or leak Win32 FFI directly into `crates/lappy-core` or `crates/lappy-taskbar`.

---

## 3. Hard Non-Negotiable Invariants

Violating any of these will break system safety, DX12 rendering, or user trust:

1. **ZERO Windows Registry Writes**:
   - **NEVER** call `RegSetValue*`, `RegSetKeyValue*`, `RegCreateKey*`, `RegOpenKeyExW` (for writes), modify `StuckRects3`, add startup keys, or pass `SPIF_UPDATEINIFILE` to `SystemParametersInfoW`.
   - All taskbar visibility (`ShowWindow(SW_HIDE/SW_SHOW)`) and work-area reservation (`SPI_SETWORKAREA` with `SPIF_SENDCHANGE`) must remain strictly in-memory.
   - Only non-OS user preference storage is `%LOCALAPPDATA%\LappyTools\taskbar_order.txt`.
   - Enforced locally & in CI by `scripts/check-registry-guard.ps1`.

2. **Never Animate `opacity < 1.0` Over `MARK_GLASS_ISLAND`**:
   - Never call `.opacity(x)` (`x < 1.0`) on a parent container holding `El::effect(MARK_GLASS_ISLAND)` (such as `bar_row`).
   - Doing so forces Rune `slots.rs` to allocate an offscreen `LayerSpec` target whose scissor rect produces a negative DX12 viewport when slid partially off-screen.
   - Always slide off-screen using `.offset(0.0, slide_y)` plus `.inert()` when hidden.

3. **Initialize DPI Awareness Before Querying Monitors**:
   - Call `lappy_win32::shell::init_dpi_awareness()` before `primary_monitor_geometry()` or cursor checks in live mode so `GetCursorPos` and monitor work rects operate in matching physical pixels.

4. **Prevent Screen-Capture Feedback Loops**:
   - Continuous `GetDC` backdrop capture MUST pause whenever `config.hide_in_screenshots == false` (`WDA_NONE`) or when `auto_hide` is collapsed.
   - Pre-capture a clean desktop strip before revealing an auto-hidden bar (`AutoHideTransition::Reveal`).

5. **Keep Keyboard Hook Unhook Separate from Toggle Restore**:
   - Call `hotkeys::stop_win_number_hook()` only on process exit paths (`on_quit`, tray `restore-quit`, Settings `btn-restore-quit`, overlay `restore-quit`).
   - **Never** stop the hook inside `shell::restore_native_taskbar_now()`, which is also triggered when toggling `hide_native_taskbar = false` at runtime.

6. **Workspace Compiler Lints**:
   - Both `unsafe_op_in_unsafe_fn = "deny"` and `unused_must_use = "deny"` are enforced workspace-wide in `Cargo.toml`.

---

## 4. Anti-Hallucination & Verification Rules

Before referencing or calling an unfamiliar symbol from `rune`, `rune-fx`, `wgpu`, or `windows-sys`:
1. **Verify exact signatures in the workspace or cargo cache** rather than guessing API names from memory.
2. **Known verified gotchas in this repo**:
   - `windows_sys::Win32::UI::WindowsAndMessaging::MSG` does not implement `Default`; initialize via `unsafe { std::mem::zeroed() }`.
   - `AtomicUsize::fetch_update` triggers deprecation warnings in newer Rust toolchains; use `try_update`.
   - `rune::Runtime::find` skips `.inert()` elements — inspect hidden off-screen elements via `rt.presented(key)` and test pointer pass-through with `rt.pointer_move(...)`.
   - Mutating `rt.state` directly in headless tests does not automatically mark the view dirty; use `rt.update(|st, tx| ...)` before stepping frames.
   - `BarGlassCompositor` uploads backdrops with `wgpu::TextureFormat::Bgra8Unorm` directly from `DesktopStripCapturer` `BGRA8` buffers (zero clone, zero CPU swizzle).

3. **Shell Environment (Windows PowerShell 5.1)**:
   - Always prepend Cargo + MSYS2 UCRT64 GNU toolchain to `PATH`:
     ```powershell
     $env:PATH = "$env:USERPROFILE\.cargo\bin;C:\msys64\ucrt64\bin;$env:PATH"
     ```
   - Do not use bash `&&` or POSIX commands (`grep`, `head`, `rm -rf`). Use PowerShell cmdlets and `;`.

---

## 5. Required Verification Commands (Definition of Done)

Before finishing any change, run all checks that correspond to `.github/workflows/ci.yml`:

```powershell
$env:PATH = "$env:USERPROFILE\.cargo\bin;C:\msys64\ucrt64\bin;$env:PATH"
powershell -ExecutionPolicy Bypass -File scripts/check-registry-guard.ps1
$env:RUSTFLAGS = "-D warnings"; cargo check --workspace --all-targets; Remove-Item Env:RUSTFLAGS
cargo test --workspace
cargo build --workspace
```

(On CI and machines with Clippy installed, also run `cargo clippy --workspace --all-targets`.)

For any UI, shader, or layout change:
1. Render 2x headless PNG snapshots (`--snap <path> --scene <scene> --scale 2`) for scenes `liquid`, `frozen`, `prism`, `light`, `shell`, `shortcuts` (use `--target-dir` if a live `lappy-taskbar.exe` instance locks `target\debug`).
2. Visually inspect the rendered PNGs before reporting completion.
3. Update `docs/` whenever architecture, design tokens, or specs change, and verify `git status` is clean when asked to commit.

---

## 6. Git Commit Best Practices

1. **Atomic, Single-Purpose Commits**:
   - Every commit MUST serve **one clear, cohesive purpose** (e.g., a UI change, an invariant test addition, a CI workflow setup, or a documentation update).
   - **Never** dump unrelated features, refactors, CI configuration, and documentation updates into a single catch-all commit.
2. **Conventional Commits Format**:
   - Format subjects as `<type>(<scope>): <imperative summary>` (`feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `ci`, `chore`) with lowercase summary, no trailing period, and length `<= 72` characters.
3. **Every Commit Must Build & Pass Tests**:
   - Only group files together when they belong to the same logical change or compile dependency so every commit in history passes `cargo check --workspace --all-targets` and `cargo test --workspace`.
4. **History Hygiene**:
   - Never rewrite, amend, or force-push commits that have already been pushed to a shared remote without explicit user instruction; split unpushed local work into clean atomic commits before pushing.
