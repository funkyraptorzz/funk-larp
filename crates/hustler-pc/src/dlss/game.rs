//! DLSS as the game meets it: the functions it calls for FidelityFX, and which of its two upscalers it takes.
//!
//! The wiring follows LMB 0.8.1 (`apps/larp` and `larp-gpu`, GPL-3.0-or-later; larp-more-better and those it credits).
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_game::settings::Target;
use windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList7;

use super::ffx::{self, Create, Dispatch};
use super::fsr::{self, Fsr};
use super::ngx::{Feature, Guides, Ngx, PRESET_M, Picture};
use crate::render::{self, Recorder, rr, sharpen};
use crate::streamline::{self, Scene};
use crate::wide;

const ERROR: u32 = 1;
/// The engine's upscalers: its own temporal one, and FidelityFX.
const OWN: u32 = 6;
const FIDELITY: u32 = 7;
/// Of the engine's caps: the card can do what FidelityFX wants.
const CAPABLE: u8 = 0x40;
/// "quality": the part of the output's width and height that is drawn if nothing is asked for.
const QUALITY: f64 = 2.0 / 3.0;
/// The engine lights its picture in squares of so many pixels.
const GRID: i32 = 16;

enum Backend {
    Ngx(Arc<Ngx>),
    Fsr(Arc<Fsr>),
}

static BACKEND: OnceLock<Backend> = OnceLock::new();
/// NGX core lazily initialized for Reflex 2 Frame Warp when DLSS is not the upscaler.
static LATEWARP_NGX: OnceLock<Option<Arc<Ngx>>> = OnceLock::new();
/// Temp directory for NGX data when lazily starting for Latewarp.
static NGX_DATA_DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
/// Why there is no DLSS/FSR, and why no Ray Reconstruction, in a run that was to have it.
static MISSING: [OnceLock<String>; 2] = [const { OnceLock::new() }; 2];

/// Returns the active NGX core (reusing DLSS's if running, or lazily initializing
/// it for `nvngx_latewarp.dll` when DLSS is off or FSR is active).
pub(crate) fn ngx_for_latewarp() -> Option<Arc<Ngx>> {
    if let Some(Backend::Ngx(ngx)) = BACKEND.get() {
        return Some(ngx.clone());
    }
    LATEWARP_NGX
        .get_or_init(|| {
            let device = render::device()?;
            let dir = crate::render::framewarp::latewarp_search_dir()?;
            let data = NGX_DATA_DIR.get().cloned().unwrap_or_else(std::env::temp_dir);
            match Ngx::start_for_latewarp(&device, Path::new(&dir), &data) {
                Ok(ngx) => Some(Arc::new(ngx)),
                Err(why) => {
                    tracing::warn!("frame warp (Reflex 2): NGX core unavailable: {why}");
                    None
                }
            }
        })
        .clone()
}

/// Whether DLSS or FSR answers in this run. It is so from the start or never.
pub(crate) fn ready() -> bool {
    BACKEND.get().is_some()
}

fn backend_name() -> &'static str {
    match BACKEND.get() {
        Some(Backend::Fsr(_)) => "FSR",
        _ => "DLSS",
    }
}

#[cfg(test)]
fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("dlss"))
}

/// The part that an `upscaler_mode` name asks for, by the names the settings have for it ("native" is DLAA); `None`: there is no such name.
#[cfg(test)]
fn scale(value: Option<&str>) -> Option<f64> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else { return Some(QUALITY) };
    let mode = larp_game::settings::SETTINGS.iter().find(|s| s.key == "upscaler_mode")?;
    // (The settings' numbers are cut short.)
    let choice = mode.choices.iter().find(|c| c.text.eq_ignore_ascii_case(value))?;
    Some(choice.value as f64)
}

/// The part of the output that is drawn. The engine asks for its sizes and for who makes the picture many times a frame, and all answers have to go
/// together: what the player asks for counts from the next time on that it makes its pictures anew ([`takes_sizes`]), which it is asked to do
/// ([`wants_other_sizes`]). (After Fidelity's `dlss.rs`, GPL-3.0-or-later.)
struct Part {
    /// (The bits of an f64.)
    asked: AtomicU64,
    /// The game's own upscaler is to make the picture.
    off: AtomicBool,
    /// The bits of an f64; nought: the engine has not asked yet.
    taken: AtomicU64,
}

static PART: Part = Part { asked: AtomicU64::new(QUALITY.to_bits()), off: AtomicBool::new(false), taken: AtomicU64::new(0) };

impl Part {
    /// No part of ours: the game's own upscaler.
    const NONE: f64 = -1.0;

    fn asked(&self) -> u64 {
        if self.off.load(Relaxed) { Self::NONE.to_bits() } else { self.asked.load(Relaxed) }
    }

    fn now(&self) -> f64 {
        let asked = self.asked();
        f64::from_bits(self.taken.compare_exchange(0, asked, Relaxed, Relaxed).map_or_else(|taken| taken, |_| asked))
    }

    /// What is asked for counts from here on: what counted before, if that is another.
    fn take(&self) -> Option<f64> {
        let asked = self.asked();
        Some(self.taken.swap(asked, Relaxed)).filter(|&was| was != asked && was != 0).map(f64::from_bits)
    }

