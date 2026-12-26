//! What the log says of the small copy of the sun's shadow maps (`docs/PC_RENDER.md`, "Blocks of the sun's shadow").
//!
//! Five programs make the sun's shadow maps smaller step by step: of each part the copy has how near and how far the nearest things are that the sun meets
//! there. The program that sorts the picture into blocks leaves blocks out by it (not here any more: [`super::super::rows`], `every_block`), and those that work
//! the shadows out leave the wide, soft edge out where it says that nothing is near one. On some players' PCs it is as if there were nothing in it, for the
//! first minutes or until they have moved about, while the shadow maps themselves are right. Why is not known, and no picture shows it.
//!
//! So the log says it. Behind the program that sorts the blocks the copy is copied once more, for the processor: at the first time, some times in the first two
//! minutes and once a minute after that. A thread of its own looks at it when the card is through. A line is written the first time and whenever something else is
//! wrong than before; the last one is said with the counts too ([`line`]). It has, too, when each of the five ran last, and whether they, and the one that sorts,
//! were shown what the engine's records say.
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use super::super::decode::pc_format;
use super::super::engine::{Pipe, Roots};
use super::super::layouts::Range;
use super::super::pipelines::Made;
use super::super::programs::Program;
use super::super::records::Says;
use super::super::resources::What;
use super::super::textures::Tex;
use super::super::{sheet, sun_tiles};
use super::{Recorder, Renderer};
use crate::d3d::err;

/// Where a program has a view: the title's root parameter and the entry of its table.
type Entry = (u8, u32);

/// The five that make it, in the order they run in, and the one that sorts the blocks by it.
const MAKES: [u64; 5] = [0x07f4_51a1_4b13_fecb, 0x3a56_bc8c_4389_a473, 0x4e5d_5eee_2aaf_fd68, 0xc5bb_7c82_b9ca_98cd, 0x52a8_6f2c_41d1_882b];
const SORTS: u64 = sun_tiles::PROGRAMS[1];

/// Where the one that sorts has the copy.
const COPY: Entry = (0, 41);
/// The constants with the two words that say whether there is to be a look at it: the bytes they lie at, and which of their bits are asked.
const ASKED: [(Entry, u64, u32); 2] = [((1, 14), 0, 4), ((1, 15), 18 * 16 + 4, u32::MAX)];

/// So many seconds after the first time the copy is looked at, and then each time so much later.
const WHEN: [u64; 10] = [0, 2, 5, 10, 20, 30, 45, 60, 90, 120];
const THEN: u64 = 60;
/// Lines of the log at the most, but for those with the counts.
const LINES: u32 = 40;
/// So long the card may take.
const PATIENCE: Duration = Duration::from_secs(20);
/// The shadow maps lie in one texture, one below the other.
const MAPS: usize = 4;

/// What a program has to do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Does {
    Makes(usize),
    Sorts,
}

pub(super) fn does(p: &Program) -> Option<Does> {
    if p.computes(SORTS) { Some(Does::Sorts) } else { MAKES.iter().position(|&hash| p.computes(hash)).map(Does::Makes) }
}

/// What is known of one of the five: how often it ran, in which frame last, and how many of its views did not show then what they should, ever and last.
#[derive(Clone, Copy, Default)]
struct Ran {
    times: u64,
    frame: u64,
    blind: [u64; 2],
}

#[derive(Default)]
struct State {
    ran: [Ran; MAKES.len()],
    /// The textures they wrote into when they ran last.
    into: [Vec<u32>; MAKES.len()],
    /// When the blocks were sorted for the first time, how often the copy was looked at, and whether it is being now.
    first: Option<Instant>,
    looks: usize,
    looking: bool,
    /// Memory for that, from the last time.
    room: Option<Room>,
    /// What was wrong with it when a line was written last, and how many were.
    wrong: Option<Wrong>,
    lines: u32,
    last: Option<String>,
}

struct Room {
    buffer: ID3D12Resource,
    bytes: u64,
}
// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Room {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut s: MutexGuard<'_, Option<State>> = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    f(s.get_or_insert_default())
}

