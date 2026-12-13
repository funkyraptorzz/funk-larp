//! `LARP_AUDIO_DEVICE_MS=<ms>` (at most 200; off unless set): a shared-mode
//! WASAPI stream the title asks with a shorter buffer is asked this long, so
//! a frame that runs late leaves more queued sound before the device runs
//! dry (a crackle). Adds up to (this - the title's buffer) ms of latency
//! when the title keeps its buffer full. Ported from GIMZZY's larp fork
//! v3.0.0 (GPL-3.0-or-later), `audio/dev.rs`, its `Initialize` hook only.
//!
//! The title reaches WASAPI through the host's COM (ole32 passes through), so
//! there is no wrapper of ours on its path. A thread of ours makes an audio
//! client of its own once (never started), pins the module that holds the
//! class's method table and points its `Initialize` entry at ours; every
//! client in the process then calls through ours, which calls the original
//! at once (with the longer buffer, or as asked if that is refused).
//!
//! With the variable set, `GetCurrentPadding` is watched too, for the log: a
//! stream that had sound queued and is found empty (an underrun, as far as
//! the caller's polls show), a stream that answers
//! `AUDCLNT_E_DEVICE_INVALIDATED`, and a stream initialized after that. Only
//! clients of this class are seen, and their owners re-open them, not the
//! layer. (The title's spatial output is followed by
//! `crate::spatial_fallback`.)

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const CLSID_MM_DEVICE_ENUMERATOR: Guid =
    Guid { d1: 0xBCDE_0395, d2: 0xE52F, d3: 0x467C, d4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E] };
const IID_MM_DEVICE_ENUMERATOR: Guid =
    Guid { d1: 0xA956_64D2, d2: 0x9614, d3: 0x4F35, d4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6] };
const IID_AUDIO_CLIENT: Guid =
    Guid { d1: 0x1CB9_AD4C, d2: 0xDBFA, d3: 0x4C32, d4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2] };

type Obj = *mut c_void;
type ReleaseFn = unsafe extern "system" fn(Obj) -> u32;
type GetDefaultFn = unsafe extern "system" fn(Obj, u32, u32, *mut Obj) -> i32;
type ActivateFn = unsafe extern "system" fn(Obj, *const Guid, u32, *const c_void, *mut Obj) -> i32;
type InitFn = unsafe extern "system" fn(Obj, u32, u32, i64, i64, *const c_void, *const Guid) -> i32;
type PaddingFn = unsafe extern "system" fn(Obj, *mut u32) -> i32;

// Method table slots (IUnknown 0-2, then the interface's methods in order).
const RELEASE: usize = 2;
const INITIALIZE: usize = 3;
const GET_CURRENT_PADDING: usize = 6;

const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004_u32 as i32;

/// The original `Initialize`.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// The original `GetCurrentPadding`.
static ORIGINAL_PADDING: AtomicUsize = AtomicUsize::new(0);
static MONITOR: Mutex<Monitor> = Mutex::new(Monitor::new());

