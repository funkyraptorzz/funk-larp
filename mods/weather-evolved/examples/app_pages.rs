//! Draws the pages of the mod's phone app, Weather+, as pictures of the phone's screen (no game is
//! started): `cargo run --release --example app_pages -- <folder> [it]`

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("The app is for PengVIn, on Linux.");
}

#[cfg(target_os = "linux")]
mod linux {
    use WeatherEvolved::app::alerts::{Alerts, Past, Told};
    use WeatherEvolved::app::draw::{Font, HEIGHT, WIDTH, tile};
    use WeatherEvolved::app::pages::{self, Art};
    use WeatherEvolved::app::outlook::Chances;
    use WeatherEvolved::app::recap::Diary;
    use WeatherEvolved::app::report::{DAY, DAYS, Report, Seasons, Sky, Span, Whose};
    use WeatherEvolved::app::words::Language;
    use WeatherEvolved::app::{Card, Page, Ui};
    use WeatherEvolved::brain::Kind::{self, *};
    use WeatherEvolved::brain::{Sort as Version, clock_minutes, joaat};
    use WeatherEvolved::config::Config;
    use WeatherEvolved::heat::{ByHour, Heat};
    use WeatherEvolved::moon::Moon;
    use WeatherEvolved::sun::Day;
    use WeatherEvolved::season::{Cycle, First, Mood, Season};

    type Part = (i64, Kind, Option<(Kind, u8)>, i32);

    /// The days after tomorrow in all of them, in minutes from its end.
    const LATER: [Part; 28] = [
        (0, Clouds, None, 25),
        (230, Overcast, Some((Drizzle, 30)), 24),
        (410, Shower, None, 24),
        (640, ScatteredClouds, None, 28),
        (870, Sunny, Some((ScatteredClouds, 35)), 31),
        (1_190, Clear, None, 27),
        (1_600, HighPressure, None, 25),
        (1_900, Sunny, None, 32),
        (2_500, Clear, None, 27),
        (2_900, Clouds, None, 24),
        (3_200, DarkOvercast, None, 26),
        (3_400, Thunderstorm, Some((HeavyRain, 40)), 24),
        (3_720, ThunderLightning, None, 23),
        (4_000, Rain, None, 24),
        (4_400, MixedHeavy, None, 23),
        (4_700, Overcast, None, 25),
        (4_900, LightOvercast, None, 27),
        (5_100, Shower, None, 25),
        (5_200, LightOvercast, None, 27),
        (5_500, Clouds, None, 24),
        (5_650, Clear, None, 22),
        (6_100, ScatteredClouds, None, 28),
        (6_600, Clouds, None, 26),
        (6_900, Clear, None, 23),
        (7_300, Shower, None, 25),
        (7_800, Rain, None, 24),
        (8_300, Overcast, None, 23),
        (8_600, Clouds, None, 23),
    ];
    /// How likely rain and storms are on them, and that they come as they are, in a steady week, in a usual one and
    /// in a restless one: about as the engine has them.
    const STEADY: [[f32; 3]; 6] = [[0.98, 0.02, 0.98], [0.04, 0.01, 0.96], [0.95, 0.91, 0.94], [0.92, 0.1, 0.91], [0.1, 0.03, 0.88], [0.89, 0.07, 0.84]];
    const USUAL: [[f32; 3]; 6] = [[0.93, 0.04, 0.92], [0.18, 0.09, 0.81], [0.79, 0.63, 0.66], [0.71, 0.24, 0.52], [0.48, 0.21, 0.41], [0.67, 0.29, 0.3]];
    const RESTLESS: [[f32; 3]; 6] = [[0.85, 0.05, 0.85], [0.31, 0.12, 0.66], [0.7, 0.42, 0.43], [0.58, 0.23, 0.3], [0.55, 0.19, 0.22], [0.6, 0.22, 0.14]];

    /// A report from `now` on (minutes of the day), with these weathers from so many minutes on.
    fn report(now: i64, parts: &[Part]) -> Report {
        in_a_week(USUAL, now, parts)
    }

