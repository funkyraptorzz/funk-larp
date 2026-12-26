//! The sun's shadow without rays: a block is not left dark because of a quick look.
//!
//! With the sun's shadows from shadow maps, the second of the two programs of [`super::super::sun_tiles`] sorts the blocks of 16 x 16 pixels into lists, and one
//! program for each list works their shadows out. A block in no list stays as dark as the picture was cleared. The program leaves one out if all of it is in
//! the shadow anyway, and to know that it has a quick look: for blocks outside the nearest shadow map it compares how far the ground is with the farthest
//! thing around there, out of a small copy of the shadow maps that five other programs make smaller step by step (`CS_ComputeMinMax` to
//! `CS_MinMaxGenerateMipMaps`). That only saves work. What it leaves out would have come out dark as well.
//!
//! On some players' PCs it leaves out sunlit blocks. Around a car or a person, where the nearest shadow map is, the road is right, and behind an edge like
//! steps it is dark, up to where the shadow maps end. With rays for the sun's shadow nobody has it. In LarpCity's issue 4979 the blocks were counted: 1,053 of
//! 2,040 were in a list, all 2,040 without the look, and the shadows that are there were the same. The small copy has to be wrong where this happens. Why it is,
//! and why with some PCs only, is not known, there or here.
//!
//! So the look is left out. The engine says with a bit of a word whether there is to be one, and the question for that bit always gets a no here. Everything
//! else of the program stays, and all of its steps have the numbers they had. Blocks that are wholly in the shadow are worked out now like the others.
//!
//! `LARP_SUN_TILES=0` has the look again, as it has the usual form of both programs.
use super::super::sun_tiles;
use super::probe_words::{SHIFTS_DOWN, two};
use super::*;

/// As [`super::TAG`], for a program that goes through here.
pub(in crate::render) const TAG: &[u8] = b"every block 1";

/// The bit that asks for the look, and how far up in the same word it stands how many shadow maps there are.
const LOOK: u64 = 4;
const MAPS: u64 = 19;

/// Whether program `hash` for computing goes through here.
pub(in crate::render) fn concern(hash: u64) -> bool {
    hash == sun_tiles::PROGRAMS[1] && sun_tiles::wanted()
}

/// The code of the program as the driver gets it. An error: why it is the one the pack has.
pub(in crate::render) fn without_a_look(code: &[u8]) -> (Cow<'_, [u8]>, Result<(), Why>) {
    let new = changed(code, b"no quick looks..", |code| {
        let read = read(code, None)?;
        let new = write(code, &read, question(&read)?)?;
        Ok(Some(read.with(code, &new)))
    });
    match new {
        Ok(Some(new)) => (Cow::Owned(new), Ok(())),
        Ok(None) => (Cow::Borrowed(code), Err(OTHER)),
        Err(why) => (Cow::Borrowed(code), Err(why)),
    }
}

/// The step that asks whether the bit is not there: `word & 4 == 0`.
fn question(read: &Read) -> Result<usize, Why> {
    let (body, module) = (&read.body, &read.module);
    let steps = |code, does| (1..body.steps.len()).filter_map(move |at| two(body, at, code).filter(|step| step.1 == does).map(|(of, _)| (at, of)));
    let with = |does, n| steps(BINARY, does).filter(move |(_, [_, by])| module.number(*by) == Some(n));
    // (Other words are asked for their third bit as well.)
    let words: Vec<usize> = with(SHIFTS_DOWN, MAPS).map(|(_, [word, _])| word).collect();
    let bits: Vec<usize> = with(ANDS, LOOK).filter(|(_, [word, _])| words.contains(word)).map(|(at, _)| body.steps[at].before).collect();
    let asked: Vec<usize> = steps(COMPARE, EQUALS).filter(|(_, [bit, other])| bits.contains(bit) && module.number(*other) == Some(0)).map(|(at, _)| at).collect();
    let [at] = asked[..] else { return Err("it does not ask for the quick look where it should") };
    // Nobody else goes by the bit.
    let others = (1..body.steps.len()).filter(|&i| i != at && values(body, i).any(|(_, value)| bits.contains(&value))).count();
    if bits.len() == 1 && others == 0 { Ok(at) } else { Err("it has another use for the quick look's bit") }
}

/// The code once more, with the question at step `at` asked of nought itself: what stands in the function's block. `code`: where it was read.
fn write(code: &[u8], read: &Read, at: usize) -> Result<Vec<u32>, Why> {
    let (body, width) = (&read.body, read.width);
    let mut out = Written { words: Vec::with_capacity(body.numbers.len() / 2 + body.steps.len()), ..Written::default() };
    for (i, step) in body.steps.iter().enumerate() {
        let mut numbers = body.numbers[step.numbers.clone()].to_vec();
        if i == at {
            numbers[0] = numbers[1];
        }
        out.record(width, step.code, numbers.into_iter());
        if i == 0 {
            let (width_within, words) = body.constants.clone().ok_or(OTHER)?;
            out.block(width, CONSTANTS, width_within, code[words].as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)));
        }
    }
    if let Some((width_within, records)) = &body.attached {
        let mut within = Written::default();
        records.iter().for_each(|record| within.record(*width_within, 11, record.iter().copied()));
        out.block(width, ATTACHED, *width_within, within.end(*width_within).into_iter());
    }
    Ok(out.end(width))
}

