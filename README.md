# LappyTools

**LappyTools** is a modular Windows UI and desktop shell customizer framework written in Rust and built on [**Rune** (`anomalyco/rune`)](https://github.com/anomalyco/rune) — a 120 Hz GPU-rendered native UI framework with analytic spring motion and deterministic headless agent tooling.

As its first step, LappyTools ships **`lappy-taskbar`**: a **Hybrid Windows Taskbar Customizer** that combines native Win32/DWM taskbar styling (`Clear`, `Blur`, `Acrylic`, `Solid`, custom tint, opacity, corner radius, and specular borders) with a GPU-accelerated Rune Studio UI, live interactive `backdrop_blur` preview, and optional Rune desktop overlay bars.

---

## Architecture & Workspace Layout

```text
LappyTools/
├── Cargo.toml                 # Workspace root, Rune rev pin & crates.io vendor patches
├── .cargo/config.toml         # Windows GNU/UCRT dlltool configuration for Rune
├── crates/
│   ├── lappy-core/            # Core CustomizerModule trait, color tokens & apply telemetry
│   ├── lappy-win32/           # Safe Win32 (SetWindowCompositionAttribute) & DWM taskbar APIs
│   └── lappy-taskbar/         # Taskbar Customizer engine, presets & hybrid overlay model
├── apps/
│   └── lappy-taskbar/         # Rune desktop Studio app + live preview + GPU overlay bar
└── docs/
    ├── ARCHITECTURE.md        # Framework design, crate graph & lifecycle contracts
    ├── TASKBAR_SPEC.md        # Win32/DWM protocol, presets & UI element specification
    └── ROADMAP.md             # Multi-phase roadmap for the Windows UI customizer suite
```

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`docs/TASKBAR_SPEC.md`](docs/TASKBAR_SPEC.md), and [`docs/ROADMAP.md`](docs/ROADMAP.md) for detailed documentation.

---

## Features (Phase 1: Taskbar Customizer)

- **5 Backdrop Composition Modes**:
  - **Native**: Stock Windows Explorer DWM backdrop (`ACCENT_DISABLED`).
  - **Clear**: Full transparent taskbar (`ACCENT_ENABLE_TRANSPARENTGRADIENT`) with optional subtle tint.
  - **Blur**: Classic Aero Gaussian blur behind the taskbar (`ACCENT_ENABLE_BLURBEHIND`).
  - **Acrylic**: Frosted Windows 10/11 Acrylic blur (`ACCENT_ENABLE_ACRYLICBLURBEHIND`) with safe alpha clamping and custom ABGR tint.
  - **Solid**: Opaque custom color bar (`ACCENT_ENABLE_GRADIENT`).
- **Fine-Grained Appearance Controls**:
  - **6 Curated Accent Palettes**: Obsidian, Cyber Cyan, Royal Blue, Emerald Glass, Sunset Amber, and Violet Pulse.
  - **Continuous Sliders**: Tint Opacity (`0–100%`), Backdrop Blur $\sigma$ (`0–32 pt`), Corner Radius (`0–24 pt`), and Floating Dock Margin (`0–16 pt`).
  - **Specular Border & Multi-Monitor Support**: Toggle top hairline border (`DWMWA_BORDER_COLOR`) and secondary display taskbar (`Shell_SecondaryTrayWnd`) styling.
- **Hybrid Rune GPU Overlay Mode**:
  - Preview and toggle custom Rune-rendered desktop edge overlays (`Off`, `Top Pill`, `Bottom Dock`, `Compact HUD`) powered by Rune's `El::backdrop_blur`.
- **6 One-Click Presets**:
  - *Acrylic Cyber*, *Crystal Clear*, *Aero Glass*, *Emerald Float*, *Obsidian Solid*, and *Windows Default*.

---

## Quickstart & Commands

### 1. Run the Taskbar Customizer Studio (Interactive Desktop Window)
Run from your own terminal or double-click [`run-studio.bat`](run-studio.bat):
```powershell
.\run-studio.bat
# Or via Cargo directly:
cargo run -p lappy-taskbar-app
```

### 2. Run Automated Tests (Core + Win32 Packing + Rune UI Hit-Testing)
```powershell
cargo test --workspace
```

### 3. Headless Snapshot & Element Tree Inspection (Rune Agent Tooling)
Every Rune app can render headlessly to PNG and dump its element tree without opening an OS window or modifying the live desktop:

```powershell
# Render default Acrylic Cyber studio scene at 2x Retina scale
cargo run -p lappy-taskbar-app -- --snap taskbar-acrylic.png --scale 2

# Render other built-in scenes (clear, blur, solid, light, overlay)
cargo run -p lappy-taskbar-app -- --snap taskbar-clear.png --scene clear --scale 2
cargo run -p lappy-taskbar-app -- --snap taskbar-overlay.png --scene overlay --scale 2

# Dump the full accessibility & layout element tree as JSON
cargo run -p lappy-taskbar-app -- --tree tree.json
```

---

## Windows Build Prerequisites

Per [Rune's Windows documentation](https://github.com/anomalyco/rune):
- **MSVC Toolchain (`x86_64-pc-windows-msvc`)**: Requires Visual Studio C++ Build Tools.
- **GNU Toolchain (`x86_64-pc-windows-gnu`)**: Requires MSYS2 `mingw-w64-ucrt-x86_64-binutils` (`C:\msys64\ucrt64\bin` on `PATH`), which is pre-configured in `.cargo/config.toml`.
