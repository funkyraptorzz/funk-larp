//! Each tick: look at the game, let the brain decide, do it.

use std::collections::{HashMap, VecDeque};
#[cfg(target_os = "linux")]
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::PathBuf;
use std::sync::Mutex;

#[cfg(target_os = "linux")]
use crate::app::report::{self, Report};
#[cfg(target_os = "linux")]
use crate::app::{place, sound::Sound, words::Language};
use crate::brain::{self, Act, Coming, GameClock, Holder, Kind, Look, Mission, MissionFlag, MissionWeather, PartOf, Season, SpellKind, Weather};
use crate::clock::{self, Follow, Hours, WeatherClock};
use crate::clouds::Clouds;
use crate::config::{Config, Tour as WhichTour};
use crate::fade::{Fade, Goal, Kept, Sky, shown};
use crate::game::{self, Back, Natives, bool_arg, f32_arg, id, u32_arg};
use crate::heat::{self, Heat};
use crate::left_sky::{self, Do, LeftSky, Phase};
use crate::moon;
use crate::names::Names;
use crate::phone::{MOST_HOURS, Pace, Question, hour_of};
use crate::rain::{self, RainFix};
use crate::schedule::{NEAR_MIN, Next, Schedule, Seen, Whose};
use crate::season;
use crate::skip::{self, Moved, Skips};
use crate::stand_in;
use crate::state::{self, State};
use crate::sun::{self, Sun};
use crate::{dlog, log, os};

/// The story-mission controller script: loaded while a story mission runs (VIper's finding), and in
/// free roam too (seen under PengVIn, with the mission flag off).
const MISSION_CONTROLLER: u32 = 0xB63F_E7D7;
const MISSION_CHECK_MS: u64 = 500;
/// While the scripts move the game's clock: was that a mission starting?
const MISSION_CHECK_SOON_MS: u64 = 100;
const DATA_CHECK_MS: u64 = 1_000;
/// How often the rain fix looks at the weather type table (a load makes it again).
const RAIN_CHECK_MS: u64 = 2_000;
/// After a mission, how often the season is checked (the mission may have changed it).
const SEASON_CHECK_MS: u64 = 10_000;
/// The chapter that the mod's seasons begin with is asked for once a second, until the game has been in sight for so long.
const CHAPTER_CHECK_MS: u64 = 1_000;
const CHAPTER_KNOWN_MS: u64 = 60_000;
/// A gap in the game timer longer than this (a pause, a load) doesn't count as play time.
const MAX_TICK_GAP_MS: u64 = 2_000;
/// A sky that has been in sight for longer than this isn't cut away as the weather comes in.
const LATE_MS: u64 = 1_000;
/// How often the weather is written to the state file (and at every change).
const STATE_SAVE_MS: u64 = 15_000;
/// How often the schedule is written again when nothing in it is new (its times are).
const SCHEDULE_MS: u64 = 15_000;
/// How often the game's settings for its clouds and its schedule are looked at, for the log.
const CLOUDS_MS: u64 = 60_000;
/// Development tour: the rain and storm types, each blended to and held for a while, with the rain
/// that reaches the camera measured.
const TOUR: &[&str] = &[
    "drizzle", "shower", "rain", "thunderstorm",
    "am_mixed_heavy", "am_drizzle", "am_shower_clear_sp", "am_shower_mixed_sp", "am_shower", "am_rain", "am_heavyrain",
    "am_thunder", "am_thunder_lightning", "am_thunder_storm", "am_tropical_storm", "am_hurricane", "am_rain_su",
    "am_heavyrain_su", "am_thunder_storm_su", "am_thunder_storm_au", "am_tropical_storm_au",
];
/// Another tour, through the cool, thin, thick and winter versions.
const TOUR_OF_VERSIONS: &[&str] = &[
    "am_highpressure_cool", "am_highpressure_w", "am_clear_cool", "am_clear_cool_su", "am_clear_cool_au", "am_clear_w",
    "am_sunny_w", "am_haze_cool", "am_haze_cool_su", "am_misty_w", "am_fog_w", "am_scattered_clouds_cool_au",
    "am_scattered_clouds_w", "am_mixed_cool_su", "am_mixed_w", "am_mixed_heavy_su", "am_mixed_heavy_au",
    "am_overcast_light", "am_overcast_bright_cool_su", "am_overcast_bright_w", "am_drizzle_w", "am_shower_w",
    "am_shower_thin_sp", "am_shower_thin_su", "am_shower_thin_au", "am_shower_thick_sp", "am_shower_thick_su",
    "am_shower_thick_au", "am_thunder_thick_su", "am_thunder_thick_au",
];
/// And one through the versions that came to the mod last.
const TOUR_OF_THE_NEWEST: &[&str] = &[
    "am_patchymist", "am_patchymist_w", "am_patchymist_sp", "am_patchymist_au", "am_veryfoggy", "am_veryfoggy_w",
    "am_veryfoggy_sp", "am_veryfoggy_au", "am_seafog", "am_seafog_w", "am_seafog_sp", "am_seafog_au", "am_veryhaze",
    "am_veryhaze_su", "am_convection", "am_convection_w", "am_convection_sp", "am_convection_su", "am_convection_au",
    "am_scattered_cool_clouds_su", "am_heavyshowera", "am_heavyshowera_su", "am_heavyshowera_au", "am_heavyshowerb",
    "am_heavyshowerb_su", "am_heavyshowerb_au", "am_shower_mixedh_sp", "am_shower_mixedh_su", "am_shower_mixedh_au",
    "am_highpressure_cooln_w", "am_highpressure_cooln_sp", "am_clear_cooln_w", "sandstorm",
];
/// How long the change to each takes, and how long each is up then: the rain and storm types long enough to
/// measure the rain, the versions only to be looked at.
const TOUR_MS: (u64, u64) = (15_000, 45_000);
const TOUR_OF_VERSIONS_MS: (u64, u64) = (5_000, 20_000);
/// How long the screen says which one it is.
const TOUR_SAYS_MS: u32 = 10_000;

/// The development tour's progress.
struct Tour {
    types: &'static [&'static str],
    blend_ms: u64,
    hold_ms: u64,
    step: usize,
    /// When this type's blend started (game timer ms), and the weather it started from.
    started: u64,
    from: u32,
    held: bool,
    /// The place in the type table of the last one it had held, which goes on while the next one comes up.
    last: Option<i32>,
    samples: Vec<f32>,
    results: Vec<(String, f32, f32)>,
}

impl Tour {
    /// On to the next one, or back to the one before.
    fn go(&mut self, on: bool) {
        self.step = if on { self.step + 1 } else { self.step.saturating_sub(1) };
        self.started = 0;
    }
}

pub struct Runtime {
    pub cfg: Config,
    pub n: Natives,
    pub eng: game::Engine,
    /// How the game spreads the clouds of a new weather, for the log.
    pub clouds: Option<Clouds>,
    /// The moon in the game's sky, for the phone's app.
    pub moon: moon::Watch,
    /// Sunrise and sunset, moved to those of the season.
    pub sun: Sun,
    last_clouds: u64,
    seed: u64,
    possible: bool,
    pub weather: Option<brain::Engine>,
    pub index: HashMap<Weather, i32>,
    /// All of them that the phone has an icon for, whatever the settings.
    there: There,
    /// The game's own names for them.
    names: Names,
    /// The season the game is kept on: the chapter reached's. It shows only where the mod has let go
    /// of the weather and a mission sets none.
    story_season: Option<Season>,
    data_ready: bool,
    last_data_check: u64,
    hold_by_engine: bool,
    clear_by_engine: bool,
    last_mission_check: u64,
    mission: Mission,
    /// The running mission has the weather (it set its own or cleared ours): the spells wait.
    mission_weather: MissionWeather,
    mission_busy: bool,
    /// The game's held type index when the engine last let go (the game may keep it a while).
    released: Option<i32>,
    mission_known: bool,
    mission_flag: MissionFlag,
    /// The mission flag as last logged.
    flag_logged: Option<bool>,
    /// Something else held a weather at the last tick.
    other_held: bool,
    /// Something else broke off a fade at the last tick.
    fade_broken: bool,
    /// A loading screen was up since the engine last had its say. A load clears the mod's hold and ends
    /// its fade: that is no mission's doing.
    loaded: bool,
    /// The mod's hold went that way, until it holds a weather again.
    lost_in_load: bool,
    /// Something else holds a weather outside a mission: said once until it lets go.
    other_hold_logged: bool,
    last_season_check: u64,
    /// The same for the chapter that the mod's seasons begin with, and since when the game is in sight with it.
    last_chapter_check: u64,
    chapter_in_sight: Option<u64>,
    last_status: u64,
    last_idle: Option<brain::Idle>,
    last_spell: Option<(SpellKind, i64)>,
    keys_down: [bool; 6],
    ticks: u64,
    first_tick_logged: bool,
    last_weather_logged: (u32, u32),
    bad_from_logged: bool,
    checked_from: Option<(u32, bool)>,
    /// The change the mod is stepping, or the mix it keeps up after one.
    fade: Option<Fade>,
    kept: Option<Kept>,
    /// The game's held type index since the mod's last mix came up: under it the hold is only there to
    /// tell who has the weather.
    held_under_mix: Option<i32>,
    mixes_given_up_logged: bool,
    tour: Option<Tour>,
    /// Lightning: how long until the next flash (real ms, of a sky that is all thunder), and when that
    /// was last counted.
    flash_in: Option<f32>,
    flash_counted: u64,
    last_rain_logged: f32,
    /// The weather of the mod's that is up (and the other one of a mix), and the rain at the camera since:
    /// added up, how often it was read, the most.
    rain_under: Option<(Weather, Option<Weather>)>,
    rain_seen: (f32, u32, f32),
    rain: RainFix,
    /// Whether the rain fix last made rain fall (free roam) or gave the presets back (a mission).
    rain_fixing: bool,
    last_rain_check: u64,
    rain_problem_logged: bool,
    /// The engine's count of blends something else broke off, as last logged.
    blends_broken_logged: u32,
    /// Something else's timed change (its type, how far) at the last look.
    timed_logged: Option<(u32, f32)>,
    /// Whether a script has let go of the weather slowly, at the last look.
    goes_back: Option<Back>,
    /// The sky a mission leaves.
    left_sky: LeftSky,
    /// The game's weather (from, to) and the index of the type it holds at the last look, and how many lines
    /// the log has on what missions made of them.
    sky_logged: (u32, u32, i32),
    sky_lines: u32,
    mixes_broken_logged: u32,
    last_clock_min: Option<i64>,
    /// The weather clock.
    clock: WeatherClock,
    /// Play time (ms) since the game started, and the game timer it was last counted at.
    play_ms: u64,
    last_timer: Option<u64>,
    /// The minute of the weather clock the weather was last planned at.
    last_plan: Option<i64>,
    state_path: Option<PathBuf>,
    /// The saved weather, until the engine starts and carries on from it.
    pending: Option<brain::Saved>,
    last_state_save: u64,
    /// The last tick's look, and the game's clock then (in-game minutes): the forecast goes on from
    /// there.
    last_look: Option<(Look, i64)>,
    /// The coming weathers as worked out last, and for which tick (its game timer).
    coming: Option<(u64, Vec<Coming>)>,
    forecast_logged: bool,
    /// The game's own forecasts, the first few, for the log.
    own_forecasts: Vec<String>,
    /// How far the clock that temperatures go by is ahead of the player's, in in-game minutes, and
    /// the in-game minute that was looked at: see `heat`.
    heat_ahead: Option<i64>,
    heat_looked: Option<i64>,
    /// The county the player is in, for the mod's own app.
    #[cfg(target_os = "linux")]
    place: crate::app::place::Place,
    #[cfg(target_os = "linux")]
    sounds: crate::app::sound::Sounds,
    /// The chances of the days that aren't sure.
    #[cfg(target_os = "linux")]
    outlook: crate::app::outlook::Outlook,
    /// What the app was last told, and the hours then: the weathers it had since are what there was
    /// ([`Report::remember`]).
    #[cfg(target_os = "linux")]
    reported: Option<(Report, Hours)>,
    /// The log has the phone's own words for the weathers.
    #[cfg(target_os = "linux")]
    words_logged: bool,
    /// How fast the game's own clock runs.
    pace: Pace,
    /// The time of day the plan has for each minute of the weather clock, once that is known.
    hours: Hours,
    hours_known: bool,
    /// The one before the game's clock stood still for so long that the weather goes on without it.
    hours_held: Option<Hours>,
    /// The plan as it was at each hour of the game's lately, and before each jump of its clock: a loaded
    /// save goes back there.
    left: VecDeque<Left>,
    /// The game's clock has jumped: so many in-game minutes ahead of the plan, and since when (game timer
    /// ms). The plan follows once that is where it stays.
    jumped: Option<(i64, u64)>,
    /// Since when the screen has been light (game timer ms).
    light: Option<u64>,
    /// The plan is from a version up to 1.0.0 and still to be taken over: how long it took in-game
    /// minutes to last ([`state::Time::ByPlay`]).
    by_play: Option<[u32; 24]>,
    /// Time skipped on the game's clock.
    skips: Skips,
    /// The schedule for people to read, its file, and when that was last written.
    schedule: Option<Schedule>,
    schedule_path: PathBuf,
    last_schedule: Option<u64>,
}

/// The weathers the game has: the kinds, their other versions (seasonal ones, cool, thin, thick), and the
/// kinds that come in those alone.
#[derive(Clone, Default)]
struct There {
    kinds: Vec<Kind>,
    seasonal: Vec<Weather>,
    seasonal_only: Vec<Kind>,
}

impl There {
    /// Those that come, with the other versions or without them.
    fn that_come(&self, seasonal: bool) -> There {
        if seasonal {
            return self.clone();
        }
        let general = |k: &Kind| !self.seasonal_only.contains(k);
        There { kinds: self.kinds.iter().copied().filter(general).collect(), ..There::default() }
    }

    /// Each of them in every version, the general ones first.
    fn all(&self) -> Vec<Weather> {
        let general = self.kinds.iter().filter(|k| !self.seasonal_only.contains(k));
        general.map(|&k| k.into()).chain(self.seasonal.iter().copied()).collect()
    }
}

/// The plan at some time, with the weather clock and its hours then.
struct Left {
    clock_ms: u64,
    hours: Hours,
    saved: brain::Saved,
}

/// The most lines a session's log has on the sky in missions: a script may set it without end.
const MOST_SKY_LINES: u32 = 300;

/// So many of those are kept, the latest ones: some days of the game's.
const MOST_LEFT: usize = 72;

/// Keeps one more, instead of those from about the same time of the game's.
fn remember(list: &mut VecDeque<Left>, one: Left, speed: u64) {
    let at = |l: &Left| l.hours.game_clock(l.clock_ms, speed);
    list.retain(|l| (at(l) - at(&one)).abs() >= skip::LEAST_MIN);
    list.push_back(one);
    if list.len() > MOST_LEFT {
        list.pop_front();
    }
}

