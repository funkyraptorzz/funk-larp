//! The performance panel, in a corner of the output: the title's frame rate and frame time over
//! the last second (with the rate frame generation presents at, while it runs, in brackets after
//! the title's) and a graph of the last frames' times, the same pair for the slowest hundredth and
//! thousandth of the last minute's frames and for its longest frame, how busy the card is and what
//! a frame copies, the process's and the card's memory (the card's as use / the limit of the kept
//! textures / budget), what of the card's memory each of the layer's pools holds
//! (`crate::hostmem`), and the host pipelines made and being made. F9 (`larp_hle`'s gameinput)
//! goes through its sizes: small (one line painted by [`super::painted`]: the rate, the frame time
//! and the 1 % low), medium (this panel, as text) and off. Shown from the start with
//! `LARP_PERF_OVERLAY` (`mini`, or `1` or `medium`). The settings menu, in the middle, shows
//! beside it.
//!
//! Hidden, a present reads one atomic here (and, at most every 50 ms, F9: [`poll_key`]). Shown, each of the title's frames at the host's present
//! notes its time ([`frame`]), and four times a second the panel is made anew from counts kept
//! elsewhere: atomics, the frame line's per-second figures ([`second`]) and the system's memory
//! queries; no lock of the submission path is taken.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The panel's size: off, small or medium.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Off = 0,
    Small = 1,
    Medium = 2,
}

impl Size {
    pub fn of(n: u32) -> Size {
        match n % 3 {
            1 => Size::Small,
            2 => Size::Medium,
            _ => Size::Off,
        }
    }
}

/// Presses of F9 so far (the size is this modulo 3, [`Size::of`]), with the environment's start
/// size; [`UNREAD`] until the environment was read.
static TOGGLES: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;

/// [`TOGGLES`], read from the environment the first time.
fn toggles() -> u32 {
    let t = TOGGLES.load(Ordering::Acquire);
    if t != UNREAD {
        return t;
    }
    let start = match std::env::var("LARP_PERF_OVERLAY").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "" | "0" | "off" => Size::Off,
        "mini" | "small" => Size::Small,
        _ => Size::Medium,
    };
    let _ = TOGGLES.compare_exchange(UNREAD, start as u32, Ordering::AcqRel, Ordering::Acquire);
    TOGGLES.load(Ordering::Acquire)
}

/// The panel's size now.
pub fn size() -> Size {
    Size::of(toggles())
}

/// Whether F9 is held, as last seen.
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// F9 seen held or not (by the title's input or by [`poll_key`]): a press shows the next size.
pub fn key(held: bool) {
    if HELD.swap(held, Ordering::AcqRel) != held && held {
        toggle();
    }
}

