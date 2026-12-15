# Funk Gate

One command that says whether a candidate is safe to ship against a baseline.

```powershell
.\scripts\funk-gate.ps1 -Baseline v1.5.5 -Candidate HEAD                 # Fast: 2 scenes, 2 pairs
.\scripts\funk-gate.ps1 -Baseline v1.5.5 -Candidate HEAD -Mode Full      # 4 scenes, 3 pairs
.\scripts\funk-gate.ps1 -Candidate WORKTREE -PreflightOnly               # build + tests, no game
.\scripts\funk-gate.ps1 -Mode SelfTest                                   # prove the gate fails bad fixtures
```

Check a folder that is about to ship against the candidate's build:

```powershell
.\scripts\funk-gate.ps1 -Candidate HEAD -PreflightOnly -StagedShaderDir D:\dist\bin\shader-replace
```

Judge result folders that `Run-Profile.ps1` already wrote (`;` separates runs, paired by position):

```powershell
.\scripts\funk-gate.ps1 -BaselineResults "A1;A2" -CandidateResults "B1;B2" -BuiltShaderDir target\shader-replace -StagedShaderDir <dir>
```

Exit code: `0` PASS, `1` FAIL, `2` the gate could not run. Output goes to `target\funk-gate\<time>\`:
`gate-report.md` and `gate-report.json` (see `gate-report.schema.json`).

## What it checks

| check | fails when |
|---|---|
| pre-flight | release build fails, or `pipeline_sources` / the PR #376 blob tests fail or do not run |
| shader deployment | a `.dxil`, `.views` or `.interface` is missing, differs (SHA-256) or is left over |
| replacement shaders | a candidate game log says one was refused (`refused=` above 0) or not used (no `.interface`); in the baseline it is a warning |
| startup, launch to world | candidate over 20% slower (cold or warm cache), or any candidate launch over 300 s |
| Avg FPS / 1% low / p99 | worse by more than 1% / 3% / 3% |
| peak VRAM | more than 256 MiB higher |
| health | a crash, device removal, panic, unfinished run or missing scene |

A frame-rate or VRAM regression fails only when it repeats: the median of the pairs is over the limit
and so are more than half of the pairs. One bad pair out of two is a warning. With a single pair there
is nothing to repeat, so one noisy run can fail it. Startup, crashes and missing data need no repeat.

## A live run

- Needs the benchmark kit (`-KitDir`), set up for your game copy.
- It presses keys in the game window. Do not use the PC while it runs.
- It builds in detached worktrees under `-WorkDir` (default `%LOCALAPPDATA%\funk-gate`).
- It adds two builds to the kit, `funkgate-baseline` and `funkgate-candidate`, and **deletes their
  shader caches** so the first launch of each is a cold start. The NVIDIA driver's own cache is not
  cleared, so a cold start here is faster than on a new PC.
- Runtime DLLs are copied from the kit's newest run folder; choose another with `-RuntimeTemplate`.
- PresentMon needs admin: add `-Elevate`. Without it the translator's own frame lines are used.
- Peak VRAM is nvidia-smi's figure for the whole card, so close other GPU programs. Result folders
  without `*.gpu.csv` are judged from the game log's `vram X/Y GB` lines. Live runs need an NVIDIA
  card: the kit's `Run-Profile.ps1` stops after its first scene without nvidia-smi.

## Fixtures

`fixtures\base` is a healthy baseline and candidate; each `fixtures\cases\<name>` overlays one fault
and states the verdict and reason codes it must produce. They are synthetic (the `.dxil` files are
short text). Regenerate with `tools\funk-gate\New-Fixtures.ps1`.