/// Which of the plans kept has the weather of the time that the game's clock went to, by how many in-game minutes after
/// each that is (`from`), with the clock so many `ahead` of the plan there is. And whether a jump on went over that time.
fn plan_from(from: impl Iterator<Item = i64> + Clone, ahead: i64) -> Option<(usize, bool)> {
    let nearest = |fits: &dyn Fn(i64) -> bool| from.clone().enumerate().filter(|&(_, m)| fits(m)).min_by_key(|&(_, m)| (m < 0, m.abs())).map(|(i, _)| i);
    // (Rather from before that time: it has the weather that was there then, too.)
    let close = nearest(&|m| m.abs() <= clock::MOST_BACK && m.abs() < ahead.abs());
    close.map(|i| (i, false)).or_else(|| {
        // Back to hours that the clock had jumped over: the plan from before that jump has them. (Without that, the
        // plan would go on to the next day at that hour, and the season with it, on the same date.)
        let before = nearest(&|m| (0..=clock::MOST_ON).contains(&m)).filter(|_| ahead < -clock::MOST_BACK);
        before.map(|i| (i, true))
    })
}

/// Whether the plan goes along with a clock that has stood by its jump for so long (ms). `comes`: the screen has just become
/// light and nothing of the mod's is up, so the weather is to be there at once, before anybody sees another one.
fn follows(stood_ms: u64, comes: bool) -> bool {
    comes || stood_ms >= clock::SETTLED_MS
}

/// Game memory for the rain fix: guarded reads and an atomic swap.
struct GameMem;

impl rain::Mem for GameMem {
    fn u32(&self, addr: usize) -> Option<u32> {
        game::read(addr)
    }
    fn ptr(&self, addr: usize) -> Option<usize> {
        game::read(addr)
    }
    fn f32(&self, addr: usize) -> Option<f32> {
        game::read(addr)
    }
    fn swap(&mut self, addr: usize, old: usize, new: usize) -> bool {
        game::cas_ptr(addr, old, new)
    }
}

static RT: Mutex<Option<Runtime>> = Mutex::new(None);

/// Writes a file in one go: a reader sees the old one or the new one, never half of one.
pub(crate) fn write_whole(path: &std::path::Path, text: &str) -> bool {
    let tmp = path.with_added_extension("tmp");
    std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, path).is_ok()
}

/// What lies over the weather the game tells, for the log: a timed change of something else's.
fn under(timed: Option<(u32, f32)>, name: impl Fn(u32) -> String) -> String {
    timed.map_or_else(String::new, |(h, share)| format!(", with {:.0}% of {} over it", share * 100.0, name(h)))
}

fn hours(min: i64) -> String {
    format!("{}h{:02}", min.max(0) / 60, min.max(0) % 60)
}

impl Runtime {
    pub fn new(cfg: Config, n: Natives, eng: game::Engine, seed: u64) -> Runtime {
        Runtime {
            cfg,
            n,
            eng,
            seed,
            clouds: None,
            moon: moon::Watch::default(),
            sun: Sun::default(),
            last_clouds: 0,
            possible: false,
            weather: None,
            index: HashMap::new(),
            there: There::default(),
            names: Names::default(),
            story_season: None,
            data_ready: false,
            last_data_check: 0,
            hold_by_engine: false,
            clear_by_engine: false,
            last_mission_check: 0,
            mission: Mission::No,
            mission_weather: MissionWeather::default(),
            mission_busy: false,
            released: None,
            mission_known: false,
            mission_flag: MissionFlag::default(),
            flag_logged: Some(false),
            other_held: false,
            fade_broken: false,
            loaded: false,
            lost_in_load: false,
            other_hold_logged: false,
            last_season_check: 0,
            last_chapter_check: 0,
            chapter_in_sight: None,
            last_status: 0,
            last_idle: None,
            last_spell: None,
            keys_down: [false; 6],
            ticks: 0,
            first_tick_logged: false,
            last_weather_logged: (0, 0),
            bad_from_logged: false,
            checked_from: None,
            fade: None,
            kept: None,
            held_under_mix: None,
            mixes_given_up_logged: false,
            tour: None,
            flash_in: None,
            flash_counted: 0,
            last_rain_logged: -1.0,
            rain_under: None,
            rain_seen: (0.0, 0, 0.0),
            rain: RainFix::default(),
            rain_fixing: false,
            last_rain_check: 0,
            rain_problem_logged: false,
            blends_broken_logged: 0,
            timed_logged: None,
            goes_back: None,
            left_sky: LeftSky::default(),
            sky_logged: (0, 0, -1),
            sky_lines: 0,
            mixes_broken_logged: 0,
            last_clock_min: None,
            clock: WeatherClock::first(),
            play_ms: 0,
            last_timer: None,
            last_plan: None,
            state_path: None,
            pending: None,
            last_state_save: 0,
            last_look: None,
            coming: None,
            forecast_logged: false,
            own_forecasts: Vec::new(),
            heat_ahead: None,
            heat_looked: None,
            #[cfg(target_os = "linux")]
            place: Default::default(),
            #[cfg(target_os = "linux")]
            outlook: Default::default(),
            #[cfg(target_os = "linux")]
            reported: None,
            #[cfg(target_os = "linux")]
            sounds: Default::default(),
            #[cfg(target_os = "linux")]
            words_logged: false,
            pace: Pace::default(),
            hours: Hours::default(),
            hours_known: false,
            hours_held: None,
            left: VecDeque::new(),
            jumped: None,
            light: None,
            by_play: None,
            skips: Skips::default(),
            schedule: None,
            schedule_path: PathBuf::new(),
            last_schedule: None,
        }
    }

    /// Reads where the weather was when the game last ran (`path`, the state file), to carry on.
    pub fn load_state(&mut self, path: PathBuf) {
        match std::fs::read_to_string(&path).ok().map(|t| (state::parse(&t), t)) {
            Some((Some(s), t)) => {
                if s.speed.is_some_and(|was| was != self.speed()) {
                    log!("the weather clock ran at another speed then (dev = 1 does that): the plan keeps its hours, and the season its day");
                }
                let s = s.at_speed(self.speed());
                let no_plan = s.saved.planned.is_empty();
                self.clock.ms = s.weather_ms;
                self.pending = Some(s.saved);
                self.pace = s.pace;
                match s.time {
                    state::Time::Even(game_min) => {
                        self.hours = Hours::new(game_min, s.weather_ms, self.speed(), self.pace.by_hour());
                        self.hours_known = true;
                    }
                    state::Time::ByPlay(minutes) => self.by_play = Some(minutes),
                }
                log!("weather state found: carrying on where the weather was");
                if no_plan && t.contains("\nnext = ") {
                    log!("the weathers planned in it are no longer at the hours they were told for (a mistake of an earlier version): they are planned anew, this once");
                }
            }
            Some((None, _)) => log!("{} is not a state the mod wrote: the weather starts afresh", path.display()),
            None => log!("no weather state yet: the weather starts partway through a spell"),
        }
        if self.cfg.schedule {
            self.schedule = Some(Schedule::default());
            self.schedule_path = path.with_extension("schedule.txt");
            log!("the weather schedule, to read: {}", self.schedule_path.display());
        } else {
            // One from before it was turned off would go on saying what comes.
            let old = path.with_extension("schedule.txt");
            let _ = std::fs::rename(&old, old.with_extension("previous.txt"));
        }
        self.state_path = Some(path);
    }

    /// Writes where the weather is to the state file. With one weather forced all the time it stays as
    /// it is: the plan waits there until the spells are back.
    fn save_state(&mut self, now: u64) {
        self.last_state_save = now.max(1);
        // (An older version's plan stays in its file until it is taken over.)
        let weather = self.weather.as_ref().filter(|w| w.forced.is_none() && self.by_play.is_none());
        let (Some(path), Some(w)) = (self.state_path.as_ref(), weather) else { return };
        let time = state::Time::Even(self.hours.game_clock(self.clock.ms, self.speed()));
        let text = state::to_text(&State { weather_ms: self.clock.ms, speed: Some(self.speed()), time, saved: w.saved(), pace: self.pace });
        if !write_whole(path, &text) {
            dlog!("the weather state could not be written to {}", path.display());
        }
    }

    /// Whose weather the sky shows.
    fn whose(&self, shown: u32) -> Whose {
        match self.weather.as_ref() {
            _ if self.mission_busy => Whose::Mission,
            // (Halfway through the change to the mod's first one, the sky is still the one before.)
            Some(w) if w.held.is_some() || w.blend.is_some_and(|b| b.to.hash == shown || b.with.is_some_and(|x| x.0.hash == shown)) => {
                Whose::Mod(w.spell_kind())
            }
            _ => Whose::Game,
        }
    }

    /// Keeps the schedule and its file, at the last look. `moved`: the clock has just jumped, so the
    /// weather in the look is from before it; `skipped`: the mod's weather went along.
    fn keep_schedule(&mut self, moved: bool, skipped: bool) {
        let Some((look, game_min)) = self.last_look.filter(|_| self.weather.is_some()) else { return };
        let Some(mut schedule) = self.schedule.take() else { return };
        let seen = |weather: u32| {
            let whose = self.whose(weather);
            let part_of = match (whose, self.weather.as_ref()) {
                (Whose::Mod(_), Some(w)) => w.part_of(weather, look.now_ms),
                _ => PartOf::Unknown,
            };
            Seen { weather, part_of, whose }
        };
        schedule.see(game_min, skipped, (!moved && !look.quiet).then(|| seen(look.shown())));
        if let Some(m) = self.weather.as_ref().and_then(|w| w.mixing).filter(|_| !moved && !look.quiet) {
            schedule.mixed(look.sky(), [m.main.hash, m.with.hash]);
        }
        let due = schedule.news || self.last_schedule.is_none_or(|t| look.now_ms.wrapping_sub(t) >= SCHEDULE_MS);
        if due && !moved && !look.quiet {
            self.write_schedule(&mut schedule, &look, game_min);
        }
        self.schedule = Some(schedule);
    }

    fn write_schedule(&mut self, schedule: &mut Schedule, look: &Look, game_min: i64) {
        let coming: Option<Vec<Coming>> = self.look_ahead().map(<[Coming]>::to_vec);
        let coming: Option<Vec<Next>> = coming.map(|list| {
            let later = list.iter().filter(|c| c.from_min > look.clock_min);
            let next = later.filter_map(|c| {
                let at = self.hours.game_min(c.from_min).max(game_min);
                Some(Next { at, play: self.real(look.clock_min, c.from_min), weather: c.weather?, mix: c.mix, spell: c.spell })
            });
            next.collect()
        });
        // Only PengVIn's build can answer the app.
        #[cfg(target_os = "linux")]
        let app = self.cfg.phone_forecast || crate::app::host::is_there();
        #[cfg(not(target_os = "linux"))]
        let app = false;
        let text = schedule.text(coming.as_deref(), self.mission_busy, app);
        let path = &self.schedule_path;
        if self.last_schedule.is_none() {
            // The one from when the game last ran.
            let _ = std::fs::rename(path, path.with_extension("previous.txt"));
        }
        if !write_whole(path, &text) {
            dlog!("the weather schedule could not be written to {}", path.display());
        }
        schedule.news = false;
        self.last_schedule = Some(look.now_ms);
    }

    /// Weather minutes per real minute of play with the game's clock at its usual speed (twice as many with the development fast clock).
    fn speed(&self) -> u64 {
        brain::WEATHER_MINUTES_PER_REAL_MINUTE * if self.fast() { 2 } else { 1 }
    }

    /// The real minutes of play from one weather minute to another, about, in words.
    fn real(&self, from: i64, to: i64) -> String {
        let m = self.hours.play_min(from, to) / self.speed();
        if m >= 60 { format!("{}h{:02}", m / 60, m % 60) } else { format!("{m} min") }
    }

    /// Real ms of play since the last tick, by the game timer: none while not `counting` (the menus,
    /// a loading or dark screen) or paused.
    fn played(&mut self, now_ms: u64, counting: bool) -> u64 {
        let since = self.last_timer.replace(now_ms).map_or(0, |prev| now_ms.wrapping_sub(prev));
        let played = if counting && since <= MAX_TICK_GAP_MS { since } else { 0 };
        self.play_ms += played;
        played
    }

    /// What this build allows (before the game's data is loaded). `false`: nothing to do.
    pub fn prepare(&mut self) -> bool {
        self.hold_by_engine =
            self.eng.reset_forced_fn.is_some() && self.eng.set_now_persist_fn.is_some() && self.eng.index_fn.is_some();
        self.clear_by_engine = self.eng.clear_persist_fn.is_some();
        let can_step = self.n.has(id::SET_CURR_WEATHER_STATE) && self.n.has(id::GET_CURR_WEATHER_STATE);
        let can_hold = self.hold_by_engine || self.n.has(id::SET_WEATHER_TYPE);
        let can_clear = self.clear_by_engine || self.n.has(id::CLEAR_WEATHER_TYPE_PERSIST);
        // The game's blend stores the weather indices unchecked: every weather must be checked first.
        let can_check = self.eng.index_fn.is_some();
        let can_clock = [id::GET_CLOCK_MINUTES, id::GET_CLOCK_HOURS, id::GET_CLOCK_DAY_OF_MONTH, id::GET_CLOCK_MONTH, id::GET_CLOCK_YEAR]
            .iter()
            .all(|&i| self.n.has(i));
        log!(
            "holding the weather: {}; letting go: {}; who holds it: {}; weathers checkable: {}; game clock: {}",
            if self.n.has(id::SET_WEATHER_TYPE) { "script command" } else if can_hold { "engine" } else { "NOT POSSIBLE" },
            if self.n.has(id::CLEAR_WEATHER_TYPE_PERSIST) { "script command" } else if can_clear { "engine" } else { "NOT POSSIBLE" },
            if self.eng.persist.is_some() { "readable" } else { "not readable" },
            if can_check { "yes" } else { "no" },
            if can_clock { "readable" } else { "NOT READABLE" },
        );
        if !self.n.has(id::SET_SEASON_AND_CYCLE) || !self.n.has(id::GET_SEASON) || !self.n.has(id::GET_SEASON_CYCLE) {
            log!("season commands missing: the game stays on whatever season it is on");
        }
        if self.eng.threads.is_none() {
            log!("story missions can't be told apart in this build: the mod changes the weather in missions too");
        }
        self.possible = can_step && can_hold && can_clear && can_check && can_clock;
        if self.possible {
            log!(
                "weather spells: {}% fair, {}% light, the rest changeable or storm systems; sunny breaks {}; spells of {} to {} minutes of play; long spells {}; variance {}; fades {}; {}% of the weathers a mix{}",
                self.cfg.fair_share,
                self.cfg.light_share,
                self.cfg.sunny_breaks.name(),
                self.cfg.spell_minutes_min,
                self.cfg.spell_minutes_max,
                self.cfg.long_spells.name(),
                self.cfg.variance.name(),
                self.cfg.fades.name(),
                self.cfg.mixes,
                if self.fast() { "; DEVELOPMENT FAST CLOCK: the weather runs twice as fast" } else { "" }
            );
            log!(
                "seasons: {}",
                if self.cfg.seasons {
                    let (days, first) = (self.cfg.season_days, self.cfg.first_season.name());
                    format!("{days} in-game days each, first = {first}, sunrise and sunset {}", if self.cfg.sun_times { "by them" } else { "the game's own" })
                } else {
                    "none, the same odds all year".into()
                }
            );
        } else {
            log!("the mod can't run in this build (a command or engine function it needs is missing)");
        }
        self.possible
    }

    /// What the engine goes by of the settings.
    fn tuning(&self) -> brain::Tuning {
        let per = brain::WEATHER_MINUTES_PER_REAL_MINUTE;
        let c = &self.cfg;
        let tuning = brain::Tuning::new(c.variance, c.hurricanes, c.fair_share, (c.spell_minutes_min * per, c.spell_minutes_max * per), self.fast())
            .with_sun(c.light_share, c.sunny_breaks)
            .with_long(c.long_spells)
            .with_fades(c.fades)
            .with_mixes(c.mixes);
        if c.seasons { tuning.with_seasons(c.season_days, c.first_season) } else { tuning }
    }