    fn waits(&self) -> bool {
        let taken = self.taken.load(Relaxed);
        taken != 0 && taken != self.asked()
    }
}

fn scale_now() -> f64 {
    PART.now()
}

/// The player asks for another part to be drawn; none: the usual one.
pub(crate) fn draws(part: Option<f64>) {
    PART.asked.store(part.unwrap_or(QUALITY).to_bits(), Relaxed);
}

/// The player wants DLSS/FSR, or the game's own upscaler (`None`: as usual, which is DLSS with FSR fallback).
pub(crate) fn answers(upscaler: Option<f64>) {
    PART.off.store(upscaler.is_some_and(|v| v == 0.0), Relaxed);
}

/// DLSS or FSR makes the engine's pictures now: it is there, and the player wants it.
pub(crate) fn on() -> bool {
    ready() && scale_now() > 0.0
}

/// The engine draws in other sizes than the player asks for by now.
pub(crate) fn wants_other_sizes() -> bool {
    ready() && PART.waits()
}

/// The engine makes its pictures anew, and is about to ask for their sizes.
pub(crate) fn takes_sizes() {
    rr::reset_refusals("upscaler sizes changed");
    let Some(was) = PART.take().filter(|_| ready()) else { return };
    let name = backend_name();
    let said = |part: f64| if part > 0.0 { format!("{name}, of {part:.3} of the output's width and height") } else { "the game's own upscaler".to_owned() };
    tracing::info!("{name}: from here on the picture is made by {} (until now by {})", said(scale_now()), said(was));
}

/// Which of NVIDIA's models makes the picture: with the next one another, if the player asks for it.
static PRESET: AtomicU32 = AtomicU32::new(PRESET_M);

pub(crate) fn takes_model(preset: Option<f64>) {
    PRESET.store(preset.map_or(PRESET_M, |v| (v.round() as u32).clamp(1, 15)), Relaxed);
}

fn preset_now() -> u32 {
    PRESET.load(Relaxed)
}

fn preset_letter(preset: u32) -> char {
    char::from(b'A' + (preset.clamp(1, 15) as u8 - 1))
}

/// Starts DLSS (or FSR when `upscaler = fsr` or NGX is unavailable) unless `upscaler = off` in `settings.ini`
/// (or `LARP_UPSCALER=off`) says otherwise. If neither NGX nor FSR is available, the game keeps its own upscaler (TAAU),
/// and the log says why. Behind the card, and before the engine is changed.
pub(crate) fn start(program: &Path, data: &Path) {
    let _ = NGX_DATA_DIR.set(data.to_path_buf());
    let asked = crate::settings::wanted(Target::Upscaler);
    if asked == Some(0.0) {
        return;
    }
    let Some(device) = render::device() else {
        let why = "there is no device";
        tracing::warn!("Upscaler: not in this run, the game's own upscaler (TAA) stays: {why}");
        let _ = MISSING[0].set(format!("There is no DLSS or FSR in this run: {why}."));
        return;
    };
    let fsr_dir = program.join("fsr");
    if asked == Some(2.0) {
        match Fsr::start(&device, &fsr_dir) {
            Ok(fsr) => {
                let ver = fsr.version();
                let _ = BACKEND.set(Backend::Fsr(Arc::new(fsr)));
                tracing::info!(
                    "FSR: it is there (version {ver}); {:.3} of the output's width and height is drawn (1: native)",
                    scale_now()
                );
            }
            Err(why) => {
                tracing::warn!("FSR: not in this run, the game's own upscaler (TAA) stays: {why}");
                let _ = MISSING[0].set(format!("There is no FSR in this run: {why}."));
            }
        }
        return;
    }
    match Ngx::start(&device, &program.join("dlss"), data) {
        Ok(ngx) => {
            reconstruction(&ngx);
            let _ = BACKEND.set(Backend::Ngx(Arc::new(ngx)));
            tracing::info!(
                "DLSS: it is there; {:.3} of the output's width and height is drawn (1: DLAA), preset {}",
                scale_now(),
                preset_letter(preset_now())
            );
        }
        Err(ngx_why) => match Fsr::start(&device, &fsr_dir) {
            Ok(fsr) => {
                let ver = fsr.version();
                let _ = BACKEND.set(Backend::Fsr(Arc::new(fsr)));
                tracing::info!(
                    "DLSS: unavailable ({ngx_why}); falling back to FSR ({ver}); {:.3} of the output's width and height is drawn (1: native)",
                    scale_now()
                );
            }
            Err(fsr_why) => {
                // (Nobody asked for it: a card may not have it.)
                if asked.is_none() {
                    tracing::info!("DLSS: not in this run ({ngx_why}); FSR fallback unavailable ({fsr_why}); the game's own upscaler (TAA) stays");
                } else {
                    tracing::warn!("DLSS: not in this run ({ngx_why}); FSR fallback unavailable ({fsr_why}); the game's own upscaler (TAA) stays");
                }
                let _ = MISSING[0].set(format!("There is no DLSS ({ngx_why}) or FSR ({fsr_why}) in this run."));
            }
        },
    }
}

