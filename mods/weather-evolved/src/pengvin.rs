//! The Linux library: a native mod for PengVIn. Its host loads the `.so` before the game starts,
//! calls [`pengvin_mod_entry`], then [`tick`] every frame on the game's script thread, so there is
//! no search for the image and no detour here, and the only thread of our own draws the app.
//!
//! The tables below are the part of PengVIn's mod ABI v1 this mod uses. The ABI only ever grows at
//! the end; what is skipped is kept as reserved space.

use std::cell::Cell;
use std::path::PathBuf;
use std::panic::catch_unwind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::config::Config;
use crate::phone::Question;
use crate::{NAME, OLD_LIBRARY, VERSION, app, game, hook, log, runtime, skip, stand_in};

const ABI_VERSION: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Utf8 {
    data: *const u8,
    len: usize,
}

impl Utf8 {
    pub fn new(s: &str) -> Utf8 {
        Utf8 { data: s.as_ptr(), len: s.len() }
    }

    /// # Safety
    /// The view is readable (the host's own strings are, for as long as the mod runs).
    unsafe fn text(&self) -> Option<&str> {
        if self.data.is_null() || self.len == 0 {
            return None;
        }
        // SAFETY: as the caller vouches.
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(self.data, self.len) }).ok()
    }
}

#[repr(C)]
pub struct NativesApi {
    _resolve: usize,
    pub exists: extern "C" fn(id: u64) -> bool,
    pub invoke: unsafe extern "C" fn(id: u64, args: *const u64, argc: usize, ret: *mut u64, retc: usize) -> bool,
    _script_thread: [usize; 2],
}

#[repr(C)]
pub struct MemoryApi {
    pub read: unsafe extern "C" fn(addr: usize, out: *mut u8, len: usize) -> bool,
    pub write: unsafe extern "C" fn(addr: usize, data: *const u8, len: usize) -> bool,
    _readable_and_find: [usize; 2],
    pub call_win64:
        unsafe extern "C" fn(f: usize, args: *const u64, argc: usize, rax: *mut u64, signal: *mut u32) -> bool,
    _threads: [usize; 2],
}

#[repr(C)]
pub struct InputApi {
    _ctx_to_block: [usize; 3],
    pub is_key_down: extern "C" fn(vk: u8) -> bool,
    _pad_state: usize,
    pub pad_vendor: extern "C" fn(slot: u32) -> u8,
    _pointer: [usize; 2],
    pub window_focused: extern "C" fn() -> bool,
}

#[repr(C)]
pub struct HostApi {
    abi_version: u32,
    size: u32,
    pub title_base: usize,
    title_image_size: u32,
    title_timestamp: u32,
    _mod_id: Utf8,
    data_dir: Utf8,
    ctx: usize,
    log: unsafe extern "C" fn(ctx: usize, level: u8, msg: Utf8),
    toast: unsafe extern "C" fn(ctx: usize, msg: Utf8, ms: u32),
    _actions_config: [u8; 128],
    pub natives: NativesApi,
    pub memory: MemoryApi,
    _hooks: [u8; 64],
    pub input: InputApi,
    _audio_events_world: [u8; 264],
    mod_dir: Utf8,
}

type BeforeCall = unsafe extern "C" fn(user: usize, hash: u64, args: *const u64, argc: u32, results: *mut u64) -> bool;
type AfterCall = unsafe extern "C" fn(user: usize, hash: u64, args: *const u64, argc: u32, results: *const u64);

/// A watch on the scripts' calls of one command (ABI v1.6).
#[repr(C)]
struct NativeWatchDesc {
    size: u32,
    hash: u64,
    /// `true` would keep the call from the game.
    pre: Option<BeforeCall>,
    post: Option<AfterCall>,
    user: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NativeWatchApi {
    ctx: usize,
    watch: unsafe extern "C" fn(ctx: usize, desc: *const NativeWatchDesc) -> u64,
    _unwatch: usize,
}

/// Where the host's table has its [`NativeWatchApi`] (ABI v1.6). An older host has none, and the mod
/// runs there without it.
const NATIVE_WATCH: usize = 1456;

/// More of the input (ABI v1.2, so each host has it that has apps on the phone).
#[repr(C)]
#[derive(Clone, Copy)]
struct InputExtApi {
    ctx: usize,
    _keys_and_text: [usize; 5],
    /// Has a pad's buttons come to `on_key` too.
    set_pad_keys: unsafe extern "C" fn(ctx: usize, on: bool),
}

/// Where the host's table has it.
const INPUT_EXT: usize = 1048;

/// More of the memory (in each host).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryExtApi {
    pub ctx: usize,
    _guarded_and_observers: [usize; 4],
    /// Writes where the game only reads, if what is there is as expected.
    pub patch_live: unsafe extern "C" fn(ctx: usize, addr: usize, expected: *const u8, new: *const u8, len: usize) -> bool,
    _output_size: usize,
}

