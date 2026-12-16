# HANDOFF: Agent E (native nofilter, VISE audit, input fixes, rain fix)

Branch `feat/v162-features`. Four commits, all `Cache: NONE`, every new
feature off by default. **Nothing here was built or tested**: no warm
`target/` in this worktree, so the Integrator runs `cargo build` /
`cargo test` after the merge. Files outside Agent E's list were not touched:
the lines below are for whoever owns them.

## Commits

1. `feat(timecycle)`: native nofilter (`apps/larp/src/timecycle.rs`), rows
   `nofilter_vignette` / `nofilter_color` / `nofilter_grain` /
   `nofilter_lens` (default off), `LARP_NOFILTER_VIGNETTE` / `_COLOR` /
   `_GRAIN` / `_LENS`, and a `postfx.rs` guard so `LARP_NO_VIGNETTE` is not
   applied twice.
2. `docs(vise)`: `VISE_COMPAT.md` (VISE v0.6.2 audit) and a read-only
   `xinput1_4.dll` log line in `mods.rs`.
3. `fix(input)`: mouse-rebound triggers at the wheel (LMB/RMB "stuck" when
   driving after a rebind), F10 Controls "Controller mode" and "Input
   backend" rows, `5120x2160` resolution preset.
4. `feat(weather)`: VODKA's opt-in rain fix (`e8e1a6c2c` + `2ee84de33`
   VirtualQuery cache), `rain_fix` F10 row, `LARP_RAIN_FIX` (off by
   default), and this file.

## Needed outside Agent E's files

### `crates/larp-gpu/src/pipeline/manifest.rs` (Cache: NONE status depends on it)

None of the new variables reach a pipeline description. They are not
runtime-only yet, so setting any of them today changes the blob key and
rebuilds every PSO. `LARP_WEATHER_FIX` is already missing from the list on
`main`.

- `RUNTIME_ONLY` (line 83, `[&str; 70]` -> `[&str; 72]`): add
  `"LARP_WEATHER_FIX",` and `"LARP_RAIN_FIX",` (VODKA put them after
  `"LARP_GAME_LANGUAGE"`).
- `RUNTIME_ONLY_PREFIXES` (line 190, `[&str; 6]` -> `[&str; 7]`): add
  `"LARP_NOFILTER_"`.
- Add the three names to the manifest tests' runtime-only variable lists
  (VODKA's `e8e1a6c2c` diff of this file shows where).
- Leave `LARP_NO_VIGNETTE` as it is: it changes PostFX translations
  (`postfx::Strips` is part of the key) on purpose.

### `scripts/launch-funk.ps1` (optional, launcher users)

Defaults block (after `no_dof = 'off'`, line 77):

```powershell
    nofilter_vignette   = 'off'
    nofilter_color      = 'off'
    nofilter_grain      = 'off'
    nofilter_lens       = 'off'
    rain_fix            = 'off'
    weather_fix         = 'off'
```

Env block (after the `no_dof` line, line 239):

```powershell
if ($opt['nofilter_vignette'] -eq 'on') { $env:LARP_NOFILTER_VIGNETTE = '1' }
if ($opt['nofilter_color'] -eq 'on') { $env:LARP_NOFILTER_COLOR = '1' }
if ($opt['nofilter_grain'] -eq 'on') { $env:LARP_NOFILTER_GRAIN = '1' }
if ($opt['nofilter_lens'] -eq 'on') { $env:LARP_NOFILTER_LENS = '1' }
if ($opt['rain_fix'] -eq 'on') { $env:LARP_RAIN_FIX = '1' }
if ($opt['weather_fix'] -eq 'on') { $env:LARP_WEATHER_FIX = '1' }
```

Note: `LARP_NOFILTER_*` set by the launcher **fixes** the F10 row (as
`LARP_RR` does). `LARP_RAIN_FIX` only sets the default: F10 can still
override it live (`rain_fix` has `env: None`).

### `scripts/options.funk.ini` (optional)

After the "Zero-recompile screen-effect toggles" block (line 118-123):

```ini
; Native nofilter (game build 1.0.2.1): holds the title's own filter values at
; neutral through its timecycle, live from F10 once one is on at start. Do not
; also run VISE's nofilter.luau (VISE_COMPAT.md).
nofilter_vignette = off
nofilter_color = off
nofilter_grain = off
nofilter_lens = off

; Weather (build 1.0.2.1): rain_fix brings back free-roam rain (live in F10);
; weather_fix unsticks the dynamic weather and seasons. Both off by default.
rain_fix = off
weather_fix = off
```

### `crates/larp-hle/src/settings/look.rs` (optional)

The new-style menu puts unplaced options under "Other". To group them, add
`"nofilter_vignette", "nofilter_color", "nofilter_grain", "nofilter_lens",
"rain_fix"` after `"heat_haze"` in `LAYOUT`'s `look.section.image` (line ~91).

## Decisions and known limits

- **Native nofilter is placed only when a row is on at start** (env or
  `settings.ini`). With every row off nothing is written to the title, and
  VISE keeps its own timecycle natives. Once placed, all four rows toggle
  live. Turning the first one on from all-off needs a restart, and F10's
  status line says so.
- **VISE race**: VISE's worker polls for the mapped image while `larp` places
  its pre-title hooks, so either may take the timecycle `update` first. Both
  compare the prologue before writing; the loser backs off with a log line.
  Details in `VISE_COMPAT.md` section 6.
- **postfx guard is env-only**: `LARP_NO_VIGNETTE` is dropped only when
  `LARP_NOFILTER_VIGNETTE` is set in the environment (postfx is read before
  `settings.ini`). If nofilter then cannot place its hook (another build, or
  VISE took the site first), neither removes the vignette in that run.
  Rare; a fix would need the hook's result before the first translation.
- **Rain fix hook**: like VODKA, `rain::install` hooks the dynamic weather
  update (or shares `weather.rs`'s hook) even when off, so F10 can turn it on
  live. While off, `tick` returns after one atomic load and one mutex check.
  There are no save-load hooks.
- **Weather fix**: unchanged, still off unless `LARP_WEATHER_FIX=1`. PR
  `#1652` is dropped completely; only VODKA's focused `rain.rs` is ported.
- **F10 4-tab split (VODKA `bfc640ec`) not ported.** This tree's classic
  menu has Controls as the middle tab with localized tab names, and
  `settings/look.rs` (outside this agent's files) already tabs the new-style
  menu. A port would have to reorder tabs and rewrite VODKA's tests against
  a different base, so it is not the clean port asked for.
- **Input fixes**: worked out from the code. The GitHub issues
  (Address-Haunting, Morgin187) could not be read from this environment.
  The driving fix matches the symptom: triggers rebound to mouse buttons
  were ignored at the wheel, and LMB stayed hard-wired to RB.
- **Licensing**: nofilter.luau is GPL-3.0. Only its facts are used (18
  variable names, their neutral values, four groups); no Luau code is ported.
  VISE (MIT) patterns and offsets are credited in `timecycle.rs`. `rain.rs`
  keeps its GPL-3.0-or-later / MIT attribution header from VODKA.
