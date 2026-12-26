//! GI Ultra with more than 65,536 light probes: all of them get their light.
//!
//! GI Ultra has a light probe for each 8 x 8 pixels that are drawn, with 128 rays each. Two programs list those rays, each as a word: the number of its
//! probe in the lower 16 bits, that of the ray in the upper. The programs that trace the rays, and those that find out what light comes back, take the word
//! apart again and put what they have at `probe * 128 + ray`. The game was made for a probe for each 16 x 16 pixels, and those are never so many. But a
//! picture of 3440x1440 without an upscaler has 77,400 with Ultra. What was behind the 65,536th was taken for the first ones, so its places never got any
//! light, and the lowest 216 lines were a dark band. At 3840x2160 it would be the lower half.
//!
//! Here the two write such a probe in another form, and all that read them know both: bit 31 is set, the ray stands in bits 20 to 26 and the probe in the 20
//! below. That tells a million apart. No other word has bit 31 set (some of the programs read lists of pixels as well, with a line of the picture in the upper
//! half), and what comes of those is the same as before.
//!
//! It is all of these programs or none, or one would take the other form for a wrong place. So it is done only if the pack has every one of those that are
//! known here, as long as it was then ([`wanted`]), and a test goes through all of them. The four that trace the rays are Fidelity's mostly
//! ([`super::super::fidelity`]), which know the other form by themselves.
//!
//! `LARP_PROBE_WORDS=0` leaves them as the pack has them: with the band, to compare.
//!
//! (The form and the idea are Fidelity's, where it is done to the console's code: `larp-shader`, `emit/probe_words.rs`. It finds the same number of readers.)
use super::super::desc::Stage;
use super::super::pack::Pack;
use super::*;

const SWITCH: &str = "LARP_PROBE_WORDS";
/// As [`super::TAG`], for a program that goes through here.
pub(in crate::render) const TAG: &[u8] = b"probe words 1";

/// The two that list the rays: `CS_ScreenProbes_GenerateRayBins` before they are traced, `CS_ScreenProbes_GenerateShaderBins` after that. By hash, with the
/// length of the code.
const WRITERS: [(u64, u32); 2] = [(0x66d8_f8f6_a74f_eddb, 5280), (0xffdb_4344_5541_c981, 7096)];
/// Those that read what the two list, or what other lists have in the same form.
const READERS: [(u64, u32); 346] = include!("readers.in");

/// The last probe of the pack's form, whose number is all of these bits, and how far above it the ray stands.
const LAST: u64 = 0xFFFF;
const ABOVE: u64 = 16;
/// The same of the other form, and what marks a word of it.
const LAST_HERE: u32 = 0xF_FFFF;
const ABOVE_HERE: u32 = 20;
const MARK: u32 = 1 << 31;
/// A probe has 2 to the power of this many rays.
const RAYS: u64 = 7;
const LAST_RAY: u32 = (1 << RAYS) - 1;

/// What else a [`BINARY`] step and a [`COMPARE`] step do.
const SHIFTS_UP: u64 = 7;
pub(super) const SHIFTS_DOWN: u64 = 8;
const ORS: u64 = 11;
const IS_MORE: u64 = 34;
/// (With a sign.)
const IS_LESS: u64 = 40;

/// Whether nobody has switched it off.
pub(in crate::render) fn asked() -> bool {
    !std::env::var(SWITCH).is_ok_and(|v| v.trim() == "0")
}

/// Whether the pack's programs go through here: it has them all, as they were when this was made.
pub(in crate::render) fn wanted(pack: &Pack) -> bool {
    asked() && all_known(pack)
}

fn all_known(pack: &Pack) -> bool {
    let other = WRITERS.iter().chain(&READERS).find(|(hash, long)| pack.length(*hash, Stage::Compute) != Some(*long as usize));
    if let Some((hash, _)) = other {
        tracing::warn!("PC renderer: GI Ultra has light for 65,536 probes and no more: this pack has another compute program {hash:016x} than is known here");
    }
    other.is_none()
}

/// Whether program `hash` for computing is one of them.
pub(in crate::render) fn concern(hash: u64) -> bool {
    WRITERS.iter().any(|w| w.0 == hash) || READERS.binary_search_by_key(&hash, |r| r.0).is_ok()
}

