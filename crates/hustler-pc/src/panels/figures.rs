//! How the game runs, in a corner of the picture: FUNK 3 compact FPS pill (single-press F9) and full telemetry card (second-press F9).
use super::page::*;

/// The numbers. Whatever is not known has no line.
#[derive(Clone, Default, Debug)]
pub(super) struct Figures {
    /// How long a frame took on average in the last second (milliseconds, as all of them here).
    pub(super) frame: Option<f32>,
    /// How many pictures the screen shows for each of them, with others put between.
    pub(super) shown: Option<f32>,
    /// What makes the pictures as large as the output, if it is not the engine itself, and the size they are drawn in.
    pub(super) maker: Option<[String; 2]>,
    /// ... on average the slowest hundredth of the frames of the last minute, the slowest thousandth, and the longest.
    pub(super) slow: Option<[f32; 3]>,
    /// How long what the player does is on its way to the finished picture, as Reflex measured it, and to the screen, as good as that can be known.
    pub(super) delay: Option<[f32; 2]>,
    /// The last frames, each in the column that its number leaves over (nought: a column without one).
    pub(super) last: Vec<f32>,
    /// How busy the graphics card is (percent), and its memory: what the game has of it, and what it may have.
    pub(super) card: Option<f32>,
    pub(super) card_memory: Option<[u64; 2]>,
    /// How busy the processor is: with the game, with everything.
    pub(super) processor: Option<[f32; 2]>,
    /// Ordinary memory: what the game has, and what is free.
    pub(super) memory: Option<[u64; 2]>,
    /// Pipelines that are being made.
    pub(super) waiting: u64,
}

/// Columns of the graph. A frame's stays where it is until its place is needed for a new one, and as many as `FREE` are empty behind the newest: there the
/// oldest begin. (They do not move along: frame generation puts pictures between two of this panel, and of a graph that has moved it makes a flicker.)
const COLUMNS: usize = 200;
const FREE: usize = 6;

impl Figures {
    /// What the times of the last minute's frames say, the oldest first; there have been `all` frames up to the last of them.
    pub(super) fn of_frames(all: u64, times: &[f32]) -> Figures {
        let mut second = 0.0;
        let recent = times.iter().rev().take_while(|&&t| {
            let within = second < 1000.0;
            second += t;
            within
        });
        let recent: Vec<_> = recent.copied().collect();
        let mean = |of: &[f32]| of.iter().sum::<f32>() / of.len() as f32;
        let mut sorted = times.to_vec();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let slowest = |part: usize| mean(&sorted[..sorted.len().div_ceil(part)]);
        let mut last = vec![0.0; COLUMNS];
        for (n, &t) in (0..all).rev().zip(times.iter().rev()).take(COLUMNS - FREE) {
            last[(n % COLUMNS as u64) as usize] = t;
        }
        Figures {
            frame: (!recent.is_empty()).then(|| mean(&recent)),
            slow: (!sorted.is_empty()).then(|| [slowest(100), slowest(1000), sorted[0]]),
            last,
            ..Figures::default()
        }
    }

    /// The panel: full telemetry card (`all == true`) or compact minimal HUD pill (`all == false`).
    pub(super) fn page(&self, all: bool, more: bool) -> Page {
        if all { self.whole() } else { self.short(more) }
    }

    /// Single-press F9: sleek minimal FUNK 3 HUD pill showing `FPS (FG FPS)` + frametime + 1 essential micro-readout.
    fn short(&self, says_more: bool) -> Page {
        const H: f32 = 2.35;
        let rates = self.rates();
        let rates_w = if self.shown.is_some() { 9.2 } else { 5.2 };
        let ms_w = 4.6;
        let extra = self.compact_extra();
        let extra_w = if says_more && extra.is_some() { 6.2 } else { 0.0 };
        let width = 1.1 + rates_w + if says_more { 0.7 + ms_w + if extra_w > 0.0 { 0.7 + extra_w } else { 0.0 } } else { 0.0 } + 0.9;
        let mut p = Page::wide(width);
        p.shape = Shape::Chamfer { cut: 0.5 };
        p.more(H);
        p.fill([0.0, 0.0], [0.22, H], ACCENT);
        let x_rates = 0.95;
        p.words([x_rates, 0.0], [rates_w, H], rates, How::of(TEXT).em(1.28).bold());
        if says_more {
            let x_sep = x_rates + rates_w + 0.25;
            p.stroke([x_sep, 0.48], [x_sep, H - 0.48], 1, EDGE);
            let x_ms = x_sep + 0.45;
            p.words([x_ms, 0.0], [ms_w, H], time(self.frame), How::of(QUIET).em(0.95));
            if let Some((text, colour)) = extra {
                let x_sep2 = x_ms + ms_w + 0.25;
                p.stroke([x_sep2, 0.48], [x_sep2, H - 0.48], 1, EDGE);
                p.words([x_sep2 + 0.45, 0.0], [extra_w, H], text, How::of(colour).em(0.92).at(Side::Right));
            }
        }
        p
    }

