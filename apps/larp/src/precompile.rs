// SPDX-License-Identifier: GPL-3.0-or-later
//! Ported from cuddlyblanket/larp-frontier (originally larp-dilih 1.1).
//!
//! Fill the caches used by the title without starting it. Use the same
//! `LARP_*` environment as the title so both use the same translations.

use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::path::PathBuf;

use anyhow::{Context, Result};
use larp_gpu::pipeline::precompile;
use larp_hle::modules::d3d12x::{shader_replace, use_shader_cache};

use crate::shader::{MAX_FILE, sources};

pub(crate) fn run(
    paths: Vec<PathBuf>,
    used_only: bool,
    if_needed: bool,
    jobs: Option<NonZeroUsize>,
) -> Result<()> {
    for root in &paths {
        std::fs::metadata(root).with_context(|| format!("opening scan root {}", root.display()))?;
    }
    let cfg = larp_core::Config::load()?;
    let settings = cfg
        .game_dir
        .as_deref()
        .map(|dir| crate::run::settings_path(&cfg, crate::run::title_from_dir(dir).id));
    let pipeline_dir = crate::run::pipelines_dir(&cfg, settings.as_deref())?;
    use_shader_cache(cfg.cache_subdir("shaders")?, pipeline_dir);
    shader_replace::open().map_err(anyhow::Error::msg)?;
    let jobs = jobs.map_or_else(
        || std::thread::available_parallelism().map_or(4, NonZeroUsize::get),
        NonZeroUsize::get,
    );
    let done = precompile::run(used_only, if_needed, jobs, || {
        if !paths.is_empty() {
            let containers = containers(&paths);
            let total = containers.len();
            eprintln!(
                "precompile: {total} unique shader containers in {} scan roots",
                paths.len()
            );
            let translated = precompile::translate(containers, jobs);
            eprintln!(
                "precompile: {translated}/{total} shader containers translated or already cached"
            );
        }
    })
    .map_err(anyhow::Error::msg)?;

    if done.pipelines == 0 && done.missing_shaders == 0 {
        println!(
            "precompile: no matching pipelines in the catalog (recorded by earlier title runs)"
        );
    }
    println!(
        "precompile: {} pipelines in {:.1} s: {} compiled, {} already cached, {} unavailable, {} catalog recipes missing shaders",
        done.pipelines,
        done.seconds,
        done.compiled,
        done.cached,
        done.unavailable,
        done.missing_shaders
    );
    Ok(())
}

fn containers(paths: &[PathBuf]) -> Vec<Vec<u8>> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in paths {
        for entry in walkdir::WalkDir::new(root) {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    eprintln!("precompile: {error}");
                    continue;
                }
            };
            let path = entry.path();
            if !entry.file_type().is_file() || entry.metadata().map_or(0, |m| m.len()) > MAX_FILE {
                continue;
            }
            let data = match std::fs::read(path) {
                Ok(data) => data,
                Err(error) => {
                    eprintln!("precompile: reading {}: {error}", path.display());
                    continue;
                }
            };
            for source in sources(&data) {
                if let Some(bytes) = source.bytes()
                    && seen.insert(blake3::hash(&bytes))
                {
                    out.push(bytes.into_owned());
                }
            }
        }
    }
    out
}