    fn in_a_week(chances: [[f32; 3]; 6], now: i64, parts: &[Part]) -> Report {
        // 27 August 2019, a Tuesday.
        let now = clock_minutes(2019, 7, 27, 0, 0) + now;
        let over = (now.div_euclid(DAY) + 2) * DAY;
        let parts = parts.iter().filter(|p| now + p.0 < over).copied();
        let spans: Vec<Span> = parts
            .chain(LATER.map(|(min, kind, mix, t)| (over - now + min, kind, mix, t)))
            .map(|(min, kind, mix, t)| Span { from: now + min, play: min / 12, sky: Some(Sky { kind, mix, heat: Some(Heat::Now(t)), sorts: [None; 2] }), spell: None })
            .collect();
        let mut report = Report {
            language: Language::kept(),
            place: Some("Vice-Dale County".into()),
            now,
            astray: false,
            clock24: true,
            metric: true,
            sun: (6 * 60 + 50, 19 * 60 + 30),
            seasons: None,
            wind: Some(24),
            whose: Whose::Mod,
            sky: spans[0].sky.clone(),
            spans,
            end: over + (DAYS - 1) * DAY,
            later: Vec::new(),
            before: Vec::new(),
            retuned: 0,
            alerts: None,
            recap: None,
            // As the game has it.
            moon: Day::of((6 * 60 + 50, 19 * 60 + 30)).map(|sun| Moon { speed: 1.0, lean: 362.0, beside: 0.8, sway: 0.1, sways: 0.0, sun }),
        };
        report = in_season(report, Season::Summer, 10, 12);
        report.draw_the_line(over, Some(&chances.map(|[rain, storm, same]| Chances { rain, storm, hurricane: 0.0, same })));
        report
    }

    /// The same on that day of a season, in some year, with the sun's times then.
    fn in_season(mut r: Report, season: Season, day: i64, year: u64) -> Report {
        let cycle = Cycle::new(season, year, r.tomorrow() - day * DAY, 14, First::Chapter);
        r.seasons = Some(Seasons { cycle, sun: true, own: true, hurricanes: true });
        r.sun = cycle.sun_on(r.now, DAY);
        r.moon = r.moon.zip(Day::of(r.sun)).map(|(moon, sun)| Moon { sun, ..moon });
        r
    }

    /// The first year from this one on whose season is known for just this.
    fn known_for(season: Season, moods: &[Mood], from: u64) -> u64 {
        (from..).find(|&year| Cycle::new(season, year, 0, 14, First::Chapter).known_for(0, DAY) == moods).expect("a year")
    }

    /// The same on that day of a season, after one with these days, each of one weather and as warm.
    fn after(r: Report, (season, day, year): (Season, i64, u64), days: &[(Kind, i32)]) -> Report {
        let mut r = in_season(r, season, day, year);
        let cycle = &mut r.seasons.as_mut().expect("the seasons").cycle;
        (cycle.days, cycle.number) = (days.len() as u32, cycle.number.max(4));
        let mut text = format!("season = {} {}\n", cycle.number - 1, days.len());
        for (i, (kind, warm)) in days.iter().enumerate() {
            let wet = if kind.is_stormy() { "storm" } else if kind.is_wet() { "rain" } else { "dry" };
            // (The rain ends in the evening.)
            let (from, to) = (i as i64 * DAY, i as i64 * DAY + if kind.is_wet() { 19 * 60 } else { DAY });
            text += &format!("was = {from} {to} {kind:?} {wet} {} {warm}\n", warm - 9);
        }
        r.recap = Diary::parse(&text).recap(&r);
        r
    }

    /// The same with the temperatures of summer, which go with the hours.
    fn summer(mut r: Report, fahrenheit: bool) -> Report {
        let of = |k: Kind| {
            let name = match k {
                Sunny => "am_sunny_su",
                HighPressure => "am_highpressure_su",
                Clear => "am_clear_su",
                ScatteredClouds => "am_scattered_clouds_su",
                Clouds => "am_clouds_su",
                Haze => "am_haze_su",
                Thunderstorm => "am_thunder_storm_su",
                Fog => "am_fog",
                Rain | HeavyRain | TropicalStorm | Hurricane => "am_rain",
                _ => "am_shower_su",
            };
            joaat(name)
        };
        for sky in r.spans.iter_mut().filter_map(|s| s.sky.as_mut()) {
            sky.heat = ByHour::new(of(sky.kind), sky.mix.map(|(k, share)| (of(k), share)), 0, fahrenheit).map(Heat::ByHour);
        }
        r.sky = r.spans[0].sky.clone();
        r
    }