    /// One compact essential beside FPS + ms: VRAM if known, otherwise 1% low.
    fn compact_extra(&self) -> Option<(String, Colour)> {
        if let Some([has, may]) = self.card_memory {
            let part = has as f32 / may.max(1) as f32;
            Some((format!("VRAM {}", gigabytes(has)), full(part)))
        } else {
            Some((format!("1% {}", rate(self.slow.map(|s| s[0]))), VALUE))
        }
    }

    /// The engine's frames a second, and in brackets the exact sum of SDK shown frames over that same second when FG is active.
    fn rates(&self) -> String {
        match (self.frame.filter(|&ms| ms > 0.0).map(|ms| 1000.0 / ms), self.shown) {
            (Some(rate), Some(fg_fps)) => format!("{rate:.0} ({fg_fps:.0}) FPS"),
            _ => rate(self.frame),
        }
    }

    /// Second-press F9: full FUNK 3 chamfered telemetry card with area-filled frametime curve and resource meters.
    fn whole(&self) -> Page {
        const WIDTH: f32 = 22.0;
        const MARGIN: f32 = 1.0;
        const INSIDE: f32 = WIDTH - 2.0 * MARGIN;
        let mut p = Page::wide(WIDTH);
        p.shape = Shape::Chamfer { cut: 1.0 };

        // Header band: slanted 3-bar FUNK mark + big FPS (FG FPS) + right-aligned ms.
        let y_head = p.more(2.85);
        p.fill([0.0, y_head], [WIDTH, 2.85], HEAD);
        p.fill([0.0, y_head], [0.22, 2.85], ACCENT);
        p.funk(MARGIN, y_head + 0.85, 1.15);
        p.words([MARGIN + 1.55, y_head], [INSIDE - 6.2, 2.85], self.rates(), How::of(TEXT).em(1.65).bold());
        p.words([MARGIN, y_head], [INSIDE - 0.5, 2.85], time(self.frame), How::of(SECONDARY).em(1.08).at(Side::Right));
        p.hairline(0.0, 2.85, WIDTH);

        // Frametime curve card (60 fps & 30 fps reference lines, teal gradient fill, spike colouring).
        p.more(0.6);
        let y_graph = p.more(4.1);
        p.round_box([MARGIN, y_graph], [INSIDE, 4.1], 0.3, DEEP, Some(EDGE));
        p.marks.push(Mark::Graph {
            at: [MARGIN + 0.3, y_graph + 0.35],
            size: [INSIDE - 0.6, 3.4],
            numbers: self.last.clone(),
            top: 50.0,
            lines: vec![1000.0 / 60.0, 1000.0 / 30.0],
            colour: pace,
        });

        // 3-column percentile tiles (1% LOW / 0.1% LOW / MAX).
        if let Some([hundredth, thousandth, longest]) = self.slow {
            p.more(0.5);
            let y_lows = p.more(2.55);
            let gap = 0.45;
            let tile_w = (INSIDE - 2.0 * gap) / 3.0;
            for (i, (label, val, colour)) in [
                ("1% LOW", rate(Some(hundredth)), pace(hundredth)),
                ("0.1% LOW", rate(Some(thousandth)), pace(thousandth)),
                ("MAX", time(Some(longest)), pace(longest)),
            ]
            .into_iter()
            .enumerate()
            {
                let x = MARGIN + i as f32 * (tile_w + gap);
                p.round_box([x, y_lows], [tile_w, 2.55], 0.25, RAISED, Some(EDGE));
                p.words([x + 0.45, y_lows + 0.22], [tile_w - 0.9, 0.95], label, How::of(QUIET).em(0.75).bold());
                p.words([x + 0.45, y_lows + 1.15], [tile_w - 0.9, 1.25], val, How::of(colour).em(1.0).bold());
            }
        }

        let row = |p: &mut Page, what: &str, value: String, colour: Colour| {
            let y = p.more(1.45);
            p.words([MARGIN, y], [INSIDE, 1.45], what, How::of(QUIET).em(0.92));
            p.words([MARGIN, y], [INSIDE, 1.45], value, How::of(colour).em(0.92).bold().at(Side::Right));
        };

        if self.delay.is_some() || self.maker.is_some() {
            p.more(0.45);
            p.hairline(MARGIN, p.size[1], INSIDE);
            p.more(0.3);
        }
        if let Some([measured, seen]) = self.delay {
            row(&mut p, "Latency", format!("{}  (~{seen:.0} ms)", time(Some(measured))), TEXT);
        }
        if let Some([maker, size]) = &self.maker {
            row(&mut p, "Upscaler", maker.clone(), VALUE);
            row(&mut p, "Render", size.clone(), SECONDARY);
        }

        if self.card.is_some() || self.card_memory.is_some() {
            p.more(0.35);
            p.hairline(MARGIN, p.size[1], INSIDE);
            p.more(0.3);
        }
        if let Some(busy) = self.card {
            row(&mut p, "GPU", format!("{busy:.0}%"), TEXT);
            let y = p.more(0.5);
            p.meter([MARGIN, y + 0.08], [INSIDE, 0.26], busy / 100.0, ACCENT);
        }
        if let Some([has, may]) = self.card_memory {
            let part = has as f32 / may.max(1) as f32;
            row(&mut p, "VRAM", format!("{} / {}", gigabytes(has), gigabytes(may)), full(part));
            let y = p.more(0.5);
            p.meter([MARGIN, y + 0.08], [INSIDE, 0.26], part, full_bar(part));
        }

        if self.processor.is_some() || self.memory.is_some() {
            p.more(0.35);
            p.hairline(MARGIN, p.size[1], INSIDE);
            p.more(0.3);
        }
        if let Some([game, everything]) = self.processor {
            row(&mut p, "CPU", format!("game {game:.0}%  sys {everything:.0}%"), TEXT);
            let y = p.more(0.5);
            p.meter([MARGIN, y + 0.08], [INSIDE, 0.26], everything / 100.0, SECONDARY);
        }
        if let Some([has, free]) = self.memory {
            let colour = if free < 1 << 30 { WARN } else { TEXT };
            row(&mut p, "RAM", format!("{}  ({} free)", gigabytes(has), gigabytes(free)), colour);
        }

        // Fixed-height pipeline status footer so the card never resizes mid-frame under FG.
        p.more(0.45);
        let y_foot = p.more(1.75);
        p.fill([0.0, y_foot], [WIDTH, 1.75], DEEP);
        p.hairline(0.0, y_foot, WIDTH);
        let (pip_text, pip_col) = if self.waiting > 0 { (format!("{} compiling", self.waiting), WARN) } else { ("Ready".to_owned(), GOOD) };
        p.words([MARGIN, y_foot], [INSIDE, 1.75], "Pipelines", How::of(QUIET).em(0.88));
        p.words([MARGIN, y_foot], [INSIDE, 1.75], pip_text, How::of(pip_col).em(0.88).bold().at(Side::Right));
        p
    }
}

