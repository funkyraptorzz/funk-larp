//! The warm manifest: for each title pipeline made in an earlier run of the
//! same build, the name of its blob on disk (`super::blobs::name`), so that a
//! start after the first passes over a pipeline made only for its blob
//! (`super::make`, `Pending::make`) without translating its shaders or
//! describing its host pipeline (`HostPipeline::new`) to learn that name.
//!
//! A blob's name is a hash of the host description, which follows from the
//! title pipeline's key only for one build of everything between them: the
//! pipeline and translator sources ([`source_digest`]) and the build's
//! configuration ([`build_config`]), the translation's settings
//! ([`translation_settings`]), the
//! shader replacements, the driver, the static samplers' places
//! (`super::samplers`), the host's D3D12 runtime and the environment's
//! switches. A name with this run's own sampler places is never kept
//! ([`note`]). A pipeline passed over by the manifest still has its blob
//! checked on disk (`super::blobs::on_disk`, which reads its header), so a
//! missing, deleted or truncated blob is described and made as before.
//!
//! Those inputs are split by scope. What every pipeline's description goes
//! through - the sources, the build, the translation's settings, the
//! screen-effect strips (matched by code, not by program, so any pipeline
//! may hold one), the driver, the samplers, the runtime, the environment,
//! and the replacements' folder and files that replace no one program - is
//! the file's shared identity ([`Parts`]); a file of another one is not
//! read, and the next save writes it anew. The shader replacements are
//! files named for the program they replace (`<hash>.<stage>.<ext>`,
//! `crate::shader_replace`), so each entry carries its own dependency
//! signature ([`Replacements::signature`]): its title shaders' hashes and
//! the digest of the replacement files of each. An entry whose signature
//! no longer holds - a replacement of one of its shaders added, changed or
//! removed - is dropped at the load and described as without a manifest;
//! every other entry is kept. Should the replacements' folder this module
//! walks not be the one `crate::shader_replace` read (its identity is
//! rebuilt and compared), the whole replacements' identity is shared again
//! ([`scope_replacements`]): never a narrower scope than is known to hold.
//!
//! The file, `warm-manifest-v2.bin` beside the blobs: [`MAGIC`], the shared
//! identity (32 bytes), then records: the title pipeline's key, its blob's
//! name (both 32 hex digits) and its dependency signature, 16 bytes each, the
//! count of its shaders (1 byte, 1 to [`MAX_SHADERS`]) and their hashes
//! (8 bytes each). A torn last record is ignored; of two records of one key
//! the later wins. It is written whole, to a temporary name renamed over it,
//! by whoever saves the list of creations (`super::blobs::save_created`),
//! when something changed; the first such save removes the v1 file.
//!
//! `LARP_WARM_MANIFEST` (read as `larp_core::switch::word_in` reads a word):
//! unset, empty, `1`, `on`, `true` or `yes` on; `0`, `off`, `false` or `no`
//! off; `verify` makes each pipeline the manifest would pass over anyway and
//! warns of an entry whose name differs. Any other value warns and is on. Off
//! with the blobs off (`LARP_PIPELINE_BLOBS=0`) or kept in process.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

const FILE: &str = "warm-manifest-v2.bin";
/// The format before entries carried their dependencies: never read, and
/// removed at the first save of this one.
const OLD_FILE: &str = "warm-manifest-v1.bin";
const MAGIC: &[u8; 8] = b"VICMAN02";
/// The first of the identity's parts: a change of the format or of what a
/// name follows from changes it.
const VERSION: &[u8] = b"warm-manifest-v2";
/// The first part of each entry's dependency signature.
const DEPS_VERSION: &[u8] = b"warm-manifest-deps-v1";
const IDENTITY: usize = 32;
const HEADER: usize = MAGIC.len() + IDENTITY;
/// A record's fixed part: key, name and dependency signature, then the
/// count of its shaders; their hashes follow, [`SHADER`] bytes each.
const RECORD: usize = 16 * 3 + 1;
const SHADER: usize = 8;
/// The most title shaders one pipeline is made of that an entry keeps; one
/// of more is not kept (a pipeline has two or three).
const MAX_SHADERS: usize = 8;

