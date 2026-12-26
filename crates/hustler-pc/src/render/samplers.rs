//! The engine's samplers (`docs/PC_RENDER.md`, "The device").
//!
//! It describes one in the console's words, which name the fields of the card there, and has 16 bytes for it, into which a description of the PC's
//! does not fit. So what is written there is a number: which one of those made so far it is.
//!
//! Under an upscaler the engine has its materials' textures read one level finer than the screen can show, for DLSS to gather it over some frames. A
//! tight pattern, like the weave of a shirt, does not always survive that: it becomes dark curved lines, most of all in the light. F10's "Texture
//! sharpness" takes back a part of what the engine adds, or all of it ([`eased`]; made for Fidelity, GPL-3.0-or-later).
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;

use super::bindings::StaticSampler;
use super::records::Numbers;

const TAG: u32 = u32::from_le_bytes(*b"smPC");
/// Room for as many as differ. (The engine has 128 at a time.)
const ROOM: usize = 4096;

/// A sampler's record.
pub(super) type Record = [u32; 4];
/// `D3D12_SAMPLER_DESC` as words.
pub(super) type Desc = [u32; 13];
/// Which of them is added to the level.
const ADDED: usize = 4;
/// What is kept of a sampler: that, and behind it the two numbers the engine adds to the level ([`added`]).
type Kept = [u32; 15];

/// How much softer the player wants textures under an upscaler, in levels (the bits of an f32).
static SOFTER: AtomicU32 = AtomicU32::new(0);
/// So much softer: without what the engine adds for the upscaler, whatever that is.
const WITHOUT: f32 = 2.0;

/// The player wants textures so many levels softer under an upscaler: nought is as the engine has them, two without what it adds for that.
/// (The samplers that are there are made again with the next frame, [`super::views::Views::frame`].)
pub(crate) fn soften(levels: f64) {
    SOFTER.store((levels as f32).clamp(0.0, WITHOUT).to_bits(), Relaxed);
}

pub(super) fn softer() -> f32 {
    f32::from_bits(SOFTER.load(Relaxed))
}

pub(super) struct Samplers {
    numbers: Numbers<Kept>,
    /// Texels an anisotropic sampler takes at least, and whether those that only mix two levels become such ones.
    finer: (u32, bool),
    /// The pairs of numbers the log has heard of.
    said: Mutex<Vec<[u32; 2]>>,
}

impl Samplers {
    pub(super) fn new() -> Samplers {
        Samplers { numbers: Numbers::new(ROOM), finer: finer(), said: Mutex::default() }
    }

    /// What the engine keeps for the sampler it describes. `None`: there is no room for another one.
    pub(super) fn record(&self, described: &[u32; 27]) -> Option<Record> {
        let d = sharpened(plain(described), self.finer);
        // SAFETY: 52 bytes of numbers.
        let words = unsafe { (&raw const d).cast::<Desc>().read() };
        let its = [described[11], described[12]];
        if self.is_new(its) {
            let [first, second] = its.map(f32::from_bits);
            tracing::info!("PC renderer: some samplers' levels get {first} and, as for an upscaler, {second} from the engine: {}", added(first, second));
        }
        let mut kept: Kept = [0; 15];
        kept[..13].copy_from_slice(&words);
        kept[13..].copy_from_slice(&its);
        Some([TAG, self.numbers.number(&kept)?.into(), 0, 0])
    }

    /// The log has not heard of this pair of numbers yet. (Of one that adds nothing it need not, and it does not hear of ever new ones.)
    fn is_new(&self, pair: [u32; 2]) -> bool {
        const MOST: usize = 64;
        if pair.map(f32::from_bits) == [0.0; 2] {
            return false;
        }
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        let new = said.len() < MOST && !said.contains(&pair);
        if new {
            said.push(pair);
        }
        new
    }

    fn kept(&self, r: &Record) -> Option<&Kept> {
        (r[0] == TAG).then(|| self.numbers.at(r[1] as usize)).flatten()
    }

