//! The game with a VIper mod linked in, made by the build itself (`LARP_MOD`).
//!
//! A mod made with VIper's SDK (a mod menu, a bench's camera flights) runs inside the game only once VIper's patcher has
//! linked it into a copy of the game's program: `viper-patch <game.exe> --mod <mod.dll> -o <copy>`. Run by hand, that
//! leaves a 120 MB `game_scarlett_master.viper` beside the game, and the copy's bytes are not the build's: the tables the
//! build goes by (`larp_game::identify`, the retail-only checks of `heap_budget` and `native_1440p`) are keyed by the hash
//! of the program, so a build given the copy as the game runs as an unknown build, with those off.
//!
//! `LARP_MOD=<mod.dll>` has the build do both steps itself and keep the game what it was:
//!
//! * VIper's patcher (`LARP_VIPER_PATCH=<viper-patch.exe>`, else `viper-patch.exe` beside the mod) links the mod into a
//!   copy of the program the build was given, in the build's own cache (`<cache>\linked`). The copy is named after the
//!   hashes of the program, the mod and the patcher, so it is made again only when one of them changes;
//! * that copy is what is prepared and mapped. Everything else about the game stays the program's own: its path and folder
//!   (where the title's files are), and its BLAKE3, which names the build.
//!
//! The build writes no copy beside the game (the mod keeps its own files where it always did). The patcher refuses any
//! program but the build it supports, and then so does the run. It is a separate program on purpose: its code
//! (LGPL-2.1-or-later) is not linked into the build, and no dependency, so no lockfile change (the lockfile is hashed into
//! `LARP_TRANSLATOR`, so a change would empty every shader cache).

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result, bail};

/// A mod linked into the game, and where the copy is.
pub struct Linked {
    /// The copy's bytes: what is prepared and mapped.
    pub bytes: Vec<u8>,
    /// The copy, in the build's cache.
    pub copy: PathBuf,
    /// The mod that was linked.
    pub mod_dll: PathBuf,
    /// Names the copy (the hashes of the program, the mod and the patcher): part of its mapped image's name too.
    pub key: String,
    /// The copy was made by this start, not found from an earlier one.
    pub made: bool,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The program `exe` (whose bytes are `original`) with the mod of `LARP_MOD` linked in, or `None` when the variable is
/// not set. The copy is kept in the cache's `linked` folder, which is made only when a mod is asked for.
pub fn link(cfg: &larp_core::Config, exe: &Path, original: &[u8]) -> Result<Option<Linked>> {
    link_into(|| cfg.cache_subdir("linked"), exe, original)
}

fn link_into(cache: impl FnOnce() -> Result<PathBuf>, exe: &Path, original: &[u8]) -> Result<Option<Linked>> {
    let Some(mod_dll) = env_path("LARP_MOD") else {
        return Ok(None);
    };
    let patcher = env_path("LARP_VIPER_PATCH").unwrap_or_else(|| mod_dll.with_file_name("viper-patch.exe"));
    let dll = std::fs::read(&mod_dll).with_context(|| format!("reading LARP_MOD: {}", mod_dll.display()))?;
    let tool = std::fs::read(&patcher)
        .with_context(|| format!("reading VIper's patcher: {} (LARP_VIPER_PATCH)", patcher.display()))?;
    let mut name = blake3::Hasher::new();
    for part in [original, dll.as_slice(), tool.as_slice()] {
        name.update(blake3::hash(part).as_bytes());
    }
    let key = name.finalize().to_hex()[..16].to_string();
    let copy = cache()?.join(format!("game-{key}.viper"));
    // A copy only ever appears here whole (it is written beside and renamed), so one that is there is the one.
    let made = !copy.is_file();
    if made {
        run_patcher(&patcher, exe, &mod_dll, &copy)?;
    }
    let bytes = std::fs::read(&copy).with_context(|| format!("reading the linked copy: {}", copy.display()))?;
    Ok(Some(Linked { bytes, copy, mod_dll, key, made }))
}

fn run_patcher(patcher: &Path, exe: &Path, mod_dll: &Path, copy: &Path) -> Result<()> {
    // Written under a name of its own (this process's), then renamed: a copy is there whole or not at all.
    let partial = copy.with_extension(format!("viper.{}.part", std::process::id()));
    let mut command = std::process::Command::new(patcher);
    command
        .arg(exe)
        .arg("--mod")
        .arg(mod_dll)
        .arg("-o")
        .arg(&partial)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console flashes over the title's window.
        command.creation_flags(0x0800_0000);
    }
    let out = command
        .output()
        .with_context(|| format!("starting VIper's patcher: {}", patcher.display()))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&partial);
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let why = if why.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { why };
        bail!("VIper's patcher did not link {} into {}: {why}", mod_dll.display(), exe.display());
    }
    std::fs::rename(&partial, copy).with_context(|| format!("putting the linked copy in place: {}", copy.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With nothing asked for, nothing is linked and no folder is touched.
    #[test]
    fn nothing_asked_nothing_linked() {
        if std::env::var_os("LARP_MOD").is_some() {
            return;
        }
        let none = link_into(|| panic!("the cache folder is asked for only when a mod is"), Path::new("game.exe"), b"MZ");
        assert!(none.unwrap().is_none());
    }
}