/// The code of program `hash` of the pack's as the driver gets it. An error: why it is the one the pack has.
pub(in crate::render) fn both_forms(hash: u64, code: &[u8]) -> (Cow<'_, [u8]>, Result<(), Why>) {
    match other_form(WRITERS.iter().any(|w| w.0 == hash), code) {
        Ok(new) => (Cow::Owned(new), Ok(())),
        Err(why) => (Cow::Borrowed(code), Err(why)),
    }
}

/// A program, a DXIL container, that knows both forms.
fn other_form(writes: bool, container: &[u8]) -> Result<Vec<u8>, Why> {
    let new = changed(container, b"more than 65,536", |code| {
        let read = read(code, None)?;
        let change = if writes { writer(&read)? } else { reader(&read)? };
        let new = change.write(code, &read)?;
        Ok(Some(read.with(code, &new)))
    })?;
    new.ok_or(OTHER)
}

/// What a step does with two values that are there before it: which, and what.
pub(super) fn two(body: &Body, at: usize, code: u64) -> Option<([usize; 2], u64)> {
    let step = &body.steps[at];
    // (Else the first is still to come, and its type stands behind it.)
    if step.code != code || step.named != 0b11 {
        return None;
    }
    let numbers = &body.numbers[step.numbers.clone()];
    let value = |i: usize| step.before.checked_sub(numbers[i] as usize);
    Some(([value(0)?, value(1)?], numbers[2]))
}

/// New steps in a program, all of them behind one of its own, and what is read there in the place of what.
struct Change {
    /// The step before the new ones. It gives a value.
    behind: usize,
    /// New constants ([`Read::constants`]).
    numbers: Vec<u32>,
    /// (By the numbers values have when all of this is there.)
    new: New,
    /// Values, and those that are read in their place from there on.
    instead: Vec<(usize, usize)>,
    /// Comparisons from there on, and which two values each has now.
    compared: Vec<(usize, [usize; 2])>,
    /// The number of the first value a step gives.
    base: usize,
}

impl Change {
    fn behind(body: &Body, behind: usize, numbers: Vec<u32>) -> Result<Change, Why> {
        let base = body.steps.get(1).ok_or(OTHER)?.before;
        let new = New { base: body.steps[behind].before + numbers.len() + 1, steps: Vec::new(), nought: 0, sums: 0 };
        Ok(Change { behind, numbers, new, instead: Vec::new(), compared: Vec::new(), base })
    }

    /// The value that is a new constant.
    fn number(&self, i: usize) -> usize {
        self.base + i
    }

    /// A value of the program's that is there before the new steps, by the number it has now.
    fn old(&self, value: usize) -> usize {
        if value < self.base { value } else { value.wrapping_add(self.numbers.len()) }
    }

    fn step(&mut self, code: u64, values: [usize; 2], does: u64) -> usize {
        self.new.step(code, &[values[0] as u64, values[1] as u64, does], 0..2)
    }

    /// Has the one value read in the place of `of` if `when`, and that one else.
    fn choose(&mut self, when: usize, one: usize, of: usize) {
        let chosen = self.new.step(SELECT, &[one as u64, self.old(of) as u64, when as u64], 0..3);
        self.instead.push((of, chosen));
    }

