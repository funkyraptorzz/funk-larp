//! The memory of structures and its books, sizes, and the programs that unpack geometry against what a processor makes of the same bytes.
//! (Builds and what rays hit: `structures_tests.rs`.)
use windows::Win32::System::Memory::{MEM_RESERVE, PAGE_NOACCESS, VirtualAlloc};

use super::*;
use crate::render::testgpu::{Gpu, committed};

fn rays() -> Option<(Gpu, Rays)> {
    let gpu = Gpu::get()?;
    let rays = Rays::new(&gpu.device, &crate::render::mapper::Mapper::new(&gpu.device).unwrap()).expect("structures for rays");
    Some((gpu, rays))
}

#[test]
fn memory_goes_to_who_gives_it_back() {
    let Some((gpu, r)) = rays() else { return };
    let quiet = r.structures.bytes().0;
    let a = r.take(1000).unwrap();
    let b = r.take(300).unwrap();
    assert!(r.holds(a) && r.holds(b) && !r.holds(0) && !r.holds(a.wrapping_sub(1 << 40)));
    // The game never gets memory at a number that is an address of ours. (The simulated card's lie where it has none anyway.)
    let theirs = unsafe { VirtualAlloc(Some((a & !0xffff) as *const _), 1 << 16, MEM_RESERVE, PAGE_NOACCESS) };
    assert!(r._numbers.is_some() && theirs.is_null() || r.structures.va >= 1 << 40, "{:#x}", r.structures.va);
    assert_eq!((a % ALIGN, b % ALIGN, r.at(a), r.at(b), r.at(a + 256)), (0, 0, Some((1000, None)), Some((300, None)), None));
    // It is dealt out again only when no list can use it any more.
    assert!(r.given_back(a, "") && !r.given_back(0x1234_5600, ""));
    assert_eq!(r.at(a), None);
    assert_ne!(r.take(1000).unwrap(), a);
    (0..=super::super::field::FRAMES).for_each(|_| r.frame());
    assert_eq!(r.take(1000).unwrap(), a);

    // A stretch the engine deals out: pieces are its own to give back, the whole is ours.
    let stretch = r.take_stretch(1 << 20).unwrap();
    assert_eq!(r.at(stretch), None);
    assert!(r.piece(stretch, 4096) && r.piece(stretch + 8192, 256) && !r.piece(0x7000, 16));
    assert_eq!(r.at(stretch + 8192), Some((256, None)));
    assert!(!r.given_back(stretch + 8192, ""), "the engine's books have to hear of it");
    assert_eq!(r.at(stretch + 8192), None);
    assert!(r.piece(stretch + 8192, 512));
    assert!(!r.given_back(stretch, ""), "its first piece");
    assert!(r.given_back(stretch, ""), "all of it");
    assert_eq!(r.at(stretch + 8192), None);

    for at in [b, a] {
        r.given_back(at, "");
    }
    (0..=super::super::field::FRAMES).for_each(|_| r.frame());
    // (The second thousand is still taken.)
    assert_eq!(r.structures.bytes().0, quiet + 1024, "{}", r.line());
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The API's description of a geometry of triangles with the engine's formats in it.
pub(super) fn triangles(formats: [u32; 2], counts: [u32; 2], numbers_at: u64, corners_at: u64, stride: u64) -> Geometry {
    let both = |a: [u32; 2]| u64::from(a[0]) | u64::from(a[1]) << 32;
    Geometry([1 << 32, 0, both(formats), both(counts), numbers_at, corners_at, stride])
}

#[test]
fn what_is_kept_beside_a_structure_follows_it() {
    let Some((_gpu, r)) = rays() else { return };
    let is = Built { flags: ALLOW_COMPACTION, sum: 7, small: false };
    let (a, b) = (r.take(4096).unwrap(), r.take(4096).unwrap());
    // SAFETY: the mapping of the test's own.
    let place = |at: u64| unsafe { ((r.places.cpu + ((at - r.structures.va) / ALIGN * 4) as usize) as *const u32).read() };
    assert_eq!((place(a), r.beside(a)), (NOWHERE, None));
    let entry = |at: u64| r.places.va + (at - r.structures.va) / ALIGN * 4;
    let through = || (0..THROUGH).for_each(|_| r.frame());
    let (first, word) = r.built(a, is, 5000, false);
    assert!(first != 0 && first != NOWHERE);
    assert_eq!((word, r.beside(a)), (Some((entry(a), first)), Some(first.into())));
    assert_eq!(r.built(a, is, 4900, false), (first, None), "the same place as long as it serves, and nothing new to say");
    // The card says it behind the build. The processor does when no list is left that ran before that.
    (1..THROUGH).for_each(|_| r.frame());
    assert_eq!(place(a), NOWHERE);
    r.frame();
    assert_eq!(place(a), first);
    let (more, word) = r.built(a, is, 6000, false);
    assert_ne!(more, first);
    assert_eq!((word, place(a)), (Some((entry(a), more)), first));
    assert_eq!((r.made_small(a, b), place(b)), (Some((entry(b), more)), NOWHERE));
    assert_eq!((r.beside(b), r.beside(a), r.at(b)), (Some(more.into()), None, Some((4096, Some(Built { small: true, ..is })))));
    through();
    assert_eq!([place(a), place(b)], [more; 2]);
    // Built, with nothing kept: the list says so, for those who only ask whether there is a structure. Given back, it says there is none.
    assert_eq!(r.built(b, is, 0, false), (NOWHERE, Some((entry(b), UNKEPT))));
    through();
    assert_eq!(place(b), UNKEPT);
    r.given_back(b, "");
    assert_eq!(place(b), NOWHERE);
    // One that is given back before the list with its build ran: the card's word does not stay.
    let c = r.take(4096).unwrap();
    assert!(r.built(c, is, 0, false).1.is_some());
    r.given_back(c, "");
    // SAFETY: as above; what the card would write.
    unsafe { ((r.places.cpu + ((c - r.structures.va) / ALIGN * 4) as usize) as *mut u32).write_volatile(UNKEPT) };
    through();
    assert_eq!(place(c), NOWHERE);
    // One of instances is nobody's instance.
    let d = r.take(4096).unwrap();
    assert!(r.built(d, is, 0, true).1.is_none());
    through();
    assert_eq!(place(d), NOWHERE);
    assert_eq!(r.built(0x1230_0000, is, 100, false), (NOWHERE, None), "memory of somebody else");
}

#[test]
fn a_structure_is_as_big_as_what_the_card_takes_for_it() {
    let Some((gpu, r)) = rays() else { return };
    let size = |g: &[Geometry], flags| {
        let of = Inputs::new(BOTTOM, flags, g.len() as u32, g.as_ptr() as u64);
        // SAFETY: a description and geometries of the test's.
        unsafe { r.sizes_of(std::ptr::from_ref(&of) as usize) }
    };
    let plain = triangles([NUMBERS_16, FLOATS_3], [300, 200], 0x10, 0x20, 12);
    let own = triangles([PACKED, SMALL], [300, 200], 0x10, 0x20, 0x8008);
    assert!(own.packed() && own.small() && own.turned() && own.stride() == 8 && own.triangles() == 100);
    let [result, notes, _] = size(&[plain], FAST_TRACE);
    assert!(result > 4096 && notes > 0 && result % ALIGN == 0, "{result} {notes}");
    assert_eq!(size(&[own], FAST_TRACE), size(&[plain], FAST_TRACE), "the engine's formats are a PC's when it is built");
    assert!(size(&[plain, plain], FAST_TRACE)[0] > result);
    assert_eq!(size(&[plain], FAST_TRACE | 0x100), size(&[plain], FAST_TRACE), "flags a PC does not have");
    // Descriptions behind a list of addresses.
    let list = [&raw const plain as u64, &raw const own as u64];
    let of = Inputs { layout: 1, ..Inputs::new(BOTTOM, 0, 2, list.as_ptr() as u64) };
    // SAFETY: as above.
    assert_eq!(unsafe { of.geometries() }, [plain, own]);
    let tops = Inputs::new(TOP, FAST_BUILD, 500, 0x1000);
    assert_eq!(tops.wanted(), FAST_TRACE);
    assert!(r.sizes(&tops, &[])[0] >= 64 * 500);
    // Numbers change from frame to frame, what it is made of does not.
    let sum = |g: Geometry, flags| Inputs::new(BOTTOM, flags, 1, 0).sum(&[g]);
    let mut moved = plain;
    moved.0[5] += 512;
    assert_eq!(sum(plain, 1), sum(moved, 1));
    moved.0[3] += 3;
    assert!(sum(plain, 1) != sum(moved, 1) && sum(plain, 1) != sum(plain, 5));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// (After Fidelity's `rt.rs`.)
#[test]
fn what_stays_as_it_is_is_built_to_be_traced_fast() {
    let asked = std::cell::RefCell::new(Vec::new());
    let choice = |flags, fast: [u64; 3]| {
        asked.borrow_mut().clear();
        chosen(flags, |f| {
            asked.borrow_mut().push(f);
            if f & FAST_TRACE != 0 { fast } else { [1024, 512, 123] }
        })
    };
    // Only that wish of the engine's is another one.
    for flags in [0, 2, 8, 10, 16, 18, 24, 26] {
        let fast = flags & !8 | 4;
        assert_eq!((choice(flags, [768, 900, 1]), asked.borrow().clone()), ((fast, [768, 900, 1]), vec![flags, fast]));
        assert_eq!((choice(fast, [768, 256, 1]), asked.borrow().clone()), ((fast, [768, 256, 1]), vec![fast]), "it is one already");
    }
    // What changes is brought up to date more often than it is built.
    for flags in [1, 9, 11] {
        assert_eq!((choice(flags, [1, 1, 1]), asked.borrow().clone()), ((flags, [1024, 512, 123]), vec![flags]));
    }
    // More memory than the engine has taken there is not, and an answer of nothing is none.
    assert_eq!(choice(10, [1025, 1, 1]), (10, [1024, 512, 123]));
    assert_eq!(choice(10, [0, 0, 0]), (10, [1024, 512, 123]));
    assert_eq!(choice(8, [1024, 512, 1]), (4, [1024, 512, 1]));
    assert_eq!(chosen(8, |_| [0; 3]), (8, [0; 3]));
}

#[test]
fn the_card_takes_what_is_chosen() {
    let Some((gpu, r)) = rays() else { return };
    let plain = triangles([NUMBERS_16, FLOATS_3], [300, 200], 0x10, 0x20, 12);
    for flags in [0, ALLOW_COMPACTION, FAST_BUILD, FAST_TRACE, ALLOW_UPDATE | FAST_BUILD] {
        let of = Inputs::new(BOTTOM, flags, 1, 0);
        let ((got, sizes), whole) = (r.chosen(&of, &[plain]), r.sizes(&of, &[plain]));
        assert!(sizes[0] <= whole[0] && sizes[1] > 0, "{flags}: {sizes:?} of {whole:?}");
        assert!(got == flags || got == flags & !FAST_BUILD | FAST_TRACE && flags & ALLOW_UPDATE == 0, "{flags}: {got}");
    }
    let nothing = Inputs::of_nothing();
    assert_eq!(r.chosen(&nothing, &[]), (FAST_TRACE, r.sizes(&nothing, &[])));
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// What is kept beside a structure of instances is there for as many as the engine asked for at once, so that it stays where a list was told it is.
#[test]
fn a_structure_of_instances_keeps_its_place_whatever_it_has() {
    let Some((_gpu, r)) = rays() else { return };
    let size = |count| {
        let of = Inputs::new(TOP, FAST_TRACE, count, 0x1000);
        // SAFETY: a description of the test's.
        let sizes = unsafe { r.sizes_of(std::ptr::from_ref(&of) as usize) };
        sizes[0]
    };
    let (few, many) = (size(100), size(5000));
    assert!(few < many);
    assert_eq!([many, many + 4096, few, few - 1].map(|room| r.most(room)), [5000, 5000, 100, 0]);
    let at = r.take(many).unwrap();
    let is = Built { flags: FAST_TRACE, sum: 0, small: false };
    let built = |count: u32| {
        let most = r.most(r.at(at).unwrap().0);
        r.built(at, is, 4 * u64::from(count.max(most)), true).0
    };
    let first = built(3);
    assert!(first != NOWHERE);
    assert_eq!([4000, 5000, 1].map(built), [first; 3]);
    assert_ne!(built(20_000), first, "more than it asked for");
}

/// Rays go through a structure of instances that is there and nothing else, and what one may name stays as long as they do.
#[test]
fn what_rays_go_through_stays_with_all_its_parts() {
    let Some((_gpu, r)) = rays() else { return };
    let is = Built { flags: FAST_TRACE, sum: 0, small: false };
    let [part, other, top, idle] = [4096u64, 8192, 4096, 4096].map(|bytes| r.take(bytes).unwrap());
    assert!(r.traced(top).is_err() && r.traced(0).is_err() && r.traced(top + 256).is_err(), "nobody built it");
    for at in [part, other] {
        r.built(at, is, 0, false);
    }
    for at in [top, idle] {
        r.built(at, is, 4, true);
    }
    assert_eq!(r.traced(part), Err("a structure for rays where one of triangles has come to lie"));
    assert_eq!(r.traced(top), Ok(()));
    let quiet = r.structures.bytes().0;
    let frames = |n: u64| {
        for _ in 0..n {
            r.frame();
            let _ = r.traced(top);
        }
    };
    // A part goes, and nobody builds the one it is a part of again: its bytes are nobody else's. One that no rays go through keeps nothing.
    r.given_back(part, "");
    frames(5 * super::super::field::FRAMES);
    assert_eq!(r.structures.bytes().0, quiet);
    assert!(r.traced(top).is_ok());
    // It is built again, without that part.
    r.built(top, is, 4, true);
    frames(1);
    assert_eq!(r.structures.bytes().0, quiet - 4096);
    // Frames without any rays, as in a menu, change nothing.
    r.given_back(other, "");
    frames(5 * super::super::field::FRAMES);
    (0..5 * super::super::field::FRAMES).for_each(|_| r.frame());
    assert_eq!(r.structures.bytes().0, quiet - 4096);
    assert!(r.traced(top).is_ok());
    // The same if rays go through another one from there on, and not through it.
    let next = r.take(4096).unwrap();
    r.frame();
    r.built(next, is, 4, true);
    for _ in 0..=super::super::field::FRAMES + 1 {
        r.frame();
        assert_eq!(r.traced(next), Ok(()));
    }
    assert_eq!(r.structures.bytes().0, quiet - 8192);
    // They do not come back to it before it is built again, nor go through one that is as old.
    let old = Err("a structure for rays that is older than what went");
    assert_eq!((r.traced(top), r.traced(idle)), (old, old));
    r.given_back(next, "");
    r.frame();
    // Too much of it: it is the old one that goes, until it is built again.
    r.built(top, is, 4, true);
    assert_eq!(r.traced(top), Ok(()));
    let large = r.take_stretch(HELD + 4096).unwrap();
    r.structures.leave_bare(large - r.structures.va, HELD + 4096, r.frame.load(Relaxed));
    frames(super::super::field::FRAMES + 1);
    assert_eq!(r.traced(top), old);
    frames(super::super::field::FRAMES + 1);
    assert_eq!(r.structures.bytes().0, quiet - 4096 - 8192);
    r.built(top, is, 4, true);
    assert_eq!(r.traced(top), Ok(()));
}

/// Numbers that look like chance and are the same every time.
fn chance(seed: &mut u64) -> u32 {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (*seed >> 33) as u32
}

/// Runs one of the programs over bytes: its constants, how many groups, how many words it writes.
fn run(gpu: &Gpu, r: &Rays, which: Program, source: &[u8], words: &[u32], groups: u32, out: usize) -> Vec<u32> {
    let from = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, source.len() as u64 + 16, D3D12_RESOURCE_FLAG_NONE);
    let to = own_buffer(&gpu.device, 4 * out as u64 + 256).unwrap();
    gpu.write_buffer(&from, 0, source);
    // SAFETY: buffers of the test's; a program of ours, with its parameters.
    gpu.run(|l| unsafe {
        l.SetComputeRootSignature(&r.signature);
        l.SetPipelineState(r.program(which));
        l.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, from.GetGPUVirtualAddress());
        l.SetComputeRootShaderResourceView(2, from.GetGPUVirtualAddress());
        l.SetComputeRootUnorderedAccessView(3, to.GetGPUVirtualAddress());
        // (Where the copies of instances go. No program of these writes to both.)
        l.SetComputeRootUnorderedAccessView(4, to.GetGPUVirtualAddress());
        l.Dispatch(groups, 1, 1);
    });
    gpu.read_buffer(&to, 0, 4 * out as u64).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}

/// A packed buffer as the processor reads it, from what the console's format is: three corners a triangle.
fn unpacked(bytes: &[u8], count: u32, most: u32, turned: bool) -> Vec<u16> {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let (blocks, described) = ((word(0) & 0x1ffff) as usize, word(4));
    let (list, numbers) = (12 + 16 * blocks, 12 + 16 * blocks + 4 * described as usize);
    (0..count)
        .flat_map(|t| {
            if t >= described {
                return [0; 3];
            }
            let w = word(list + 4 * t as usize);
            let block = (w >> 21) as usize;
            if block >= blocks {
                return [0; 3];
            }
            let record = 12 + 16 * block;
            let first = ((word(record) >> 14 & 1) << 16 | word(record + 4) & 0xffff) as usize;
            let mut c = [0, 7, 14].map(|shift| {
                let at = numbers + 2 * (first + (w >> shift & 0x7f) as usize);
                u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
            });
            if turned {
                c.swap(0, 2);
            }
            if c.iter().any(|&c| u32::from(c) >= most) { [0; 3] } else { c }
        })
        .collect()
}

#[test]
fn packed_triangles_come_out_as_they_were_put_in() {
    let Some((gpu, r)) = rays() else { return };
    let mut seed = 7;
    for (blocks, described, count, turned, shift) in [(3u32, 77u32, 77u32, false, 0usize), (9, 1001, 1001, true, 12), (2, 20, 31, false, 4), (300, 5000, 5000, false, 8), (0, 0, 5, true, 0)] {
        // Each block has places for 128 numbers; one of them lies past 65,536.
        let numbers = if blocks == 300 { 70_000 } else { 128 * blocks.max(1) };
        let mut bytes = vec![0u8; shift];
        let mut words = vec![blocks | 0xabc << 17, described, chance(&mut seed)];
        for b in 0..blocks {
            let first = if b == 299 { 66_000 } else { 128 * b };
            words.extend([(first >> 16) << 14 | 0x3fff, first & 0xffff | 0x7777 << 16, chance(&mut seed), chance(&mut seed)]);
        }
        for t in 0..described {
            // (One triangle names a block that is not there.)
            let block = if t == 3 { 2047 } else { chance(&mut seed) % blocks };
            words.push((0..3).fold(block << 21, |w, i| w | (chance(&mut seed) & 0x7f) << (7 * i)));
        }
        bytes.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        bytes.extend((0..numbers).flat_map(|_| ((chance(&mut seed) % 2000) as u16).to_le_bytes()));
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        let most = 1990;
        let want = unpacked(&bytes[shift..], count, most, turned);
        let out = 3 * count.div_ceil(2) as usize;
        let constants = [count, shift as u32, bytes.len() as u32, most, u32::from(turned)];
        let got: Vec<u16> = run(&gpu, &r, Program::Triangles, &bytes, &constants, count.div_ceil(128), out).iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).collect();
        assert!(got[..want.len()] == want, "{blocks} blocks, {described} triangles");
        // The bytes end early: nothing is read behind them, and what is missing is nothing.
        let end = (shift + 12 + 16 * blocks as usize + 4 * described as usize) as u32;
        let none = run(&gpu, &r, Program::Triangles, &bytes, &[count, shift as u32, end, most, 0], count.div_ceil(128), out);
        assert!(none.iter().all(|&w| w == 0));
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

#[test]
fn small_corners_come_out_where_they_were() {
    let Some((gpu, r)) = rays() else { return };
    let mut seed = 11;
    for (order, stride, shift) in [(0u32, 8usize, 0usize), (1, 8, 4), (2, 12, 8), (77, 20, 12)] {
        let (begin, step) = ([-100.5f32, 20.25, 3.0], [1.0f32 / 1024.0, 0.5, 0.125]);
        let count = 150;
        let mut bytes = vec![0u8; shift];
        let head = [begin[0].to_bits(), begin[1].to_bits(), begin[2].to_bits(), order, step[0].to_bits(), step[1].to_bits(), step[2].to_bits(), 9];
        bytes.extend(head.iter().flat_map(|w| w.to_le_bytes()));
        let mut want = Vec::new();
        for _ in 0..count {
            let n = [chance(&mut seed) >> 8 & 0xff_ffff, chance(&mut seed) & 0xff_ffff, chance(&mut seed) & 0xffff];
            let at = bytes.len();
            bytes.extend((n[0] << 8 | n[1] & 0xff).to_le_bytes());
            bytes.extend((n[2] << 16 | n[1] >> 8).to_le_bytes());
            bytes.resize(at + stride, 0xcc);
            let p: [f32; 3] = std::array::from_fn(|i| n[i] as f32 * step[i] + begin[i]);
            want.extend(match order {
                0 => [p[2], p[1], p[0]],
                1 => [p[1], p[2], p[0]],
                _ => p,
            });
        }
        let got = run(&gpu, &r, Program::Corners, &bytes, &[count, shift as u32, bytes.len() as u32, stride as u32, 0], count.div_ceil(64), want.len());
        for (i, (got, want)) in got.iter().map(|&w| f32::from_bits(w)).zip(&want).enumerate() {
            assert!((got - want).abs() <= want.abs() * 1e-6, "number {i} of order {order}: {got} is not {want}");
        }
    }
    // What is no number, or nowhere near a world, is none, whole.
    let head = [0f32.to_bits(), f32::NAN.to_bits(), 0, 2, 1f32.to_bits(), 1f32.to_bits(), 1f32.to_bits(), 0];
    let bytes: Vec<u8> = head.iter().chain(&[0u32, 0]).flat_map(|w| w.to_le_bytes()).collect();
    let got = run(&gpu, &r, Program::Corners, &bytes, &[1, 0, bytes.len() as u32, 8, 0], 1, 3);
    assert!(got.iter().all(|&w| f32::from_bits(w).is_nan()), "{got:x?}");
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// The builder's copy of an instance has no flag Direct3D has no name for, and one whose structure is not there is seen by no ray, whatever the engine wrote.
#[test]
fn the_builder_gets_no_instance_it_cannot_take() {
    let Some((gpu, r)) = rays() else { return };
    // Four entries of the list of places: kept, not there, there with nothing kept, and nobody asks for the last.
    let list = [0x40, NOWHERE, UNKEPT, 0x80];
    let low = 0x1234_5000u32;
    let one = [1.0f32, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 6.0, 0.0, 0.0, 1.0, 7.0].map(f32::to_bits);
    let instance = |rows: [u32; 12], flags: u32, at: u32| {
        let mut words = rows.to_vec();
        words.extend([0xff00_0123, flags << 24 | 0x456, at, 0]);
        words
    };
    let mut lost = one;
    lost[7] = f32::INFINITY.to_bits();
    let given = [
        instance(one, 0x0f, low),
        instance(one, 0xc1, low + 512),
        instance(one, 0xff, low + 256),
        instance(one, 0x40, low + 768 + 16),
        instance(lost, 0x04, low),
        instance(one, 0x00, low + 1024),
    ];
    let is = |of: &[u32], flags: u32, there: bool| {
        let mut words = of.to_vec();
        words[13] = flags << 24 | 0x456;
        if !there {
            (words[12], words[14], words[15]) = (0x123, 0, 0);
        }
        words
    };
    let want = [is(&given[0], 0x0f, true), is(&given[1], 0x01, true), is(&given[2], 0x0f, false), is(&given[3], 0, false), is(&given[4], 4, false), is(&given[5], 0, false)];
    let bytes: Vec<u8> = list.iter().chain(given.iter().flatten()).flat_map(|w| w.to_le_bytes()).collect();
    let words = [given.len() as u32, 16, NOWHERE, low, 0, 4];
    let got = run(&gpu, &r, Program::Instances, &bytes, &words, 1, 16 * given.len());
    for (n, want) in want.iter().enumerate() {
        assert_eq!(got[16 * n..16 * (n + 1)], want[..], "instance {n}");
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}
