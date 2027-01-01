//! How one weather flows into the next: the odds behind [`crate::brain`]'s draws.
//!
//! * After a mix, the next sky mostly keeps one of its two weathers, alone or in a new mix, and a mix
//!   mostly has the weather in it that was there before. So a sky grows out of the one before it: sunny,
//!   sunny with clouds, clouds, clouds with rain. How strongly is up to each spell ([`strength`]).
//! * Not all weathers mix alike ([`willing`]): storms are seen over a part of the sky, mostly beside the sun, more
//!   often than over all of it. A sunny sky is whole as often as without any of this. The setting `mixes` is the
//!   share of all weathers that are mixes, whatever each of them is like ([`mixed`]).
//! * A storm or heavy rain can grow straight out of the sun ([`out_of_the_sun`]): some weeks have none of them,
//!   some have three.
//! * Little is ruled out, some is rare: rain straight out of the sun, or the sun straight after ([`straight`]),
//!   fog that the sun doesn't burn off ([`fog_lasts`]), rain that doesn't end ([`longest_rain`]). Only fair and
//!   light spells have no rain or storm of their own, just in a mix now and then.
//!
//! A weather that is passed on is there longer than one that isn't, and not all are passed on alike. So the
//! odds of each spell are put right for that ([`fitted`]): each weather is as common as it was without.

use crate::brain::{Kind, MAX_STORMY_MIN, Rng, SpellKind};

/// One more whenever the odds change, or what comes: the days that aren't sure yet are drawn anew then.
pub const ODDS: u32 = 10;

/// A number from 0 to 99 that goes with `min` (when a spell or a stretch of rain began), for something that is
/// one way or another for as long as that lasts: it needn't be kept in the state file.
fn trait_of(min: i64, which: u64) -> u64 {
    Rng::new((min as u64).rotate_left(20) ^ which).below(100)
}

/// How often a sky grows out of the one before it in a spell that began at `min` (percent): each has its own.
pub fn strength(min: i64) -> u64 {
    78 + trait_of(min, 0xF10) * 22 / 99
}

/// Whether the sun leaves the fog alone on the day around `min`.
pub fn fog_lasts(min: i64) -> bool {
    trait_of(min.div_euclid(3_600), 0xF06) < 15
}

/// Whether a haze that comes at `min` is a sandstorm, with these odds (percent). One in ten of those that can be is
/// none in any case.
pub fn brings_dust(min: i64, odds: u64) -> bool {
    trait_of(min, 0xD57) < odds.min(90)
}

/// How long the one that comes at `min` lasts, from 0 to 99.
pub fn dust_lasts(min: i64) -> u64 {
    trait_of(min, 0xD58)
}

/// How long the stretch of rain and storms that began at `min` may last, in weather minutes: from
/// [`MAX_STORMY_MIN`] to five times that. Few of them would last that long by themselves.
pub fn longest_rain(min: i64) -> i64 {
    MAX_STORMY_MIN * (25 + trait_of(min, 0x4A1) as i64) / 25
}
/// The longest there is.
pub const LONGEST_RAIN_MIN: i64 = MAX_STORMY_MIN * 5;

/// Percent of its odds that a weather keeps where it comes straight out of one it doesn't develop from
/// ([`crate::brain`]'s `develops` says which do).
pub fn straight(to: Kind) -> u64 {
    if to.has_open_sky() || matches!(to, Kind::Haze) { 5 } else { 12 }
}

/// How willing a weather is to be part of a mix, against the others.
pub fn willing(k: Kind) -> f64 {
    match k {
        // (The whole ones last longer, so this leaves a sunny sky whole as often as without any of it.)
        _ if k.is_fair() => 1.8,
        _ if storms(k) => 10.0,
        _ => 1.0,
    }
}

/// Thousandths of the weathers this `willing` that are a mix, for `mixes` percent of them all to be one.
pub fn mixed(mixes: u64, willing: f64) -> u64 {
    if mixes == 0 || mixes >= 100 {
        return if mixes == 0 { 0 } else { 1_000 };
    }
    // (By simulating: those that mix less are made up for by the rest.)
    let i = LIFT.iter().rposition(|&(at, _)| at <= mixes).unwrap_or(0).min(LIFT.len() - 2);
    let ((a, x), (b, y)) = (LIFT[i], LIFT[i + 1]);
    let lift = x + (y - x) * (mixes - a) as f64 / (b - a) as f64;
    let odds = mixes as f64 / (100 - mixes) as f64 * lift * willing;
    (odds / (1.0 + odds) * 1_000.0) as u64
}
const LIFT: [(u64, f64); 8] =
    [(0, 0.29), (5, 0.32), (15, 0.42), (33, 0.54), (50, 0.61), (70, 0.67), (90, 0.72), (100, 0.80)];

