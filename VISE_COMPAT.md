# VISE v0.6.2 runtime compatibility audit

Audit of how this branch (`feat/v162-features`) runs next to VISE v0.6.2
(letilav0/VISE, MIT, `CHANGELOG.md` 0.6.2 of 2026-12-16), against VISE's
`docs/launcher-integration.md` and `profiles/1.0.2.1.json`. Source-level
audit only: nothing here was run on hardware.

## 1. How `bin\xinput1_4.dll` loads

- `larp.exe` imports `XInputGetState` / `XInputSetState`
  (`crates/larp-hle/src/modules/gameinput.rs`, windows-sys 0.61
  `windows_link::link!("xinput1_4.dll" ...)`). The import is not delay-loaded
  (`apps/larp/build.rs` delay-loads only `winmm.dll` and `d3d12.dll`), and
  `xinput1_4.dll` is not a KnownDLL, so Windows loads it **at process start
  from the executable's folder first**: VISE's entry proxy in `bin\` runs its
  `DllMain` (and starts `vise_core.dll`'s worker) before `larp`'s `main`.
- VISE's worker then polls (`poll_interval_ms`) until it finds a mapped image
  matching `profiles/1.0.2.1.json` (image size + COFF timestamp), i.e. after
  `larp run` maps the title. `larp` places its own hooks between mapping and
  `spawn_main`, so VISE's scans and `larp`'s hooks run in the same window,
  **in no fixed order**. Every `larp` hook compares its bytes before writing
  (`larp_loader::detour` / `patch`), and VISE's `NearHook` / `InlineHook`
  compare prologues too, so a lost race means one side declines a site, not a
  double patch.
- Without VISE, `xinput1_4.dll` resolves to `System32` as before.
- New: `mods::say_xinput` (end of `mods::load_all`) logs which
  `xinput1_4.dll` is loaded: Windows' own (log only), VISE's proxy
  (`vise_core.dll` loaded), or another proxy (also printed). It only looks
  modules up; nothing is loaded or changed, with or without VISE.

## 2. Can `kernel.rs`'s host policy refuse VISE's DLLs?

No. `crates/larp-hle/src/modules/kernel.rs` (`LoadLibrary*`,
`GetModuleHandleW`, `find_module` -> `HostPolicy::allows` / `refuse`) is the
**title's** import table (HLE exports bound into the console image). VISE's
`xinput1_4.dll`, `vise_core.dll` and its `plugins\*.asi` are loaded by the
Windows loader / real `LoadLibraryW` in `larp.exe`'s process, and their own
imports bind to the real `kernel32.dll`. They never pass through
`find_module`, so `HostPolicy` cannot refuse them. The policy only refuses DLL
names the *title* asks for. No change needed.

## 3. `SDL3.dll` handle borrowing

- `larp` loads `SDL3.dll` with the real `LoadLibraryW` by full path
  (`LARP_SDL_PATH`'s folder, else `bin\`), on its `gameinput: sdl` thread,
  when the title first creates its input object (`gameinput::host` ->
  `sdl::start`). It is a normal module, so VISE's
  `GetModuleHandleW(L"SDL3.dll")` (by base name) finds it.
- VISE 0.6.2 (`plugins/luau/src/input_pad.cpp`, `plugins/vise-menu/src/sdl3_gamepad.hpp`)
  never loads `SDL3.dll` itself; it re-probes on a rescan interval, so it
  picks up `larp`'s handle once `larp`'s SDL thread has started. It borrows
  pads via `SDL_GetGamepadFromID` under `SDL_LockJoysticks`.
- `larp` turns SDL's joystick/gamepad events off and reads pad state on its
  own SDL thread; VISE only reads state through the borrowed handles, so the
  two do not compete for events.
- Without `SDL3.dll` (`larp` falls back to XInput) VISE falls back to its
  read-only HID path. No change needed.

## 4. `mods.rs` loader vs VISE's folders

`mods::load_mods` loads only top-level `*.dll` / `*.asi` files of
`<root>\mods`, `bin\mods` and `%LOCALAPPDATA%\larp\mods`. VISE keeps its
plugins in `bin\plugins\` (loaded by `vise_core.dll`) and only asset folders
plus `README.txt` under `bin\mods\` (`stream\`, mount folders), so nothing of
VISE's is loaded twice. Do **not** copy VISE `.asi` plugins into `mods\`:
they would load before VISE's core and outside its ABI handshake.
`LARP_HOST_NAME` does not matter to VISE (it matches the mapped image, not the
process name).

## 5. Shared hook sites (build 1.0.2.1)

VISE locates almost everything by pattern; only `script_tick` has a fixed
RVA. Sites compared with `larp`'s tables (`crates/larp-game/src/hooks.rs`,
`crates/larp-game/src/lib.rs`, `apps/larp/src/*.rs`):

| Area | VISE (`profiles/1.0.2.1.json`) | `larp` | Shared? |
| --- | --- | --- | --- |
| Timecycle update | `hooks.timecycle_vars.update` (pattern, `NearHook`, 6-byte prologue `41 57 41 56 41 54`) | `apps/larp/src/timecycle.rs` native nofilter: same pattern, same function, `larp_loader::detour` over the same 6 bytes, **only when a `nofilter_*` row is on at start** | **Yes**: one owner per run (see 6) |
| Timecycle data | `apply` -> `frame_owner` +0x2480, `register` -> `names` / `name_count` | same addresses, read/written by native nofilter | Data only, no patch |
| Script tick | `script_tick` RVA `0x03DE2550` (19-byte inline hook) | co-op tick `script_mgr_update` RVA `0x029DFAF0` (`coop_natives.rs`, `LARP_COOP=1` only) | No, different functions |
| Prompts / text | `hud_hint`, `interaction_text`, `text_labels`, `text_messages`, `objective_text` (patterns, called, not detoured) | key prompts: `movie_address_builder` pointer `0x62F3388`, `string_assign` `0xEBBA60` (`larp_game::KNOWN_BUILDS`) | No overlap found by source; not verified against the binary |
| Weather | none in the 0.6.2 profile | `weather.rs` (`LARP_WEATHER_FIX=1`): `update_dynamic` `0x2370F50`, `find_weather_in_season` `0x2370A60`, `handoff_to_dynamic` `0x2370C10`, `eval_offset_hours` `0x2370E40`, `get_prev_day_pattern` `0x2370F00`, `update_overtime` `0x2371B40`, `clear_weather_persist` `0x3EB8510`, `reset_weather_overrides` `0x3E8FC40`, `weather_clock_save` `0x2880CB0`, `weather_clock_load` `0x2880D50`, patch `0x3E95141` | No |
| Watchdog | `game_watchdog.quit_flag` (read) | `larp_loader::watchdog_quit_flag` `0x71B6340` (set by `run.rs` only with `LARP_TITLE_WATCHDOG=0`) | Same flag, both only read or set it: no code patch |

VISE's spawn / outfit / phone / archive hooks have no `larp` counterpart in
these tables. The prompts row is a source comparison; confirm with VISE's
`vise.log` "located" lines on a real run before relying on it.

## 6. Native nofilter vs `nofilter.luau`

Both hold the same 18 timecycle values; run **one** of them.

- All `nofilter_*` rows off (default): `larp` places nothing, VISE's
  `VISE::_SET_TIMECYCLE_VAR_OVERRIDE` and `nofilter.luau` work as before.
- A row on and VISE's hook in first: `larp` finds the update's prologue
  changed, logs `nofilter: the timecycle update is hooked already`, places
  nothing, and F10 says so. `nofilter.luau` keeps working.
- A row on and `larp`'s hook in first: VISE's `update` scan fails, VISE logs
  that its timecycle natives are not offered, `nofilter.luau` logs "this VISE
  has no timecycle overrides", and `larp` logs that VISE is loaded too.
  Native nofilter does the work.

## 7. Changes made by this audit

- `apps/larp/src/mods.rs`: `say_xinput` (log of the loaded `xinput1_4.dll`)
  and `vise_loaded`, with a unit test of the classification. Read-only, safe
  without VISE.
- `apps/larp/src/timecycle.rs`: the coexistence note above, and one info line
  when VISE is loaded while native nofilter is placed.
- `kernel.rs`, `run.rs`: unchanged (no fix needed).
