//! The layer's frame cap and frame pacing, both off by default.
//!
//! `frame_cap` (settings.ini, F10's Picture page; `LARP_FRAME_CAP`): `off`
//! (the default: the game's own frame rate setting alone), `auto` (just
//! under the monitor's refresh, `refresh - refresh * refresh / 3600`: 240 Hz
//! 224, 144 Hz 138.24, 120 Hz 116, so a screen of variable refresh stays in
//! its range), or a number of pictures a second (30 to 360). The cap counts
//! what the screen shows: with frame generation the game's own frames are
//! held to the cap over the pictures shown for each. The presents are held
//! to it here ([`pace`]): sleep to about 1.5 ms short of the time, then spin.
//!
//! `frame_pacing` (`LARP_FRAME_PACING`): `cap` (the default: the cap alone)
//! or `smooth`: the game's frames are held to the time 90 of 100 of its last
//! 120 frames took (and 3 % more), so they come at one even rate it can hold
//! rather than alternately quick and slow, which frame generation spreads
//! over its pictures as judder. It costs average frame rate where the game's
//! frames are uneven. It works with a cap or without one. Smooth pacing
//! follows the frames the layer presents itself (no frame generation, or
//! Streamline's and Skodar's); with the layer's own frame generation (NGX,
//! FSR, MVFG) only the cap holds.
//!
//! Ported from larp-dilih (RicerBoy/DropItLikeItsHot, GPL-3.0-or-later,
//! `crates/larp-gpu/src/framecap.rs`), which took it from cuddlyblanket/larp-frontier (70710131f, 9eda4bcbe, 3e28436d7,
//! b5214a66d). Theirs gives the cap to Reflex's own limit where Reflex is
//! on; here the presents are always paced.
//! shortcut: no Reflex frame limit (it waits before the game's tick, no
//! latency added); give `frame_interval_us` to NVAPI/Streamline if the cap
//! leaves A/B tests with a latency cost.
//!
//! funk: `auto` reads the primary display's refresh (funk has no monitor
//! choice of its own); with the game on another monitor, give a number.
//!
//! The frames' times smooth pacing reads are their own: what the frames were
//! held ([`held`]: the cap's wait here, Reflex's sleep before the game tick)
//! is taken off each gap. Measured with the hold in it, frames held to the
//! limit measured the limit, so one slow stretch raised it for good, down to
//! the 20 frames a second floor (larp-frontier, 8 Dec). `LARP_FRAME_PACING=static`
//! holds the game's frames to one rate (`LARP_FRAME_PACING_FPS`, or `auto`:
//! the cap over the pictures shown a frame); with frame generation on a
//! screen of fixed refresh, smooth pacing holds them to an even share of the
//! refresh (refresh / k); with variable refresh (tearing presents) any steady
//! rate shows evenly and the frames' own time is followed.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The primary display's refresh now, Hz (0: not known).
fn refresh_hz() -> u32 {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: a structure of the size it names; no device name: the primary
    // display's current settings.
    let ok = unsafe {
        EnumDisplaySettingsW(
            windows::core::PCWSTR::null(),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
    };
    // (0 and 1 are "the hardware's default".)
    if ok.as_bool() && mode.dmDisplayFrequency > 1 {
        mode.dmDisplayFrequency
    } else {
        0
    }
}

/// `refresh - refresh * (refresh / 3600)`.
fn under_refresh(refresh: f64) -> f64 {
    refresh - refresh * (refresh / 3600.0)
}

/// What a `frame_cap` text asks for: `None` off, `Some(None)` auto, else a
/// number of pictures a second; `Err` for a text it does not take.
fn parse_cap(text: &str) -> Result<Option<Option<f64>>, ()> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" | "off" | "0" | "none" => Ok(None),
        "auto" => Ok(Some(None)),
        n => match n.parse::<f64>() {
            Ok(cap) if (30.0..=360.0).contains(&cap) => Ok(Some(Some(cap))),
            _ => Err(()),
        },
    }
}

