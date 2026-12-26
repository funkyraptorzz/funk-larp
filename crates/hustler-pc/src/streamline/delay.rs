//! How long what the player does is on its way: from the start of the update that reads the controller to the card's last work on its picture. Reflex
//! measures that for every frame; the log and F9 say it of the last ones.
//!
//! What comes after the card nobody measures. It is reckoned: frame generation shows a picture between before the engine's own, the screen takes half a
//! refresh to come to its middle (here: of 240 a second), and the cable asks the controller every 4 ms.
//!
//! After skodar's line in Fidelity's log (`larp-gpu`'s `skodar.rs`, GPL-3.0-or-later). There a thread of its own asks. NVIDIA's header says of the
//! function that no two threads may call it, and the same of the one that changes Reflex's options: here both are called by the thread that shows the pictures.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::abi;

/// So often it is asked for.
const EVERY: Duration = Duration::from_secs(5);
/// What was said longer ago than this is no news any more.
const OLD: Duration = Duration::from_secs(16);
/// Fewer frames say little.
const FEWEST: usize = 4;
/// The screen and the controller's cable, in milliseconds.
const AROUND: f64 = 1000.0 / 240.0 / 2.0 + 4.0;

/// The last frames, in milliseconds: of each number the one in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Delay {
    /// From the update's start to the card's last work, and what one frame in twenty takes longer than.
    measured: f64,
    late: f64,
    /// ... and to the middle of the screen, reckoned.
    seen: f64,
    /// The update, and the thread that draws.
    update: f64,
    draws: f64,
    /// The card, from its first work to its last, and what of it it was busy.
    card: f64,
    busy: f64,
    /// From one update to the next.
    frame: f64,
    frames: usize,
}

impl Delay {
    /// What the reports of the frames after `last` say, and the last of these. `each`: pictures shown for each of the engine's.
    fn of(reports: &[abi::ReflexReport], last: u64, each: f64) -> Option<(Delay, u64)> {
        let whole = |r: &&abi::ReflexReport| r.frame_id > last && r.sim_start_time != 0 && r.gpu_render_end_time > r.sim_start_time;
        let mut frames: Vec<_> = reports.iter().filter(whole).collect();
        if frames.len() < FEWEST {
            return None;
        }
        frames.sort_by_key(|r| r.frame_id);
        let ms = |from: u64, to: u64| to.saturating_sub(from) as f64 / 1000.0;
        let sorted = |mut of: Vec<f64>| {
            of.sort_by(f64::total_cmp);
            of
        };
        let middle = |of: Vec<f64>| sorted(of).get(frames.len() / 2).copied().unwrap_or_default();
        let each_one = |of: &dyn Fn(&abi::ReflexReport) -> f64| frames.iter().map(|r| of(r)).collect::<Vec<_>>();
        let all = sorted(each_one(&|r| ms(r.sim_start_time, r.gpu_render_end_time)));
        // (Those between two that have no report share the time.)
        let step = |of: &[&abi::ReflexReport]| ms(of[0].sim_start_time, of[1].sim_start_time) / (of[1].frame_id - of[0].frame_id).max(1) as f64;
        let steps = sorted(frames.windows(2).map(step).collect());
        let (measured, frame) = (all[all.len() / 2], steps[steps.len() / 2]);
        let held = if each > 1.0 { frame * (each - 1.0) / each } else { 0.0 };
        let delay = Delay {
            measured,
            late: all[all.len() * 95 / 100],
            seen: measured + held + AROUND,
            update: middle(each_one(&|r| ms(r.sim_start_time, r.sim_end_time))),
            draws: middle(each_one(&|r| ms(r.render_submit_start_time, r.render_submit_end_time))),
            card: middle(each_one(&|r| ms(r.gpu_render_start_time, r.gpu_render_end_time))),
            busy: middle(each_one(&|r| f64::from(r.gpu_active_render_time_us) / 1000.0)),
            frame,
            frames: frames.len(),
        };
        Some((delay, frames.last()?.frame_id))
    }