/// What the last look found, for the lines with the counts.
pub(in crate::render) fn line() -> Option<String> {
    state(|s| s.last.clone())
}

/// When the look of number `n` is due, after the first one.
fn due(n: usize) -> Duration {
    let last = WHEN[WHEN.len() - 1];
    Duration::from_secs(WHEN.get(n).copied().unwrap_or(last + THEN * (n + 1).saturating_sub(WHEN.len()) as u64))
}

/// What a view of the engine's shows, by its record and by our slot for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    /// There is none, or it is of no texture.
    None,
    /// This texture of ours, as it should.
    Right(u32),
    /// Nothing, for the texture has not been made yet: nobody has heard that something is done with it.
    Unmade,
    /// Nothing, or another texture, though its own is there.
    Wrong(u32),
}

/// What is wrong with it, as far as another line is worth it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wrong {
    view: View,
    asked: Option<bool>,
    /// None of the five writes into it.
    apart: bool,
    /// Some of theirs do not show what they should.
    blind: bool,
    /// By level and map: there is as good as nothing in it.
    empty: Option<Vec<[bool; MAPS]>>,
}

/// A level of the copy in the processor's memory.
#[derive(Clone, Copy)]
struct Rows {
    at: usize,
    pitch: usize,
    width: usize,
    height: usize,
}

/// What a level has of one shadow map: the nearest and the farthest, and which share of it has nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    near: f32,
    far: f32,
    empty: f32,
}

/// The first two numbers of a texel in the formats such a copy can have, and how many bytes one has.
fn texel(format: u32) -> Option<(usize, fn(&[u8]) -> [f32; 2])> {
    fn words(b: &[u8]) -> [f32; 2] {
        [0, 4].map(|at| f32::from_le_bytes(b[at..at + 4].try_into().expect("four")))
    }
    fn halves(b: &[u8]) -> [f32; 2] {
        [0, 2].map(|at| half(u16::from_le_bytes([b[at], b[at + 1]])))
    }
    fn shares(b: &[u8]) -> [f32; 2] {
        [0, 2].map(|at| f32::from(u16::from_le_bytes([b[at], b[at + 1]])) / 65535.0)
    }
    match format {
        1 | 2 => Some((16, words)),
        15 | 16 => Some((8, words)),
        9 | 10 => Some((8, halves)),
        11 => Some((8, shares)),
        34 => Some((4, halves)),
        33 | 35 => Some((4, shares)),
        _ => None,
    }
}

/// A number of 16 bits.
fn half(h: u16) -> f32 {
    let (sign, high, low) = (if h & 0x8000 != 0 { -1.0 } else { 1.0 }, i32::from(h >> 10 & 0x1f), f32::from(h & 0x3ff));
    sign * match high {
        0 => low * 2f32.powi(-24),
        0x1f => if low == 0.0 { f32::INFINITY } else { f32::NAN },
        _ => (1.0 + low / 1024.0) * 2f32.powi(high - 15),
    }
}

/// What the levels have of each shadow map. `None`: in a format nobody reads here.
fn measured(bytes: &[u8], levels: &[Rows], format: u32) -> Option<Vec<[Part; MAPS]>> {
    let (each, numbers) = texel(format)?;
    let part = |l: &Rows, map: usize| {
        let mut p = Part { near: f32::INFINITY, far: f32::NEG_INFINITY, empty: 0.0 };
        // (The smallest levels have less than a row for each.)
        let rows = l.height * map / MAPS..(l.height * (map + 1)).div_ceil(MAPS);
        let all = rows.len() * l.width;
        let mut empty = 0usize;
        for y in rows {
            for t in bytes[l.at + y * l.pitch..][..l.width * each].chunks_exact(each) {
                let [near, far] = numbers(t);
                (p.near, p.far) = (p.near.min(near), p.far.max(far));
                // (Where the sun meets nothing the map is as far as it goes, and that is not nought.)
                empty += usize::from(far <= 0.0 || far.is_nan());
            }
        }
        p.empty = empty as f32 / all.max(1) as f32;
        p
    };
    Some(levels.iter().map(|l| std::array::from_fn(|map| part(l, map))).collect())
}

