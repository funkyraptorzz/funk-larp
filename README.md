# FUNK 3

**Native PC D3D12 GTA VI renderer & launcher** (`FUNK.exe` + `hustler_game.dll` + `funk3-launcher.exe`).

Built on the native PC D3D12 renderer (Hustler d137 / Fidelity), **FUNK 3** brings together full **NVIDIA DLSS 5 Neural Rendering (NGX Feature 18)**, **DLSS Super Resolution / Ray Reconstruction / Frame Generation**, **AMD FSR 3.1 / FSR 4** + **RDNA 2/3/4 stability fixes**, **Reflex 2 Frame Warp**, **EngineHook 3.2** CPU & RT optimizations, **Leonida Enhanced Edition** visual filters & controls, a redesigned **FUNK 3 Launcher & F9/F10 UI**, and **Weather Evolved v1.2.0** bundled out of the box.

> *(Legacy FUNK 2 builds on the Larp renderer remain preserved on the `main` branch.)*

---

## Highlights

- **NVIDIA DLSS 5 Neural Rendering (NGX Feature 18)**: HUDless 3D neural rendering pass (`nvngx_dlssnr.dll`) with SDR & HDR10 support, `100%` / `75%` / `50%` working scale, and live toggle in **F10 → Upscaling** & **Launcher → Upscaling**.
- **Native PC D3D12 Renderer & GPU/RT Upgrades**: Tier-1 PSO pre-warming, NPC clothing & hair shader fix, classified enhanced barriers, static BLAS compaction, AMD RDNA 2/3/4 TLAS/UAV/FSR fixes, and automatic 60 FPS menu/map cap.
- **EngineHook 3.2 + LMB / Vodka CPU Optimizations**: AVX-512 / AVX2 software occlusion rasterizer, multi-threaded pipelined RT scene gather (`crates/enginehook-rt-gather`), AVX2 batch-list fill, high-FPS `save_wait` fix, 12× frame batch context pool, uncapped FPS option, and `target-cpu=x86-64-v3`.
- **Redesigned FUNK 3 Launcher & F9/F10 UI**: Top-bar launcher with **Mods** tab, **Enhancements** tab, **Native Shader Builder**, **Free Stuck VRAM**, startup PC health checks, FUNK 2 save auto-import, compact/expanded F9 graph, and brand-new F10 menu.
- **Enhancements & Mods**: No Yellow Tint dynamic sky-ramp curve, 11 live color filters + strength, NoFilter switches, Smooth Steering, DualSense 6-axis Gyro Aim, and **Weather Evolved v1.2.0** (`mods/WeatherEvolved.dll`).

---

## Requirements

| | Series X (Full) | Series S (Lighter) |
|---|---|---|
| **Graphics memory (VRAM)** | 16 GB | 8 GB |
| **System RAM** | 32 GB | 16 GB |
| **RAM + Page file together** | 48 GB+ | 48 GB+ |

- Your own copy of the game (Xbox Series build `1.0.2.1`, containing `game_scarlett_master.exe` and `data\ttdb\graphics\ttdb_graphics.ttpf`). **This repository contains no game files.**
- **Windows 11 24H2 or newer** (required for GPU Upload Heaps / ReBAR).
- **DirectX 12 RT-capable GPU** (RTX 30 / RX 6000 or newer) with **Resizable BAR** enabled in BIOS.
- **AVX2 CPU**, **Visual C++ 2015–2022 Redistributable (x64)**, and Windows page file enabled.
- **DirectX 12 Agility SDK `1.620.2.0`** in `bin\D3D12\D3D12Core.dll` *(auto-installed by `SETUP-RUNTIME.cmd`)*.

---

## Quick Start (3 Steps)