fn rate(ms: Option<f32>) -> String {
    ms.filter(|&ms| ms > 0.0).map_or("- FPS".into(), |ms| format!("{:.0} FPS", 1000.0 / ms))
}

fn time(ms: Option<f32>) -> String {
    ms.map_or("- ms".into(), |ms| format!("{ms:.1} ms"))
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / f64::from(1 << 30))
}

/// (A little more than a sixtieth and a thirtieth of a second: a limit of so many frames is not held to the microsecond.)
fn pace(ms: f32) -> Colour {
    match ms {
        ..=17.5 => GOOD,
        ..=34.5 => WARN,
        _ => BAD,
    }
}

fn full(part: f32) -> Colour {
    match part {
        ..=0.9 => TEXT,
        ..=1.0 => WARN,
        _ => BAD,
    }
}

fn full_bar(part: f32) -> Colour {
    match part {
        ..=0.9 => ACCENT,
        ..=1.0 => WARN,
        _ => BAD,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_second_and_the_slowest_frames_of_a_minute() {
        // A minute of sixty a second, of which three frames are late, then a second of a hundred.
        let mut times = vec![1000.0 / 60.0; 3600];
        (times[7], times[900], times[1800]) = (300.0, 60.0, 90.0);
        times.extend([10.0; 100]);
        let f = Figures::of_frames(3700, &times);
        assert_eq!(f.frame, Some(10.0));
        let [hundredth, thousandth, longest] = f.slow.unwrap();
        // Thirty-seven of 3700, and four.
        let usual = 1000.0 / 60.0;
        assert!((hundredth - (450.0 + 34.0 * usual) / 37.0).abs() < 1e-2, "{hundredth}");
        assert!((thousandth - (450.0 + usual) / 4.0).abs() < 1e-2, "{thousandth}");
        assert_eq!((longest, f.last.len()), (300.0, COLUMNS));
        // One frame longer than a second is the last second's; and before the first there is nothing.
        assert_eq!(Figures::of_frames(2, &[5.0, 2000.0]).frame, Some(2000.0));
        let none = Figures::of_frames(0, &[]);
        assert!(none.frame.is_none() && none.slow.is_none() && none.last == [0.0; COLUMNS]);
    }

    #[test]
    fn a_frame_of_the_graph_stays_where_it_is() {
        let took = |n: u64| 10.0 + (n % 3000) as f32 / 100.0;
        let after = |all: u64| Figures::of_frames(all, &(all.saturating_sub(2500)..all).map(took).collect::<Vec<_>>());
        for all in [50, 7000, 7190] {
            let (before, now) = (after(all), after(all + 11));
            let changed: Vec<_> = (0..COLUMNS).filter(|&i| before.last[i] != now.last[i]).collect();
            let place = |n: u64| (n % COLUMNS as u64) as usize;
            let mut touched: Vec<_> = (all..all + 11 + FREE as u64).map(place).collect();
            touched.sort_unstable();
            assert!(changed.iter().all(|i| touched.contains(i)), "{all}: {changed:?}");
            assert!((all..all + 11).all(|n| now.last[place(n)] == took(n)), "{all}");
            assert!((all + 11..all + 11 + FREE as u64).all(|n| now.last[place(n)] == 0.0), "{all}");
        }
        assert_eq!(after(7000).last.iter().filter(|&&t| t > 0.0).count(), COLUMNS - FREE);
        // Untouched history pixels stay identical under Mark::Graph.
        let em = 22.5;
        let page_a = after(7000).page(true, true);
        let (gx, gy, gh) = page_a.marks.iter().find_map(|m| if let Mark::Graph { at, size, .. } = *m { Some((at[0], at[1], size[1])) } else { None }).unwrap();
        let ((size, a), (same, b)) = (super::super::paint::paint(&page_a, em).unwrap(), super::super::paint::paint(&after(7011).page(true, true), em).unwrap());
        assert_eq!(size, same);
        let [width, _] = size.map(|n| n as usize);
        let (top, bottom) = ((gy * em) as usize, ((gy + gh) * em) as usize);
        let differs = |x: &usize| (top..bottom).any(|y| a[y * width + x] != b[y * width + x]);
        let differ: Vec<_> = ((gx * em) as usize..width).filter(differs).collect();
        // Interpolated curve touches at most the updated slots plus their immediate neighbors.
        assert!(!differ.is_empty() && differ.len() <= 3 * (11 + FREE + 4), "{} of {width}: {differ:?}", differ.len());
    }

    #[test]
    fn only_what_is_known_has_a_line() {
        let mut f = Figures::of_frames(101, &[20.0; 100]);
        let short = f.page(false, true);
        assert_eq!(short.text(), ["50 FPS", "20.0 ms", "1% 50 FPS"]);
        let between = Figures { shown: Some(99.0), ..f.clone() };
        assert_eq!(between.page(false, true).text(), ["50 (99) FPS", "20.0 ms", "1% 50 FPS"]);
        assert_eq!(between.page(false, false).text(), ["50 (99) FPS"]);
        assert!(between.page(true, true).text().contains(&"50 (99) FPS"));
        let few = f.page(true, true);
        assert!(!few.text().iter().any(|t| ["GPU", "VRAM", "Latency"].iter().any(|of| t.contains(of))), "{:?}", few.text());
        f.delay = Some([24.13, 35.4]);
        f.maker = Some(["Ray Reconstruction".to_owned(), "2649 x 1109".to_owned()]);
        f.card = Some(97.4);
        f.card_memory = Some([11 << 30, 10 << 30]);
        f.processor = Some([41.6, 55.0]);
        f.memory = Some([13 << 30, 512 << 20]);
        let none_waiting = f.page(true, true);
        f.waiting = 12;
        let all = f.page(true, true);
        assert_eq!(all.size, none_waiting.size, "pipelines come and go too often for the panel to grow with them");
        for said in ["24.1 ms  (~35 ms)", "Ray Reconstruction", "2649 x 1109", "97%", "11.0 GB / 10.0 GB", "game 42%  sys 55%", "13.0 GB  (0.5 GB free)", "12 compiling"] {
            assert!(all.text().contains(&said), "{said}: {:?}", all.text());
        }
        assert!(all.size[1] > few.size[1]);
        let colour = |of: &str| all.marks.iter().find_map(|m| if let Mark::Words { text, how, .. } = m { (text == of).then_some(how.colour) } else { None });
        assert_eq!((colour("11.0 GB / 10.0 GB"), colour("13.0 GB  (0.5 GB free)")), (Some(BAD), Some(WARN)));
        assert_eq!(Figures::default().page(false, true).text(), ["- FPS", "- ms", "1% - FPS"]);
        Figures::default().page(true, true);
    }
}