/// For the settings: why an option of the upscaler's does nothing in this run.
pub(crate) fn missing(of: Target) -> Option<&'static str> {
    let none = MISSING[0].get();
    let is_fsr = matches!(BACKEND.get(), Some(Backend::Fsr(_)));
    match of {
        Target::Upscaler | Target::UpscalerScale | Target::Sharpening => none.map(String::as_str),
        Target::DlssPreset if is_fsr => Some("FSR is active in this run; DLSS preset only applies to NVIDIA DLSS."),
        Target::DlssPreset => none.map(String::as_str),
        Target::RayReconstruction if is_fsr => Some("FSR is active in this run; Ray Reconstruction requires NVIDIA DLSS."),
        Target::RayReconstruction if rr::given_up() => Some("NVIDIA's library refused it too often: DLSS Super Resolution makes the pictures in this run."),
        Target::RayReconstruction => MISSING[1].get().or(none).map(String::as_str),
        _ => None,
    }
}

/// Gets Ray Reconstruction ready if `ray_reconstruction = on` (or `LARP_RR=on`) asks for it.
fn reconstruction(ngx: &Ngx) {
    if crate::settings::wanted(Target::RayReconstruction) != Some(1.0) {
        return;
    }
    let started = ngx.reconstruction().and_then(|()| render::device().ok_or_else(|| "there is no device".to_owned())).and_then(|device| rr::start(&device));
    if let Err(why) = started {
        tracing::warn!("Ray Reconstruction: not in this run, Super Resolution stays: {why}");
        let _ = MISSING[1].set(format!("There is none in this run: {why}."));
    }
}

/// Who made the last pictures, for the figures: one bit for each, the last one lowest, set if it was Ray Reconstruction.
struct Makers {
    row: u64,
    /// So many of the bits are pictures.
    known: u32,
    last: Option<Instant>,
    drawn: [u32; 2],
    preset: u32,
    fsr: Option<String>,
}

static MAKERS: Mutex<Makers> = Mutex::new(Makers { row: 0, known: 0, last: None, drawn: [0; 2], preset: 0, fsr: None });

impl Makers {
    fn add(&mut self, reconstructed: bool, drawn: [u32; 2], preset: u32, fsr: Option<String>, now: Instant) {
        self.row = self.row << 1 | u64::from(reconstructed);
        self.known = (self.known + 1).min(64);
        (self.last, self.drawn, self.preset, self.fsr) = (Some(now), drawn, preset, fsr);
    }

    fn say(&self, now: Instant) -> Option<[String; 2]> {
        // (No picture for a while: the engine makes them itself, or there are none.)
        self.last.filter(|&last| now.saturating_duration_since(last) < Duration::from_secs(1))?;
        let [width, height] = self.drawn;
        if let Some(ver) = &self.fsr {
            let by = if ver.is_empty() { "FSR".to_owned() } else { format!("FSR {ver}") };
            return Some([by, format!("{width} x {height}")]);
        }
        let row = self.row & (u64::MAX >> (64 - self.known.clamp(1, 64)));
        let by = match row.count_ones() {
            0 => format!("DLSS {}", preset_letter(self.preset)),
            n if n == self.known => "Ray Reconstruction".to_owned(),
            // Something was missing for it in the others.
            n => format!("{}% Ray Reconstruction", (100 * n / self.known).max(1)),
        };
        Some([by, format!("{width} x {height}")])
    }
}

/// What makes the pictures large now, and of what size they are drawn.
pub(crate) fn maker() -> Option<[String; 2]> {
    lock(&MAKERS).say(Instant::now())
}

/// Which upscaler the engine takes, of what it picked.
pub(crate) fn pick(picked: u32, caps: u8, ready: bool) -> u32 {
    let answer = match (picked, ready) {
        (OWN, true) if caps & CAPABLE != 0 => FIDELITY,
        // (Of the smaller console's there is only the console's program.)
        (FIDELITY, false) => OWN,
        (other, _) => other,
    };
    if ready {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!("DLSS: the engine picked upscaler {picked} (caps {caps:#x}) and gets {answer} (7: DLSS, 6: its own TAA)");
        }
    }
    answer
}

/// How large the engine draws for an output of this size; none: as it likes.
pub(crate) fn render_size(output: [i32; 2]) -> Option<[i32; 2]> {
    on().then(|| size(output, scale_now()))
}

/// ... with this part of the output, whatever is chosen now.
pub(crate) fn size(output: [i32; 2], scale: f64) -> [i32; 2] {
    // (Of a very wide output not every pixel can be drawn.)
    let scale = scale.min(wide::lit(output[0].max(0) as u32));
    // (Without scaling it is every line, also of an output that is no whole number of squares.)
    let grid = if scale == 1.0 { 1 } else { GRID };
    output.map(|side| (((f64::from(side) * scale / f64::from(grid)).round() as i32).min(side / grid)).max(1) * grid)
}

/// Ours in the place of a function of the FidelityFX library.
pub(crate) fn function(name: &str) -> Option<usize> {
    match name {
        "ffxCreateContext" => Some(create as *const () as usize),
        "ffxDestroyContext" => Some(destroy as *const () as usize),
        "ffxQuery" => Some(query as *const () as usize),
        "ffxDispatch" => Some(dispatch as *const () as usize),
        _ => None,
    }
}