/// The streams followed at once; a further one takes the place of the oldest.
const STREAMS: usize = 16;
/// Underruns are summed up in the log this often at most.
const REPORT_EVERY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct Stream {
    /// The client's address; 0: an empty place.
    client: usize,
    /// Sound was queued at the last poll.
    queued: bool,
    /// It answered that its device is invalidated.
    lost: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Totals {
    underruns: u32,
    invalidated: u32,
    reopened: u32,
}

/// What the polls of the streams showed.
struct Monitor {
    streams: [Stream; STREAMS],
    next: usize,
    totals: Totals,
    reported: Option<Instant>,
    /// A stream was lost and none has been initialized since.
    awaiting: bool,
}

impl Monitor {
    const fn new() -> Self {
        Self {
            streams: [Stream { client: 0, queued: false, lost: false }; STREAMS],
            next: 0,
            totals: Totals { underruns: 0, invalidated: 0, reopened: 0 },
            reported: None,
            awaiting: false,
        }
    }

    fn stream(&mut self, client: usize) -> &mut Stream {
        let at = self.streams.iter().position(|s| s.client == client).unwrap_or_else(|| {
            let at = self.next;
            self.next = (at + 1) % STREAMS;
            self.streams[at] = Stream { client, queued: false, lost: false };
            at
        });
        &mut self.streams[at]
    }

    /// One `GetCurrentPadding`: the totals if they are to be said now (at
    /// once for a stream newly lost).
    fn poll(&mut self, client: usize, hr: i32, padding: u32, now: Instant) -> Option<Totals> {
        let stream = self.stream(client);
        if hr == AUDCLNT_E_DEVICE_INVALIDATED {
            if std::mem::replace(&mut stream.lost, true) {
                return None;
            }
            self.totals.invalidated = self.totals.invalidated.saturating_add(1);
            self.awaiting = true;
        } else if hr < 0 {
            return None;
        } else {
            let had = std::mem::replace(&mut stream.queued, padding != 0);
            if !had || padding != 0 {
                return None;
            }
            self.totals.underruns = self.totals.underruns.saturating_add(1);
            if self.reported.is_some_and(|at| now.saturating_duration_since(at) < REPORT_EVERY) {
                return None;
            }
        }
        self.reported = Some(now);
        Some(self.totals)
    }

    /// A stream was initialized: the totals if it is the first after a loss.
    fn opened(&mut self, client: usize) -> Option<Totals> {
        // A new client may lie where a released one did.
        *self.stream(client) = Stream { client, queued: false, lost: false };
        if !std::mem::take(&mut self.awaiting) {
            return None;
        }
        self.totals.reopened = self.totals.reopened.saturating_add(1);
        Some(self.totals)
    }
}

unsafe extern "system" fn h_padding(this: Obj, out: *mut u32) -> i32 {
    // SAFETY: the original method of this object.
    let f = unsafe { std::mem::transmute::<usize, PaddingFn>(ORIGINAL_PADDING.load(Relaxed)) };
    // SAFETY: the caller's arguments.
    let hr = unsafe { f(this, out) };
    // SAFETY: a succeeded call wrote `out`.
    let padding = if hr >= 0 && !out.is_null() { unsafe { out.read() } } else { 0 };
    // An audio thread is not made to wait: a contended poll goes uncounted.
    let said = MONITOR.try_lock().ok().and_then(|mut m| m.poll(this as usize, hr, padding, Instant::now()));
    if let Some(totals) = said {
        tracing::info!(
            underruns = totals.underruns,
            invalidated = totals.invalidated,
            reopened = totals.reopened,
            device_invalidated = hr == AUDCLNT_E_DEVICE_INVALIDATED,
            "audio device: WASAPI stream health"
        );
    }
    hr
}

/// `LARP_AUDIO_DEVICE_MS`, in 100 ns units (0: off).
fn raise_to() -> i64 {
    static AT: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *AT.get_or_init(|| {
        let ms = std::env::var("LARP_AUDIO_DEVICE_MS").ok().and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
        ms.clamp(0, 200) * 10_000
    })
}

/// The buffer duration to ask: `raise` for a shared-mode stream (`mode` 0)
/// asked shorter, else the title's.
fn asked(mode: u32, duration: i64, raise: i64) -> i64 {
    if mode == 0 && raise > duration { raise } else { duration }
}

unsafe extern "system" fn h_initialize(
    this: Obj,
    mode: u32,
    flags: u32,
    duration: i64,
    period: i64,
    format: *const c_void,
    session: *const Guid,
) -> i32 {
    // SAFETY: the original method of this object.
    let f = unsafe { std::mem::transmute::<usize, InitFn>(ORIGINAL.load(Relaxed)) };
    let asked = asked(mode, duration, raise_to());
    // SAFETY: the title's arguments, the buffer duration perhaps longer.
    let mut hr = unsafe { f(this, mode, flags, asked, period, format, session) };
    let refused = hr < 0 && asked != duration;
    if refused {
        // SAFETY: as asked by the title.
        hr = unsafe { f(this, mode, flags, duration, period, format, session) };
    }
    let reopened = (hr >= 0).then(|| MONITOR.lock().unwrap_or_else(|e| e.into_inner()).opened(this as usize)).flatten();
    if let Some(totals) = reopened {
        tracing::info!(
            underruns = totals.underruns,
            invalidated = totals.invalidated,
            reopened = totals.reopened,
            "audio device: a WASAPI stream was initialized after an invalidated device"
        );
    }
    static SAID: AtomicU32 = AtomicU32::new(0);
    if asked != duration && SAID.fetch_add(1, Relaxed) < 8 {
        tracing::info!(
            hr = format_args!("{hr:#x}"),
            title_ms = duration as f64 / 1e4,
            asked_ms = asked as f64 / 1e4,
            refused,
            "audio device (LARP_AUDIO_DEVICE_MS): a shared-mode stream's buffer asked longer than the title asked"
        );
    }
    hr
}

/// Points `table[slot]` at `ours`, keeping the original in `original`.
fn patch(table: *mut usize, slot: usize, ours: usize, original: &AtomicUsize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
    // SAFETY: a method table entry of a class in a pinned module; made
    // writable for the one word, then put back.
    unsafe {
        let entry = table.add(slot);
        let mut old: PAGE_PROTECTION_FLAGS = 0;
        if VirtualProtect(entry.cast(), size_of::<usize>(), PAGE_READWRITE, &mut old) == 0 {
            return false;
        }
        original.store(entry.read_volatile(), Relaxed);
        entry.write_volatile(ours);
        let mut back: PAGE_PROTECTION_FLAGS = 0;
        VirtualProtect(entry.cast(), size_of::<usize>(), old, &mut back);
    }
    true
}

/// Keeps the module holding `address` loaded for the rest of the run.
fn pin(address: usize) -> bool {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    // SAFETY: an address inside a loaded module.
    unsafe {
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, address as *const u16, &mut module)
            != 0
    }
}