/// For people: from where to where each map goes in the first level, and which share of each level has nothing.
fn parts(levels: &[[Part; MAPS]]) -> String {
    let of = |map: usize| {
        let first = levels[0][map];
        let empty: Vec<String> = levels.iter().map(|l| format!("{:.0}", 100.0 * l[map].empty)).collect();
        format!("map {} from {:.4} to {:.4}, nothing in {}% by level", map + 1, first.near, first.far, empty.join("/"))
    };
    if levels.is_empty() { "no levels".into() } else { (0..MAPS).map(of).collect::<Vec<_>>().join("; ") }
}

/// One look, but for what is in the copy.
struct Look {
    after: Duration,
    /// The texture, for people.
    what: String,
    view: View,
    asked: Option<bool>,
    apart: bool,
    ran: [Ran; MAKES.len()],
    frame: u64,
}

impl Look {
    /// The line for the log, and what is wrong.
    fn says(&self, levels: Result<Vec<[Part; MAPS]>, String>) -> (String, Wrong) {
        let view = match self.view {
            View::Right(_) => "",
            View::None => ", and the program that sorts the blocks HAS NO VIEW OF IT",
            View::Unmade => ", and it HAS NOT BEEN MADE",
            View::Wrong(_) => ", and its view SHOWS SOMETHING ELSE",
        };
        let asked = match self.asked {
            Some(true) => "the engine goes by it",
            Some(false) => "the engine does not go by it",
            None => "whether the engine goes by it is not known",
        };
        let ago: Vec<String> = self.ran.iter().map(|r| if r.times == 0 { "never".into() } else { self.frame.saturating_sub(r.frame).to_string() }).collect();
        let blind: u64 = self.ran.iter().map(|r| r.blind[1]).sum();
        let ever: u64 = self.ran.iter().map(|r| r.blind[0]).sum();
        let (text, empty) = match levels {
            Ok(levels) => (parts(&levels), Some(levels.iter().map(|l| l.map(|p| p.empty > 0.5)).collect())),
            Err(why) => (why, None),
        };
        let line = format!(
            "the small copy of the sun's shadow maps {:.0} s after the first: {}{view}; {asked}; the five programs that make it ran {} frames before{}, {blind} of their \
             views showed something else then ({ever} ever); {text}",
            self.after.as_secs_f32(),
            self.what,
            ago.join("/"),
            if self.apart { " and DO NOT WRITE INTO IT" } else { "" },
        );
        (line, Wrong { view: self.view, asked: self.asked, apart: self.apart, blind: blind != 0, empty })
    }

    /// The look is over.
    fn ends(self, levels: Result<Vec<[Part; MAPS]>, String>) {
        let (line, wrong) = self.says(levels);
        let new = state(|s| {
            s.looking = false;
            s.last = Some(line.clone());
            let new = s.wrong.as_ref() != Some(&wrong) && s.lines < LINES;
            if new {
                (s.wrong, s.lines) = (Some(wrong), s.lines + 1);
            }
            new
        });
        if new {
            tracing::info!("PC renderer: {line}");
        }
    }
}

