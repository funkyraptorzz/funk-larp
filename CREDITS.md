# Credits & Attribution (funk-larp)

**funk-larp** is a modified fork of **larp**, released under the **GNU General Public License v3.0 or later** (`LICENSE`).
**No copyrighted game files, game code, or game assets are included in this repository or its releases.**

FUNK stands on the shoulders of an extraordinary open-source community. Every upstream project and contributor whose code or ideas are included is credited below:

## Upstream Base
- **VIctory** ([Marvisak/VIctory](https://github.com/Marvisak/VIctory)) — the original Xbox Series compatibility layer on Windows.
- **LarpCity (`larpcity/larp` v1.3.0 / `main`)** ([larpcity/larp](https://github.com/larpcity/larp)) — upstream base (`v1.2.5` + `v1.2.6-rc.1` + `v1.3.0` / `main` fixes: 4x faster DStorage per-worker handles `#3951`, incremental descriptor stage sweep `#3986`/`#3844`, Streamline bumper flicker & camera matrices `#3838`, DLSS FG refusal fallback `#3280`/`#4418`, missing-runtime hint `#4191`, deduplicated pipeline worker compiles `#4434`, concurrent pipeline cache hit `#2219`, typed buffer format validation `#4179`, u64 vertex range bounds `#3546`, buffer range scratch reuse `#2338`, Classic PC aircraft W/S throttle `#3864`, world `lod_scale` `#1937`, CPU reverb bypass `#2023`, stale NVIDIA static-sampler generation tag `#2206`, SSR 4x4 reciprocal rounding `#3251`, RayQuery negative TMin clamp `#3586`, shader CFG simplification `#3758`, exact 32-lane tiled sun shadow translation `#432`, scoped shader cache keys `#3099`/`#3683`/`#3875`/`#3755`, PR `#2811` by `cafeoh` & `PoPoGH`, PR `#2095` by `egemego`, PR `#2586` by `aptenstudio` & `janvitos`), D3D12.X translation, lock-free GPU hot paths (`regions`/`bufobj`/`finals`/`heapfeed`/`ownedslab`), sparse tile unmap ordering (`#2378`), enhanced barrier sync/access validation (`#2389`), Streamline FG history resets (`#590`), RT packed index buffer sizing (`#2282`), held fence ref safety (`#3033`), presenter-window Raw Input routing (`#2772`), tiered WDDM residency, 27% faster Wave32 shader translation (`#2233`), warm manifest & zero-copy pipeline catalog (`#1997`/`#2007`), 1024-pt real-FFT DSP convolution (`#1824`), cache-line coalesced texture detiling (`#1716`), full DualSense touchpad/trigger/lightbar/haptics suite, and all community stability/input fixes by all upstream contributors.

## Ported Community Forks & Patches (GPL-3.0-or-later)
- **larp-dilih (`DropItLikeItsHot` v1.2.3)** ([RicerBoy/DropItLikeItsHot](https://github.com/RicerBoy/DropItLikeItsHot)) — ParkerMcI and contributors:
  - Whole-wave shader rules for deferred lighting (`f0c91b4d2578f5bf`) and 64-lane RT local shadows trace (`eb9a057a81d18c42`), `OPT_PASSES`, and `LARP_SHADER_SAVE_ONLY` (community shadow patch via `nullpaste.org/rAgI_uV_eEkj`).
  - Verified runtime downloader `scripts/get-runtime.ps1` (PR #198 by `c0ldpiston`).
  - Curated & benchmarked ports of `GIMZZY v3`, `cnf-extras`, and `ZerefDragnee1l` DLSS NaN/Inf guard.
- **gimzzylarpv4** by **Gimzzy** (GPL-3.0-or-later), ported selectively:
  - NaN/Inf guards in the projected decal replacement shaders (`1f1fbd86759b3da2`, `b96880482a17f632`, `e4a9f58e3acfcf7b`, `c4183d3cbee28e8e`) and the final composite (`7c649c422f6208e4`), rebased onto `view_heap_layout.hlsli`.
  - The `WaveWide` rule for `CS_RTConstantCostShadowsTileClassificationNormalCones` (`0x2620618869072a85`, flat 16 px blocks in local shadows).
  - Lock-free after-call hook sites with a panic guard (`larp-loader` `after.rs`), Alt+Enter from a maximized window, premultiplied SDR UI over HDR10, run-copy DualSense haptics ring, XMA decoder FTZ/DAZ and "Pro Audio" MMCSS, `LARP_DRIVER_CACHE_TRIM` (opt-in).
  - The stuck weather and season fix (`LARP_WEATHER_FIX=1`, opt-in), from **sov87**'s `larp-weather-fix` (commit `4a675df`).
- **GIMZZY larp v3.0.0** (`COPYRIGHT-GIMZZY.txt`, GPL-3.0-or-later):
  - Thread priority preservation (`LARP_RECORD_SIDE`), Windows wake-up priority boost (`LARP_PRIORITY_BOOST=keep`), console FTZ/DAZ denormal float flushing (`LARP_DENORMALS=flush`), bulk E-core pool helper (`LARP_BULK_CORES`), and `LARP_FIRST_DRAW`.
  - Write-combined heap page retention (`LARP_WC_KEEP`), small-block heap retention (`LARP_HEAPL_KEEP`), `LARP_MEMORY_SAVER` (credited by GIMZZY to **StarRock**, GPL-3.0), and shared-mode WASAPI audio buffer sizing (`LARP_AUDIO_DEVICE_MS`).
  - Ray-tracing structure cache (`LARP_RT_STRUCT_CACHE`), native f16 shader narrowing (`LARP_F16_NATIVE`), 16-bit pixel interpolation high-half fix (`LARP_INTERP_HIGH_HALF`), DLSS-G motion flag overrides (`LARP_SLFG_CAMERA`, `LARP_SLFG_DILATED`, `LARP_SLFG_JITTERED`), and `LARP_CARD_RESERVE_MB`.
- **cnf-extras** (public GPL-3.0-or-later package):
  - Standing copy slabs (`LARP_COPY_SLABS`) and single-maker serialization (`LARP_ONE_MAKER`), buffer-ahead worker (`LARP_BUFFER_AHEAD`), heap-ahead worker (`LARP_HEAP_AHEAD`), timed/sliced card waits (`LARP_CARD_WAIT`), stall watchdog feeder (`LARP_FEED_ON_STALL`), view-finish guard (`LARP_VIEW_FINISH_GUARD`), and record-set overflow guard (`LARP_RECSET_GUARD`).
- **ZerefDragnee1l** — DLSS NGX NaN/Inf input sanitization guard (`3c88d8940`, `1fd05bbf0`).
- **Whiplash** — GPU shader optimization switches (`LARP_NV_FAST_FLOAT`, `LARP_MEMORY_FAST_FAULT`, `LARP_BVH_SAME_PAGE`, `LARP_MEMORY_WATERFALL`, `LARP_MESH_DYNAMIC_COUNTS`, `LARP_OPT_CFG_MERGE`).
- **Darner** ([TrustNo1/Darner](https://github.com/TrustNo1/Darner), PR #483 by `theforgotten669`, GPL-3.0) — zero-shader-recompile screen-effect strips (`LARP_NO_VIGNETTE`, `LARP_NO_SCREEN_GRADIENT`, `LARP_NO_SCREEN_OVERLAY`, `LARP_NO_DOF`) and `vi_patch` toggles.
- **Kelvaroq** — host physical RAM floor (`LARP_HOST_RAM_FLOOR_MB`).
- **JannikCrack** ([JannikCrack/funk-larp](https://github.com/JannikCrack/funk-larp)) — effective environment-override display in the F10 start settings menu (`crates/larp-hle/src/settings/extra.rs`).
- **VODKA** ([skuza-oss/vodka](https://github.com/skuza-oss/vodka)) — hot-map sharding & `DispatchMesh` `ID3D12GraphicsCommandList7` caching (`354bac44`), `sendprep`/`placeline`/`cullfirst` (`64253c86`), AVX2 `bcpack` texture decompression, 2-worker XMA decoding (`#2458`), lock-free `made_ready` descriptor fast path, single-pass COM-deduped `rt::live()`, in-place BLAS `compactable_after_build` preservation, hoisted `list_ctx` / zero-copy standing-table fast path / `CAST_USE_DIRTY` skip in `draw.rs`, cold-outlined `cardzones::times()`, opt-in `D3D Background Thread` / NVIDIA compiler-thread priority (`LARP_THROTTLE_NV_COMPILER`, `abd2817`/`2d1dc51`/`9ac7af7`), and O(1) wave-batched `mips_send` barriers (`0208882`).
- **MiniXS** ([Androtim/MiniXS](https://github.com/Androtim/MiniXS), `v2.1.1`–`v2.1.3-rc.1`) — zero-downgrade VRAM, RT, RAM, and CPU ports & integrations:
  - Tight `<9 GiB` 4K texture/owned-copy slab sizing, lazy depth-plane twins, multi-order + max-overlap-fit `poolheap` alias packing, and `OMSetRenderTargets` dedup (`State::set_targets`).
  - **LarpCeption** ([larpalpatin/LarpCeption](https://github.com/larpalpatin/LarpCeption), Lowtide, `009337a`/`dc1fbbe`) — device-local VRAM `Ready::counts` (`u252`), VEH-guarded AVX2 `larp_read_in_place_avx2` (`safecopy.rs`), best-fit D3D12MA texture heap packing (`LARP_TEXHEAP_FIT`), and normal-priority `larp-reaper`.
  - **DarlingLucia** ([Praisser/DarlingLucia](https://github.com/Praisser/DarlingLucia), `03ad2d8`) — `mimalloc` v3 `purge_delay=200` + `page_commit_on_demand=1`, post-warmup DXIL shedding (`LARP_SHED_DXIL`), and shader-container shedding with on-demand `created-shaders.bin` reload.
  - **Revive** ([VictoryX-dev/Revive](https://github.com/VictoryX-dev/Revive), `Szabolcs05`, `2b176f0`/`4087b70`) — D3D12 Tight Alignment (`LARP_TIGHT_ALIGNMENT`) for eligible placed textures.
  - **LarpCity (`larpcity/larp`)** upstream PRs ported alongside MiniXS: `#2776` (4-byte packed `HostList::scratch_words`), `#4014` by `vanya890` (4-level DirectStorage priority classes), `#4477` by `ExzoTikStyle` + `#5602` (`LARP_OPT_FENCE_WAIT` `WaitOnAddress` fence-wait detour with 25 ms timeout), `#4927` (`de4ae5b` null-safe `bvh::write_info`, unbound `CONSOLE_PREBUILD == 0` guard, empty-buffer `packed_indices_len`), `#5011` (`443a1fa` runtime-only `LARP_INPUT_SCRIPT` warm-manifest exemption), and `#5559` (`d540178` `LARP_PATCH_INSERTQ` native SSE2 dynamic `insertq` thunks).
- **OceanDrive** ([SpaYco/OceanDrive](https://oceanport.site/SpaYco/OceanDrive)) — command-list `ByteViews` caching (`3d29e580`), descriptor table layout caching & single-read 32B view record decoding (`7e86e41d`), and `1.0x` native default upscaler scale (`d5213994`).
- **aptenstudio** (`3782be1c2`), **hederbrian**, **smacket**, **eyyun**, **vanya890**, **ExzoTikStyle**, **P2xe1**, **Pavan Rikhi**, **sov87** — upstream fixes included in the `v1.2.3` base.

## FUNK Custom Engineering
- Hybrid topology scheduler (`cores = hybrid` / auto-promotion under `cores = fast` for `<14` P-thread Intel hybrid CPUs like Core Ultra 7 265KF / 285K while preserving `BindFast` on 16-P-thread Intel i9 & dual-CCD Ryzen 9 X3D and `Free` on uniform CPUs).
- Static load-time Zen 2 ISA patcher (`clzero`, `monitorx`/`mwaitx`, SSE4a `insertq` on non-AMD CPUs; automatic no-op on AMD Ryzen).
- Sub-millisecond hybrid sleep+spin frame pacer (`sleep_precise`) with `frame_rate` pacing floor (`30`/`40`/`60` Hz clamp fixing 40 FPS indoor fast-forward without speeding up cutscenes), `kernel::SetThreadPriority` → `placement` delegation + `recordside` non-clobbering thread-class preservation under hybrid P-core hints, controller + map/F10 cursor auto-hide & immediate capture sync (`WM_APP_SYNC_CURSOR`), opt-in RT & copy-queue tuning (`LARP_RT_FAST_BUILD`, `LARP_DIRECT_COPY_KB`, `LARP_EARLY_COPY_KICK`, split RT `cardzones` telemetry), expanded native Ultrawide presets (`2560x1080`, `3440x1440`, `3840x1600`, `5120x1440`), commit-guard recovery hysteresis, `mimalloc` commit purging, Blackwell decoupled BVH 16B loads (`LARP_BVH_VEC16`), opt-in `LARP_REFLEX_SLEEP=0`, startup gameplay hot-set pipeline pre-warmer, quad-variant fallback, `LARP_PIPELINE_DROP_MS`, live F10 color grading presets/sliders with Streamline HUD-less exclusion, and 5x/6x RTX 50-series MFG support.

## Third-Party Runtimes (Downloaded Separately via `setup-runtime.cmd`)
FUNK releases do not bundle unlicensed third-party binaries. `scripts/get-runtime.ps1` downloads official, signature/SHA-256-verified files directly from upstream:
- **Microsoft Direct3D 12 Agility SDK** (Microsoft Corporation, signed)
- **SDL 3** (libsdl.org, zlib license, SHA-256 pinned)
- **AMD FidelityFX SDK 2.4.0** (Advanced Micro Devices, signed & SHA-256 pinned)
- **NVIDIA DLSS SDK 310.9.16** (NVIDIA Corporation, signed & SHA-256 pinned)
- **mimalloc** (Microsoft, MIT license, compiled from crates.io)
