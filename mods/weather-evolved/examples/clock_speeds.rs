//! Plays the weather by a game's clock that runs as it does in the game, faster and slower from hour to
//! hour and from day to day, and shows how long weathers and the changes between them take in play, and
//! how steady the hours are that were told.
//!
//! `cargo run --release --example clock_speeds -- [variance] [in-game days] [seed] [how much an hour differs from day to day, in percent]`

use WeatherEvolved::brain::{Engine, Fades, Holder, Kind, LongSpells, Look, Rng, SunnyBreaks, Tuning, Variance, WEATHER_MINUTES_PER_REAL_MINUTE, Weather, hash};
use WeatherEvolved::clock::{Hours, MINUTE_MS, WeatherClock};
use WeatherEvolved::phone::{Pace, hour_of};

/// Real ms from one tick to the next.
const TICK_MS: u64 = 100;

/// Real seconds: the least, a few of the shortest, the usual, the longest few, and how many there are.
fn spread(mut s: Vec<f64>, short: f64) -> String {
    s.sort_by(f64::total_cmp);
    let at = |share: f64| s[((s.len() - 1) as f64 * share) as usize] / 60.0;
    let under = s.iter().filter(|&&s| s < short).count() as f64 / s.len() as f64 * 100.0;
    format!(
        "shortest {:.1} min, one in ten under {:.1}, middle {:.1}, one in ten over {:.1}; {under:.1}% under {:.1} min (of {})",
        at(0.0),
        at(0.1),
        at(0.5),
        at(0.9),
        short / 60.0,
        s.len()
    )
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let variance = args.get(1).and_then(|v| Variance::parse(v)).unwrap_or(Variance::High);
    let days: i64 = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(60);
    let seed: u64 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(42);
    let differs = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(60u64) as f64 / 100.0;
    let speed = WEATHER_MINUTES_PER_REAL_MINUTE;
    let tuning = Tuning::new(variance, true, 25, (20 * speed, 180 * speed), false)
        .with_sun(20, SunnyBreaks::Normal)
        .with_long(LongSpells::Rare)
        .with_mixes(33)
        .with_fades(Fades::Varied);
    let mut e = Engine::new(tuning, seed, Kind::ALL.to_vec());
    e.seasonal = Weather::versions().collect();

    // The game's: as long as in-game minutes usually are at each hour, times something else each day,
    // which changes at some minute of the hour.
    let mut world = Rng::new(seed ^ 0xC10C);
    let usual = Pace::default();
    let mut draw = |hour: usize| {
        let x = world.below(2_001) as f64 / 1_000.0 - 1.0;
        (usual.minute_ms(hour) as f64 * (1.0 + differs).powf(x), world.below(60) as i64)
    };
    let start = 1_000 * 1_440 + 8 * 60;
    let (mut game_min, mut into, mut now, mut minute_ms, mut changes_at) = (start, 0.0, 0u64, draw(8).0, 0);
    let (mut clock, mut pace) = (WeatherClock::default(), Pace::default());
    clock.ms = 5_000_000;
    let mut hours: Option<Hours> = None;

    let mut told: Vec<(i64, Option<u32>)> = Vec::new();
    let (mut asked, mut moved) = (0, Vec::new());
    let mut promised: Vec<(i64, u32)> = Vec::new();
    let mut late: Vec<f64> = Vec::new();
    let (mut weathers, mut fades) = ([Vec::new(), Vec::new()], [Vec::new(), Vec::new()]);
    let (mut fading, mut played) = ([0u64; 2], [0u64; 2]);
    let (mut since, mut fade_since, mut shown_was, mut last_min) = (None::<(u64, usize)>, None::<(u64, usize)>, 0, 0);
    e.snap_next();
    while game_min < start + days * 1_440 {
        now += TICK_MS;
        into += TICK_MS as f64 / minute_ms;
        while into >= 1.0 {
            (into, game_min) = (into - 1.0, game_min + 1);
            if game_min % 60 == changes_at {
                (minute_ms, _) = draw(hour_of(game_min));
            }
            if game_min % 60 == 0 {
                (_, changes_at) = draw(hour_of(game_min));
            }
        }
        // As the mod does it.
        pace.watch(game_min, now, true);
        clock.tick(game_min, TICK_MS, &pace, speed, false);
        let h = hours.unwrap_or(Hours::new(game_min, clock.ms, speed, pace.by_hour())).with_pace(pace.by_hour());
        hours = Some(h);
        e.hours = h;
        let step_ms = 60_000 / speed;
        e.minute_ms = Some(step_ms * pace.now_ms(hour_of(game_min)) / MINUTE_MS);
        e.day_min = (pace.by_hour().iter().map(|&ms| ms as u64 * 60).sum::<u64>() / step_ms) as i64;
        let clock_min = clock.min();
        let holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
        let (from, to, blend) = e.sky(now).unwrap_or((hash::SUNNY, hash::SUNNY, 0.0));
        let l = Look { now_ms: now, clock_min, busy: false, quiet: false, from, to, blend, holder, hour: hour_of(game_min) as u32 };
        let (was, was_fading) = (e.current_end_min, e.blend.is_some());
        e.tick(&l);
        e.plan(&l, h.minutes(25.0), |m| h.hour(clock_min + m));

        let part = !(6..22).contains(&hour_of(game_min)) as usize;
        played[part] += TICK_MS;
        fading[part] += e.blend.is_some() as u64 * TICK_MS;
        if e.current_end_min != was {
            if let Some((at, part)) = since.replace((now, part)) {
                weathers[part].push((now - at) as f64 / 1_000.0);
            }
        }
        match (was_fading, e.blend.is_some()) {
            (false, true) => fade_since = Some((now, part)),
            (true, false) => fades[fade_since.unwrap().1].push((now - fade_since.unwrap().0) as f64 / 1_000.0),
            _ => {}
        }
        // The hours told for tomorrow: whether they came true, by when the sky turned.
        let shown = l.shown();
        if shown != shown_was {
            shown_was = shown;
            promised.retain(|p| p.0 > game_min - 180);
            if let Some(i) = promised.iter().position(|p| p.1 == shown && (p.0 - game_min).abs() < 180) {
                late.push((game_min - promised.remove(i).0) as f64);
            }
        }
        if game_min == last_min {
            continue;
        }
        last_min = game_min;
        let coming: Vec<(i64, Option<u32>)> =
            e.ahead(&l, h.minutes(24.0), step_ms, |m| h.hour(clock_min + m)).iter().map(|c| (h.game_min(c.from_min), c.weather)).filter(|c| c.0 > game_min + 1).collect();
        for (at, w) in told.iter().filter(|t| t.0 > game_min + 1) {
            asked += 1;
            if w.is_some() && !coming.contains(&(*at, *w)) {
                let to = coming.iter().filter(|c| c.1 == *w).map(|c| c.0 - at).min_by_key(|d| d.abs());
                moved.push((*at - game_min, to));
            }
        }
        promised.extend(coming.iter().filter(|c| !told.contains(c)).filter_map(|c| Some((c.0, c.1?))));
        told = coming;
    }

    println!("{variance:?}, {days} in-game days, {:.1} h of play; an in-game minute lasts {:?} ms by the hour", now as f64 / 3_600_000.0, pace.by_hour());
    for (part, name) in ["by day (6 to 22 h)", "by night"].into_iter().enumerate() {
        println!("{name}, {:.1} h of play:", played[part] as f64 / 3_600_000.0);
        println!("  a weather lasts: {}", spread(std::mem::take(&mut weathers[part]), 300.0));
        println!("  a change takes:  {}", spread(std::mem::take(&mut fades[part]), 149.0));
        println!("  the sky is changing {:.0}% of the time", fading[part] as f64 / played[part] as f64 * 100.0);
    }
    println!("hours told, looked at again a minute later: {asked}, of which {} had moved: {:?}", moved.len(), &moved[..moved.len().min(12)]);
    late.sort_by(f64::total_cmp);
    let within = |m: f64| late.iter().filter(|l| l.abs() <= m).count() as f64 / late.len() as f64 * 100.0;
    println!(
        "a weather told came within 2 in-game minutes: {:.1}%, 5: {:.1}%, 12: {:.1}%, 30: {:.1}% (of {}; from {} early to {} late)",
        within(2.0),
        within(5.0),
        within(12.0),
        within(30.0),
        late.len(),
        -late[0],
        late[late.len() - 1]
    );
}