impl Recorder {
    /// The program that does this was dispatched: that is the last thing in the list so far.
    ///
    /// # Safety
    /// See [`Recorder::begin`].
    pub(super) unsafe fn sun_copy(&mut self, list: &ID3D12GraphicsCommandList7, pipe: Pipe, does: Does, made: &Made) {
        // SAFETY: the caller's, all the way down.
        unsafe {
            let Some(roots) = pipe.roots(self.ctx) else { return };
            let frame = self.shared().space.frames();
            match does {
                Does::Makes(which) => {
                    let views = |uavs| made.plan.stages.iter().flat_map(move |s| if uavs { &s.uavs } else { &s.srvs }).flat_map(|run| &run.views).map(|(_, v)| (v.slot, v.entry));
                    let read: Vec<Entry> = views(false).collect();
                    let written: Vec<Entry> = views(true).chain(made.plan.slot_entries.iter().copied()).collect();
                    let blind = |v: &View| matches!(v, View::Unmade | View::Wrong(_));
                    let read = read.into_iter().map(|at| self.sees(&roots, at).0).filter(blind).count();
                    let written: Vec<View> = written.into_iter().map(|at| self.sees(&roots, at).0).collect();
                    let now = (read + written.iter().filter(|v| blind(v)).count()) as u64;
                    let into = written.iter().filter_map(|v| if let View::Right(id) = v { Some(*id) } else { None }).collect();
                    state(|s| {
                        let r = &mut s.ran[which];
                        *r = Ran { times: r.times + 1, frame, blind: [r.blind[0] + now, now] };
                        s.into[which] = into;
                    });
                }
                Does::Sorts => {
                    let now = Instant::now();
                    let began = state(|s| {
                        let after = now - *s.first.get_or_insert(now);
                        if s.looking || after < due(s.looks) {
                            return None;
                        }
                        (s.looking, s.looks) = (true, s.looks + 1);
                        Some((after, s.ran, s.into.concat()))
                    });
                    let Some((after, ran, into)) = began else { return };
                    let (view, shown) = self.sees(&roots, COPY);
                    let asked = ASKED.iter().map(|&(at, byte, bits)| self.word_at(&roots, at, byte).map(|w| w & bits != 0)).collect::<Option<Vec<_>>>();
                    let what = shown.as_ref().map_or_else(
                        || "no texture".into(),
                        |(t, format)| format!("tex{}, {}x{} with {} levels in format {format}", t.id, t.title.width, t.title.height, t.title.mips),
                    );
                    let apart = shown.as_ref().is_some_and(|(t, _)| !into.contains(&t.id));
                    let look = Look { after, what, view, asked: asked.map(|all| all.iter().all(|&a| a)), apart, ran, frame };
                    match shown {
                        Some((tex, format)) => self.copy_down(list, look, &tex, format),
                        None => look.ends(Err("nothing to look at".into())),
                    }
                }
            }
        }
    }

    /// What the view at an entry shows, and the texture it should show, with the format it is to be read in.
    unsafe fn sees(&mut self, roots: &Roots, (slot, entry): Entry) -> (View, Option<(Arc<Tex>, u32)>) {
        let Some(i) = roots.table_at(slot) else { return (View::None, None) };
        // SAFETY: the caller's: a record of the engine's that the program just used.
        let (cell, says) = unsafe {
            let cell = self.cell(1, i, entry);
            (cell, if cell.record == 0 { None } else { self.shared().views.read(cell.record) })
        };
        let r = self.shared();
        let (object, format) = match says {
            Some(Says::Shader { resource, desc } | Says::Unordered { resource, desc }) if matches!(resource.what(), Some(What::Texture { .. })) => {
                (Some(resource.object), desc.map_or(0, |d| d[0]))
            }
            Some(Says::Placed { desc, .. }) => {
                let address = r.space.title_address(u64::from(desc[10]) | u64::from(desc[11]) << 32);
                (r.textures.target_at(address).or_else(|| r.textures.copied_at(address)), desc[0])
            }
            _ => (None, 0),
        };
        let Some(object) = object else { return (View::None, None) };
        let Some(tex) = r.textures.get(object) else { return (View::Unmade, None) };
        // (A view that was made for this one draw says nothing of itself.)
        let shown = r.views.ours(cell.slot);
        let right = shown.is_none_or(|id| id == Some(tex.id));
        let format = if format == 0 { tex.format } else { pc_format(format) };
        (if right { View::Right(tex.id) } else { View::Wrong(tex.id) }, Some((tex, format)))
    }

    /// The word at byte `byte` of constants of the engine's.
    unsafe fn word_at(&mut self, roots: &Roots, (slot, entry): Entry, byte: u64) -> Option<u32> {
        let i = roots.table_at(slot)?;
        // SAFETY: the caller's; room for the word. (Nobody writes a draw's constants once it is recorded.)
        unsafe {
            let record = self.cell(1, i, entry).record;
            let r = self.shared();
            let (address, bytes) = (record != 0).then(|| r.views.bytes_shown(record)).flatten()?;
            let mut word = 0u32;
            (byte + 4 <= bytes && r.space.read(address + byte, (&raw mut word).cast(), 4)).then_some(word)
        }
    }