/// The settings file's choices (`larp_hle::settings`), given at its load,
/// before the first present; the variables win.
static ASKED_CAP: Mutex<Option<String>> = Mutex::new(None);
static ASKED_SMOOTH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The settings file's `frame_cap`, as its text (`None`: off).
pub fn ask_cap(text: Option<String>) {
    *ASKED_CAP.lock().unwrap_or_else(|e| e.into_inner()) = text;
}

/// The settings file's `frame_pacing`: smooth or not.
pub fn ask_smooth(on: bool) {
    ASKED_SMOOTH.store(on, Relaxed);
}

/// The cap in pictures shown a second (0: none), found once.
fn cap_fps() -> f64 {
    static CAP: OnceLock<f64> = OnceLock::new();
    *CAP.get_or_init(|| {
        let asked = std::env::var("LARP_FRAME_CAP")
            .ok()
            .or_else(|| ASKED_CAP.lock().unwrap_or_else(|e| e.into_inner()).clone())
            .unwrap_or_default();
        match parse_cap(&asked) {
            Ok(None) => 0.0,
            Ok(Some(None)) => match refresh_hz() {
                0 => {
                    tracing::warn!(
                        "frame cap: auto, but the monitor's refresh is not known; no cap"
                    );
                    0.0
                }
                hz => {
                    let cap = under_refresh(f64::from(hz));
                    tracing::info!(
                        refresh_hz = hz,
                        cap = format_args!("{cap:.2}"),
                        "frame cap: auto, just under the monitor's refresh"
                    );
                    cap
                }
            },
            Ok(Some(Some(cap))) => {
                tracing::info!(cap, "frame cap: pictures shown a second");
                cap
            }
            Err(()) => {
                tracing::warn!(
                    value = asked.trim(),
                    "frame cap: off, auto or 30 to 360 (LARP_FRAME_CAP); no cap"
                );
                0.0
            }
        }
    })
}

/// Whether smooth pacing is asked for (`LARP_FRAME_PACING=smooth` or `static`, or the file's).
fn smooth_asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = match std::env::var("LARP_FRAME_PACING") {
            Ok(v) => v.trim().eq_ignore_ascii_case("smooth") || v.trim().eq_ignore_ascii_case("static"),
            Err(_) => ASKED_SMOOTH.load(Relaxed),
        };
        if on {
            tracing::info!(
                "frame pacing: smooth, the game's frames held to the time they have lately taken"
            );
        }
        on
    })
}

/// The pictures the screen shows for each of the game's frames now.
fn shown_each() -> u32 {
    if crate::dlssfg::running().is_some() {
        crate::dlssfg::generated_each() + 1
    } else if crate::slfg::live() {
        // funk: Streamline's frame generation is not one of `crate::dlssfg`'s
        // generators; it makes what was asked (or less, if the card gives less).
        crate::dlssfg::asked_count() + 1
    } else {
        1
    }
}

/// Static smooth pacing (`LARP_FRAME_PACING=static`): the game's frames held to one rate that does not
/// change (`LARP_FRAME_PACING_FPS`: a number of the game's own frames a second, or `auto`: the frame cap
/// (else the refresh) over the pictures shown for each frame), in microseconds; `None` for dynamic smooth
/// pacing or the cap alone. (larp-frontier, 9 Dec: the dynamic pace moved between 120, 80 and 60 as the
/// game's time changed, and each move was a judder.)
fn static_us() -> Option<u32> {
    static ASKED: OnceLock<Option<f64>> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| {
        if !std::env::var("LARP_FRAME_PACING").is_ok_and(|v| v.trim().eq_ignore_ascii_case("static")) {
            return None;
        }
        let v = std::env::var("LARP_FRAME_PACING_FPS").unwrap_or_default();
        let fps = parse_static_fps(&v);
        tracing::info!(
            game_fps = if fps > 0.0 { format!("{fps}") } else { "auto (the cap over the pictures a frame)".to_owned() },
            "frame pacing: static: the game's frames held to one rate that does not change (LARP_FRAME_PACING_FPS)"
        );
        Some(fps)
    });
    let fps = asked?;
    let fps = if fps > 0.0 {
        fps
    } else {
        let cap = cap_fps();
        let top = if cap > 0.0 { cap } else { f64::from(refresh_hz()) };
        if top <= 0.0 {
            return None;
        }
        top / f64::from(shown_each().max(1))
    };
    Some(((1_000_000.0 / fps).round() as u32).clamp(2_000, 100_000))
}