1. **Download & extract** the latest [FUNK 3 release](https://github.com/funkyraptorzz/funk-larp/releases/latest) into a clean folder (e.g. `C:\Games\FUNK 3\`).
2. **Run `SETUP-RUNTIME.cmd`**: Automatically downloads and Authenticode / SHA-256 verifies:
   - **Microsoft DirectX 12 Agility SDK `1.620.2.0`** → `bin\D3D12\` *(exact required version)*
   - **AMD FidelityFX SDK 2.4.0** → `bin\fsr\`
   - **NVIDIA DLSS 310.9.16** → `bin\dlss\`
   - **NVIDIA Streamline SDK 2.14.16** → `bin\streamline\`
3. **Run `funk3-launcher.exe`**:
   - Pick your game folder (containing `game_scarlett_master.exe`).
   - Click **Native shaders → Build** on the **Play** tab (builds `bin\render.pack` once via `bin\shadermaker.exe`).
   - Click **Play**! *(First launch compiles GPU pipelines automatically — ~3–5 minutes once; subsequent launches are fast. You do **not** need to click "Pre-compile pipelines" on a fresh install.)*

### Optional: DLSS 5 Neural Rendering
Place `nvngx_dlssnr.dll` in `bin\dlss\` and toggle **Neural Rendering** + **Neural Rendering Scale** (`100%` / `75%` / `50%`) in **Upscaling** (Launcher or F10).

### Mods
Every `.dll` and `.asi` in `mods\` (and `bin\mods\`) loads automatically. Manage them in the launcher's **Mods** tab (enable/disable individual mods, open `mods\`, or toggle the global mod loader).

### In-Game Controls
- **`F9` (single press):** Compact FPS + FG FPS bar
- **`F9` (double press):** Full telemetry & frame-time graph
- **`F10`:** FUNK 3 live settings menu

---

## Building from Source

Requires Rust `1.88+` (MSVC x64 toolchain on Windows):

```powershell
# Core game DLL (outputs target\release\hustler_game.dll)
cargo build --release -p hustler-game

# FUNK 3 Launcher (outputs launcher\target\release\funk3-launcher.exe)
cargo build --release --manifest-path launcher/Cargo.toml

# Weather Evolved mod (outputs mods\weather-evolved\target\release\WeatherEvolved.dll)
cargo build --release --manifest-path mods/weather-evolved/Cargo.toml

# Native shader builder (outputs tools\shadermaker\target\release\shadermaker.exe)
cargo build --release --manifest-path tools/shadermaker/Cargo.toml -p hustler-shadermaker
```

---

## Credits

### What this branch stands on

| | |
|---|---|
| **CoinTosser** | Hustler, the PC version of the game's program: renderer, system, sound and input. Version d137. All credit for Hustler goes to them. |
| **CoinToss** (codyrainy-bit) | The build of Hustler this branch starts from, with DLSS, HDR, Reflex, frame generation, F10 settings and builds for each kind of processor. |
| **skodar** | Skodar FrameGen, and the copy of Hustler's source. |
| **VODKA** (skuza-oss/vodka, by skuza and its contributors) | What Hustler began from (0.7.0), itself a fork of larp. |
| **LarpCity** and its contributors, **CNF** (`larp`), **VIctory** (Marvisak), **Darner** (tyr0nsur) | What Fidelity began from. The people are named in [LarpCity's credits](https://git.gtahub.st/808squigg/Fidelity/src/branch/Perftest/LARPCITY-README.md#credits-contributors--license). |

### What FUNK 3 / Fidelity takes from others

| Project | What it takes from it |
|---|---|
| LarpCity (larpcity/larp) | Pull requests 2811 (cafeoh, PoPoGH), 4123 (volkra; found and bisected by garlique), 4426 (aptenstudio), 2998 (geektechniquestudios), 4059, 4133, 5464, 6887, 5484, 2096, 6294 and 5604 for the fixes; 3863, 4910, 4434, 2697, 6124, 6276 (yahiake), 3825, 4178 (ExzoTikStyle), 4726 (Altroo), 995 (Logan1h), 2335 (SteamEngineAmur) and 3600 (subbon) for the speed-ups. The shorter float forms with the check of the card’s 16-bit conversion, and pull request 772 (fewer barriers in 64-lane programs, as ported by LarpRTX). Pacing frames by the title’s cap, and the vignette option. The order of the water’s ripples (pull request 106, Dr.Jumbled). Which look leaves sunlit blocks dark without rays for the sun, and that leaving it out cures it (issue 4979, 6e656f73). The larger pool of draw records (371, ExzoTikStyle and vanya890, after sanleesam's in VODKA 3802). The interface apart from generated pictures (1971), a film’s bars (2061, SophieTheDoe and kowalskies), the map under the mouse (3562, 2756, 4276, 6492, 6508), owned add-ons (523, wh1trope). |
| Vodka (skuza-oss/vodka) | Constants that NVIDIA's driver cannot answer with old values (pull requests 3213 by shiroaki193 and 3894 by subbon, who do it as a shader is translated; here it is done to Hustler's finished ones). Which way of handing values over between halves of 32 gives dots and trails in reflections (2835 by HombaGay420 and 3213). Which two programs put dark squares on sunlit ground, and in which form they do not (0.7.3; PandaChanMan, 60un in 2565 and ripsnortntear in 2571). That the draws of lit windows far away have to wait for what picks them, and which barrier does it (issue 3340 by Obuk0, 4360 by BUZZARDGTA). Cutscenes without black bars as an option (340, weedude12). Descriptor reuse, command-list scheduling and object lifetimes, early submission, BCPack decoding (Sergey Aksenov’s fast-bcpack), grouped buffer reads (adapted from Arkenoz), not catching up after a late frame (from recompdev/tequila), skipped repeat geometry decodes, and water reflections at GI Ultra (from Nerr’s larp-nerr via aqu1nex, with PoolBoyVI’s and TibixDev’s fixes). |
| DriveLab (eswrg1243124srg/DriveLab; MIT) | Where the game works out how high the black bars of cutscenes are. |
| GIMZZY | Early submission (sendprep), as Vodka ships it. |
| larp-rt-ultra (sov87, aqu1nex, Nerr) | The GI Ultra dot-grid fix and shutdown guard, the reflection range values (with Frontier), the level between High and Ultra, and finding the Ultra+ level. |
| Frontier (cuddlyblanket/larp-frontier) | The reflection range values (with larp-rt-ultra), Affluentlizard’s two lines for local-light tiles, and the DualSense haptics (after LarpCity 3116 by a-elkaim and 3351 by Fama Roman, and Chris346logo’s dualsense-ps5-parity). The haptics hook is lobomfz’s. |
| DualSense PS5 (StuartVoid/dualsense-ps5-compatibility 1.2.3) | The pad's speaker over Bluetooth, haptics there without gaps and with a buffer that can be chosen (found by hiddengecko0451, with vingt-2's measurements), leaving the phone in headphones, also behind SteelSeries Sonar (r1vage), and the check of a slow link (after swad231's in VODKA 518). The reports are after awalol's DS5Dongle and Sdore's SAxense. |
| Hyperport (mr-zetra, crediting sov87) | Combining the two halves of local-light shadow tiles. |
| larp-more-better | The release build settings (whole-program optimization, AVX2) and 2 MB memory pages, with the script that allows them. The idea of a plain multiply where the numbers allow it, and constant buffers read at shifted rows (also in Vodka). Ray structures built to be traced fast, the mouse camera that loses nothing, and the shadow of hair in the sun (by way of Beer, which checks more of the code it changes). |
| LarpCeption (larpalpatin) | The second texture detail bias. |
| Legend (fixafail) | GI Ultra's probes that read their own block, and one-tap textures that stay sharp. |
| dariusnv, after LarpCeption, hako and VI-M (moritz-eckhard-nickel); luoshengjin (Darner 1161) | The probes' light over time without trails behind what moves. |
| bandaid (dasidk) | libdeflate for DirectStorage. |
| Fidelity-Enhance and bandaid-enhance | The launcher foundation, in the look of Kelvaroq's. Its faces are Plus Jakarta Sans and JetBrains Mono (SIL Open Font License 1.1). |
| egui and eframe (Emil Ernerfeldt; MIT or Apache 2.0) | The launcher's window. |
| Coroq (InternalEXE/coroq) | Glass seen from under water. |
| r3d | Shadows of more than 16 lamps in one block of the screen (pull request 10 to Fidelity). |
| Tempo (sethwololo/tempo), AlchemistVI (Lebrontosaur/AlchemistVI), Vodka (skuza-oss/vodka) and jaxe (MrEikka/jaxe) | How Intel's XeSS frame generation is spoken to: Tempo's port, which is from Vodka and that from jaxe, and AlchemistVI's. |
| Intel (XeSS SDK; Intel Simplified Software License) | XeSS frame generation and XeLL, as its own files in `bin\xess`, unchanged. |
| Tempo (sethwololo/tempo), after funk-larp (funkyraptorzz), larp-frontier and larp-rt-ultra (sov87) | Finding that ray-traced lamp shadows turned on in a game that began without them end it, and why. Finding and fixing the light squares over reflections after GI is lowered from Ultra. |
| Darner (trustno1-coder) | Fewer stutters: a log that no frame waits for, shaders of what fades in made before play, and no wait for texture rows that can come later. The notice while shaders are built. More room for render targets. |
| crsN (crsn-nightlight-fix) | The Nightlight Fix: lit windows and street lamps at night. |
| PengVIn | The phone’s light, and flowers that blinked. |
| VIctory-Hydra (ToLIManl) | The frame reset at a change of settings, and draw distance that stays. |
| VI-Ultrawide (outcome), Darner (DexNom, TrustNo1), 808squigg | The wide picture: the camera’s shape and the sizes, the pictures and menus, the map. Big passes in parts (Darner 983; the probes’ rays by 808squigg). |
| beer (Foxhound) | Water and glass for Ray Reconstruction, and a ray for every point at every quality. |
| SASKOMANDO | Finding the turning speed limit. |
| C-GDev | Skipping films (after XCL). |
| VIctory-NVIDIA | Telling the game’s watchdog that shaders are still being made (1428). |
| Z-ROX and Zettrox | The page the trainer and a pad share. |
| Victory-Suspect, skodar | New beginnings for frame generation, and its camera. |
| The author of “Fidelity, a third faster” | Finding, and measuring on an RTX 4090, that constant buffers showed old values behind the game’s barriers (cars flickering green), and the fix; the right copy of a buffer view read as constants. The idea of `LARP_FAST_MULTIPLY`. |
| OverkillLabs3’s PS5 research (VI-Patch issue 42) and VIctory-Hydra (ToLIManl) | The names of the terrain and hair quality settings, and where the game reads the hair one. |
| AMD FidelityFX Super Resolution 1 (MIT) | Sharpening: its RCAS. |
| NVIDIA Image Scaling (MIT) | Sharpening, until version 5. |
| **EngineHook** (shrddr; `git.gtahub.st/shrddr/EngineHook`) | Tier-1 CPU patches (AVX2 `vmovdqu`/`vmovd` batch-list fill, recorder & render thread priority lift, empty screen-effects `wide_clear` skip, 30 Hz high-FPS `save_wait` timeout fix), AVX-512 / AVX2 software occlusion rasterizer, and multi-threaded pipelined RT scene gather (`crates/enginehook-rt-gather`). |
| **Weather Evolved** (v1.2.0; source in `mods/weather-evolved/`) | Bundled native weather mod (`mods/WeatherEvolved.dll` + `WeatherEvolved.ini`): 4 dynamic seasons, 139 free-roam weathers, regional sky mixing, and save/sleep persistence. |
| **Bedrock** (`github.com/sanzaru-js/Bedrock`) | NVIDIA DLSS 5 Neural Rendering (NGX Feature 18) integration (`crates/hustler-pc/src/dlss/nr/`). |
| **Leonida Enhanced Edition** | Enhancements tab visuals & controls: No Yellow Tint dynamic sky-ramp curve, 11 live color filters + strength, Smooth Vehicle Steering, and DualSense 6-axis Gyro Aim. |
| **Hustler `shadermaker`** (buildable source in `tools/shadermaker/`) | Builds `bin/render.pack` locally on the player's own PC from their own copy of the game. |
| Checked against | Ray Reconstruction reads the game’s surface data the same way as LarpCity pull request 5866, Rick’s dlssrr.rs and Frontier’s guide decode (as sov87’s patch shows it). |

Not everything in that table is still in use here: some of it sped up the translation of the console's work, which Hustler does without. The names stay. Source files name where their parts come from.

**There are no game files in this repository, and there never will be.** `bin\FUNK.exe` is made on your PC from your own copy of the game, and so are the shaders built by `shadermaker.exe`.

Licence: GPL-3.0-or-later ([LICENSE](LICENSE)). It is not affiliated with or endorsed by the game's developer or publisher.
