# The launcher

`Fidelity-Enhance.exe`, at the top of the folder, does what `SETUP.cmd` and `START.cmd` do, with a window: the player's copy of the game is chosen or found, the
game's PC program is made from it, and the game starts with the settings of its pages. Whoever likes the command files better uses those: both read and write the
same files.

It is the launcher of Fidelity-Enhance, ported from bandaid-enhance's, changed for Hustler. Its look is that of Kelvaroq's launcher. The faces are Plus Jakarta Sans
and JetBrains Mono (`assets/fonts`, SIL Open Font License 1.1).

## Before the game starts

`Play` does these one after the other, and each only if it is needed:

| | What happens | Where to look |
|---|---|---|
| 1 | If no copy of the game is chosen, it is the one that a Fidelity, or another Hustler, beside this folder or above it plays with | `game-dir.txt` |
| 2 | `bin\hustler.exe` is made from it, and again if the copy or `hustler_builder.exe` is another one (`pc-program`, as `SETUP.cmd` does) | `launcher-data\make.log` |
| 3 | A first start's part is done alone (`LARP_PC_SETTLE`): saves, settings and keys come from Fidelity if there is one, `settings.ini` and `bindings.ini` are written. A player who has things of their own here already is asked first, by the game itself. This happens as soon as the launcher is open, so that its pages show what the player has | `launcher-data\settle.log` |
| 4 | NVIDIA's driver keeps 512 MB for a program's shaders if nobody has told it otherwise, and the game can crash with so little. If it is less than it should be (2 GB; 1 GB on a card with less than 12), the player is asked, once, and then Windows asks for administrator rights. With them only this program runs, a second time, changes that one setting of the driver's and ends (`--raise-shader-heap`). The game never has them. It starts after a No, too. (`Compile everything` asks the same) | the page This PC, `NVIDIA shader heap`; after a No `launcher-data\shader-heap.txt`, without which it is asked again |
| 5 | The saves are copied (`Copy the saves before each Play`; the last 10 copies stay) | `launcher-data\save-backups` |
| 6 | The game starts, with the switches that `START.cmd` gives it | `logs\play.log` |

While the game runs nothing of its files is written. When it has ended, the launcher says how, in words if the log or the exit code has a reason.

If `bin\dlss` has no `nvngx_dlssd.dll`, which Ray Reconstruction needs, it is copied from the `bin\dlss` of a Fidelity beside this folder or above it.

Some copies of the game lack one file (`data\ttdb\graphics\ttdb_graphics.ttpf`), and end a few seconds after the title. The page Game says so then; the game
can be started all the same.

`Compile everything` (Performance) does what `COMPILE-ALL.cmd` does. It can be stopped at any time and goes on where it was.

## One place for each choice

| File | What is in it |
|---|---|
| `settings.ini` in the data folder | all that F10 has. A row here and a row there are the same line |
| `bindings.ini` | the mouse's options and the keys; F10, Controls, sets the keys themselves |
| `options.ini` | what has no row in F10: films, mods, tearing, memory for textures, Ray Reconstruction's inputs, and so on |
| `env.ini` | the folders, the add-ons, and any other switch of [SWITCHES.md](../docs/SWITCHES.md) |
| `game-dir.txt` | the folder of the player's copy, as `START.cmd` reads it |
| `profiles\<name>.ini` | a preset of the player's |
| `launcher-data` | what the launcher keeps for itself: its state, the last starts, their logs, the copies of the saves |

A switch counts over `settings.ini`, and F10 cannot change what a switch sets. So nothing that F10 has goes into `options.ini` or `env.ini`, and a line there that says
the same as a row moves into that row when the launcher starts. An `options.ini` of Fidelity's launcher is taken apart in the same way; the old file stays as
`options.ini.fidelity`. Of every other file the first copy stays beside it as `<name>.before-launcher`.

Fidelity's own presets (`profiles\*.ini`) can be put into the folder `profiles` here. What they say of Fidelity's renderer is left out.

If the folder chosen for the cache has other things in it, the cache gets a folder of its own in there, `Hustler cache`. Clearing it deletes only what the game made.

## The pages

| Page | |
|---|---|
| Play | the start as Series X or Series S, what the game needs of the PC, the logs, and one file of them all to send |
| Presets | ready ones, some for cards with less memory, and the player's own |
| Display, Upscaling, Ray tracing, Graphics, Performance | F10's settings by what they do, with the few of `options.ini` beside them; compiling everything, and the cache |
| Mouse and keyboard, Controller | the mouse's options, driving and flying, and what a DualSense has |
| Game | the program's files, what one has in Fidelity, films, mods, add-ons, the folders |
| Advanced | other switches, the saves' copies, what the log says |
| This PC | the card, NVIDIA's shader heap, memory, processor, disk, Windows |

It is made for the mouse. With the keyboard: arrows, Enter and Space, Tab, Esc, Backspace or Delete for a row's default, Ctrl+Tab between the pages, Ctrl with plus,
minus and 0 for the size.

## Where things are in the source

| File | |
|---|---|
| `launcher.rs` | the pages (`PAGES`), what is done before the game starts, options, folders |
| `launcher_more.rs` | the rows made from files, presets of the player's, old files that move to their rows |
| `game.rs` | F10's settings: names and short lines. What there is, and its values, is `crates/larp-game/src/settings.rs`, compiled in here |
| `ini.rs` | `options.ini`: its keys, its text, the switch of each. The program reads them in `crates/hustler-pc/src/switches.rs`; a test compares the two |
| `more.rs` | files, logs, this PC, the switches of `docs/SWITCHES.md` |
| `heap.rs` | NVIDIA's shader heap: read, and raised with administrator rights. How the driver is asked is the game's own file (`crates\hustler-pc\src\render\nvidia.rs`) |
| `sys.rs` | Windows' pickers, starting programs and hearing of their end |
| `presets.rs` | the ready presets |
| `app.rs`, `theme.rs` | the window, the look |
| `check.rs` | the test that works every row |

## Building and testing

It is a workspace of its own. In this folder:

    set CARGO_TARGET_DIR=..\target\launcher
    cargo build --locked --release

and `Fidelity-Enhance.exe` goes to the top of the folder, beside `START.cmd`. `BUILD.cmd` does both.

| | |
|---|---|
| `cargo test --locked` | the rules: files, presets, a first start step by step with programs that do nothing |
| `Fidelity-Enhance --feature-test <folder>` | a window off the screen in which every row is worked with clicks and keys, in a folder made for it there; after each step the files are read. The list is `launcher-test.tsv`, the exit code is 0 if all is as it has to be |
| `Fidelity-Enhance --shot <file.png> --sample <folder>` | a picture of every page; with `--click-test` of a run of clicks |
| `checks\screen-check.ps1` | what only a screen shows: square corners, maximising |

A package has a `version.json` beside the launcher, with `name` (what stands at the foot of the window's left side) and `cpu` (`avx2` or `avx512`: what the program was
built for). Without one, the launcher says that `BUILD.cmd` makes what is missing.

They run under Wine as well (with Xvfb and Mesa), which is where they were run last. The launcher has not started the real game yet.