/// Variables of these names change nothing a blob's name follows from:
/// runtime knobs, logging, stall and crash diagnostics, the launchers'
/// input, controller and overlay knobs, and this switch itself.
const RUNTIME_ONLY: [&str; 151] = [
    "LARP_WINDOW_FENCE",
    "LARP_PRELOAD",
    "LARP_KEEP_GRAPHICS_PIPELINES",
    "LARP_KEEP_DRAWN_PIPELINES",
    "LARP_KEEP_WORLD_LOAD",
    "LARP_QUAD_PREWARM",
    "LARP_QUAD_VARIANT_WAIT",
    "LARP_BG_PREWARM",
    "LARP_BG_PREWARM_THREADS",
    // Pipeline compilation worker counts: how many threads compile pipelines
    // at the warm start and in-world, and the recovery mode. None reaches a
    // pipeline's description.
    "LARP_PIPELINE_WORKERS",
    "LARP_IN_WORLD_PIPELINE_WORKERS",
    "LARP_PIPELINE_RECOVERY",
    "LARP_HEAP_AHEAD",
    "LARP_SHED_DXIL",
    "LARP_CATALOG_MMAP",
    "LARP_TEXHEAP_FIT",
    "LARP_TIGHT_ALIGNMENT",
    "LARP_PATCH_INSERTQ",
    "LARP_OPT_FENCE_WAIT",
    "LARP_PIPELINE_WAIT_MS",
    "LARP_WAIT_PIPELINES",
    "LARP_PIPELINE_HOLD_PRIORITY",
    "LARP_THROTTLE_NV_COMPILER",
    // The host's compute queue type and the title's recording threads: they
    // change which queue and list type a title list is recorded into, and
    // how many threads record, never a pipeline's description (a compute
    // pipeline runs on direct and compute lists alike).
    "LARP_ASYNC_COMPUTE",
    "LARP_SUBRENDER_WORKERS",
    "LARP_ADAPTIVE_MIP_LIMITS",
    "LARP_DSTORAGE_PRIORITY",
    "LARP_PIPELINE_BLOBS_MEMORY_MB",
    "LARP_WORKER_STACK_MB",
    // Lock-free descriptor-index switch: membership and dirty-drain are
    // runtime data structures, never a pipeline's description.
    "LARP_OPT_BUFFER_INDEX",
    // The card memory reservation and kept-texture trim
    // (`crate::cardmem::reserve`): accounting with the system and a cache's
    // size, never a pipeline's description.
    "LARP_CARD_RESERVE",
    "LARP_CARD_TRIM",
    "LARP_LOG",
    "LARP_CARD_TIMES",
    "LARP_TRACY_FINE",
    "LARP_TRACY_WAIT",
    "LARP_WARM_MANIFEST",
    // Stall, stack-dump and watchdog switches: they change what a run
    // reports or whether the title's watchdog may end it (`crate::stall`,
    // `larp_loader`'s stacks and crash handler, the launcher), never a
    // pipeline's description.
    "LARP_STALL_S",
    "LARP_STACKS",
    "LARP_STACKS_AT_KILL",
    "LARP_TITLE_WATCHDOG",
    // The input mapping and button prompts, and the mouse and driving knobs
    // with them: the play launchers set different values of these between
    // them (mnk/pad, keys/xbox/playstation), and all of them are read in
    // `larp_hle`'s input module (`gameinput`) or in the host's window -
    // none reaches a pipeline's description or a translation's settings.
    // Leaving them in the identity threw the warm manifest away every time
    // a run switched launcher, and every drawn pipeline was described again.
    "LARP_CONTROLS",
    "LARP_PROMPTS",
    "LARP_MOUSE_CAMERA",
    "LARP_KEYBOARD_DRIVING",
    "LARP_VEHICLE_AUTO_CENTER",
    "LARP_INPUT_SCRIPT",
    // The performance overlay: drawn with its own pipeline
    // (`crate::overlay::perf`), made outside the blob cache.
    "LARP_PERF_OVERLAY",
    // Ray Reconstruction runtime switches (`crate::rr`, `crate::dlss`, `apps/larp`).
    "LARP_RR",
    "LARP_RAY_RECONSTRUCTION",
    "LARP_DLSS_KEEP_SR",
    "LARP_TITLE_DENOISERS",
    // Reflex 2 Frame Warp's DLL search path (`crate::framewarp`).
    "LARP_LATEWARP_PATH",
    // Startup scheduling, residency and presentation knobs: they choose how
    // much is compiled or kept and how frames are paced, never what a
    // pipeline's description is.
    "LARP_WARM",
    "LARP_PIPELINE_DROP_MS",
    "LARP_HOT_PIPELINES",
    "LARP_PIPELINE_BANNER",
    "LARP_HIDE_PIPELINE_BANNER",
    "LARP_FIRST_DRAW",
    "LARP_BULK_CORES",
    "LARP_CORES",
    "LARP_CORES_BG",
    "LARP_THREADS_AUTO",
    "LARP_FRAME_RATE",
    "LARP_DISPLAY_MODE",
    "LARP_VSYNC",
    "LARP_REFLEX_SLEEP",
    "LARP_PIPELINE_WAIT",
    // Crash handling and the audio path (`larp-hle`): a compiler crash guard
    // and the DSP/controller gains and lock, none of which reaches a
    // pipeline's description.
    "LARP_COMPILER_GUARD",
    "LARP_HAPTICS_GAIN_DB",
    "LARP_DSP_GAIN",
    "LARP_DSP_CONVOLVE",
    "LARP_AUDIO_LOCK",
    "LARP_CLEAR_POOLED_RT",
    // The streamed mips' GPU detile kill-switch (`crate::detile_gpu`): an
    // internal compute helper, never a title pipeline.
    "LARP_GPU_DETILE",
    // Opt-in weather/rain fixes, audio thread placement, async logger toggle,
    // and HDR display/HUD parameters (none reaches a pipeline description;
    // LARP_RENODX intentionally stays out because it selects shader replacements).
    "LARP_WEATHER_FIX",
    "LARP_RAIN_FIX",
    "LARP_AUDIO_CORES",
    "LARP_AUDIO_MMCSS",
    "LARP_SYNC_LOG",
    "LARP_HDR_PAPER_WHITE",
    "LARP_HDR_MAX_NITS",
    "LARP_HDR_REFRESH",
    // The radar's placement and scale (`crate::hud_layout`), applied at HUD composition.
    "LARP_HUD_PLACEMENT",
    "LARP_HUD_SCALE",
    "LARP_MENU_SCALE",
    "LARP_OVERLAY_OPACITY",
    // Frontier-ported runtime-only knobs (sampler LOD bias, D3D12 background
    // processing, tile/shadow/allocator/pacing/RT/water/hair/jobpool/letterbox/files):
    // none alters a pipeline description or shader translation.
    "LARP_TEXTURE_BIAS",
    "LARP_D3D12_BACKGROUND",
    "LARP_TILES_AFTER_COPIES",
    "LARP_SHADOW_WAIT",
    "LARP_ALLOCATOR_TRIM",
    "LARP_FRAME_PACING",
    "LARP_FRAME_PACING_FPS",
    "LARP_RT_COPY_DISJOINT",
    "LARP_WATER_CLEAR",
    "LARP_RT_ULTRA",
    "LARP_RT_EXPERIMENTAL",
    "LARP_RT_ULTRA_GI",
    "LARP_RT_Q3_PROBES",
    "LARP_HAIR_TILE_SHADOWS",
    "LARP_JOBPOOL_SCALE",
    "LARP_JOBPOOL_LOG",
    "LARP_NO_LETTERBOX",
    "LARP_FILES_BUFFERED",
    // The launcher strips screen effects and skips draw/dispatch passes at runtime.
    "LARP_NO_VIGNETTE",
    "LARP_NO_AIM_VIGNETTE",
    "LARP_NO_SCREEN_GRADIENT",
    "LARP_NO_SCREEN_OVERLAY",
    "LARP_NO_LENS_FLARE",
    "LARP_NO_DOF",
    "LARP_SKIP_PIPELINES",
    // v1.6.3 runtime-only performance & crispness knobs (More Better + Bogdy ports):
    // none alters a pipeline description or shader translation.
    "LARP_V2_BIND_DEDUP",
    "LARP_ALLOCATOR_POOL_OPT",
    "LARP_ALLOCATOR_AFFINE",
    "LARP_TABLE_MEMO",
    "LARP_RT_FAST_READ",
    "LARP_RT_LIVE_CACHE",
    "LARP_RT_LIVE_CHUNKED",
    "LARP_RT_TRANSIENT_POOL",
    "LARP_RT_PARALLEL_BLAS",
    "LARP_BARRIERS_SORTED_RT",
    "LARP_RT_LEAN_BARRIERS",
    "LARP_RT_OWN_COMPACTION",
    "LARP_DSTORAGE_SKIP_EMPTY_WAKE",
    "LARP_DSTORAGE_FAST_EMPTY_PROBE",
    "LARP_MIPS_READ_POOL",
    "LARP_SPILL_GUARD",
    "LARP_BUFOBJ_DIRTY_UPLOAD",
    "LARP_SWAPCHAIN_BUFFERS",
    // v1.7.0 Finisher Pack (Tequila draw memos/IA dedup + Bogdy AMD night barrier):
    "LARP_BUFFER_SEQ_ISOLATE",
    "LARP_IA_DEDUP",
    "LARP_AMD_NIGHT_BARRIER",
    "LARP_COMPILE_SOUND",
    // v1.7.0 Zero-Ceiling Overhaul (submit-ahead, WC off-lock, mip I/O, VRAM trim, VODKA v0.7.7 slabs/barriers/memo):
    "LARP_VRAM_TRIM",
    "LARP_SUBMIT_AHEAD",
    "LARP_SUBMIT_AHEAD_UNTHROTTLE",
    "LARP_SUBMIT_AHEAD_SEND_AS_PREPARED",
    "LARP_WCDEMAND_FAST",
    "LARP_DSTORAGE_LOW_IO_PRIO",
    "LARP_DSTORAGE_MIP_NORMAL_PRIO",
    "LARP_COPY_SLAB_REUSE",
    "LARP_COPY_SLAB_BUDGET",
    "LARP_SHADOW_SLABS",
    "LARP_COALESCE_MIXED_BARRIERS",
    "LARP_STAGED_MEMO",
    // v1.7.0 Wave 2 (disjoint upload prelude, CardClock, XMA/DSP AVX2 SIMD):
    "LARP_ASYNC_PRELUDE_SPLIT",
    "LARP_CARD_CLOCK",
    "LARP_XMA_SIMD",
    "LARP_DSP_SIMD",
    "LARP_PAD_VIEW_FIRST_PERSON",
];
/// Nor do those with these prefixes: logging and preload, the DualSense
/// controller's haptics, triggers, lightbar and touchpad (`gameinput`),
/// the overlay panels' look (`crate::overlay`), Ray Reconstruction
/// tuning (`crate::rr`) and Reflex 2 Frame Warp's tuning (`crate::framewarp`),
/// none of which reaches a pipeline's description.
const RUNTIME_ONLY_PREFIXES: [&str; 7] = ["LARP_PRELOAD_", "LARP_LOG_", "LARP_DS_", "LARP_PANEL_", "LARP_RR_", "LARP_FRAME_WARP", "LARP_NOFILTER_"];

/// `LARP_WARM_MANIFEST`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Verify,
}

/// The words `LARP_WARM_MANIFEST` takes.
const WORDS: [&str; 9] = ["0", "off", "false", "no", "1", "on", "true", "yes", "verify"];

/// `LARP_WARM_MANIFEST`'s mode: on unless an off word or `verify`; a value
/// that is none of [`WORDS`] warns (`larp_core::switch::word_in`) and is on.
fn parse_mode(value: Option<&OsStr>) -> Mode {
    match larp_core::switch::word_in("LARP_WARM_MANIFEST", value, &WORDS) {
        Some("0" | "off" | "false" | "no") => Mode::Off,
        Some("verify") => Mode::Verify,
        _ => Mode::On,
    }
}

/// What `Pending::make` does with a pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warm {
    /// Describes and makes it as without a manifest (`blobs::unless_on_disk`).
    Normal,
    /// Passes it over: its blob is on disk under the name the manifest has.
    Skip,
    /// Describes it as without a manifest and checks the name against it.
    Verify,
}

/// What `Pending::make` does with a pipeline made only for its blob
/// (`warming`), given whether the manifest has a name for it (`listed`) and
/// whether a blob of that name is on disk.
pub(crate) fn warm_decision(mode: Mode, warming: bool, listed: bool, on_disk: bool) -> Warm {
    if !warming || !listed || !on_disk {
        return Warm::Normal;
    }
    match mode {
        Mode::Off => Warm::Normal,
        Mode::On => Warm::Skip,
        Mode::Verify => Warm::Verify,
    }
}

/// Pipelines passed over by the manifest, and entries `verify` found wrong.
pub(crate) static SKIPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static MISMATCHED: AtomicU64 = AtomicU64::new(0);

/// A title pipeline's entry: its blob's name, and what that name was taken
/// under beyond the shared identity.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    name: [u8; 16],
    /// [`Replacements::signature`] of `shaders` when the name was taken.
    deps: [u8; 16],
    /// The title shaders' hashes, sorted, each once (`super::blobs::take_last_shaders`).
    shaders: Vec<[u8; 8]>,
}

type Entries = HashMap<[u8; 16], Entry>;

struct Loaded {
    mode: Mode,
    path: PathBuf,
    identity: [u8; IDENTITY],
    /// The replacements by the program they replace, as this run reads them.
    replacements: Replacements,
    state: Mutex<State>,
}

struct State {
    entries: Entries,
    /// Changed since the file was read or written.
    dirty: bool,
}

static MANIFEST: OnceLock<Loaded> = OnceLock::new();
/// One save at a time, in the order their contents were taken.
static FLUSHING: Mutex<()> = Mutex::new(());

fn state(loaded: &Loaded) -> std::sync::MutexGuard<'_, State> {
    loaded.state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reads the manifest of this build, if it is on (`make::listed`, before
/// the listed pipelines are queued; until then every pipeline is made as
/// without one). Hashes the runtime's modules and the replacements' files,
/// on the calling thread.
pub(crate) fn load() {
    if MANIFEST.get().is_some() {
        return;
    }
    let mode = parse_mode(std::env::var_os("LARP_WARM_MANIFEST").as_deref());
    if mode == Mode::Off {
        tracing::info!("pipeline warm manifest: off (LARP_WARM_MANIFEST)");
        return;
    }
    let Some(dir) = super::blobs::entries_dir() else {
        tracing::debug!("pipeline warm manifest: off, the pipelines' blobs are not kept on disk");
        return;
    };
    let began = std::time::Instant::now();
    let (identity, replacements, scoped) = identity_now(dir);
    let path = dir.join(FILE);
    let (entries, stale, found) = match std::fs::read(&path) {
        Ok(bytes) => match decode(&bytes, &identity, &replacements) {
            Some((entries, stale)) => (entries, stale, "this build's"),
            None => (Entries::new(), 0, "another build's, replaced at the next save"),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Entries::new(), 0, "none"),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "pipeline warm manifest: not read, written anew");
            (Entries::new(), 0, "unreadable")
        }
    };
    let count = entries.len();
    let state = State { entries, dirty: stale > 0 };
    let loaded = Loaded { mode, path, identity, replacements, state: Mutex::new(state) };
    if MANIFEST.set(loaded).is_err() {
        return;
    }
    let ms = began.elapsed().as_millis() as u64;
    let scope = if scoped { "by shader" } else { "shared" };
    if count > 0 || stale > 0 {
        tracing::info!(
            entries = count,
            stale,
            replacements = scope,
            ?mode,
            ms,
            "pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed; entries whose \
             shaders' replacements changed are described again"
        );
    } else {
        tracing::info!(file = found, replacements = scope, ?mode, ms, "pipeline warm manifest: no entries");
    }
}