    /// The code once more with all of this in it: what stands in the function's block. `code`: where it was read.
    fn write(&self, code: &[u8], read: &Read) -> Result<Vec<u32>, Why> {
        let (body, width) = (&read.body, read.width);
        let (last, more) = (body.steps[self.behind].before, self.new.steps.len());
        let now = |value: usize| self.old(value).wrapping_add(if value > last { more } else { 0 });
        let mut out = Written { words: Vec::with_capacity(body.numbers.len() / 2 + body.steps.len()), ..Written::default() };
        let mut numbers = Vec::new();
        for (at, step) in body.steps.iter().enumerate() {
            numbers.clear();
            numbers.extend_from_slice(&body.numbers[step.numbers.clone()]);
            if at == 0 {
                out.record(width, step.code, numbers.iter().copied());
                let (width_within, words) = read.constants(code, &self.numbers, false)?;
                out.block(width, CONSTANTS, width_within, words.into_iter());
                continue;
            }
            let before = now(step.before);
            if let Some((_, two)) = self.compared.iter().find(|c| c.0 == at) {
                (numbers[0], numbers[1]) = ((before - two[0]) as u64, (before - two[1]) as u64);
            } else {
                for (i, value) in values(body, at) {
                    let value = match self.instead.iter().find(|(of, _)| *of == value) {
                        Some(&(_, chosen)) if at > self.behind => chosen,
                        Some(_) => return Err(OTHER),
                        None => now(value),
                    };
                    let back = before as i64 - value as i64;
                    numbers[i] = if step.code == PHI { back.unsigned_abs() << 1 | u64::from(back < 0) } else { u64::from(back as u32) };
                }
            }
            out.record(width, step.code, numbers.iter().copied());
            if at == self.behind {
                self.new.steps.iter().for_each(|(code, numbers)| out.record(width, *code, numbers.iter().copied()));
            }
        }
        if let Some((width_within, records)) = &body.attached {
            let mut within = Written::default();
            for record in records {
                numbers.clear();
                numbers.extend_from_slice(record);
                // (The first of the steps is not counted there.)
                if numbers[0] >= self.behind as u64 {
                    numbers[0] += more as u64;
                }
                within.record(*width_within, 11, numbers.iter().copied());
            }
            out.block(width, ATTACHED, *width_within, within.end(*width_within).into_iter());
        }
        Ok(out.end(width))
    }
}

/// A program that lists rays: where it makes `ray << 16 | probe`, a probe behind the last one that fits gets the other form.
fn writer(read: &Read) -> Result<Change, Why> {
    let (body, module) = (&read.body, &read.module);
    // What each value is made of that two others and a constant make.
    let mut made: HashMap<usize, (usize, u64, u64)> = HashMap::new();
    let mut found = Vec::new();
    for at in 1..body.steps.len() {
        let Some(([a, b], does)) = two(body, at, BINARY) else { continue };
        if let Some(n) = module.number(b) {
            made.insert(body.steps[at].before, (a, does, n));
        } else if does == ORS {
            for (ray, probe) in [(a, b), (b, a)] {
                let Some(&(ray, SHIFTS_UP, ABOVE)) = made.get(&ray) else { continue };
                // Both are parts of a thread's number.
                if let (Some(&(one, ANDS, 127)), Some(&(same, SHIFTS_DOWN, RAYS))) = (made.get(&ray), made.get(&probe))
                    && one == same
                {
                    found.push((at, ray, probe));
                }
            }
        }
    }
    let [(at, ray, probe)] = found[..] else { return Err("it does not make a ray's word where it should") };
    let mut change = Change::behind(body, at, vec![LAST as u32, ABOVE_HERE, MARK])?;
    let [last, above, mark] = [0, 1, 2].map(|i| change.number(i));
    let (ray, probe) = (change.old(ray), change.old(probe));
    let behind = change.step(COMPARE, [probe, last], IS_MORE);
    let ray = change.step(BINARY, [ray, above], SHIFTS_UP);
    let both = change.step(BINARY, [ray, probe], ORS);
    let marked = change.step(BINARY, [both, mark], ORS);
    change.choose(behind, marked, body.steps[at].before);
    Ok(change)
}