/// F9 read while the game's window has the focus, at most every [`POLL_EVERY_MS`]: the title does not
/// poll its input at every moment (at the start, while it loads), and a press then was lost. (A
/// press is held for longer than that, and the queries are system calls: not made at each present.)
fn poll_key() {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let now = START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1;
    let last = LAST.load(Ordering::Relaxed);
    if last != 0 && now - last < POLL_EVERY_MS {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    // SAFETY: plain queries of the foreground window and the key's state.
    let ours = unsafe {
        let window = GetForegroundWindow();
        !window.is_invalid() && GetWindowThreadProcessId(window, Some(&mut pid)) != 0 && pid == std::process::id()
    };
    if ours {
        // SAFETY: as above.
        key(unsafe { GetAsyncKeyState(0x78) } as u16 & 0x8000 != 0);
    }
}

/// The time between two readings of F9 by [`poll_key`].
const POLL_EVERY_MS: u64 = 50;

/// The next size: small, medium, off, and small again.
pub fn toggle() {
    toggles();
    // Under the sampler's lock, so that a panel being made as it is hidden
    // is not shown after.
    let _sampler = sampler::lock();
    let now = Size::of(TOGGLES.fetch_add(1, Ordering::AcqRel).wrapping_add(1));
    if now == Size::Off {
        super::hide_corner();
    }
    super::painted::sized(now);
}

/// Shows the panel at `size` from now on (the settings menu): as F9 would after enough presses.
pub fn set_size(size: Size) {
    let t = toggles();
    let _sampler = sampler::lock();
    let ahead = (size as u32 + 3 - t % 3) % 3;
    if ahead == 0 {
        return;
    }
    TOGGLES.store(t + ahead, Ordering::Release);
    if size == Size::Off {
        super::hide_corner();
    }
    super::painted::sized(size);
}

/// Sessions of the panel so far: one more each time it shows after being off, so that its history
/// starts anew then but not from size to size.
fn session(t: u32) -> u32 {
    // Each round of three presses is one session; the start size counts as the first round's.
    t / 3
}

/// Frame generation now: frames shown for each of the title's (0: off), its name, whether it is
/// AMD's (one added to each), and whether Streamline presents the generated frames (our presents
/// then count only the title's).
pub(super) fn generation() -> (u32, &'static str, bool, bool) {
    if crate::slfg::live() {
        let n = crate::slfg::shown_per_frame();
        return if n > 1 { (n, "DLSS", false, true) } else { (0, "", false, true) };
    }
    match crate::dlssfg::running() {
        Some(g) => (
            crate::dlssfg::generated_each() + 1,
            g.name(),
            matches!(g, crate::dlssfg::Generator::Fsr | crate::dlssfg::Generator::Ditto),
            false,
        ),
        None => (0, "", false, false),
    }
}

/// Swap chain presents so far, on either path (the title's frames, and
/// frame generation's own with them).
static PRESENTS: AtomicU64 = AtomicU64::new(0);

/// A swap chain present was made.
pub(crate) fn presented() {
    PRESENTS.fetch_add(1, Ordering::Relaxed);
}

/// The frame line's figures of its last second, as f32 bits (NaN before
/// the first): the card's busy share in percent (NaN too while it is not
/// known), and the megabytes of title memory a frame copied.
static BUSY: AtomicU32 = AtomicU32::new(u32::MAX);
static COPIED: AtomicU32 = AtomicU32::new(u32::MAX);

/// The frame line's figures of the second just counted (`host`'s meter).
pub(crate) fn second(busy_percent: Option<f64>, copied_mb: f64) {
    BUSY.store(
        (busy_percent.unwrap_or(f64::NAN) as f32).to_bits(),
        Ordering::Relaxed,
    );
    COPIED.store((copied_mb as f32).to_bits(), Ordering::Relaxed);
}

pub(crate) use sampler::frame;

/// Frame times (ms) for the 1% low, 0.1% low, and longest frame. Both F9
/// panels use the mean duration of the slowest fraction of title frames.
pub(super) fn frame_lows(times: impl ExactSizeIterator<Item = f32>) -> Option<[f32; 3]> {
    let count = times.len();
    if count < 100 {
        return None;
    }
    let mut samples: Vec<_> = times.collect();
    let one = count.div_ceil(100);
    let tenth = count.div_ceil(1000);
    let descending = |a: &f32, b: &f32| b.total_cmp(a);
    samples.select_nth_unstable_by(one - 1, descending);
    let tail = &mut samples[..one];
    tail.sort_unstable_by(descending);
    Some([tail.iter().sum::<f32>() / one as f32, tail[..tenth].iter().sum::<f32>() / tenth as f32, tail[0]])
}

#[cfg(test)]
#[test]
fn frame_lows_match_the_sorted_tail_across_cutoffs_and_ties() {
    for n in [0usize, 99, 100, 101, 200, 999, 1000, 1001, 3600] {
        let mut times: Vec<_> = (0..n).map(|i| (i * 37 % 53 + 5) as f32).collect();
        let got = frame_lows(times.iter().copied());
        if n < 100 {
            assert_eq!(got, None);
            continue;
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let mean = |k: usize| times[..k].iter().sum::<f32>() / k as f32;
        assert_eq!(got, Some([mean(n.div_ceil(100)), mean(n.div_ceil(1000)), times[0]]));
    }
}

mod sampler {
    use std::collections::VecDeque;
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use super::super::{Band, Panel, Row, Span, Tone};
    use crate::hostmem::{Place, Pool};
    use super::{BUSY, COPIED, Ordering, PRESENTS, Size, TOGGLES, session, toggles};

    /// The panel's width in characters with English labels: its values are
    /// laid against it, and [`Panel::fit`] widens the panel when a
    /// translated label needs more.
    const COLUMNS: u16 = 30;
    const GRAPH_MAX: usize = 3072;
    const GRAPH_OVER_MS: f64 = 12_000.0;

    fn record_time(times: &mut VecDeque<f32>, total: &mut f64, ms: f32) {
        times.push_back(ms);
        *total += f64::from(ms);
        while times.len() > GRAPH_MAX || (times.len() > 1 && *total - f64::from(times[0]) >= GRAPH_OVER_MS) {
            *total -= f64::from(times.pop_front().unwrap());
        }
    }

    fn pooled_times(times: &VecDeque<f32>, slots: usize) -> (Vec<f32>, f32) {
        let mut sorted: Vec<_> = times.iter().copied().collect();
        sorted.sort_by(f32::total_cmp);
        let median = sorted.get(sorted.len() / 2).copied().unwrap_or_default();
        let threshold = 30.0_f32.max(1.5 * median);
        // Each bar slot spans three pixels. Pool at roughly 4.5 pixels per sample.
        let buckets = (slots * 2 / 3).clamp(24, 64).min(times.len());
        let mut bars = Vec::with_capacity(slots);
        let width = slots.min(times.len());
        for i in 0..buckets {
            let start = i * times.len() / buckets;
            let end = (i + 1) * times.len() / buckets;
            let mut sum = 0.0;
            let mut peak = 0.0_f32;
            for &ms in times.range(start..end) {
                sum += f64::from(ms);
                peak = peak.max(ms);
            }
            let sample = if peak > threshold { peak } else { (sum / (end - start) as f64) as f32 };
            bars.resize((i + 1) * width / buckets, sample);
        }
        (bars, threshold)
    }

    #[test]
    fn graph_pools_twelve_seconds_and_keeps_edge_hitches() {
        let mut times = VecDeque::new();
        let mut total = 0.0;
        for _ in 0..1400 {
            record_time(&mut times, &mut total, 10.0);
        }
        assert_eq!(times.len(), 1200);
        times = [8.0, 8.0, 8.0, 24.0].repeat(256).into();
        times[0] = 90.0;
        times[1023] = 37.0;
        let (bars, threshold) = pooled_times(&times, 120);
        assert_eq!(threshold, 30.0);
        assert_eq!((bars[0], bars[60], bars[119]), (90.0, 12.0, 37.0));
        times.clear();
        total = 0.0;
        for _ in 0..4000 {
            record_time(&mut times, &mut total, 1.0);
        }
        assert_eq!(times.len(), GRAPH_MAX);
        record_time(&mut times, &mut total, 13_000.0);
        assert_eq!(times, [13_000.0]);
    }

    /// How often the panel is made anew.
    const REFRESH: Duration = Duration::from_millis(250);
    /// The frames the rate and the time are of: the last second's.
    const RATE_OVER_MS: f32 = 1000.0;
    /// The frames the lows and the longest frame are of: the last minute's.
    const LOWS_OVER_MS: f32 = 60_000.0;
    /// The samples of the presents' count the presented rate is over (the
    /// last second's, at [`REFRESH`]).
    const PRESENT_SAMPLES: usize = 5;

    /// What the panel is made from, kept while it shows.
    pub(super) struct Sampler {
        /// The [`session`] it was started in: shown again, it starts anew.
        session: u32,
        last: Instant,
        /// The last frames' times, milliseconds, oldest first.
        times: VecDeque<f32>,
        times_ms: f64,
        /// The times of the last [`LOWS_OVER_MS`] of frames, oldest first,
        /// and their sum.
        minute: VecDeque<f32>,
        minute_ms: f32,
        refreshed: Option<Instant>,
        /// The presents' count at the last refreshes, oldest first.
        presents: VecDeque<(Instant, u64)>,
        /// The widest the panel was made while it shows: it does not
        /// narrow again as a row comes and goes or a figure loses a digit,
        /// which would move every value at the refresh.
        columns: u16,
        /// Process CPU utilization sampler (`GetProcessTimes`).
        cpu: CpuMeter,
    }

    /// Process CPU utilization sampler (total `GetProcessTimes` kernel+user
    /// delta over wall-clock delta divided by logical core count).
    struct CpuMeter {
        #[cfg(windows)]
        last: Option<(Instant, u64)>,
        #[cfg(windows)]
        percent: Option<f32>,
        #[cfg(windows)]
        cores: usize,
    }

    impl CpuMeter {
        fn new() -> Self {
            Self {
                #[cfg(windows)]
                last: None,
                #[cfg(windows)]
                percent: None,
                #[cfg(windows)]
                cores: std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
            }
        }

        #[cfg(windows)]
        fn sample(&mut self, now: Instant) -> Option<f32> {
            const FIRST_INTERVAL: Duration = Duration::from_millis(200);
            const STEADY_INTERVAL: Duration = Duration::from_millis(950);
            let min_dt = if self.percent.is_none() { FIRST_INTERVAL } else { STEADY_INTERVAL };
            if let Some((prev_at, _)) = self.last
                && now.duration_since(prev_at) < min_dt
            {
                return self.percent;
            }
            let total_100ns = process_cpu_100ns()?;
            if let Some((prev_at, prev_100ns)) = self.last {
                let dt = now.duration_since(prev_at);
                if let Some(pct) = cpu_percent(total_100ns.saturating_sub(prev_100ns), dt, self.cores) {
                    self.percent = Some(pct);
                }
            }
            self.last = Some((now, total_100ns));
            self.percent
        }

        #[cfg(not(windows))]
        fn sample(&mut self, _now: Instant) -> Option<f32> {
            None
        }
    }

    /// Converts a `GetProcessTimes` kernel+user delta (100 ns units) over
    /// `wall_elapsed` across `logical_cores` into a clamped `0..=100%` share.
    fn cpu_percent(delta_100ns: u64, wall_elapsed: Duration, logical_cores: usize) -> Option<f32> {
        let wall_secs = wall_elapsed.as_secs_f64();
        if !wall_secs.is_finite() || wall_secs <= 0.0 || logical_cores == 0 {
            return None;
        }
        let cpu_secs = delta_100ns as f64 * 1e-7;
        let pct = (cpu_secs / (wall_secs * logical_cores as f64)) * 100.0;
        pct.is_finite().then(|| (pct as f32).clamp(0.0, 100.0))
    }

    #[cfg(windows)]
    fn process_cpu_100ns() -> Option<u64> {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: querying our own process with four valid out pointers.
        let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
        if ok == 0 {
            return None;
        }
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Some(ticks(kernel).saturating_add(ticks(user)))
    }

    static SAMPLER: Mutex<Option<Sampler>> = Mutex::new(None);

    pub(super) fn lock() -> MutexGuard<'static, Option<Sampler>> {
        SAMPLER.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One of the title's frames reached the host's present (on either
    /// path).
    pub(crate) fn frame() {
        super::poll_key();
        let size = Size::of(toggles());
        if size == Size::Off {
            return;
        }
        if size == Size::Small {
            // (The small panel is painted: its record is `painted`'s.)
            super::super::painted::frame(PRESENTS.load(Ordering::Relaxed));
            return;
        }
        let mut held = lock();
        let t = TOGGLES.load(Ordering::Acquire);
        if Size::of(t) != Size::Medium {
            return;
        }
        let now = Instant::now();
        if held.as_ref().is_none_or(|s| s.session != session(t)) {
            *held = Some(Sampler {
                session: session(t),
                last: now,
                times: VecDeque::with_capacity(GRAPH_MAX + 1),
                times_ms: 0.0,
                minute: VecDeque::new(),
                minute_ms: 0.0,
                refreshed: None,
                presents: VecDeque::with_capacity(PRESENT_SAMPLES + 1),
                columns: COLUMNS,
                cpu: CpuMeter::new(),
            });
        }
        let s = held.as_mut().expect("made above");
        if s.refreshed.is_some() {
            let ms = now.duration_since(s.last).as_secs_f32() * 1000.0;
            record_time(&mut s.times, &mut s.times_ms, ms);
            s.minute.push_back(ms);
            s.minute_ms += ms;
            while s.minute.len() > 1 && s.minute_ms - s.minute[0] >= LOWS_OVER_MS {
                s.minute_ms -= s.minute.pop_front().unwrap_or(0.0);
            }
        }
        s.last = now;
        if s.refreshed.is_some_and(|at| now.duration_since(at) < REFRESH) {
            return;
        }
        s.refreshed = Some(now);
        s.presents.push_back((now, PRESENTS.load(Ordering::Relaxed)));
        if s.presents.len() > PRESENT_SAMPLES {
            s.presents.pop_front();
        }
        let panel = s.panel(now).fit(s.columns);
        s.columns = panel.columns;
        super::super::show_in_corner(panel);
    }

    fn span(column: u16, text: impl Into<String>, tone: Tone) -> Span {
        Span {
            column,
            text: text.into(),
            tone,
        }
    }

    /// A span that ends at the panel's right edge.
    fn right(text: impl Into<String>, tone: Tone) -> Span {
        let text = text.into();
        span(COLUMNS.saturating_sub(larp_core::i18n::display_width(&text) as u16), text, tone)
    }

    /// A row of a label at the left and its value at the right.
    fn line(label: &str, value: impl Into<String>, tone: Tone) -> Row {
        Row {
            band: Band::Plain,
            spans: vec![span(0, label, Tone::Dim), right(value, tone)],
        }
    }

    /// A frame time as the rate it makes and itself, in the columns every
    /// such row shares: "<rate> fps  <time> ms", the time with a decimal
    /// under 100 ms.
    fn rate_and_time(ms: f32) -> String {
        let time = if ms < 99.95 { format!("{ms:.1}") } else { format!("{ms:.0}") };
        format!("{:>3.0} fps {time:>6} ms", 1000.0 / ms.max(0.001))
    }

    fn gb(bytes: u64) -> f64 {
        bytes as f64 / f64::from(1u32 << 30)
    }

    /// A size as the pools' rows give it: GB with a decimal from 1 GB on,
    /// else MB.
    fn size(bytes: u64) -> String {
        if bytes >= 1 << 30 { format!("{:.1} GB", gb(bytes)) } else { format!("{} MB", bytes >> 20) }
    }

    /// A pool's colour, distinct from the others' on the panel's dark
    /// ground.
    fn colour(pool: Pool) -> [u8; 3] {
        match pool {
            Pool::Streamed => [86, 156, 255],
            Pool::Textures => [255, 146, 72],
            Pool::Copies => [96, 206, 124],
            Pool::FedHeap => [236, 206, 76],
            Pool::Geometry => [184, 124, 255],
            Pool::RayTracing => [255, 98, 124],
            Pool::Bind => [80, 214, 214],
            Pool::FrameGen => [244, 124, 206],
            Pool::Sharpen => [140, 232, 176],
            Pool::RayReconstruction => [130, 140, 248],
            Pool::Upload => [168, 196, 92],
            Pool::ReadBack => [204, 164, 126],
            Pool::Diagnostics => [164, 164, 196],
            Pool::AliasPool => [226, 232, 120],
        }
    }

    /// The rate frame generation presents at, in the head.
    const GENERATED: [u8; 3] = super::super::ACCENT;

    /// The free space of the layer's heaps, what is under [`ROW_LEAST`]
    /// together, and the card's memory no pool names.
    const FREE: [u8; 3] = [112, 132, 162];
    const OTHER: [u8; 3] = [136, 140, 150];
    const UNNAMED: [u8; 3] = [84, 92, 110];

    /// A pool with less than this on the card has no row of its own.
    const ROW_LEAST: u64 = 64 << 20;

    /// The card's memory by the layer's pools, under the `VRAM` row: a bar
    /// of the pools and the free space of the layer's heaps stacked,
    /// largest first, and the memory no pool names after them, on a scale
    /// whose whole width is the larger of `budget` and `used` (or of what
    /// the pools hold), with a mark at the budget; then, largest first, a
    /// row for each of these of [`ROW_LEAST`] or more, its name in its
    /// colour and its size, with a bar of its share of the same scale
    /// under it; the smaller ones, whatever they are, in one row.
    fn memory(rows: &mut Vec<Row>, budget: u64, used: u64) {
        let a = crate::hostmem::now();
        let mut parts: Vec<(&str, u64, [u8; 3])> =
            a.largest(Place::Card).into_iter().map(|(p, bytes)| (p.name(), bytes, colour(p))).collect();
        if a.free[Place::Card as usize] > 0 {
            parts.push((larp_core::i18n::text("perf.heaps_free"), a.free[Place::Card as usize], FREE));
        }
        parts.sort_by_key(|&(_, bytes, _)| std::cmp::Reverse(bytes));
        let named = a.total(Place::Card);
        let unnamed = used.saturating_sub(named);
        let scale = budget.max(used).max(named).max(1);
        let share = |bytes: u64| (u128::from(bytes) * u128::from(u16::MAX) / u128::from(scale)) as u16;
        let meter = |parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8| Row {
            band: Band::Meter { parts, mark, thick },
            spans: Vec::new(),
        };
        let stacked = parts.iter().map(|&(_, bytes, c)| (share(bytes), c)).chain([(share(unnamed), UNNAMED)]).collect();
        rows.push(meter(stacked, Some(share(budget)), 4));
        if unnamed > 0 {
            let at = parts.iter().position(|p| p.1 < unnamed).unwrap_or(parts.len());
            parts.insert(at, (larp_core::i18n::text("perf.unnamed_vram"), unnamed, UNNAMED));
        }
        let small: u64 = parts.iter().filter(|p| p.1 < ROW_LEAST).map(|p| p.1).sum();
        parts.retain(|p| p.1 >= ROW_LEAST);
        if small > 0 {
            parts.push((larp_core::i18n::text("perf.smaller_pools"), small, OTHER));
        }
        for (name, bytes, c) in parts {
            // The remainder's name in the panel's dim tone: its colour is
            // dimmer, as its bar's place is.
            let tone = if c == UNNAMED { Tone::Dim } else { Tone::Rgb(c) };
            let spans = vec![span(0, name, tone), right(size(bytes), Tone::Text)];
            rows.push(Row { band: Band::Plain, spans });
            rows.push(meter(vec![(share(bytes), c)], None, 2));
        }
    }

    /// Source of the active streamed-memory budget (hooked to
    /// `crate::pager::effective_stream_budget` once available post-merge).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[allow(dead_code)]
    pub(super) enum StreamBudgetSource {
        Auto,
        Set,
        Title,
    }

    fn format_stream_budget(bytes: u64, source: StreamBudgetSource) -> String {
        let tag = match source {
            StreamBudgetSource::Auto => "auto",
            StreamBudgetSource::Set => "set",
            StreamBudgetSource::Title => "title",
        };
        format!("{} ({tag})", size(bytes))
    }

    fn pressure_stage_tag(level: u32) -> Option<&'static str> {
        match level {
            0 => None,
            1 => Some("[2K]"),
            2 => Some("[1K]"),
            3 => Some("[1K-1]"),
            _ => Some("[512-2]"),
        }
    }

    fn append_stream_row(
        rows: &mut Vec<Row>,
        budget: Option<(u64, StreamBudgetSource)>,
        pressure_level: u32,
    ) {
        let tag = pressure_stage_tag(pressure_level);
        match (budget, tag) {
            (Some((bytes, source)), None) => {
                rows.push(line("Stream", format_stream_budget(bytes, source), Tone::Value));
            }
            (Some((bytes, source)), Some(tag)) => {
                let base = format_stream_budget(bytes, source);
                let text = if base.len() + 1 + tag.len() < usize::from(COLUMNS) - "Stream".len() {
                    format!("{base} {tag}")
                } else {
                    format!("{base}{tag}")
                };
                rows.push(line("Stream", text, Tone::Fixed));
            }
            (None, None) => {}
            (None, Some(tag)) => {
                rows.push(line("Stream", tag, Tone::Fixed));
            }
        }
    }

    // AMD Anti-Lag 2: on with the frames it paced, paused while frame generation runs.
    fn append_antilag_row(rows: &mut Vec<Row>, status: Option<(bool, u64)>) {
        match status {
            Some((true, paced)) => rows.push(line(
                "ANTI-LAG 2",
                format!("{} ({paced})", larp_core::i18n::text("menu.choice.on")),
                Tone::Value,
            )),
            Some((false, _)) => rows.push(line("ANTI-LAG 2", "paused (frame gen)", Tone::Dim)),
            None => rows.push(line("ANTI-LAG 2", larp_core::i18n::text("menu.choice.off"), Tone::Dim)),
        }
    }

    /// Formats 1–3 compact Reflex 2 Frame Warp rows guaranteed to fit in [`COLUMNS`] (30).
    /// A blocked or failed warp says why; only a mouse being learned says calibrating.
    fn framewarp_rows(fw: crate::framewarp::OverlayStats) -> Vec<(&'static str, String, Tone)> {
        use crate::framewarp::WarpState;
        let mut out = Vec::with_capacity(3);
        let blocked = match fw.state {
            WarpState::MissingDll => Some(("no latewarp DLL", Tone::Fixed)),
            WarpState::NgxFailed => Some(("NGX failed", Tone::Fixed)),
            WarpState::BlockedByFg if !fw.with_fg => Some(("off with FG (env)", Tone::Dim)),
            WarpState::BlockedByFg => Some(("paused by FG", Tone::Dim)),
            WarpState::FieldRefused => Some(("field refused", Tone::Fixed)),
            WarpState::Stretched => Some(("off: stretched", Tone::Dim)),
            WarpState::CalibratingMouse => Some(("calibrating mouse", Tone::Dim)),
            WarpState::Ready | WarpState::Active => None,
        };
        if let Some((text, tone)) = blocked {
            out.push(("frame warp", text.into(), tone));
            return out;
        }
        if fw.state == WarpState::Ready {
            out.push(("frame warp", "Reflex 2 ready".into(), Tone::Dim));
            return out;
        }
        out.push(("frame warp", "Reflex 2".into(), Tone::Rgb(GENERATED)));
        out.push(("input age", format!("{:.1} ms", fw.age_ms), Tone::Value));
        let gpu_ms = fw.gpu_us as f64 / 1000.0;
        out.push(("warp gpu", format!("{gpu_ms:.2} ms  {:.1} deg", fw.warp_deg), Tone::Value));
        out
    }

    #[derive(Debug, Clone, Copy, Default)]
    struct BottleneckInput {
        vram_used: u64,
        vram_target: u64,
        vram_budget: u64,
        shared_used: u64,
        pressure_level: u32,
        pipelines_making: u64,
        fps: Option<f32>,
        cap_fps: Option<f32>,
        gpu_busy: f32,
    }

    /// Classifies the primary frame-time limiter in priority order (clearest cause first).
    fn classify_bottleneck(input: BottleneckInput) -> (&'static str, Tone) {
        const TWO_GIB: u64 = 2 << 30;
        let vram_over_budget = input.vram_budget > 0 && input.vram_used > input.vram_budget;
        let vram_high_stage =
            input.vram_budget > 0 && input.vram_used > input.vram_target && input.pressure_level >= 3;
        let vram_spilling =
            input.vram_target > 0 && input.shared_used >= TWO_GIB && input.vram_used >= input.vram_target;
        if vram_over_budget || vram_high_stage || vram_spilling {
            return ("VRAM!", Tone::Rgb([255, 110, 96]));
        }
        if input.pipelines_making > 0 {
            return ("Shaders", Tone::Fixed);
        }
        if let (Some(fps), Some(cap)) = (input.fps, input.cap_fps)
            && fps.is_finite()
            && cap.is_finite()
            && cap > 0.0
            && fps >= (cap - 2.0).max(0.5)
        {
            return ("FPS cap", Tone::Dim);
        }
        if !input.gpu_busy.is_finite() {
            return ("--", Tone::Dim);
        }
        if input.gpu_busy >= 90.0 {
            ("GPU", Tone::Now)
        } else if input.gpu_busy < 85.0 {
            ("CPU", Tone::Value)
        } else {
            ("GPU/CPU", Tone::Text)
        }
    }

    fn format_cpu_value(cpu_percent: Option<f32>) -> Option<String> {
        cpu_percent.filter(|p| p.is_finite()).map(|cpu| format!("{cpu:.0}%"))
    }

    impl Sampler {
        fn panel(&mut self, now: Instant) -> Panel {
            // The title's frames: the last second's rate, large, and its
            // frame time; after the rate, in brackets, what the swap chain
            // was given while frame generation runs.
            let (mut n, mut sum) = (0u32, 0.0f32);
            for &ms in self.times.iter().rev() {
                if sum >= RATE_OVER_MS {
                    break;
                }
                (n, sum) = (n + 1, sum + ms);
            }
            let (each, _, _, streamline) = super::generation();
            let shown = if streamline {
                // (Streamline presents the generated frames itself: the title's rate times them.)
                (each > 1 && n > 0).then(|| f64::from(n) * 1000.0 / f64::from(sum) * f64::from(each))
            } else {
                match (self.presents.front(), self.presents.back()) {
                    (Some(&(t0, c0)), Some(&(t1, c1))) if each > 0 && t1 > t0 => {
                        Some((c1 - c0) as f64 / t1.duration_since(t0).as_secs_f64())
                    }
                    _ => None,
                }
            };
            let longest = self.times.iter().copied().fold(0.0f32, f32::max);
            let mut head = Vec::new();
            if n > 0 {
                let rate = format!("{:.0}", n as f32 * 1000.0 / sum);
                let mut after = rate.chars().count() as u16 * 2 + 1;
                head.push(span(0, rate, Tone::Heading));
                if let Some(shown) = shown {
                    let shown = format!("({shown:.0})");
                    let width = shown.chars().count() as u16;
                    head.push(span(after, shown, Tone::Rgb(GENERATED)));
                    after += width + 1;
                }
                head.push(span(after, "fps", Tone::Dim));
                head.push(right(format!("{:.1} ms", sum / n as f32), Tone::Value));
            } else {
                head.push(span(0, "-", Tone::Dim));
                head.push(span(3, "fps", Tone::Dim));
            }
            let mut rows = vec![Row { band: Band::Head, spans: head }];
            let (samples, threshold) = pooled_times(&self.times, usize::from(self.columns) * 4);
            let top = longest.max(1000.0 / 30.0);
            let bars = samples
                .into_iter()
                .map(|ms| {
                    let tone = if ms > threshold * 2.0 { Tone::Rgb([241, 138, 152]) } else if ms > threshold { Tone::Fixed } else { Tone::Value };
                    ((ms / top * 255.0).clamp(0.0, 255.0) as u8, tone)
                })
                .collect();
            rows.push(Row {
                band: Band::Bars {
                    samples: bars,
                    grid: [60.0, 30.0].map(|fps| (1000.0 / fps / top * 255.0) as u8),
                },
                spans: Vec::new(),
            });
            // The last minute's frames: the slowest hundredth and the
            // slowest thousandth of them, each as the mean of those
            // frames' times (at least one frame), and the longest.
            if let Some([one, tenth, longest]) = super::frame_lows(self.minute.iter().copied()) {
                rows.push(line(larp_core::i18n::text("perf.1pct_low"), rate_and_time(one), Tone::Value));
                rows.push(line(larp_core::i18n::text("perf.01pct_low"), rate_and_time(tenth), Tone::Value));
                rows.push(line(larp_core::i18n::text("perf.longest"), rate_and_time(longest), Tone::Dim));
            } else {
                for key in ["perf.1pct_low", "perf.01pct_low", "perf.longest"] {
                    rows.push(line(larp_core::i18n::text(key), "-", Tone::Dim));
                }
            }
            // Active limiter classification, process CPU load, and card load.
            let [made, loaded, making, waiting] = crate::pipeline::host_counts();
            let [busy, copied] =
                [&BUSY, &COPIED].map(|v| f32::from_bits(v.load(Ordering::Relaxed)));
            let vram = crate::host::host().and_then(|h| h.video_memory_groups());
            let target = vram.map(|g| crate::cardmem::figures().map_or(g[0][0], |f| f.target()));
            let pressure = crate::cardmem::pressure_level();
            let fps = (n > 0 && sum > 0.0).then(|| n as f32 * 1000.0 / sum);
            let (limit_label, limit_tone) = classify_bottleneck(BottleneckInput {
                vram_used: vram.map_or(0, |g| g[0][1]),
                vram_target: target.unwrap_or(0),
                vram_budget: vram.map_or(0, |g| g[0][0]),
                shared_used: vram.map_or(0, |g| g[1][1]),
                pressure_level: pressure,
                pipelines_making: making.max(waiting),
                fps,
                // Hook: pass `crate::framecap::active_cap_fps()` once exposed post-merge.
                cap_fps: None,
                gpu_busy: busy,
            });
            rows.push(line("Limit", limit_label, limit_tone));
            if let Some(cpu_text) = format_cpu_value(self.cpu.sample(now)) {
                rows.push(line("CPU", cpu_text, Tone::Value));
            }
            if !copied.is_nan() {
                let busy = if busy.is_nan() {
                    "-".to_owned()
                } else {
                    format!("{busy:.0}%")
                };
                rows.push(line(
                    "GPU",
                    format!("{busy}  {copied:.0} MB/frame"),
                    Tone::Value,
                ));
            }
            // Memory: the process's committed private memory, labelled
            // Commit, not RAM: it counts pages committed whether in the PC's
            // physical memory or not, so it reads above the resident figure
            // (`crate::host::private_bytes`: one counter, no walk of the
            // working set on the present thread); the card's own memory in
            // use, the target the layer aims to stay under
            // (`crate::cardmem`) and the budget, then that memory by the
            // layer's pools ([`memory`]); and the PC's memory shared with
            // the card once it is used.
            rows.push(line("Commit", format!("{:.1} GB", gb(crate::host::private_bytes())), Tone::Value));
            if let (Some(g), Some(target)) = (vram, target) {
                let over = |group: [u64; 4]| if group[1] > group[0] { Tone::Fixed } else { Tone::Value };
                rows.push(line("VRAM", format!("{:.1} / {:.1} / {:.1} GB", gb(g[0][1]), gb(target), gb(g[0][0])), over(g[0])));
                memory(&mut rows, g[0][0], g[0][1]);
                if g[1][1] >= 1 << 29 {
                    rows.push(line(
                        larp_core::i18n::text("perf.shared"),
                        format!("{:.1} / {:.1} GB", gb(g[1][1]), gb(g[1][0])),
                        over(g[1]),
                    ));
                }
            }
            // Hook: pass `crate::pager::effective_stream_budget()` once Agent 2 merges.
            append_stream_row(&mut rows, None, pressure);
            #[cfg(windows)]
            append_antilag_row(&mut rows, crate::antilag::status());
            // Reflex 2 Frame Warp metrics (only shown in the expanded panel when enabled).
            if let Some(fw) = crate::framewarp::overlay_stats() {
                for (label, value, tone) in framewarp_rows(fw) {
                    rows.push(line(label, value, tone));
                }
            }
            // Host pipelines made and loaded so far; and, while any is being
            // made, those being made now and those queued behind them (the
            // queue's count holds both).
            rows.push(line(larp_core::i18n::text("perf.pipelines"), format!("{}", made + loaded), Tone::Value));
            if waiting > 0 {
                let queued = waiting.saturating_sub(making);
                rows.push(line(
                    larp_core::i18n::text("perf.compiling"),
                    larp_core::i18n::format("perf.compiling_detail", &[&making, &queued]),
                    Tone::Fixed,
                ));
            }
            Panel { columns: COLUMNS, rows }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn framewarp_rows_fit_and_never_claim_calibration_when_blocked() {
            use crate::framewarp::{OverlayStats, WarpState};
            let base = OverlayStats { state: WarpState::Ready, with_fg: true, gpu_us: 0, age_ms: 0.0, warp_deg: 0.0 };
            let mut cases = vec![
                OverlayStats { state: WarpState::Active, gpu_us: 120, age_ms: 21.6, warp_deg: 1.4, ..base },
                OverlayStats { state: WarpState::Active, gpu_us: 99_999, age_ms: 100.0, warp_deg: 15.0, ..base },
                OverlayStats { state: WarpState::Ready, gpu_us: 120, age_ms: 21.6, warp_deg: 1.4, ..base },
                OverlayStats { with_fg: false, state: WarpState::BlockedByFg, ..base },
            ];
            cases.extend((0..8).map(|v| OverlayStats { state: WarpState::from_u8(v), ..base }));
            for stats in cases {
                let rows = framewarp_rows(stats);
                assert!(!rows.is_empty());
                for (label, value, _) in &rows {
                    assert!(label.len() + 1 + value.len() <= COLUMNS as usize, "row too wide: '{label}' + '{value}'");
                }
                let calibrating = rows.iter().any(|(_, value, _)| value.contains("calibrating"));
                assert_eq!(calibrating, stats.state == WarpState::CalibratingMouse, "{:?}", stats.state);
                assert_eq!(rows.len() > 1, stats.state == WarpState::Active, "{:?}", stats.state);
                if stats.state == WarpState::Ready {
                    assert_eq!(rows[0].1, "Reflex 2 ready");
                }
            }
        }

        #[test]
        fn classify_bottleneck_prioritizes_vram_shaders_cap_and_compute_balance() {
            const GB: u64 = 1 << 30;
            let base = BottleneckInput {
                vram_used: 6 * GB,
                vram_target: 7 * GB,
                vram_budget: 8 * GB,
                shared_used: 0,
                pressure_level: 0,
                pipelines_making: 0,
                fps: Some(45.0),
                cap_fps: Some(60.0),
                gpu_busy: 95.0,
            };

            assert_eq!(
                classify_bottleneck(BottleneckInput { vram_used: 8 * GB + 1, pipelines_making: 3, fps: Some(60.0), ..base }).0,
                "VRAM!"
            );
            assert_eq!(
                classify_bottleneck(BottleneckInput { vram_used: 7 * GB + 1, pressure_level: 3, pipelines_making: 2, ..base }).0,
                "VRAM!"
            );
            assert_eq!(
                classify_bottleneck(BottleneckInput { vram_used: 7 * GB + 1, pressure_level: 2, ..base }).0,
                "GPU"
            );
            assert_eq!(
                classify_bottleneck(BottleneckInput { vram_used: 7 * GB, shared_used: 2 * GB, pipelines_making: 1, ..base }).0,
                "VRAM!"
            );
            assert_eq!(
                classify_bottleneck(BottleneckInput { vram_used: 7 * GB - 1, shared_used: 2 * GB, ..base }).0,
                "GPU"
            );
            assert_eq!(
                classify_bottleneck(BottleneckInput { pipelines_making: 4, fps: Some(60.0), gpu_busy: 50.0, ..base }),
                ("Shaders", Tone::Fixed)
            );
            assert_eq!(
                classify_bottleneck(BottleneckInput { fps: Some(58.5), cap_fps: Some(60.0), gpu_busy: 40.0, ..base }),
                ("FPS cap", Tone::Dim)
            );
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 90.0, ..base }), ("GPU", Tone::Now));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 84.9, ..base }), ("CPU", Tone::Value));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 85.0, ..base }), ("GPU/CPU", Tone::Text));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: 89.9, ..base }), ("GPU/CPU", Tone::Text));
            assert_eq!(classify_bottleneck(BottleneckInput { gpu_busy: f32::NAN, ..base }), ("--", Tone::Dim));

            for label in ["VRAM!", "Shaders", "FPS cap", "GPU", "CPU", "GPU/CPU", "--"] {
                let row = line("Limit", label, Tone::Dim);
                assert!(row.spans[1].column > row.spans[0].text.len() as u16);
                assert_eq!(row.spans[1].column as usize + row.spans[1].text.len(), COLUMNS as usize);
            }
        }

        #[test]
        fn cpu_percent_and_stream_rows_fit_panel_columns() {
            assert_eq!(cpu_percent(40_000_000, Duration::from_secs(1), 8), Some(50.0));
            assert_eq!(cpu_percent(100_000_000, Duration::from_secs(1), 4), Some(100.0));
            assert_eq!(cpu_percent(10_000_000, Duration::ZERO, 8), None);
            assert_eq!(cpu_percent(10_000_000, Duration::from_secs(1), 0), None);
            assert_eq!(format_cpu_value(Some(42.4)), Some("42%".to_owned()));
            assert_eq!(format_cpu_value(Some(f32::NAN)), None);
            assert_eq!(format_cpu_value(None), None);

            let mut rows = Vec::new();
            append_stream_row(&mut rows, None, 0);
            assert!(rows.is_empty());

            for (sample, stage, expected) in [
                (Some((1536 << 20, StreamBudgetSource::Auto)), 0, "1.5 GB (auto)"),
                (Some((800 << 20, StreamBudgetSource::Title)), 0, "800 MB (title)"),
                (Some((1536 << 20, StreamBudgetSource::Auto)), 1, "1.5 GB (auto) [2K]"),
                (Some((2500 << 20, StreamBudgetSource::Set)), 2, "2.4 GB (set) [1K]"),
                (Some((5 << 30, StreamBudgetSource::Title)), 3, "5.0 GB (title) [1K-1]"),
                (Some((12 << 30, StreamBudgetSource::Title)), 4, "12.0 GB (title) [512-2]"),
                (None, 1, "[2K]"),
                (None, 4, "[512-2]"),
            ] {
                rows.clear();
                append_stream_row(&mut rows, sample, stage);
                assert_eq!(rows.len(), 1);
                let spans = &rows[0].spans;
                assert_eq!(spans[1].text, expected);
                assert!(spans[1].column > spans[0].text.len() as u16);
                assert_eq!(spans[1].column as usize + spans[1].text.len(), COLUMNS as usize);
            }
        }

        #[test]
        fn antilag_status_rows_fit_panel_columns() {
            let mut rows = Vec::new();
            for (status, expected, expected_tone) in [
                (Some((true, 42)), format!("{} (42)", larp_core::i18n::text("menu.choice.on")), Tone::Value),
                (Some((false, 42)), "paused (frame gen)".to_owned(), Tone::Dim),
                (None, larp_core::i18n::text("menu.choice.off").to_owned(), Tone::Dim),
            ] {
                rows.clear();
                append_antilag_row(&mut rows, status);
                assert_eq!(rows.len(), 1);
                let spans = &rows[0].spans;
                assert_eq!(spans[0].text, "ANTI-LAG 2");
                assert_eq!(spans[1].text, expected);
                assert_eq!(spans[1].tone, expected_tone);
                assert!(spans[1].column > spans[0].text.len() as u16);
                assert_eq!(spans[1].column as usize + spans[1].text.len(), COLUMNS as usize);
            }
        }
    }
}
