# Shader audit: GPU hotspots vs translator overhead

`analyze_hotspots.py` ranks the heaviest translated shaders from a profile
bench run and measures how much of each one's DXIL is translator overhead, so
`larp-shader` work goes where the GPU time is. Python 3.9 or newer, standard
library only.

    python tools/shader-audit/analyze_hotspots.py --profile-dir <results\yyyy-mm-dd_hhmm> --dxil-dir <dumps>
    python tools/shader-audit/test_analyze_hotspots.py

Without `--profile-dir` it takes the newest results folder with a non-empty
`gpu-shaders.csv` under `--results-root`, `profile\results` in the current
folder, or `~\Downloads\activity-bench-kit*\...\profile\results`.

## Inputs

- `gpu-shaders.csv` (`scene, ms_per_frame, program`): pixel, mesh and vertex
  programs as `<stage> <hash>`, from a `LARP_CARD_TIMES=1` run.
- `gpu-passes.csv` (`scene, ms_per_frame, stretches_per_frame, longest_ms, what`):
  compute programs (`compute <hash>`) and draw pairs
  (`draws: mesh <hash> + pixel <hash>`). Compute programs are only here.
- `--dxil-dir` (repeatable, recursive): `<hash>.<stage>.dxil` files. A file
  with a `.cdxil` beside it is a `LARP_SHADER_SAVE` translator dump. Files
  under a `shader-replace` folder are hand-written replacements; they are
  skipped unless `--include-replacements`, and never count toward pass totals.

Ranking is the average ms/frame over the scenes (a scene without the program
counts 0); `--rank-by max` or `--scene sx-openworld` narrow it.

## Outputs (default `target/shader-audit/`, ignored by git)

- `SHADER_AUDIT.md`: top programs per scene, draw pairs, the
  `LARP_SHADER_SAVE_ONLY=` list, per-DXIL metrics, and compiler pass targets
  mapped to `crates/larp-shader/src/emit/` sources.
- `dump-hotspots.cmd`: a capture run for the hot shaders that have no
  translator dump. It uses the bench kit's `profile\Run-Profile.ps1` (one
  scene, `-NoCards -NoElevate`, `--capture-seconds` measured), or launches
  `--bin` directly. It sets `LARP_SHADER_SAVE`, `LARP_SHADER_SAVE_ONLY` and a
  fresh `LARP_CACHE_DIR` inside the output folder: cached translations are not
  saved, so a fresh cache is needed, and no other cache is read or written.
- `disasm/*.ll`: `dxc -dumpbin` listings; `decompiled/`: SPIR-V and HLSL when
  `dxil-spirv` / `spirv-cross` are found (`--no-decompile` skips them).

`dxc.exe` comes from `--dxc`, `%DXC%`, the newest Windows 10 SDK, or `PATH`.

## What is counted

From the disassembly: instructions, basic blocks, loops (back-edges by block
number), branches, phis, selects, texture and buffer ops, heap handles (and
non-uniform ones), wave ops, float ops with and without `fast`, and these
translator patterns:

| pattern | how it is found | source |
|---|---|---|
| buffer clamp | `UMin(x, 0x7fffffc0)` / `UMin(x, 0x07ffffff)` | `emit/shader.rs` `Shader::op` |
| heap clamp | a `UMin` feeding `createHandleFromHeap` (null slot, 2047 for samplers) | `emit/shader.rs` `heap_handle` |
| t252 / t253 / t255 loads | loads through `t252`/`t253`/`t255` handles in a non-zero space | `SLOT_TABLES` / `SLOT_SHIFTS` / `SLOT_STRIDES` users in `emit/lower.rs` |
| legacy mul guard | `select(x==0 \|\| y==0, 0.0, x*y)`; shared compares counted once | `emit/lower.rs` `legacy_mul` |
| zero select guard | `select(x==0, 0.0, c*x)`, the constant's compare folded | `emit/lower.rs` `legacy_mul` |
| bitcast round trip | `bitcast` of a `bitcast` back to the first type | `emit/lower.rs` (untyped registers) |
| waterfall loop | a loop whose header holds `WaveReadLaneFirst` | `emit/lower.rs` `memory_waterfall` |

Overhead ratio = estimated overhead instructions / all instructions.
Impact = ms/frame x overhead ratio. It is an upper bound that assumes GPU time
scales with instruction count; memory-bound shaders gain less. Confirm any
change with before/after bench numbers on wave32 and wave64 hardware, and keep
the output bit-exact: each guard exists for a console behaviour (`legacy_mul`
differs from a plain multiply for inf/nan, flushed denormals and -0).