/// The mode of a loaded manifest; [`Mode::Off`] without one.
pub(crate) fn mode() -> Mode {
    MANIFEST.get().map_or(Mode::Off, |loaded| loaded.mode)
}

/// Whether the manifest has entries changed since it was last written, so
/// [`super::blobs::save_soon`] schedules a save for a manifest-only update.
pub(crate) fn dirty() -> bool {
    MANIFEST.get().is_some_and(|loaded| state(loaded).dirty)
}

/// The blob's name the manifest has for the title pipeline with `key`.
pub(crate) fn expected(key: &str) -> Option<String> {
    let loaded = MANIFEST.get()?;
    let key = hex::<16>(key)?;
    let name = state(loaded).entries.get(&key)?.name;
    Some(to_hex(&name))
}

/// The title pipeline with `key` was made, loaded or passed over under the
/// blob's name `name` (`blobs::take_last_name`), from the title shaders
/// `blobs::take_last_shaders` names (taken here). A key or name that is not
/// 32 lower-case hex digits is not kept. A name that holds this run's own
/// static sampler places (`run_own`, `super::samplers::take_run_own`) is not
/// kept either, and drops the key's entry: a later run never reads that blob,
/// and would pass the pipeline over for an older one of another name. Nor is
/// one whose shaders are not known, which drops the entry too: its
/// dependencies could not be checked at the next load.
pub(crate) fn note(key: &str, name: Option<String>, run_own: bool) {
    let shaders = super::blobs::take_last_shaders();
    let Some(loaded) = MANIFEST.get() else { return };
    let mut state = state(loaded);
    if described_into(&mut state.entries, &loaded.replacements, key, name.as_deref(), shaders, run_own) {
        state.dirty = true;
    }
}

/// [`note`] in `entries`; whether that changed them.
fn described_into(
    entries: &mut Entries,
    replacements: &Replacements,
    key: &str,
    name: Option<&str>,
    shaders: Option<Vec<[u8; 8]>>,
    run_own: bool,
) -> bool {
    let drop = |entries: &mut Entries| hex::<16>(key).is_some_and(|key| entries.remove(&key).is_some());
    if run_own {
        return drop(entries);
    }
    let Some(name) = name else { return false };
    match shaders.filter(|s| !s.is_empty() && s.len() <= MAX_SHADERS) {
        Some(shaders) => note_into(entries, replacements, key, name, shaders),
        None => drop(entries),
    }
}

/// Puts `key`'s `name`, taken from `shaders`, in `entries`; whether that
/// changed them.
fn note_into(entries: &mut Entries, replacements: &Replacements, key: &str, name: &str, shaders: Vec<[u8; 8]>) -> bool {
    let (Some(key), Some(name)) = (hex::<16>(key), hex::<16>(name)) else { return false };
    let entry = Entry { name, deps: replacements.signature(&shaders), shaders };
    if entries.get(&key) == Some(&entry) {
        return false;
    }
    entries.insert(key, entry);
    true
}

/// Drops the entry of the title pipeline with `key`.
pub(crate) fn forget(key: &str) {
    let (Some(loaded), Some(key)) = (MANIFEST.get(), hex::<16>(key)) else { return };
    let mut state = state(loaded);
    if state.entries.remove(&key).is_some() {
        state.dirty = true;
    }
}

/// `verify`: whether the name the pipeline with `key` was described under
/// (`actual`) is the one the manifest has; a mismatch is counted and said.
pub(crate) fn verified(key: &str, expected: &str, actual: Option<&str>) -> bool {
    if actual == Some(expected) {
        return true;
    }
    let n = MISMATCHED.fetch_add(1, Ordering::Relaxed);
    if n < 16 {
        tracing::warn!(
            pipeline = key,
            expected,
            actual = actual.unwrap_or("none"),
            "pipeline warm manifest: an entry names another blob than the pipeline's (LARP_WARM_MANIFEST=verify), it is replaced"
        );
    }
    false
}

/// Writes the manifest if it changed (`blobs::save_created`): the number of
/// entries written, `None` without a manifest or a change. A failed write
/// is tried again at the next save.
pub(crate) fn flush() -> Option<io::Result<usize>> {
    let loaded = MANIFEST.get()?;
    let _one = FLUSHING.lock().unwrap_or_else(|e| e.into_inner());
    let entries: Vec<([u8; 16], Entry)> = {
        let mut state = state(loaded);
        if !state.dirty {
            return None;
        }
        state.dirty = false;
        state.entries.iter().map(|(k, v)| (*k, v.clone())).collect()
    };
    let count = entries.len();
    let bytes = encode(&loaded.identity, entries);
    match write_whole(&loaded.path, &bytes) {
        Ok(()) => {
            let _ = std::fs::remove_file(loaded.path.with_file_name(OLD_FILE));
            tracing::debug!(
                entries = count,
                skipped = SKIPPED.load(Ordering::Relaxed),
                mismatched = MISMATCHED.load(Ordering::Relaxed),
                "pipeline warm manifest: written"
            );
            Some(Ok(count))
        }
        Err(e) => {
            state(loaded).dirty = true;
            Some(Err(e))
        }
    }
}

/// The file's entries whose dependencies still hold under `replacements`,
/// and the count of those that do not, if it is a manifest of `identity`.
/// Reading stops at a record it cannot frame (torn, or a count of shaders
/// out of range): what came before it is kept.
fn decode(bytes: &[u8], identity: &[u8; IDENTITY], replacements: &Replacements) -> Option<(Entries, usize)> {
    if bytes.len() < HEADER || &bytes[..MAGIC.len()] != MAGIC || bytes[MAGIC.len()..HEADER] != identity[..] {
        return None;
    }
    let mut entries = Entries::new();
    let mut stale = 0;
    let mut at = HEADER;
    while let Some(fixed) = bytes.get(at..at + RECORD) {
        let count = usize::from(fixed[RECORD - 1]);
        let end = at + RECORD + count * SHADER;
        let Some(hashes) = bytes.get(at + RECORD..end).filter(|_| (1..=MAX_SHADERS).contains(&count)) else {
            break;
        };
        at = end;
        let field = |i: usize| -> [u8; 16] { fixed[i * 16..(i + 1) * 16].try_into().unwrap_or_default() };
        let (key, name, deps) = (field(0), field(1), field(2));
        let shaders: Vec<[u8; 8]> =
            hashes.chunks_exact(SHADER).map(|h| h.try_into().unwrap_or_default()).collect();
        // Of two records of one key the later wins, a stale one too.
        if replacements.signature(&shaders) == deps {
            entries.insert(key, Entry { name, deps, shaders });
        } else {
            entries.remove(&key);
            stale += 1;
        }
    }
    Some((entries, stale))
}

/// The file of `entries` (in sorted order, so that one content is one file).
/// An entry of no shader or of more than [`MAX_SHADERS`] is left out
/// ([`note`] keeps none).
fn encode(identity: &[u8; IDENTITY], mut entries: Vec<([u8; 16], Entry)>) -> Vec<u8> {
    entries.retain(|(_, e)| (1..=MAX_SHADERS).contains(&e.shaders.len()));
    entries.sort_unstable_by_key(|(key, _)| *key);
    let mut bytes = Vec::with_capacity(HEADER + entries.len() * (RECORD + 3 * SHADER));
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(identity);
    for (key, entry) in entries {
        bytes.extend_from_slice(&key);
        bytes.extend_from_slice(&entry.name);
        bytes.extend_from_slice(&entry.deps);
        bytes.push(entry.shaders.len() as u8);
        for shader in &entry.shaders {
            bytes.extend_from_slice(shader);
        }
    }
    bytes
}

/// Writes `bytes` to a temporary name beside `path`, renamed over it when
/// whole: the file under `path` is always a whole one.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_file_name(format!("{FILE}.{}.tmp", std::process::id()));
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_data()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// `2 * N` lower-case hex digits as `N` bytes; `None` for anything else.
pub(super) fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0u8; N];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks_exact(2)) {
        *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(bytes)
}

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

/// The variant folders `crate::shader_replace` reads beside the folder
/// itself (its `folder_identity`), in its order.
const REPLACEMENT_VARIANTS: [&str; 4] = ["", "heap-2097152", "nvidia-od", "nvidia-od/heap-2097152"];

/// The shader replacements' files by the program they replace: what an
/// entry's dependency signature is taken from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Replacements {
    /// For each program hash, a digest of every file named for it
    /// (`<hash>.*`), in every variant folder, by folder, name and bytes. A
    /// program with no file is not in it.
    by_shader: HashMap<[u8; 8], [u8; 32]>,
}

impl Replacements {
    /// The dependency signature of a pipeline of the title shaders `shaders`
    /// (sorted, each once): their hashes and, for each, the digest of its
    /// replacement files or that it has none. A replacement added, changed
    /// or removed for one of them changes it; one for another program does
    /// not.
    fn signature(&self, shaders: &[[u8; 8]]) -> [u8; 16] {
        let mut hash = blake3::Hasher::new();
        hash.update(DEPS_VERSION);
        hash.update(&(shaders.len() as u64).to_le_bytes());
        for shader in shaders {
            hash.update(shader);
            match self.by_shader.get(shader) {
                Some(files) => hash.update(&[1]).update(files),
                None => hash.update(&[0]),
            };
        }
        hash.finalize().as_bytes()[..16].try_into().unwrap_or_default()
    }
}