    /// The log's line. `[mean, longest]`: how long Reflex held the updates back.
    fn line(&self, [mean, longest]: [f64; 2], each: f64) -> String {
        let Delay { measured, late, seen, update, draws, card, busy, frame, frames } = self;
        let paces = if *busy > frame * 0.85 { "the card" } else { "the processor (the card waits)" };
        let between = if each > 1.0 { format!(" with {each:.1} pictures for each frame") } else { String::new() };
        format!(
            "input delay: {measured:.1} ms from the update to the finished picture (one in twenty over {late:.1} ms), about {seen:.0} ms to the \
             screen{between}; update {update:.1} ms, drawing {draws:.1} ms, card {card:.1} ms and busy for {busy:.1} ms, a frame every {frame:.1} ms: \
             the pace is set by {paces}; Reflex held an update back for {mean:.1} ms, {longest:.1} ms at the most ({frames} frames)"
        )
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How often Reflex held an update back since the log last heard of it, how long all in all, and at the most (microseconds).
static HELD: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Reflex held an update back.
pub(super) fn held(time: Duration) {
    let time = time.as_micros() as u64;
    HELD[0].fetch_add(1, Relaxed);
    HELD[1].fetch_add(time, Relaxed);
    HELD[2].fetch_max(time, Relaxed);
}

/// The mean and the longest since the last time, in milliseconds.
fn holds() -> [f64; 2] {
    let [times, all, longest] = HELD.each_ref().map(|n| n.swap(0, Relaxed) as f64);
    [all / times.max(1.0) / 1000.0, longest / 1000.0]
}

/// When it was asked for last, and the last frame there was a report of.
static ASKED: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
/// What came of it, and when.
static LATELY: Mutex<Option<(Instant, Delay)>> = Mutex::new(None);

/// A picture was shown (`each`: so many for each of the engine's frames lately): every few seconds Reflex is asked about the last ones. On the thread
/// that shows them alone.
pub(super) fn asks(state: abi::SlReflexGetState, each: Option<f32>, now: Instant) {
    let mut asked = lock(&ASKED);
    let (at, last) = *asked.get_or_insert((now, 0));
    if now.saturating_duration_since(at) < EVERY {
        return;
    }
    *asked = Some((now, last));
    let mut reports = Box::<abi::ReflexState>::default();
    // SAFETY: the library's function, with a place of the kind and size it is told of.
    let code = unsafe { state(&mut *reports) };
    let held = holds();
    if code != abi::RESULT_OK || !reports.latency_report_available {
        return;
    }
    let each = each.map_or(1.0, f64::from);
    if let Some((delay, last)) = Delay::of(&reports.frame_report, last, each) {
        *asked = Some((now, last));
        *lock(&LATELY) = Some((now, delay));
        tracing::info!("Streamline: {}", delay.line(held, each));
    }
}

/// For F9: what was measured lately, and with what comes after the card (milliseconds).
pub(super) fn lately(now: Instant) -> Option<[f32; 2]> {
    let (at, delay) = (*lock(&LATELY))?;
    (now.saturating_duration_since(at) < OLD).then_some([delay.measured as f32, delay.seen as f32])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Frame `n` of a game with one every 12 ms: 4 ms of update, 6 of drawing, 11 of the card, of which it works 10.
    fn report(n: u64) -> abi::ReflexReport {
        let start = 1_000_000 + n * 12_000;
        abi::ReflexReport {
            frame_id: n,
            sim_start_time: start,
            sim_end_time: start + 4000,
            render_submit_start_time: start + 4500,
            render_submit_end_time: start + 10_500,
            gpu_render_start_time: start + 9000,
            gpu_render_end_time: start + 20_000,
            gpu_active_render_time_us: 10_000,
            ..Default::default()
        }
    }

    #[test]
    fn the_reports_are_as_large_as_the_librarys() {
        // (As its header has them: `sl_reflex.h`, Streamline 2.)
        assert_eq!((size_of::<abi::ReflexReport>(), size_of::<abi::ReflexReport2>(), size_of::<abi::ReflexState>()), (152, 48, 12_848));
        assert_eq!(std::mem::offset_of!(abi::ReflexReport, gpu_render_end_time), 136);
        assert_eq!(std::mem::offset_of!(abi::ReflexState, latency_report_available), 33);
        assert_eq!(std::mem::offset_of!(abi::ReflexState, frame_report), 40);
        assert_eq!(std::mem::offset_of!(abi::ReflexState, frame_report2), 9776);
    }

    #[test]
    fn a_frame_is_followed_from_its_update_to_the_screen() {
        let mut reports: Vec<_> = (1..=40).map(report).collect();
        // Two are late, and one of the others in the wrong place.
        reports[10].gpu_render_end_time += 30_000;
        reports[20].gpu_render_end_time += 40_000;
        reports.swap(3, 30);
        let (d, last) = Delay::of(&reports, 0, 1.0).unwrap();
        assert_eq!((d.measured, d.late, d.update, d.draws, d.card, d.busy, d.frame, d.frames, last), (20.0, 50.0, 4.0, 6.0, 11.0, 10.0, 12.0, 40, 40));
        assert!((d.seen - (20.0 + AROUND)).abs() < 1e-9);
        // A picture between: the engine's own waits for half a frame.
        assert!((Delay::of(&reports, 0, 2.0).unwrap().0.seen - (26.0 + AROUND)).abs() < 1e-9);
        assert!((Delay::of(&reports, 0, 4.0).unwrap().0.seen - (29.0 + AROUND)).abs() < 1e-9);
        // The card has 10 of 12 ms to do, which is less than would set the pace.
        assert!(d.line([0.5, 2.0], 1.0).contains("set by the processor"), "{}", d.line([0.5, 2.0], 1.0));
        let busy = Delay { busy: 11.5, ..d };
        assert!(busy.line([0.5, 2.0], 2.0).contains("with 2.0 pictures for each frame") && busy.line([0.5, 2.0], 2.0).contains("set by the card;"));
    }

    #[test]
    fn only_whole_reports_of_new_frames_count() {
        let mut reports: Vec<_> = (1..=12).map(report).collect();
        reports.resize_with(64, Default::default);
        // No update made this one, and the card is not through with the last.
        reports[4].sim_start_time = 0;
        reports[11].gpu_render_end_time = 0;
        let (d, last) = Delay::of(&reports, 0, 1.0).unwrap();
        assert_eq!((d.frames, last, d.frame), (10, 11, 12.0));
        assert_eq!(Delay::of(&reports, 7, 1.0).unwrap().0.frames, FEWEST);
        assert_eq!(Delay::of(&reports, 8, 1.0), None, "three are too few");
        assert_eq!(Delay::of(&[], 0, 1.0), None);
    }

    #[test]
    fn it_is_asked_for_now_and_then() {
        static TIMES: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C" fn library(to: *mut abi::ReflexState) -> i32 {
            let n = TIMES.fetch_add(1, Relaxed);
            // SAFETY: the test's own.
            let to = unsafe { &mut *to };
            to.latency_report_available = n != 1;
            (0..64).for_each(|i| to.frame_report[i as usize] = report(1 + n * 400 + i));
            0
        }
        let start = Instant::now();
        let after = |seconds: u64| start + Duration::from_secs(seconds);
        assert_eq!(lately(start), None);
        // (The first pictures are of no game yet.)
        [0, 1, 4].iter().for_each(|&s| asks(library, None, after(s)));
        assert_eq!((TIMES.load(Relaxed), lately(after(4))), (0, None));
        held(Duration::from_millis(3));
        held(Duration::from_millis(5));
        [5, 6, 9].iter().for_each(|&s| asks(library, None, after(s)));
        let said = Some([20.0, (20.0 + AROUND) as f32]);
        assert_eq!((TIMES.load(Relaxed), lately(after(9))), (1, said));
        assert_eq!(holds(), [0.0, 0.0], "the line has said it");
        // The library has nothing to say for a while: then there is no number any more.
        asks(library, None, after(10));
        assert_eq!((TIMES.load(Relaxed), lately(after(20)), lately(after(21))), (2, said, None));
        asks(library, None, after(21));
        assert_eq!((TIMES.load(Relaxed), lately(after(21))), (3, said));
    }
}