/// Where the host's table has it.
const MEMORY_EXT: usize = 752;

pub fn memory_ext(host: &HostApi) -> Option<MemoryExtApi> {
    table(host, MEMORY_EXT)
}

#[repr(C)]
pub struct ModCallbacks {
    size: u32,
    user: usize,
    tick: Option<unsafe extern "C" fn(user: usize, frame: u32, dt: f64, player_ready: bool)>,
    _overlay: usize,
    on_key: Option<unsafe extern "C" fn(user: usize, vk: u8, down: bool, repeats: u16, modifiers: u8) -> bool>,
    _mouse_and_pad: [usize; 2],
    shutdown: Option<unsafe extern "C" fn(user: usize)>,
}

const _: () = {
    use std::mem::offset_of;
    assert!(offset_of!(HostApi, log) == 64);
    assert!(offset_of!(HostApi, natives) == 208);
    assert!(offset_of!(HostApi, memory) == 248);
    assert!(offset_of!(HostApi, input) == 368);
    assert!(offset_of!(InputApi, pad_vendor) == 40);
    assert!(offset_of!(HostApi, mod_dir) == 704);
    assert!(size_of::<HostApi>() == 720);
    assert!(offset_of!(ModCallbacks, tick) == 16);
    assert!(offset_of!(ModCallbacks, on_key) == 32);
    assert!(offset_of!(ModCallbacks, shutdown) == 56);
    assert!(size_of::<ModCallbacks>() == 64);
    assert!(offset_of!(MemoryApi, call_win64) == 32);
    assert!(size_of::<MemoryApi>() == 56);
    assert!(size_of::<NativeWatchDesc>() == 40);
    assert!(size_of::<NativeWatchApi>() == 24);
    assert!(size_of::<InputExtApi>() == 56);
    assert!(offset_of!(MemoryExtApi, patch_live) == 40);
    assert!(size_of::<MemoryExtApi>() == 56);
};

struct HostPtr(*const HostApi);
// SAFETY: the host keeps its table in place and unchanged until after `shutdown`, and its functions
// may be called from any thread (script commands only on the script thread, which `tick` is on).
unsafe impl Send for HostPtr {}
unsafe impl Sync for HostPtr {}

static HOST: OnceLock<HostPtr> = OnceLock::new();
/// The settings, until the first tick starts the mod with them.
static WAITING: Mutex<Option<Config>> = Mutex::new(None);

/// PengVIn's host, once it has loaded the mod.
pub fn host() -> Option<&'static HostApi> {
    // SAFETY: checked in the entry, and never freed while the mod runs.
    HOST.get().map(|p| unsafe { &*p.0 })
}

/// One line in the mod's log (`.pengvin/logs/` in the mods folder).
pub fn write_log(line: &str) {
    const INFO: u8 = 2;
    let line = &format!("{} {line}", crate::os::time_of_day());
    match host() {
        // SAFETY: the host copies the line during the call.
        Some(h) => unsafe { (h.log)(h.ctx, INFO, Utf8::new(line)) },
        None => eprintln!("{line}"),
    }
}

pub fn toast(text: &str) {
    toast_for(text, 1_500);
}

pub fn toast_for(text: &str, ms: u32) {
    if let Some(h) = host() {
        // SAFETY: as above.
        unsafe { (h.toast)(h.ctx, Utf8::new(text), ms) };
    }
}

/// The scripts' calls of `GET_WEATHER_FORECAST`, once the game has answered.
unsafe extern "C" fn forecast_asked(_user: usize, _hash: u64, args: *const u64, argc: u32, _results: *const u64) {
    if args.is_null() || hook::stopped() {
        return;
    }
    let ran = catch_unwind(|| {
        // SAFETY: the call's own argument cells, as many as the host says.
        let args = unsafe { std::slice::from_raw_parts(args, argc as usize) };
        let h = host()?;
        if let Some((q, answers)) = Question::about_now(args) {
            for (weather, warm) in answers {
                warm_as_another(h, weather, warm, q.players_unit);
            }
            return None;
        }
        let q = Question::read(args).filter(|_| FORECASTS.load(Ordering::Relaxed))?;
        let read = |at| {
            let mut v = [0u8; 4];
            // SAFETY: guarded by the host: a variable of the script's, into four bytes of ours.
            unsafe { (h.memory.read)(at, v.as_mut_ptr(), v.len()) }.then_some(v)
        };
        let (weather, temperature) = runtime::forecast(&q, q.theirs(read))?;
        // SAFETY: guarded by the host: the script's variables the game has just written to.
        q.answer(weather, temperature, |at, v| unsafe { (h.memory.write)(at, v.as_ptr(), v.len()) }).then_some(())
    });
    if ran.is_err() {
        hook::stop("a panic in the forecast");
    }
}

