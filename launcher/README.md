# Funk Launcher

A small Windows front end for a FUNK install (Tauri v2 and WebView2). It starts
the game through the install's own `bin\launch-funk.ps1`, edits `options.ini`
and `settings.ini`, and backs up saves before it replaces them.

## Build

```powershell
cd launcher\src-tauri
cargo test
cargo build --release          # target\release\funk-launcher.exe
# or, from launcher\: npm.cmd install; npm.cmd run build
```

It is not part of the root Cargo workspace, so building the engine does not
build it.

## Use

Put `funk-launcher.exe` in the install folder (beside `options.ini`) or in its
`bin\`, or run it from anywhere and choose the folder. The `.cmd` launchers
keep working.

## What it writes

| Path | When |
| --- | --- |
| `options.ini`, `game-dir.txt` | You change a setting or the game folder. Old INI copies go to `launcher-backups\`. |
| `<data>\7952987A\settings.ini` | You change an F10 setting. Old copies go to `<data>\launcher-backups\config\`. |
| `<data>\7952987A` | You import or restore saves, after a verified backup in `<data>\launcher-backups\`. |
| `%APPDATA%\funk-larp\launcher.json` | The launcher's own preferences. |

Other forks' save folders are only read. Nothing is written while the game runs.

`FUNK_LAUNCHER_ROOT` overrides the install folder, for testing.

## What else it does (0.2)

- **Settings → Advanced:** launch tuning, the engine's F10 settings table (read from `crates/larp-game/src/settings.rs` at build time), untested engine options, data/cache folders, and Reflex 2 `frame_warp` (`settings.ini` `[picture]`, shown as unavailable when `larp.exe` does not know the key).
- **Controls:** visual keybind editor for `controls.ini` (rebind, add, clear, classic/modern layouts, options). Backed up before every write.
- **Mods:** install, turn on/off (`.disabled` suffix), remove (moved to `.removed`) and the engine's load order. Installed mods start turned off.
- **PC Setup** (Diagnostics): GPU/driver, runtimes, pagefile, NVIDIA shader heap and driver cache, HAGS, Game Mode, GPU preference, Defender exclusion and more, each with a one-click fix that asks before it acts.
- **Runtime libraries** (Updates & Cache): download with SHA-256 verification of Agility SDK, SDL3, DLSS, FSR and Streamline. Reflex 2 Frame Warp (`nvngx_latewarp.dll` 310.7) is a pinned on-demand download too, offered inline in Settings when Frame Warp is on; another NVIDIA-signed copy can still be imported from a file. `setup-runtime.cmd` still works.
- **Releases:** list, install, update, repair and roll back from `funkyraptorzz/funk-larp`, verified against `SHA256SUMS.txt`. Saves (`7952987A`), `options.ini`, `controls.ini`, mods, cache and runtimes are never replaced; replaced files are kept in `launcher-backups\releases`.
- **Launch:** live startup progress from the log, and a plain-language explanation of crash exit codes.
- One window per user, with its own WebView2 profile in `%LOCALAPPDATA%\funk-larp\webview2`.
