# Fidelity on Hustler

**This branch is Fidelity, moved from Larp 1.3.0 to Hustler d137.** December 24, 2026

Hustler (by CoinTosser) runs the game's own program on Windows and draws it with a renderer made for the PC, instead of translating the console's work while you
play as Larp does. Players report much higher frame rates with it. This branch starts from
[CoinToss's build](https://github.com/codyrainy-bit/hustler-by-cointoss) of it and adds what Fidelity does for the picture, for wide screens, for controllers and
for settings.

> **It is a test build.** Players are the first to try what is new in it, so far on NVIDIA cards (RTX 4080, 4090 and 5080).
> [docs/FIDELITY.md](docs/FIDELITY.md) says what came over, what did not and why, and what to look at first.

Fidelity on Larp stays on the branches `main` and `Perftest`. Both can be installed side by side.

**What you need**

| | Series X (the full picture) | Series S (lighter) |
|---|---|---|
| Graphics memory (VRAM) | 16 GB | 8 GB |
| Memory (RAM) | 32 GB | 16 GB |
| Memory and page file together | 48 GB or more | 48 GB or more |

* Your own copy of the game, Xbox Series build 1.0.2.1, and all of it: some copies lack `data\ttdb\graphics\ttdb_graphics.ttpf`, and the game ends a few seconds
  after its title without that. This repository contains no game files.
* **Windows 11 24H2 or newer.** An older Windows cannot let the processor write a card's memory in place. The game does not start there, and says so.
* A graphics card with ray tracing whose memory the processor can write in place: an RTX 30, RX 6000 or newer, with **Resizable BAR** switched on in the PC's firmware (BIOS).
  Without it the game does not start, and says so.
* A processor with AVX2, and Windows' page file switched on.
* The Visual C++ 2015-2022 runtime (x64).
* From CoinToss's release: `render.pack` (every shader of the game, finished for the PC), `render.pipelines`, and the folders `D3D12`, `streamline` and `dlss`.
* For XeSS frame generation: `libxess_fg.dll` and `libxell.dll` of Intel's in `bin\xess`. This project's packages have them; who builds from the source takes them
  from `bin` of [Intel's XeSS SDK](https://github.com/intel/xess).
* For Ray Reconstruction: `nvngx_dlssd.dll`. If you play Fidelity with it, it is in Fidelity's `bin\dlss`.

---

## Setup

1. Download [CoinToss's release v1.0.0](https://github.com/codyrainy-bit/hustler-by-cointoss/releases/tag/v1.0.0) and unpack it into a new folder beside your Fidelity
   folder, not into it. Any of its three packages will do: the next step replaces what differs between them.
2. Download `Fidelity-Hustler` from [this project's releases](https://git.gtahub.st/808squigg/Fidelity/releases). Copy what is in its folder `Fidelity-Hustler` to where
   CoinToss's `START.cmd` is, and replace the files with the same names.
3. Start `Fidelity-Enhance.exe`, the launcher. It takes the copy of the game that a Fidelity beside this folder plays with, or you choose yours on the page Game;
   `Play` makes `bin\hustler.exe` from it and starts the game. `SETUP.cmd` does the same without a window, and `START.cmd` starts the game from then on.

For Ray Reconstruction the launcher copies `nvngx_dlssd.dll` from the `bin\dlss` of a Fidelity beside this folder. If you have it somewhere else, put it into `bin\dlss`
yourself.

To play what you built yourself, see [Building](#building).

**The first start compiles about 100,000 shaders and takes several minutes**, and so does the first one after a new graphics
driver. Judge the picture from the second start on: the first one still shows some of Hustler's shaders where Fidelity's belong.

### Coming from Fidelity

The first start looks for Fidelity beside this folder and takes over saves, settings, keys and switches. It copies: nothing of Fidelity's is changed, and from then on
each has its own. If you have played Hustler before, it asks, once, whether to go on with Fidelity's; what was there is kept in the folder `before-fidelity`. If
Fidelity is somewhere else, name its folder in `env.ini` beside `START.cmd`:

```ini
LARP_FIDELITY_DIR = D:\Games\Fidelity
```

Saves are never written over. The details are in [docs/SWITCHES.md](docs/SWITCHES.md#from-fidelity).

Mods are not taken along. Copy the `.dll` and `.asi` files you want from Fidelity's folder `mods` into one of that name beside `START.cmd`; a mod that changes Fidelity's own
renderer does nothing here.

---

## What Fidelity adds to Hustler

Nearly all of it is in the F10 menu. The whole list, with what Hustler already had, is in [docs/FIDELITY.md](docs/FIDELITY.md).

### Shadows

- **Leaves and fences cast their real shapes** in ray-traced sun shadows, with four rays for each pixel, and tree shadows keep up with their trees.
- **Hair no longer glows** with the sun behind or beside it while the ray-traced shadows of lamps are on Low, which they are unless you choose Full.
- **Lamps at night**: soft shadows are as dark as they should be, without grainy columns. Lamps far away and in mist have the right shape of light, and lamps with a ray
  structure of their own cast shadows.

### GI Ultra, reflections and water

- **Reflections at GI Ultra come as they were traced**, without dark lines or dots, and water reflections at full size.
- **Higher**, a level between High and Ultra.
- **All of the picture gets its light**: passes larger than Direct3D allows run in parts.

### Ray Reconstruction

Hustler had none. This is Fidelity's, whole: raw reflections and sun shadows, distances and motion of what reflections show, water, glass, wet roads and skin, and
Super Resolution for every frame it cannot have. Off until you turn it on (F10, page Upscaling, or `LARP_RR=on`).

### Ultrawide

3440x1440, 2560x1080, 3840x1600, 5120x1440 and 5120x2160, with the interface in the middle, the radar at the screen's edge if you like, and menus, map and films that
follow the mouse.

### Upscaling, frame generation and pace

- DLSS modes and presets, frame generation and Reflex change while the game runs. Sharpening, exposure, and two more rows for HDR.
- Generated pictures keep the interface still, and start anew after cuts, loads and pauses. Up to 6x where the card makes them: an RTX 50, or an RTX 40 with "MFG
  Unlocker" in F10.
- The game no longer runs fast above the frame-rate cap.

### Trees, textures and the game's own faults

- **On NVIDIA cards textures, leaves, windows and lamps do not flicker** because the driver answers with old numbers. Fidelity's shaders never asked it that way; now
  Hustler's do not either.
- **Ultra+** ray-tracing structures, with the memory they need, and trees that keep their detail further out. The levels below have Ultra's room, so that shadows of small
  things do not come late in a full street.
- Flowers beside the player do not blink, ripples and foam do not flicker, glass is not black with the camera under water, and full scenes do not end the game.
- Textures get more memory on large cards, and 16 samples at a slant everywhere.
- **The city at night** after crsN's Nightlight Fix: the same windows are lit near by and far away, and globe street lamps light the street up to 850 m away. Off until
  you turn it on (F10, page Quality, "Nightlight Fix"); it counts from the next start.

### Settings

F10 by pages, in eleven languages, without rows that do nothing, and with five the game hides. Settings can be exported and imported. F9 says how fast the game runs,
how long input takes and who makes the pictures.

Cutscenes without the black bars above and below, if you like: F10 or the launcher, page Display, "No letterbox in cutscenes". The picture behind them shows, and nothing
is stretched.

### Launcher

- **Presets**: Fidelity, Ray tracing High and Ultra, Ultra with Ray Reconstruction, Performance, and one each for 12, 8 and 6 GB cards. They leave the resolution, HDR,
  controls and folders alone. You can save your own, and use the ones you saved in Fidelity.
- **One place for each setting**: a row there and a row in F10 are the same line of `settings.ini`. A switch in `env.ini` that has a row moves into that row.
- It copies your saves before each start, compiles all shaders at once if you ask it, moves the folders, and says in words why the game ended.
  [launcher/README.md](launcher/README.md) has the rest.

### Controller, mouse and keys

DualSense haptics and the pad's speaker by cable and by Bluetooth as on the PS5, triggers, light bar and touchpad, each with a row in F10. Fidelity's keys, a mouse camera
without steps, walking and radio keys, and options for the map.

---

## When something goes wrong

The log is `logs\play.log`. Its first lines name the build, and a warning that ends in ": left out" says what did not fit the game.

| What | What it means |
|---|---|
| Code 0 | It ended, or it was running already: then its window comes to the front. |
| Code 1 | It cannot start. The log has the reason. |
| Code 3 | The game gave up. The last lines of the log say where. |
| Code -2005270523 (`0x887A0005`) | The graphics card stopped answering. Up to version 3 ray-traced lamp shadows on Full did this to some players; version 4 ended it for the one who still had it. Should it happen to you with them on Full, put them on Default. The next start asks whether to write more into the log. "Yes": the game may run much slower that time and a little slower the next four; if the card stops again, send `logs\play.log` before you start the game again (each start writes it anew). "No", or no answer in 30 seconds: the game starts normally. A new driver, or frame generation or Ray Reconstruction switched off, may help, too. |
| Code -1073741819 (`0xC0000005`) | It crashed. `crashes.log` in `%LOCALAPPDATA%\Hustler\data\7952987A` says where. |
| Code -1073741515 or -1073741701 (`0xC0000135`, `0xC000007B`) | A file is missing: the Visual C++ runtime, or `bin\hustler_game.dll`. |
| "no low addresses are to be had" | The game takes them before anybody else does, so this should not come up any more. If it does, "bottom-up ASLR" is switched off for `hustler.exe` in Windows. In a PowerShell started as administrator, `Set-ProcessMitigation -Name hustler.exe -Enable BottomUp,HighEntropy` switches it on (CoinToss's answer to it). |
| It stutters | The first two or three starts still make shaders. After that: did the graphics driver change? `COMPILE-ALL.cmd` makes them all at once. |
| Something looks wrong | `LARP_PC_RENDER_FIDELITY=0` in `env.ini` gives all shaders back to Hustler. If it is gone then, please say so with a picture; docs/FIDELITY.md has more switches of this kind. |
| Dark curved lines on clothes, grilles or fences | F10, page Upscaling, "Texture sharpness": `nyquist`, then `softest`. |
| The card's memory is full | After long play that is as it should be: textures are kept while there is room, and go when it is wanted. If the game stutters with it, take Texture detail in F10 down, or `LARP_STREAM_BUDGET_MB=6236` in `env.ini` (less for smaller cards: textures and shapes get coarser). |

Do not delete `%LOCALAPPDATA%\Hustler\cache` or `%LOCALAPPDATA%\D3DSCache`, and do not rename or move `bin\hustler.exe`: all shaders would be compiled again.

## Switches

What is not in F10 is a switch in `env.ini` beside `START.cmd`: [docs/SWITCHES.md](docs/SWITCHES.md).

## Building

1. Get this branch (`git clone -b Hustler https://git.gtahub.st/808squigg/Fidelity`) into a folder of its own.
2. From the `bin` of [CoinToss's release](https://github.com/codyrainy-bit/hustler-by-cointoss/releases/tag/v1.0.0) copy `render.pack`, `render.pipelines`, `D3D12`,
   `streamline` and `dlss` into this folder's `bin` (and `winmm.dll` for frame generation on an RTX 30 card).
3. Start `BUILD.cmd`. It needs [Rust](https://rustup.rs) and Visual Studio's C++ build tools. Then go on with the launcher, as above.

`BUILD.cmd` builds for your PC's processor. `BUILD.cmd znver5`, `znver4` or `x86-64-v3` build for Ryzen 9000, Ryzen 7000, or anything with AVX2; do not start one of these on an
older processor. It is the same as

```bat
set RUSTFLAGS=-C target-cpu=znver4
cargo build --release --locked -p hustler-game
```

and copies `target\release\hustler_game.dll` to `bin`, and `target\release\hustler.exe` to `bin\hustler_builder.exe`. The launcher is built after that and copied to
`Fidelity-Enhance.exe` beside `START.cmd`.

| | |
|---|---|
| `apps/game` | `hustler_game.dll`, in which the game's PC program begins, and the tool that makes that program |
| `crates/hustler-*` | renderer, system, input and sound |
| `crates/larp-*` | what lies below: executables, the game's containers and settings, texture and sound formats, and Fidelity's shader translator |
| `launcher` | [the launcher](launcher/README.md), a workspace of its own |
| `docs` | [FIDELITY.md](docs/FIDELITY.md), [SWITCHES.md](docs/SWITCHES.md), and how it works: [PC_RENDER.md](docs/PC_RENDER.md), [PC_SYSTEM.md](docs/PC_SYSTEM.md) |
| `locales` | the menu's languages |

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

### What Fidelity takes from others

| Project | What Fidelity takes from it |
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
| Fidelity-Enhance and bandaid-enhance | The launcher, in the look of Kelvaroq's. Its faces are Plus Jakarta Sans and JetBrains Mono (SIL Open Font License 1.1). |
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
| **Hustler `shadermaker`** (source in `apps/shadermaker/`) | Builds `bin/render.pack` locally on the player's own PC from their own copy of the game. |
| Checked against | Ray Reconstruction reads the game’s surface data the same way as LarpCity pull request 5866, Rick’s dlssrr.rs and Frontier’s guide decode (as sov87’s patch shows it). |

Not everything in that table is still in use here: some of it sped up the translation of the console's work, which Hustler does without. The names stay. Source files
name where their parts come from.

**There are no game files in this repository, and there never will be.** `bin\hustler.exe` is made on your PC from your own copy of the game, and so are the shaders Fidelity
translates.

Licence: GPL-3.0-or-later ([LICENSE](LICENSE)). It is not affiliated with or endorsed by the game's developer or publisher.
