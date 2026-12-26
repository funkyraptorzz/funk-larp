//! No program looks for a view behind the end of the heap.
//!
//! The pack's programs take the numbers of most views from what the engine wrote for the console: a word of a buffer, of which 27 bits are the number. Those are
//! up to 134 million, and nothing asks whether there are so many. Where the engine's data is not there yet, or is something else already, any number may
//! stand there. The heap has a million places, which is as many as cards take. What a card does with a number behind its heap is nowhere said: NVIDIA's have hung,
//! and AMD's have been taken from the game, with regular Fidelity, when a program that computes looked at place 16,777,088 on the way into the world. Since
//! then all of that one's programs ask first (`larp-shader`, `emit/shader.rs`: `set_view_heap_limit`), and take the heap's last place for each number
//! behind it. There is a view of nothing in it, always.
//!
//! Here the pack's finished programs do the same: behind the step that gives a view's number stand two more, a question and a choice, and the view is looked for
//! with what comes of them. Where a program writes, that is a view of nothing to write ([`drops`]). Whatever cannot be too great is left alone: numbers in the
//! code, and those of which so few bits are left that they fit. The same is done for Fidelity's own programs that are written by hand.
//!
//! **Radeons.** The compiler of AMD's driver ends the program (RX 9060 XT, 9070 and 9070 XT) where a program asks for the size of a buffer by the same handle it
//! reads the buffer by, if that handle is not said to differ from lane to lane. So with AMD's cards such a question gets a handle of its own, of the same view,
//! that is said to. (Fidelity's, `emit/lower.rs`: `size_view_handle`; from DexNom's VIctory and Darner.)
//!
//! `LARP_VIEW_LIMIT=0` leaves the programs as they are.
use super::super::views::{self, drops};
use super::*;

const SWITCH: &str = "LARP_VIEW_LIMIT";
/// As [`super::TAG`], for a program that goes through here.
pub(in crate::render) const TAG: &[u8] = b"view numbers 1";

/// The heap's last place, a view of nothing.
const LAST: u32 = views::SLOTS - 1;

const SIZE_OF: u64 = 72;
const HANDLE_OF_HEAP: u64 = 218;
const THE_LESSER: u64 = 40;
/// What else a [`BINARY`] step and a [`COMPARE`] step do.
const SHIFTS_DOWN: u64 = 8;
const IS_BELOW: u64 = 36;
/// What a program says of a handle if it writes there.
const WRITTEN: u64 = 1 << 12;
/// What a program says of itself if it looks for views in the heap by their numbers.
const BY_NUMBER: u64 = 1 << 25;

/// Whether programs go through here: nobody has switched it off.
pub(in crate::render) fn wanted() -> bool {
    !std::env::var(SWITCH).is_ok_and(|v| v.trim() == "0")
}

/// Whether a program, a DXIL container, looks for views in the heap by their numbers.
pub(in crate::render) fn concern(container: &[u8]) -> bool {
    let says = |all: Container| all.part(FourCC(*b"SFI0")).and_then(|part| part.data.first_chunk().map(|eight| u64::from_le_bytes(*eight)));
    Container::parse(container).ok().and_then(says).is_some_and(|says| says & BY_NUMBER != 0)
}

/// The code of a program as the driver gets it. An error: why it is the one it was.
pub(in crate::render) fn limited(code: Cow<'_, [u8]>) -> (Cow<'_, [u8]>, Result<(), Why>) {
    match all_limited(&code, super::super::fidelity::host::radeon()) {
        Ok(Some(new)) => (Cow::Owned(new), Ok(())),
        Ok(None) => (code, Ok(())),
        Err(why) => (code, Err(why)),
    }
}

/// Whether a program asks for the size of a buffer by the handle it reads it by, which AMD's compiler falls over. (Or cannot be read, and nobody knows.)
pub(in crate::render) fn shares(container: &[u8]) -> bool {
    let code = || DxilProgram::parse(Container::parse(container).ok()?.part(FourCC::DXIL)?.data).ok().map(|program| program.bitcode);
    concern(container) && code().and_then(|code| read(code, None).ok()).is_none_or(|read| !handles(&read).sizes.is_empty())
}