/// What the engine has as its FidelityFX context.
struct Context {
    of: Create,
    feature: Mutex<Option<Feature>>,
    fsr_feature: Mutex<Option<fsr::Feature>>,
    /// The sizes and the preset NGX did not make it for, and at which call.
    refused: Mutex<Option<(Sizes, u32, u64)>>,
    /// The sizes FSR did not make it for, and at which call.
    fsr_refused: Mutex<Option<(Sizes, u64)>>,
    /// When the last picture was made; nothing: there was none, or it was not made.
    last: Mutex<Option<Instant>>,
    /// Ray Reconstruction beside it.
    reconstructs: Mutex<Reconstructs>,
    /// The engine's calls so far, those no picture came of too.
    calls: AtomicU64,
}

/// Sizes that are drawn and that come out.
type Sizes = [[u32; 2]; 2];

#[derive(Default)]
struct Reconstructs {
    feature: Option<Feature>,
    /// The sizes NGX did not make it for, and at which call.
    refused: Option<(Sizes, u64)>,
}

/// So many calls later it is tried again for the same sizes.
const TRIED_AGAIN: u64 = 120;
/// The same of the upscaler itself, without which there is no picture. (NGX refuses it when the card's memory is full. Each try takes long, and with one in
/// every frame the game stood still besides.)
const ASKED_AGAIN: u64 = 30;

impl Reconstructs {
    fn may_try(&self, sizes: Sizes, call: u64) -> bool {
        self.refused.is_none_or(|(of, at)| of != sizes || call - at >= TRIED_AGAIN)
    }
}

/// A picture that comes this long after the last one has nothing to do with it: a menu, a load or another program was between them, though the engine
/// asks for no new beginning and says that the frame took as long as any. (After Fidelity's `dlss.rs`, GPL-3.0-or-later; from LarpCity c8334936 and
/// Victory-Suspect 1.0.1.)
const PAUSE: Duration = Duration::from_secs(1);

/// Whether the picture that is made `now` goes on from the last one. (That is not known of this one before it is made: `last` is empty until then.)
fn follows(last: &mut Option<Instant>, now: Instant) -> bool {
    last.take().is_some_and(|last| now.saturating_duration_since(last) <= PAUSE)
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

#[expect(dead_code, reason = "held until the GPU finishes")]
enum Retired {
    Ngx(Feature),
    Fsr(fsr::Feature),
}

/// Features nobody wants any more, until the card is through with what was begun before that.
static LEFT: Mutex<Vec<(Instant, Retired)>> = Mutex::new(Vec::new());

fn leave(feature: Option<Retired>) {
    let gone: Vec<_> = {
        let mut left = lock(&LEFT);
        left.extend(feature.map(|f| (Instant::now(), f)));
        left.extract_if(.., |(when, _)| render::through(*when)).collect()
    };
    drop(gone);
}

/// A frame of the engine's ended. (Whoever turns DLSS off makes no more pictures with it, and what it had of the card's memory goes all the same.)
pub(crate) fn frame() {
    if !lock(&LEFT).is_empty() {
        leave(None);
    }
    if !on() {
        render::sharpen::rests();
    }
    if !on() || !rr::on() {
        rr::rests();
    }
}

/// The least and the greatest place within a pixel that pictures were drawn at, across and down. DLSS makes its detail of their being different.
struct Places([f32; 4]);
static PLACES: Mutex<Places> = Mutex::new(Places::NONE);

impl Places {
    const NONE: Places = Places([f32::MAX, f32::MIN, f32::MAX, f32::MIN]);

    fn add(&mut self, [x, y]: [f32; 2]) {
        let [a, b, c, d] = self.0;
        self.0 = [a.min(x), b.max(x), c.min(y), d.max(y)];
    }

    /// Whether they go through a good part of a pixel both ways.
    fn wander(&self) -> bool {
        let [a, b, c, d] = self.0;
        b - a > 0.5 && d - c > 0.5
    }
}

/// Says a thing the first time only.
fn once(said: &AtomicBool, why: impl FnOnce() -> String) {
    if !said.swap(true, Relaxed) {
        tracing::warn!("DLSS: {}", why());
    }
}

extern "system" fn create(to: *mut *mut c_void, desc: *const u8, _memory: *const c_void) -> u32 {
    if to.is_null() {
        return ffx::PARAMETER;
    }
    // SAFETY: the engine's call: a description of FidelityFX's, and the place for its context.
    match unsafe { Create::read(desc) } {
        Ok(of) => {
            tracing::info!("{}: the game makes its upscaler: {of:?}", backend_name());
            rr::anew("the engine makes its upscaler");
            let context = Box::new(Context {
                of,
                feature: Mutex::default(),
                fsr_feature: Mutex::default(),
                refused: Mutex::default(),
                fsr_refused: Mutex::default(),
                last: Mutex::default(),
                reconstructs: Mutex::default(),
                calls: AtomicU64::new(0),
            });
            // SAFETY: as above.
            unsafe { to.write(Box::into_raw(context).cast()) };
            ffx::OK
        }
        Err(code) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            once(&SAID, || format!("an upscaler of a kind that is not known here ({code})"));
            code
        }
    }
}