/// One walk of a replacements' folder ([`walk_replacements`]).
struct Walk {
    /// Its path, which variant folders it has, and the files named for no
    /// one program: what every pipeline shares.
    shared: [u8; 32],
    by_shader: HashMap<[u8; 8], [u8; 32]>,
    /// The folder's identity as `crate::shader_replace`'s `folder_identity`
    /// takes it, to tell that this is the folder it read, as it read it.
    folder: [u8; 32],
}

/// Walks the replacements' folder `dir` as `crate::shader_replace` does for
/// its identity (the same folders, names and bytes, in the same order) and
/// splits what it finds by the program a file is named for.
fn walk_replacements(dir: &Path) -> Walk {
    fn part(hash: &mut blake3::Hasher, bytes: &[u8]) {
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    let mut folder = blake3::Hasher::new();
    let mut shared = blake3::Hasher::new();
    let mut by_shader: HashMap<[u8; 8], blake3::Hasher> = HashMap::new();
    let path = dir.as_os_str().as_encoded_bytes();
    part(&mut folder, path);
    part(&mut shared, path);
    for sub in REPLACEMENT_VARIANTS {
        let at = if sub.is_empty() { dir.to_path_buf() } else { dir.join(sub) };
        let Ok(entries) = std::fs::read_dir(&at) else {
            let none = format!("{sub}: none");
            part(&mut folder, none.as_bytes());
            part(&mut shared, none.as_bytes());
            continue;
        };
        let mut names: Vec<_> = entries.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name()).collect();
        names.sort();
        part(&mut folder, format!("{sub}: {}", names.len()).as_bytes());
        part(&mut shared, format!("{sub}: read").as_bytes());
        for name in names {
            let bytes = std::fs::read(at.join(&name))
                .unwrap_or_else(|e| format!("unreadable: {:?}", e.kind()).into_bytes());
            part(&mut folder, name.as_encoded_bytes());
            part(&mut folder, &bytes);
            // `<16 lower-case hex digits>.`: the program it replaces.
            let program = name
                .to_str()
                .filter(|n| n.as_bytes().get(16) == Some(&b'.'))
                .and_then(|n| n.get(..16))
                .and_then(hex::<8>);
            let into = match program {
                Some(program) => by_shader.entry(program).or_default(),
                None => &mut shared,
            };
            part(into, sub.as_bytes());
            part(into, name.as_encoded_bytes());
            part(into, &bytes);
        }
    }
    Walk {
        shared: *shared.finalize().as_bytes(),
        by_shader: by_shader.into_iter().map(|(k, h)| (k, *h.finalize().as_bytes())).collect(),
        folder: *folder.finalize().as_bytes(),
    }
}

/// `crate::shader_replace::identity` for a folder it read whose
/// `folder_identity` is `folder`, the replacements not switched off.
fn read_identity(folder: &[u8; 32]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&[0]);
    hash.update(b"read");
    hash.update(folder);
    *hash.finalize().as_bytes()
}

/// The replacements' part of the shared identity, the replacements by
/// program, and whether they are scoped by program: only if `walk` is of
/// the very folder `crate::shader_replace` read (`whole` is its identity).
/// Else - switched off, not read, another folder, or one changed since -
/// `whole` is shared and no entry has a replacement of its own.
fn scope_replacements(whole: [u8; 32], walk: Option<Walk>) -> ([u8; 32], Replacements, bool) {
    let mut hash = blake3::Hasher::new();
    match walk.filter(|walk| read_identity(&walk.folder) == whole) {
        Some(walk) => {
            hash.update(b"by shader");
            hash.update(&walk.shared);
            (*hash.finalize().as_bytes(), Replacements { by_shader: walk.by_shader }, true)
        }
        None => {
            hash.update(b"shared");
            hash.update(&whole);
            (*hash.finalize().as_bytes(), Replacements::default(), false)
        }
    }
}

/// The replacements' folder as `crate::shader_replace` looks for it:
/// `LARP_SHADER_REPLACE` trimmed (`None` if switched off), else the first
/// that is a folder of `shader-replace` beside the executable, in the build
/// tree's `target`, and two levels up. Should this differ from its own,
/// [`scope_replacements`] sees the identities differ.
fn replacement_folder() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("LARP_SHADER_REPLACE") {
        match value.to_str() {
            Some(text) if ["0", "off", "none"].iter().any(|off| text.trim().eq_ignore_ascii_case(off)) => return None,
            Some(text) if !text.trim().is_empty() => return Some(PathBuf::from(text.trim())),
            Some(_) => {}
            None => return Some(PathBuf::from(value)),
        }
    }
    let exe = std::env::current_exe().ok()?;
    let at = exe.parent().unwrap_or(Path::new("."));
    let up = at.parent().filter(|d| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("target")));
    [Some(at), up, at.parent().and_then(Path::parent)]
        .into_iter()
        .flatten()
        .map(|d| d.join("shader-replace"))
        .find(|d| d.is_dir())
}

/// This run's replacements ([`scope_replacements`]).
fn replacements_now() -> ([u8; 32], Replacements, bool) {
    let whole = crate::shader_replace::identity();
    scope_replacements(whole, replacement_folder().map(|dir| walk_replacements(&dir)))
}

/// What a blob's name follows from, beyond the title pipeline's key.
#[derive(Clone)]
struct Parts {
    /// The blobs' folder (adapter, driver and PIX mode, or vkd3d-proton's host).
    dir: Vec<u8>,
    /// The pipeline and translator sources' fingerprint, computed in `build.rs`
    /// (`LARP_PIPELINE_SOURCES`): a change of the `larp-gpu` or `larp-shader`
    /// sources, the `rustc` version or `Cargo.lock` changes it, a change of
    /// the launcher, audio, input or HLE code does not.
    sources: [u8; 32],
    /// The build's configuration (`LARP_BUILD_CONFIG`, from `build.rs`): the
    /// active features, target and target features, profile, opt-level and a
    /// digest of the `rustc` flags. The same sources built another way can
    /// lay pipelines out otherwise.
    build_config: &'static str,
    /// The translation's settings ([`translation_settings`]); its sources
    /// are in [`Parts::sources`].
    translation: [u8; 32],
    /// The screen-effect strips active for this run (`crate::postfx::asked`).
    postfx: crate::postfx::Strips,
    diagnostics: bool,
    /// The shader replacements' shared part ([`scope_replacements`]): the
    /// folder and its files named for no one program, or, unless the folder
    /// is known to be the one read, `crate::shader_replace::identity` whole.
    /// The files of each program are in the entries' signatures.
    replacements: [u8; 32],
    /// The NVIDIA driver's version and whether the GPU is a Blackwell
    /// (they choose a replacement's variant).
    driver: Option<u32>,
    blackwell: bool,
    /// What the static samplers' places in a name are this run
    /// (`super::samplers::identity`): the list's, none, or this run's own.
    samplers: &'static [u8],
    /// The loaded D3D12 runtime's modules: path and the hash of its bytes.
    modules: [Vec<u8>; 2],
    /// The `LARP_` and `VKD3D_` variables that may change a description.
    env: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Parts {
    fn identity(&self) -> [u8; IDENTITY] {
        let mut hash = blake3::Hasher::new();
        let mut part = |bytes: &[u8]| {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        part(VERSION);
        part(&self.dir);
        part(&self.sources);
        part(self.build_config.as_bytes());
        part(&self.translation);
        let postfx = self.postfx;
        part(&[postfx.vignette, postfx.overlay, postfx.gradient, postfx.dof, postfx.heat_haze].map(u8::from));
        part(&[u8::from(self.diagnostics)]);
        part(&self.replacements);
        let mut driver = vec![u8::from(self.driver.is_some())];
        driver.extend_from_slice(&self.driver.unwrap_or(0).to_le_bytes());
        driver.push(u8::from(self.blackwell));
        part(&driver);
        part(self.samplers);
        for module in &self.modules {
            part(module);
        }
        part(&(self.env.len() as u64).to_le_bytes());
        for (key, value) in &self.env {
            part(key);
            part(value);
        }
        *hash.finalize().as_bytes()
    }
}

/// This run's shared identity, its replacements by program, and whether
/// they are scoped by program ([`scope_replacements`]).
fn identity_now(dir: &Path) -> ([u8; IDENTITY], Replacements, bool) {
    let host = crate::host::host();
    let (replacements, by_shader, scoped) = replacements_now();
    let parts = Parts {
        dir: dir.as_os_str().as_encoded_bytes().to_vec(),
        sources: source_digest(),
        build_config: env!("LARP_BUILD_CONFIG"),
        translation: translation_settings(),
        postfx: crate::postfx::asked(),
        diagnostics: cfg!(feature = "diagnostics"),
        replacements,
        driver: host.and_then(|h| h.nvidia_driver_version()),
        blackwell: host.is_some_and(|h| h.is_nvidia_blackwell()),
        // After the host is made: its device primes the samplers.
        samplers: super::samplers::identity(),
        modules: [module("d3d12.dll"), module("D3D12Core.dll")],
        env: blob_env(std::env::vars_os()),
    };
    (parts.identity(), by_shader, scoped)
}

/// The settings a translation runs with, as the shader cache's identity
/// takes them in: `build` in `crate::shader_cache` hashes the translator's
/// sources (`larp_shader::sources`), its own source,
/// the loop limit (`larp_shader::emit::loop_limit`), the view heap's null
/// slot (`view_heap_limit`) and the end of the title's slots there
/// (`view_title_limit`), whether the host runs waves of 32
/// (`host_uses_wave32`), whether the host is NVIDIA's (`host_nvidia`), every switch a translation reads
/// (`larp_shader::SWITCHES`) and the clean-up passes (`shader_opt`). This
/// hashes the same settings, by the same accessors, the switches by name
/// whatever their prefix, so none is left to [`blob_env`]; the sources are in
/// the build-time fingerprint ([`Parts::sources`]). Not `build`'s hash itself:
/// that file is left as it is. An input added to `build` is to be added here.
fn translation_settings() -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&larp_shader::emit::loop_limit().to_le_bytes());
    // The view heap's limits follow from the host's regions, known once
    // they are probed (as the shader cache's identity probes them).
    crate::descriptor::host::probe_view_limit();
    hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
    hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
    hash.update(&[u8::from(larp_shader::emit::host_uses_wave32())]);
    hash.update(&[u8::from(larp_shader::emit::host_nvidia())]);
    hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
    hash.update(&(larp_shader::SWITCHES.len() as u64).to_le_bytes());
    for name in larp_shader::SWITCHES {
        hash.update(&(name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        match std::env::var_os(name) {
            Some(value) => {
                let value = value.as_encoded_bytes();
                hash.update(&[1]);
                hash.update(&(value.len() as u64).to_le_bytes());
                hash.update(value);
            }
            None => {
                hash.update(&[0]);
            }
        }
    }
    *hash.finalize().as_bytes()
}

/// The pipeline and translator sources' fingerprint, computed in `build.rs`
/// (`LARP_PIPELINE_SOURCES`): 32 bytes of hex, read back into bytes.
fn source_digest() -> [u8; 32] {
    const HEX: &str = env!("LARP_PIPELINE_SOURCES");
    assert_eq!(HEX.len(), 64, "LARP_PIPELINE_SOURCES is not 32 bytes of hex");
    let nibble = |c: u8| match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        _ => 0,
    };
    let mut out = [0u8; 32];
    for (i, pair) in HEX.as_bytes().chunks_exact(2).enumerate() {
        out[i] = (nibble(pair[0]) << 4) | nibble(pair[1]);
    }
    out
}

/// The loaded module `name`: its path and the bytes of its file, or that it
/// is not loaded.
fn module(name: &str) -> Vec<u8> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    const ROOM: usize = 32_768;
    let mut out = name.as_bytes().to_vec();
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name; no reference is taken.
    let handle = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if handle.is_null() {
        out.extend_from_slice(b": not loaded");
        return out;
    }
    let mut path = vec![0u16; ROOM];
    // SAFETY: a module's handle and a buffer of the length given.
    let length = unsafe { GetModuleFileNameW(handle, path.as_mut_ptr(), ROOM as u32) } as usize;
    // The whole buffer: a path cut short.
    let Some(path) = path.get(..length).filter(|p| !p.is_empty() && p.len() < ROOM) else {
        out.extend_from_slice(b": no path");
        return out;
    };
    let path = PathBuf::from(OsString::from_wide(path));
    out.extend_from_slice(b": ");
    out.extend_from_slice(path.as_os_str().as_encoded_bytes());
    match module_bytes(&path) {
        Ok(identity) => {
            out.push(1);
            out.extend_from_slice(&identity);
        }
        Err(e) => {
            out.push(0);
            out.extend_from_slice(format!(" unreadable {:?}", e.kind()).as_bytes());
        }
    }
    out
}