/// Puts a temperature into the game's answer (a weather at one address, how warm it is at the other), where the
/// game has none for that weather.
fn warm_as_another(h: &HostApi, weather: usize, warm: usize, players_unit: bool) -> Option<()> {
    const TEMPERATURE: u64 = game::id::GET_WEATHER_TYPE_TEMPERATURE;
    let mut v = [0u8; 4];
    // SAFETY: guarded by the host: a variable of the script's, into four bytes of ours.
    (weather != 0 && warm != 0 && unsafe { (h.memory.read)(weather, v.as_mut_ptr(), v.len()) }).then_some(())?;
    let by = stand_in::of(TEMPERATURE, u32::from_le_bytes(v))?;
    let t = look_up(h, TEMPERATURE, &[by as u64, players_unit as u64])? as u32;
    // SAFETY: guarded by the host: the script's variable that the game has just written to.
    unsafe { (h.memory.write)(warm, t.to_le_bytes().as_ptr(), 4) }.then_some(())
}

/// What the game has for a weather, in a script's call.
fn look_up(h: &HostApi, id: u64, args: &[u64]) -> Option<u64> {
    let mut out = [0u64; 4];
    // SAFETY: on a script's thread; a look-up with the arguments it takes, and the slots are ours.
    unsafe { (h.natives.invoke)(id, args.as_ptr(), args.len(), out.as_mut_ptr(), out.len()) }.then_some(out[0])
}

/// A script asks what the phone shows for a weather that the game has nothing for: another one's.
unsafe extern "C" fn looked_up(_user: usize, id: u64, args: *const u64, argc: u32, results: *mut u64) -> bool {
    if args.is_null() || results.is_null() || argc == 0 || hook::stopped() {
        return false;
    }
    let ran = catch_unwind(|| {
        // SAFETY: the call's own argument cells, as many as the host says.
        let args = unsafe { std::slice::from_raw_parts(args, argc.min(4) as usize) };
        let by = stand_in::of(id, args[0] as u32)?;
        let mut asked = [0u64; 4];
        asked[..args.len()].copy_from_slice(args);
        asked[0] = by as u64;
        look_up(host()?, id, &asked[..args.len()])
    });
    match ran {
        Ok(Some(v)) => {
            // SAFETY: the call's own result cell, which the game would write.
            unsafe { *results = v };
            true
        }
        Ok(None) => false,
        Err(_) => {
            hook::stop("a panic in a look-up of the phone's");
            false
        }
    }
}

/// Whether the scripts' look-ups for the phone are watched, so that one weather can stand in for another.
static LOOKUPS_WATCHED: AtomicBool = AtomicBool::new(false);

pub fn lookups_watched() -> bool {
    LOOKUPS_WATCHED.load(Ordering::Relaxed)
}

thread_local! {
    /// The game's clock (in-game minutes) as a script's command found it.
    static CLOCK_BEFORE: Cell<Option<i64>> = const { Cell::new(None) };
}

/// Whether every command that moves the clock is watched. One alone would tell half of a move.
static CLOCK_WATCHED: AtomicBool = AtomicBool::new(false);
/// The weather goes along when the player sleeps (the `sleep` setting).
static GOES_ALONG: AtomicBool = AtomicBool::new(false);

/// Has the weather go along when the player sleeps, or wait for them.
pub fn go_along(on: bool) {
    GOES_ALONG.store(on, Ordering::Relaxed);
}

/// The game's clock (in-game minutes), from inside a script's call.
fn clock_now() -> Option<i64> {
    let h = host()?;
    game::clock(|id| {
        let mut out = [0u64; 4];
        // SAFETY: on a script's thread; no arguments, and the slots are ours.
        unsafe { (h.natives.invoke)(id, std::ptr::null(), 0, out.as_mut_ptr(), out.len()) }.then_some(out[0] as u32)
    })
}

unsafe extern "C" fn before_clock_moves(_user: usize, _hash: u64, _args: *const u64, _argc: u32, _results: *mut u64) -> bool {
    if CLOCK_WATCHED.load(Ordering::Relaxed) && GOES_ALONG.load(Ordering::Relaxed) && !hook::stopped() {
        CLOCK_BEFORE.set(clock_now());
    }
    false
}

