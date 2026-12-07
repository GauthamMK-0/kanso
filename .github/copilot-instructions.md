# Kanso Repository Instructions for Coding Agents

Before making or finalizing any change in this repository, read **[AGENTS.md](../AGENTS.md)** and **[CONTRIBUTING.md](../CONTRIBUTING.md)**.

## Quick-Anchor Non-Negotiable Rules
1. **Zero Windows Registry Writes**: Never call `RegSetValue*`, `RegCreateKey*`, `RegOpenKeyEx*`, reference `StuckRects*`, or pass `SPIF_UPDATEINIFILE`. All OS changes stay strictly in-memory; user preferences live under `%LOCALAPPDATA%\Kanso\`.
2. **Strict Acyclic Crate DAG & Pure-Rust Separation**: Never introduce circular crate edges or leak `unsafe`, `windows_sys`, or `windows::Win32` into pure-Rust domain/layout/interaction modules.
3. **PowerShell 5.1 Environment**: Always prepend `$env:USERPROFILE\.cargo\bin;C:\msys64\ucrt64\bin` to `PATH`. Never use bash `&&` or `||` or POSIX utilities (`grep`, `head`, `rm -rf`).
4. **Zero Live-Desktop Mutation in Tests**: Never invoke `shell::hide_native_taskbar`, `shell::reserve_work_area`, `shell::expand_work_area_to_full_monitor`, or `actions::open_*` inside automated tests or benchmarks.
5. **Re-Verify Mechanically Every Time**: Do not rely on memory from earlier turns. Run:
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts/verify.ps1 -Bench
   ```
6. **Conventional Commits**: Use atomic, single-purpose commits formatted as `<type>(<scope>): <lowercase summary>` (`<= 72` chars, no trailing period).