    /// The player has changed settings on the phone.
    #[cfg(target_os = "linux")]
    fn set(&mut self, cfg: &Config) {
        self.cfg = *cfg;
        let (tuning, there) = (self.tuning(), self.there.that_come(cfg.seasonal));
        let Some(engine) = &mut self.weather else { return };
        engine.available = there.kinds;
        engine.retune(tuning, there.seasonal, there.seasonal_only);
        self.last_plan = None;
    }

    /// The player wants a new forecast.
    #[cfg(target_os = "linux")]
    fn redraw(&mut self) {
        // (What there was until now goes by the old forecast.)
        self.report();
        let Some(engine) = &mut self.weather else { return };
        engine.redraw();
        // (A save from before it doesn't bring the old one back.)
        self.left.clear();
        self.last_plan = None;
        log!("a new forecast, as asked for on the phone: all that comes after the weather now is drawn anew");
    }

    fn fast(&self) -> bool {
        self.cfg.dev && self.cfg.dev_fast
    }

    fn season(&mut self) -> (u32, u32) {
        season_of(&mut self.n)
    }

    /// Once the game's weather data is loaded: which weathers it has; the engine starts.
    fn resolve_data(&mut self, now: u64) {
        if self.data_ready || now.wrapping_sub(self.last_data_check) < DATA_CHECK_MS && self.last_data_check != 0 {
            return;
        }
        self.last_data_check = now.max(1);
        let types = self.eng.weather_types();
        if types.is_empty() || self.eng.weather_index(Kind::Sunny.hash()).is_none() && self.eng.weather_index(Kind::Clear.hash()).is_none() {
            return; // not loaded yet
        }
        let (season, cycle) = self.season();
        if season == 0 && self.n.has(id::GET_SEASON) {
            return; // the season isn't loaded yet either
        }
        self.data_ready = true;
        let names: Vec<String> = types.iter().map(|&h| format!("{} ({h:#010x})", brain::hash_name(h))).collect();
        log!("the game's weather is loaded: {} types: {}", types.len(), names.join(", "));
        // (The number of each part is its name; one of the others is its day of the year, which may be what the
        // game has its sunrise and sunset from.)
        for (season, parts) in self.eng.season_records() {
            let parts: Vec<String> = parts.iter().map(|p| p.map(|v| format!("{v:x}")).join(" ")).collect();
            log!("the game's {} has {} parts: {}", brain::season_name(season, 0).split(' ').next().unwrap_or("?"), parts.len(), parts.join(" / "));
        }
        if self.cfg.dev {
            let presets = self.eng.sky_presets();
            let mut groups: Vec<(usize, Vec<String>)> = Vec::new();
            for (i, (h, p)) in presets.iter().enumerate() {
                let n = brain::hash_name(*h);
                let label = format!("#{i} {n}");
                match groups.iter_mut().find(|(gp, _)| gp == p) {
                    Some((_, v)) => v.push(label),
                    None => groups.push((*p, vec![label])),
                }
            }
            let rain_preset = presets.get(36).map(|x| x.1);
            log!("sky presets: {} weather types share {} presets", presets.len(), groups.len());
            for (gi, (p, v)) in groups.iter().enumerate() {
                log!("  preset {gi}{}: {}", if Some(*p) == rain_preset { " (am_rain's)" } else { "" }, v.join(", "));
            }
        }
        // The season of the chapter the save has reached, while nothing holds the weather yet.
        self.story_season = self.chapter_season(season, cycle);
        log!(
            "the save is on {} ({season:#010x}/{cycle:#010x}); its chapter's season: {}",
            brain::season_name(season, cycle),
            self.story_season.map_or("none yet (no chapter reached): left as it is", |s| s.name)
        );
        self.ensure_story_season();
        let mut available = Vec::new();
        for k in Kind::ALL {
            if let Some(i) = self.eng.weather_index(k.hash()) {
                self.index.insert(k.into(), i);
                available.push(k);
            }
        }
        let mut seasonal = Vec::new();
        for w in Weather::versions() {
            if let Some(i) = self.eng.weather_index(w.hash) {
                self.index.insert(w, i);
                seasonal.push(w);
            }
        }
        for w in available.iter().map(|&k| Weather::from(k)).chain(seasonal.iter().copied()) {
            if let Some(&theirs) = self.index.get(&w).and_then(|&i| types.get(usize::try_from(i).ok()?)) {
                self.names.learn(w.hash, theirs);
            }
        }
        let others: Vec<String> = self.names.others().map(|(ours, theirs)| format!("{} = {}", brain::hash_name(ours), brain::hash_name(theirs))).collect();
        log!("other names the game has for them: {}", if others.is_empty() { "none".into() } else { others.join(", ") });
        #[cfg(target_os = "linux")]
        self.language();
        let bare = self.without_icon(available.iter().map(|&k| Weather::from(k)).chain(seasonal.iter().copied()));
        seasonal.retain(|w| !bare.contains(w));
        let seasonal_only: Vec<Kind> = available.iter().copied().filter(|&k| bare.contains(&k.into())).collect();
        available.retain(|k| !seasonal_only.contains(k) || seasonal.iter().any(|w| w.kind == *k));
        self.there = There { kinds: available, seasonal, seasonal_only };
        let There { kinds: available, seasonal, seasonal_only } = self.there.that_come(self.cfg.seasonal);
        let missing: Vec<&str> = Kind::ALL.iter().filter(|k| !available.contains(k)).map(|k| k.name()).collect();
        log!(
            "weathers the mod can use: {}{}",
            available.iter().map(|k| k.name()).collect::<Vec<_>>().join(", "),
            if missing.is_empty() { String::new() } else { format!("; not in this game: {}", missing.join(", ")) }
        );
        let names: Vec<String> = seasonal.iter().map(|w| w.name()).collect();
        log!("other versions of them that come too, {}: {}", names.len(), if names.is_empty() { "none".into() } else { names.join(", ") });
        let missing: Vec<String> = Weather::versions().filter(|w| !self.index.contains_key(w)).map(|w| w.name()).collect();
        if !missing.is_empty() {
            log!("versions of them that this game hasn't got: {}", missing.join(", "));
        }
        if available.iter().filter(|k| !k.is_fair()).count() >= 3 {
            let mut engine = brain::Engine::new(self.tuning(), self.seed, available);
            (engine.seasonal, engine.seasonal_only, engine.hours) = (seasonal, seasonal_only, self.hours);
            engine.chapter = self.story_season.and_then(|s| season::Season::of_game(s.season));
            engine.in_game = self.there.all();
            let clock_min = self.clock.min();
            if let Some(saved) = self.pending.take() {
                let (planned, changed) = (saved.planned.len(), saved.settings != engine.settings());
                let sure = saved.sure_min.map_or(planned, |min| saved.planned.iter().filter(|p| p.start_min < min).count());
                if engine.restore(saved, clock_min) {
                    let spell = engine.spell.unwrap();
                    log!(
                        "carrying on: {} ({} left){}",
                        spell.kind.name(),
                        self.real(clock_min, spell.end_min),
                        engine.name(clock_min).map_or(String::new(), |name| format!(
                            ", {name} ({} left)",
                            self.real(clock_min, engine.current_end_min)
                        ))
                    );
                    let kept = engine.planned.len();
                    log!(
                        "the weathers planned stay: {kept}{}",
                        match (kept < planned, changed) {
                            (false, false) => "",
                            (false, true) => ". The settings have changed (or the mod has): that counts for the weathers planned after them",
                            (true, true) if kept >= sure => ", those that are sure. The settings have changed (or the mod has): the draft of the days after them is drawn anew",
                            (true, _) => ". This game doesn't have the next one, and new ones follow",
                        }
                    );
                } else {
                    log!("the saved weather is over, or this game doesn't have it: a new spell starts");
                }
            }
            // Coming in: the weather is there at once (a new spell starts partway through).
            engine.snap_next();
            if let Some((k, partner)) = self.cfg.force {
                let name = partner.map_or_else(|| k.name(), |p| brain::mix_name(&k.name(), &p.weather.name(), p.share_at(0)));
                if self.index.contains_key(&k) && partner.is_none_or(|p| self.index.contains_key(&p.weather)) {
                    (engine.forced, engine.forced_partner) = (Some(k), partner);
                    log!("force = {name}: holding it all the time instead of the spells");
                } else {
                    log!("force = {name}: not in this game, the spells run instead");
                }
            }
            self.weather = Some(engine);
            log!("weather spells: running");
            let tour = match self.cfg.dev_tour {
                Some(WhichTour::Rain) if self.cfg.dev && self.eng.rain.is_some() => Some((TOUR, TOUR_MS)),
                Some(WhichTour::New) if self.cfg.dev => Some((TOUR_OF_THE_NEWEST, TOUR_OF_VERSIONS_MS)),
                Some(WhichTour::Versions) if self.cfg.dev => Some((TOUR_OF_VERSIONS, TOUR_OF_VERSIONS_MS)),
                _ => None,
            };
            if let Some((types, (blend_ms, hold_ms))) = tour {
                let (samples, results) = (Vec::new(), Vec::new());
                self.tour = Some(Tour { types, blend_ms, hold_ms, step: 0, started: 0, from: 0, held: false, last: None, samples, results });
                log!(
                    "TOUR: {} types, each blended to and held {} s while the rain at the camera is measured (about {} minutes). \
                     Stay outside in free roam. The spells start after it.",
                    types.len(),
                    hold_ms / 1000,
                    (types.len() as u64 * (blend_ms + hold_ms)).div_ceil(60_000)
                );
            }
        } else {
            log!("weather spells: OFF (fewer than three usable weathers)");
        }
    }

    /// Which of these weathers can't come, as the phone has no icon for them, by day or by night: its home screen
    /// and its Weather app go by the weather there is. Where the scripts' look-ups are watched, another version
    /// stands in for what one lacks ([`stand_in`]), and it comes. The log gets what icon each has. None of them
    /// where it can't be asked, or where most would be left out: then it isn't the weathers that are wrong.
    fn without_icon(&mut self, all: impl Iterator<Item = Weather>) -> Vec<Weather> {
        const WHAT: [&str; stand_in::LOOKUPS.len()] = ["icon", "icon by night", "background", "words", "temperature"];
        let mut known: Vec<stand_in::Known> = Vec::new();
        for w in all {
            let args = [u32_arg(w.hash), bool_arg(false)];
            let has = stand_in::LOOKUPS.map(|lookup| {
                let n = if lookup == id::GET_WEATHER_TYPE_TEMPERATURE { 2 } else { 1 };
                // SAFETY: on a script's thread; (u32 weather) -> u64, and (u32 weather, bool in the player's
                // unit) -> f32: lookups, of a weather the game has.
                unsafe { self.n.ask(lookup, &args[..n]) }.map(|r| r[0])
            });
            if has[0].is_none() || has[1].is_none() {
                return Vec::new();
            }
            known.push((w, has.map(|v| v.unwrap_or(1))));
        }
        let mut icons = Vec::<((u64, u64), Vec<String>)>::new();
        let (bare, others): (Vec<_>, Vec<_>) = known.iter().copied().partition(|(_, has)| has[0] == 0 || has[1] == 0);
        for (w, has) in &others {
            match icons.iter_mut().find(|(icon, _)| *icon == (has[0], has[1])) {
                Some((_, names)) => names.push(w.name()),
                None => icons.push(((has[0], has[1]), vec![w.name()])),
            }
        }
        let list: Vec<String> = icons.iter().map(|((day, night), names)| format!("{day:#x}/{night:#x} {}", names.join(", "))).collect();
        log!("the phone's icons for them, by day/by night: {}", if list.is_empty() { "none".into() } else { list.join("; ") });
        let names = |list: &[Weather]| list.iter().map(|w| w.name()).collect::<Vec<_>>().join(", ");
        let mut bare: Vec<Weather> = bare.iter().map(|b| b.0).collect();
        if !bare.is_empty() && bare.len() >= others.len() {
            log!("the phone has no icon for {}: too many to leave out, so they come all the same", names(&bare));
            return Vec::new();
        }
        let mut stand_ins = Vec::new();
        for &(w, has) in &known {
            let lacks: Vec<usize> = (0..has.len()).filter(|&i| has[i] == 0).collect();
            let by: Vec<Option<Weather>> = lacks.iter().map(|&i| stand_in::find(w, i, &known)).collect();
            if lacks.is_empty() {
                continue;
            }
            let what = lacks.iter().map(|&i| WHAT[i]).collect::<Vec<_>>().join(", no ");
            let said = match by.iter().flatten().next().filter(|_| os::lookups_watched()) {
                Some(v) => {
                    bare.retain(|b| *b != w || lacks.iter().zip(&by).any(|(&i, by)| i < 2 && by.is_none()));
                    format!("{} stands in for that", v.name())
                }
                None => "and nothing stands in for that".into(),
            };
            log!("the phone has no {what} for {}: {said}", w.name());
            for (&i, by) in lacks.iter().zip(&by) {
                let lookup = stand_in::LOOKUPS[i];
                stand_ins.extend(by.map(|by| stand_in::StandIn { lookup, weather: self.names.theirs(w.hash), by: self.names.theirs(by.hash) }));
            }
        }
        stand_in::set(stand_ins);
        if !bare.is_empty() {
            log!("left out, as the phone has no icon for them: {}", names(&bare));
        }
        bare
    }

    // --- Reading the game --------------------------------------------------------------------------

    fn now_ms(&mut self) -> u64 {
        // SAFETY: on the tick (a game script thread); no arguments.
        match unsafe { self.n.u32(id::GET_GAME_TIMER, &[]) } {
            Some(t) => t as u64,
            None => os::ticks_ms(),
        }
    }

    /// The game's clock in in-game minutes.
    fn game_clock(&mut self) -> i64 {
        // SAFETY: no arguments.
        game::clock(|i| unsafe { self.n.u32(i, &[]) }).unwrap_or(0)
    }

    /// The game's clock (in-game minutes) as the weather goes by it, and what moved it, once that
    /// is known: until then a move by the scripts is left out.
    fn watch_clock(&mut self, now: u64, quiet: bool) -> (i64, Option<Moved>) {
        let mut noted = skip::noted();
        let mut game_min = self.game_clock();
        if let Some(more) = skip::noted() {
            // Moved while it was read.
            noted = Some(noted.unwrap_or(0) + more);
            game_min = self.game_clock();
        }
        let mut loading = false;
        if noted.is_some() {
            self.last_mission_check = 0; // has a mission just started? The next tick looks
        }
        if noted.is_some() || self.skips.moving() {
            // SAFETY: no arguments.
            loading = unsafe { self.n.bool(id::GET_IS_LOADING_SCREEN_ACTIVE) }.unwrap_or(false);
        }
        let moved = self.skips.tick(noted, now, self.mission == Mission::Yes, loading, quiet);
        (game_min - self.skips.ahead(), moved)
    }