    /// What a record says, with textures so many levels softer.
    pub(super) fn read(&self, r: &Record, softer: f32) -> Option<Desc> {
        let kept = self.kept(r)?;
        let [first, second] = [13, 14].map(|i| f32::from_bits(kept[i]));
        let mut desc: Desc = std::array::from_fn(|i| kept[i]);
        desc[ADDED] = added(first, eased(second, softer)).to_bits();
        Some(desc)
    }

    /// The engine reads finer levels with it for its upscaler: it can be softer.
    pub(super) fn is_finer(&self, r: &Record) -> bool {
        self.kept(r).is_some_and(|kept| f32::from_bits(kept[14]) < 0.0)
    }
}

/// `LARP_ANISO`: 16 texels unless it says otherwise (0: as the engine wants it, which is one). `LARP_ANISO_ALL=1`: the others, too.
fn finer() -> (u32, bool) {
    static SAID: OnceLock<(u32, bool)> = OnceLock::new();
    *SAID.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        let texels = var("LARP_ANISO").and_then(|v| v.trim().parse::<u32>().ok()).map_or(16, |n| n.min(16));
        (texels, var("LARP_ANISO_ALL").is_some_and(|v| v.trim() == "1"))
    })
}

/// A sampler that is in a program: with as many texels as the others get, where the game gives it two to eight. (Only with all 16, or as it is: what is
/// compiled has to find it at its place in every run, and the list of those has no others, [`super::sampler_places`]. After Fidelity's
/// `pipeline/samplers.rs`, from Larp More Better.)
pub(super) fn in_program(s: &StaticSampler) -> StaticSampler {
    raised(s, finer().0)
}

fn raised(s: &StaticSampler, texels: u32) -> StaticSampler {
    let several = s.filter == D3D12_FILTER_ANISOTROPIC.0 as u32;
    StaticSampler { max_anisotropy: if several && texels == 16 { 16 } else { s.max_anisotropy }, ..*s }
}

/// The engine's description as the PC has it. Its words: flags; how it mixes texels when it magnifies and when it shrinks (0 not, 1 four of them,
/// 2 and 3 the same with several samples), levels (0: there is only the first, 1 not, 2 two of them) and depth; what it makes of the texels (0 their mix,
/// 1 the least, 2 the greatest); how it goes on past the edges, three words; the least and the greatest level and what is added to it (decimals);
/// another such; samples; two words on those; the comparison; the colour past the edges, four words; the rest is the console's.
fn plain(w: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    const COMPARES: std::ops::RangeInclusive<u32> = 2..=7;
    let number = |i: usize| f32::from_bits(w[i]);
    let mixes = |f: u32| u32::from(f == 1 || f == 3);
    // (Several samples of one texel each, but only one of them: on the console that is one texel, unmixed. The PC's would mix it with those beside it
    // and with the next level. Eight of the engine's are such ones. After Fidelity's `sampler.rs`, GPL-3.0-or-later, from Legend v0.3.0.)
    let single = w[1] == 2 && w[2] == 2 && w[13] == 1;
    let several = !single && (w[1] >= 2 || w[2] >= 2);
    // (There the instruction says that it compares, and the sampler only how. Here a sampler that compares is another one.)
    let makes = match w[5] {
        1 => 2,
        2 => 3,
        _ => u32::from(COMPARES.contains(&w[16])),
    };
    let filter = if several { 0x55 } else { mixes(w[2]) << 4 | mixes(w[1]) << 2 | u32::from(w[3] == 2) };
    let past = |i: usize| D3D12_TEXTURE_ADDRESS_MODE(w[i] as i32);
    D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER((makes << 7 | filter) as i32),
        AddressU: past(6),
        AddressV: past(7),
        AddressW: past(8),
        MipLODBias: added(number(11), number(12)),
        MaxAnisotropy: if several { w[13].clamp(1, 16) } else { 1 },
        ComparisonFunc: D3D12_COMPARISON_FUNC(w[16].max(1) as i32),
        BorderColor: [17, 18, 19, 20].map(number),
        MinLOD: number(9),
        MaxLOD: number(if w[3] == 0 { 9 } else { 10 }),
    }
}