unsafe extern "C" fn clock_moved(_user: usize, _hash: u64, _args: *const u64, _argc: u32, _results: *const u64) {
    if let Some(before) = CLOCK_BEFORE.take() {
        if let Some(now) = clock_now() {
            skip::note(now - before);
        }
    }
}

/// A part `T` of the host's table that is further on than [`HostApi`] goes, at `at`: `None` for a host
/// from before it was added, whose table is smaller. `T` is to be made of whole numbers and functions, as
/// the ABI has them there.
pub(crate) fn table<T: Copy>(h: &HostApi, at: usize) -> Option<T> {
    if (h.size as usize) < at + size_of::<T>() {
        return None;
    }
    let table = HOST.get()?.0;
    // SAFETY: the host's table reaches this far, as its size says.
    Some(unsafe { table.cast::<u8>().add(at).cast::<T>().read() })
}

/// Watches the scripts' calls of command `hash`. Whether the host does it.
fn watch(h: &HostApi, hash: u64, pre: Option<BeforeCall>, post: Option<AfterCall>) -> bool {
    let Some(api) = table::<NativeWatchApi>(h, NATIVE_WATCH) else { return false };
    let desc = NativeWatchDesc { size: size_of::<NativeWatchDesc>() as u32, hash, pre, post, user: 0 };
    // SAFETY: the host copies the request; the callbacks live as long as the library, which is
    // never unloaded.
    unsafe { (api.watch)(api.ctx, &desc) != 0 }
}

/// The phone's Weather app forecasts the mod's weather (the `phone_forecast` setting).
static FORECASTS: AtomicBool = AtomicBool::new(false);

/// Watches what the phone's Weather app asks. Whether that can be done.
fn watch_forecast(h: &HostApi) -> bool {
    watch(h, game::id::GET_WEATHER_FORECAST, None, Some(forecast_asked))
}

/// Watches the clock for sleep. Whether that can be done.
fn watch_clock(h: &HostApi) -> bool {
    let all = game::id::MOVE_THE_CLOCK.iter().all(|&c| watch(h, c, Some(before_clock_moves), Some(clock_moved)));
    CLOCK_WATCHED.store(all, Ordering::Relaxed);
    all
}

fn load(h: &HostApi) -> bool {
    // SAFETY: the host's own string.
    let Some(dir) = (unsafe { h.mod_dir.text() }).map(PathBuf::from) else {
        log!("the host gave no mod folder: the mod stays off");
        return false;
    };
    log!("Weather Evolved {VERSION} ({NAME}.so) loaded from {}", dir.display());
    if let Some(mut cfg) = crate::settings(&dir) {
        FORECASTS.store(cfg.phone_forecast, Ordering::Relaxed);
        if !watch_forecast(h) && cfg.phone_forecast {
            cfg.phone_forecast = false;
            log!("the phone's Weather app keeps the game's own forecast: this PengVIn can't watch the scripts' commands (0.3.1 or newer can)");
        }
        LOOKUPS_WATCHED.store(stand_in::LOOKUPS.iter().all(|&id| watch(h, id, Some(looked_up), None)), Ordering::Relaxed);
        // (Only while it loads: the setting may be turned on later, on the phone.)
        go_along(cfg.sleep);
        if (cfg.sleep || cfg.phone_app) && !watch_clock(h) {
            log!("the weather waits while you sleep: this PengVIn can't watch the scripts' commands (0.3.1 or newer can)");
        }
        if cfg.phone_app {
            if !app::host::add(h, &cfg, crate::settings_file(&dir), data_file(h, "alerts")) {
                log!("{} is not on the phone: this PengVIn takes no apps from mods (0.3.2 or newer does)", app::NAME);
            }
        }
        *WAITING.lock().unwrap_or_else(|e| e.into_inner()) = Some(cfg);
    }
    true
}

/// On the first tick: the game is laid out and its script commands can be looked up.
fn start(h: &HostApi, cfg: Config) {
    let img = game::Image {
        base: h.title_base,
        size: h.title_image_size,
        name: "PengVIn".into(),
        build: h.title_timestamp,
        text: (0, 0), // only for the DLL's own search for the commands
    };
    let found = game::id::ALL.iter().filter(|(id, _)| (h.natives.exists)(*id)).map(|&(id, _)| (id, 0)).collect();
    if crate::bring_up(cfg, &img, found, data_file(h, "state")) {
        log!("running on the game's script thread");
    }
}

