# Funk 2 (`funk-larp` v2.2.0)

[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Discord](https://img.shields.io/badge/Discord-Join%20the%20Community-5865F2?logo=discord&logoColor=white)](https://discord.gg/dvuUxj8F7)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20Funk-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/funkyraptorz)

> **Join the community on Discord:** https://discord.gg/dvuUxj8F7 — builds, troubleshooting, settings, and updates.
> **Support development on Ko-fi:** https://ko-fi.com/funkyraptorz

**FUNK 2** is an open-source, community-merged fork of [`larp`](https://github.com/larpcity/larp) built for **consistent frame pacing, clean ray-traced visuals, AMD RDNA 2/3/4 & NVIDIA RTX compatibility, long-session memory stability, and a full native desktop launcher (`funk-launcher.exe`)**.

> **Hardware note:** FUNK 2 is developed and stress-tested on an **Intel Core Ultra 7 265KF (8 P-cores + 12 E-cores) + NVIDIA RTX 5070 Ti 16 GB + 32 GB DDR5**, with community testing across **AMD Radeon RX 6000 / 7000 / 9000 (RDNA 2/3/4)** and **NVIDIA RTX 30/40/50** GPUs.
> Public releases are compiled with portable **`x86-64-v3`** (AVX2/FMA) and auto-detect Intel Core, Core Ultra, and AMD Ryzen CPUs out of the box — see the [CPU & GPU Guide](#cpu--gpu-guide) below.

Full upstream attribution is in [CREDITS.md](CREDITS.md).

---

## Highlights in FUNK 2 v2.2.0

FUNK 2 combines our custom launcher, UI, pacing, and stability work with vetted upstream ports from **LarpCity**, **LMB `v0.8.1`**, **VODKA `v0.9.0`**, and **VIctory Bogdy `V3.0/V3.1`**:

### Ray Reconstruction, Reflections & Visuals
- **Beer RR (Raw Reflections)** (`rr_raw`): feeds NVIDIA DLSS Ray Reconstruction raw reflection signals with water & glass surface guides, hit-distance reconstruction, G-buffer and surface guide layout protection, jitter-matched GPU trace camera across `Present` (with live CPU viewport fallback), fused `InColor` NaN/negative sanitization + 3×3 firefly contrast guard, and no solid-black chrome/mirrors. Enabled automatically alongside Ray Reconstruction on the NVIDIA **PS5 Pro**, **PC High+**, and **PC Ultra** launcher profiles (requires `nvngx_dlssd.dll`, 1-click download in the launcher).
- **Water RR surface guides & automatic DLSS model selection**: cleaner night water reflections under standard Ray Reconstruction, plus automatic DLSS preset selection by GPU generation and quality mode (RTX 40/50 uses M for Performance, L for Ultra Performance, K elsewhere).
- **Night glass, distant window & hair flicker fixes**: per-part shared-table gates in split lighting, a barrier before distant night-window indirect draws so far windows stop flashing white, and recording-time hair color table snapshots to eliminate 30 FPS grey hair flashes.
- **Sharp streamed textures & popping cleanup**: keeps complete textures on screen when higher mip levels arrive incomplete (fixing blurry signs/props and texture popping), keeps reflections intact after stepping GI down from Ultra, frees idle RR guides, and removes unmeasured foliage replacements that caused tree flashing.
- **Zero-recompile screen-effect toggles**: live F10 toggles for vignette, aim vignette, color grading, film grain, lens effects, DoF, motion blur, and heat haze, plus RTX 50-series 2×–6× MFG & Streamline HUD-less exclusion.
- **Native Ultrawide & 16:10 Support**: `2560x1600`, `2880x1800`, `3840x2400` (16:10), `2560x1080`, `3440x1440`, `3840x1600` (21:9), and `5120x1440` (32:9) presets in F10 and the launcher, with automatic UI pool sizing and HUD placement/scale.

### Funk 2 Launcher & In-Game UI Overhaul
- **Native Funk 2 Launcher (`funk-launcher.exe`)**:
  - 1-click **Runtime Manager** (downloads official Microsoft D3D12 Agility SDK, SHA-256-verified SDL3, AMD FSR, NVIDIA DLSS / DLSS-RR / Reflex 2 Frame Warp, and applies the NVIDIA shader-heap crash fix).
  - 1-click **Profiles** (**PS5 Pro**, **PC High+**, **PC Ultra**, **Balanced**, **Max FPS**, **8 GB VRAM**, **Visual**, etc.) that automatically tailor upscaler, frame gen, Ray Reconstruction, Beer RR, and shadow settings to your NVIDIA or AMD GPU.
  - **Background Headless Prepare Shaders**: clicking **Prepare Shaders** compiles the shader cache silently in the background with no console or game window popping up, live `%` and pipeline count in the launcher bar, and a **Stop Prepare** button that safely keeps compiled pipelines cached on disk.
  - Built-in **Auto-Updater & Rollback**, **Save Importer** (non-destructively imports existing saves from other forks), **VISE / Mod Manager**, and **Diagnostics / Crash Helper**.
- **Funk 2 In-Game UI Overhaul**: redesigned **F9 FPS Graph**, **F10 Settings Menu**, and **Shader Compiling UI** to match the Funk 2 Launcher aesthetic (translucent obsidian-slate cards, crisp 1 px hairlines, teal accents, smooth frametime/FPS curve with amber/rose spike coloring, and framed progress bars).

### AMD Radeon (RDNA 2 / 3 / 4) Compatibility
- Dedicated Windows AMD compatibility across **RX 6000 (RDNA 2)**, **RX 7000 (RDNA 3)**, and **RX 9000 (RDNA 4 / 9070 XT)**:
  - Explicit `WaveSize(32)`, globally coherent UAVs, builder fences, guarded compute & graphics PSO compilation workers, and automatic quad-mask bypass on RDNA 4 & RX 6700 XT.
  - RDNA 2 RT post-build staging fix (scoped to RX 6000, zeroed prefix, and clean `COMMON -> COPY_SOURCE` D3D12 state transitions).
  - Automatic FSR upscaling & FSR Frame Generation selection in launcher profiles on AMD GPUs.

### Frame Pacing, Memory Stability & Multiplayer
- **Flat frame pacing & mouse smoothness**: sub-ms hybrid frame pacer (`sleep_precise`), `reflex_sleep = on` default to eliminate mouse micro-stuttering under Reflex + Frame Gen, and automatic Raw Input mouse reclaim if Discord, Steam, NVIDIA App, or Xbox Game Bar steals focus.
- **Long-session memory & hitch fixes**: 512 MB alias pool heap chunking with preserved alignment, batched list-fence release (`larp-reaper`), startup render-job ring wait, standing buffer copy slabs, `mimalloc` commit purging, and `LARP_HEAP_AHEAD` auto-enabled on 10 GB+ GPUs.
- **Smart CPU topology placement (`cores = fast` auto-detect)**: auto-selects `hybrid` on Intel Core Ultra / hybrid i5-i7, `BindFast` on 16+ P-thread Intel i9 & dual-CCD Ryzen 9 X3D, and unbound (`free`) on uniform Ryzen 7 X3D CPUs, plus static Zen 2 ISA patching (`clzero`/`mwaitx`/`insertq`) for Intel CPUs.
- **Controller & DualSense support**: live auto-switching Xbox / PlayStation / Keyboard button prompts, DualSense touchpad, adaptive triggers, light bar, and USB haptics, plus instant cursor hide when switching to controller. Switch Pro Controllers, Joy-Cons and 8BitDo pads in Switch mode (read through `bin\SDL3.dll`) are read by their printed letters, so the button printed A is the game's A; pin **Xbox** in **F10 > Controller > Button icons** to read them by position.
- **4PlayersCoop v2.1.0 (ABI 1.8) host support**: built-in `VICTORY_SCRIPTHOOK=1` host path with Dynamic Camera scene-publisher hook reserve.

---

## Quick Start (Release ZIP)

1. **Unzip** `funk-larp-v2.2.0-win64.zip` into its own folder (e.g. `C:\Games\funk-larp\`) and double-click **`funk-launcher.exe`**.
2. **Download runtimes & pick a profile:** click **Download Runtimes** in the launcher to fetch the official signed DLLs (D3D12 Agility SDK, SDL3, FSR, DLSS / DLSS-RR), then pick a profile (e.g. **PS5 Pro** for 12–16 GB GPUs, **8 GB VRAM** for 8 GB cards).
   - *NVIDIA `0x887A0005` (`-2005270523`) crash fix:* apply it from the launcher or double-click **`fix-nvidia-crash.cmd`** once (`bin\larp.exe nv-profile --mb 2048`, or `1024` on 8–10 GB cards).
   - *Optional:* click **Prepare Shaders** in the launcher to pre-compile the shader cache silently in the background before your first launch.
3. **Upgrading from an older FUNK 2 release:** update automatically from **Funk 2 Launcher → Updates & Cache**, or extract the new zip over your existing folder. Your saves, `options.ini`, `controls.ini`, mods, and shader cache carry over automatically.
4. **Migrating saves from another fork:** use the launcher's **Save Importer** to copy your existing saves and settings over non-destructively.

### Useful Shortcuts & Tips
- **F9**: toggle the Funk 2 FPS / frametime graph.
- **F10**: open the in-game Funk 2 Settings menu (upscaler, Ray Reconstruction, Frame Gen, shadows, HUD, controller, screen effects).
- **F3**: cycle upscaler quality live (`Native` → `Quality` → `Balanced` → `Performance`).
- **HDR**: enable HDR in Windows Display Settings, then set `hdr = auto` in `options.ini` (or toggle in the launcher). Adjust HUD brightness with `hdr_paper_white` (`80`–`500` nits).
- **8–12 GB GPUs**: use the **8 GB VRAM** launcher profile (or `play-series-s.cmd`) and keep `stream_budget = 2500` in `options.ini` if you hit VRAM pressure.
- **32 GB RAM PCs**: setting your Windows pagefile to **16384–32768 MB** prevents Windows from trimming active working sets during long sessions.

---

## CPU & GPU Guide

| Hardware | Recommended Setup |
|---|---|
| **Intel Core Ultra 7/9 (265KF / 285K)** | `cores = fast` (auto-selects `hybrid`), `recording_threads = 8` |
| **Intel Core i9 (12900K / 13900K / 14900K)** | `cores = fast` (pins game to P-threads), `recording_threads = 8` |
| **AMD Ryzen 7 (5800X3D / 7800X3D / 9800X3D)** | `cores = fast` (auto-runs `free`), `recording_threads = 8` |
| **AMD Ryzen 9 X3D (7950X3D / 9950X3D)** | `cores = fast` (auto-pins game to 3D V-Cache CCD), `recording_threads = 8` |
| **NVIDIA RTX 4080 / 4090 / 5070 Ti / 5080 / 5090 (16 GB+)** | **PS5 Pro** or **PC High+** launcher profile (DLSS Quality + Ray Reconstruction + Beer RR + 2× FG), `kept_mips_mb = 1024`–`2048`, `reflex_sleep = on` |
| **8–12 GB GPUs (RTX 3070 / 4060 / 4070 / RX 6700 XT)** | **8 GB VRAM** or **Balanced** profile, `kept_mips_mb = 512`, `rt_local_shadows = low` |
| **AMD Radeon (RX 6000 / 7000 / 9000)** | Uses FSR + FSR Frame Gen automatically; keep `memory_waterfall = off` (default) and `rt_local_shadows = low` on non-Ultra profiles |

---

## Build It Yourself (From Source) & Verifying Releases

See the step-by-step **[Build It Yourself Tutorial](docs/build-from-source.md)** for full instructions on compiling `larp.exe` and `funk-launcher.exe`.

Quick build (Rust + Visual Studio C++ Build Tools):

```powershell
git clone https://github.com/funkyraptorzz/funk-larp.git
cd funk-larp
# Portable build (works on any AVX2 Intel/AMD CPU):
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3'
cargo build --release --bin larp
# Or native build tuned for your exact CPU:
$env:RUSTFLAGS = '-C target-cpu=native'
cargo build --release --bin larp
```

Verify release downloads against `SHA256SUMS.txt` on the [Releases](https://github.com/funkyraptorzz/funk-larp/releases) page:
```powershell
Get-FileHash .\funk-larp-v2.2.0-win64.zip -Algorithm SHA256
```

---

## License
GNU General Public License v3.0 or later — see [LICENSE](LICENSE) and [CREDITS.md](CREDITS.md).

portwatch-verify-gjqtskvhzvhs