/// The bytes of the file at `path`, hashed: a replaced module changes this
/// even when its size and modification time are put back.
fn module_bytes(path: &Path) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(&mut file)?;
    Ok(*hash.finalize().as_bytes())
}

/// Whether the variable `key` may change what a pipeline is described as.
fn affects_blobs(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    (key.starts_with("LARP_") || key.starts_with("VKD3D_"))
        && !RUNTIME_ONLY.contains(&key.as_str())
        && !RUNTIME_ONLY_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// Those of `vars` that [`affects_blobs`], sorted by name and value.
fn blob_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut env: Vec<_> = vars
        .filter(|(key, _)| affects_blobs(key))
        .map(|(key, value)| (key.as_encoded_bytes().to_vec(), value.as_encoded_bytes().to_vec()))
        .collect();
    env.sort();
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Parts {
        Parts {
            dir: b"C:/cache/pipelines/blobs-windows-v1-x".to_vec(),
            sources: [1; 32],
            build_config: "features=;target=x86_64-pc-windows-msvc;profile=release;opt-level=3;target-features=;rustflags=0",
            translation: [2; 32],
            postfx: crate::postfx::Strips::default(),
            diagnostics: false,
            replacements: [3; 32],
            driver: Some(61664),
            blackwell: false,
            samplers: b"title places",
            modules: [b"d3d12.dll: C:/w/d3d12.dll".to_vec(), b"D3D12Core.dll: not loaded".to_vec()],
            env: vec![(b"LARP_X".to_vec(), b"1".to_vec())],
        }
    }

    #[test]
    fn every_part_changes_the_identity() {
        type Flip = fn(&mut Parts);
        let flips: [(&str, Flip); 21] = [
            ("dir", |p| p.dir.push(b'2')),
            ("sources", |p| p.sources[31] ^= 1),
            ("build config", |p| {
                p.build_config = "features=diagnostics;target=x86_64-pc-windows-msvc;profile=release;opt-level=3;target-features=;rustflags=0"
            }),
            ("translation settings", |p| p.translation[0] ^= 1),
            ("depth of field left out", |p| p.postfx.dof = true),
            ("vignette left out", |p| p.postfx.vignette = true),
            ("overlay left out", |p| p.postfx.overlay = true),
            ("dark edges left out", |p| p.postfx.gradient = true),
            ("heat haze left out", |p| p.postfx.heat_haze = true),
            ("diagnostics", |p| p.diagnostics = true),
            ("replacements", |p| p.replacements[5] ^= 1),
            ("driver version", |p| p.driver = Some(61665)),
            ("driver unknown", |p| p.driver = None),
            ("blackwell", |p| p.blackwell = true),
            // The static samplers' places: a refused list, or no order kept.
            ("samplers refused", |p| p.samplers = b"this run's places"),
            ("samplers unordered", |p| p.samplers = b"unordered"),
            ("d3d12", |p| p.modules[0].push(b'!')),
            ("d3d12core", |p| p.modules[1] = b"D3D12Core.dll: C:/w/D3D12Core.dll".to_vec()),
            ("env value", |p| p.env[0].1 = b"2".to_vec()),
            ("env added", |p| p.env.push((b"VKD3D_CONFIG".to_vec(), b"fault".to_vec()))),
            // Length prefixes: moving a byte between parts is a change.
            ("env split", |p| p.env[0] = (b"LARP_X1".to_vec(), Vec::new())),
        ];
        let base = parts().identity();
        assert_eq!(base, parts().identity(), "deterministic");
        let mut seen = std::collections::HashSet::from([base]);
        for (name, flip) in flips {
            let mut p = parts();
            flip(&mut p);
            assert!(seen.insert(p.identity()), "{name} did not change the identity");
        }
    }

    #[test]
    fn the_environment_leaves_out_runtime_knobs() {
        let vars = [
            "LARP_PRELOAD", "LARP_PRELOAD_FLUSH_S", "LARP_KEEP_GRAPHICS_PIPELINES", "LARP_KEEP_DRAWN_PIPELINES",
            "LARP_KEEP_WORLD_LOAD", "LARP_QUAD_PREWARM", "LARP_QUAD_VARIANT_WAIT", "LARP_PIPELINE_BLOBS_MEMORY_MB",
            "LARP_PIPELINE_WAIT_MS", "LARP_PIPELINE_HOLD_PRIORITY", "LARP_WORKER_STACK_MB", "LARP_LOG",
            "LARP_LOG_FILE", "LARP_CARD_TIMES", "LARP_WARM_MANIFEST", "larp_log", "PATH", "LARPX",
            "LARP_SHADER_REPLACE", "VKD3D_CONFIG", "LARP_PRELOADX", "Larp_Pipeline_Blobs",
        ];
        let env = blob_env(vars.iter().rev().map(|k| (OsString::from(k), OsString::from("v"))));
        let names: Vec<&[u8]> = env.iter().map(|(k, _)| k.as_slice()).collect();
        assert_eq!(names, [&b"LARP_PRELOADX"[..], b"LARP_SHADER_REPLACE", b"Larp_Pipeline_Blobs", b"VKD3D_CONFIG"]);
    }

    #[test]
    fn changing_tracy_settings_reuses_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), entry(name(2)))]);
        for (key, value) in [("LARP_TRACY_FINE", "1"), ("LARP_TRACY_WAIT", "10")] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            let entries = read(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)).map(|e| e.name), Some(name(2)));
        }
    }

    /// The launchers' input mapping and button prompts, the mouse and
    /// driving knobs, the DualSense controller's knobs, the overlay's and the
    /// stall/watchdog switches are read outside any pipeline's description,
    /// so switching launcher (keyboard/mouse to a pad, keys to playstation
    /// prompts) or turning on the overlay keeps the warm manifest and its
    /// identity; a description input still changes it.
    #[test]
    fn launcher_input_overlay_and_diagnostic_knobs_keep_the_warm_manifest() {
        let base = parts();
        let identity = base.identity();
        let bytes = encode(&identity, vec![(name(1), entry(name(2)))]);
        for (key, value) in [
            ("LARP_CONTROLS", "mnk"),
            ("LARP_CONTROLS", "pad"),
            ("LARP_PROMPTS", "keys"),
            ("LARP_PROMPTS", "xbox"),
            ("LARP_PROMPTS", "playstation"),
            ("LARP_MOUSE_CAMERA", "direct"),
            ("LARP_KEYBOARD_DRIVING", "1"),
            ("LARP_VEHICLE_AUTO_CENTER", "0"),
            ("LARP_DS_HAPTICS", "1"),
            ("LARP_DS_TRIGGERS", "1"),
            ("LARP_DS_TRIGGER_STRENGTH", "high"),
            ("LARP_DS_TRIGGER_RUMBLE", "1"),
            ("LARP_DS_LIGHTBAR", "1"),
            ("LARP_DS_TOUCHPAD", "1"),
            ("LARP_PERF_OVERLAY", "mini"),
            ("LARP_PANEL_POSITION", "left"),
            ("LARP_MENU_SCALE", "1.5"),
            ("LARP_OVERLAY_OPACITY", "80"),
            ("LARP_PANEL_SCALE", "1.5"),
            ("LARP_PANEL_CORNER", "top-left"),
            ("LARP_PANEL_OPACITY", "80"),
            ("LARP_PANEL_COLOR", "blue"),
            ("LARP_PANEL_SMALL_DETAIL", "1"),
            ("LARP_PANEL_PICTURES", "C:/pictures"),
            ("LARP_STALL_S", "0"),
            ("LARP_STACKS", "1"),
            ("LARP_STACKS_AT_KILL", "1"),
            ("LARP_TITLE_WATCHDOG", "0"),
            ("LARP_RR", "1"),
            ("LARP_RAY_RECONSTRUCTION", "1"),
            ("LARP_RR_RAW", "1"),
            ("LARP_RR_RAW_TITLE", "beer"),
            ("LARP_RR_FRESH_FRAMES", "2"),
            ("LARP_RR_PREWARM_SR", "0"),
            ("LARP_DLSS_KEEP_SR", "0"),
            ("LARP_TITLE_DENOISERS", "0"),
            ("LARP_NO_VIGNETTE", "1"),
            ("LARP_NO_AIM_VIGNETTE", "1"),
            ("LARP_NO_SCREEN_GRADIENT", "1"),
            ("LARP_NO_SCREEN_OVERLAY", "1"),
            ("LARP_NO_LENS_FLARE", "1"),
            ("LARP_NO_DOF", "1"),
            ("LARP_HUD_PLACEMENT", "screen edges"),
            ("LARP_HUD_SCALE", "75%"),
            ("LARP_SKIP_PIPELINES", "456f02b52910aabc,03c01507703d7449"),
        ] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            assert_eq!(recording.identity(), identity, "{key}={value} changed the identity hash");
            let entries = read(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key}={value} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)).map(|e| e.name), Some(name(2)));
        }
        // A description input still changes the identity.
        let mut changed = base.clone();
        changed.env.extend(blob_env([(OsString::from("LARP_SHADER_REPLACE"), OsString::from("1"))].into_iter()));
        assert_ne!(changed.identity(), identity);
        assert!(read(&bytes, &changed.identity()).is_none());
        // No runtime-only prefix swallows a translator switch.
        for switch in larp_shader::SWITCHES {
            assert!(
                !RUNTIME_ONLY_PREFIXES.iter().any(|prefix| switch.starts_with(prefix)),
                "{switch} falls under a runtime-only prefix"
            );
        }
    }

    /// Startup scheduling, residency, presentation, audio and compiler-guard
    /// knobs change how much is compiled or kept and how frames are paced,
    /// never a pipeline's description: switching any of them keeps the warm
    /// manifest's identity.
    #[test]
    fn scheduling_presentation_audio_and_guard_knobs_keep_the_warm_manifest() {
        let base = parts();
        let identity = base.identity();
        let bytes = encode(&identity, vec![(name(1), entry(name(2)))]);
        for (key, value) in [
            ("LARP_WARM", "all"),
            ("LARP_WARM", "used"),
            ("LARP_PIPELINE_DROP_MS", "500"),
            ("LARP_WAIT_PIPELINES", "0"),
            ("LARP_HOT_PIPELINES", "0"),
            ("LARP_COMPILER_GUARD", "0"),
            ("LARP_PIPELINE_BANNER", "startup"),
            ("LARP_HIDE_PIPELINE_BANNER", "1"),
            ("LARP_FIRST_DRAW", "verify"),
            ("LARP_BULK_CORES", "fast"),
            ("LARP_CORES", "fast"),
            ("LARP_CORES_BG", "0"),
            ("LARP_THREADS_AUTO", "0"),
            ("LARP_HAPTICS_GAIN_DB", "3"),
            ("LARP_DSP_GAIN", "-3"),
            ("LARP_DSP_CONVOLVE", "0"),
            ("LARP_AUDIO_LOCK", "1"),
            ("LARP_FRAME_RATE", "30"),
            ("LARP_DISPLAY_MODE", "borderless"),
            ("LARP_VSYNC", "0"),
            ("LARP_REFLEX_SLEEP", "1"),
            ("LARP_PIPELINE_WAIT", "0"),
        ] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            assert_eq!(recording.identity(), identity, "{key}={value} changed the identity hash");
            let entries = read(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key}={value} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)).map(|e| e.name), Some(name(2)));
        }
    }

    #[test]
    fn a_module_is_identified_by_its_bytes() {
        // A replaced module with the same size and time must change this.
        let dir = std::env::temp_dir().join(format!("larp-module-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("module.dll");
        std::fs::write(&path, b"abcd").unwrap();
        let first = module_bytes(&path).unwrap();
        let before = std::fs::metadata(&path).unwrap();
        std::fs::write(&path, b"abce").unwrap();
        // The bytes change, the size and the time do not, so a path/size/mtime
        // identity would not see it.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        let second = module_bytes(&path).unwrap();
        assert_ne!(first, second);
        std::fs::write(&path, b"abcd").unwrap();
        assert_eq!(first, module_bytes(&path).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// No runtime knob, by name or prefix, leaves out of the identity a
    /// variable a blob's name follows from: the translator's switches, the
    /// shader replacements, or the blobs' own switch.
    #[test]
    fn worker_counts_preserve_the_warm_manifest() {
        // A warm start adds workers unless one of the first three asks for a
        // count. Asking must not itself make the next start a cold one.
        for name in [
            "LARP_PIPELINE_WORKERS", "LARP_PRELOAD_THREADS", "LARP_PRELOAD_CPU",
            "LARP_IN_WORLD_PIPELINE_WORKERS", "LARP_PIPELINE_RECOVERY",
        ] {
            assert!(!affects_blobs(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn runtime_knobs_never_name_a_description_input() {
        let inputs = larp_shader::SWITCHES.iter().copied().chain(["LARP_SHADER_REPLACE", "LARP_PIPELINE_BLOBS"]);
        for input in inputs {
            assert!(affects_blobs(OsStr::new(input)), "{input} is left out of the identity");
            assert!(!RUNTIME_ONLY.contains(&input), "{input} is listed as runtime-only");
        }
        for knob in RUNTIME_ONLY {
            assert!(!affects_blobs(OsStr::new(knob)), "{knob}");
        }
    }

    /// `LARP_ANISO_16` changes the decal `s0` static sampler, so it changes the
    /// serialized static sampler and the PSO blob identity: it must not be
    /// treated as a runtime-only knob that the warm manifest can ignore.
    #[test]
    fn aniso_16_is_not_runtime_only_and_changes_the_identity() {
        assert!(!RUNTIME_ONLY.contains(&"LARP_ANISO_16"), "LARP_ANISO_16 is listed as runtime-only");
        assert!(affects_blobs(OsStr::new("LARP_ANISO_16")), "LARP_ANISO_16 is left out of the identity");
    }

    fn name(n: u8) -> [u8; 16] {
        [n; 16]
    }

    fn shader(n: u8) -> [u8; 8] {
        [n; 8]
    }

    /// An entry named `name` of one shader with no replacement.
    fn entry(name: [u8; 16]) -> Entry {
        entry_of(name, &[shader(0xee)], &Replacements::default())
    }

    fn entry_of(name: [u8; 16], shaders: &[[u8; 8]], replacements: &Replacements) -> Entry {
        Entry { name, deps: replacements.signature(shaders), shaders: shaders.to_vec() }
    }

    /// The entries of a file of `identity`, none of them with a replacement.
    fn read(bytes: &[u8], identity: &[u8; IDENTITY]) -> Option<Entries> {
        decode(bytes, identity, &Replacements::default()).map(|(entries, stale)| {
            assert_eq!(stale, 0);
            entries
        })
    }

    #[test]
    fn the_file_round_trips_and_reads_safely() {
        let identity = [7u8; IDENTITY];
        let none = Replacements::default();
        let entries = vec![
            (name(1), entry(name(2))),
            (name(3), entry_of(name(4), &[shader(1), shader(2)], &none)),
            (name(5), entry_of(name(6), &[shader(1), shader(2), shader(3)], &none)),
        ];
        let bytes = encode(&identity, entries.clone());
        assert_eq!(bytes.len(), HEADER + 3 * RECORD + 6 * SHADER);
        let expected: Entries = entries.iter().cloned().collect();
        assert_eq!(read(&bytes, &identity), Some(expected.clone()));
        // Sorted: one content is one file.
        assert_eq!(bytes, encode(&identity, entries.iter().rev().cloned().collect()));

        // A torn last record is left out, the fixed part or its shaders cut.
        for cut in [RECORD - 1, RECORD, RECORD + SHADER - 1] {
            let mut torn = bytes.clone();
            torn.extend_from_slice(&encode(&identity, vec![(name(7), entry(name(8)))])[HEADER..][..cut]);
            assert_eq!(read(&torn, &identity), Some(expected.clone()), "cut at {cut}");
        }
        // A record of no shader or of too many is not framed: reading stops there.
        for count in [0u8, MAX_SHADERS as u8 + 1] {
            let mut odd = bytes.clone();
            odd.extend_from_slice(&[9; RECORD - 1]);
            odd.push(count);
            odd.extend_from_slice(&vec![9; usize::from(count) * SHADER]);
            odd.extend_from_slice(&encode(&identity, vec![(name(7), entry(name(8)))])[HEADER..]);
            assert_eq!(read(&odd, &identity), Some(expected.clone()), "{count} shaders");
        }
        // Nor is such an entry written.
        let many: Vec<[u8; 8]> = (0..=MAX_SHADERS as u8).map(shader).collect();
        let over = encode(&identity, vec![(name(7), entry_of(name(8), &many, &none))]);
        assert_eq!(over.len(), HEADER);

        // Another build's, another format's, or no manifest at all.
        assert_eq!(read(&bytes, &[8u8; IDENTITY]), None);
        let mut magic = bytes.clone();
        magic[0] ^= 1;
        assert_eq!(read(&magic, &identity), None);
        assert_eq!(read(&bytes[..HEADER - 1], &identity), None);
        assert_eq!(read(&bytes[..HEADER], &identity), Some(Entries::new()));
        // The v1 format, of the same identity, is another format.
        let mut v1 = b"VICMAN01".to_vec();
        v1.extend_from_slice(&identity);
        v1.extend_from_slice(&[name(1), name(2)].concat());
        assert_eq!(read(&v1, &identity), None);

        // Of two records of one key, the later wins.
        let mut twice = bytes.clone();
        twice.extend_from_slice(&encode(&identity, vec![(name(3), entry(name(9)))])[HEADER..]);
        assert_eq!(read(&twice, &identity).unwrap().get(&name(3)).map(|e| e.name), Some(name(9)));

        // Written whole and read back.
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-manifest-test-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        write_whole(&path, &bytes).unwrap();
        write_whole(&path, &twice).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), twice);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_32_hex_digit_keys_and_names_are_kept() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        let none = Replacements::default();
        let shaders = || vec![shader(1)];
        assert_eq!(hex::<16>(key).map(|b| to_hex(&b)).as_deref(), Some(key));
        assert_eq!(hex::<8>("0123456789abcdef"), Some([0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef]));
        let mut entries = Entries::new();
        assert!(note_into(&mut entries, &none, key, name, shaders()));
        assert!(!note_into(&mut entries, &none, key, name, shaders()), "the same entry is no change");
        assert!(note_into(&mut entries, &none, key, name, vec![shader(2)]), "other shaders are a change");
        for bad in [
            "",
            "abc",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef0123456789abcdé",
        ] {
            assert_eq!(hex::<16>(bad), None, "{bad:?}");
            assert!(!note_into(&mut entries, &none, bad, name, shaders()));
            assert!(!note_into(&mut entries, &none, key, bad, shaders()));
        }
        assert_eq!(entries.len(), 1);
        assert_eq!(entries.get(&hex::<16>(key).unwrap()).map(|e| to_hex(&e.name)).as_deref(), Some(name));
    }

    /// A name with this run's own static sampler places (`super::samplers`)
    /// is never kept: the next run would find this run's blob on disk under
    /// it and pass over a pipeline whose name by then is another. Nor is one
    /// whose shaders are not known: its dependencies could not be checked.
    #[test]
    fn a_name_of_this_runs_own_or_of_unknown_shaders_is_never_kept_and_drops_the_entry() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        let later = "00112233445566778899aabbccddeeff";
        let none = Replacements::default();
        let shaders = || Some(vec![shader(1), shader(2)]);
        let mut entries = Entries::new();
        let described = |entries: &mut Entries, key, name, shaders, own| {
            described_into(entries, &none, key, name, shaders, own)
        };
        assert!(!described(&mut entries, key, Some(name), shaders(), true), "nothing to drop");
        assert!(entries.is_empty());
        assert!(described(&mut entries, key, Some(name), shaders(), false));
        assert!(!described(&mut entries, key, None, shaders(), false), "no name leaves the entry");
        assert!(!described(&mut entries, key, None, None, false), "no name leaves the entry");
        assert_eq!(entries.get(&hex::<16>(key).unwrap()).map(|e| to_hex(&e.name)).as_deref(), Some(name));
        // Described again under this run's own name: the older entry goes.
        assert!(described(&mut entries, key, Some(later), shaders(), true));
        assert!(entries.is_empty());
        assert!(!described(&mut entries, key, None, shaders(), true));
        assert!(!described(&mut entries, "not a key", Some(name), shaders(), true));
        // Described from shaders not known, none or too many: not kept, and
        // the older entry goes.
        let many: Vec<[u8; 8]> = (0..=MAX_SHADERS as u8).map(shader).collect();
        for unknown in [None, Some(Vec::new()), Some(many)] {
            assert!(described(&mut entries, key, Some(name), shaders(), false));
            assert!(described(&mut entries, key, Some(later), unknown.clone(), false), "{unknown:?}");
            assert!(entries.is_empty());
            assert!(!described(&mut entries, key, Some(later), unknown, false), "nothing to drop");
        }
    }

    /// Replacements by program: `by` gives each program's files' digest.
    fn by(files: &[(u8, u8)]) -> Replacements {
        Replacements { by_shader: files.iter().map(|&(s, d)| (shader(s), [d; 32])).collect() }
    }

    /// Four pipelines: one of program 1 (a replacement), one of 2 (a
    /// replacement), one of 3 (none), and one of 1 and 3.
    fn four(replacements: &Replacements) -> Vec<([u8; 16], Entry)> {
        vec![
            (name(1), entry_of(name(11), &[shader(1)], replacements)),
            (name(2), entry_of(name(12), &[shader(2)], replacements)),
            (name(3), entry_of(name(13), &[shader(3)], replacements)),
            (name(4), entry_of(name(14), &[shader(1), shader(3)], replacements)),
        ]
    }

    /// The keys kept, and how many were stale, of `bytes` read under `now`.
    fn kept(bytes: &[u8], identity: &[u8; IDENTITY], now: &Replacements) -> (Vec<[u8; 16]>, usize) {
        let (entries, stale) = decode(bytes, identity, now).expect("the shared identity holds");
        let mut keys: Vec<_> = entries.keys().copied().collect();
        keys.sort();
        (keys, stale)
    }

    /// A replacement (a `.dxil`, `.views` or `.interface` rule of one program)
    /// added, changed or removed drops the entries of the pipelines made of
    /// that program, and only them; the shared identity is unchanged.
    #[test]
    fn a_replacement_rule_added_changed_or_removed_drops_only_its_pipelines() {
        let identity = [7u8; IDENTITY];
        let before = by(&[(1, 0xa1), (2, 0xa2)]);
        let bytes = encode(&identity, four(&before));
        assert_eq!(kept(&bytes, &identity, &before), (vec![name(1), name(2), name(3), name(4)], 0));
        // Program 1's replacement changed: its two pipelines go.
        assert_eq!(kept(&bytes, &identity, &by(&[(1, 0xb1), (2, 0xa2)])), (vec![name(2), name(3)], 2));
        // Program 2's removed: its one pipeline goes.
        assert_eq!(kept(&bytes, &identity, &by(&[(1, 0xa1)])), (vec![name(1), name(3), name(4)], 1));
        // One added for program 3: its two pipelines go.
        assert_eq!(
            kept(&bytes, &identity, &by(&[(1, 0xa1), (2, 0xa2), (3, 0xa3)])),
            (vec![name(1), name(2)], 2)
        );
        // One added for a program no pipeline has: every entry stays.
        assert_eq!(
            kept(&bytes, &identity, &by(&[(1, 0xa1), (2, 0xa2), (9, 0xa9)])),
            (vec![name(1), name(2), name(3), name(4)], 0)
        );
        // An entry's signature follows its shaders, not their order of listing.
        assert_eq!(before.signature(&[shader(1), shader(3)]), four(&before)[3].1.deps);
        assert_ne!(before.signature(&[shader(1)]), before.signature(&[shader(3)]));
        assert_ne!(by(&[]).signature(&[shader(1)]), before.signature(&[shader(1)]));
    }

    /// A runtime, driver, build or source change still changes the shared
    /// identity, and with it every entry goes, whatever the replacements.
    #[test]
    fn a_runtime_driver_or_source_change_still_drops_every_entry() {
        let base = parts();
        let replacements = by(&[(1, 0xa1)]);
        let bytes = encode(&base.identity(), four(&replacements));
        assert_eq!(kept(&bytes, &base.identity(), &replacements).0.len(), 4);
        type Flip = fn(&mut Parts);
        let flips: [(&str, Flip); 6] = [
            ("d3d12core", |p| p.modules[1].push(b'!')),
            ("driver", |p| p.driver = Some(61665)),
            ("sources", |p| p.sources[0] ^= 1),
            ("translation", |p| p.translation[0] ^= 1),
            ("replacements' shared part", |p| p.replacements[0] ^= 1),
            ("adapter's folder", |p| p.dir.push(b'2')),
        ];
        for (what, flip) in flips {
            let mut changed = base.clone();
            flip(&mut changed);
            assert!(decode(&bytes, &changed.identity(), &replacements).is_none(), "{what} kept the manifest");
        }
    }

    /// A scratch folder of replacements.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            static MADE: AtomicU64 = AtomicU64::new(0);
            let nonce = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
            let seq = MADE.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("larp-replace-test-{}-{nonce}-{seq}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        fn put(&self, name: &str, bytes: &[u8]) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const P1: &str = "0123456789abcdef";
    const P2: &str = "fedcba9876543210";

    /// The walk splits the folder's files by the program they are named for:
    /// one program's files change only its digest, a file named for no
    /// program or a variant folder changes the shared part, and every file
    /// changes the folder's identity.
    #[test]
    fn the_replacements_folder_is_split_by_program() {
        let folder = Folder::new();
        folder.put(&format!("{P1}.pixel.dxil"), b"p1 pixel");
        folder.put(&format!("{P1}.pixel.views"), b"heap");
        folder.put(&format!("{P2}.compute.dxil"), b"p2 compute");
        folder.put("README.md", b"read me");
        let (p1, p2) = (hex::<8>(P1).unwrap(), hex::<8>(P2).unwrap());
        let base = walk_replacements(&folder.0);
        assert_eq!(base.by_shader.len(), 2);
        let again = walk_replacements(&folder.0);
        assert_eq!((again.shared, &again.by_shader, again.folder), (base.shared, &base.by_shader, base.folder));

        // P2's code changed.
        folder.put(&format!("{P2}.compute.dxil"), b"p2 compute, fixed");
        let changed = walk_replacements(&folder.0);
        assert_eq!(changed.shared, base.shared);
        assert_eq!(changed.by_shader[&p1], base.by_shader[&p1]);
        assert_ne!(changed.by_shader[&p2], base.by_shader[&p2]);
        assert_ne!(changed.folder, base.folder);

        // A variant of P1 added in a variant folder: P1's alone, but the
        // folder appearing is shared.
        folder.put(&format!("nvidia-od/{P1}.pixel.dxil"), b"p1 -Od");
        let variant = walk_replacements(&folder.0);
        assert_ne!(variant.by_shader[&p1], changed.by_shader[&p1]);
        assert_eq!(variant.by_shader[&p2], changed.by_shader[&p2]);
        assert_ne!(variant.shared, changed.shared);
        folder.put(&format!("nvidia-od/{P2}.compute.dxil"), b"p2 -Od");
        let second = walk_replacements(&folder.0);
        assert_eq!(second.shared, variant.shared, "a file in a folder that was there is its program's");
        assert_eq!(second.by_shader[&p1], variant.by_shader[&p1]);

        // A file named for no program is shared.
        folder.put("README.md", b"read me again");
        let readme = walk_replacements(&folder.0);
        assert_ne!(readme.shared, second.shared);
        assert_eq!(readme.by_shader, second.by_shader);
        // Nor is an upper-case or short name a program's.
        folder.put("ABCDEF0123456789.pixel.dxil", b"x");
        folder.put("0123456789abcde.pixel.dxil", b"x");
        let odd = walk_replacements(&folder.0);
        assert_ne!(odd.shared, readme.shared);
        assert_eq!(odd.by_shader, readme.by_shader);
    }

    /// The replacements are scoped by program only for the folder
    /// `crate::shader_replace` read, as it read it; for any other (or none),
    /// its whole identity is shared and no entry has a replacement of its own.
    #[test]
    fn replacements_are_scoped_only_for_the_folder_that_was_read() {
        let folder = Folder::new();
        folder.put(&format!("{P1}.pixel.dxil"), b"p1 pixel");
        let walk = || walk_replacements(&folder.0);
        let read = read_identity(&walk().folder);

        let (shared, replacements, scoped) = scope_replacements(read, Some(walk()));
        assert!(scoped);
        assert_eq!(replacements.by_shader, walk().by_shader);
        // A change of one program's file keeps the shared part.
        folder.put(&format!("{P1}.pixel.dxil"), b"p1 pixel, fixed");
        let changed_read = read_identity(&walk().folder);
        let (changed, _, scoped) = scope_replacements(changed_read, Some(walk()));
        assert!(scoped);
        assert_eq!(changed, shared);

        // The folder changed since it was read, another one, or none: shared whole.
        for (whole, walked) in [(read, Some(walk())), ([3; 32], Some(walk())), (read, None)] {
            let (fallback, replacements, scoped) = scope_replacements(whole, walked);
            assert!(!scoped);
            assert_eq!(replacements, Replacements::default());
            assert_ne!(fallback, shared);
            assert_eq!(fallback, scope_replacements(whole, None).0, "only the whole identity counts");
        }
        assert_ne!(scope_replacements([3; 32], None).0, scope_replacements([4; 32], None).0);
    }

    /// This module's walk of the replacements' folder is the one
    /// `crate::shader_replace` takes its identity from: with the folder it
    /// opened, the replacements are scoped by program.
    #[test]
    fn the_walk_matches_the_folder_shader_replace_read() {
        let folder = Folder::new();
        folder.put(&format!("{P1}.pixel.dxil"), b"not a container: refused, still in the identity");
        folder.put("README.md", b"read me");
        folder.put(&format!("heap-2097152/{P2}.compute.dxil"), b"wide");
        // SAFETY: only this test sets the variable, and nothing reads it
        // concurrently but `crate::shader_replace`, opened here once.
        unsafe { std::env::set_var("LARP_SHADER_REPLACE", &folder.0) };
        let opened = crate::shader_replace::open();
        let (_, replacements, scoped) = replacements_now();
        unsafe { std::env::remove_var("LARP_SHADER_REPLACE") };
        assert_eq!(opened, Ok(()));
        assert!(scoped, "the walk differs from crate::shader_replace's folder identity");
        assert_eq!(replacements.by_shader.len(), 2);
    }

    #[test]
    fn the_decision_passes_over_only_a_listed_blob_only_pipeline_on_disk() {
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            for warming in [false, true] {
                for listed in [false, true] {
                    for on_disk in [false, true] {
                        let expected = match (mode, warming && listed && on_disk) {
                            (Mode::On, true) => Warm::Skip,
                            (Mode::Verify, true) => Warm::Verify,
                            _ => Warm::Normal,
                        };
                        assert_eq!(
                            warm_decision(mode, warming, listed, on_disk),
                            expected,
                            "{mode:?} warming={warming} listed={listed} on_disk={on_disk}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_switch_reads_off_verify_and_on() {
        let mode = |value: Option<&str>| parse_mode(value.map(OsStr::new));
        for off in ["0", "off", "OFF", " false ", "no", "No", "0\r"] {
            assert_eq!(mode(Some(off)), Mode::Off, "{off:?}");
        }
        assert_eq!(mode(Some("verify")), Mode::Verify);
        assert_eq!(mode(Some(" Verify")), Mode::Verify);
        for on in [None, Some("1"), Some(""), Some(" "), Some("on"), Some("TRUE"), Some("yes")] {
            assert_eq!(mode(on), Mode::On, "{on:?}");
        }
        // Not one of the words: warned of, and on.
        for bogus in ["2", "disabled", "verify-all", "\"0\""] {
            assert_eq!(mode(Some(bogus)), Mode::On, "{bogus:?}");
        }
    }

    #[test]
    fn source_digest_is_deterministic_and_non_zero() {
        let a = source_digest();
        let b = source_digest();
        assert_eq!(a, b, "the build-time fingerprint is a constant");
        assert_ne!(a, [0; 32]);
        assert_eq!(env!("LARP_PIPELINE_SOURCES").len(), 64);
    }

    #[test]
    fn build_config_names_every_input() {
        let own = env!("LARP_BUILD_CONFIG");
        for key in ["features=", ";target=", ";profile=", ";opt-level=", ";target-features=", ";rustflags="] {
            assert!(own.contains(key), "`LARP_BUILD_CONFIG` lacks {key}: {own}");
        }
        assert!(!own.contains(";target=;"), "`LARP_BUILD_CONFIG` has no target: {own}");
        assert_eq!(
            own.contains("diagnostics"),
            cfg!(feature = "diagnostics"),
            "`LARP_BUILD_CONFIG` features follow the build's: {own}"
        );
    }

    #[test]
    fn rustc_version_is_captured() {
        let ver = env!("LARP_RUSTC_VERSION");
        assert!(!ver.is_empty());
        assert_ne!(ver, "unknown");
    }

    /// The identity is a pure function of `Parts`; `sources` and `build_config`
    /// are build-time constants that do not read the running executable. Two
    /// builds whose pipeline and translator sources, settings and build
    /// configuration are unchanged - only launcher, audio, input or HLE code
    /// differs - share the identity, so an upgrade keeps the warm manifest.
    #[test]
    fn an_unrelated_executable_change_keeps_the_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), entry(name(2)))]);
        let rebuilt = parts();
        assert_eq!(rebuilt.identity(), base.identity(), "deterministic");
        let entries = read(&bytes, &rebuilt.identity())
            .expect("an unrelated executable change invalidated the warm manifest");
        assert_eq!(entries.get(&name(1)).map(|e| e.name), Some(name(2)));
    }

    /// A change to a pipeline input (the build-time source fingerprint or the
    /// build configuration) or to a translation setting (the settings digest or
    /// a translator switch) invalidates the manifest.
    #[test]
    fn a_pipeline_input_or_translation_setting_change_invalidates_the_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), entry(name(2)))]);
        // A pipeline or translator source changed: `build.rs` gave another digest.
        let mut sources = base.clone();
        sources.sources[0] ^= 1;
        assert!(read(&bytes, &sources.identity()).is_none());
        // The build configuration changed (features, target, profile or flags).
        let mut config = base.clone();
        config.build_config =
            "features=diagnostics;target=x86_64-pc-windows-msvc;profile=release;opt-level=3;target-features=;rustflags=0";
        assert!(read(&bytes, &config.identity()).is_none());
        // The translation's settings changed.
        let mut translation = base.clone();
        translation.translation[0] ^= 1;
        assert!(read(&bytes, &translation.identity()).is_none());
        // A translator switch changed (hashed into the translation settings).
        let mut switched = base.clone();
        switched
            .env
            .extend(blob_env([(OsString::from("LARP_SHADER_OPT"), OsString::from("0"))].into_iter()));
        assert!(read(&bytes, &switched.identity()).is_none());
    }
}