/// Thousandths of the times that `k` comes after a weather alone, to be alone too, that it is a mix after all: as it
/// is more willing than others.
pub fn more_mixed(mixes: u64, k: Kind) -> u64 {
    let (usual, own) = (mixed(mixes, 1.0), mixed(mixes, willing(k)));
    if usual < 1_000 { own.saturating_sub(usual) * 1_000 / (1_000 - usual) } else { 0 }
}

/// How likely two weathers of a sky are, by how many levels they are apart ([`Kind::level`]).
pub const CLOSE: [u64; 10] = [300, 1_000, 350, 200, 80, 35, 15, 8, 4, 2];

/// The same for `new` next to `kept`, one that was there before. Sun and a storm go together well: a storm
/// mostly covers a part of the sky, with the sun beside it.
pub fn close(kept: Kind, new: Kind) -> u64 {
    let close = CLOSE[kept.level().abs_diff(new.level()) as usize];
    let (sun, other) = if kept.is_fair() { (kept, new) } else { (new, kept) };
    match () {
        // Two storms or two open skies are hardly a mix.
        _ if storms(kept) && storms(new) || sun.is_fair() && other.is_fair() => close / 3,
        _ if !sun.is_fair() => close,
        _ if storms(other) => SUN_AND_STORM,
        _ if other.is_wet() => close * 3,
        _ => close,
    }
}
const SUN_AND_STORM: u64 = 3_000;

/// The weathers that can build up out of a sunny sky, and share it with the sun.
pub const fn storms(k: Kind) -> bool {
    matches!(k, Kind::HeavyRain | Kind::Thunder | Kind::ThunderLightning | Kind::Thunderstorm)
}

/// How likely a storm builds up straight out of the sun, in ten thousandths, before the hour of the day: `unrest`
/// (0 to 1) is how unsettled the days are. So they come in groups: a week with three of them, then weeks with none.
pub fn out_of_the_sun(spell: SpellKind, unrest: f64) -> u64 {
    let odds = match spell {
        SpellKind::StormSystem => 1_500.0,
        SpellKind::Mixed => 600.0,
        // (No rain on its own there.)
        SpellKind::Fair | SpellKind::Light => return 0,
        SpellKind::LongSunny => 70.0,
        SpellKind::LongRainy | SpellKind::LongGrey => 40.0,
    };
    (odds * (0.2 + 1.6 * unrest)) as u64
}

/// The odds of `k` in a spell against what the spell's table says, in thousandths, with `mixes` as set: found by
/// simulating, so that each weather is as common in it as the table alone would have it without mixes that flow.
pub fn fitted(spell: SpellKind, k: Kind, mixes: u64) -> u64 {
    let of = FITTED[spell as usize][Kind::ALL.iter().position(|&x| x == k).unwrap_or(0)] as f64;
    // (With fewer mixes there is less to put right.)
    (1_000.0 + (of - 1_000.0) * (mixes.min(33) as f64 / 33.0).sqrt()) as u64
}

/// By spell (in the order of [`SpellKind`]) and weather (in that of [`Kind::ALL`]).
const FITTED: [[u16; 24]; 7] = [
    // Fair
    [
        840, 850, 910, 1_060, 1_000, 1_350, 860, 1_400, 1_000, 1_000, 1_000, 1_000,
        1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000,
    ],
    // Light
    [
        800, 790, 1_000, 1_400, 1_000, 1_460, 990, 1_060, 1_000, 1_120, 1_000, 1_000,
        1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000,
    ],
    // Mixed
    [
        480, 570, 1_000, 1_670, 1_820, 1_650, 1_520, 1_700, 1_980, 1_690, 1_680, 1_000,
        1_460, 1_500, 1_590, 1_530, 1_380, 1_480, 1_640, 1_220, 1_320, 1_150, 1_680, 1_000,
    ],
    // StormSystem
    [
        4_000, 4_600, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_930, 2_400,
        1_630, 1_660, 1_000, 1_000, 1_700, 1_740, 1_030, 900, 950, 770, 1_670, 2_500,
    ],
    // LongRainy
    [
        1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_600, 1_000,
        1_340, 1_280, 1_000, 1_000, 1_500, 1_220, 1_190, 1_570, 1_490, 1_740, 1_000, 1_000,
    ],
    // LongGrey
    [
        1_000, 1_000, 1_000, 940, 1_000, 1_000, 1_000, 930, 1_000, 790, 900, 1_000,
        950, 1_000, 1_000, 1_000, 1_000, 1_000, 1_650, 3_200, 1_400, 1_870, 1_000, 1_000,
    ],
    // LongSunny
    [
        820, 840, 660, 1_000, 1_000, 1_000, 620, 1_540, 1_000, 1_000, 1_000, 1_000,
        1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000, 1_000,
    ],
];