/// What is added to the level: the console has two numbers for it, the second from -2 to 31/16. (The PC takes -16 to 15.99.) What is no number adds
/// nothing. (After Fidelity's `sampler.rs`, from LarpCeption.)
fn added(first: f32, second: f32) -> f32 {
    let number = |v: f32| if v.is_finite() { v } else { 0.0 };
    (number(first) + number(second).clamp(-2.0, 31.0 / 16.0)).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
}

/// The second of them, so many levels softer. The engine has nought there but for its materials under an upscaler: log2(drawn / shown) - 1, one level finer
/// than the screen can show. One level softer is what it can, and what NVIDIA's guide allows at the most; with [`WITHOUT`] nothing is left of it.
fn eased(second: f32, softer: f32) -> f32 {
    match second {
        s if s < 0.0 && softer >= WITHOUT => 0.0,
        s if s < 0.0 => (s + softer).min(0.0),
        s => s,
    }
}

/// The picture setting of every game on the PC: surfaces seen at a slant are read with up to `texels` samples. (Not where a sampler compares, or takes
/// the least or greatest, or reads one level alone: those are for calculations.)
fn sharpened(mut d: D3D12_SAMPLER_DESC, (texels, all): (u32, bool)) -> D3D12_SAMPLER_DESC {
    let filter = d.Filter.0;
    let looks = filter >> 7 == 0 && d.ComparisonFunc.0 <= 1 && d.MinLOD < d.MaxLOD;
    let (several, two_levels) = (filter & 0x40 != 0, filter & 0x15 == 0x15);
    if texels >= 2 && looks && (several || two_levels && all) {
        d.Filter = D3D12_FILTER_ANISOTROPIC;
        d.MaxAnisotropy = d.MaxAnisotropy.max(texels).min(16);
    }
    d
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::render::textures::as_desc;

    pub(in crate::render) fn described(filters: [u32; 3], makes: u32, compares: u32) -> [u32; 27] {
        let mut w = [0; 27];
        w[1..4].copy_from_slice(&filters);
        (w[5], w[16]) = (makes, compares);
        w[6..9].copy_from_slice(&[1, 2, 3]);
        (w[9], w[10], w[11], w[13]) = (0, 8f32.to_bits(), (-0.5f32).to_bits(), 1);
        w[17..21].copy_from_slice(&[1f32, 0.5, 0.25, 1.0].map(f32::to_bits));
        w
    }

    #[test]
    fn a_sampler_is_the_same_on_the_pc() {
        let filter = |filters, makes, compares| plain(&described(filters, makes, compares)).Filter;
        assert_eq!(filter([0, 0, 1], 0, 0), D3D12_FILTER_MIN_MAG_MIP_POINT);
        assert_eq!(filter([1, 1, 2], 0, 0), D3D12_FILTER_MIN_MAG_MIP_LINEAR);
        assert_eq!(filter([1, 0, 1], 0, 0), D3D12_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT);
        assert_eq!(filter([1, 1, 1], 0, 4), D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT);
        assert_eq!(filter([1, 1, 1], 0, 8), D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT, "always is no comparison");
        assert_eq!(filter([1, 1, 2], 1, 0), D3D12_FILTER_MINIMUM_MIN_MAG_MIP_LINEAR);
        assert_eq!(filter([0, 0, 1], 2, 0), D3D12_FILTER_MAXIMUM_MIN_MAG_MIP_POINT);
        assert_eq!(filter([3, 3, 2], 0, 0), D3D12_FILTER_ANISOTROPIC);
        let d = plain(&described([3, 3, 2], 0, 0));
        assert_eq!((d.AddressU.0, d.AddressV.0, d.AddressW.0, d.MaxAnisotropy, d.ComparisonFunc.0), (1, 2, 3, 1, 1));
        assert_eq!((d.MipLODBias, d.MinLOD, d.MaxLOD, d.BorderColor), (-0.5, 0.0, 8.0, [1.0, 0.5, 0.25, 1.0]));
        assert_eq!(plain(&described([1, 1, 0], 0, 0)).MaxLOD, 0.0, "only the first level");
    }

    #[test]
    fn one_sample_of_one_texel_stays_that() {
        let mut w = described([2, 2, 1], 0, 0);
        let filter = |w: &[u32; 27]| {
            let d = sharpened(plain(w), (16, true));
            (d.Filter, d.MaxAnisotropy)
        };
        assert_eq!(filter(&w), (D3D12_FILTER_MIN_MAG_MIP_POINT, 1));
        w[3] = 2;
        assert_eq!(filter(&w), (D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR, 1), "with its own way between levels");
        (w[3], w[16]) = (1, 4);
        assert_eq!(filter(&w), (D3D12_FILTER_COMPARISON_MIN_MAG_MIP_POINT, 1));
        w[5] = 1;
        assert_eq!(filter(&w), (D3D12_FILTER_MINIMUM_MIN_MAG_MIP_POINT, 1));
        // Four samples of it are several, and so is one that is mixed, or not the same both ways.
        for (filters, samples) in [([2, 2, 2], 4), ([3, 3, 2], 1), ([1, 2, 2], 1)] {
            let mut w = described(filters, 0, 0);
            w[13] = samples;
            assert_eq!(filter(&w), (D3D12_FILTER_ANISOTROPIC, 16), "{filters:?} {samples}");
        }
    }

    #[test]
    fn both_numbers_are_added_to_the_level() {
        assert_eq!([(0.0, -2.0), (0.5, -1.5), (0.5, 0.0)].map(|(a, b)| added(a, b)), [-2.0, -1.0, 0.5]);
        // The second one's own bounds, then the PC's; and what is no number.
        assert_eq!([(0.0, -2.5), (0.0, 3.0), (-15.0, -2.0), (15.0, 1.0)].map(|(a, b)| added(a, b)), [-2.0, 1.9375, -16.0, 15.99]);
        assert_eq!([(f32::NAN, -2.0), (0.5, f32::INFINITY)].map(|(a, b)| added(a, b)), [-2.0, 0.5]);
        let mut w = described([1, 1, 2], 0, 0);
        w[12] = (-1.0f32).to_bits();
        assert_eq!(plain(&w).MipLODBias, -1.5);
    }

    #[test]
    fn what_is_added_for_an_upscaler_can_be_less() {
        // One level softer is what the screen can show, in every size the picture is drawn in.
        for scale in [1.0f32, 0.77, 2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0] {
            let its = scale.log2() - 1.0;
            assert!((added(0.0, eased(its, 1.0)) - scale.log2()).abs() < 1e-6, "{scale}");
            assert!((added(0.0, eased(its, 0.5)) - (scale.log2() - 0.5).max(-2.0)).abs() < 1e-6, "{scale}");
            assert_eq!([0.0, WITHOUT].map(|softer| added(0.0, eased(its, softer))), [added(0.0, its), 0.0], "{scale}");
        }
        // Never blurrier than without; and what is not for an upscaler stays.
        assert_eq!([(-0.25, 1.0), (0.0, 1.0), (0.5, 1.0), (0.5, WITHOUT)].map(|(its, softer)| eased(its, softer)), [0.0, 0.0, 0.5, 0.5]);
        assert_eq!([f32::NAN, f32::NEG_INFINITY].map(|its| added(0.25, eased(its, 1.0))), [0.25; 2]);
    }

    #[test]
    fn a_record_is_read_as_soft_as_the_player_wants_it() {
        let all = Samplers { numbers: Numbers::new(8), finer: (16, false), said: Mutex::default() };
        let of = |first: f32, second: f32| {
            let mut w = described([3, 3, 2], 0, 0);
            (w[11], w[12]) = (first.to_bits(), second.to_bits());
            all.record(&w).unwrap()
        };
        let read = |r: &Record| [0.0, 0.5, 1.0, WITHOUT].map(|softer| as_desc::<D3D12_SAMPLER_DESC, 13>(&all.read(r, softer).unwrap()));
        let (its, other) = (of(0.25, -1.5), of(-0.5, 0.0));
        assert_eq!(read(&its).map(|d| d.MipLODBias), [-1.25, -0.75, -0.25, 0.25]);
        assert_eq!(read(&other).map(|d| d.MipLODBias), [-0.5; 4]);
        assert_eq!([its, other].map(|r| all.is_finer(&r)), [true, false]);
        assert!(!all.is_finer(&[0; 4]));
        // Nothing else of it changes.
        assert_eq!(read(&its).map(|d| (d.Filter, d.MaxAnisotropy, d.MinLOD, d.MaxLOD)), [(D3D12_FILTER_ANISOTROPIC, 16, 0.0, 8.0); 4]);
    }

    #[test]
    fn the_log_hears_of_each_pair_once() {
        let all = Samplers::new();
        let pair = |a: f32, b: f32| [a.to_bits(), b.to_bits()];
        assert_eq!([pair(0.0, -1.5), pair(0.0, -1.5), pair(-1.5, 0.0), pair(0.0, 0.0)].map(|p| all.is_new(p)), [true, false, true, false]);
        assert_eq!((1..100).filter(|&n| all.is_new(pair(n as f32, 0.0))).count(), 62, "and not of ever more");
    }

    #[test]
    fn slanted_surfaces_are_read_with_more_texels() {
        let of = |filters, makes, compares, finer| {
            let d = sharpened(plain(&described(filters, makes, compares)), finer);
            (d.Filter, d.MaxAnisotropy)
        };
        assert_eq!(of([3, 3, 2], 0, 0, (16, false)), (D3D12_FILTER_ANISOTROPIC, 16));
        assert_eq!(of([3, 3, 2], 0, 0, (0, false)), (D3D12_FILTER_ANISOTROPIC, 1));
        assert_eq!(of([1, 1, 2], 0, 0, (16, false)), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!(of([1, 1, 2], 0, 0, (8, true)), (D3D12_FILTER_ANISOTROPIC, 8));
        assert_eq!(of([1, 1, 2], 0, 4, (8, true)), (D3D12_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!(of([3, 3, 2], 2, 0, (8, true)), (D3D12_FILTER_MAXIMUM_ANISOTROPIC, 1));
        assert_eq!(of([3, 3, 0], 0, 0, (8, true)), (D3D12_FILTER_ANISOTROPIC, 1), "one level");
    }

    #[test]
    fn those_in_programs_get_as_many() {
        let of = |filter, samples, texels| {
            let s = StaticSampler { filter, address: [1, 3, 4], lod_bias: -1.5, max_anisotropy: samples, comparison: 1, border: 0, min_lod: 0.0, max_lod: 12.0 };
            let raised = raised(&s, texels);
            assert_eq!(StaticSampler { max_anisotropy: samples, ..raised }, s, "nothing else of it changes");
            raised.max_anisotropy
        };
        assert_eq!([2, 4, 8, 16].map(|samples| of(0x55, samples, 16)), [16; 4]);
        // Mixed, not at all, compared: as they are; and with another number in the switch all are.
        assert_eq!([0x15, 0x00, 0x95, 0xd5].map(|filter| of(filter, 1, 16)), [1; 4]);
        assert_eq!([0, 8].map(|texels| of(0x55, 4, texels)), [4; 2]);
    }

    #[test]
    fn a_record_says_which_sampler_it_is() {
        let all = Samplers { numbers: Numbers::new(2), finer: (16, false), said: Mutex::default() };
        let (a, b) = (described([1, 1, 2], 0, 0), described([0, 0, 1], 0, 0));
        let (first, second) = (all.record(&a).unwrap(), all.record(&b).unwrap());
        assert_ne!(first, second);
        assert_eq!(all.record(&a), Some(first));
        let d: D3D12_SAMPLER_DESC = as_desc(&all.read(&second, 0.0).unwrap());
        assert_eq!((d.Filter, d.MaxLOD), (D3D12_FILTER_MIN_MAG_MIP_POINT, 8.0));
        assert!(all.record(&described([3, 3, 2], 0, 0)).is_none(), "there is no room");
        assert!(all.read(&[0; 4], 0.0).is_none() && all.read(&[TAG, 7, 0, 0], 0.0).is_none());
    }
}