    /// The scripts have moved the game's clock. If the player skipped the time
    /// (slept), the weather and its clock go along, to where the forecast had them for this hour:
    /// at once if the screen was dark until now. Whether they did.
    fn clock_moved(&mut self, moved: Moved, look: &mut Look) -> bool {
        // (Not before the mod's weather is up: starting the game sets the clock too.)
        let up = self.weather.as_ref().is_some_and(|w| w.idle == brain::Idle::Running && w.is_up());
        // Just after a mission it isn't up either, but it will be: then it is the weather of the new time.
        let soon = self.weather.as_ref().is_some_and(|w| w.idle == brain::Idle::Settling);
        let stays = match moved {
            Moved::Skipped(_) if self.tour.is_some() => return false,
            Moved::Skipped(_) if !up && !soon => "the mod doesn't have the weather",
            Moved::Skipped(_) => "",
            Moved::Mission(_) => "a mission did it",
            Moved::Loading(_) => "behind a loading screen",
            Moved::Set(_) => "that is no sleep",
        };
        let (Moved::Skipped(m) | Moved::Mission(m) | Moved::Loading(m) | Moved::Set(m)) = moved;
        let by = format!("{}{}", if m < 0 { "-" } else { "" }, hours(m.abs()));
        let speed = self.speed();
        let Some(w) = self.weather.as_mut().filter(|_| stays.is_empty()) else {
            if m.abs() >= skip::LEAST_MIN {
                log!("the game's scripts moved its clock by {by}: not taken for sleep ({stays})");
            }
            return false;
        };
        let (from, hours) = (look.clock_min, self.hours);
        remember(&mut self.left, Left { clock_ms: self.clock.ms, hours, saved: w.saved() }, speed);
        self.clock.skip(m, speed);
        let minutes = self.clock.min() - from;
        let before = w.name(from);
        let dark = self.last_look.is_some_and(|(l, _)| l.quiet);
        let act = if up { w.skip(&Look { quiet: dark, ..*look }, minutes, |m| hours.hour(from + m)) } else { Act::Nothing };
        look.clock_min += minutes;
        let after = w.name(look.clock_min);
        self.coming = None;
        let name = |w: Option<String>| w.unwrap_or("-".into());
        log!("{by} of game time skipped (sleep?): the weather goes on by {} of play, {} -> {}", self.real(from, look.clock_min), name(before), name(after));
        self.apply(act);
        self.log_spell(look);
        self.save_state(look.now_ms);
        true
    }

    /// The weather clock goes on with the game's (`game_min`), which is timed for it. `counting`:
    /// play time counts now, `played` ms of it since the last tick.
    /// `comes`: as for [`follows`].
    fn run_the_clocks(&mut self, look: &Look, game_min: i64, played: u64, counting: bool, comes: bool) {
        // Missions hold the clock, slow it down and set it. That says nothing about how fast it runs.
        let mission = self.mission_busy || self.mission == Mission::Yes;
        self.pace.watch(game_min, self.play_ms, counting && !mission && !self.skips.moving());
        if self.weather.is_none() {
            return;
        }
        let held = self.clock.tick(game_min, played, &self.pace, self.speed(), mission);
        self.follow(look, game_min, held, comes);
        let (hour_ms, minute_ms) = (self.pace.by_hour(), self.pace.now_ms(hour_of(game_min)));
        self.hours = self.hours.with_pace(hour_ms);
        let step_ms = 60_000 / self.speed();
        if let Some(w) = self.weather.as_mut() {
            w.hours = self.hours;
            w.minute_ms = Some((step_ms * minute_ms / clock::MINUTE_MS).max(1));
            // (Not by the fast clock: long spells take half as long with it, as all others do.)
            let day_ms: u64 = hour_ms.iter().map(|&ms| ms as u64 * 60).sum();
            w.day_min = (day_ms * brain::WEATHER_MINUTES_PER_REAL_MINUTE / 60_000) as i64;
        }
    }

    /// The plan keeps its hours: where the game's clock jumps, the weather clock goes along with it or
    /// waits for it ([`Follow`]), or goes back to where it was ([`Left`]). `held`: it went on by play
    /// time, the game's clock standing still.
    fn follow(&mut self, look: &Look, game_min: i64, held: bool, comes: bool) {
        let (now, speed) = (look.now_ms, self.speed());
        let here = Hours::new(game_min, self.clock.ms, speed, self.pace.by_hour());
        let known = self.hours_known;
        if known && held && self.hours_held.is_none() {
            self.leave();
            self.hours_held = Some(self.hours);
            log!("the game's clock has stood still for a while: the weather goes on without it until it runs again");
        }
        if !known || held {
            self.hours = here;
        } else if let Some(before) = self.hours_held.take() {
            self.hours = before; // the hours told, from when it stood still
        }
        let ahead = if known { game_min - self.hours.game_clock(self.clock.ms, speed) } else { 0 };
        if known && ahead == 0 {
            self.jumped = None;
            let hour = |l: &Left| l.hours.game_clock(l.clock_ms, speed).div_euclid(60);
            if self.left.back().is_none_or(|l| hour(l) != game_min.div_euclid(60)) {
                self.leave();
            }
            return;
        }
        // (A dark screen may hide a clock that is not the save's yet, but one that has stood by it for a
        // while behind it is.)
        // (About: something may hold the clock by setting it back time and again.)
        let (by, since) = self.jumped.filter(|j| (j.0 - ahead).abs() < skip::LEAST_MIN).unwrap_or((ahead, now));
        self.jumped = Some((by, since));
        if look.quiet || self.skips.moving() || !follows(now.wrapping_sub(since), known && comes) {
            return;
        }
        self.jumped = None;
        self.coming = None;
        if !known {
            self.hours_known = true;
            if let (Some(minutes), Some(w)) = (self.by_play.take(), self.weather.as_mut()) {
                w.hours = here.with_pace(minutes);
                w.from_minutes_of_play(self.clock.min());
                log!("the weathers planned by an older version stay at the hours they had");
            }
            return;
        }
        let jump = ahead.abs() >= skip::LEAST_MIN;
        let by = format!("{} {} the plan", hours(ahead.abs()), if ahead > 0 { "ahead of" } else { "behind" });
        if jump {
            // (Where the plan just goes on, it is the one told last.)
            let on = (0..=clock::MOST_ON).contains(&ahead);
            if let Some(there) = if on { None } else { self.go_back(look, game_min, ahead) } {
                (self.clock.ms, self.hours) = there;
                log!("the game's clock is {by}, at a time that was there before (a save loaded, or a mission tried again?): the plan is the one from then");
                return;
            }
            self.leave();
        }
        let mut then = Follow::of(ahead);
        if let Follow::Wait(minutes) = then
            && !self.clock.back(minutes, speed)
        {
            then = Follow::On(clock::DAY - minutes); // hardly ever: this one is too young for it
        }
        // What is told for an hour of day comes at that hour, if on another day.
        let days = match then {
            Follow::On(minutes) => {
                self.clock.skip(minutes, speed);
                ahead - minutes
            }
            Follow::Wait(minutes) => {
                if let Some(w) = self.weather.as_mut() {
                    w.wait_from(self.clock.min());
                }
                ahead + minutes
            }
        };
        self.hours = self.hours.moved(days);
        if jump {
            let does = match then {
                Follow::On(_) => "the weather goes on to what is planned for this hour",
                Follow::Wait(_) => "the weather there is stays until the plan goes on",
            };
            let days = if days == 0 { "" } else { " (by the time of day, whatever the date)" };
            log!("the game's clock is {by}: {does}{days}");
        }
    }

    /// Notes the plan as it is, for when the game comes back here.
    fn leave(&mut self) {
        let Some(w) = self.weather.as_ref().filter(|w| w.spell.is_some()) else { return };
        let (hours, speed) = (self.hours, self.speed());
        remember(&mut self.left, Left { clock_ms: self.clock.ms, hours, saved: w.saved() }, speed);
    }

    /// With the game's clock at `game_min`, so many in-game minutes ahead of the plan: is it nearer to where
    /// it was before? Then the plan goes back there too. The weather clock and its hours then.
    fn go_back(&mut self, look: &Look, game_min: i64, ahead: i64) -> Option<(u64, Hours)> {
        let speed = self.speed();
        let from = |l: &Left| game_min - l.hours.game_clock(l.clock_ms, speed);
        let (place, over) = plan_from(self.left.iter().map(from), ahead)?;
        let left = &self.left[place];
        if over && left.hours.game_clock(0, speed) != self.hours.game_clock(0, speed) {
            return None; // (its plan has other hours)
        }
        let on = from(left);
        let mut clock = self.clock;
        clock.ms = left.clock_ms;
        let min = clock.min();
        if on < 0 && !clock.back(-on, speed) {
            return None;
        }
        clock.skip(on, speed);
        let there = Look { clock_min: clock.min(), ..*look };
        let (hours, saved) = (left.hours, left.saved.clone());
        // (The one it leaves may be loaded again, too.)
        self.leave();
        self.weather.as_mut()?.go_back(saved, min, &there, over).then_some((clock.ms, hours))
    }

    /// Plans the days ahead.
    fn plan(&mut self, look: &Look) {
        self.last_plan = Some(look.clock_min);
        let Some(w) = self.weather.as_mut() else { return };
        let before = w.sure_min;
        w.plan_days(look);
        if w.sure_min == before {
            return;
        }
        let day = |min: i64| (min - look.clock_min).div_euclid(w.hours.minutes(24.0)) + 1;
        let draft = match w.redrawn.filter(|_| before.is_some()) {
            Some(min) => format!("drawn anew from day {} on", day(min)),
            None if before.is_some() => "as they were".into(),
            None => "new".into(),
        };
        log!("the forecast: today and tomorrow are sure, days {} to {} a draft, {draft}. Just now {}% of the midnights change some of it", brain::SURE_DAYS, brain::SURE_DAYS + brain::DRAFT_DAYS - 1, w.unrest.percent());
        if let Some(seasons) = w.seasons_by_the_clock() {
            let now = seasons.at(w.hours.game_min(look.clock_min), clock::DAY);
            let c = w.climate(look.clock_min);
            log!(
                "the season: {}, day {} of {}, known for {:?}; the odds: sun {:+.2}, settled {:+.2}, storms {:+.2}, sudden {:+.2}, unrest {:+.2}",
                now.season().name(),
                now.day(),
                now.days,
                seasons.known_for(w.hours.game_min(look.clock_min), clock::DAY),
                c.sun,
                c.fair,
                c.storms,
                c.sudden,
                c.unrest
            );
            for s in seasons.stretches(w.hours.game_min(look.clock_min), clock::DAY).filter(|s| s.to > now.gone) {
                log!("the season: {} likely from day {:.1} to day {:.1} of it", s.what.name(), s.from + 1.0, s.to + 1.0);
            }
        }
    }

    /// The sun keeps the times of the season, and the game's own in missions.
    fn keep_sun(&mut self, now: u64, game_min: i64, quiet: bool) {
        if !self.data_ready {
            return;
        }
        // SAFETY: no arguments.
        let unseen = quiet && unsafe { self.n.bool(id::IS_SCREEN_FADED_OUT) == Some(true) || self.n.bool(id::GET_IS_LOADING_SCREEN_ACTIVE) == Some(true) };
        let mission = self.mission_busy || self.mission == Mission::Yes;
        let seasons = self.weather.as_ref().filter(|_| self.cfg.sun_times).and_then(brain::Engine::seasons_by_the_clock);
        let want = match seasons {
            Some(_) if mission => sun::Want::Mission { held: self.eng.persisting() != Some(-1) },
            Some(s) => sun::Want::Times(s.sun_on(game_min, clock::DAY)),
            None => sun::Want::Own,
        };
        let (n, eng) = (&mut self.n, &self.eng);
        let lines = self.sun.tick(sun::Now { ms: now, game_min, unseen }, want, || eng.season_days(), || season_of(n));
        for line in lines {
            log!("{line}");
        }
    }

    /// How likely what is on the days that aren't sure, for the app.
    #[cfg(target_os = "linux")]
    fn look_out(&mut self, look: &Look) {
        let Some(w) = self.weather.as_ref() else { return };
        if !self.outlook.work(w, look) {
            return;
        }
        let (Some(from), Some(all)) = (w.sure_to(), self.outlook.chances()) else { return };
        let told = all.iter().enumerate().map(|(i, c)| {
            let day = Language::English.date(brain::calendar(from + i as i64 * report::DAY));
            let [rain, storm, hurricane, same] = [c.rain, c.storm, c.hurricane, c.same].map(|c| (c * 100.0).round());
            format!("{day}: rain {rain}%, storms {storm}%, a hurricane {hurricane}%, mostly as planned now {same}%")
        });
        log!("the days that aren't sure yet, from 6:00 to 22:00: {}", told.collect::<Vec<_>>().join("; "));
    }

    /// The game's weather: from, to, how far. In the mod's names.
    fn weather_state(&mut self) -> Sky {
        let mut out = [0u64; 3];
        let p = out.as_mut_ptr() as u64;
        // SAFETY: three writable slots of ours (the command writes 4 bytes through each).
        let r = unsafe { self.n.call(id::GET_CURR_WEATHER_STATE, &[p, p + 8, p + 16]) };
        if r.is_none() {
            return (0, 0, 0.0);
        }
        self.names.ours((out[0] as u32, out[1] as u32, f32::from_bits(out[2] as u32)))
    }

    /// The name of a weather as the game has it, for the log.
    fn game_name(&self, hash: u32) -> String {
        brain::hash_name(self.names.theirs(hash))
    }

    fn quiet(&mut self) -> bool {
        // SAFETY: no arguments.
        unsafe {
            self.n.bool(id::IS_SCREEN_FADED_OUT).unwrap_or(false)
                || self.n.bool(id::GET_IS_LOADING_SCREEN_ACTIVE).unwrap_or(false)
                || self.n.bool(id::IS_PLAYER_SWITCH_IN_PROGRESS).unwrap_or(false)
        }
    }

    fn check_mission(&mut self, now: u64) {
        let every = if self.skips.moving() { MISSION_CHECK_SOON_MS } else { MISSION_CHECK_MS };
        if now.wrapping_sub(self.last_mission_check) < every && self.last_mission_check != 0 {
            return;
        }
        self.last_mission_check = now.max(1);
        let controller = match self.eng.running_scripts() {
            Some((threads, scripts)) => {
                if !self.mission_known {
                    log!("script table readable: {threads} script threads running, {} scripts with the modules they link", scripts.len());
                }
                self.mission_known = true;
                scripts.contains(&MISSION_CONTROLLER)
            }
            None => {
                if self.mission_known {
                    log!("the script table stopped being readable: only the mission flag tells missions apart now");
                }
                self.mission_known = false;
                false
            }
        };
        // Missions without the story mission controller still set the game's mission flag.
        // SAFETY: on the tick (a game script thread); no arguments.
        let flag_now = unsafe { self.n.bool(id::GET_MISSION_FLAG) };
        if flag_now != self.flag_logged {
            self.flag_logged = flag_now;
            log!(
                "the game's mission flag: {}",
                match flag_now {
                    Some(true) => "on",
                    Some(false) => "off",
                    None => "can't be read",
                }
            );
        }
        let was_stuck = self.mission_flag.stuck;
        let flag = self.mission_flag.update(flag_now, now);
        if self.mission_flag.stuck && !was_stuck {
            log!("the game's mission flag has been on for an hour: taken as left on by a script, the weather carries on");
        }
        let m = match (flag, controller) {
            (true, _) => Mission::Yes,
            // (Where the flag can't be read, the script is all there is to go by.)
            (false, true) if flag_now.is_none() => Mission::Yes,
            (false, true) => Mission::Maybe,
            (false, false) => Mission::No,
        };
        if m != self.mission {
            log!(
                "{}",
                match (m, self.mission) {
                    (Mission::Yes, _) => "mission started: the spells go on unless it sets its own weather",
                    (Mission::Maybe, Mission::Yes) => "mission over (its controller script is still loaded)",
                    (Mission::Maybe, _) => "the story mission controller script is loaded, the game's mission flag is off: a mission or free roam, the spells go on",
                    (Mission::No, Mission::Yes) => "mission over",
                    (Mission::No, _) => "the story mission controller script is gone",
                }
            );
        }
        self.mission = m;
    }

