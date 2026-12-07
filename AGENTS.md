# Kanso Agent Guide (`AGENTS.md`)

This document is the authoritative operating manual and guardrail specification for AI coding agents working in `Kanso`. Follow these rules strictly to prevent hallucinations, silent OS mutations, or Win32/GPU regressions as the codebase grows.

---

## 1. Project Identity & Scope

- **Name**: Kanso (`v0.3.0`, Rust Edition `2024`, Cargo resolver `3`)
- **Platform**: Windows 10/11 native customization framework built on `windows-sys = 0.59`.
- **Legacy Archive**: The previous Rune + `wgpu` DX12 replacement taskbar prototype is archived in `legacy/` (excluded from the active Cargo workspace).

---

## 2. Workspace Directory Map & Dependency DAG

Dependency flow is strictly acyclic (`top -> bottom`):

```text
apps/kanso-daemon (lightweight resident overlay daemon, ~23 MB RAM)
  ├── crates/kanso-ui      (D3D11 + Direct2D + DirectWrite + DirectComposition + Taffy)
  ├── crates/kanso-taskbar (domain model, layout/glass config, order & auto-hide state)
  ├── crates/kanso-win32   (pure in-memory Win32 shell, icons, GDI capture, hotkeys)
  └── crates/kanso-core    (RgbaColor, ThemeAccent, CustomizerModule abstractions)
```

| Path | Role |
| :--- | :--- |
| `apps/kanso-daemon/` | Lightweight native Windows customization daemon (`bin: kanso-daemon`) |
| `crates/kanso-ui/` | Native D3D11 + Direct2D + DirectWrite + DirectComposition + `taffy` overlay UI engine |
| `crates/kanso-core/` | Framework primitives (`RgbaColor`, `ThemeAccent`, `ApplyReport`, `CustomizerModule`) |
| `crates/kanso-win32/` | Win32 APIs: `shell.rs`, `windows.rs`, `backdrop.rs`, `actions.rs`, `telemetry.rs`, `hotkeys.rs` |
| `crates/kanso-taskbar/` | Pure domain logic (`BarLayout`, `BarTheme`, `GlassStyle`, `AutoHideController`, `BackdropPacer`, order persistence) |
| `legacy/` | Archived Rune + `wgpu` DX12 prototype (`legacy/lappy-taskbar/`, `legacy/run-studio.bat`, `legacy/restore-taskbar.bat`) |
| `docs/` | `ARCHITECTURE.md`, `DESIGN_SYSTEM.md`, `TASKBAR_SPEC.md`, `ROADMAP.md` |
| `scripts/` | Automated guardrail & verification scripts (`check-registry-guard.ps1`) |
| `.github/workflows/` | GitHub Actions CI (`ci.yml`) |

Never add circular dependencies or leak Win32 FFI directly into `crates/kanso-core`, `crates/kanso-taskbar`, or `crates/kanso-ui/src/layout.rs`.

---

## 3. Hard Non-Negotiable Invariants

Violating any of these will break system safety or user trust:

1. **ZERO Windows Registry Writes**:
   - **NEVER** call `RegSetValue*`, `RegSetKeyValue*`, `RegCreateKey*`, `RegOpenKeyExW` (for writes), modify `StuckRects3`, add startup keys, or pass `SPIF_UPDATEINIFILE` to `SystemParametersInfoW`.
   - All taskbar visibility (`ShowWindow(SW_HIDE/SW_SHOW)`) and work-area reservation (`SPI_SETWORKAREA` with `SPIF_SENDCHANGE`) must remain strictly in-memory.
   - Non-OS user preference storage stays in user-space directories (e.g., `%LOCALAPPDATA%\Kanso\taskbar_order.txt`).
   - Enforced locally & in CI by `scripts/check-registry-guard.ps1`.

2. **Initialize DPI Awareness Before Querying Monitors**:
   - Call `kanso_win32::shell::init_dpi_awareness()` before `primary_monitor_geometry()` or cursor checks in live mode so `GetCursorPos` and monitor work rects operate in matching physical pixels.

3. **Prevent Screen-Capture Feedback Loops**:
   - Continuous `GetDC` backdrop capture MUST pause whenever screenshot exclusion (`WDA_EXCLUDEFROMCAPTURE`) is disabled or when `auto_hide` is collapsed.
   - Pre-capture a clean desktop strip before revealing an auto-hidden bar (`AutoHideTransition::Reveal`).

4. **Keep Keyboard Hook Unhook Separate from Toggle Restore**:
   - Call `hotkeys::stop_win_number_hook()` only on process exit paths.
   - **Never** stop the hook inside `shell::restore_native_taskbar_now()`, which is also triggered when toggling `hide_native_taskbar = false` at runtime.

5. **Workspace Compiler Lints**:
   - Both `unsafe_op_in_unsafe_fn = "deny"` and `unused_must_use = "deny"` are enforced workspace-wide in `Cargo.toml`.

---

## 4. Anti-Hallucination & Verification Rules

Before referencing or calling an unfamiliar symbol from `windows-sys` or any new dependency:
1. **Verify exact signatures in the workspace or cargo cache** rather than guessing API names from memory.
2. **Known verified gotchas in this repo**:
   - `windows_sys::Win32::UI::WindowsAndMessaging::MSG` does not implement `Default`; initialize via `unsafe { std::mem::zeroed() }`.
   - `AtomicUsize::fetch_update` triggers deprecation warnings in newer Rust toolchains; use `try_update`.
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

Update `docs/` whenever architecture, design tokens, or specs change, and verify `git status` is clean when asked to commit.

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