    /// The copy's levels go to the processor, behind the program that read it.
    unsafe fn copy_down(&mut self, list: &ID3D12GraphicsCommandList7, look: Look, tex: &Arc<Tex>, format: u32) {
        let r: &Renderer = self.shared();
        let count = tex.title.mips.clamp(1, 15);
        // (No format it may have: something else lies there.)
        if tex.depth() || tex.title.samples > 1 || texel(format).is_none() {
            return look.ends(Err("nobody here can read that".into()));
        }
        let mut rows = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); 15];
        let mut bytes = 0;
        // SAFETY: plain questions about a live texture, with room for the answers.
        unsafe { r.device.GetCopyableFootprints(&tex.resource.GetDesc(), 0, count, 0, Some(rows.as_mut_ptr()), None, None, Some(&mut bytes)) };
        let room = match state(|s| s.room.take()).filter(|r| r.bytes >= bytes) {
            Some(room) => room,
            None => match sheet::buffer(&r.device, bytes, D3D12_HEAP_TYPE_READBACK) {
                Ok(buffer) => Room { buffer, bytes },
                Err(why) => return look.ends(Err(why)),
            },
        };
        let whole = Range { mips: [0, count], slices: [0, 1], planes: [0, 1] };
        self.tracker.visit(tex, whole);
        self.tracker.emit(list);
        for (level, at) in rows[..count as usize].iter().enumerate() {
            let place = |resource: &ID3D12Resource, to: bool| D3D12_TEXTURE_COPY_LOCATION {
                // SAFETY: only lent to the call below.
                pResource: unsafe { std::mem::transmute_copy(resource) },
                Type: if to { D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT } else { D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX },
                Anonymous: if to { D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: *at } } else { D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: level as u32 } },
            };
            // SAFETY: a texture at home, and room for its rows in a buffer that is kept until the card is through.
            unsafe { list.CopyTextureRegion(&place(&room.buffer, true), 0, 0, 0, &place(&tex.resource, false), None) };
        }
        self.tracker.after_visit(tex, whole);
        self.tracker.memory();
        let levels = rows[..count as usize]
            .iter()
            .map(|r| Rows { at: r.Offset as usize, pitch: r.Footprint.RowPitch as usize, width: r.Footprint.Width as usize, height: r.Footprint.Height as usize })
            .collect();
        let (lists, when, held) = (r.lists.clone(), Instant::now(), room.buffer.clone());
        let reads = move || {
            // (This list, too, was begun before.)
            while !lists.through(when) {
                if when.elapsed() > PATIENCE {
                    // (The card may still write there.)
                    std::mem::forget(room);
                    return look.ends(Err("the card did not come to it".into()));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            look.ends(read(&room, bytes, levels, format));
            state(|s| s.room = Some(room));
        };
        if let Err(why) = std::thread::Builder::new().name("the sun's small copy".into()).spawn(reads) {
            // (The list still writes there.)
            std::mem::forget(held);
            tracing::warn!("PC renderer: nobody looks at the small copy of the sun's shadow maps: {why}");
        }
    }
}

fn read(room: &Room, bytes: u64, levels: Vec<Rows>, format: u32) -> Result<Vec<[Part; MAPS]>, String> {
    let mut at = std::ptr::null_mut();
    // SAFETY: the card is through with the buffer, which has so many bytes; nobody writes them before this returns.
    unsafe {
        room.buffer.Map(0, None, Some(&mut at)).map_err(err("the small copy for the processor"))?;
        let found = measured(std::slice::from_raw_parts(at.cast::<u8>(), bytes as usize), &levels, format);
        room.buffer.Unmap(0, Some(&D3D12_RANGE::default()));
        found.ok_or_else(|| "nobody here can read that".into())
    }
}

