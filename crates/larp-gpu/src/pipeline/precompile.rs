// SPDX-License-Identifier: GPL-3.0-or-later
//! Ported from cuddlyblanket/larp-frontier (originally larp-dilih 1.1).
//!
//! Compile recorded pipelines on the runtime's D3D12 device and use the
//! runtime's shader cache, adapter-scoped blob store and warm manifest.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{blobs, created, make::Pending, manifest};

pub struct Done {
    pub pipelines: usize,
    pub compiled: u64,
    pub cached: u64,
    pub unavailable: u64,
    pub missing_shaders: u64,
    pub seconds: f64,
}

/// Translate containers through the same cache and stripped-shader path as
/// the runtime. Call after the host device has been initialized by `run`.
pub fn translate(containers: Vec<Vec<u8>>, jobs: usize) -> usize {
    let translated = AtomicUsize::new(0);
    parallel(containers, jobs, |container| {
        if super::host_code(&container, false, false).is_ok() {
            translated.fetch_add(1, Relaxed);
        }
    });
    translated.into_inner()
}

/// Make compute pipelines first, followed by graphics seen in earlier
/// draws and then the rest. `first` can warm shaders from extra scan roots.
pub fn run(
    used_only: bool,
    if_needed: bool,
    jobs: usize,
    first: impl FnOnce(),
) -> Result<Done, String> {
    let began = Instant::now();
    crate::host::host().ok_or("precompile: no D3D12 host device")?;
    let dir = blobs::dir().ok_or("precompile: no pipeline cache configured")?;
    first();

    let drawn = created::drawn();
    let quads = created::quads();
    let mut queued = [Vec::new(), Vec::new(), Vec::new()];
    let read = created::read_listed(dir, |pending| {
        let pending = Arc::new(pending);
        if pending.graphics.is_some() && quads.contains(pending.key()) {
            let quad = Arc::new(Pending::quad_of(&pending));
            let used = drawn.contains(pending.key()) || drawn.contains(quad.key());
            if let Some(rank) = priority(false, used, used_only) {
                queued[rank].push(quad);
            }
        }
        if let Some(rank) = priority(pending.computes(), drawn.contains(pending.key()), used_only) {
            queued[rank].push(Arc::clone(&pending));
        }
        pending
    })
    .map_err(|error| {
        format!(
            "precompile: reading the pipeline catalog in {}: {error}",
            dir.display()
        )
    })?;

    let pipelines = queued.iter().map(Vec::len).sum::<usize>();
    let (mut compiled, mut cached) = (0, 0);
    if pipelines != 0 {
        let entries = blobs::entries_dir()
            .ok_or("precompile: disk pipeline blobs are disabled or lack a host identity")?;
        eprintln!(
            "precompile: {pipelines} pipelines, blobs in {}",
            entries.display()
        );
        manifest::load();
        let limit = super::make::writer_backlog_limit();
        let already_cached = AtomicUsize::new(0);
        let before = counts();
        for batch in queued {
            parallel(batch, jobs, |pending| {
                if if_needed
                    && manifest::mode() == manifest::Mode::On
                    && manifest::expected(pending.key()).is_some_and(|name| blobs::on_disk(&name))
                {
                    already_cached.fetch_add(1, Relaxed);
                    return;
                }
                // Cache entries are written by one thread. Bound the backlog
                // without dropping entries when many compilers finish together.
                while blobs::queued_bytes() > limit {
                    std::thread::sleep(Duration::from_millis(10));
                }
                pending.make();
            });
        }
        let checkpoint = blobs::checkpoint_acknowledged(Duration::from_secs(60));
        if !checkpoint.acknowledged
            || !checkpoint.saved
            || checkpoint.queued != 0
            || checkpoint.write_failed != 0
        {
            return Err(format!(
                "precompile: pipeline cache checkpoint incomplete: {checkpoint:?}"
            ));
        }
        let after = counts();
        compiled = after.0 - before.0;
        cached = after.1 - before.1 + already_cached.into_inner() as u64;
    }

    Ok(Done {
        pipelines,
        compiled,
        cached,
        unavailable: (pipelines as u64).saturating_sub(compiled + cached),
        missing_shaders: read.without_shader,
        seconds: began.elapsed().as_secs_f64(),
    })
}

fn priority(compute: bool, drawn: bool, used_only: bool) -> Option<usize> {
    match (compute, drawn, used_only) {
        (true, _, _) => Some(0),
        (false, true, _) => Some(1),
        (false, false, false) => Some(2),
        (false, false, true) => None,
    }
}

fn counts() -> (u64, u64) {
    (
        blobs::MADE.load(Relaxed),
        blobs::LOADED.load(Relaxed) + blobs::PASSED_OVER.load(Relaxed),
    )
}

fn parallel<T: Send>(items: Vec<T>, jobs: usize, work: impl Fn(T) + Sync) {
    if items.is_empty() {
        return;
    }
    let workers = jobs.min(items.len());
    let remaining = Mutex::new(items.into_iter());
    let worker = || {
        crate::host::background_thread();
        loop {
            let next = remaining.lock().unwrap().next();
            let Some(item) = next else { break };
            work(item);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            if let Err(error) = std::thread::Builder::new().spawn_scoped(scope, &worker) {
                tracing::warn!(%error, "precompile: continuing with fewer workers");
                break;
            }
        }
        worker();
    });
}

#[cfg(test)]
mod tests {
    use super::priority;

    #[test]
    fn used_only_keeps_compute_and_drawn_graphics() {
        for used_only in [false, true] {
            assert_eq!(priority(true, false, used_only), Some(0));
            assert_eq!(priority(false, true, used_only), Some(1));
        }
        assert_eq!(priority(false, false, false), Some(2));
        assert_eq!(priority(false, false, true), None);
    }
}