extern "system" fn destroy(at: *mut *mut c_void, _memory: *const c_void) -> u32 {
    // SAFETY: the engine's place for its context, with what `create` put there.
    let context = if at.is_null() { std::ptr::null_mut() } else { unsafe { at.replace(std::ptr::null_mut()) } };
    if context.is_null() {
        return ffx::PARAMETER;
    }
    // SAFETY: as above; the engine is done with it.
    let context = unsafe { Box::from_raw(context.cast::<Context>()) };
    rr::anew("the engine gives its upscaler up");
    leave(context.feature.into_inner().unwrap_or_else(PoisonError::into_inner).map(Retired::Ngx));
    leave(context.fsr_feature.into_inner().unwrap_or_else(PoisonError::into_inner).map(Retired::Fsr));
    leave(context.reconstructs.into_inner().unwrap_or_else(PoisonError::into_inner).feature.map(Retired::Ngx));
    ffx::OK
}

extern "system" fn query(_at: *mut *mut c_void, desc: *mut u8) -> u32 {
    // SAFETY: the engine's call: a description with places for the answers.
    let code = unsafe { ffx::answer(desc) };
    if code != ffx::OK {
        static SAID: AtomicBool = AtomicBool::new(false);
        once(&SAID, || format!("a question that is not answered ({code})"));
    }
    code
}

extern "system" fn dispatch(at: *mut *mut c_void, desc: *const u8) -> u32 {
    static MADE: AtomicU64 = AtomicU64::new(0);
    static FAILED: AtomicU64 = AtomicU64::new(0);
    // SAFETY: the engine's place for its context, with what `create` put there; it lives until `destroy`.
    let context = unsafe { at.as_ref().and_then(|c| c.cast::<Context>().as_ref()) };
    let Some(context) = context else { return ffx::PARAMETER };
    // SAFETY: the engine's call.
    let of = match unsafe { Dispatch::read(desc) } {
        Ok(of) => of,
        Err(code) => return code,
    };
    let now = Instant::now();
    let goes_on = follows(&mut lock(&context.last), now);
    let mut done: Result<bool, String> = Err("it stopped in the middle".to_owned());
    if !render::for_list(of.list, |r| done = picture(r, context, &of, goes_on)) {
        done = Err(format!("the list {:#x} is of no context that is known", of.list));
    }
    if done.is_ok() {
        *lock(&context.last) = Some(now);
    }
    leave(None);
    match done {
        Ok(reconstructed) => {
            let fsr_ver = match BACKEND.get() {
                Some(Backend::Fsr(fsr)) => Some(fsr.version()),
                _ => None,
            };
            lock(&MAKERS).add(reconstructed, of.render, preset_now(), fsr_ver, now);
            let n = MADE.fetch_add(1, Relaxed) + 1;
            let mut places = lock(&PLACES);
            places.add(of.jitter);
            if n == 1 || n == 200 || n.is_multiple_of(3000) {
                let well = if n == 1 { "only one yet" } else if places.wander() { "they wander as they should" } else { "THEY HARDLY WANDER" };
                tracing::info!("{}: {n} pictures made, {} failed; places within a pixel {:?}: {well}", backend_name(), FAILED.load(Relaxed), places.0);
                *places = Places::NONE;
            }
            ffx::OK
        }
        Err(why) => {
            FAILED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            once(&SAID, || format!("a picture is missing: {why}. What the game said: {of:?}"));
            ERROR
        }
    }
}