    /// The rain fix: rain weathers with dry presets get the game's own rainy ones in free roam,
    /// and a mission that sets its own weather gets the game's presets back (at once).
    fn rain_fix(&mut self, now: u64) {
        if !self.cfg.rain_fix || !self.data_ready {
            return;
        }
        let fix = !self.mission_busy;
        if fix == self.rain_fixing && now.wrapping_sub(self.last_rain_check) < RAIN_CHECK_MS && self.last_rain_check != 0 {
            return;
        }
        self.last_rain_check = now.max(1);
        self.rain_fixing = fix;
        let Some((table, count)) = self.eng.type_table() else { return };
        let r = self.rain.update(&mut GameMem, table, count, fix);
        if let Some(p) = r.problem {
            if !self.rain_problem_logged {
                self.rain_problem_logged = true;
                log!("rain fix: {p}");
            }
        }
        if !r.fixed.is_empty() {
            log!("rain fix: {} rain weathers given the game's own rainy presets (theirs were dry)", r.fixed.len());
            if self.cfg.dev {
                let types = self.eng.weather_types();
                let list: Vec<String> = r
                    .fixed
                    .iter()
                    .map(|&(i, k)| format!("#{i} {} ({})", types.get(i).map_or("?".into(), |&h| brain::hash_name(h)), brain::hash_name(k)))
                    .collect();
                dlog!("rain fix: {}", list.join(", "));
            }
        }
        if r.restored > 0 {
            log!("rain fix: the game's own presets back for the mission ({} types)", r.restored);
        }
        if r.dropped > 0 {
            dlog!("rain fix: the game wrote {} of the presets again (a load?)", r.dropped);
        }
    }

    /// The coming weathers from the last tick on, for as far ahead as the phone's app asks. `None`
    /// before the spells run and with the mod switched off.
    fn look_ahead(&mut self) -> Option<&[Coming]> {
        let (look, _) = self.last_look?;
        // The app asks for all its hours at once: they are worked out together.
        if self.coming.as_ref().is_none_or(|(at, _)| *at != look.now_ms) {
            self.coming = Some((look.now_ms, self.ahead(MOST_HOURS)?));
        }
        self.coming.as_ref().map(|(_, list)| list.as_slice())
    }

    /// The coming weathers from the last tick on, for so many in-game hours.
    fn ahead(&self, hours: f32) -> Option<Vec<Coming>> {
        let (look, _) = self.last_look?;
        let w = self.weather.as_ref().filter(|w| w.on && self.tour.is_none())?;
        Some(w.ahead(&look, self.hours.minutes(hours), 60_000 / self.speed(), |m| self.hours.hour(look.clock_min + m)))
    }

    /// What the mod's own app on the phone tells, from the last tick on: the weather the game shows,
    /// and the plan. `None` before the first tick.
    #[cfg(target_os = "linux")]
    fn report(&mut self) -> Option<Report> {
        let (look, game_min) = self.last_look?;
        let whose = match self.whose(look.shown()) {
            _ if self.weather.is_none() => report::Whose::Game,
            Whose::Mod(_) => report::Whose::Mod,
            Whose::Mission => report::Whose::Mission,
            Whose::Game => report::Whose::Game,
        };
        // The days it tells of, to their end.
        let end = (game_min.div_euclid(report::DAY) + 1 + report::DAYS) * report::DAY;
        let coming = self.ahead((end - game_min) as f32 / 60.0).unwrap_or_default();
        let mut spans = Vec::with_capacity(coming.len());
        for c in &coming {
            spans.push(report::Span {
                from: self.hours.game_min(c.from_min).max(game_min),
                play: (self.hours.play_min(look.clock_min, c.from_min) / self.speed()) as i64,
                sky: c.weather.and_then(|w| self.app_sky(w, c.mix)),
                spell: c.spell,
            });
        }
        // The mod's weather as it is planned, else the one the game shows; as warm as the game has it now.
        let planned = coming.first().filter(|_| whose == report::Whose::Mod).and_then(|c| Some((c.weather?, c.mix)));
        let (shown, mix) = planned.unwrap_or((look.shown(), None));
        let sky = self.app_sky(shown, mix).map(|sky| report::Sky {
            heat: self.temperature(shown, mix, true).map(|t| Heat::Now(t as i32)),
            ..sky
        });
        // SAFETY: on a script's thread, as its caller is; no arguments.
        let (clock24, metric, wind) = unsafe {
            let mut bits = |id| self.n.ask(id, &[]).map(|r| r[0]);
            let flag = |r: Option<u64>| r.is_none_or(|r| r & 0xFF != 0);
            let number = |r: Option<u64>| r.map(|r| f32::from_bits(r as u32)).filter(|v| v.is_finite());
            (
                flag(bits(id::SHOULD_USE_24_HOUR_CLOCK)),
                flag(bits(id::SHOULD_USE_METRIC_TEMPERATURE)),
                number(bits(id::GET_WIND_SPEED)),
            )
        };
        // (The game's commands tell its sunrise and sunset by the quarter of an hour.)
        let sun = self.sun.times().unwrap_or_else(|| {
            let (up, down) = sun_told(&mut self.n).filter(|&(up, down)| 0.0 < up && up < down && down < 24.0).unwrap_or((6.5, 19.5));
            ((up * 60.0).round() as i64, (down * 60.0).round() as i64)
        });
        let (moon, line) = self.moon.look(moon::Now { ms: look.now_ms, game_min, seen: !look.quiet, sun: self.sun.day(look.now_ms) });
        if let Some(line) = line {
            log!("{line}");
        }
        let seasons = self.weather.as_ref().and_then(|w| {
            let (sun, hurricanes) = (self.cfg.sun_times && self.sun.holds(), self.cfg.hurricanes);
            w.seasons_by_the_clock().map(|cycle| report::Seasons { cycle, sun, own: !w.seasonal.is_empty(), hurricanes })
        });
        let language = self.language();
        if !std::mem::replace(&mut self.words_logged, true) {
            // SAFETY: as above.
            let words = unsafe { place::weather_words(&mut self.n, Kind::ALL.into_iter().map(Weather::from)) };
            log!("{} is in {language:?}. The phone's words for the weathers: {}", crate::app::NAME, words.as_deref().unwrap_or("?"));
        }
        // SAFETY: as above.
        let place = unsafe { self.place.name(&mut self.n) };
        let mut report = Report {
            language,
            place,
            now: game_min,
            astray: !self.hours_known || self.jumped.is_some_and(|(by, _)| by.abs() >= skip::LEAST_MIN),
            clock24,
            metric,
            sun,
            seasons,
            moon,
            wind: wind.filter(|v| (0.0..200.0).contains(v)).map(|v| (v * if metric { 3.6 } else { 2.237 }).round() as u32),
            whose,
            sky,
            spans,
            end,
            later: Vec::new(),
            before: Vec::new(),
            retuned: self.weather.as_ref().map_or(0, |w| w.retuned),
            alerts: None,
            recap: None,
        };
        report.name_nights();
        let sure = self.weather.as_ref().and_then(brain::Engine::sure_to).unwrap_or(report.tomorrow() + (brain::SURE_DAYS - 1) * report::DAY);
        report.draw_the_line(sure, self.outlook.chances().as_ref().map(|all| &all[..]));
        if !report.astray {
            let hours = self.hours_held.unwrap_or(self.hours);
            if let Some((old, then)) = &self.reported {
                let moved = hours.game_min(look.clock_min) - then.game_min(look.clock_min);
                report.remember(old, (moved + report::DAY / 2).div_euclid(report::DAY) * report::DAY);
            }
            self.reported = Some((report.clone(), hours));
        }
        Some(report)
    }

    /// The game's language, for the app.
    #[cfg(target_os = "linux")]
    fn language(&mut self) -> Language {
        // SAFETY: on a script's thread, as its caller is; no arguments.
        let known = unsafe { self.n.ask(id::GET_CURRENT_LANGUAGE, &[]) }.map_or(Language::default(), |r| Language::from_hash(r[0] as u32));
        known.keep();
        known
    }

    /// A weather for the app, with its temperature by the hour in the player's unit. `None` for one the
    /// mod doesn't know.
    #[cfg(target_os = "linux")]
    fn app_sky(&mut self, weather: u32, mix: Option<(u32, u8)>) -> Option<report::Sky> {
        Kind::of_sky(weather)?;
        let heat = match self.by_hour(weather, mix, true) {
            Some(h) => Some(Heat::ByHour(h)),
            None => self.temperature(weather, mix, true).map(|t| Heat::Now(t as i32)),
        };
        report::Sky::new(weather, mix, heat)
    }

    /// How warm a weather is at any hour, in the player's unit or in degrees Celsius. `None` where that
    /// isn't known: then what it has now is all there is to tell.
    fn by_hour(&mut self, weather: u32, mix: Option<(u32, u8)>, players_unit: bool) -> Option<heat::ByHour> {
        let game_min = self.last_look?.1;
        let looked = self.heat_looked.replace(game_min);
        if looked != Some(game_min) {
            let now = heat::tellers().map(|w| (w, self.temperature(w, None, false).unwrap_or(0.0)));
            let clock = heat::clock(&now);
            let ahead = clock.map(|c| heat::ahead(self.heat_ahead, c, game_min));
            if looked.is_none() || ahead.is_some() != self.heat_ahead.is_some() {
                match ahead {
                    Some(m) => log!("temperatures of later hours: worked out, by a clock {m} min from the game's own"),
                    None => log!("temperatures of later hours: not known, they are told as now ({now:.1?})"),
                }
            }
            self.heat_ahead = ahead;
        }
        // SAFETY: on a script's thread, as its caller is; no arguments, a lookup.
        let fahrenheit = players_unit && unsafe { self.n.ask(id::SHOULD_USE_METRIC_TEMPERATURE, &[]) }.is_some_and(|r| r[0] & 0xFF == 0);
        // As warm as the game's own type for it: to the game, "thunder" is its thunderstorm.
        let theirs = |w: u32| self.names.theirs(w);
        heat::ByHour::new(theirs(weather), mix.map(|(w, share)| (theirs(w), share)), self.heat_ahead?, fahrenheit)
    }

    /// How warm a weather is now, in the player's unit or in degrees Celsius. A mix is as far between its
    /// two as the phone's home screen has it.
    fn temperature(&mut self, weather: u32, mix: Option<(u32, u8)>, players_unit: bool) -> Option<f32> {
        // SAFETY: on a script's thread; (u32 weather) -> u64, and (u32 weather, bool in the player's unit)
        // -> f32: lookups.
        let mut of = |weather: u32| unsafe {
            // A mission's weather can be one that the game has no temperature for: then the mod's own of
            // that kind tells it.
            let known = self.n.ask(id::GET_WEATHER_ICON, &[u32_arg(weather)]).is_none_or(|r| r[0] != 0);
            let near = if known { weather } else { Kind::of_sky(weather).map_or(weather, Kind::hash) };
            let asked = stand_in::of(id::GET_WEATHER_TYPE_TEMPERATURE, self.names.theirs(weather)).unwrap_or(near);
            self.n.u32(id::GET_WEATHER_TYPE_TEMPERATURE, &[u32_arg(asked), bool_arg(players_unit)]).map(f32::from_bits)
        };
        let t = of(weather)?;
        let other = mix.and_then(|(k, share)| Some((of(k)?, share as f32 / 100.0)));
        Some(other.map_or(t, |(o, share)| t + (o - t) * share)).filter(|t| t.is_finite())
    }

    /// The game's own answers to the first of the app's calls, for the log, beside what such a weather has
    /// now: whether the game reckons with the hour of the day in what it tells for later.
    fn note_own_forecast(&mut self, q: &Question, theirs: Option<(u32, f32)>) {
        const ENOUGH: usize = 6;
        let Some((weather, t)) = theirs.filter(|_| self.own_forecasts.len() < ENOUGH) else { return };
        // SAFETY: in a script's call of a command, on its thread; (u32 weather, bool in the player's
        // unit) -> f32, a lookup.
        let now = unsafe { self.n.ask(id::GET_WEATHER_TYPE_TEMPERATURE, &[u32_arg(weather), bool_arg(q.players_unit)]) };
        let now = now.map_or("?".into(), |r| format!("{:.1}", f32::from_bits(r[0] as u32)));
        self.own_forecasts.push(format!("in {} h {} {t:.1} (now {now})", q.hours, brain::hash_name(weather)));
        if self.own_forecasts.len() == ENOUGH {
            log!("the game's own forecast, in degrees: {}", self.own_forecasts.join(", "));
        }
    }

    /// The mod's weather the phone's Weather app asks about, and its temperature. `None` leaves the
    /// game's own answer: where [`Runtime::look_ahead`] has none, and for a time the mod leaves the
    /// sky to the game.
    fn forecast(&mut self, q: &Question, theirs: Option<(u32, f32)>) -> Option<(u32, f32)> {
        self.note_own_forecast(q, theirs);
        let (weather, t) = self.told_in(q.hours, q.players_unit)?;
        if !self.forecast_logged {
            self.forecast_logged = true;
            log!("the phone's Weather app asked for its forecast: it gets the mod's weather");
        }
        // By the game's own name for it, as the game answers.
        Some((self.names.theirs(weather), t))
    }

    /// The weather `hours` in-game hours from now and how warm it is then, for an app that shows it:
    /// the schedule file has what then came of it.
    fn told_in(&mut self, hours: f32, players_unit: bool) -> Option<(u32, f32)> {
        let (look, game_min) = self.last_look?;
        let planned = self.hours;
        let after = |hours: f32| look.clock_min + planned.minutes(hours);
        let list = self.look_ahead()?;
        let then = |at: i64| list.iter().rev().find(|c| c.from_min <= at);
        let at = after(hours);
        let (weather, mix) = then(at).and_then(|c| Some((c.weather?, c.mix)))?;
        let near = NEAR_MIN as f32 / 60.0;
        let around = [hours - near, hours + near].map(|h| then(after(h)).and_then(|c| c.weather).unwrap_or(weather));
        let t = match self.by_hour(weather, mix, players_unit) {
            Some(h) => h.at(game_min + (hours * 60.0).round() as i64),
            None => self.temperature(weather, mix, players_unit)?,
        };
        dlog!(
            "forecast in {hours} h ({} of play): {} ({t:.0} degrees)",
            self.real(look.clock_min, at),
            brain::hash_name(weather)
        );
        if let Some(s) = self.schedule.as_mut() {
            s.told(game_min, hours, weather, t, around);
        }
        Some((weather, t))
    }

    fn holder(&self) -> Holder {
        let persisting = self.eng.persisting();
        // Since a mix came up, whatever the game has held is ours, or was there before it.
        if self.held_under_mix.is_some() && persisting == self.held_under_mix && self.weather.as_ref().is_some_and(|w| w.held.is_some()) {
            return Holder::Us;
        }
        let held = match &self.tour {
            Some(tour) => tour.last,
            None => self.weather.as_ref().and_then(|w| w.held).and_then(|k| self.index.get(&k).copied()),
        };
        brain::holder_of(persisting, held, self.released)
    }

