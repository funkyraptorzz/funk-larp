# Funk 2 (`funk-larp` v1.6.0)

[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Discord](https://img.shields.io/badge/Discord-Join%20the%20Community-5865F2?logo=discord&logoColor=white)](https://discord.gg/dvuUxj8F7)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-Support%20Funk-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/funkyraptorz)

> **Join the community on Discord:** https://discord.gg/dvuUxj8F7 — builds, troubleshooting, settings, and updates.
> **Support development on Ko-fi:** https://ko-fi.com/funkyraptorz

**FUNK** is an open-source, community-merged fork of [`larp`](https://github.com/larpcity/larp) (rebased onto **LarpCity `v1.2.6-rc.1`**) focused on **flat frame pacing, zero stutter, rock-solid visuals, long-session memory stability, and modern hybrid/multi-core CPU utilization**.

> **Hardware note:** FUNK was built, tuned, and stress-tested on an **Intel Core Ultra 7 265KF (8 P-cores + 12 E-cores, no HT) + NVIDIA RTX 5070 Ti 16 GB + 32 GB DDR5**.
> Public releases are compiled with portable **`x86-64-v3`** (AVX2/FMA) and **auto-detect Intel Core i5/i7/i9, Core Ultra, and AMD Ryzen CPUs** out of the box — see the [CPU & GPU Guide](#cpu--gpu-guide) below!

**This repository and its releases contain NO game files, game code, or game assets.** You must supply your own copy of the game. Full upstream attribution is in [CREDITS.md](CREDITS.md).

---

## What's Inside FUNK

FUNK combines **LarpCity `v1.2.6-rc.1`** (100% of `v1.2.5` + all 17 reviewed `v1.2.6-rc.1` Cache: NONE fixes) with our custom pacing/CPU/GPU work and the measured winners of **`larp-dilih 1.2.3`**, **`GIMZZY v3.0.0`**, **`cnf-extras`**, **`Whiplash`**, and **`Darner`**:

### Frame Pacing & Stutter Elimination
- **Sub-ms hybrid frame pacer (`sleep_precise`) + 40 FPS indoor speed fix**: eliminates Windows timer-overshoot sawtooth (`28 ↔ 56 ms` swings) and clamps the frame pacer floor to the title's `frame_rate` setting (`30` / `40` / `60`) so 40 FPS mode never fast-forwards 1.5× in light indoor scenes (while preserving 30 FPS cutscenes).
- **Standing buffer copy slabs + shared owned-buffer heaps + buffer ahead** (`LARP_COPY_SLABS`, `LARP_ONE_MAKER`, `LARP_BUFFER_AHEAD` + upstream `ownedslab` `#1717`): small per-frame D3D12 buffer copies come from standing heaps and prepare ahead of draws.
- **Lock-free GPU hot paths & VRAM stability** (LarpCity `v1.2.4`): seqlock fast paths in `regions`/`bufobj`/`finals`, coalesced copy-queue feeds, tiered WDDM residency priorities to prevent VRAM eviction stalls, atomic-free indirect clamp shader, and immediate copy-fence signaling to overlap upload with prep.
- **27% faster Wave32 shader translation + warm manifest startup** (LarpCity `v1.2.4`): bit-exact translator speedup (`#2233`), zero-copy pipeline catalog parsing (`#1997`), warm manifest (`#2007`), and opt-in `LARP_KEEP_WORLD_LOAD` / `LARP_QUAD_PREWARM`.
- **Render/recording thread priority + Windows boost + FTZ/DAZ denormal flush** (`LARP_RECORD_SIDE`, `LARP_PRIORITY_BOOST=keep`, `LARP_DENORMALS=flush` from `GIMZZY v3` / `larp-dilih 1.2.3`): dramatically cuts `>50 ms` spikes and stops long-session audio/CPU drift (fixed `kernel::SetThreadPriority` shadowing + non-clobbering hybrid P-core hints so `render` and all 8 `recording` threads actually hold priority **12**).
- **Opt-in `reflex_sleep = off` (`LARP_REFLEX_SLEEP=0`)**: keeps Streamline DLSS Frame Generation + PCL markers active while eliminating pre-tick CPU bubbles.
- **Hot-set pipeline pre-warmer + full pipeline waits**: pre-warms gameplay PSOs on startup and waits for every late compile instead of dropping one-time sky/hair/tree/car LOD draws.

### Controllers, Input & Stability (LarpCity `v1.2.5` + FUNK `v1.3.0`)
- **Controller & map mouse cursor fix (`v1.3.0`)**: in `Auto` mode, using a controller immediately hides the OS cursor and releases mouse capture so bumping your mouse never spins the camera; closing the world map or F10 menu hides/re-captures instantly without needing a mouse jiggle (click the game window anytime to hand back to KB+M).
- **Full PS5 DualSense suite**: capacitive touchpad support, touchpad → View mapping, live F10 adaptive trigger intensity (Strong/Medium/Weak/Off), and live F10 light bar & USB haptics controls.
- **Input & settings resilience**: presenter-window Raw Input routing (`#2772`), F10 close never wedges input on stick drift/held keys, multi-key movement binds in `controls.ini`, UTF-16/ANSI `settings.ini` never wipes, and Italian translation added.
- **Crash, hang & audio fixes**: held queue waits/signals retain fence refs (`#3033`), spatial audio COM fallback (`#3179`), empty/sampler descriptor null-view safety (`#2493`/`#3196`), global atom table frame-1 hang, panic-safe `LoaderLock`, `XAsyncGetStatus` race, `VIEW_FINISH_GUARD` infinite-loop guard, duplicate migrated save slot fix, and Opus flush audio fix.

### CPU & Memory Stability
- **Smart CPU topology placement (`cores = fast` auto-detect)**:
  - Automatically switches to **`hybrid`** on `<14` P-thread hybrid Intel CPUs (Core Ultra 265KF / 285K, 12700K, 13600K/14600K): keeps game threads unbound across all cores with soft P-core hints while pinning background workers (DirectStorage, COM reaper, blob writer, watchdog, XMA audio) onto E-cores.
  - Automatically uses **`BindFast`** on 16+ fast-thread CPUs (**Intel Core i9-12900K/13900K/14900K** and **Dual-CCD Ryzen 9 X3D**).
  - Automatically runs unbound (`free`) on uniform CPUs (**Ryzen 7 5800X3D / 7800X3D / 9800X3D**).
- **Static load-time Zen 2 ISA patcher** (`clzero`, `monitorx`/`mwaitx`, SSE4a `insertq`): eliminates `#UD` kernel traps on Intel CPUs; automatically skips on AMD CPUs that support them natively.
- **Long-session RAM & commit control**: `mimalloc` commit purging, `LARP_WC_KEEP` (64 MB write-combined page reuse), `LARP_MEMORY_SAVER` (5 s idle shadow release), and commit-guard recovery hysteresis.

### GPU, Ray Tracing & Visuals
- **NVIDIA 32-lane whole-wave shadow & lighting fix** (`larp-dilih 1.2.3`): fixes 8×4 blocky lighting and lamp shadows on NVIDIA cards, allowing `bvh_quality=low` + `shadow_soft_shadows=low` + `rt_local_shadows=low` + `rt_directional_shadows=medium` to look clean while freeing substantial GPU headroom.
- **Blackwell / NVIDIA shader tuning**: `LARP_BVH_VEC16` (16B BVH loads decoupled from AMD waterfall loops), `LARP_NV_FAST_FLOAT`, `LARP_MEMORY_FAST_FAULT`, `LARP_BVH_SAME_PAGE`, `LARP_MESH_DYNAMIC_COUNTS`, `LARP_OPT_CFG_MERGE`.
- **DLSS NaN/Inf guard** (`ZerefDragnee1l`): prevents pink/white blob glitches.
- **Zero-recompile screen-effect toggles** (vignette, aim vignette, dark edges, DoF) + live F10 color grading + RTX 50-series 2×–6× MFG & Streamline HUD-less exclusion.
- **Flicker-free Ray Tracing, Mesh Shaders & Geometry (`v1.3.0`)**:
  - **NVIDIA mesh-shader stale user-data fix** (`LarpCity PR #2811`, approved): works around an NVIDIA RTX 20–50 driver bug where mesh-shader pixel programs read stale user-data rows from older draws, fixing disappearing/flickering trees, popping props, and flashing black/white objects & textures.
  - **RDNA2 ISA & tiled shadow shader fixes** (`LarpCity PR #2095` & `PR #2586`): fixes `v_interp_*_f16` `omod`/`clamp`/high-half lowering, bitwise `abs`/`neg`, `v_cvt_rpi_i32_f32` rounding, `image_get_lod`, and puts all 10 tiled shadow + hair shadow shaders into exact `LanePairs` on 32-lane NVIDIA.
  - Full stock global `uav_barrier()` before and after `BuildRaytracingAccelerationStructure`, with `rt_fast_build = off` and experimental copy-queue flags opt-in only.
  - Upstream **LarpCity `v1.2.6-rc.1`** stability fixes: sparse tile unmaps ordered after copy-queue writes (`#2378`), enhanced barrier sync/access validation (`#2389`), Streamline FG reprojection/history resets (`#590`), lock-free readbacks seqlock fix (`#1774`), full block scan when sizing packed RT index buffers (`#2282`), held fence ref safety (`#3033`), and spatial audio COM fallback (`#3179`).
  - Complete `bin\shader-replace\` bundle (95 `.dxil` + 64 `.views` + 6 `.interface`, plus `heap-2097152\` and `nvidia-od\`) fixing reflective indoor floors, projected decals, indoor local RT shadows, and full host DXR.
- **Opt-in Native Ultrawide & 16:10 Support**: native `2560x1600` / `2880x1800` / `3840x2400` (16:10) and `2560x1080` / `3440x1440` / `3840x1600` (21:9) / `5120x1440` (32:9) presets in F10 → Resolution, `options.ini`, and `play-ultrawide.cmd`, with automatic UI pool sizing, F10 HUD placement/scale, and opt-in `virtual_hud = on`.
- **Opt-in experiments** in `options.ini` / env: `rt_fast_build` (`off`/`tlas`/`dynamic`/`all`), `f16_native`, `interp_high_half`, `LARP_DIRECT_COPY_KB`, `LARP_EARLY_COPY_KICK`.

---

## Quick Start (Release ZIP)

1. **Unzip** `funk-larp-v1.6.0-win64.zip` into its own folder (e.g. `C:\Games\funk-larp\`) and double-click **`funk-launcher.exe`** (Funk 2 Launcher).
   - Inside **Funk 2 Launcher**, download required and optional runtime DLLs in 1 click (including `nvngx_latewarp.dll` for NVIDIA Reflex 2 Frame Warp), pick a 1-click graphics profile, import saves safely from other forks, or launch straight into the game.
   - *First launch note:* First launch compiles the full shader catalog once so driving stays smooth — let it finish, and every launch after that is ~43-45 seconds (and future updates carry your cache forward).
   - *Migrating existing saves:* **FUNK auto-detects your saves from other LARP forks.** On first launch, `launch-funk.ps1` checks `%APPDATA%\larp\data` and `%APPDATA%\vodka\data` for an existing `7952987A` folder and offers to copy it into FUNK — a one-step, non-destructive import that never touches or deletes the original. Just answer `y` at the prompt; no recompile or manual copying needed.
     - To copy manually, copy your `7952987A` folder into `%APPDATA%\funk-larp\data\7952987A\` (that is `C:\Users\<your username>\AppData\Roaming\funk-larp\data\7952987A\` — press `Win+R`, type `%APPDATA%\funk-larp\data` and press Enter to open it directly).
     - **Copy the entire `7952987A` folder, not just the save files.** Besides your saves it holds your in-game settings and the EULA / health-warning acceptance, so a full copy keeps your settings and skips the repeated epilepsy warning and first-run screens. Close the game before copying, and back up the destination folder first if it already exists.
     - *Coming from the Americas Launcher (or another LARP-based launcher):* in that launcher, click **Check for update** first and let it finish, then **Build** / launch once so its save folder is up to date, close the game, and copy its `7952987A` folder as above. FUNK reads the same save format, so no conversion is needed.
   - *Streaming stutters on 10 GB+ GPUs:* `LARP_HEAP_AHEAD` (background placed-buffer heap creation) is **enabled automatically** on GPUs with `>= 10 GiB` dedicated VRAM (stays off on 8 GB cards to save VRAM; override with `LARP_HEAP_AHEAD=1` or `0`).
   - *Upgrading from `v1.0.0` / `v1.1.0` / `v1.2.x`:* **replace your entire `bin\` folder (including `bin\shader-replace\`) and update `options.ini`** so `rt_fast_build = off`, and `memory_waterfall = off`. Your saves & shader cache carry over automatically!
2. **Download official runtime DLLs & apply NVIDIA crash fix:** double-click **`setup-runtime.cmd`** (downloads Microsoft-signed D3D12 Agility SDK, SHA-256-verified SDL3, AMD-signed FSR, and NVIDIA-signed DLSS directly from Microsoft / GitHub, and offers to raise NVIDIA's shader heap from 512 MiB to 2048/1024 MiB so you don't hit `exit -2005270523` / `0x887A0005` crashes after the loading screen).
   - *NVIDIA `0x887A0005` (`-2005270523`) crash fix:* if you skipped the prompt during setup or upgraded from an older version, double-click **`fix-nvidia-crash.cmd`** once (sets `bin\larp.exe nv-profile --mb 2048`, or `1024` on 8–10 GB cards). You can also check/change it live in **F10**.
   - *Optional for RTX 40/50 Streamline MFG:* if you want NVIDIA Streamline Frame Generation (`fg_backend = streamline`), copy NVIDIA's `streamline\` folder (`sl.interposer.dll` + plugins) into `bin\streamline\`. Otherwise FUNK automatically uses built-in NGX DLSS Frame Generation!
3. **Launch:** double-click **`play-1440p.cmd`** (or **`play-1080p.cmd`** / **`play-4k.cmd`** / **`play-ultrawide.cmd`** for 3440×1440, or **`play-series-s.cmd`** on 8–12 GB GPUs). On first launch it will ask for the path to your game folder (`game_scarlett_master.exe`) and save it in `game-dir.txt`.
   - **Upscaler mode (performance vs. sharpness):** press **F3** in game to step **Native, Quality, Balanced, Performance** (a notice at the top shows the mode, and it is saved). It is also in **F10 > Picture > Upscaler mode**, and `upscaler_mode` in `options.ini` locks it for a launch. The default is **Quality**. *Upgrading from `v1.3.x`:* v1.3 rendered at **Performance** (half size), so pick Performance for the same frame rate; `v1.4.0` defaulted to Native, which is much slower at 1440p and above.
   - **HDR:** turn on HDR in Windows (Settings > Display > Use HDR), then set `hdr = auto` in **`options.ini`** — FUNK presents HDR10 and falls back to SDR automatically on a non-HDR display. `on` does the same and `off` forces SDR (the default). `hdr_paper_white` sets the HUD brightness (80 to 500 nits). `settings.ini` has no `hdr` key, so `hdr = on` there does nothing; the launcher window prints the `hdr:` and `vsync:` state it applied and warns if it finds them in `settings.ini`.
   - **Screen tearing without Frame Gen:** set `vsync = on` in **`options.ini`** (`off` by default for lowest latency with G-SYNC / Frame Gen). With `fg_backend = streamline` and `bin\streamline\` present, Streamline forces V-Sync off even when Frame Gen is off in game; set `fg_backend = ngx` for V-Sync, or use G-SYNC / FreeSync or a `frame_rate` cap.
   - **Button prompts switch live between keyboard, Xbox and PlayStation:** with `prompts = auto` (the default) the on-screen button icons follow your input in real time — press a key or move the mouse for PC key caps, grab a DualSense/DualShock for PlayStation symbols (Cross, Circle, Square, Triangle), or use an Xbox pad for Xbox letters. You no longer need the controller on at launch. To pin one style instead, choose it in **F10 > Controller > Button icons** (Xbox / PlayStation / Switch / Keyboard), or set `LARP_PROMPTS` to `xbox`, `playstation`, `switch` or `keys`; a pinned style applies from the next start. A Switch Pro Controller, Joy-Cons or an 8BitDo pad in Switch mode (read through `bin\SDL3.dll`) is read by its printed letters, so the button printed A is the game's A. **Switch** does the same for every non-PlayStation pad, for Switch-lettered pads SDL does not recognise; **Xbox** reads every pad by position instead (the bottom button is A).
   - **Low / mid-tier CPUs (6-core Ryzen 5 5600X, Core i5) or 1080p-and-below screens:** use **`play-720p.cmd`** (1280×720) or `play-1080p.cmd`, and see the low/mid-tier notes at the top of `options.ini` (`recording_threads = 6`, a 30/40 `frame_rate` cap, `upscaler_mode = native` for native 720p).
   - **8–12 GB GPUs hitting `0x887A0005`:** use **`play-series-s.cmd`** and set `stream_budget = 2500` in `options.ini`.
   - **Purple / coloured outlines on object edges (8 GB cards):** set `alias_share = off` in `options.ini`; it uses about 0.5–1 GB more VRAM, so lower `stream_budget` a little if you then crash.
   - **Intel i9 (12900K/13900K/14900K) & AMD Ryzen users:** you can use the same `play-1440p.cmd` / `play-1080p.cmd` — `cores = fast` auto-detects your CPU! Dedicated **`play-i9-ryzen.cmd`** and **`play-hybrid-ultra.cmd`** launchers are also included if you want to override placement explicitly.

---

## CPU & GPU Guide

| Your Hardware | Recommended `options.ini` settings |
|---|---|
| **Intel Core Ultra 7/9 (265KF / 285K)** | `cores = hybrid` (or `fast` — auto-selects `hybrid`), `recording_threads = 8` |
| **Intel Core i9 (12900K / 13900K / 14900K)** | `cores = fast` (pins game to 16 P-threads), `recording_threads = 8` (or `5` if testing stock async compute) |
| **AMD Ryzen 7 (5800X3D / 7800X3D / 9800X3D)** | `cores = fast` (auto-runs `free`), `recording_threads = 8` |
| **AMD Ryzen 9 X3D (7950X3D / 9950X3D)** | `cores = fast` (auto-pins game to 3D V-Cache CCD), `recording_threads = 8` |
| **RTX 5070 Ti / 5080 / 5090 / 4080 / 4090 (16 GB+)** | `kept_mips_mb = 2048`, `memory_waterfall = off`, `reflex_sleep = off` |
| **8–12 GB GPUs (RTX 3070 / 4060 / 4070 / RX 6700)** | `kept_mips_mb = 512` (default) |
| **AMD Radeon (RX 6000 / 7000 / 9000)** | `memory_waterfall = off` (default — avoids RX 9070 XT `amdxc64.dll` compile crashes), `dlss_preset = default` (uses FSR automatically) |

### Recommended `settings.ini` for Locked 40 × 2× (80 FPS) on RTX 5070 Ti / 4080+
Edit `%APPDATA%\funk-larp\data\7952987A\settings.ini` (or toggle live in the **F10** menu):
```ini
frame_rate = 40
upscaler = dlss
upscaler_mode = quality
frame_generation = 2x
rt_directional_shadows = default
rt_local_shadows = low
```
*(Keep `rt_directional_shadows` / **Ray-traced sun shadows** on `default` or `low` so backlit hair stays normal instead of glowing. On 32 GB RAM PCs, set your Windows pagefile to **16384–32768 MB** so commit limit reaches ~48 GB+ and Windows never trims active working sets.)*

---

## Build It Yourself (From Source) & Verifying Releases

Anyone can inspect the code and compile FUNK from scratch — see the full step-by-step **[Build It Yourself Tutorial](docs/build-from-source.md)** (covers prerequisites, compiling `larp.exe`, assembling your folder, fetching signed runtimes, and building the Funk Launcher).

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

Check `SHA256SUMS.txt` on the Releases page to verify every binary and zip before running:
```powershell
Get-FileHash .\bin\larp.exe -Algorithm SHA256
```

---

## License
GNU General Public License v3.0 or later — see [LICENSE](LICENSE) and [CREDITS.md](CREDITS.md).