/// Records one picture into the engine's context: whether Ray Reconstruction makes it. `goes_on`: from the last one ([`follows`]).
fn picture(r: &mut Recorder, context: &Context, of: &Dispatch, goes_on: bool) -> Result<bool, String> {
    let backend = BACKEND.get().ok_or("it was never started")?;
    let output = if of.upscale.contains(&0) { context.of.most_output } else { of.upscale };
    let call = context.calls.fetch_add(1, Relaxed) + 1;
    let begins = of.reset || !goes_on;
    r.end();
    // SAFETY: the engine's call, on the thread that has the context.
    unsafe { r.barriers() };
    let renderer = r.renderer();
    let texture = |object: usize, written: bool, what: &str| renderer.texture(object, written).ok_or_else(|| format!("no texture for the {what} ({object:#x})"));
    let colour = texture(of.colour, false, "colour")?;
    let depth = texture(of.depth, false, "depth")?;
    let motion = texture(of.motion, false, "motion")?;
    let exposure = (of.exposure != 0).then(|| texture(of.exposure, false, "exposure")).transpose()?;
    let to = texture(of.output, true, "output")?;
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        let formats = [&colour, &depth, &motion, &to].map(|t| t.format);
        tracing::info!("{}: the first picture: {of:?}; formats of colour, depth, motion and output: {formats:?}, exposure {:?}", backend_name(), exposure.as_ref().map(|t| t.format));
    }
    let sizes = [of.render, output];
    match backend {
        Backend::Ngx(ngx) => {
            let mut feature = lock(&context.feature);
            let preset = preset_now();
            if feature.as_ref().is_some_and(|f| (f.render, f.output, f.preset) != (of.render, output, preset)) {
                leave(feature.take().map(Retired::Ngx));
            }
            let mut textures: Vec<_> = [Some(&colour), Some(&depth), Some(&motion), exposure.as_ref(), Some(&to)].into_iter().flatten().cloned().collect();
            // What Ray Reconstruction wants of the frame is found first: its textures have to be at home in the list.
            let mut reconstructs = lock(&context.reconstructs);
            if !rr::on() || reconstructs.feature.as_ref().is_some_and(|f| [f.render, f.output] != sizes) {
                if reconstructs.feature.as_ref().is_some_and(|f| [f.render, f.output] != sizes) {
                    rr::reset_refusals("Ray Reconstruction sizes changed");
                }
                leave(reconstructs.feature.take().map(Retired::Ngx));
            }
            let plan = rr::on().then(|| {
                if !reconstructs.may_try(sizes, call) {
                    return Err("NGX did not make it for these sizes a moment ago".to_owned());
                }
                let asked = rr::Asked {
                    context: std::ptr::from_ref(context) as usize,
                    hdr: context.of.hdr,
                    objects: [of.depth, of.motion],
                    depth: &depth,
                    motion: &motion,
                    motion_scale: of.motion_scale,
                    motion_at_output: context.of.full_size_motion,
                    motion_jittered: context.of.jittered_motion,
                    jitter: of.jitter,
                    render: of.render,
                    output,
                    planes: of.planes,
                    angle: of.angle,
                    inverted: context.of.depth_inverted,
                    reset: begins,
                };
                rr::plan(&renderer, &asked)
            });
            if let Some(Ok(plan)) = &plan {
                textures.extend(plan.textures());
            }
            // (The model writes a texture of ours, then, and the engine's is written from it.)
            let sharp = sharpen::before(&renderer.device, &to, output, context.of.hdr);
            let mut done = Ok(false);
            // SAFETY: as above.
            let recorded = unsafe {
                r.aside(&textures, |list| {
                    done = (|| {
                        let picture = Picture {
                            colour: &colour.resource,
                            depth: &depth.resource,
                            motion: &motion.resource,
                            exposure: exposure.as_ref().map(|t| &t.resource),
                            output: sharp.as_ref().map_or(&to.resource, |s| s.from()),
                            jitter: of.jitter,
                            motion_scale: of.motion_scale,
                            render: of.render,
                            pre_exposure: of.pre_exposure,
                            frame_ms: of.frame_ms,
                            reset: begins,
                        };
                        let made = plan.as_ref().and_then(|plan| {
                            let made = plan.as_ref().map_err(String::clone).and_then(|plan| reconstruct(ngx, context, &mut reconstructs, list, plan, &picture, output, call));
                            made.map_err(|why| rr::left(&why)).ok()
                        });
                        let reconstructed = made.is_some();
                        rr::has_it(reconstructed);
                        let anew = match made {
                            Some(anew) => anew,
                            None => {
                                if feature.is_none() {
                                    let mut refused = lock(&context.refused);
                                    if refused.is_some_and(|(of, with, at)| (of, with) == (sizes, preset) && call - at < ASKED_AGAIN) {
                                        return Err("NGX did not make it a moment ago".to_owned());
                                    }
                                    let made = ngx.feature(list, &context.of, of.render, output, preset);
                                    *refused = made.is_err().then_some((sizes, preset, call));
                                    *feature = Some(made?);
                                    tracing::info!("DLSS: made for {:?} to {output:?}, preset {}", of.render, preset_letter(preset));
                                }
                                feature.as_ref().ok_or("it is not made")?.evaluate(list, &picture, None, call)?
                            }
                        };
                        if let Some(sharp) = &sharp {
                            sharp.record(list, &to);
                        }
                        let scene = Scene {
                            drawn: of.render,
                            jitter: of.jitter,
                            motion_scale: of.motion_scale,
                            planes: of.planes,
                            angle: of.angle,
                            depth_inverted: context.of.depth_inverted,
                            motion_jittered: context.of.jittered_motion,
                            reset: anew,
                        };
                        streamline::describe(list, &depth.resource, &motion.resource, &scene);
                        super::nr::capture(list, &renderer.device, &depth.resource, &motion.resource, &scene);
                        render::framewarp::capture(list, &renderer.device, &depth.resource, &scene);
                        Ok(reconstructed)
                    })();
                })
            };
            // (Their views are free from here on, once the card is through.)
            drop((plan, sharp));
            if recorded { done } else { Err("there is no list for it".into()) }
        }
        Backend::Fsr(fsr) => {
            let reactive = (of.reactive != 0).then(|| renderer.texture(of.reactive, false)).flatten();
            let transparency = (of.transparency != 0).then(|| renderer.texture(of.transparency, false)).flatten();
            let mut fsr_feature = lock(&context.fsr_feature);
            if fsr_feature.as_ref().is_some_and(|f| f.output != output || of.render[0] > f.max_render[0] || of.render[1] > f.max_render[1]) {
                leave(fsr_feature.take().map(Retired::Fsr));
            }
            let textures: Vec<_> = [Some(&colour), Some(&depth), Some(&motion), exposure.as_ref(), reactive.as_ref(), transparency.as_ref(), Some(&to)]
                .into_iter()
                .flatten()
                .cloned()
                .collect();
            let sharp = sharpen::before(&renderer.device, &to, output, context.of.hdr);
            let mut done = Ok(false);
            // SAFETY: as above.
            let recorded = unsafe {
                r.aside(&textures, |list| {
                    done = (|| {
                        if fsr_feature.is_none() {
                            let mut refused = lock(&context.fsr_refused);
                            if refused.is_some_and(|(of, at)| of == sizes && call - at < ASKED_AGAIN) {
                                return Err("FSR did not make it a moment ago".to_owned());
                            }
                            let max_render = [of.render[0].max(context.of.most_render[0]), of.render[1].max(context.of.most_render[1])];
                            let made = fsr.feature(&context.of, max_render, output);
                            *refused = made.is_err().then_some((sizes, call));
                            *fsr_feature = Some(made?);
                            tracing::info!("FSR ({}): made for up to {max_render:?} to {output:?}", fsr.version());
                        }
                        let frame = fsr::Frame {
                            colour: &colour.resource,
                            depth: &depth.resource,
                            motion: &motion.resource,
                            exposure: exposure.as_ref().map(|t| &t.resource),
                            reactive: reactive.as_ref().map(|t| &t.resource),
                            transparency: transparency.as_ref().map(|t| &t.resource),
                            output: sharp.as_ref().map_or(&to.resource, |s| s.from()),
                            jitter: of.jitter,
                            motion_scale: of.motion_scale,
                            render: of.render,
                            upscale: output,
                            frame_ms: of.frame_ms,
                            pre_exposure: of.pre_exposure,
                            reset: begins,
                            planes: of.planes,
                            angle: of.angle,
                            meters: of.meters,
                            flags: of.flags,
                        };
                        let anew = fsr_feature.as_ref().ok_or("it is not made")?.evaluate(list, &frame, call)?;
                        if let Some(sharp) = &sharp {
                            sharp.record(list, &to);
                        }
                        let scene = Scene {
                            drawn: of.render,
                            jitter: of.jitter,
                            motion_scale: of.motion_scale,
                            planes: of.planes,
                            angle: of.angle,
                            depth_inverted: context.of.depth_inverted,
                            motion_jittered: context.of.jittered_motion,
                            reset: anew,
                        };
                        streamline::describe(list, &depth.resource, &motion.resource, &scene);
                        super::nr::capture(list, &renderer.device, &depth.resource, &motion.resource, &scene);
                        render::framewarp::capture(list, &renderer.device, &depth.resource, &scene);
                        Ok(false)
                    })();
                })
            };
            drop(sharp);
            if recorded { done } else { Err("there is no list for it".into()) }
        }
    }
}