/// A program, a DXIL container, that asks before it looks. `radeon`: it is for a card of AMD's. None: it has no need to change.
fn all_limited(container: &[u8], radeon: bool) -> Result<Option<Vec<u8>>, Why> {
    changed(container, b"no view too far.", |code| {
        let read = read(code, None)?;
        let limits = Limits::of(&read, radeon);
        if limits.looks.is_empty() && limits.sizes.is_empty() {
            return Ok(None);
        }
        let new = limits.write(code, &read)?;
        Ok(Some(read.with(code, &new)))
    })
}

/// The step that gives a value of the code's own.
fn giver(body: &Body, value: usize) -> Option<usize> {
    // (A step that gives none has as many before it as the next one.)
    let at = body.steps.partition_point(|step| step.before <= value).checked_sub(1)?;
    (at > 0 && body.steps[at].before == value).then_some(at)
}

/// The function's number a call begins with, and its numbers behind that.
fn call<'a>(read: &'a Read, at: usize) -> Option<(u64, &'a [u64])> {
    let step = &read.body.steps[at];
    let numbers = &read.body.numbers[step.numbers.clone()];
    if step.code != CALL || numbers.len() < 5 {
        return None;
    }
    let value = |i: usize| step.before.checked_sub(numbers[i] as usize);
    read.module.functions.get(value(3)?).copied().flatten()?;
    Some((read.module.number(value(4)?)?, &numbers[5..]))
}

/// Whether a value is a place of the heap whatever is read.
fn fits(read: &Read, value: usize) -> bool {
    let (body, module) = (&read.body, &read.module);
    let place = |n: u64| n <= u64::from(LAST);
    if module.number(value).is_some_and(place) {
        return true;
    }
    let Some(at) = giver(body, value) else { return false };
    let (step, numbers) = (&body.steps[at], &body.numbers[body.steps[at].numbers.clone()]);
    let known = |i: usize| step.before.checked_sub(*numbers.get(i)? as usize).and_then(|v| module.number(v));
    match step.code {
        BINARY if step.named == 0b11 => match numbers[2] {
            ANDS => [0, 1].into_iter().filter_map(known).any(place),
            SHIFTS_DOWN => known(1).is_some_and(|n| n < 32 && place(u64::from(u32::MAX) >> n)),
            _ => false,
        },
        // (Fidelity's own way to ask. What its programs write is found in lists of ours, whose numbers fit.)
        CALL => matches!(call(read, at), Some((THE_LESSER, [_, _]))) && [5, 6].into_iter().filter_map(known).any(place),
        _ => false,
    }
}

/// Where a view is looked for: the call, the value that is its number, and the place that has nothing for it.
#[derive(Clone, Copy)]
struct Look {
    at: usize,
    number: usize,
    nothing: u32,
}

/// The place that has nothing for a program with a handle that is said to be this: an empty view to read, or one to write in the way it is written.
/// (An empty one to read where a program writes has cost Fidelity cards of the RTX 50 series.)
fn nothing(is: Option<[u64; 2]>) -> u32 {
    // (The kinds of resources, of which a buffer of structures is the twelfth, and the kinds of numbers, of which the first seven are whole ones.)
    match is {
        Some([is, of]) if is & WRITTEN != 0 => drops((is & 0xff).min(11) as u8 | if (1..=7).contains(&(of & 0xff)) { 0x80 } else { 0 }),
        _ => LAST,
    }
}

/// What a program has of handles.
#[derive(Default)]
struct Handles {
    /// Where it looks for views at numbers nobody asked about, rising.
    open: Vec<Look>,
    /// How many views it looks for.
    #[cfg(test)]
    all: usize,
    /// Questions for the size of a buffer by a handle that is not said to differ from lane to lane, rising: the call, the one that says what the handle is, and
    /// the one that makes it.
    sizes: Vec<[usize; 3]>,
}

