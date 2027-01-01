# Development

[overview.md](overview.md) has the mod in short: how it works, the rules that must hold, and where to change what.

## Building

On Linux it needs only Rust:

```sh
scripts/package.sh
```

This runs the tests, builds `target/release/libWeatherEvolved.so`, and puts the mod's folder in
`dist/WeatherEvolved/` and, if `zip` is installed, `WeatherEvolved-<version>-pengvin.zip` beside it.

On Windows it needs Rust (MSVC toolchain) and the Visual Studio C++ build tools (for MinHook and
`guard.c`). See [windows.md](windows.md) first:

```powershell
cargo test --release
cargo build --release          # target\release\WeatherEvolved.dll
powershell -ExecutionPolicy Bypass -File scripts\package.ps1   # dist\ with the files to copy
```

## Where things are

| | |
|---|---|
| `src/brain.rs` | The weather itself: spells, odds, mixes, the plan. It makes no game calls. |
| `src/runtime.rs` | What runs every tick: it holds the plan against the game and moves the weather. |
| `src/fade.rs` | Moving the sky from one weather to the next, and holding a mix. |
| `src/season.rs` | The seasons: where the year is, what each does to the odds, their moods, the sun's times. |
| `src/sun.rs` | Moving the game's sunrise and sunset, and the log of what becomes of them. |
| `src/clock.rs`, `src/skip.rs` | The mod's clock, and telling sleep from a loaded save. |
| `src/names.rs` | The two names the game has for most weathers. |
| `src/phone.rs`, `src/schedule.rs` | The phone's forecast and the schedule file. |
| `src/app/` | Weather+, the mod's app on the phone: what it tells (`report.rs`), its texts (`words.rs`), its pages (`pages.rs`, `pages/`), what it picks as the best moments (`moments.rs`), how likely rain is on the days that aren't sure (`outlook.rs`), how the pages are drawn (`draw.rs`), its sounds (`sound.rs`), and its place on the phone (`host.rs`). The alerts: which there are (`alerts.rs`) and how they are shown (`notice.rs`). |
| `src/moon.rs` | The moon in the game's sky, for any night, and a check of it against what the game has. |
| `src/heat.rs` | How warm a weather will be at an hour, from the game's own curves. |
| `src/left_sky.rs` | The sky a mission leaves: seen to jump, put back and kept. |
| `src/state.rs`, `src/config.rs` | What is remembered over a restart, and the settings. |
| `src/settings.rs` | The settings that Weather+ changes, and how they go back into the file. |
| `src/rain.rs` | The rain fix. |
| `src/clouds.rs` | How the game itself spreads new clouds, read for the log. |
| `src/game.rs`, `src/hook.rs` | The game's commands and tables. |
| `src/pengvin.rs`, `src/dll.rs`, `src/os/` | The entry under PengVIn and on Windows, and what differs between the two. |

What they do in the game is in [how-it-works.md](how-it-works.md).

## Tests

`cargo test --release` runs the unit tests. The weather logic and the schedule make no game calls, so
they are tested without the game. `examples/offline_check.rs` runs the binding and site checks against
a `game_scarlett_master.exe` on disk without starting it:

```sh
cargo run --release --example offline_check -- /path/to/game_scarlett_master.exe
```

## The app's pages

`examples/app_pages.rs` draws the pages of Weather+ as pictures of the phone's screen, for a number of
weathers and settings:

```sh
cargo run --release --example app_pages -- /path/to/a/folder
```

## Simulating the alerts

`examples/alerts.rs` plays in-game days and lists the alerts, with the weather there is as they come, and
how many of each kind there are:

```sh
cargo run --release --example alerts -- high 30 1 40 0 32
```

The values are `variance`, in-game days, a seed, how many alerts to list, `1` for every kind (`0`: those
that are on by default), and `alert_heat_from`.

## Simulating the weather

`examples/simulate.rs` shows a timeline, the time shares, the mixes and the fade lengths over any
number of hours of play:

```sh
cargo run --release --example simulate -- high 30000 42 25 20 normal rare 120 33
```

The values are `variance`, the hours of play, a seed, `fair_share`, `light_share`, `sunny_breaks`,
`long_spells`, how many real minutes an in-game day lasts, and `mixes`. All of them can be left out,
from the end.

`examples/simulate.rs` has no seasons. `examples/seasons.rs` plays years of them, and tells for each season how much
sun, rain and storms it has, how many stormy days (the 5th, 10th, 50th, 90th and 95th of 100 years), storms out of the
sun, cold fronts, and how many hours of play lie between two tropical storms and two hurricanes. At the end it has what
the seasons are known for: how many are known for each mood, and what those are like against the others:

```sh
cargo run --release --example seasons -- 250 14 high 25 20
```

The values are the years (a hundred take about 50 seconds), the days in a season (`0`: no seasons, to compare),
`variance`, `fair_share` and `light_share`. After a change of the odds in `src/season.rs`, put what it says into
`Cycle::against_the_year`, which the season's page goes by, into `USUAL` and `usual_share` in `src/app/recap.rs` (the
lines "of 14 days" and "the weathers of each"), and into [weather.md](weather.md#the-seasons), and add one to `ODDS` in
`src/flow.rs`, so that the days that aren't sure yet are drawn anew.

`examples/clock_speeds.rs` plays the weather by a game's clock that runs as unevenly as the real one. It
shows how long weathers and changes last in play by day and by night, and whether the hours told stay and
come true. The values are `variance`, in-game days, a seed, and by how many percent an hour differs from day to day:

```sh
cargo run --release --example clock_speeds -- medium 40 1 60
```

## Development mode

Set `dev = 1` in `WeatherEvolved.ini` to see the mod working straight away:

* With `fast = 1`, the mod's timing runs twice as fast, and fades take about half as long (20–30
  seconds with `fades = even`).
* Keys (they work only while the game window is in front, and beep when pressed, or show a short
  message under PengVIn):

  | Key | |
  |---|---|
  | Page Up | The next weather now |
  | Page Down | A storm system now (`storm =` sets which weather it starts with) |
  | Home | End the spell now (fair or light ↔ changeable or a storm system) |
  | End | The mod off / on (off = the game's own weather) |
  | Delete | Write a status line to the log |
  | Insert | The next kind of alert, as if its weather were coming |

* With `tour = 1`, it first runs a tour of the game's rain and storm types (`am_rain`,
  `am_thunder_storm`, `am_tropical_storm`...): each is held 45 s while the log measures the rain that
  reaches the camera (the weather engine's rain value LarpCity measured in #5574). Stay outside in
  free roam for its 21 minutes. With `tour = new` it shows the 32 versions that came last instead (patchy mist, dense
  fog, building clouds, heavy showers and so on, and a sandstorm at the end): 20 s each
  and 5 s for the change to it, all in about 14 minutes. `tour = versions` has the cool, thin, thick and winter versions
  and thin overcast, all 30 in 12 and a half minutes. The name is on the screen for ten seconds from the start of each
  change, and in the log, with what the game says it had. Page Up goes on to the next one, Page Down back to the one
  before.
* The log records every spell and change, the rain at the camera, the game's weather whenever it
  changes, and a status line every 30 seconds.

Set `dev = 0` again for normal play.

## Releasing a version

1. Set the version in `Cargo.toml` and `mod.toml`, run a build so that `Cargo.lock` follows, and add
   the version to `CHANGELOG.md`.
2. Run `scripts/package.sh`. It uses exactly the versions in `Cargo.lock`, and stops if that doesn't match `Cargo.toml`.
3. Tag the commit `v<version>`, and add the ZIP and its `.sha256` from `dist/` to the release on
   GitHub. Where GitHub Actions runs, `.github/workflows/pengvin.yml` builds and adds them by itself.