/// Ray Reconstruction makes the picture: whether it began anew, or why it does not.
#[expect(clippy::too_many_arguments, reason = "all of it is the call's")]
fn reconstruct(
    ngx: &Arc<Ngx>,
    context: &Context,
    has: &mut Reconstructs,
    list: &ID3D12GraphicsCommandList7,
    plan: &rr::Plan,
    picture: &Picture,
    output: [u32; 2],
    call: u64,
) -> Result<bool, String> {
    let guides = plan.record(list)?;
    if has.feature.is_none() {
        match ngx.reconstructing(list, &context.of, picture.render, output) {
            Ok(made) => {
                tracing::info!("Ray Reconstruction: made for {:?} to {output:?}", picture.render);
                (has.feature, has.refused) = (Some(made), None);
            }
            Err(why) => {
                has.refused = Some(([picture.render, output], call));
                rr::refused();
                return Err(why);
            }
        }
    }
    let feature = has.feature.as_ref().ok_or("it is not made")?;
    let given = Guides {
        colours: &guides.colours,
        reflected: &guides.reflected,
        normals: &guides.normals,
        hit: guides.hit.as_ref(),
        specular_motion: guides.specular_motion.as_ref(),
        responsivity: guides.responsivity.as_ref(),
        skin: guides.skin.as_ref(),
        bias: None,
        matrices: guides.camera.as_ref().map(|c| [&c.world_to_view, &c.view_to_clip]),
    };
    let anew = feature.evaluate(list, picture, Some(&given), call).inspect_err(|_| rr::refused())?;
    rr::made(&guides);
    Ok(anew)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_figures_say_who_made_the_last_pictures() {
        let start = Instant::now();
        let mut m = Makers { row: 0, known: 0, last: None, drawn: [0; 2], preset: 0, fsr: None };
        assert_eq!(m.say(start), None);
        m.add(false, [2649, 1109], PRESET_M, None, start);
        assert_eq!(m.say(start), Some(["DLSS M".to_owned(), "2649 x 1109".to_owned()]));
        m.add(true, [2649, 1109], PRESET_M, None, start);
        assert_eq!(m.say(start).unwrap()[0], "50% Ray Reconstruction");
        (0..64).for_each(|_| m.add(true, [2649, 1109], PRESET_M, None, start));
        assert_eq!(m.say(start).unwrap()[0], "Ray Reconstruction");
        m.add(false, [2649, 1109], PRESET_M, None, start);
        assert_eq!(m.say(start).unwrap()[0], "98% Ray Reconstruction");
        m.add(false, [2560, 1440], PRESET_M, Some("3.1.4".to_owned()), start);
        assert_eq!(m.say(start), Some(["FSR 3.1.4".to_owned(), "2560 x 1440".to_owned()]));
        assert_eq!(m.say(start + Duration::from_secs(2)), None, "nobody made any since");
    }

    #[test]
    fn a_picture_goes_on_from_the_last_one_only_if_there_was_one_just_now() {
        let start = Instant::now();
        let ms = |n| start + Duration::from_millis(n);
        let mut last = None;
        assert!(!follows(&mut last, start), "the first");
        last = Some(start);
        assert!(follows(&mut last, ms(16)));
        assert!(!follows(&mut last, ms(32)), "the one before was not made");
        last = Some(ms(32));
        assert!(follows(&mut last, ms(1032)));
        last = Some(ms(1032));
        assert!(!follows(&mut last, ms(2033)), "a pause");
    }

    #[test]
    fn another_size_counts_when_the_engine_makes_its_pictures_anew() {
        let part = Part { asked: AtomicU64::new(QUALITY.to_bits()), off: AtomicBool::new(false), taken: AtomicU64::new(0) };
        part.asked.store(0.77f64.to_bits(), Relaxed);
        assert!(!part.waits(), "it has not asked yet");
        assert_eq!(part.now(), 0.77);
        part.asked.store(0.5f64.to_bits(), Relaxed);
        assert!(part.waits());
        assert_eq!(part.now(), 0.77, "all sizes of a frame are of one part");
        assert_eq!(part.take(), Some(0.77));
        assert_eq!((part.now(), part.waits(), part.take()), (0.5, false, None));
        part.off.store(true, Relaxed);
        assert_eq!((part.waits(), part.now()), (true, 0.5));
        assert_eq!((part.take(), part.now()), (Some(0.5), Part::NONE), "the game's own");
        part.asked.store(1.0f64.to_bits(), Relaxed);
        assert!(!part.waits(), "whose size is its own");
        part.off.store(false, Relaxed);
        assert_eq!((part.take(), part.now()), (Some(Part::NONE), 1.0));
    }

    #[test]
    fn only_dlss_asks_for_it() {
        assert!(asked(Some("dlss")) && asked(Some(" DLSS ")));
        for other in [None, Some(""), Some("off"), Some("fsr"), Some("1")] {
            assert!(!asked(other), "{other:?}");
        }
    }

    #[test]
    fn the_engine_gets_dlss_only_where_it_is_ready() {
        assert_eq!(pick(6, 0x40, true), 7);
        assert_eq!(pick(7, 0x40, true), 7);
        assert_eq!(pick(6, 0x00, true), 6);
        assert_eq!(pick(6, 0x40, false), 6);
        assert_eq!(pick(7, 0x40, false), 6);
        for other in [0, 1, 5, 8] {
            assert_eq!((pick(other, 0x40, true), pick(other, 0x40, false)), (other, other));
        }
    }

    #[test]
    fn it_is_asked_again_only_for_other_sizes_or_later() {
        let (one, other) = ([[100, 50], [200, 100]], [[100, 50], [400, 200]]);
        let mut r = Reconstructs::default();
        assert!(r.may_try(one, 1));
        r.refused = Some((one, 10));
        assert_eq!([r.may_try(one, 11), r.may_try(one, 129), r.may_try(one, 130), r.may_try(other, 11)], [false, false, true, true]);
    }

    #[test]
    fn places_that_stay_are_noticed() {
        let mut p = Places::NONE;
        assert!(!p.wander());
        (0..18).for_each(|_| p.add([-0.0, -0.0]));
        assert!(!p.wander());
        p.add([-0.4, -0.45]);
        p.add([0.4, 0.1]);
        assert!(p.wander());
        assert_eq!(p.0, [-0.4, 0.4, -0.45, 0.1]);
    }

    #[test]
    fn each_mode_has_its_size() {
        let of = |mode, output| size(output, scale(mode).unwrap());
        assert_eq!(of(None, [3840, 2160]), [2560, 1440]);
        assert_eq!(of(Some("quality"), [2560, 1440]), [1712, 960]);
        assert_eq!(of(Some(" Native "), [3840, 2160]), [3840, 2160]);
        assert_eq!(of(Some("native"), [1920, 1080]), [1920, 1080]);
        assert_eq!(of(Some("balanced"), [3840, 2160]), [2224, 1248]);
        assert_eq!(of(Some("performance"), [3840, 2160]), [1920, 1088]);
        assert_eq!(of(None, [8, 8]), [16, 16]);
        assert_eq!(size([3440, 1440], 0.77), [2656, 1104]);
        assert_eq!(of(Some("native"), [3440, 1440]), [3440, 1440]);
        // No more than 4096 across.
        assert_eq!(of(Some("native"), [5120, 2160]), [4096, 1728]);
        assert_eq!(of(Some("native"), [5120, 1440]), [4096, 1152]);
        assert_eq!(scale(Some("best")), None);
    }

    #[test]
    fn the_game_may_say_nothing_at_all() {
        let nowhere = std::ptr::null_mut();
        assert_eq!(create(nowhere, std::ptr::null(), std::ptr::null()), ffx::PARAMETER);
        assert_eq!(destroy(nowhere, std::ptr::null()), ffx::PARAMETER);
        assert_eq!(dispatch(nowhere, std::ptr::null()), ffx::PARAMETER);
        assert_eq!(query(nowhere, std::ptr::null_mut()), ffx::PARAMETER);
        let mut empty = std::ptr::null_mut();
        assert_eq!(destroy(&mut empty, std::ptr::null()), ffx::PARAMETER);
        assert_eq!(dispatch(&mut empty, std::ptr::null()), ffx::PARAMETER);
        assert_eq!(function("ffxConfigure"), None);
    }
}