#[cfg(test)]
mod tests {
    use super::super::super::pipelines::tests::compiled;
    use super::super::tests::code_of;
    use super::*;

    /// Two words are asked for their third bit, and one of them says how many maps there are.
    const LOOKS: &str = "ByteAddressBuffer from : register(t0); RWByteAddressBuffer to : register(u0);
        [numthreads(8, 8, 1)] void main(uint3 at : SV_DispatchThreadID) {
            const uint says = from.Load(0), other = from.Load(4);
            uint keep = from.Load(16 + 4 * at.x);
            if ((says >> 19 & 7) > at.y && !((says & 4) == 0 || from.Load(8) == 0)) keep = from.Load(64 + 4 * at.y) > 9 ? 0 : keep;
            if ((other & 4) == 0) keep += from.Load(12);
            to.Store(4 * at.x, keep | (says & 8));
        }";

    /// The numbers of all steps of a program.
    fn steps(program: &[u8]) -> Vec<(u64, Vec<u64>)> {
        let body = read(code_of(program), None).unwrap().body;
        body.steps.iter().map(|s| (s.code, body.numbers[s.numbers.clone()].to_vec())).collect()
    }

    /// The one step that is another now, before and after.
    fn changed_step(was: &[u8], now: &[u8]) -> [Vec<u64>; 2] {
        assert_eq!(now[4..20], emit::container_digest(now));
        let (was, now) = (steps(was), steps(now));
        assert_eq!(was.len(), now.len());
        let others: Vec<_> = was.into_iter().zip(now).filter(|(a, b)| a != b).collect();
        let [((COMPARE, was), (COMPARE, now))] = &others[..] else { panic!("{others:?}") };
        [was.clone(), now.clone()]
    }

    #[test]
    fn the_question_gets_a_no_and_nothing_else_changes() {
        let Some(program) = compiled("cs_6_6", LOOKS) else { return };
        let (new, came) = without_a_look(&program);
        assert_eq!(came, Ok(()));
        let [was, now] = changed_step(&program, &new);
        assert!(was[0] != was[1] && was[2] == EQUALS);
        assert_eq!(now, [was[1], was[1], EQUALS]);
        // Once more there is nothing to be found, and the program stays.
        let (same, came) = without_a_look(&new);
        assert!(came.is_err() && same == new);
    }

    #[test]
    fn a_program_that_asks_in_another_way_stays() {
        for (what, instead) in [("says >> 19 & 7", "says >> 20 & 7"), ("(says & 4) == 0", "(says & 2) == 0"), ("(says & 8)", "(says & 4)")] {
            assert!(LOOKS.contains(what));
            let Some(program) = compiled("cs_6_6", &LOOKS.replace(what, instead)) else { return };
            let (same, came) = without_a_look(&program);
            assert!(came.is_err() && same == program, "{instead}");
        }
        assert!(without_a_look(b"DXBC").1.is_err() && without_a_look(&[]).1.is_err());
    }

    #[test]
    fn it_is_the_program_that_sorts_the_blocks() {
        let [first, second] = sun_tiles::PROGRAMS;
        assert!(!concern(first) && concern(second) == sun_tiles::wanted());
    }

    /// The game's own, in both of its forms: `HUSTLER_TEST_PROGRAMS`, a folder with `<hash>.compute.<form>.dxil`. What comes out goes into the folder
    /// `HUSTLER_TEST_MADE`, if there is one, for Microsoft's validator.
    #[test]
    #[ignore = "needs a folder of the pack's programs"]
    fn both_forms_of_the_games_program_ask_no_more() {
        let folder = std::path::PathBuf::from(std::env::var_os("HUSTLER_TEST_PROGRAMS").expect("a folder"));
        for form in 0..2 {
            let name = format!("{:016x}.compute.{form}.dxil", sun_tiles::PROGRAMS[1]);
            let program = std::fs::read(folder.join(&name)).unwrap();
            let (new, came) = without_a_look(&program);
            assert_eq!(came, Ok(()), "{name}");
            changed_step(&program, &new);
            // It goes through this one, too.
            let (limited, came) = super::super::view_numbers::limited(new.clone());
            assert_eq!(came, Ok(()), "{name}");
            if let Some(made) = std::env::var_os("HUSTLER_TEST_MADE") {
                let made = std::path::PathBuf::from(made);
                std::fs::write(made.join(&name), &new[..]).unwrap();
                std::fs::write(made.join(format!("limited-{name}")), &limited[..]).unwrap();
            }
        }
    }
}