/// A file of the mod's own. Not in the mod's folder: replacing that for an update would start the weather over.
fn data_file(h: &HostApi, kind: &str) -> PathBuf {
    // SAFETY: the host's own strings.
    let dir = unsafe { h.data_dir.text().or_else(|| h.mod_dir.text()) }.map(PathBuf::from).unwrap_or_default();
    dir.join(format!("{NAME}.{kind}"))
}

unsafe extern "C" fn tick(_user: usize, _frame: u32, _dt: f64, _player_ready: bool) {
    let ran = catch_unwind(|| {
        let cfg = WAITING.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let (Some(h), Some(cfg)) = (host(), cfg) {
            start(h, cfg);
        }
    });
    if ran.is_err() {
        hook::stop("start-up panicked");
    }
    hook::maybe_tick();
    app::host::feed();
}

/// Whether the mod under its old name is on too, by what the process has loaded. (The host loads the mods by the
/// names of their folders, and that one comes first.)
fn old_one_is_on(maps: &str) -> bool {
    maps.lines().filter_map(|l| l.rsplit('/').next()).any(|file| file.contains(OLD_LIBRARY))
}

/// All that the mod does while the old one has the weather: it says so, once the player can read it.
unsafe extern "C" fn tell_of_old_one(_user: usize, _frame: u32, _dt: f64, player_ready: bool) {
    static TOLD: AtomicBool = AtomicBool::new(false);
    if player_ready && !TOLD.swap(true, Ordering::Relaxed) {
        toast_for("Weather Evolved is off: turn off or delete the old VarIableWeather mod, then start the game again", 20_000);
    }
}

unsafe extern "C" fn on_key(_user: usize, vk: u8, down: bool, repeats: u16, modifiers: u8) -> bool {
    host().is_some() && app::host::key(vk, down, repeats, modifiers)
}

unsafe extern "C" fn shutdown(_user: usize) {
    let _ = catch_unwind(app::host::end);
}

/// # Safety
/// Called by PengVIn's mod host, with its tables.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pengvin_mod_entry(api: *const HostApi, callbacks: *mut ModCallbacks) -> bool {
    if api.is_null() || callbacks.is_null() {
        return false;
    }
    // SAFETY: the version and size come first in every version; the rest is read once they fit.
    let fits = unsafe {
        (&raw const (*api).abi_version).read() == ABI_VERSION
            && (&raw const (*api).size).read() as usize >= size_of::<HostApi>()
            && (&raw const (*callbacks).size).read() as usize >= size_of::<ModCallbacks>()
    };
    if !fits || HOST.set(HostPtr(api)).is_err() {
        return false;
    }
    let Some(h) = host() else { return false };
    if std::fs::read_to_string("/proc/self/maps").is_ok_and(|maps| old_one_is_on(&maps)) {
        log!("the old VarIableWeather mod is on too, and two would fight over the weather: this one stays off. Turn that one off or delete its folder, then start the game again");
        // SAFETY: checked above, and ours to fill in during this call.
        unsafe { (&raw mut (*callbacks).tick).write(Some(tell_of_old_one)) };
        return true;
    }
    if !catch_unwind(|| load(h)).unwrap_or(false) {
        return false;
    }
    // SAFETY: checked above, and ours to fill in during this call.
    unsafe {
        (&raw mut (*callbacks).tick).write(Some(tick));
        if let Some(input) = table::<InputExtApi>(h, INPUT_EXT).filter(|_| app::host::is_there()) {
            (&raw mut (*callbacks).on_key).write(Some(on_key));
            (input.set_pad_keys)(input.ctx, true);
        }
        (&raw mut (*callbacks).shutdown).write(Some(shutdown));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_knows_that_the_mod_is_on_under_its_old_name_too() {
        let maps = |folder: &str, file: &str| {
            format!("7f10a000-7f10b000 r-xp 00000000 08:01 42 /usr/lib/libc.so.6\n7f20a000-7f20b000 r-xp 00000000 08:01 43 /games/mods/{folder}/{file}\n7ffd0000-7ffe0000 rw-p 00000000 00:00 0 [stack]\n")
        };
        assert!(old_one_is_on(&maps("VarIableWeather", "libVarIableWeather.so")));
        // The host loads a copy that it deletes at once.
        assert!(old_one_is_on(&maps("VarIableWeather", ".pengvin-mod-libVarIableWeather-a1B2c3 (deleted)")));
        assert!(!old_one_is_on(&maps("WeatherEvolved", ".pengvin-mod-libWeatherEvolved-a1B2c3 (deleted)")));
        assert!(!old_one_is_on(&maps("VarIableWeather", "libAnother.so")));
    }
}