fn ole(name: &[u8]) -> usize {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    let dll: Vec<u16> = "ole32.dll".encode_utf16().chain([0]).collect();
    // SAFETY: a system DLL by name from System32; NUL-terminated names.
    unsafe {
        let module = LoadLibraryExW(dll.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() {
            return 0;
        }
        GetProcAddress(module, name.as_ptr()).map_or(0, |f| f as usize)
    }
}

/// With `LARP_AUDIO_DEVICE_MS` set: puts the hook in on a thread of ours
/// (its own COM apartment); once.
pub(super) fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if raise_to() == 0 {
        return;
    }
    ONCE.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp audio device hook".into()).spawn(|| match probe() {
            Ok(()) => tracing::info!(
                ms = raise_to() / 10_000,
                "audio device (LARP_AUDIO_DEVICE_MS): shared-mode WASAPI streams asked shorter get this buffer"
            ),
            Err(why) => tracing::warn!("audio device (LARP_AUDIO_DEVICE_MS): not in place: {why}"),
        });
        if let Err(e) = spawned {
            tracing::warn!(%e, "audio device (LARP_AUDIO_DEVICE_MS): not in place: no thread");
        }
    });
}

/// Makes a client of our own to find the class's method table, then hooks it.
fn probe() -> Result<(), String> {
    type CoInit = unsafe extern "system" fn(*const c_void, u32) -> i32;
    type CoCreate = unsafe extern "system" fn(*const Guid, Obj, u32, *const Guid, *mut Obj) -> i32;
    type CoUninit = unsafe extern "system" fn();
    const CLSCTX_ALL: u32 = 0x17;
    let (init, create, uninit) = (ole(b"CoInitializeEx\0"), ole(b"CoCreateInstance\0"), ole(b"CoUninitialize\0"));
    if init == 0 || create == 0 || uninit == 0 {
        return Err("ole32's COM entry points not found".into());
    }
    let method = |obj: Obj, slot: usize| -> usize {
        // SAFETY: a live COM object: its first word is its method table.
        unsafe { *(*(obj as *const *const usize)).add(slot) }
    };
    // SAFETY: the exports have these signatures; every object made here is
    // released here, before anything is pointed at ours.
    unsafe {
        let init: CoInit = std::mem::transmute(init);
        let create: CoCreate = std::mem::transmute(create);
        let uninit: CoUninit = std::mem::transmute(uninit);
        let com = init(std::ptr::null(), 0);
        let release = |o: Obj| {
            if !o.is_null() {
                std::mem::transmute::<usize, ReleaseFn>(method(o, RELEASE))(o);
            }
        };
        let mut enumerator: Obj = std::ptr::null_mut();
        let mut device: Obj = std::ptr::null_mut();
        let mut client: Obj = std::ptr::null_mut();
        let result = (|| {
            let hr = create(&CLSID_MM_DEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_MM_DEVICE_ENUMERATOR, &mut enumerator);
            if hr < 0 {
                return Err(format!("no device enumerator ({hr:#x})"));
            }
            let hr = std::mem::transmute::<usize, GetDefaultFn>(method(enumerator, 4))(enumerator, 0, 0, &mut device);
            if hr < 0 {
                return Err(format!("no default render device ({hr:#x})"));
            }
            let hr = std::mem::transmute::<usize, ActivateFn>(method(device, 3))(
                device,
                &IID_AUDIO_CLIENT,
                CLSCTX_ALL,
                std::ptr::null(),
                &mut client,
            );
            if hr < 0 {
                return Err(format!("no audio client ({hr:#x})"));
            }
            Ok(*(client as *const *mut usize))
        })();
        release(client);
        release(device);
        release(enumerator);
        if com >= 0 {
            uninit();
        }
        let table = result?;
        if !pin(table as usize) {
            return Err("the module holding the method table could not be pinned".into());
        }
        if !patch(table, INITIALIZE, h_initialize as InitFn as usize, &ORIGINAL) {
            return Err("the method table entry could not be made writable".into());
        }
        if !patch(table, GET_CURRENT_PADDING, h_padding as PaddingFn as usize, &ORIGINAL_PADDING) {
            tracing::warn!("audio device: stream health not watched (the method table entry could not be made writable)");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{AUDCLNT_E_DEVICE_INVALIDATED, Monitor, STREAMS, Totals};

    fn totals(underruns: u32, invalidated: u32, reopened: u32) -> Totals {
        Totals { underruns, invalidated, reopened }
    }

    #[test]
    fn an_underrun_is_a_queue_found_emptied() {
        let now = Instant::now();
        let mut m = Monitor::new();
        // Empty before anything was queued: not one.
        assert_eq!(m.poll(1, 0, 0, now), None);
        assert_eq!(m.poll(1, 0, 480, now), None);
        assert_eq!(m.poll(1, 0, 0, now), Some(totals(1, 0, 0)));
        // Still empty: the same underrun.
        assert_eq!(m.poll(1, 0, 0, now), None);
        // The next within the window is counted, not said.
        assert_eq!(m.poll(1, 0, 480, now), None);
        assert_eq!(m.poll(1, 0, 0, now), None);
        let later = now + Duration::from_secs(30);
        assert_eq!(m.poll(1, 0, 480, later), None);
        assert_eq!(m.poll(1, 0, 0, later), Some(totals(3, 0, 0)));
    }

    #[test]
    fn a_lost_stream_is_said_once_and_its_replacement_once() {
        let now = Instant::now();
        let mut m = Monitor::new();
        assert_eq!(m.opened(1), None);
        assert_eq!(m.poll(1, AUDCLNT_E_DEVICE_INVALIDATED, 0, now), Some(totals(0, 1, 0)));
        assert_eq!(m.poll(1, AUDCLNT_E_DEVICE_INVALIDATED, 0, now), None);
        // Another failure says nothing about the device.
        assert_eq!(m.poll(1, -1, 0, now), None);
        assert_eq!(m.opened(2), Some(totals(0, 1, 1)));
        assert_eq!(m.opened(3), None);
        // A new client at a released one's address starts over.
        assert_eq!(m.opened(1), None);
        assert_eq!(m.poll(1, AUDCLNT_E_DEVICE_INVALIDATED, 0, now), Some(totals(0, 2, 1)));
    }

    #[test]
    fn the_stream_table_reuses_the_oldest_place() {
        let now = Instant::now();
        let mut m = Monitor::new();
        for client in 1..=STREAMS + 1 {
            assert_eq!(m.poll(client, 0, 480, now), None);
        }
        // Client 1 was displaced: its empty queue is no underrun.
        assert_eq!(m.poll(1, 0, 0, now), None);
        assert_eq!(m.poll(STREAMS + 1, 0, 0, now), Some(totals(1, 0, 0)));
    }

    #[test]
    fn only_a_shorter_shared_buffer_is_raised() {
        let ms = 10_000;
        assert_eq!(super::asked(0, 20 * ms, 100 * ms), 100 * ms);
        assert_eq!(super::asked(0, 150 * ms, 100 * ms), 150 * ms);
        // Exclusive mode, or the switch off: as asked.
        assert_eq!(super::asked(1, 20 * ms, 100 * ms), 20 * ms);
        assert_eq!(super::asked(0, 20 * ms, 0), 20 * ms);
    }
}
