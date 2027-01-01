//! What each season is like: so many years of the mod's own seasons, without the game.
//! `cargo run --release --example seasons -- [years] [days in a season, 0: no seasons] [variance] [fair share] [light share]`

use std::collections::HashMap;

use WeatherEvolved::app::recap::counted_as;
use WeatherEvolved::app::report::Sort;
use WeatherEvolved::brain::{Engine, Fades, Holder, Kind, Look, LongSpells, SpellKind, SunnyBreaks, Tuning, Variance, Weather, hash};
use WeatherEvolved::heat::ByHour;
use WeatherEvolved::season::{First, Mood, Season, is_cold_front};

/// A day of the game's on the weather clock, and how often it is looked at the sky.
const DAY: i64 = 3_600;
const EVERY: i64 = 75;

/// One season as it was.
#[derive(Clone, Default)]
struct Was {
    season: usize,
    /// How much of the time there was each weather, and all of it.
    kinds: [f64; 24],
    looks: f64,
    /// Days with a storm or heavy rain, with rain, and with a hurricane.
    stormy: usize,
    rainy: usize,
    hurricanes: usize,
    /// How many tropical storms and hurricanes came. (One that is back within six in-game hours is the same.)
    tropics: [usize; 2],
    /// Storms that came out of the sun, and settled sunny weather behind a storm system.
    sudden: usize,
    /// Showers under an open sky.
    bright_showers: usize,
    /// Cold fronts, and the days of heat waves or late summer: how many, how much sun they had, how often there was
    /// a storm on the day behind them.
    fronts: usize,
    unlike: usize,
    unlike_looks: f64,
    unlike_sun: f64,
    unlike_storms: f64,
    broke: usize,
    /// How many of the days got as hot as 32 degrees, and as 34.
    hot: usize,
    hottest: usize,
    /// The same of the days that are unlike the rest at noon, and how many those are.
    unlike_days: usize,
    unlike_hot: usize,
    unlike_hottest: usize,
    /// How many days were mostly sunny, cloudy, rainy and stormy, as the recap in Weather+ counts them.
    sorts: [usize; 4],
    systems: usize,
    cleared: usize,
    /// How much of the time in a version of the season's own, and in each version.
    own: f64,
    versions: HashMap<Weather, f64>,
    unrest: f64,
    /// What Weather+ says it is known for.
    known: Vec<Mood>,
}