    pub fn main() {
        let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder for the pictures"));
        if std::env::args().nth(2).as_deref() == Some("it") {
            Language::Italian.keep();
        }
        std::fs::create_dir_all(&folder).expect("make the folder");
        let evening = [
            (0, Thunderstorm, Some((Thunder, 44)), 28),
            (30, Clouds, Some((Drizzle, 38)), 30),
            (79, ScatteredClouds, None, 31),
            (153, Clear, None, 26),
            (244, Clouds, Some((Haze, 15)), 24),
            (428, Clear, Some((Clouds, 43)), 29),
            (686, Clear, None, 26),
            (840, Overcast, None, 27),
            (971, Drizzle, Some((Thunder, 11)), 26),
            (1_132, Sunny, None, 29),
            (1_255, HighPressure, None, 28),
            (1_489, Sunny, None, 30),
            (1_700, Clear, None, 26),
        ];
        let storm = report(18 * 60 + 3, &evening);
        let [steady, restless] = [STEADY, RESTLESS].map(|week| in_a_week(week, 18 * 60 + 3, &evening));
        let hurricane = report(
            15 * 60 + 20,
            &[
                (0, DarkOvercast, None, 27),
                (55, Rain, Some((HeavyRain, 30)), 25),
                (160, Thunderstorm, None, 24),
                (300, TropicalStorm, None, 23),
                (1_010, Hurricane, None, 22),
                (1_130, HeavyRain, None, 22),
                (1_300, Overcast, None, 24),
            ],
        );
        let sunny = report(11 * 60 + 40, &[(0, Sunny, None, 31), (500, Clear, None, 27), (1_300, ScatteredClouds, Some((Sunny, 40)), 30), (1_700, Haze, None, 33)]);
        let night = report(23 * 60 + 12, &[(0, Clear, Some((Clouds, 25)), 22), (300, Fog, None, 20), (560, Sunny, None, 27), (1_100, ShowerMixed, None, 24)]);
        let rainy_night = report(60 + 5, &[(0, HeavyRain, None, 21), (90, Shower, Some((Clouds, 20)), 21), (1_500, Overcast, None, 20)]);
        let half = Report { clock24: false, metric: false, place: None, ..report(18 * 60 + 3, &evening) };
        let mission = Report { whose: Whose::Mission, sky: Some(Sky { kind: Rain, mix: None, heat: Some(Heat::Now(25)), sorts: [None; 2] }), spans: Vec::new(), ..report(18 * 60 + 3, &evening) };

        // Every kind, and two that came the day before.
        let samples = Alerts::samples(&storm);
        let told = |i: usize, ago: i64| Told { at: storm.now - ago, alert: samples[i].clone() };
        let past = |told: Vec<Told>| Some(Past { told, unseen: true });
        let alerts = Report { alerts: past(vec![told(0, 25), told(3, 190), told(7, 300), told(9, 660), told(6, 1_300), told(9, 660 + DAY)]), ..storm.clone() };
        let all = Report { alerts: past((0..samples.len()).map(|i| told(i, i as i64 * 41)).collect()), ..half.clone() };
        let no_alerts = Report { alerts: past(Vec::new()), ..storm.clone() };

        let warm = [&storm, &sunny, &night, &hurricane].map(|r| summer(r.clone(), false));
        let warm_half = summer(half.clone(), true);
        // One that goes through its phases, as the real one was then.
        let real = |mut r: Report| {
            r.moon = r.moon.map(|moon| Moon { speed: 0.966_117_8, lean: 90.0, beside: 0.5, sway: 0.0, ..moon });
            r
        };
        // The game's moon by day, in the evening, at midnight and in the morning, and the real one by day, up in the
        // evening, late in the night, and full.
        let on = |days: i64, hour: i64| {
            let mut r = report(hour * 60 + 12, &[(0, Clear, Some((Clouds, 25)), 22), (300, Sunny, None, 27), (1_100, Clear, None, 24)]);
            r.now += days * DAY;
            r.end += days * DAY;
            r.spans.iter_mut().for_each(|s| s.from += days * DAY);
            r.later.iter_mut().for_each(|d| d.from += days * DAY);
            in_season(r, Season::Summer, 10, 12)
        };
        let games = [on(9, 16), on(11, 21), on(11, 24), on(11, 29)];
        let moons = [on(9, 16), on(11, 21), on(-4, 22), on(-4, 26), on(18, 22), on(-4, 9)].map(real);
        // Days that have the rarer ones of the best moments: a storm and fog, sun between showers, a full moon
        // after a hot day, and a big one that comes up.
        let on_a_day = |days: i64, now: i64, parts: &[Part]| {
            let mut r = report(now, parts);
            [&mut r.now, &mut r.end].into_iter().for_each(|t| *t += days * DAY);
            r.spans.iter_mut().for_each(|s| s.from += days * DAY);
            in_season(r, Season::Summer, 10, 12)
        };
        let special = [
            on_a_day(0, 9 * 60, &[(0, Clouds, None, 29), (240, Thunderstorm, None, 24), (390, Clouds, None, 25), (420, ScatteredClouds, None, 28), (700, Fog, None, 21), (1_300, Sunny, None, 27)]),
            on_a_day(0, 6 * 60, &[(0, Rain, None, 23), (300, Sunny, None, 27), (420, Rain, None, 23), (900, Overcast, None, 22), (1_500, Rain, None, 22)]),
            real(on_a_day(17, 6 * 60, &[(0, Clear, None, 27), (90, Sunny, None, 34), (780, Clear, None, 27), (1_600, HighPressure, None, 29)])),
            real(on_a_day(21, 12 * 60, &[(0, Overcast, None, 27), (400, ScatteredClouds, None, 26), (900, Clear, None, 24), (1_200, Sunny, None, 28)])),
        ];
        // The rare ones: big clouds at sunset, a night in thick fog, and fog off the sea in the morning.
        let mut rare = on_a_day(0, 14 * 60, &[(0, ScatteredClouds, None, 29), (420, Clouds, None, 24), (540, Fog, None, 21), (780, Fog, None, 21), (1_100, Sunny, None, 27)]);
        for (span, sort) in [(0, Version::Building), (2, Version::Dense), (3, Version::Sea)] {
            rare.spans[span].sky.as_mut().unwrap().sorts[0] = Some(sort);
        }
        // A sandstorm: the hours before it, while it is there, and tomorrow with one.
        let dusty = |from: i64, first: i64| {
            let mut r = report(from, &[(0, Sunny, None, 34), (first, Haze, None, 33), (first + 250, Haze, None, 33), (first + 500, Clear, None, 28), (2_100, Haze, None, 32)]);
            [1, 4].into_iter().for_each(|i| r.spans[i].sky.as_mut().unwrap().sorts[0] = Some(Version::Dust));
            if first == 0 {
                r.spans.remove(0);
                r.sky = r.spans[0].sky.clone();
            }
            summer(r, false)
        };
        let dust = [dusty(8 * 60, 270), dusty(12 * 60 + 40, 0)];
        let first_days = in_season(storm.clone(), Season::Autumn, 14, 3);
        let two = Report { seasons: Some(Seasons { cycle: Cycle::new(Season::Spring, 1, storm.tomorrow() - 3 * DAY, 4, First::Chapter), sun: false, own: false, hurricanes: false }), ..storm.clone() };
        let seasons = [
            (Season::Winter, 7, &[Mood::Crisp][..]),
            (Season::Spring, 3, &[Mood::Showery, Mood::Sunny]),
            (Season::Summer, 10, &[Mood::Tropical, Mood::Electric]),
            (Season::Autumn, 12, &[Mood::Grey, Mood::Foggy]),
            (Season::Autumn, 4, &[]),
            // (The longest words of all.)
            (Season::Spring, 5, &[Mood::Dramatic, Mood::Showery]),
        ]
        .map(|(season, day, moods)| in_season(sunny.clone(), season, day, known_for(season, moods, 1)));
        let was = [
            (Sunny, 31), (Sunny, 33), (Clouds, 30), (Thunderstorm, 31), (Sunny, 33), (Rain, 28), (Sunny, 32), (Sunny, 34), (Thunder, 32), (ThunderLightning, 30),
            (Sunny, 34), (Hurricane, 27), (Shower, 28), (Clear, 32),
        ];
        let grey = [(Fog, 20), (Overcast, 21), (Rain, 19), (Sunny, 23), (Clouds, 22), (Clear, 24), (Drizzle, 20), (HeavyRain, 18), (Overcast, 20), (Rain, 19)];
        let foggy = [
            (Fog, 22), (Sunny, 27), (MixedSky, 26), (Rain, 23), (Misty, 24), (Thunder, 26), (Overcast, 23), (ScatteredClouds, 27), (Rain, 22), (Clear, 26),
            (Fog, 21), (ThunderLightning, 25), (Drizzle, 22), (Sunny, 28),
        ];
        let of = |days: &[(Kind, i32)], many: usize| -> Vec<(Kind, i32)> { days.iter().copied().cycle().take(many).collect() };
        let recaps = [
            after(sunny.clone(), (Season::Autumn, 1, 2), &was),
            after(half.clone(), (Season::Autumn, 2, 2), &was),
            after(sunny.clone(), (Season::Winter, 1, 3), &of(&grey, 14)),
            after(sunny.clone(), (Season::Spring, 3, 4), &of(&grey, 4)),
            after(sunny.clone(), (Season::Summer, 1, 5), &of(&grey, 30)),
            after(sunny.clone(), (Season::Autumn, 5, 6), &of(&was, 90)),
            after(sunny.clone(), (Season::Winter, 1, known_for(Season::Autumn, &[Mood::Foggy, Mood::Dramatic], 3) + 1), &foggy),
        ];
        let none = Report { seasons: None, sun: (6 * 60 + 50, 19 * 60 + 30), ..storm.clone() };
        let no_moon = Report { moon: None, ..storm.clone() };
        let at = |page, card| Ui { page, card, ..Ui::default() };
        let mut off = Config::default();
        off.alerts.on = false;
        let pages: [(&str, Option<&Report>, Ui); 105] = [
            ("now", Some(&storm), at(Page::Now, Card::Rain)),
            ("now-hours", Some(&storm), at(Page::Now, Card::Hours)),
            ("now-end", Some(&storm), at(Page::Now, Card::Days)),
            ("now-season", Some(&storm), at(Page::Now, Card::Season)),
            ("now-winter", Some(&seasons[0]), at(Page::Now, Card::Rain)),
            ("now-winter-season", Some(&seasons[0]), at(Page::Now, Card::Season)),
            ("now-spring-season", Some(&seasons[1]), at(Page::Now, Card::Season)),
            ("now-no-seasons", Some(&none), at(Page::Now, Card::Rain)),
            ("now-last-day", Some(&first_days), at(Page::Now, Card::Days)),
            ("now-short-seasons", Some(&two), at(Page::Now, Card::Season)),
            ("season-winter", Some(&seasons[0]), at(Page::Season, Card::Season)),
            ("season-spring", Some(&seasons[1]), at(Page::Season, Card::Season)),
            ("season-summer", Some(&seasons[2]), at(Page::Season, Card::Season)),
            ("season-autumn", Some(&seasons[3]), at(Page::Season, Card::Season)),
            ("season-like-most", Some(&seasons[4]), at(Page::Season, Card::Season)),
            ("season-long-words", Some(&seasons[5]), at(Page::Season, Card::Season)),
            ("season-short", Some(&two), at(Page::Season, Card::Season)),
            ("now-recap", Some(&recaps[0]), at(Page::Now, Card::Season)),
            ("season-recap", Some(&recaps[0]), Ui { scroll: 9_999.0, ..at(Page::Season, Card::Season) }),
            ("recap", Some(&recaps[0]), at(Page::Recap, Card::Season)),
            ("recap-end", Some(&recaps[0]), Ui { scroll: 9_999.0, ..at(Page::Recap, Card::Season) }),
            ("recap-fahrenheit", Some(&recaps[1]), Ui { scroll: 9_999.0, ..at(Page::Recap, Card::Season) }),
            ("recap-autumn", Some(&recaps[2]), at(Page::Recap, Card::Season)),
            ("recap-foggy", Some(&recaps[6]), at(Page::Recap, Card::Season)),
            ("recap-short", Some(&recaps[3]), at(Page::Recap, Card::Season)),
            ("recap-month", Some(&recaps[4]), at(Page::Recap, Card::Season)),
            ("recap-long", Some(&recaps[5]), at(Page::Recap, Card::Season)),
            ("recap-long-end", Some(&recaps[5]), Ui { scroll: 9_999.0, ..at(Page::Recap, Card::Season) }),
            ("days-last-day", Some(&first_days), at(Page::Days, Card::Days)),
            ("days-short-seasons", Some(&two), Ui { scroll: 9_999.0, ..at(Page::Days, Card::Days) }),
            ("rain", Some(&storm), at(Page::Rain, Card::Rain)),
            ("rain-end", Some(&storm), Ui { scroll: 9_999.0, ..at(Page::Rain, Card::Rain) }),
            ("hours", Some(&storm), at(Page::Hours, Card::Hours)),
            ("hours-end", Some(&storm), Ui { scroll: 9_999.0, ..at(Page::Hours, Card::Hours) }),
            ("days", Some(&storm), at(Page::Days, Card::Days)),
            ("days-hours", Some(&storm), Ui { scroll: 780.0, ..at(Page::Days, Card::Days) }),
            ("days-end", Some(&storm), Ui { scroll: 9_999.0, ..at(Page::Days, Card::Days) }),
            ("steady-days", Some(&steady), Ui { scroll: 9_999.0, ..at(Page::Days, Card::Days) }),
            ("steady-end", Some(&steady), at(Page::Now, Card::Days)),
            ("restless-days", Some(&restless), Ui { scroll: 9_999.0, ..at(Page::Days, Card::Days) }),
            ("restless-end", Some(&restless), at(Page::Now, Card::Days)),
            ("half-day-clock-days", Some(&half), Ui { scroll: 9_999.0, ..at(Page::Days, Card::Days) }),
            ("half-day-clock-end", Some(&half), at(Page::Now, Card::Days)),
            ("warning", Some(&hurricane), at(Page::Now, Card::Warning)),
            ("warning-rain", Some(&hurricane), at(Page::Now, Card::Rain)),
            ("sunny", Some(&sunny), at(Page::Now, Card::Rain)),
            ("sunny-rain", Some(&sunny), at(Page::Rain, Card::Rain)),
            ("night", Some(&night), at(Page::Now, Card::Rain)),
            ("night-rain", Some(&rainy_night), at(Page::Now, Card::Rain)),
            ("half-day-clock", Some(&half), at(Page::Now, Card::Rain)),
            ("half-day-clock-hours", Some(&half), at(Page::Now, Card::Hours)),
            ("half-day-clock-rain", Some(&half), at(Page::Rain, Card::Rain)),
            ("mission", Some(&mission), at(Page::Now, Card::Rain)),
            ("alerts", Some(&alerts), at(Page::Alerts, Card::Rain)),
            ("alerts-all", Some(&all), at(Page::Alerts, Card::Rain)),
            ("alerts-all-end", Some(&all), Ui { scroll: 9_999.0, ..at(Page::Alerts, Card::Rain) }),
            ("alerts-none", Some(&no_alerts), at(Page::Alerts, Card::Rain)),
            ("alerts-off", Some(&storm), at(Page::Alerts, Card::Rain)),
            ("temperature", Some(&warm[0]), at(Page::Temperature, Card::Rain)),
            ("temperature-end", Some(&warm[0]), Ui { scroll: 9_999.0, ..at(Page::Temperature, Card::Rain) }),
            ("temperature-sunny", Some(&warm[1]), at(Page::Temperature, Card::Rain)),
            ("temperature-night", Some(&warm[2]), at(Page::Temperature, Card::Rain)),
            ("half-day-clock-temperature", Some(&warm_half), at(Page::Temperature, Card::Rain)),
            ("sky", Some(&sunny), at(Page::Sky, Card::Rain)),
            ("sky-end", Some(&sunny), Ui { scroll: 9_999.0, ..at(Page::Sky, Card::Rain) }),
            ("sky-night", Some(&night), at(Page::Sky, Card::Rain)),
            ("sky-games-moon-day", Some(&games[0]), at(Page::Sky, Card::Rain)),
            ("sky-games-moon-evening", Some(&games[1]), at(Page::Sky, Card::Rain)),
            ("sky-games-moon-midnight", Some(&games[2]), at(Page::Sky, Card::Rain)),
            ("sky-games-moon-morning", Some(&games[3]), at(Page::Sky, Card::Rain)),
            ("sky-moon-day", Some(&moons[0]), at(Page::Sky, Card::Rain)),
            ("sky-moon-evening", Some(&moons[1]), at(Page::Sky, Card::Rain)),
            ("sky-moon-to-rise", Some(&moons[2]), at(Page::Sky, Card::Rain)),
            ("sky-moon-late", Some(&moons[3]), at(Page::Sky, Card::Rain)),
            ("sky-moon-full", Some(&moons[4]), at(Page::Sky, Card::Rain)),
            ("sky-moon-morning", Some(&moons[5]), at(Page::Sky, Card::Rain)),
            ("sky-no-moon", Some(&no_moon), at(Page::Sky, Card::Rain)),
            ("half-day-clock-sky", Some(&half), at(Page::Sky, Card::Rain)),
            ("moments", Some(&warm[1]), at(Page::Moments, Card::Rain)),
            ("moments-end", Some(&warm[1]), Ui { scroll: 9_999.0, ..at(Page::Moments, Card::Rain) }),
            ("moments-storm", Some(&special[0]), at(Page::Moments, Card::Rain)),
            ("moments-storm-end", Some(&special[0]), Ui { scroll: 9_999.0, ..at(Page::Moments, Card::Rain) }),
            ("moments-showers", Some(&special[1]), at(Page::Moments, Card::Rain)),
            ("moments-full-moon", Some(&special[2]), at(Page::Moments, Card::Rain)),
            ("moments-moonrise", Some(&special[3]), at(Page::Moments, Card::Rain)),
            ("moments-rare", Some(&rare), at(Page::Moments, Card::Rain)),
            ("sandstorm-to-come", Some(&dust[0]), at(Page::Now, Card::Rain)),
            ("sandstorm-hours", Some(&dust[0]), at(Page::Hours, Card::Hours)),
            ("sandstorm-moments", Some(&dust[0]), at(Page::Moments, Card::Rain)),
            ("sandstorm-now", Some(&dust[1]), at(Page::Now, Card::Rain)),
            ("sandstorm-days", Some(&dust[1]), at(Page::Days, Card::Days)),
            ("moments-grey", Some(&warm[3]), at(Page::Moments, Card::Rain)),
            ("moments-night", Some(&half), at(Page::Moments, Card::Rain)),
            ("moments-none", Some(&mission), at(Page::Moments, Card::Rain)),
            ("settings", Some(&storm), at(Page::Settings, Card::Rain)),
            ("settings-ask", Some(&storm), Ui { row: 2, asks: true, ..at(Page::Settings, Card::Rain) }),
            ("settings-new", Some(&sunny), Ui { row: 2, redrawn: true, ..at(Page::Settings, Card::Rain) }),
            ("settings-weather", Some(&storm), Ui { row: 5, ..at(Page::WeatherSettings, Card::Rain) }),
            ("settings-weather-end", Some(&sunny), Ui { row: 9, ..at(Page::WeatherSettings, Card::Rain) }),
            ("settings-weather-first", Some(&night), at(Page::WeatherSettings, Card::Rain)),
            ("settings-alerts", Some(&storm), Ui { row: 2, ..at(Page::AlertSettings, Card::Rain) }),
            ("settings-alerts-middle", Some(&half), Ui { row: 9, ..at(Page::AlertSettings, Card::Rain) }),
            ("settings-alerts-off", Some(&sunny), Ui { settings: off, ..at(Page::AlertSettings, Card::Rain) }),
            ("settings-unsaved", Some(&night), Ui { row: 19, unsaved: true, ..at(Page::AlertSettings, Card::Rain) }),
            ("not-running", None, Ui::default()),
        ];
        let mut art = Art::new().expect("the font");
        for (name, report, mut ui) in pages {
            let began = std::time::Instant::now();
            let picture = pages::draw(&mut art, report, &mut ui).expect("the page");
            let ms = began.elapsed().as_secs_f32() * 1_000.0;
            save(&folder.join(format!("{name}.png")), WIDTH, HEIGHT, picture.bytes());
            println!("{name}: {ms:.1} ms, down {} of {}", ui.scroll, ui.most);
        }
        let icon = tile(&Font::new().expect("the font"), 256).expect("the icon");
        save(&folder.join("icon.png"), 256, 256, &icon);
    }

    /// (Straight alpha, as the phone takes it.)
    fn save(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) {
        let mut map = tiny_skia::Pixmap::new(width, height).expect("a size");
        for (to, p) in map.pixels_mut().iter_mut().zip(rgba.as_chunks::<4>().0) {
            *to = tiny_skia::ColorU8::from_rgba(p[0], p[1], p[2], p[3]).premultiply();
        }
        map.save_png(path).expect("write the picture");
    }
}