fn handles(read: &Read) -> Handles {
    let (body, module) = (&read.body, &read.module);
    // Each handle by its value: the call that makes it, and the view's number and whether lanes differ. Those that are said to be something: the call that says
    // it, the handle it is said of, and what.
    let mut made: HashMap<usize, (usize, usize, bool)> = HashMap::new();
    let mut said: HashMap<usize, (usize, usize, [u64; 2])> = HashMap::new();
    let (mut all, mut sizes) = (Vec::new(), Vec::new());
    for at in 1..body.steps.len() {
        let before = body.steps[at].before;
        let value = |back: u64| before.checked_sub(back as usize).filter(|&value| value < before);
        let known = |back: u64| value(back).and_then(|v| module.number(v));
        match call(read, at) {
            // (Handles of samplers are made in the same way, out of another heap. All of theirs are asked about.)
            Some((HANDLE_OF_HEAP, &[number, sampler, differs])) if known(sampler) == Some(0) => {
                // (A number that is still to come, as in a part of the code nobody gets to, stays as it is.)
                let number = value(number);
                all.push((at, number));
                if let Some(number) = number {
                    made.insert(before, (at, number, known(differs) != Some(0)));
                }
            }
            Some((ANNOTATE_HANDLE, &[handle, is])) => {
                if let (Some(handle), Some(Constant::Two(is))) = (value(handle), value(is).and_then(|v| module.constant(v)))
                    && let [Some(is), Some(of)] = is.map(|v| module.number(v as usize))
                {
                    said.insert(before, (at, handle, [is, of]));
                }
            }
            Some((SIZE_OF, &[handle, _level])) => {
                // (Buffers of numbers, of bytes and of structures.)
                if let Some(&(says, of, [is, _])) = value(handle).and_then(|handle| said.get(&handle))
                    && let (Some(&(makes, _, false)), 10..=12) = (made.get(&of), is & 0xff)
                {
                    sizes.push([at, says, makes]);
                }
            }
            _ => {}
        }
    }
    // (One handle may be said to be several things, if their numbers are the same. If one of them is written, it is that.)
    let mut what: HashMap<usize, [u64; 2]> = HashMap::new();
    let mut calls: Vec<_> = said.into_values().collect();
    calls.sort_unstable();
    for (_, handle, is) in calls {
        let so_far = what.entry(handle).or_insert(is);
        if so_far[0] & WRITTEN == 0 {
            *so_far = is;
        }
    }
    let open = all.iter().filter_map(|&(at, number)| {
        let number = number.filter(|&number| !fits(read, number))?;
        Some(Look { at, number, nothing: nothing(what.get(&body.steps[at].before).copied()) })
    });
    Handles {
        open: open.collect(),
        #[cfg(test)]
        all: all.len(),
        sizes,
    }
}

/// Two steps more in a program. Each gives a value, and the second one's is what they are for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum More {
    /// A question whether this value is a place of the heap, and the choice between it and a place that has nothing.
    Asks { value: usize, nothing: u32 },
    /// The calls at these steps once more, that make a handle and say what it is, but it is said to differ from lane to lane.
    Handle { makes: usize, says: usize },
}

/// Questions and choices for a program, and what is looked for with what comes of them; and handles for the sizes of buffers.
struct Limits {
    looks: Vec<Look>,
    /// Calls that ask for a size, rising, with the one that says what their handle is.
    sizes: Vec<(usize, usize)>,
    /// The places that have nothing: new constants ([`Read::constants`]). The first is the heap's last, which the questions are about.
    places: Vec<u32>,
    /// What is new, each with the step it stands behind; by those steps, rising.
    more: Vec<(usize, More)>,
    /// The number of the first value a step gives.
    base: usize,
}

impl Limits {
    fn of(read: &Read, radeon: bool) -> Limits {
        let body = &read.body;
        let Handles { open: looks, mut sizes, .. } = handles(read);
        sizes.retain(|_| radeon);
        let mut more: Vec<_> = looks.iter().filter_map(|look| Some((giver(body, look.number)?, More::Asks { value: look.number, nothing: look.nothing }))).collect();
        for (at, _) in &mut more {
            // (Those that say what comes from where stand before all else of their part of the code.)
            while body.steps[*at].code == PHI && body.steps.get(*at + 1).is_some_and(|next| next.code == PHI) {
                *at += 1;
            }
        }
        more.extend(sizes.iter().map(|&[_, says, makes]| (says, More::Handle { makes, says })));
        more.sort_unstable();
        more.dedup();
        let mut places = vec![LAST];
        for look in &looks {
            if !places.contains(&look.nothing) {
                places.push(look.nothing);
            }
        }
        let sizes = sizes.into_iter().map(|[at, says, _]| (at, says)).collect();
        Limits { looks, sizes, places, more, base: body.steps.get(1).map_or(0, |first| first.before) }
    }