fn years(tuning: Tuning, seed: u64, many: i64, days: i64) -> Vec<Was> {
    let mut e = Engine::new(tuning, seed, Kind::ALL.to_vec());
    e.seasonal = Weather::versions().collect();
    e.in_game = Kind::ALL.into_iter().map(Weather::from).chain(Weather::versions()).collect();
    let storm = |k: Kind| k.is_stormy() || k == Kind::HeavyRain;
    let mut sky = (hash::SUNNY, hash::SUNNY, 0.0);
    let mut all = Vec::new();
    let (mut sunny, mut showers, mut spell) = (false, false, None);
    // Whether these are days unlike the rest, and how many looks ago the last ones ended, until a storm came.
    let (mut in_them, mut behind) = (false, None);
    let mut tropics = [i64::MIN / 2; 2];
    for season in 0..many * 4 {
        let mut was = Was::default();
        for day in 0..days {
            let (mut stormy, mut rainy, mut hurricane, mut warmest) = (false, false, false, 0.0_f32);
            let (mut unlike_day, mut kinds) = (false, Vec::new());
            for i in 0..DAY / EVERY {
                let clock_min = (1_000 + season * days + day) * DAY + i * EVERY;
                let holder = if e.held.is_some() { Holder::Us } else { Holder::Nobody };
                let (from, to, blend) = sky;
                let now_ms = (clock_min - 1_000 * DAY) as u64 * 2_000;
                let l = Look { now_ms, clock_min, busy: false, quiet: false, from, to, blend, holder, hour: e.hours.hour(clock_min) };
                e.tick(&l);
                e.plan_days(&l);
                sky = e.sky(now_ms).unwrap_or(sky);
                let Some(w) = e.current else { continue };
                let cycle = e.seasons_by_the_clock();
                was.season = cycle.map_or(0, |c| c.at(e.hours.game_min(clock_min), 1_440).season() as usize);
                if i == 0 {
                    was.known = cycle.map_or(Vec::new(), |c| c.known_for(e.hours.game_min(clock_min), 1_440));
                }
                let unlike = cycle.is_some_and(|c| c.unlike(e.hours.game_min(clock_min), 1_440).is_some());
                let share = e.partner.map_or(0.0, |p| p.share_at(clock_min) as f64);
                let parts = [Some((w, 1.0 - share)), e.partner.map(|p| (p.weather, share))];
                let mut sun = 0.0;
                for (w, share) in parts.into_iter().flatten() {
                    was.kinds[w.kind as usize] += share;
                    *was.versions.entry(w).or_default() += share;
                    was.own += if w.season().is_some() { share } else { 0.0 };
                    sun += if w.kind.is_fair() { share } else { 0.0 };
                    if share >= 0.35 {
                        stormy |= storm(w.kind);
                        rainy |= w.kind.is_wet();
                        hurricane |= w.kind == Kind::Hurricane;
                        if let Some(i) = [Kind::TropicalStorm, Kind::Hurricane].iter().position(|&k| k == w.kind) {
                            was.tropics[i] += (clock_min - tropics[i] > DAY / 4) as usize;
                            tropics[i] = clock_min;
                        }
                    }
                }
                was.looks += 1.0;
                was.unrest += e.unrest.now as f64;
                let storms = parts.into_iter().flatten().any(|(w, share)| storm(w.kind) && share > 0.1);
                was.sudden += (sunny && storms) as usize;
                sunny = sun > 0.6 && !storms;
                if (6..22).contains(&e.hours.hour(clock_min)) {
                    kinds.push((w.kind, 1));
                }
                was.unlike += (unlike && !in_them) as usize;
                unlike_day |= unlike && e.hours.hour(clock_min) == 14;
                behind = if unlike { None } else if in_them { Some(0) } else { behind.map(|n| n + 1).filter(|&n| n <= DAY / EVERY) };
                in_them = unlike;
                let storm_share: f64 = parts.into_iter().flatten().filter(|(w, _)| storm(w.kind)).map(|(_, share)| share).sum();
                if unlike {
                    was.unlike_looks += 1.0;
                    was.unlike_sun += sun;
                    was.unlike_storms += storm_share;
                }
                if behind.is_some() && storm_share >= 0.35 {
                    was.broke += 1;
                    behind = None;
                }
                let mix = e.partner.map(|p| (p.weather.hash, (p.share_at(clock_min) * 100.0) as u8));
                warmest = ByHour::new(w.hash, mix, 0, false).map_or(warmest, |by| warmest.max(by.at(e.hours.game_min(clock_min))));
                let shower = parts.into_iter().flatten().any(|(w, share)| w.kind.is_sun_shower() && share > 0.1);
                was.bright_showers += (shower && !showers) as usize;
                showers = shower;
                let now = e.spell.map(|s| (s.kind, s.start_min));
                if spell != now {
                    let kind = |s: Option<(SpellKind, i64)>| s.map(|s| s.0);
                    was.systems += (kind(spell) == Some(SpellKind::StormSystem)) as usize;
                    was.fronts += kind(spell).zip(kind(now)).is_some_and(|(a, b)| is_cold_front(Season::ALL[was.season], a, b)) as usize;
                    was.cleared += (kind(spell) == Some(SpellKind::StormSystem) && kind(now) == Some(SpellKind::LongSunny)) as usize;
                    spell = now;
                }
            }
            was.stormy += stormy as usize;
            was.rainy += rainy as usize;
            was.hurricanes += hurricane as usize;
            let sort = Sort::most(kinds.into_iter()).map(|(sort, _)| if hurricane { Sort::Hurricane } else { sort });
            was.sorts[sort.map_or(0, counted_as)] += 1;
            was.hot += (warmest >= 31.5) as usize;
            was.hottest += (warmest >= 33.5) as usize;
            was.unlike_days += unlike_day as usize;
            was.unlike_hot += (unlike_day && warmest >= 31.5) as usize;
            was.unlike_hottest += (unlike_day && warmest >= 33.5) as usize;
        }
        all.push(was);
    }
    all
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: u64| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (many, days) = (number(0, 40) as i64, number(1, 14));
    let variance = args.get(2).and_then(|v| Variance::parse(v)).unwrap_or(Variance::High);
    let (fair, light) = (number(3, 25), number(4, 20));
    let tuning = Tuning::new(variance, true, fair, (600, 5_400), false)
        .with_sun(light, SunnyBreaks::Normal)
        .with_long(LongSpells::Rare)
        .with_mixes(33)
        .with_fades(Fades::Varied);
    // (Without any, for a look at what they change: all of it is told as the winter then.)
    let tuning = if days == 0 { tuning } else { tuning.with_seasons(days as u32, First::Of(Season::Winter)) };
    let days = if days == 0 { 14 } else { days };
    let runs: Vec<_> = (0..4).map(|seed| std::thread::spawn(move || years(tuning, seed, many, days as i64))).collect();
    let all: Vec<Was> = runs.into_iter().flat_map(|run| run.join().unwrap()).collect();
    println!("{} years, seasons of {days} days, variance {}, {fair}% fair, {light}% light", many * 4, variance.name());
    // (An in-game day is two hours of play.)
    let hours = |i: usize, of: &[&Was]| (of.len() as u64 * days * 2) as f64 / of.iter().map(|w| w.tropics[i]).sum::<usize>() as f64;
    let tropics = |of: &[&Was]| format!("a tropical storm every {:.0} hours of play, a hurricane every {:.0}", hours(0, of), hours(1, of));
    println!("{}", tropics(&all.iter().collect::<Vec<_>>()));
    for season in Season::ALL {
        let of: Vec<&Was> = all.iter().filter(|w| w.season == season as usize).collect();
        let sum = |f: &dyn Fn(&Was) -> f64| of.iter().map(|w| f(w)).sum::<f64>();
        if of.is_empty() {
            continue;
        }
        let looks = sum(&|w| w.looks);
        let part = |is: &dyn Fn(Kind) -> bool| sum(&|w| Kind::ALL.iter().filter(|k| is(**k)).map(|&k| w.kinds[k as usize]).sum()) * 100.0 / looks;
        let spread = |f: &dyn Fn(&Was) -> usize| {
            let mut n: Vec<usize> = of.iter().map(|w| f(w)).collect();
            n.sort();
            [5, 10, 50, 90, 95].map(|p| n[n.len() * p / 100])
        };
        let each = |f: &dyn Fn(&Was) -> usize| sum(&|w| f(w) as f64) / of.len() as f64;
        println!("{:7} sun {:2.0}%  clouds and haze {:2.0}%  mist and fog {:2.0}%  overcast {:2.0}%  light rain {:2.0}%  rain {:2.0}%  storms {:4.1}%",
            season.name(),
            part(&|k| k.is_fair()),
            part(&|k| matches!(k, Kind::ScatteredClouds | Kind::Clouds | Kind::MixedSky | Kind::Haze)),
            part(&|k| matches!(k, Kind::Misty | Kind::Fog)),
            part(&|k| matches!(k, Kind::LightOvercast | Kind::Overcast | Kind::MixedHeavy | Kind::DarkOvercast)),
            part(&|k| matches!(k, Kind::Drizzle | Kind::ShowerClear | Kind::ShowerMixed | Kind::Shower)),
            part(&|k| matches!(k, Kind::Rain | Kind::HeavyRain)),
            part(&|k| k.is_stormy()));
        println!("        stormy days {:?}  rainy days {:?} (5, 10, 50, 90, 95 of 100 years); out of the sun {:.1}; showers under an open sky {:.1}; storm systems {:.1}, {:.1} with sunny days behind; a hurricane in {:.0}% of them; unrest {:.0}; own versions {:.0}%",
            spread(&|w| w.stormy), spread(&|w| w.rainy), each(&|w| w.sudden), each(&|w| w.bright_showers), each(&|w| w.systems), each(&|w| w.cleared),
            each(&|w| (w.hurricanes > 0) as usize) * 100.0, sum(&|w| w.unrest) / looks, sum(&|w| w.own) * 100.0 / looks);
        let [sunny, cloudy, rainy, stormy] = std::array::from_fn(|i| each(&|w| w.sorts[i]) * 14.0 / days as f64);
        println!("        of 14 days, by most of their time: sunny {sunny:.1}, cloudy {cloudy:.1}, rainy {rainy:.1}, stormy {stormy:.1}");
        println!("        {}", tropics(&of));
        let per = |f: &dyn Fn(&Was) -> f64, of: f64| if of > 0.0 { sum(f) / of } else { 0.0 };
        let (many, there) = (sum(&|w| w.unlike as f64), sum(&|w| w.unlike_looks));
        println!("        days of 32 degrees {:.1}, of 34 {:.1}; a cold front in {:.0}% of them; {:.2} times unlike the rest, {:.1} days each, sun {:.0}%, storms {:.1}% of it, a storm on the day behind {:.0}%, 32 degrees on {:.0}% of the days, 34 on {:.0}%",
            each(&|w| w.hot), each(&|w| w.hottest), each(&|w| (w.fronts > 0) as usize) * 100.0, each(&|w| w.unlike),
            per(&|w| w.unlike_looks, many) * EVERY as f64 / DAY as f64, per(&|w| w.unlike_sun, there) * 100.0, per(&|w| w.unlike_storms, there) * 100.0, per(&|w| w.broke as f64, many) * 100.0,
            per(&|w| w.unlike_hot as f64, sum(&|w| w.unlike_days as f64)) * 100.0, per(&|w| w.unlike_hottest as f64, sum(&|w| w.unlike_days as f64)) * 100.0);
    }
    println!("Versions of some sort, in hundredths of a percent of the time, and how much of its weather each is:");
    for season in Season::ALL {
        let of: Vec<&Was> = all.iter().filter(|w| w.season == season as usize).collect();
        let looks: f64 = of.iter().map(|w| w.looks).sum();
        let mut much: HashMap<(Kind, &str), f64> = HashMap::new();
        for (w, share) in of.iter().flat_map(|was| &was.versions) {
            *much.entry((w.kind, w.sort().map_or("", |s| s.name()))).or_default() += share * 10_000.0 / looks;
        }
        let mut much: Vec<_> = much.into_iter().filter(|((_, sort), _)| !sort.is_empty()).collect();
        much.sort_by(|a, b| b.1.total_cmp(&a.1));
        let all = |k: Kind| of.iter().map(|w| w.kinds[k as usize]).sum::<f64>() * 100.0 / looks;
        let told: Vec<String> = much.iter().map(|((k, sort), much)| format!("{} ({sort}) {much:.0} ({:.0}%)", k.name(), much / all(*k))).collect();
        println!("{:7} {}", season.name(), told.join(", "));
    }
    println!("What they are known for:");
    for season in Season::ALL {
        let of: Vec<&Was> = all.iter().filter(|w| w.season == season as usize).collect();
        let part = |many: usize| many as f64 * 100.0 / of.len().max(1) as f64;
        let [none, one, two] = [0, 1, 2].map(|n| part(of.iter().filter(|w| w.known.len() == n).count()));
        println!("{:7} nothing {none:.0}%, one thing {one:.0}%, two {two:.0}%", season.name());
        let time = |mood: Mood| of.iter().map(|w| mood.weathers().iter().map(|&k| w.kinds[k as usize]).sum::<f64>()).sum::<f64>() * 100.0 / of.iter().map(|w| w.looks).sum::<f64>();
        let usual: Vec<String> = Mood::ALL.into_iter().filter(|m| !m.weathers().is_empty()).map(|m| format!("{m:?} {:.1}%", time(m))).collect();
        println!("        the weathers of each, of the time of all of them: {}", usual.join(", "));
        for mood in Mood::ALL {
            let (is, others): (Vec<&Was>, Vec<&Was>) = of.iter().partition(|w| w.known.contains(&mood));
            if part(is.len()) < 1.0 {
                continue;
            }
            // How much there is of its own weathers, of sun, rain and storms, and how many cold fronts and hurricanes:
            // in those seasons, and in the others.
            let of = |all: &[&Was]| {
                let looks: f64 = all.iter().map(|w| w.looks).sum();
                let time = |is: &dyn Fn(Kind) -> bool| all.iter().map(|w| Kind::ALL.iter().filter(|k| is(**k)).map(|&k| w.kinds[k as usize]).sum::<f64>()).sum::<f64>() * 100.0 / looks;
                let each = |f: &dyn Fn(&Was) -> usize| all.iter().map(|w| f(w)).sum::<usize>() as f64 / all.len() as f64;
                let own = time(&|k| mood.weathers().contains(&k));
                [own, time(&Kind::is_fair), time(&|k| k.is_wet() && !k.is_stormy()), time(&Kind::is_stormy), each(&|w| w.fronts), each(&|w| w.tropics[1]), each(&|w| w.stormy)]
            };
            let names = ["its own weathers", "sun", "rain", "storms", "cold fronts", "hurricanes", "stormy days"];
            // (Some have no weathers of their own.)
            let told: Vec<String> = names.iter().zip(of(&is).into_iter().zip(of(&others))).skip(mood.weathers().is_empty() as usize)
                .map(|(what, (is, not))| format!("{what} {is:.1} ({not:.1})")).collect();
            println!("        {:9} {:2.0}%: {}", format!("{mood:?}"), part(is.len()), told.join(", "));
        }
    }
}
