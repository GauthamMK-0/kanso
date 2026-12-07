## Summary
<!-- Concise description of what changed and why. -->

## Verification & Safety Checklist
- [ ] Ran `powershell -ExecutionPolicy Bypass -File scripts/verify.ps1 -Bench` and all checks passed locally
- [ ] `scripts/check-registry-guard.ps1` passed (zero Windows Registry writes)
- [ ] `scripts/check-architecture-guard.ps1` passed (acyclic crate DAG, pure-Rust isolation, runtime invariants)
- [ ] `RUSTFLAGS="-D warnings" cargo check --workspace --all-targets` passed with zero warnings
- [ ] Every new/modified `unsafe` block includes a `// SAFETY:` comment
- [ ] Added automated regression tests (with zero live-desktop side effects) for new/modified behavior
- [ ] Checked CPU, RAM, storage, and latency budgets via `scripts/run-benchmarks.ps1 -CheckBudgets`
- [ ] Updated `docs/` / `AGENTS.md` / `CONTRIBUTING.md` if architecture, tokens, specs, or crates changed
- [ ] Commits are atomic and follow Conventional Commits (`<type>(<scope>): <summary>`, <= 72 chars)

## Benchmark Impact (if applicable)
<!-- Paste key numbers from `target/benchmarks/latest.json` or `kanso-bench` output (CPU, RAM RSS/Private MB, SoA/Snapshot storage, p50 latency). -->