/// `LARP_FRAME_PACING_FPS`: 10 to 500 of the game's frames a second; 0 for `auto`, empty or out of range.
fn parse_static_fps(text: &str) -> f64 {
    match text.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => 0.0,
        n => n.parse::<f64>().ok().filter(|f| (10.0..=500.0).contains(f)).unwrap_or(0.0),
    }
}

/// Smooth pacing's least time between the game's frames, microseconds (0: none yet).
static SMOOTH_US: AtomicU32 = AtomicU32::new(0);

/// Time the frames were held (Reflex's sleep before the game tick, the cap's own wait), in
/// microseconds, all told: [`frame_took`] takes it off each gap, so the limit follows the frames'
/// own time and not the hold it made (larp-frontier: the 20 frames a second latch).
static HELD_US: AtomicU64 = AtomicU64::new(0);

/// The frames were held this long (`crate::reflex`'s sleep, [`pace`]'s wait).
pub(crate) fn held(us: u64) {
    HELD_US.fetch_add(us, Relaxed);
}

/// A frame's own time: the gap between its presents less what the frames were held meanwhile,
/// no less than a quarter of the gap (a hold counted twice, on two threads, takes off no more).
fn own_us(gap_us: u64, held_us: u64) -> u32 {
    gap_us.saturating_sub(held_us).max(gap_us / 4).min(u64::from(u32::MAX)) as u32
}

/// The least time between the game's frames, microseconds (0: none).
fn frame_interval_us() -> u32 {
    let cap = cap_fps();
    let base = if cap <= 0.0 {
        0
    } else {
        (1_000_000.0 * f64::from(shown_each()) / cap).round() as u32
    };
    base.max(SMOOTH_US.load(Relaxed))
}

/// Smooth pacing's next limit, from the last limit `now` (0: none yet), the
/// 90th percentile `p90` of the recent frame times, and how many looks there
/// were: up at once when the frames are clearly slower (5 %), down 3 % every
/// fourth look while they keep to it; never slower than 20 frames a second.
fn smooth_next(now: u32, p90: u32, looks: u32) -> u32 {
    let next = if now == 0 || f64::from(p90) > f64::from(now) * 1.05 {
        (f64::from(p90) * 1.03) as u32
    } else if looks.is_multiple_of(4) && f64::from(p90) <= f64::from(now) * 1.01 {
        (f64::from(now) * 0.97) as u32
    } else {
        now
    };
    next.min(50_000)
}

/// Looks in a row the frames must fit the next quicker share of the refresh with a tenth to
/// spare before [`share_next`] steps to it (larp-frontier's six looks of 30 frames; a look here
/// is 120 frames).
const FASTER_LOOKS: u32 = 2;

/// Smooth pacing's next limit with frame generation on a screen of fixed refresh `hz`: the game's
/// own frames held to an even share of the refresh, refresh / k (120 Hz: 120, 60, 40, 30 ...), the
/// quickest one the frames (`p90`, and 2 %) fit. A step slower at once when they are clearly over
/// the step (8 %); a step quicker only once they fit the next with a tenth to spare for
/// [`FASTER_LOOKS`] looks in a row (`faster`, carried between looks). Between those steps the pace
/// stays put, so the generated pictures come at one rate. Never slower than 20 frames a second.
fn share_next(now: u32, p90: u32, hz: u32, faster: &mut u32) -> u32 {
    let level = |k: u32| (1_000_000.0 * f64::from(k) / f64::from(hz)) as u32;
    let fit = ((f64::from(p90) * 1.02 * f64::from(hz) / 1_000_000.0).ceil() as u32).max(1);
    let at = if now == 0 { fit } else { ((f64::from(now) * f64::from(hz) / 1_000_000.0).round() as u32).max(1) };
    let k = if fit > at && f64::from(p90) > f64::from(level(at)) * 1.08 {
        *faster = 0;
        fit
    } else if at > 1 && f64::from(p90) <= f64::from(level(at - 1)) * 0.90 {
        *faster += 1;
        if *faster >= FASTER_LOOKS {
            *faster = 0;
            at - 1
        } else {
            at
        }
    } else {
        *faster = 0;
        at
    };
    level(k).clamp(2_000, 50_000)
}

