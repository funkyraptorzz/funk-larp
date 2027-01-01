#![allow(non_snake_case)]
//! Weather Evolved: seasons, and more, and more varied, weather for the game (Xbox Series build
//! 1.0.2.1) running under larp and its forks, or under PengVIn on Linux. A plain DLL for larp's
//! `mods` folder, or a native `.so` for PengVIn's: no launcher, no script hook, no menu. Built on
//! VarIable Weather Everywhere by Adstar123, whose name it had up to 1.1.0.
//!
//! The library's entry ([`dll`] on Windows, [`pengvin`] on Linux) finds the game and the script
//! commands the mod needs and gives it a tick on the game's script threads. Everything after that
//! happens in [`runtime`], decided by [`brain`]; what differs between the systems is in [`os`].

#[cfg(target_os = "linux")]
pub mod app;
pub mod brain;
pub mod clock;
pub mod clouds;
pub mod config;
#[cfg(windows)]
pub mod dll;
pub mod fade;
pub mod flow;
pub mod game;
pub mod heat;
pub mod hook;
pub mod left_sky;
pub mod log;
pub mod moon;
pub mod names;
pub mod os;
#[cfg(target_os = "linux")]
pub mod pengvin;
pub mod phone;
pub mod rain;
pub mod runtime;
pub mod schedule;
pub mod season;
pub mod settings;
pub mod skip;
pub mod stand_in;
pub mod state;
pub mod sun;

use std::collections::HashMap;
use std::path::PathBuf;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const NAME: &str = "WeatherEvolved";
/// What its library was called up to 1.1.0, and still is in the original mod.
#[cfg(target_os = "linux")]
const OLD_LIBRARY: &str = "libVarIableWeather";

/// The settings file in `dir`.
fn settings_file(dir: &std::path::Path) -> PathBuf {
    dir.join(format!("{NAME}.ini"))
}

fn load_config(dir: &std::path::Path) -> config::Config {
    let path = settings_file(dir);
    match std::fs::read(&path) {
        Ok(text) => {
            // (A note in another encoding keeps nothing from being read.)
            let text = String::from_utf8_lossy(&text);
            let mut problems = Vec::new();
            let c = config::parse(&text, &mut problems);
            for p in problems {
                log!("{NAME}.ini {p}");
            }
            c
        }
        Err(e) => {
            if e.kind() == std::io::ErrorKind::NotFound {
                let _ = std::fs::write(&path, config::DEFAULT_INI);
                log!("{NAME}.ini was missing: written with the defaults");
            } else {
                log!("{NAME}.ini can't be read ({e}): the defaults count");
            }
            config::Config::default()
        }
    }
}

/// The settings in `dir`, unless they turn the mod off.
fn settings(dir: &std::path::Path) -> Option<config::Config> {
    let cfg = load_config(dir);
    log::set_verbose(cfg.dev);
    if !cfg.enabled {
        log!("enabled = 0 in {NAME}.ini: nothing to do");
        return None;
    }
    if cfg.dev {
        log!("DEVELOPMENT MODE: fast changes, keys on, detailed log. Set dev = 0 in {NAME}.ini for normal play.");
    }
    Some(cfg)
}

/// Gets the mod ready for its first tick, with the game at `img` and its script `commands` (id to
/// handler); `state` is the file that carries the weather over restarts. `false`: it can't run in
/// this build.
fn bring_up(cfg: config::Config, img: &game::Image, commands: HashMap<u64, usize>, state: PathBuf) -> bool {
    log!(
        "game image {} at {:#x}, {} MB, build {}{}",
        img.name,
        img.base,
        img.size >> 20,
        img.build,
        if img.build == game::KNOWN_BUILD { " (Xbox Series 1.0.2.1)" } else { " (NOT 1.0.2.1: commands bind by id, engine sites will not match)" }
    );

    let natives = game::Natives::new(commands);
    log!("script commands bound: {}", natives.len());
    let missing: Vec<&str> = game::id::ALL.iter().filter(|(i, _)| !natives.has(*i)).map(|(_, n)| *n).collect();
    if !missing.is_empty() {
        log!("commands not found: {}", missing.join(", "));
    }
    let eng = game::Engine::find(img);
    let mut rt = runtime::Runtime::new(cfg, natives, eng, os::seed());
    rt.clouds = Some(clouds::Clouds::find(img));
    rt.moon = moon::Watch::find(img);
    rt.sun = sun::Sun::find(img, rt.moon.lit_at());
    rt.load_state(state);
    if !rt.prepare() {
        log!("nothing the mod can do in this build: it stays off");
        return false;
    }
    runtime::install(rt);
    true
}