    // --- Doing ----------------------------------------------------------------------------------------

    fn release(&mut self) {
        // The game may keep this hold while it blends back to its cycle (`brain::holder_of`).
        self.released = self.eng.persisting().filter(|&p| p >= 0);
        // The game's own command first: it finds where the natural cycle should be, blends there
        // and then clears the hold. The engine call (an abrupt clear) is the fallback.
        // SAFETY: no arguments.
        let by_command =
            self.n.has(id::CLEAR_WEATHER_TYPE_PERSIST) && unsafe { self.n.call(id::CLEAR_WEATHER_TYPE_PERSIST, &[]) }.is_some();
        if !by_command && self.clear_by_engine {
            self.eng.clear();
        }
        // The command does nothing while no weather is held (the first change after a mission).
        let stepped = self.fade.take().is_some() | self.end_mix();
        self.held_under_mix = None;
        if stepped && self.released.is_none() {
            self.hand_back();
        }
    }

    /// Hands the weather back to the game's cycle from the one shown now, held or not. It also ends
    /// a change the mod was stepping, or a mix.
    fn hand_back(&mut self) {
        let shown = shown(self.weather_state());
        if self.eng.weather_index(shown).is_none() {
            return; // it can't be read
        }
        // SAFETY: (u32 weather, bool now, bool hold, bool blend, f32 seconds, bool flags, bool): now
        // and not held is the game's hand-back to its cycle.
        unsafe {
            self.n.call(
                id::SET_WEATHER_TYPE,
                &[u32_arg(shown), bool_arg(true), bool_arg(false), bool_arg(false), f32_arg(0.0), bool_arg(false), bool_arg(false)],
            )
        };
    }

    /// Sets the game's weather: from, to (weathers the game has), how far.
    fn set_sky(&mut self, (from, to, blend): Sky) {
        self.names.give(from, to);
        // The game goes on from there by itself, over a minute, unless the next step comes before.
        // SAFETY: (u32 from, u32 to, f32 blend, bool: stop the weather there).
        unsafe { self.n.call(id::SET_CURR_WEATHER_STATE, &[u32_arg(from), u32_arg(to), f32_arg(blend), bool_arg(false)]) };
    }

    /// Watches the sky while a mission has the weather, and puts it back where the game drops it as the mission
    /// ends ([`LeftSky`]).
    fn keep_left_sky(&mut self, look: &Look, timed: Option<(u32, f32)>, loading: bool) {
        let idle = self.weather.as_ref().map(|w| w.idle);
        let waits = matches!(idle, Some(brain::Idle::Busy | brain::Idle::Settling)) && !loading;
        // (A mix or a change of the mod's own that is up: the mod has it.)
        let phase = match self.mission {
            _ if !waits || look.from == 0 || look.to == 0 || !look.blend.is_finite() => Phase::Ours,
            Mission::Yes => Phase::Mission,
            _ => Phase::Maybe,
        };
        let state = self.eng.steps_and_schedule();
        let (from, to) = (self.names.theirs(look.from), self.names.theirs(look.to));
        let seen = left_sky::Seen {
            now_ms: look.now_ms,
            sky: (from, to, look.blend.clamp(0.0, 1.0)),
            over: timed,
            back: matches!(self.goes_back, Some(Back::Now(_))),
            held: self.eng.persisting() != Some(-1),
            theirs: matches!(look.holder, Holder::Other),
            stepped: state.is_none_or(|s| s.0),
            moved: state.map(|s| s.1),
            light: !look.quiet,
        };
        let was = self.left_sky.kept();
        let settable = |w: u32| self.eng.weather_index(w).is_some_and(|i| self.eng.weather_types().get(i as usize) == Some(&w));
        let what = self.left_sky.look(seen, phase, settable);
        match what {
            Do::Nothing => {}
            Do::PickUp(sky) => {
                self.set_sky(self.names.ours(sky));
                log!(
                    "weather: the game dropped the mission's sky for {} -> {} ({:.0}%): put back, {} -> {} ({:.0}%), until the mod goes on from it",
                    self.game_name(look.from),
                    self.game_name(look.to),
                    look.blend * 100.0,
                    self.game_name(sky.0),
                    self.game_name(sky.1),
                    sky.2 * 100.0
                );
            }
            Do::Stop(sky) => {
                let over = match self.goes_back {
                    Some(Back::Now(seconds)) => seconds,
                    _ => 0.0,
                };
                // Nothing is held or laid over it any more, and the schedule isn't moved.
                if self.eng.clear() && self.eng.persisting() == Some(-1) && self.eng.timed_change().is_none() {
                    self.set_sky(self.names.ours(sky));
                    log!(
                        "weather: the game began to go back to its own schedule from the mission's sky, over {over:.0} s: stopped, {} -> {} ({:.0}%) stays until the mod goes on from it",
                        self.game_name(sky.0),
                        self.game_name(sky.1),
                        sky.2 * 100.0
                    );
                } else {
                    self.left_sky.not_stopped();
                    log!("weather: the game goes back to its own schedule from the mission's sky, over {over:.0} s, and couldn't be stopped");
                }
            }
            Do::Keep(sky) => self.set_sky(self.names.ours(sky)),
            Do::LetGo => {
                let (sky, since) = was.unwrap_or(((from, to, 0.0), look.now_ms));
                let up = self.weather.as_ref().is_some_and(|w| w.is_up());
                log!(
                    "weather: the mission's sky was kept for {:.0} s, {}",
                    look.now_ms.saturating_sub(since) as f32 / 1000.0,
                    if up { "and the mod goes on from it" } else { "then something else has the weather" }
                );
                // Left alone, the game would finish it as a change, over what holds the weather now too. (A script
                // that has set another has ended it. Ended once more, that one would go.)
                if !up && seen.stepped && (from, to) == (sky.0, sky.1) {
                    self.end_step();
                }
            }
        }
    }

    /// Steps the change from `from` to `goal`, `t` of the way. `true`: it began just now.
    fn step_fade(&mut self, from: u32, goal: Goal, t: f32, len_ms: u64) -> bool {
        self.end_mix();
        let sky = self.weather_state();
        let goes_on = self.fade.take().filter(|f| f.goes_on(from, goal, len_ms, t));
        let began = goes_on.is_none();
        let mut fade = goes_on.unwrap_or_else(|| Fade::new(from, goal, len_ms, sky));
        self.set_sky(fade.step(t, sky));
        self.fade = Some(fade);
        began
    }

    /// Ends the change being stepped, the sky wholly on weather `hash`, which is to be held next. How
    /// it went, or `None` if there was no change to it.
    fn end_fade(&mut self, hash: u32) -> Option<String> {
        let mut fade = self.fade.take().filter(|f| f.is_to(hash, None))?;
        let went = fade.summary(self.weather_state());
        self.set_sky((hash, hash, 0.0));
        Some(went)
    }

    /// Keeps the mix of `main` and `with` up, with this share of `with`, after the change to it or (if
    /// there was none) at once. `began`: from now on.
    fn keep_mix(&mut self, main: Weather, with: Weather, share: f32, began: bool) {
        if began || self.kept.as_ref().is_none_or(|k| (k.main, k.with) != (main.hash, with.hash)) {
            self.end_mix();
            let went = self.fade.take().filter(|f| f.is_to(main.hash, Some(with.hash))).map(|mut f| f.summary(self.weather_state()));
            if went.is_none() {
                self.hold_hash(main.hash);
            } else {
                self.hold_under(main.hash);
            }
            self.released = None;
            self.held_under_mix = self.eng.persisting();
            self.kept = Some(Kept::new(main.hash, with.hash, self.weather_state()));
            let name = brain::mix_name(&main.name(), &with.name(), share);
            match went {
                Some(went) => log!("weather: now {name} (a mix); the fade: {went}"),
                None => log!("weather: now {name} (a mix)"),
            }
        }
        let sky = self.weather_state();
        if let Some(next) = self.kept.as_mut().map(|k| k.step(share, sky)) {
            self.set_sky(next);
        }
    }

    /// The mix isn't kept up any more. Whether there was one.
    fn end_mix(&mut self) -> bool {
        let Some(mut k) = self.kept.take() else { return false };
        let went = k.summary(self.weather_state());
        log!("weather: the mix of {} and {} ends: {went}", self.game_name(k.main), self.game_name(k.with));
        true
    }

    /// Behind a dark screen the change waits where it is, and a mix stays as it is. Left alone, the
    /// game would finish it and go its own way.
    fn keep_fade(&mut self, sky: Sky) {
        let fade = self.fade.as_mut().and_then(|f| f.wait(sky));
        if let Some(there) = fade.or_else(|| self.kept.as_mut().and_then(|k| k.wait(sky))) {
            self.set_sky(there);
        }
    }

    /// The engine gave up the change being stepped, or the mix, and holds nothing instead (a mission has
    /// the weather, the mod was switched off). If the game is still on it, it ends here: the game would
    /// finish it first, over a mission's weather too.
    fn drop_fade(&mut self) {
        let sky = self.weather_state();
        let fade = self.fade.take().and_then(|f| f.still_there(sky));
        let mix = self.kept.as_ref().and_then(|k| k.still_there(sky));
        let mixed = self.end_mix();
        if fade.or(mix).is_none() {
            return;
        }
        self.end_step();
        log!("weather: the {} was dropped", if mixed { "mix" } else { "change under way" });
    }

    /// Ends what the state was last stepped to, for the weather that something holds, or the game's cycle.
    fn end_step(&mut self) {
        let holds = self.eng.persisting().and_then(|p| self.eng.weather_types().get(usize::try_from(p).ok()?).copied());
        match holds {
            Some(hash) => self.hold_hash(self.names.ours((hash, hash, 0.0)).0),
            None => self.hand_back(),
        }
    }

    /// Holds weather `hash` now (a hash the game has).
    fn hold_hash(&mut self, hash: u32) {
        self.names.give(hash, hash);
        // SAFETY: (u32 weather, bool now, bool hold, bool blend, f32 seconds, bool flags, bool).
        unsafe {
            self.n.call(
                id::SET_WEATHER_TYPE,
                &[u32_arg(hash), bool_arg(true), bool_arg(true), bool_arg(false), f32_arg(0.0), bool_arg(false), bool_arg(false)],
            )
        };
    }

    /// Has weather `hash` held under a mix, without a change to the sky: the hold goes on telling a
    /// mission's from the mod's, and a mission that clears it is noticed.
    fn hold_under(&mut self, hash: u32) {
        // SAFETY: as above; not now, only held.
        unsafe {
            self.n.call(
                id::SET_WEATHER_TYPE,
                &[u32_arg(hash), bool_arg(false), bool_arg(true), bool_arg(false), f32_arg(0.0), bool_arg(false), bool_arg(false)],
            )
        };
    }

    /// The development tour, one tick. `true` while it runs (the spells wait).
    fn tour_tick(&mut self, l: &Look) -> bool {
        let Some(mut tour) = self.tour.take() else { return false };
        if l.busy || l.quiet {
            self.tour = Some(tour);
            return true;
        }
        let rain = self.eng.rain_now().unwrap_or(0.0);
        loop {
            let Some(name) = tour.types.get(tour.step) else {
                let mut r = tour.results.clone();
                r.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                log!("TOUR done. Rain at the camera while held (average / most), wettest first:");
                for (n, avg, max) in &r {
                    log!("  {n:24} {avg:.2} / {max:.2}");
                }
                self.release();
                log!("TOUR: weather handed back; the spells start now");
                os::say("The tour is over", TOUR_SAYS_MS);
                return false;
            };
            let hash = brain::joaat(name);
            let index = self.eng.weather_index(hash);
            // Some of the game's old types have a name that leads to another one: their place in the table is left then.
            let place = if index.is_none() && self.hold_by_engine { self.eng.weather_types().iter().position(|&t| t == hash) } else { None };
            if index.is_none() && place.is_none() {
                log!("TOUR: {name} is not in this game, skipped");
                tour.step += 1;
                continue;
            }
            if tour.started == 0 {
                tour.started = l.now_ms.max(1);
                tour.held = false;
                tour.samples.clear();
                // (Where that can't be read, the type is there at once.)
                tour.from = Some(l.shown()).filter(|&h| self.eng.weather_index(h).is_some()).unwrap_or(hash);
                let ours = Weather::from_hash(hash).map_or_else(|| name.to_string(), Weather::name);
                log!("TOUR {}/{}: blending to {ours}, {name}", tour.step + 1, tour.types.len());
                os::say(&format!("{}/{}: {ours}", tour.step + 1, tour.types.len()), TOUR_SAYS_MS);
                if let Some(i) = place.map(|i| i as i32) {
                    self.fade = None;
                    // (Where the game doesn't take it, this would wait for what it holds instead.)
                    if !self.eng.hold(i) || self.eng.persisting() != Some(i) {
                        log!("TOUR: the game doesn't find {name} by its name, nor take it as number {i} in its table, skipped");
                        tour.go(true);
                        continue;
                    }
                    log!("TOUR: the game doesn't find {name} by its name; as number {i} in its table it is held, without a blend");
                    (tour.held, tour.last) = (true, Some(i));
                }
                break;
            }
            let age = l.now_ms.saturating_sub(tour.started);
            if !tour.held && age >= tour.blend_ms {
                self.end_fade(hash);
                self.hold_hash(hash);
                (tour.held, tour.last) = (true, index);
            }
            if !tour.held {
                self.step_fade(tour.from, Goal { main: hash, with: None }, age as f32 / tour.blend_ms as f32, tour.blend_ms);
            }
            if tour.held {
                tour.samples.push(rain);
            }
            if age >= tour.blend_ms + tour.hold_ms {
                let n = tour.samples.len().max(1) as f32;
                let avg = tour.samples.iter().sum::<f32>() / n;
                let max = tour.samples.iter().cloned().fold(0.0f32, f32::max);
                log!(
                    "TOUR {}/{}: {name}: rain at the camera {avg:.2} on average, {max:.2} at most; the game had {}",
                    tour.step + 1,
                    tour.types.len(),
                    brain::hash_name(l.shown())
                );
                tour.results.push((name.to_string(), avg, max));
                tour.go(true);
                continue;
            }
            break;
        }
        self.tour = Some(tour);
        true
    }

    /// Lightning while a thundery weather of the mod's is up: now and then in plain thunder, close
    /// together in a thunderstorm, a tropical storm or a hurricane. In a mix as much less often as there
    /// is less of it.
    fn lightning(&mut self, l: &Look) {
        let thunder = self.weather.as_ref().and_then(|w| w.thunder(l.now_ms));
        let Some((k, share)) = thunder.filter(|_| !l.busy && !l.quiet && self.n.has(id::FORCE_LIGHTNING_FLASH)) else {
            self.flash_in = None;
            return;
        };
        let (least, spread) = brain::flash_gap(k);
        let some = (l.now_ms.wrapping_mul(2_654_435_761) % spread) as f32;
        let since = l.now_ms.saturating_sub(std::mem::replace(&mut self.flash_counted, l.now_ms)) as f32;
        // The first flash comes sooner than the next ones.
        let left = self.flash_in.map_or(least as f32 / 2.0 + some, |left| left - since * share);
        self.flash_in = Some(left);
        if left <= 0.0 {
            // SAFETY: no arguments.
            unsafe { self.n.call(id::FORCE_LIGHTNING_FLASH, &[]) };
            dlog!("lightning");
            self.flash_in = Some(least as f32 + some);
        }
    }