    /// The code once more with all of that in it: what stands in the function's block. `code`: where it was read.
    fn write(&self, code: &[u8], read: &Read) -> Result<Vec<u32>, Why> {
        let (body, width) = (&read.body, read.width);
        // How many values there are behind each of those steps.
        let there: Vec<usize> = self.more.iter().map(|&(at, _)| body.steps.get(at + 1).map(|next| next.before).ok_or(OTHER)).collect::<Result<_, _>>()?;
        // (The new constants stand behind the function's own.)
        let yes = !self.sizes.is_empty();
        let constants = self.places.len() + usize::from(yes);
        // (A damaged program's step may name a value far behind all of them.)
        let now = |value: usize| value.wrapping_add(if value >= self.base { constants } else { 0 } + 2 * there.partition_point(|&n| n <= value));
        let place = |nothing: u32| self.places.iter().position(|&p| p == nothing).map(|i| self.base + i).ok_or(OTHER);
        // What the two steps give, by what they are.
        let mut given: HashMap<usize, usize> = HashMap::with_capacity(self.more.len());
        let find = |given: &HashMap<usize, usize>, of: More, behind: Option<usize>| {
            let i = self.more.binary_search(&(behind?, of)).ok()?;
            given.get(&i).copied()
        };
        let behind: HashMap<More, usize> = self.more.iter().map(|&(at, of)| (of, at)).collect();
        // The number a view is looked for with now.
        let number = |given: &HashMap<usize, usize>, look: &Look| {
            let of = More::Asks { value: look.number, nothing: look.nothing };
            // (A number in the code that is too great has no step that gives it.)
            find(given, of, behind.get(&of).copied()).map_or_else(|| place(look.nothing), Ok)
        };

        let mut out = Written { words: Vec::with_capacity(body.numbers.len() / 2 + body.steps.len()), ..Written::default() };
        let mut numbers = Vec::new();
        let (mut more, mut looks, mut sizes) = (self.more.iter().enumerate().peekable(), self.looks.iter().peekable(), self.sizes.iter().peekable());
        // The numbers of a step, by those values have now. `own`: how many values there are before it.
        let renumbered = |at: usize, own: usize, numbers: &mut Vec<u64>| {
            let step = &body.steps[at];
            numbers.clear();
            numbers.extend_from_slice(&body.numbers[step.numbers.clone()]);
            for (i, value) in values(body, at) {
                let back = own as i64 - now(value) as i64;
                numbers[i] = if step.code == PHI { back.unsigned_abs() << 1 | u64::from(back < 0) } else { u64::from(back as u32) };
            }
        };
        for (at, step) in body.steps.iter().enumerate() {
            if at == 0 {
                out.record(width, step.code, body.numbers[step.numbers.clone()].iter().copied());
                let (width_within, words) = read.constants(code, &self.places, yes)?;
                out.block(width, CONSTANTS, width_within, words.into_iter());
                continue;
            }
            let before = now(step.before);
            renumbered(at, before, &mut numbers);
            if let Some(look) = looks.next_if(|look| look.at == at) {
                numbers[5] = (before - number(&given, look)?) as u64;
            }
            if let Some(&(_, says)) = sizes.next_if(|size| size.0 == at) {
                let of = self.sizes_handle(says).ok_or(OTHER)?;
                numbers[5] = (before - find(&given, of, Some(says)).ok_or(OTHER)?) as u64;
            }
            out.record(width, step.code, numbers.iter().copied());
            while let Some((i, &(_, new))) = more.next_if(|(_, new)| new.0 == at) {
                let (first, second) = (there[i] + constants + 2 * i, there[i] + constants + 2 * i + 1);
                match new {
                    More::Asks { value, nothing } => {
                        out.record(width, COMPARE, [first - now(value), first - place(LAST)?, IS_BELOW as usize].into_iter().map(|n| n as u64));
                        out.record(width, SELECT, [second - now(value), second - place(nothing)?, 1].into_iter().map(|n| n as u64));
                    }
                    More::Handle { makes, says } => {
                        renumbered(makes, first, &mut numbers);
                        if let Ok(look) = self.looks.binary_search_by_key(&makes, |look| look.at) {
                            numbers[5] = (first - number(&given, &self.looks[look])?) as u64;
                        }
                        numbers[7] = (first - (self.base + self.places.len())) as u64;
                        out.record(width, CALL, numbers.iter().copied());
                        renumbered(says, second, &mut numbers);
                        numbers[5] = 1;
                        out.record(width, CALL, numbers.iter().copied());
                    }
                }
                given.insert(i, second);
            }
        }
        if let Some((width_within, records)) = &body.attached {
            let mut within = Written::default();
            for record in records {
                numbers.clear();
                numbers.extend_from_slice(record);
                // (The first of the steps is not counted there.)
                numbers[0] += 2 * self.more.partition_point(|&(at, _)| at as u64 <= numbers[0]) as u64;
                within.record(*width_within, 11, numbers.iter().copied());
            }
            out.block(width, ATTACHED, *width_within, within.end(*width_within).into_iter());
        }
        Ok(out.end(width))
    }