/// As if nothing had been looked at yet.
#[cfg(test)]
pub(super) fn afresh() {
    *STATE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

#[cfg(test)]
mod tests {
    use super::super::super::desc::Stage;
    use super::super::super::pack::{Pack, tests::real};
    use super::super::super::rootsig;
    use super::*;

    #[test]
    fn numbers_of_16_bits() {
        for (h, want) in [(0, 0.0), (0x3c00, 1.0), (0xc000, -2.0), (0x3800, 0.5), (0x3555, 0.333_251_95), (1, 5.960_464_5e-8), (0x7bff, 65504.0), (0x7c00, f32::INFINITY)] {
            assert_eq!(half(h), want, "{h:#x}");
        }
        assert!(half(0x7e00).is_nan());
        assert_eq!(texel(35).unwrap().1(&[0xff, 0xff, 0, 0x80])[0], 1.0);
        assert!(texel(28).is_none());
    }

    #[test]
    fn it_is_looked_at_often_at_first_and_then_once_a_minute() {
        let all: Vec<u64> = (0..13).map(|n| due(n).as_secs()).collect();
        assert_eq!(all, [0, 2, 5, 10, 20, 30, 45, 60, 90, 120, 180, 240, 300]);
    }

    /// Two levels, 8 texels wide, with rows of 256 bytes. The second map has nothing in the first level and a half of it in the other.
    #[test]
    fn each_map_is_measured_by_itself() {
        let levels = [Rows { at: 0, pitch: 256, width: 8, height: 16 }, Rows { at: 4096, pitch: 256, width: 4, height: 8 }];
        let mut bytes = vec![0xffu8; 4096 + 8 * 256];
        for (level, l) in levels.iter().enumerate() {
            for y in 0..l.height {
                for x in 0..l.width {
                    let map = 4 * y / l.height;
                    let nothing = map == 1 && (level == 0 || x % 2 == 0);
                    let texel = if nothing { [0u16, 0] } else { [0x3400 + map as u16, 0x3800 + x as u16] };
                    bytes[l.at + y * l.pitch + 4 * x..][..4].copy_from_slice(&[texel[0].to_le_bytes(), texel[1].to_le_bytes()].concat());
                }
            }
        }
        let found = measured(&bytes, &levels, 34).unwrap();
        assert_eq!(found[0][0], Part { near: 0.25, far: half(0x3807), empty: 0.0 });
        assert_eq!(found[0][1], Part { near: 0.0, far: 0.0, empty: 1.0 });
        assert_eq!(found[1][1], Part { near: 0.0, far: half(0x3803), empty: 0.5 });
        assert_eq!(found[1][3], Part { near: half(0x3403), far: half(0x3803), empty: 0.0 });
        assert!(measured(&bytes, &levels, 28).is_none());
        let text = parts(&found);
        assert!(text.starts_with("map 1 from 0.2500 to 0.5034, nothing in 0/0% by level; map 2 from 0.0000 to 0.0000, nothing in 100/50% by level; map 3"), "{text}");
    }

    /// The entries are where the finished programs have them.
    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn the_real_programs_have_it_there() {
        let pack = Pack::open(&real()).unwrap();
        for hash in MAKES {
            let p = pack.program(hash, Stage::Compute).unwrap();
            let plan = rootsig::build(&[(Stage::Compute, &p.bindings)], false).unwrap().plan;
            assert!(!plan.stages[0].uavs.is_empty() && !plan.stages[0].srvs.is_empty(), "{hash:016x}");
        }
        let p = pack.program(SORTS, Stage::Compute).unwrap();
        assert!(p.bindings.slot_entries.contains(&COPY));
        // (The form with constants bound by their address says which register an entry is: the program asks 129 for the bit and 131 for the word.)
        if !sun_tiles::wanted() {
            let of = |register: u32| p.bindings.cbvs.iter().find(|c| u32::from(c.register) == register).map(|c| (c.slot, c.entry));
            assert_eq!([of(129), of(131)], ASKED.map(|(at, ..)| Some(at)));
        }
    }
}