    /// Logs how the game itself spreads the clouds of a new weather, and its own schedule, when that is new.
    fn note_clouds(&mut self) {
        let types = self.eng.weather_types();
        let name = |i: i32| types.get(i as usize).map_or_else(|| format!("type {i}"), |&h| brain::hash_name(h));
        let news = self.clouds.as_mut().map(|c| c.news(name)).unwrap_or_default();
        news.iter().for_each(|line| log!("{line}"));
    }

    /// Notes the rain at the camera while a weather of the mod's is `up` alone (or a mix), and once that
    /// goes, how much it was. Which weathers rain isn't in the game's weather data ([`crate::rain`]).
    fn note_rain(&mut self, up: Option<(Weather, Option<Weather>)>, quiet: bool) {
        if up != self.rain_under {
            let (sum, times, most) = std::mem::take(&mut self.rain_seen);
            if let Some((main, with)) = self.rain_under.filter(|(main, with)| times > 0 && (most > 0.0 || main.kind.is_wet() || with.is_some_and(|w| w.kind.is_wet()))) {
                let name = with.map_or_else(|| main.name(), |w| format!("the mix of {} and {}", main.name(), w.name()));
                log!("rain at the camera under {name}: {:.2} on average, {most:.2} at most", sum / times as f32);
            }
            self.rain_under = up;
        }
        if let Some(rain) = self.eng.rain_now().filter(|_| up.is_some() && !quiet) {
            let (sum, times, most) = self.rain_seen;
            self.rain_seen = (sum + rain, times + 1, most.max(rain));
        }
    }

    /// The season of the chapter the save has reached (`None` before chapter 1).
    fn chapter_season(&mut self, season: u32, cycle: u32) -> Option<Season> {
        let can_read = self.n.has(id::IS_STORY_FLAG_SET);
        let n = &mut self.n;
        let found = brain::chapter_season(
            // SAFETY: (u32 flag) -> bool: the read-only lookup.
            |flag| can_read && unsafe { n.call(id::IS_STORY_FLAG_SET, &[u32_arg(flag)]) }.is_some_and(|r| r[0] & 0xFF != 0),
            season,
            cycle,
        );
        found.map(|(_, s)| s)
    }

    /// The mod's seasons begin with that of the chapter, but the save's story may not be there yet as the weather
    /// begins. So it is asked for again, before the first days are planned and then for a minute in sight.
    fn settle_chapter(&mut self, now: u64, quiet: bool, clock_min: i64) {
        if self.weather.as_ref().is_none_or(|w| w.begun_by.is_none()) {
            return;
        }
        let comes_in = !quiet && self.chapter_in_sight.is_none();
        if comes_in {
            self.chapter_in_sight = Some(now);
        } else if now.wrapping_sub(self.last_chapter_check) < CHAPTER_CHECK_MS {
            return;
        }
        self.last_chapter_check = now;
        let (season, cycle) = self.season();
        let Some(chapter) = self.chapter_season(season, cycle).filter(|_| season != 0) else { return };
        let Some((w, season)) = self.weather.as_mut().zip(season::Season::of_game(chapter.season)) else { return };
        if w.chapter_is(season, clock_min) {
            log!("the seasons begin anew with the chapter's, which wasn't known yet: {}", chapter.name);
        }
        if self.chapter_in_sight.is_some_and(|since| now.wrapping_sub(since) >= CHAPTER_KNOWN_MS) {
            w.begun_by = None;
        }
    }

    /// Puts the game on the season of the chapter reached, if it isn't on it.
    fn ensure_story_season(&mut self) {
        let (s0, c0) = self.season();
        if s0 != 0 {
            if let Some(now) = self.chapter_season(s0, c0) {
                if self.story_season != Some(now) {
                    log!("chapter season: {}", now.name);
                }
                self.story_season = Some(now);
                if let Some(engine) = &mut self.weather {
                    engine.chapter = season::Season::of_game(now.season);
                }
            }
        }
        let Some(want) = self.story_season else { return };
        if !self.n.has(id::SET_SEASON_AND_CYCLE) {
            return;
        }
        let (s, c) = self.season();
        if s == 0 || (s, c) == (want.season, want.cycle) {
            return;
        }
        // SAFETY: (u32 season, u32 cycle): the command the game's own season script uses; a pair
        // the game lacks is looked up and ignored.
        unsafe { self.n.call(id::SET_SEASON_AND_CYCLE, &[u32_arg(want.season), u32_arg(want.cycle)]) };
        let (ns, nc) = self.season();
        log!(
            "season: {} -> {}: {}",
            brain::season_name(s, c),
            want.name,
            if (ns, nc) == (want.season, want.cycle) { "taken" } else { "NOT taken" }
        );
    }

    fn apply(&mut self, act: Act) {
        match act {
            Act::Nothing => {}
            Act::Step { from, to, with, t, len_ms } => {
                let from_ok = match self.checked_from {
                    Some((h, ok)) if h == from => ok,
                    _ => {
                        let ok = from != 0 && self.eng.weather_index(from).is_some();
                        self.checked_from = Some((from, ok));
                        ok
                    }
                };
                if !from_ok || !self.index.contains_key(&to) || with.is_some_and(|(w, _)| !self.index.contains_key(&w)) {
                    if !self.bad_from_logged {
                        self.bad_from_logged = true;
                        log!("blend skipped: {:#010x} -> {} is not a pair of weathers this game has", from, to.name());
                    }
                    return;
                }
                let goal = Goal { main: to.hash, with: with.map(|(w, share)| (w.hash, share)) };
                if self.step_fade(from, goal, t, len_ms) {
                    let first = if self.fade.as_ref().is_some_and(Fade::finishes_another) { ", first out of the mix or the change there was" } else { "" };
                    let blend = self.weather.as_ref().and_then(|w| w.blend);
                    let slowly = match self.weather.as_ref() {
                        Some(w) if blend.is_some_and(|b| b.after_mission) && w.theirs_left => ", out of the sky the mission left",
                        _ if blend.is_some_and(|b| b.after_mission) => ", slowly after a mission",
                        _ => "",
                    };
                    let name = with.map_or_else(|| to.name(), |(w, share)| brain::mix_name(&to.name(), &w.name(), share));
                    log!("weather: {} -> {name} (fading over {:.0} s{slowly}{first})", self.game_name(from), len_ms as f32 / 1000.0);
                }
            }
            Act::Mix { main, with, share, began } => {
                if self.index.contains_key(&main) && self.index.contains_key(&with) {
                    self.keep_mix(main, with, share, began);
                }
            }
            Act::Hold(k) => {
                (self.released, self.held_under_mix) = (None, None);
                self.end_mix();
                let went = self.end_fade(k.hash);
                // The game's own command first: under the weather lock it resets the forced
                // transition and holds the type now (Weather_SetNowPersist, flags 0). The engine
                // call is the fallback.
                let by_command = self.index.contains_key(&k) && self.n.has(id::SET_WEATHER_TYPE);
                if by_command {
                    self.hold_hash(k.hash);
                }
                if !by_command && self.hold_by_engine {
                    if let Some(&i) = self.index.get(&k) {
                        self.names.give(k.hash, k.hash);
                        self.eng.hold(i);
                    }
                }
                match went {
                    Some(went) => log!("weather: now {} (held); the fade: {went}", k.name()),
                    None => log!("weather: now {} (held)", k.name()),
                }
            }
            Act::Release => {
                self.release();
                log!("weather: handed back to the game");
            }
        }
    }

    fn log_spell(&mut self, l: &Look) {
        let Some(w) = self.weather.as_ref() else { return };
        let Some(s) = w.spell else { return };
        if self.last_spell == Some((s.kind, s.start_min)) {
            return;
        }
        self.last_spell = Some((s.kind, s.start_min));
        let first = match w.name(l.clock_min) {
            Some(name) => format!(", starting with {name} for {}", self.real(l.clock_min, w.current_end_min)),
            None => String::new(),
        };
        let partway = if l.clock_min - s.start_min >= brain::WEATHER_MINUTES_PER_REAL_MINUTE as i64 { format!(" ({} of it already gone: coming in partway)", self.real(s.start_min, l.clock_min)) } else { String::new() };
        log!("spell: {} for {}{partway}{first}", s.kind.name(), self.real(s.start_min, s.end_min));
    }

    fn keys(&mut self, look: &Look) {
        // Only while the game is in front.
        let front = os::game_in_front();
        let codes = [self.cfg.key_next, self.cfg.key_storm, self.cfg.key_spell, self.cfg.key_toggle, self.cfg.key_status, self.cfg.key_alert];
        for (i, &vk) in codes.iter().enumerate() {
            let down = front && os::key_down(vk);
            let pressed = down && !self.keys_down[i];
            self.keys_down[i] = down;
            if !pressed {
                continue;
            }
            os::key_taken();
            if i == 4 {
                self.status(look);
                continue;
            }
            if i == 5 {
                #[cfg(target_os = "linux")]
                crate::app::host::show_a_sample();
                continue;
            }
            if let Some(tour) = &mut self.tour {
                match i {
                    0 | 1 => {
                        tour.go(i == 0);
                        log!("key: {} in the tour", if i == 0 { "the next one" } else { "the one before" });
                    }
                    _ => log!("key: the tour is running (set tour = 0 in the ini to skip it)"),
                }
                continue;
            }
            let storm = self.cfg.storm_kind;
            let Some(w) = self.weather.as_mut() else {
                log!("key: the weather spells are not running (yet)");
                continue;
            };
            let (what, act) = match i {
                0 => ("next weather", w.next_now(look)),
                1 => ("storm system", w.storm_now(look, storm)),
                2 => ("new spell", w.new_spell_now(look)),
                _ => {
                    let on = !w.on;
                    (if on { "mod on" } else { "mod off (the game's own weather)" }, w.set_on(on, look))
                }
            };
            if act == Act::Nothing && i != 3 {
                log!(
                    "key: {what}: not now ({})",
                    if look.busy { "a mission has the weather" } else if look.quiet { "the screen is loading or faded" } else { "the mod is switched off" }
                );
            } else {
                log!("key: {what}");
            }
            self.apply(act);
            self.log_spell(look);
        }
    }

    fn status(&mut self, l: &Look) {
        let (season, cycle) = self.season();
        let persist = self.eng.persisting();
        let w = self.weather.as_ref();
        log!(
            "status: rain at the camera {} (rain fix: {} types), game weather {} -> {} ({:.0}%), hour {}, season {} ({season:#010x}/{cycle:#010x}), held index {:?} ({:?}), mission {}, quiet {}, mod {:?}, spell {} ({} left), weather {} ({} left), holding {:?}, {} changes, {} spells, {} ticks, {} faults",
            self.eng.rain_now().map_or("-".to_string(), |r| format!("{r:.2}")),
            self.rain.active(),
            self.game_name(l.from),
            self.game_name(l.to),
            l.blend * 100.0,
            l.hour,
            brain::season_name(season, cycle),
            persist,
            l.holder,
            if self.mission_known { if l.busy { "yes" } else { "no" } } else { "unknown" },
            l.quiet,
            w.map(|w| w.idle),
            w.and_then(|w| w.spell).map_or("-", |s| s.kind.name()),
            w.and_then(|w| w.spell_left(l)).map_or("-".into(), |m| self.real(l.clock_min, l.clock_min + m)),
            w.and_then(|w| w.name(l.clock_min)).unwrap_or("-".into()),
            w.and_then(|w| w.weather_left(l)).map_or("-".into(), |m| self.real(l.clock_min, l.clock_min + m)),
            w.and_then(|w| w.held).map(Weather::name),
            w.map_or(0, |w| w.changes),
            w.map_or(0, |w| w.spells),
            self.ticks,
            self.n.faults
        );
    }