/// A game frame took `gap` (between its presents): every 120 frames, the
/// last 120 (but loads and hitches over 250 ms) move the smooth limit. The
/// frames' own times: what they were held since the last ([`HELD_US`]) is
/// taken off.
fn frame_took(gap: Duration) {
    // Static: one rate, set once (again only if the pictures a frame change, under `auto`).
    if let Some(us) = static_us() {
        if SMOOTH_US.swap(us, Relaxed) != us {
            tracing::info!(game_fps = format_args!("{:.1}", 1e6 / f64::from(us)), "frame pacing: static: the game's frames held to this");
        }
        return;
    }
    static RECENT: Mutex<(VecDeque<u32>, u32, u32)> = Mutex::new((VecDeque::new(), 0, 0));
    static HELD_SEEN: AtomicU64 = AtomicU64::new(0);
    let held_total = HELD_US.load(Relaxed);
    let held = held_total.saturating_sub(HELD_SEEN.swap(held_total, Relaxed));
    let us = own_us(gap.as_micros().min(u128::from(u64::MAX)) as u64, held);
    let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if us <= 250_000 {
        if recent.0.len() == 120 {
            recent.0.pop_front();
        }
        recent.0.push_back(us);
    }
    recent.1 += 1;
    if recent.1 < 120 || recent.0.len() < 120 {
        return;
    }
    recent.1 = 0;
    recent.2 += 1;
    let looks = recent.2;
    let mut sorted: Vec<u32> = recent.0.iter().copied().collect();
    drop(recent);
    sorted.sort_unstable();
    let p90 = sorted[sorted.len() * 9 / 10];
    let now = SMOOTH_US.load(Relaxed);
    // Frame generation on a screen of fixed refresh: an even share of the refresh. With variable
    // refresh any steady rate shows evenly: the game's frames follow their own time, as without
    // frame generation (a whole share held a game that could just make 72 at 48 on 144 Hz).
    let hz = if shown_each() > 1 && !crate::host::variable_refresh() { refresh_hz() } else { 0 };
    let next = if hz > 0 {
        static FASTER: AtomicU32 = AtomicU32::new(0);
        let mut faster = FASTER.load(Relaxed);
        let next = share_next(now, p90, hz, &mut faster);
        FASTER.store(faster, Relaxed);
        next
    } else {
        smooth_next(now, p90, looks)
    };
    if next != now {
        SMOOTH_US.store(next, Relaxed);
        tracing::debug!(
            interval_us = next,
            p90_us = p90,
            refresh_hz = hz,
            "frame pacing: the game's frames held to this"
        );
    }
}