    /// The new handle beside the one that is said at this step to be something.
    fn sizes_handle(&self, says: usize) -> Option<More> {
        self.more.iter().map(|new| new.1).find(|new| matches!(new, More::Handle { says: of, .. } if *of == says))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::pipelines::tests::compiled;
    use super::super::super::testgpu::{Gpu, committed};
    use super::super::tests::code_of;
    use super::*;
    use windows::Win32::Graphics::Direct3D12::*;

    /// How many views a program looks for, and how many of them at numbers nobody asked about.
    fn counted(container: &[u8]) -> (usize, usize) {
        let read = read(code_of(container), None).unwrap();
        let Handles { open, all, .. } = handles(&read);
        (all, open.iter().filter(|look| !asked(&read, look)).count())
    }

    /// Whether the number of a view is what a question and a choice give, with the right place where it is too great.
    fn asked(read: &Read, look: &Look) -> bool {
        let Some(at) = giver(&read.body, look.number).filter(|&at| read.body.steps[at].code == SELECT) else { return false };
        let of = |step: &Step| -> Vec<u64> { read.body.numbers[step.numbers.clone()].to_vec() };
        let (step, question) = (&read.body.steps[at], &read.body.steps[at - 1]);
        let (chosen, asked) = (of(step), of(question));
        let is = |value: u64, n: u32| read.module.number(value as usize) == Some(n.into());
        question.code == COMPARE
            && asked[2] == IS_BELOW
            && is(question.before as u64 - asked[1], LAST)
            && is(step.before as u64 - chosen[1], look.nothing)
            && chosen[2] == 1
            && step.before as u64 - chosen[0] == question.before as u64 - asked[0]
    }

    /// Looks for views at a word of its own, at some bits of one, at numbers a loop goes on to, at one of two, and at numbers that fit.
    const LOOKS: &str = "cbuffer Words : register(b0) { uint4 w; }; RWByteAddressBuffer to : register(u0);
        uint at(uint view, uint from) { ByteAddressBuffer b = ResourceDescriptorHeap[NonUniformResourceIndex(view)]; return b.Load(from); }
        #define SIGNATURE \"RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED), RootConstants(num32BitConstants=4, b0), UAV(u0)\"
        [RootSignature(SIGNATURE)] [numthreads(1, 1, 1)] void main(uint3 id : SV_DispatchThreadID) {
            to.Store(0, at(w.x, 0));
            to.Store(4, at(w.x & 0x7ffffff, 4) + at(w.x, 8));
            uint sum = 0, view = w.y;
            [loop] for (uint i = 0; i < w.z; ++i) { sum += at(view, 4 * i); view = at(view, 12) + w.w; }
            to.Store(8, sum);
            to.Store(12, at(w.z > 1 ? w.x : view, 0));
            to.Store(16, at(w.y >> 13, 0) + at(w.y & 0xfff, 0) + at(5, 4));
        }";

    #[test]
    fn a_program_asks_before_it_looks() {
        let Some(program) = compiled("cs_6_6", LOOKS) else { return };
        let (all, open) = counted(&program);
        assert!(all >= 7 && open >= 4 && open + 3 <= all, "{all}, {open}");
        assert!(concern(&program));
        let new = all_limited(&program, false).unwrap().expect("another form");
        assert_eq!(counted(&new), (all, 0));
        // Behind each of the steps that give those numbers stand two more, and nothing else is new.
        let [was, now] = [&program, &new].map(|p| read(code_of(p), None).unwrap());
        let codes = |read: &Read| read.body.steps.iter().map(|s| s.code).collect::<Vec<_>>();
        let limits = Limits::of(&was, false);
        assert_eq!(now.body.steps.len(), was.body.steps.len() + 2 * limits.more.len());
        let mut left = codes(&now);
        for &(at, _) in &limits.more {
            assert_eq!(left.drain(at + 1..at + 3).collect::<Vec<_>>(), [COMPARE, SELECT]);
        }
        assert_eq!(left, codes(&was));
        // One that has no such number stays as it is, and one that looks for none is not even read.
        let plain = LOOKS.split("to.Store(0,").next().unwrap().to_owned() + "to.Store(0, at(w.x >> 13, 0) + at(w.y & 0xfff, 0) + at(5, 4) + at(min(w.z, 999999), 0)); }";
        let plain = compiled("cs_6_6", &plain).unwrap();
        assert_eq!((counted(&plain), all_limited(&plain, false).unwrap().is_none()), ((4, 0), true));
        let none = compiled("ps_6_6", "float4 main(float4 at : SV_Position) : SV_Target { return at; }").unwrap();
        assert!(!concern(&none) && !concern(b"DXBC") && !concern(&[]));
        assert!(all_limited(&none, false).unwrap().is_none());
    }

    /// Where a program writes, a number that is too great brings a view of nothing to write, of the kind it writes. (The first number is one to read as well. The
    /// compiler makes one handle of the two.)
    #[test]
    fn what_is_written_behind_the_heap_goes_nowhere() {
        const WRITES: &str = "cbuffer Words : register(b0) { uint4 w; };
            [numthreads(8, 8, 1)] void main(uint3 id : SV_DispatchThreadID) {
                ByteAddressBuffer from = ResourceDescriptorHeap[w.x]; RWByteAddressBuffer bytes = ResourceDescriptorHeap[w.x];
                RWTexture2D<float4> flat = ResourceDescriptorHeap[w.y]; RWTexture2D<uint4> whole = ResourceDescriptorHeap[w.y + 1];
                RWTexture3D<float4> deep = ResourceDescriptorHeap[w.z]; RWBuffer<uint> row = ResourceDescriptorHeap[w.w & 0xffffff];
                ByteAddressBuffer other = ResourceDescriptorHeap[w.z + 1];
                bytes.Store(4 * id.x, from.Load(4 * id.x) + other.Load(0)); flat[id.xy] = 1; whole[id.xy] = 2; deep[id] = 3; row[id.x] = 4;
            }";
        let Some(program) = compiled("cs_6_6", WRITES) else { return };
        let was = read(code_of(&program), None).unwrap();
        let places = |looks: &[Look]| looks.iter().map(|look| look.nothing).collect::<std::collections::BTreeSet<_>>();
        let all = [LAST, drops(11), drops(2), drops(0x82), drops(4), drops(0x8a)];
        assert_eq!(places(&handles(&was).open), all.into_iter().collect());
        let new = all_limited(&program, false).unwrap().expect("another form");
        assert_eq!((counted(&program), counted(&new)), ((6, 6), (6, 0)));
        // (A buffer of structures is bytes, and what is only read is never one of those.)
        assert_eq!([Some([12 | WRITTEN, 16]), Some([2, 5]), Some([13, 64]), None].map(nothing), [drops(11), LAST, LAST, LAST]);
    }

    /// With a card of AMD's, a question for a buffer's size has a handle of its own.
    #[test]
    fn a_radeon_is_asked_for_sizes_by_handles_of_their_own() {
        const SIZES: &str = "cbuffer Words : register(b0) { uint4 w; }; RWByteAddressBuffer to : register(u0);
            [numthreads(1, 1, 1)] void main(uint3 id : SV_DispatchThreadID) {
                ByteAddressBuffer open = ResourceDescriptorHeap[w.x]; uint a; open.GetDimensions(a);
                Buffer<float4> fits = ResourceDescriptorHeap[w.y & 0xff]; uint b; fits.GetDimensions(b);
                Texture2D<float4> flat = ResourceDescriptorHeap[w.z]; uint c, d; flat.GetDimensions(c, d);
                ByteAddressBuffer differs = ResourceDescriptorHeap[NonUniformResourceIndex(w.w)]; uint e; differs.GetDimensions(e);
                to.Store4(0, uint4(a + open.Load(id.x), b + asuint(fits[id.x].x), c + d, e + differs.Load(id.x)));
                if (id.x > 7) { open.GetDimensions(a); to.Store(16, a); }
            }";
        let Some(program) = compiled("cs_6_6", SIZES) else { return };
        // By how many handles that are not said to differ sizes of buffers are asked for, and how many handles there are.
        let sizes = |code: &[u8]| {
            let all = handles(&read(code_of(code), None).unwrap());
            (all.sizes.iter().map(|size| size[1]).collect::<std::collections::BTreeSet<_>>().len(), all.all)
        };
        let [other, radeon] = [false, true].map(|radeon| all_limited(&program, radeon).unwrap().expect("another form"));
        assert_eq!([&program, &other, &radeon].map(|code| sizes(code)), [(2, 4), (2, 4), (0, 6)]);
        assert_eq!([&other, &radeon].map(|code| counted(code).1), [0, 0]);
        assert_eq!([&program, &other, &radeon].map(|code| shares(code)), [true, true, false]);
        // Nothing more is to be done, and what reads the buffers does so by the handles it had.
        assert!(all_limited(&radeon, true).unwrap().is_some_and(|again| sizes(&again) == (0, 6)));
        if let Some(made) = std::env::var_os("HUSTLER_TEST_MADE") {
            std::fs::write(std::path::Path::new(&made).join("sizes.dxil"), &radeon).unwrap();
        }
    }

    /// On the card: the same as before where the number is one, and nothing where it is behind the heap.
    #[test]
    fn behind_the_heap_there_is_nothing() {
        let (Some(program), Some(gpu)) = (compiled("cs_6_6", LOOKS), Gpu::get()) else { return };
        let limited = all_limited(&program, false).unwrap().expect("another form");
        const VIEW: usize = 5;
        // SAFETY: plain creations; the lists run to their end before anything goes.
        unsafe {
            let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
            gpu.write_buffer(&from, 0, &[3u32, 40, 500, VIEW as u32].map(u32::to_le_bytes).concat());
            let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
            let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: LAST + 1, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 };
            let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&desc).unwrap();
            let step = gpu.device.GetDescriptorHandleIncrementSize(kind) as usize;
            let bytes = D3D12_BUFFER_SRV { FirstElement: 0, NumElements: 64, StructureByteStride: 0, Flags: D3D12_BUFFER_SRV_FLAG_RAW };
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: bytes },
            };
            for (slot, of) in [(0, Some(&from)), (1, Some(&from)), (VIEW, Some(&from)), (LAST as usize, None)] {
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + slot * step };
                gpu.device.CreateShaderResourceView(of, Some(&view), at);
            }
            let run = |code: &[u8], words: [u32; 4]| {
                let signature: ID3D12RootSignature = gpu.device.CreateRootSignature(0, &program).unwrap();
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&signature),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                let pipeline: ID3D12PipelineState = gpu.device.CreateComputePipelineState(&desc).unwrap();
                gpu.run(|l| {
                    l.SetDescriptorHeaps(&[Some(heap.clone())]);
                    l.SetComputeRootSignature(&signature);
                    l.SetPipelineState(&pipeline);
                    l.SetComputeRoot32BitConstants(0, 4, words.as_ptr().cast(), 0);
                    l.SetComputeRootUnorderedAccessView(1, to.GetGPUVirtualAddress());
                    l.Dispatch(1, 1, 1);
                });
                let back = gpu.read_buffer(&to, 0, 20);
                std::array::from_fn::<u32, 5, _>(|i| u32::from_le_bytes(back[4 * i..][..4].try_into().unwrap()))
            };
            let there = [VIEW as u32, VIEW as u32, 2, 0];
            let right = [3, 540, 3 + 40, 3, 3 + 3 + 40];
            assert_eq!((run(&program, there), run(&limited, there)), (right, right));
            // The place regular Fidelity's cards were lost at, the first behind the heap and the last there can be. (`w.y` has a view for its lower bits.)
            for behind in [16_777_088, LAST, LAST + 1, 0x7ff_ffff, u32::MAX] {
                assert_eq!(run(&limited, [behind, VIEW as u32, 2, 0])[..4], [0, 0, 3 + 40, 0], "{behind:x}");
                // ... and one a loop comes to.
                assert_eq!(run(&limited, [VIEW as u32, VIEW as u32, 2, behind.saturating_sub(VIEW as u32)])[..3], [3, 540, 3], "{behind:x}");
            }
        }
    }

    /// A fault in somebody's file brings a reason or another program with a fault, and nothing worse.
    #[test]
    fn a_damaged_program_harms_nobody() {
        let Some(program) = compiled("cs_6_6", LOOKS) else { return };
        let (mut refused, mut n) = (0, 0x9e37_79b9_7f4a_7c15_u64);
        for i in 0..600 {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            let mut code = program.clone();
            let at = n as usize % code.len();
            match i % 3 {
                0 => code.truncate(at),
                1 => code[at] ^= 1 << (n >> 40 & 7),
                _ => code[at..].iter_mut().take(4).for_each(|b| *b = (n >> 48) as u8),
            }
            assert!(code == program || limited(Cow::Borrowed(&code)).1.is_err());
            // ... and if its sum should fit all the same.
            if code.len() >= 20 {
                let sum = emit::container_digest(&code);
                code[4..20].copy_from_slice(&sum);
            }
            refused += u32::from(limited(Cow::Borrowed(&code)).1.is_err());
        }
        assert!(refused > 100, "{refused}");
    }

    /// Over the game's own: `HUSTLER_TEST_PROGRAMS`, a folder with programs, `*.dxil`, and for those of the pack the binding data beside each as `.bind`. What comes
    /// out, in every form a driver may get, goes into the folder `HUSTLER_TEST_MADE`, if there is one, for Microsoft's validator.
    #[test]
    #[ignore = "needs a folder of the pack's programs"]
    fn every_program_of_a_folder_asks_before_it_looks() {
        let folder = std::path::PathBuf::from(std::env::var_os("HUSTLER_TEST_PROGRAMS").expect("a folder"));
        let made = std::env::var_os("HUSTLER_TEST_MADE").map(std::path::PathBuf::from);
        let (mut seen, mut new, mut sizes, mut views, mut open, mut took) = (0, 0, 0, 0, 0, std::time::Duration::ZERO);
        for file in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).filter(|f| f.extension().is_some_and(|e| e == "dxil")) {
            let name = file.file_stem().unwrap().to_string_lossy().into_owned();
            let code = std::fs::read(&file).unwrap();
            seen += 1;
            let before = counted(&code);
            assert_eq!(before.0 > 0, concern(&code), "{name}");
            (views, open) = (views + before.0, open + before.1);
            let hash = u64::from_str_radix(&name[..16], 16).unwrap();
            let bindings = std::fs::read(file.with_extension("bind")).ok().and_then(|b| Bindings::read(&b).ok());
            let (other, came) = match &bindings {
                Some(b) if !name.contains(".compute.") => steady(&code, b),
                Some(_) if probe_words::concern(hash) => probe_words::both_forms(hash, &code),
                _ => (Cow::Borrowed(&code[..]), Ok(())),
            };
            assert_eq!(came, Ok(()), "{name}");
            for (form, code) in [("as_it_was", &code[..]), ("other", &other[..])] {
                for radeon in [false, true] {
                    let began = std::time::Instant::now();
                    let out = all_limited(code, radeon).unwrap_or_else(|why| panic!("{name} {form}: {why}"));
                    took += began.elapsed();
                    let out = out.as_deref().unwrap_or(code);
                    let left = handles(&read(code_of(out), None).unwrap());
                    assert_eq!((counted(out).1, left.sizes.is_empty() || !radeon), (0, true), "{name} {form}");
                    let own = left.all - before.0;
                    (new, sizes) = (new + usize::from(form == "other" && !radeon && before.1 > 0), sizes + usize::from(form == "other" && own > 0));
                    if let Some(made) = made.as_ref().filter(|_| (form == "other" || bindings.is_none()) && (!radeon || own > 0)) {
                        std::fs::write(made.join(format!("{name}{}.dxil", if radeon { ".radeon" } else { "" })), out).unwrap();
                    }
                }
            }
        }
        println!("{seen} programs look for {views} views, at {open} places nobody had asked about; {new} have another form, {sizes} one more for Radeons; {took:?}");
        assert!(new > 0);
    }
}