    fn frame(&mut self) {
        self.ticks += 1;
        let now = self.now_ms();
        self.resolve_data(now);
        self.check_mission(now);
        if self.eng.persisting() == Some(-1) {
            self.released = None;
        }
        let holder = self.holder();
        // Something else has just taken the weather: a mission, maybe, that began since the last check.
        let broken = std::mem::take(&mut self.fade_broken);
        if broken || holder == Holder::Other && !self.other_held {
            self.last_mission_check = 0;
            self.check_mission(now);
        }
        self.other_held = holder == Holder::Other;
        // SAFETY: no arguments.
        let loading = unsafe { self.n.bool(id::GET_IS_LOADING_SCREEN_ACTIVE) }.unwrap_or(false);
        self.loaded |= loading;
        let holding = self.weather.as_ref().is_some_and(|w| w.holding());
        self.lost_in_load = holding && holder == Holder::Nobody && (self.loaded || self.lost_in_load);
        let ours = broken || holding && !self.lost_in_load;
        let was_busy = self.mission_busy;
        let game_clock = GameClock { ran: self.clock.ran, stands: self.clock.stands() };
        self.mission_busy = self.mission_weather.update(self.mission, (holder, self.eng.persisting().unwrap_or(-1)), ours, game_clock, now);
        if self.mission_busy && !was_busy {
            log!(
                "{}",
                match self.mission {
                    Mission::Yes => "the mission set its own weather: it plays until the mission is over",
                    _ if holder == Holder::Nobody => "something else set the weather while the game's clock stands still, likely a mission: it plays until that clock runs again",
                    _ => "something else set the weather, maybe a mission: it plays until nothing has held it for a minute and the game's clock runs",
                }
            );
        }
        self.rain_fix(now);
        let quiet = loading || self.quiet();
        let (from, to, blend) = self.weather_state();
        let (game_min, moved) = self.watch_clock(now, quiet);
        if let Some(last) = self.last_clock_min {
            if game_min < last - brain::CLOCK_BACK_MIN && self.weather.is_some() {
                log!("the game's clock went back {} (a save or checkpoint loaded?)", hours(last - game_min));
            }
        }
        self.last_clock_min = Some(game_min);
        let counting = self.data_ready && !quiet;
        let played = self.played(now, counting);
        let hour = hour_of(game_min) as u32;
        let mut look = Look { now_ms: now, clock_min: self.clock.min(), busy: self.mission_busy, quiet, from, to, blend, holder, hour };
        self.light = if quiet { None } else { self.light.or(Some(now)) };
        // (Where the mod's weather is up, a sleep is told by `clock_moved`, which takes the plan along itself.)
        let bare = matches!(holder, Holder::Nobody | Holder::Other) && moved.is_none();
        let comes = !quiet && self.weather.as_ref().is_some_and(|w| w.comes_in() && (bare || !w.is_up()));
        self.run_the_clocks(&look, game_min, played, counting, comes);
        let clock_min = self.clock.min();
        look.clock_min = clock_min;
        let skipped = moved.is_some_and(|moved| self.clock_moved(moved, &mut look));
        self.last_look = Some((look, game_min));
        self.keep_schedule(moved.is_some() || self.jumped.is_some(), skipped);
        self.settle_chapter(now, quiet, clock_min);
        self.keep_sun(now, game_min, quiet);
        // (Coming in, the weather is there from the first picture on.)
        if moved.is_some() && !comes {
            return; // what was read before may no longer hold
        }

        if !self.first_tick_logged {
            self.first_tick_logged = true;
            log!("first tick: weather {} -> {} ({:.0}%), hour {hour}", self.game_name(from), self.game_name(to), blend * 100.0);
        }
        if !quiet && now.wrapping_sub(self.last_clouds) >= CLOUDS_MS {
            self.last_clouds = now;
            self.note_clouds();
        }
        if self.cfg.dev {
            self.keys(&look);
            if (from, to) != self.last_weather_logged && blend.is_finite() {
                dlog!("game weather: {} -> {} ({:.0}%)", self.game_name(from), self.game_name(to), blend * 100.0);
                self.last_weather_logged = (from, to);
            }
            if now.wrapping_sub(self.last_status) >= 30_000 {
                self.last_status = now;
                self.status(&look);
            }
        }

        if self.cfg.dev {
            if let Some(r) = self.eng.rain_now() {
                if (r - self.last_rain_logged).abs() >= 0.1 || (r == 0.0) != (self.last_rain_logged == 0.0) {
                    dlog!("rain at the camera: {r:.2}");
                    self.last_rain_logged = r;
                }
            }
        }
        // Coming in, the weather is there at once: that of the hour, so not before it is known whether the
        // clock has jumped.
        let waits = self.jumped.is_some() && self.hours_known && self.weather.as_ref().is_some_and(|w| w.comes_in());
        if quiet || waits {
            self.keep_fade((from, to, blend));
        }
        if self.tour.is_some() && self.weather.is_some() {
            if self.tour_tick(&look) {
                return;
            }
        }
        self.lightning(&look);
        let late = self.light.is_some_and(|since| now.wrapping_sub(since) > LATE_MS);
        let Some(w) = self.weather.as_mut() else { return };
        if late && !waits && w.comes_in() {
            w.comes_late();
        }
        // The engine takes the weather back from anything else outside a mission (a menu, or a
        // mission the mod can't see): say so once, naming the weather it held.
        let other = look.holder == Holder::Other && !look.busy && !look.quiet && w.held.is_some();
        if other && !self.other_hold_logged {
            log!(
                "weather: something else holds {} outside a mission (a menu, or a mission the mod can't see?): blending ours back",
                brain::hash_name(self.names.theirs(look.shown()))
            );
        }
        self.other_hold_logged = other || (self.other_hold_logged && look.holder == Holder::Other);
        let timed = self.eng.timed_change();
        w.others_change = timed.is_some();
        w.theirs_left = self.left_sky.is_theirs();
        let loaded = if quiet || waits { self.loaded } else { std::mem::take(&mut self.loaded) };
        let act = if waits { Act::Nothing } else { w.tick(&look) };
        let up = match (w.blend, w.mixing) {
            (Some(_), _) => None,
            (None, Some(m)) => Some((m.main, Some(m.with))),
            (None, None) => w.held.map(|w| (w, None)),
        };
        let name = |h: u32| brain::hash_name(self.names.theirs(h));
        let shows = || format!("it is on {} -> {} ({:.0}%){}", name(from), name(to), blend * 100.0, under(timed, name));
        // (The game's command for the weather doesn't tell of these, and they are what the sky shows.)
        if timed.map(|t| t.0) != self.timed_logged.map(|t| t.0) {
            if let Some((was, share)) = self.timed_logged {
                log!("weather: the timed change to {} is gone, {:.0}% of the way: {}", name(was), share * 100.0, shows());
            }
            if let Some((h, _)) = timed {
                log!("weather: something else has begun a timed change to {}, over all else: {}", name(h), shows());
            }
        }
        self.timed_logged = timed;
        let goes_back = self.eng.goes_back();
        if goes_back != self.goes_back {
            if let Some(Back::Next(seconds)) = goes_back {
                log!("weather: a script lets go of the weather: once this timed change is done, the game goes back to its own schedule over {seconds:.0} s");
            }
        }
        self.goes_back = goes_back;
        if w.blends_broken != self.blends_broken_logged {
            self.blends_broken_logged = w.blends_broken;
            self.fade_broken = !loaded;
            log!("weather: something else changed the weather while ours blended in (a mission, a menu, a script or a load?): {}", shows());
        }
        if w.mixes_broken != self.mixes_broken_logged {
            self.mixes_broken_logged = w.mixes_broken;
            self.fade_broken = !loaded;
            log!("weather: something else changed the weather while a mix of ours was up (a mission, a menu, a script or a load?): {}", shows());
        }
        if w.mixes_given_up && !self.mixes_given_up_logged {
            self.mixes_given_up_logged = true;
            log!("weather: the game doesn't keep the sky between two weathers as given (or something keeps breaking mixes off): only single weathers, and no slow fades, until the game is restarted. mixes = 0 and fades = even turn them off for good");
        }
        let idle = w.idle;
        // Each step of the sky in a mission, until the mod goes on from it: the log then tells what a mission
        // set, and whether the game dropped it at its end.
        let waiting = matches!(idle, brain::Idle::Busy | brain::Idle::Settling);
        let kept = self.eng.persisting().unwrap_or(-1);
        let new = self.last_idle.is_some_and(|last| last != idle) || waiting && self.sky_logged != (from, to, kept);
        let sky = (new && self.sky_lines < MOST_SKY_LINES).then(|| {
            let held = usize::try_from(kept).ok().and_then(|i| self.eng.weather_types().get(i).copied());
            format!("{}, {}", shows(), held.map_or("none held".into(), |h| format!("{} held", name(h))))
        });
        self.sky_logged = (from, to, kept);
        self.note_rain(up.filter(|_| !look.busy), quiet);
        if self.last_idle != Some(idle) {
            log!(
                "mod: {}",
                match idle {
                    brain::Idle::Running => "running",
                    brain::Idle::Busy => "paused for a mission",
                    brain::Idle::Settling => "mission over, taking over again shortly",
                    brain::Idle::Off => "off",
                }
            );
            self.last_idle = Some(idle);
        }
        if let Some(sky) = sky {
            self.sky_lines += 1;
            log!("weather: {sky}");
        }
        // The steps of a change under way are no news: they come every tick, for minutes.
        let changed = match act {
            Act::Nothing => false,
            Act::Step { t, .. } => t == 0.0,
            Act::Mix { began, .. } => began,
            _ => true,
        };
        // (A dark screen may hide a clock that is not the save's yet.)
        if !quiet && self.jumped.is_none() && (changed || self.last_plan != Some(clock_min)) {
            self.plan(&look);
        }
        #[cfg(target_os = "linux")]
        if !quiet {
            self.look_out(&look);
        }
        self.apply(act);
        if self.weather.as_ref().is_some_and(|w| w.blend.is_none() && w.mixing.is_none()) {
            self.drop_fade();
        }
        self.keep_left_sky(&look, timed, loading);
        self.log_spell(&look);
        if changed || now.wrapping_sub(self.last_state_save) >= STATE_SAVE_MS {
            self.save_state(now);
        }
        // Just after a mission, before the mod takes the weather again: the season of the chapter (the
        // mission may have changed it, or the story moved on). Only while nothing holds the weather.
        if idle == brain::Idle::Settling
            && !quiet
            && holder == Holder::Nobody
            && now.wrapping_sub(self.last_season_check) >= SEASON_CHECK_MS
        {
            self.last_season_check = now;
            self.ensure_story_season();
        }
        if self.n.faults >= 20 {
            crate::hook::stop("20 faults in game commands");
        }
    }
}

/// The name hashes of the story's season and of the part of it that it is in; 0 for one that isn't known.
fn season_of(n: &mut Natives) -> (u32, u32) {
    // SAFETY: on a script's thread, as its caller is; no arguments.
    unsafe { (n.u32(id::GET_SEASON, &[]).unwrap_or(0), n.u32(id::GET_SEASON_CYCLE, &[]).unwrap_or(0)) }
}

/// When the sun rises and sets, by the game's commands (hours of the day).
fn sun_told(n: &mut Natives) -> Option<(f32, f32)> {
    // SAFETY: on a script's thread, as its caller is; no arguments, lookups.
    let mut hours = |id| unsafe { n.ask(id, &[]) }.map(|r| f32::from_bits(r[0] as u32)).filter(|v| v.is_finite());
    Some((hours(id::GET_SUNRISE_TIME)?, hours(id::GET_SUNSET_TIME)?))
}

pub fn install(rt: Runtime) {
    *RT.lock().unwrap_or_else(|e| e.into_inner()) = Some(rt);
}

/// How long a forecast waits for a tick to finish, in tries a millisecond apart. A tick takes less;
/// the wait has an end, so a script never hangs on the mod.
const FORECAST_TRIES: u32 = 20;

/// The mod's answer to the phone's Weather app (on the thread of the script that asks), if it has
/// one: a weather and its temperature. `theirs` is the game's.
pub fn forecast(q: &Question, theirs: Option<(u32, f32)>) -> Option<(u32, f32)> {
    for _ in 0..FORECAST_TRIES {
        if let Ok(mut g) = RT.try_lock() {
            return g.as_mut()?.forecast(q, theirs);
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    None
}

/// What the mod's own app on the phone tells, on a script's thread. `None` while a tick has the mod:
/// it is asked again.
#[cfg(target_os = "linux")]
pub fn report() -> Option<Option<Report>> {
    if crate::hook::stopped() {
        return Some(None);
    }
    look_at(&RT, |rt| rt.as_mut().and_then(Runtime::report))
}

/// The player has changed settings on the phone, or wants a new forecast, on a script's thread. `None` as
/// for [`report`].
#[cfg(target_os = "linux")]
pub fn change(cfg: &Config, redraw: bool) -> Option<()> {
    for_app(|rt| {
        if rt.cfg != *cfg {
            rt.set(cfg);
        }
        if redraw {
            rt.redraw();
        }
    })
}

/// The game says a mission runs, whether or not it has a weather of its own. (`false` while a tick has
/// the mod.)
#[cfg(target_os = "linux")]
pub fn in_mission() -> bool {
    look_at(&RT, |rt| rt.as_ref().is_some_and(|rt| rt.mission == Mission::Yes)).unwrap_or(false)
}

/// The game's timer at the last tick (ms), which stands still while the game is paused. (`None` while a tick has
/// the mod.)
#[cfg(target_os = "linux")]
pub fn timer() -> Option<u64> {
    look_at(&RT, |rt| rt.as_ref().and_then(|rt| rt.last_timer)).flatten()
}

/// The mod's own app has opened, on a script's thread: the schedule file keeps what it tells for the
/// hours that the game's own app has. `None` as for [`report`].
#[cfg(target_os = "linux")]
pub fn app_told() -> Option<()> {
    const HOURS: [f32; 6] = [1.0, 2.0, 3.0, 4.0, 5.0, 24.0];
    for_app(|rt| {
        if rt.schedule.is_some() {
            for h in HOURS {
                rt.told_in(h, true);
            }
        }
    })
}

/// The phone's sounds are made ready, on a script's thread. `None` as for [`report`].
#[cfg(target_os = "linux")]
pub fn app_opened() -> Option<()> {
    // SAFETY: on a script's thread, as the caller is.
    for_app(|rt| unsafe { rt.sounds.ready(&mut rt.n) })
}

/// Plays the phone's own sounds for what the player did in the app, on a script's thread. `None` as
/// for [`report`].
#[cfg(target_os = "linux")]
pub fn play(sounds: &[Sound]) -> Option<()> {
    // SAFETY: on a script's thread, as the caller is.
    for_app(|rt| sounds.iter().for_each(|&s| unsafe { rt.sounds.play(&mut rt.n, s) }))
}

/// The game's language, asked on a script's thread; `None` while it can't be.
#[cfg(target_os = "linux")]
pub fn language() -> Option<Language> {
    let mut l = None;
    for_app(|rt| l = Some(rt.language()))?;
    l
}

#[cfg(target_os = "linux")]
fn for_app(f: impl FnOnce(&mut Runtime)) -> Option<()> {
    if crate::hook::stopped() {
        return Some(());
    }
    look_at(&RT, |rt| {
        if let Some(rt) = rt.as_mut() {
            f(rt);
        }
    })
}

/// `f` with what `m` holds, unless that is in use. A panic in `f` goes on once `m` is free again, so it
/// stays usable: the weather carries on without the app, and no tick would run on a poisoned lock.
#[cfg(target_os = "linux")]
fn look_at<T, R>(m: &Mutex<T>, f: impl FnOnce(&mut T) -> R) -> Option<R> {
    let mut g = m.try_lock().ok()?;
    let r = catch_unwind(AssertUnwindSafe(|| f(&mut g)));
    drop(g);
    Some(r.unwrap_or_else(|panic| resume_unwind(panic)))
}

/// One tick (from the hook, on a game script thread).
pub fn tick() {
    let mut g = match RT.try_lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if let Some(rt) = g.as_mut() {
        rt.frame();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_tours_have_weathers_of_the_games_each_once() {
        let known = |name: &&str| brain::GAME_TYPE_NAMES.contains(name);
        for types in [TOUR, TOUR_OF_VERSIONS, TOUR_OF_THE_NEWEST] {
            let each: std::collections::HashSet<_> = types.iter().collect();
            assert!(types.iter().all(|name| known(&name)) && each.len() == types.len(), "{types:?}");
        }
        // None in both of those that show versions.
        assert!(!TOUR_OF_THE_NEWEST.iter().any(|name| TOUR_OF_VERSIONS.contains(name)));
        assert!(TOUR_OF_THE_NEWEST.iter().all(|name| Weather::versions().any(|w| w.hash == brain::joaat(name))));
    }

    #[test]
    fn coming_in_the_weather_doesnt_wait_for_the_clock() {
        assert_eq!([0, 30, 1_999, 2_000].map(|ms| follows(ms, false)), [false, false, false, true]);
        assert!(follows(0, true));
    }

    #[test]
    fn the_plan_goes_back_to_hours_that_were_jumped_over() {
        let from = |all: &[i64], ahead| plan_from(all.iter().copied(), ahead);
        // As on 29 December 2026: from 15:00 to 11:16 the next day, by and by to 20:30, and back to 7:00 on that date.
        let left = [17 * 60, 16 * 60, -(4 * 60 + 16), -5 * 60, -13 * 60];
        assert_eq!(from(&left, -810), Some((1, true)));
        // One from close by has it, from before that time first.
        assert_eq!((from(&[960, -100, 20], -810), from(&[960, -100], -810)), (Some((2, false)), Some((1, false))));
        // Not from days before, nor for a small step back or one on.
        assert_eq!([from(&[3_000, -300], -810), from(&[960], -170), from(&[960], 400), from(&[], -810)], [None; 4]);
    }

    #[test]
    fn a_tour_goes_on_and_back() {
        let mut tour = Tour { types: TOUR, blend_ms: 1, hold_ms: 1, step: 0, started: 7, from: 0, held: true, last: None, samples: Vec::new(), results: Vec::new() };
        let mut after = |on: bool| {
            tour.go(on);
            (tour.step, std::mem::replace(&mut tour.started, 7))
        };
        assert_eq!([false, true, true, false].map(&mut after), [(0, 0), (1, 0), (2, 0), (1, 0)]);
    }

    #[test]
    fn a_panic_while_the_app_looks_leaves_the_weather_usable() {
        let m = Mutex::new(1);
        assert!(catch_unwind(AssertUnwindSafe(|| look_at(&m, |_| -> i32 { panic!("the app's") }))).is_err());
        assert_eq!(look_at(&m, |n| std::mem::replace(n, 2)), Some(1));
        let held = m.try_lock().unwrap();
        assert_eq!(look_at(&m, |n| *n), None);
        drop(held);
        assert_eq!(m.try_lock().map(|n| *n).ok(), Some(2));
    }
}
