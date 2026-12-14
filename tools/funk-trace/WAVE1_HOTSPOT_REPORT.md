# Funk Ghost Trace · Wave 1 findings

**All three leading modules match LARP translations.** None has a corresponding source in `shaders/replace/` at `7e05f9e8`. Start with the standard material pixel program for the cleanest individual measurement. Profile the two compute families per dispatch before choosing a variant.

## What ran

| Range ms | Capture / frame / graphics action | Nsight module → LARP program | Entry name from the program container | Range samples |
|---:|---|---|---|---:|
| 2.262368 | 21_18_06 / 13484 / 2471 | `b49e5802a8b7b1e4` → `47608b6c13152cd1` | `CS_GenerateShadowMasksCheckerboard_SampleHairScreenSpace_5e982407` | 67.657% |
| 1.938400 | 21_18_32 / 13851 / 3164 | `deb40064b550bdd1` → `8bbcbda6008eaa37` | `CS_Gather_Classified_2_255b235d` | 53.123% |
| 1.460704 | 21_18_06 / 13484 / 2487 | `49196e2003887681` → `48e74d16cbfa45e3` | `TL_PS_NoDir_PBR_MATERIAL_STANDARD_42ad1e50` | 96.247% |

- **Dispatch (5904–5906)** ran at 25.240864–27.503232 ms. The hair-only screen-space variant `888af37a584acf98` accounts for 32.277% of samples. The next batch starts at 27.5060 ms and is led by the **existing** shadow-ray replacement `96ccb14ef981fd85`. Keep that batch separate.
- **Dispatch + ExecuteIndirect (4301–4338)** ran at 79.299200–81.237600 ms. Gather variants 18 (`776d835da5ffa646`) and 0 (`c7feccae4e01e454`) contribute 21.327% and 14.242% of samples. [indirect.rs](../../crates/larp-gpu/src/indirect.rs#L700) independently names variant 2.
- **ExecuteIndirect (7114)** ran at 29.736320–31.197024 ms. The emissive pixel variant `612df2975f0911b8` contributes 3.069%. A single indirect action can contain multiple draws.

The same families change leaders in frame 13246. Gather 18 leads action 5055 (1.1312 ms) and the hair-only variant leads Dispatch (4094) (0.5700 ms). Profile both variants of each family.

Durations come from `events.csv`. The time-scoped percentages in `passes.csv` describe sampled warps. Multiplying them by range duration would give misleading individual shader costs. All three frames overflowed the 2,000 kB hardware event buffer with Time Every Action off and no application markers. Frame 13851 also contains a 47.5215 ms graphics submit gap. These captures cannot establish steady FPS or a speedup.

## Evidence and reproduction

The export folder `ngfx-finn-1797193321756` describes a 13 December 2026 capture of `a49fec98` on an RTX 5070 Ti, driver 621.47, locked base clocks. The build ID comes from the capture notes. The CLI and source review use `7e05f9e8`.

1. In the corresponding original `.ngfx-gputrace`, Nsight Graphics 2026.4.1 returned the module and shader index via `gpu_trace.get_shader_catalog` (shaders). Read `gpu_trace.get_shader_code` (binary, bytecode, file index 0, device 0). [wave1-map.csv](wave1-map.csv) records the indices, byte lengths and full SHA-256 values.
2. I read length-prefixed containers from local `pipelines/created-shaders.bin`. The program ID is the first 16 hex digits of BLAKE3 over the original container ([pipeline.rs](../../crates/larp-gpu/src/pipeline.rs#L189)). Entry names follow [make.rs](../../crates/larp-gpu/src/pipeline/make.rs#L647), omitting the final `_Wrapped`.
3. I regenerated candidates with a local release build of `larp_shader::emit::translate` using NVIDIA wave32, heap null slot 999999, title limit 606782 and SDK 10.0.26100.0 DXC. Both compute leads matched Nsight byte for byte in frame 13246 and had identical SHA-256 values in their requested frames. The regenerated pixel program matched the Nsight bytes directly in frame 13484. The search was targeted and does not rule out other containers producing identical code. No binaries or shader dumps are included.
4. To check a new build, use `LARP_CARD_TIMES=1`, `LARP_PIX_MARKERS=1`, an isolated fresh `LARP_CACHE_DIR` and `LARP_SHADER_SAVE` pointing to a private dump folder. Limit `LARP_SHADER_SAVE_ONLY` to comma-separated **program** hashes above. [pipeline.rs](../../crates/larp-gpu/src/pipeline.rs#L465) saves before replacement. Compare the captured bytes with both the translation and the effective replacement, accounting for digest repair and variants. Keep `shader replaced` lines for the program, stage, BLAKE3 and vkd3d fingerprints. Never join these directly to the Nsight ID. Repeat with Time Every Action enabled and a larger buffer until overflow clears. Keep profiling and performance runs separate.

The [CLI command](README.md) with the map matched all 90 ranges to events. Their leaders comprise 9 verified translations, 19 replacement byte matches, 16 AS build labels and 46 unresolved rows.

## Wave 2 priorities

Ranked by how clearly the capture isolates a candidate and how often the work recurs. Paths are proposed basenames under `shaders/replace/`. The timings are investigation budgets, with no projected savings.

| Priority | Candidate | First experiment |
|---:|---|---|
| 1 | `48e74d16cbfa45e3.pixel` | 96.247% share, 47.497% long scoreboard. Identify dependent material texture reads and redundant descriptor loads. Compare standard and emissive surfaces at multiple camera angles. |
| 2 | `47608b6c13152cd1.compute` and `888af37a584acf98.compute` | Largest batch. Separate checkerboard and hair-only dispatches. Inspect register lifetimes and shared mask work. Check hair edges, tile boundaries and temporal shimmer on both wave sizes. |
| 3 | `8bbcbda6008eaa37.compute` | Compare variants 2, 18 and 0 with identical tile counts. Inspect gather dependencies and indirect work distribution before rewriting. Variant 2 alone explains only about half the samples. |
| 4 | Existing `2dc364df5d3278b8.compute` and `34fb51b8a0312e82.compute` | Repeatable GI controls across all three frames. Probe sampling ranges span 0.7244–0.8292 ms and temporal GI 0.5718–0.6499 ms, each with over 99% leading share. Temporal GI shows 71–72% long scoreboard. Test history fetch latency first. |

A/B one change at a time on the same warmed route and profile. Compare card ms/frame, coverage, frame-time p99, and image pairs on wave32 and wave64. Preserve bindings, wave semantics and fallback behavior. Require GPU validation before landing.

## RT rebuild duplication

| Frame | AS build calls | AS-only ms | AS-containing ms |
|---:|---:|---:|---:|
| 13246 | 307 | 1.8380 | 1.8380 |
| 13484 | 351 | 0.4105 | 3.1638 |
| 13851 | 309 | 0.2314 | 2.2828 |

The inclusive column also counts co-batched dispatches. Neither column distinguishes BLAS, TLAS or micromaps. **The duplicate rate is unknown.** These tables have no cache-hit counters.

- Run a fixed route twice in one process with `LARP_RT_STRUCT_CACHE=report` and `LARP_CARD_TIMES=1`. Record the startup mode, bound and age (source defaults 64 MiB and 30 s). Keep the same budget for every run. [cache.rs](../../crates/larp-gpu/src/rt/cache.rs#L215) keys eligible rehydrated BLAS by descriptions, transforms and sampled buffer content independently of addresses. Top levels, updateable, GPU-owned/piece-backed and unreadable inputs are excluded. Both report and verify still build.
- For each window multiply the printed per-frame counts by its frame count, then sum across windows. Estimate **eligible duplicate fraction** as key-kept hits / keyed and **overall opportunity** as hits / (keyed + unkeyed). Report no rate for a zero denominator. Track hit MiB, moved hits, evictions, age-outs, relief and `rt builds/frame` alongside `layer: rt builds (rehydrate)`. Rates are rounded. A missing top-40 row is unknown.
- **Avoid double counting windows.** On this branch [host.rs](../../crates/larp-gpu/src/host.rs#L16162) calls `log_switches`, then [non-diagnostics builds](../../crates/larp-gpu/src/host.rs#L16277) also call `profile_report`. Both drain counters by swap. Sum increments from both lines for one frame interval, count the frames once and take the latest occupancy gauge. The second line may be entirely zero.
- Repeat in a fresh process with `verify`. Require nonzero full comparisons and zero `same key, other inputs` mismatches across all windows. A mismatch blocks reuse. Verification reads full buffers and changes CPU cost. Report-mode bytes use result size, while live entries retain a lease and positions. Live reuse also requires a submitted build ([cache.rs](../../crates/larp-gpu/src/rt/cache.rs#L328)). Only a subsequent off versus live A/B measuring actual reuse, unsent hits, rehydrate time, memory, p99 and image correctness can establish savings.
