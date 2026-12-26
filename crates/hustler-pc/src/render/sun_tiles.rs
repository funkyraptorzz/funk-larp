//! The two programs that sort the sun's shadow into blocks run in another form than the rest.
//!
//! Before the sun's shadow is traced, two programs look at every block of 16 x 16 pixels: which of them lie in the light with all they have, which in the
//! shadow, and which have an edge of one in them. Rays go to the last kind alone. What the two say of a block is what the picture has there: a lit
//! one that is taken for a dark one is a dark square on a sunny road, and next to a car or a tree, where blocks have edges in them, the light is right.
//!
//! The usual form of a program has constants and buffers bound by their addresses, which the tool that made the pack took out of the engine's tables. In
//! VODKA, whose tool that is, these two take lit blocks for dark ones that way, with NVIDIA's cards and with AMD's (its pull requests 2565 and 2571), and
//! are right in the form that finds everything by the words of the tables. The pack has that form of these two and of no other compute program
//! ([`super::pack`]), so it is the pack's own that runs here. The two do the same with the same things but for how they get at them. What goes wrong
//! in the usual form nobody has found. It has no end of a buffer it could know of, and reads constants at rows the driver knows ([`super::rows`]).
//!
//! That was not all: without rays for the sun, the second of them leaves blocks out by a quick look at a small copy of the shadow maps, and is wrong about it
//! with some PCs, in either form. So it runs without that look ([`super::rows::every_block`]).
//!
//! `LARP_SUN_TILES=0` has both in the usual form, with the look, to compare.
use super::desc::Stage;

const SWITCH: &str = "LARP_SUN_TILES";
/// What stands in the mark that everything is compiled ([`super::prepare`]), if they run in the other form.
const TAG: &[u8] = b"sun tiles 2";

/// The one that finds how near and how far the ground of each block is, and what its pixels say of light and shadow; and the one that sorts the blocks.
pub(super) const PROGRAMS: [u64; 2] = [0x2f03_a2df_1050_3cef, 0x9991_e29f_eaa2_6e3e];

/// Whether nobody has switched it off.
pub(super) fn wanted() -> bool {
    !std::env::var(SWITCH).is_ok_and(|v| v.trim() == "0")
}

/// See [`TAG`].
pub(super) fn tag() -> &'static [u8] {
    if wanted() { TAG } else { &[] }
}

/// Whether program `hash` of `stage` is one of them.
pub(super) fn concern(hash: u64, stage: Stage) -> bool {
    stage == Stage::Compute && PROGRAMS.contains(&hash)
}

/// Says how a pack's run: `there` of them are in it, and `other` of those run in the other form. `asked`: all of them were to.
pub(super) fn tell(there: usize, other: usize, asked: bool) {
    match (there, other) {
        (0, _) => {}
        _ if !asked => tracing::info!("PC renderer: the sun's shadow is sorted into blocks by the usual form of its two programs, and by a quick look ({SWITCH}=0)"),
        _ if there == other => tracing::info!("PC renderer: the sun's shadow is sorted into blocks by programs that go by the engine's tables, without a quick look"),
        _ => tracing::warn!("PC renderer: this pack lacks the other form of {} programs that sort the sun's shadow: there may be dark squares on sunlit ground", there - other),
    }
}

#[cfg(test)]
mod tests {
    use super::super::bindings::tests::{COMPUTE, Data, TABLE};
    use super::super::pack::Pack;
    use super::super::pack::tests::{of_a_form, pack, real, written};
    use super::super::rootsig;
    use super::*;

    /// A program with constants by their address, and the same with nothing but its two tables.
    fn both() -> [Vec<u8>; 2] {
        let words = vec![[4, 0, TABLE, 0], [5, 1, TABLE, 0]];
        let usual = Data { words: words.clone(), roots: [vec![128], vec![252], vec![]], cbvs: vec![[128, 1, 12]], flags: 1, ..Data::of(COMPUTE) };
        let other = Data { words, roots: [vec![], vec![252, 253], vec![]], slot_views: vec![[1, 2]], ..Data::of(COMPUTE) };
        [usual.written(), other.written()]
    }

    #[test]
    fn the_two_run_in_the_other_form_and_no_other_program_does() {
        let [usual, other] = both();
        let [first, second] = PROGRAMS;
        let programs = [
            (first, 3, 0, usual.clone(), b"usual".to_vec()),
            (first, 3, 1, other.clone(), b"by its tables".to_vec()),
            (second, 3, 0, usual.clone(), b"the usual one".to_vec()),
            (7, 3, 0, usual, b"another".to_vec()),
            (7, 3, 1, other, b"the other form of it".to_vec()),
        ];
        let pack = pack("sun-tiles", &programs);
        let code = |hash| pack.program(hash, Stage::Compute).unwrap().code.to_vec();
        assert_eq!(code(first), b"by its tables");
        assert_eq!(pack.length(first, Stage::Compute), Some(b"by its tables".len()));
        // With its own bindings.
        let of = pack.find(first, Stage::Compute).unwrap().bindings;
        assert!(of.cbvs.is_empty() && of.slot_entries == [(1, 2)] && of.system);
        // What the pack has one form of alone stays, and so does every other program.
        assert_eq!((code(second), code(7)), (b"the usual one".to_vec(), b"another".to_vec()));
        assert_eq!(pack.programs().collect::<Vec<_>>(), [(7, Stage::Compute), (first, Stage::Compute), (second, Stage::Compute)]);
    }

    #[test]
    fn switched_off_they_run_in_the_usual_form() {
        let [usual, other] = both();
        let hash = PROGRAMS[1];
        let [usual, other] = [(usual, b"usual".to_vec()), (other, b"other".to_vec())];
        let file = written(&[(hash, 3, 0, usual.0.clone(), usual.1.clone()), (hash, 3, 1, other.0.clone(), other.1.clone())]);
        assert!(of_a_form(&file, hash, true) == other && of_a_form(&file, hash, false) == usual);
    }

    #[test]
    fn they_are_two_programs_for_computing() {
        assert!(PROGRAMS.iter().all(|&h| concern(h, Stage::Compute) && !concern(h, Stage::Pixel)));
        assert!(!concern(PROGRAMS[0] + 1, Stage::Compute));
    }

    /// The real pack has both, with nothing bound by its address, and root signatures for them.
    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn the_real_pack_has_both() {
        let pack = Pack::open(&real()).unwrap();
        for hash in PROGRAMS {
            let p = pack.program(hash, Stage::Compute).unwrap();
            let b = &p.bindings;
            assert!(b.cbvs.is_empty() && b.raw_srvs.is_empty() && b.srvs.is_empty() && b.uavs.is_empty() && b.root_cbvs.is_empty() && b.root_srvs.is_empty(), "{hash:016x}");
            assert!(b.system && !b.slot_entries.is_empty() && !b.static_samplers.is_empty(), "{hash:016x}");
            let made = rootsig::build(&[(Stage::Compute, b)], false).unwrap();
            println!("{hash:016x}: {} bytes, {} words, {} views by number", p.code.len(), made.plan.dwords, b.slot_entries.len());
        }
    }
}
