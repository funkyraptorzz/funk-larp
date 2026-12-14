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