/// A program that reads such a list: where it takes the word apart that is a ray's place, it asks for the mark.
fn reader(read: &Read) -> Result<Change, Why> {
    let (body, module) = (&read.body, &read.module);
    let is = |value: usize, n: u64| module.number(value) == Some(n);
    // The lower halves of words, the upper ones and lower ones times 128, by the value each is: of which word, and by which step.
    let (mut lower, mut upper, mut times) = (HashMap::new(), HashMap::new(), HashMap::new());
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for at in 1..body.steps.len() {
        let value = body.steps[at].before;
        if body.steps[at].code == PHI {
            // (What a half and constants come together in is that half still.)
            let mut of = values(body, at).map(|(_, v)| v).filter(|&v| module.constant(v).is_none());
            if let Some(first) = of.next()
                && of.all(|v| v == first)
            {
                for halves in [&mut lower, &mut upper] {
                    if let Some(&half) = halves.get(&first) {
                        halves.insert(value, half);
                    }
                }
            }
            continue;
        }
        let Some(([a, b], does)) = two(body, at, BINARY) else { continue };
        match does {
            ANDS if is(b, LAST) => drop(lower.insert(value, (a, at))),
            SHIFTS_DOWN if is(b, ABOVE) => drop(upper.insert(value, (a, at))),
            SHIFTS_UP if is(b, RAYS) => drop(lower.get(&a).map(|&half| times.insert(value, half))),
            ADDS => {
                for (probe, ray) in [(a, b), (b, a)] {
                    if let (Some(&(word, low)), Some(&(same, high))) = (times.get(&probe), upper.get(&ray))
                        && word == same
                        && !found.contains(&(word, low, high))
                    {
                        found.push((word, low, high));
                    }
                }
            }
            _ => {}
        }
    }
    let [(word, low, high)] = found[..] else { return Err("it does not make a ray's place of one word") };
    let behind = low.max(high);
    let mut change = Change::behind(body, behind, vec![0, LAST_HERE, ABOVE_HERE, LAST_RAY])?;
    // Whatever else is made of the word itself. (The compiler has `word >> 16 > n` as a question to the whole word.)
    let mut asked = Vec::new();
    for at in (1..body.steps.len()).filter(|&at| at != low && at != high) {
        if values(body, at).any(|(_, value)| value == word) {
            match two(body, at, COMPARE) {
                Some(([a, b], IS_MORE)) if a == word && at > behind && module.number(b).is_some_and(|n| n & LAST == LAST) => {
                    asked.push((at, change.numbers.len()));
                    change.numbers.push((module.number(b).unwrap_or_default() >> ABOVE) as u32);
                }
                _ => return Err("it has another use for the word"),
            }
        }
    }
    // (With the constants there are now.)
    change.new.base = body.steps[behind].before + change.numbers.len() + 1;
    let [nought, last, above, last_ray] = [0, 1, 2, 3].map(|i| change.number(i));
    let word = change.old(word);
    let marked = change.step(COMPARE, [word, nought], IS_LESS);
    let probe = change.step(BINARY, [word, last], ANDS);
    let high_part = change.step(BINARY, [word, above], SHIFTS_DOWN);
    let ray = change.step(BINARY, [high_part, last_ray], ANDS);
    change.choose(marked, probe, body.steps[low].before);
    change.choose(marked, ray, body.steps[high].before);
    let ray = change.instead[1].1;
    change.compared = asked.into_iter().map(|(at, n)| (at, [ray, change.number(n)])).collect();
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::super::super::pack::tests::real;
    use super::super::tests::code_of;
    use super::*;

    #[test]
    fn the_programs_are_found_by_their_hash() {
        assert!(READERS.windows(2).all(|two| two[0].0 < two[1].0));
        assert!(WRITERS.iter().chain(&READERS).all(|p| concern(p.0)) && !concern(0) && !concern(u64::MAX));
        assert!(WRITERS.iter().all(|w| READERS.binary_search_by_key(&w.0, |r| r.0).is_err()));
    }

    /// Some of them out of a folder, where the pack is not at hand: `HUSTLER_TEST_PROGRAMS` has `<hash>.compute.0.dxil`, each with its `.bind`. The card is asked
    /// for a pipeline of either form. What comes out goes into the folder `HUSTLER_TEST_MADE`, if there is one, for Microsoft's validator.
    #[test]
    #[ignore = "needs a folder of the pack's programs"]
    fn the_card_takes_the_other_form_of_the_programs_of_a_folder() {
        use super::super::super::{bindings::Bindings, rootsig, testgpu::Gpu};
        use windows::Win32::Graphics::Direct3D12::{D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_SHADER_BYTECODE, ID3D12PipelineState, ID3D12RootSignature};
        let folder = std::path::PathBuf::from(std::env::var_os("HUSTLER_TEST_PROGRAMS").expect("a folder"));
        let made = std::env::var_os("HUSTLER_TEST_MADE").map(std::path::PathBuf::from);
        let card = Gpu::get();
        let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "dxil")).collect();
        files.sort();
        let (mut seen, mut refused) = (0, Vec::new());
        for file in files {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let hash = u64::from_str_radix(&name[..16], 16).unwrap();
            if !name.contains(".compute.") || !concern(hash) {
                continue;
            }
            let code = std::fs::read(&file).unwrap();
            let long = WRITERS.iter().chain(&READERS).find(|p| p.0 == hash).unwrap().1;
            assert_eq!(code.len(), long as usize, "{name}");
            let (new, came) = both_forms(hash, &code);
            assert_eq!(came, Ok(()), "{name}");
            seen += 1;
            if let Some(made) = &made {
                std::fs::write(made.join(format!("{hash:016x}.compute.dxil")), &new[..]).unwrap();
            }
            let Some(card) = &card else { continue };
            let bindings = Bindings::read(&std::fs::read(file.with_extension("bind")).unwrap()).unwrap();
            let signature = rootsig::build(&[(Stage::Compute, &bindings)], false).unwrap().bytes;
            let takes = [("as it was", &code[..]), ("with both forms", &new[..])].map(|(form, code)| {
                println!("{hash:016x} {form}");
                // SAFETY: a signature D3D12 wrote itself, and a description that is whole while this is asked.
                unsafe {
                    let signature: ID3D12RootSignature = card.device.CreateRootSignature(0, &signature).unwrap();
                    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                        pRootSignature: std::mem::transmute_copy(&signature),
                        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                        ..Default::default()
                    };
                    card.device.CreateComputePipelineState::<ID3D12PipelineState>(&desc).map(drop).map_err(|e| e.to_string())
                }
            });
            println!("{hash:016x}: as it was {:?}, with both forms {:?}", takes[0], takes[1]);
            if takes[0].is_ok() && takes[1].is_err() {
                refused.push(hash);
            }
        }
        println!("{seen} programs, {} refused in the other form alone", refused.len());
        assert!(seen > 0 && refused.is_empty(), "{refused:x?}");
    }

    /// Over the game's own: all that are known here are there, and each comes out with the new steps and nothing else. If somebody's file has a fault,
    /// that brings a reason or another program with a fault, and nothing worse.
    #[test]
    #[ignore = "needs the pack (`HUSTLER_TEST_PACK`)"]
    fn every_program_that_is_known_here_takes_the_other_form() {
        let pack = Pack::open(&real()).unwrap();
        assert!(all_known(&pack));
        for (hash, _) in WRITERS.iter().chain(&READERS) {
            let program = pack.find(*hash, Stage::Compute).unwrap().code;
            let (new, came) = both_forms(*hash, &program);
            assert_eq!(came, Ok(()), "{hash:016x}");
            assert_eq!(new[4..20], emit::container_digest(&new), "{hash:016x}");
            let [was, now] = [&program[..], &new].map(|p| read(code_of(p), None).unwrap().body);
            // (Of the first step that is new on: a comparison at the writers, and at the readers one, too.)
            let more = now.steps.len() - was.steps.len();
            assert_eq!(more, if READERS.binary_search_by_key(hash, |r| r.0).is_ok() { 6 } else { 5 }, "{hash:016x}");
            let codes = |body: &Body| body.steps.iter().map(|s| s.code).collect::<Vec<_>>();
            let (was, mut now) = (codes(&was), codes(&now));
            let at = (1..was.len()).find(|&at| was[at] != now[at]).unwrap();
            now.drain(at..at + more);
            assert!(now == was, "{hash:016x}");
        }
        for (hash, _) in WRITERS.iter().chain(&READERS[..2]) {
            let program = pack.find(*hash, Stage::Compute).unwrap().code;
            let (mut refused, mut n) = (0, 0x9e37_79b9_7f4a_7c15_u64);
            for i in 0..600 {
                n ^= n << 13;
                n ^= n >> 7;
                n ^= n << 17;
                let mut code = program.to_vec();
                let at = n as usize % code.len();
                if i % 3 == 0 { code.truncate(at) } else { code[at] ^= 1 << (n >> 40 & 7) }
                refused += u32::from(both_forms(*hash, &code).1.is_err());
            }
            assert!(refused > 100, "{refused}");
        }
    }
}