/// Before a present: waits until the cap (and smooth pacing) allows it.
/// `all_pictures`: the present is all of a game frame's pictures
/// (Streamline's or Skodar's swap chain with frame generation), else one
/// picture. `game_frame`: the present ends one of the game's frames (the
/// layer's own present of it, not a generated picture's).
pub(crate) fn pace(all_pictures: bool, game_frame: bool) {
    if cap_fps() <= 0.0 && !smooth_asked() {
        return;
    }
    let _zone = larp_tracy::zone!("frame cap: wait");
    static LAST_GAME: Mutex<Option<Instant>> = Mutex::new(None);
    if game_frame && smooth_asked() {
        let now = Instant::now();
        if let Some(last) = LAST_GAME
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(now)
        {
            frame_took(now - last);
        }
    }
    // Reflex holds the frames to the limit itself (`crate::reflex::limits`): not paced again.
    if crate::reflex::limits() {
        return;
    }
    let frame = frame_interval_us();
    let interval = u64::from(if all_pictures {
        frame
    } else {
        frame / shown_each().max(1)
    });
    if interval == 0 {
        return;
    }
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let step = Duration::from_micros(interval);
    let due = match *next {
        // Behind by more than a step (a load, a hitch): start again from now.
        Some(due) if due + step > now => due,
        _ => now,
    };
    if due > now {
        let coarse = Duration::from_micros(1500);
        if due - now > coarse {
            std::thread::sleep(due - now - coarse);
        }
        while Instant::now() < due {
            std::hint::spin_loop();
        }
        held((due - now).as_micros() as u64);
    }
    *next = Some(due + step);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_is_just_under_the_refresh() {
        assert!((under_refresh(240.0) - 224.0).abs() < 1e-9);
        assert!((under_refresh(144.0) - 138.24).abs() < 1e-9);
        assert!((under_refresh(120.0) - 116.0).abs() < 1e-9);
        assert!((under_refresh(60.0) - 59.0).abs() < 1e-9);
    }

    #[test]
    fn cap_texts() {
        assert_eq!(parse_cap("off"), Ok(None));
        assert_eq!(parse_cap(""), Ok(None));
        assert_eq!(parse_cap(" Auto "), Ok(Some(None)));
        assert_eq!(parse_cap("141"), Ok(Some(Some(141.0))));
        assert_eq!(parse_cap("10"), Err(()));
        assert_eq!(parse_cap("fast"), Err(()));
    }

    #[test]
    fn smooth_limit_rises_at_once_and_falls_slowly() {
        // First look: the 90th percentile and 3 %.
        assert_eq!(smooth_next(0, 20_000, 1), 20_600);
        // Clearly slower frames: up at once.
        assert_eq!(smooth_next(20_000, 22_000, 2), 22_660);
        // Keeping to it: down 3 % only every fourth look.
        assert_eq!(smooth_next(20_000, 19_000, 3), 20_000);
        assert_eq!(smooth_next(20_000, 19_000, 4), 19_400);
        // Never slower than 20 frames a second.
        assert_eq!(smooth_next(0, 80_000, 1), 50_000);
    }

    #[test]
    fn the_hold_is_taken_off_a_frames_time() {
        // Frames held to a 50 ms limit but taking 16 ms of their own read 16 ms, not the limit
        // (the 20 frames a second latch).
        assert_eq!(own_us(50_000, 34_000), 16_000);
        // No hold: the gap.
        assert_eq!(own_us(16_000, 0), 16_000);
        // A hold counted on two threads takes off no more than three quarters.
        assert_eq!(own_us(20_000, 40_000), 5_000);
        // So a limit latched at 20 fps comes back down.
        assert!(smooth_next(50_000, own_us(50_000, 34_000), 4) < 50_000);
    }

    #[test]
    fn frame_generation_holds_to_an_even_share_of_a_fixed_refresh() {
        let mut faster = 0;
        // 120 Hz, frames of 15 ms: 2/120 s (16.66 ms), 60 game frames a second.
        assert_eq!(share_next(0, 15_000, 120, &mut faster), 16_666);
        // Clearly over the step (8 %): one step slower at once.
        assert_eq!(share_next(16_666, 19_000, 120, &mut faster), 25_000);
        // Fitting the quicker step with room to spare: only after FASTER_LOOKS looks in a row.
        let mut next = 25_000;
        for look in 1..=FASTER_LOOKS {
            next = share_next(next, 14_000, 120, &mut faster);
            assert_eq!(next, if look < FASTER_LOOKS { 25_000 } else { 16_666 });
        }
        // Never slower than 20 frames a second.
        assert_eq!(share_next(0, 90_000, 120, &mut faster), 50_000);
    }

    #[test]
    fn static_fps_texts() {
        assert_eq!(parse_static_fps(""), 0.0);
        assert_eq!(parse_static_fps(" Auto "), 0.0);
        assert_eq!(parse_static_fps("60"), 60.0);
        assert_eq!(parse_static_fps("5"), 0.0);
    }
}
