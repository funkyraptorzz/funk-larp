//! Moonshine's even-noise fix for checkerboard lamp shadows (`LARP_EVEN_NOISE=0`: as the game has it).
//!
//! The four checkerboard `CS_GenerateShadowMasks_*` compute shaders sample a screen-space noise
//! `fract(52.98 * fract(0.0671 * x + 0.0058 * y))` shifted each frame by `5.588` on both axes.
//! Because these four run on every second pixel (checkerboard), the original constants alias into
//! ~5-pixel slanted stripes on lamp-lit surfaces (especially cars) that survive the 3x3 denoiser.
//!
//! Replacing the three constants with checkerboard-tuned values removes the stripes at zero FPS
//! cost while keeping the `SPREAD` (`52.98`) constant as an integrity guard.
use std::borrow::Cow;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::super::desc::Stage;

/// Environment switch (`LARP_EVEN_NOISE=0` disables the constant replacement).
pub(super) const SWITCH: &str = "LARP_EVEN_NOISE";

/// `CS_GenerateShadowMasks_Checkerboard_NoHair`, `_RaytracedCheckerboard`, `_Checkerboard`,
/// and `_Checkerboard_SampleHairScreenSpace`, paired with how many times each evaluates the noise.
pub(super) const PROGRAMS: [(u64, usize); 4] = [
    (0x5cf0_0dc3_9042_edaf, 1),
    (0xb53d_d5ba_ea7a_c7da, 1),
    (0x208e_39fa_fbdf_639d, 1),
    (0x4760_8b6c_1315_2cd1, 2),
];

/// Original constant, checkerboard-tuned replacement, and occurrences per noise evaluation:
/// frame shift (x and y), then x and y coefficients.
const NUMBERS: [(u32, u32, usize); 3] = [
    (0x40b2_d2d8, 0x413a_ebbf, 2), // 5.588238 -> 11.682555
    (0x3d89_7143, 0x3d12_23a9, 1), // 0.06711056 -> 0.0356785
    (0x3bbf_4590, 0x3d4c_12d0, 1), // 0.00583715 -> 0.0498226
];

/// `52.98`: appears once per noise evaluation and stays unchanged as a structural guard.
const SPREAD: u32 = 0x4253_ee82;

/// Whether the checkerboard lamp-shadow noise fix is enabled (default: on).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var(SWITCH).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false")))
}

/// Whether `hash` at `stage` is one of the four checkerboard lamp-shadow compute shaders and the fix is enabled.
pub(super) fn has(hash: u64, stage: Stage) -> bool {
    stage == Stage::Compute && on() && PROGRAMS.iter().any(|&(h, _)| h == hash)
}

/// Returns `bytes` unchanged, or a patched copy with checkerboard-tuned noise constants if `hash` is one of the four.
pub(super) fn of<'a>(hash: u64, stage: Stage, bytes: &'a [u8]) -> Cow<'a, [u8]> {
    if stage != Stage::Compute || !on() {
        return Cow::Borrowed(bytes);
    }
    let Some(&(_, times)) = PROGRAMS.iter().find(|&&(h, _)| h == hash) else {
        return Cow::Borrowed(bytes);
    };
    static SAID: AtomicU32 = AtomicU32::new(0);
    match changed(bytes, times) {
        Some(new) => {
            if SAID.fetch_add(1, Relaxed) < 8 {
                tracing::info!(
                    program = format_args!("{hash:016x}"),
                    "shadows of lamps: their noise fits the checkerboard (LARP_EVEN_NOISE=0: the game's own, with fine stripes)"
                );
            }
            Cow::Owned(new)
        }
        None => {
            tracing::warn!(program = format_args!("{hash:016x}"), "shadows of lamps: the program is not as expected, its noise is left as it is");
            Cow::Borrowed(bytes)
        }
    }
}

const XDAT: usize = 0x18;
const NATIVE: u32 = 0x0d;
const PACKED_HEADER: usize = 0x18;

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn put(b: &mut [u8], at: usize, v: u32) -> Option<()> {
    b.get_mut(at..at.checked_add(4)?)?.copy_from_slice(&v.to_le_bytes());
    Some(())
}

/// Byte offsets of every aligned dword equal to `n`.
fn places(code: &[u8], n: u32) -> Vec<usize> {
    code.chunks_exact(4).enumerate().filter(|(_, w)| **w == n.to_le_bytes()).map(|(i, _)| i * 4).collect()
}

/// Replaces the 3 noise constants in unpacked native code; returns `None` if `SPREAD` or any constant
/// does not appear the exact expected number of times.
fn renumber(code: &mut [u8], times: usize) -> Option<()> {
    if places(code, SPREAD).len() != times {
        return None;
    }
    let found: Vec<_> = NUMBERS.iter().map(|&(old, new, each)| (places(code, old), new, each * times)).collect();
    if found.iter().any(|(at, _, want)| at.len() != *want) {
        return None;
    }
    for (at, new, _) in found {
        for at in at {
            put(code, at, new)?;
        }
    }
    Some(())
}

/// Uncompressed (stored) zlib stream wrapping `data`.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut chunks = data.chunks(0xFFFF).peekable();
    while let Some(c) = chunks.next() {
        out.push(u8::from(chunks.peek().is_none()));
        out.extend((c.len() as u16).to_le_bytes());
        out.extend((!(c.len() as u16)).to_le_bytes());
        out.extend(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}

fn unpacked(blob: &[u8]) -> Option<Vec<u8>> {
    if blob.get(..4)? != b"XBCH" || u32_at(blob, 12)? != 0 || u32_at(blob, 20)? != 0 {
        return None;
    }
    let (packed, size) = (u32_at(blob, 8)? as usize, u32_at(blob, 16)? as usize);
    if size > 4 << 20 {
        return None;
    }
    let mut out = vec![0; size];
    let mut z = zlib_rs::Inflate::new(true, 15);
    let status = z.decompress(blob.get(PACKED_HEADER..PACKED_HEADER.checked_add(packed)?)?, &mut out, zlib_rs::InflateFlush::Finish);
    (status.ok()? == zlib_rs::Status::StreamEnd && z.total_out() as usize == size).then_some(out)
}

/// Unpacks the native RDNA2 blob inside a DXBC/DXIL container, applies `renumber`, and repacks it.
fn changed(container: &[u8], times: usize) -> Option<Vec<u8>> {
    let c = larp_shader::Container::parse(container).ok()?;
    let at = c.parts.iter().position(|p| p.fourcc == larp_shader::FourCC::DXIL)?;
    let mut part = c.parts[at].data.to_vec();
    if part.get(XDAT..XDAT + 4)? != b"XDAT" {
        return None;
    }
    let mut done = 0;
    for i in 0..(u32_at(&part, XDAT + 4)? as usize).min(64) {
        let entry = XDAT + 12 + 12 * i;
        if u32_at(&part, entry)? != NATIVE {
            continue;
        }
        let (from, len) = (u32_at(&part, entry + 4)? as usize, u32_at(&part, entry + 8)? as usize);
        let blob = part.get(from..from.checked_add(len)?)?;
        let mut head = blob.get(..PACKED_HEADER)?.to_vec();
        let mut code = unpacked(blob)?;
        renumber(&mut code, times)?;
        let stream = stored(&code);
        put(&mut head, 8, stream.len() as u32)?;
        part.resize(part.len().next_multiple_of(8), 0);
        let to = part.len();
        part.extend(head);
        part.extend(stream);
        let size = part.len() - to;
        part.resize(part.len().next_multiple_of(4), 0);
        put(&mut part, entry + 4, to as u32)?;
        put(&mut part, entry + 8, size as u32)?;
        done += 1;
    }
    if done != 1 {
        return None;
    }
    let mut out = container.get(..0x20 + 4 * c.parts.len())?.to_vec();
    for (i, p) in c.parts.iter().enumerate() {
        let data = if i == at { &part[..] } else { p.data };
        let here = out.len() as u32;
        put(&mut out, 0x20 + 4 * i, here)?;
        out.extend(p.fourcc.0);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    let size = out.len() as u32;
    put(&mut out, 0x18, size)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(times: usize) -> Vec<u8> {
        let one = [0x7E00_0280, 0x40b2_d2d8, 1, 0x40b2_d2d8, 2, 0x3bbf_4590, 3, 0x3d89_7143, SPREAD, 0xBF81_0000_u32];
        one.repeat(times).into_iter().flat_map(u32::to_le_bytes).collect()
    }

    fn container(code: &[u8]) -> Vec<u8> {
        let mut z = b"XBCH".to_vec();
        z.extend(3u32.to_le_bytes());
        let s = stored(code);
        z.extend((s.len() as u64).to_le_bytes());
        z.extend((code.len() as u64).to_le_bytes());
        z.extend(s);
        let mut part = vec![0; XDAT];
        part.extend(b"XDAT");
        for v in [1u32, 0, NATIVE, 48, z.len() as u32] {
            part.extend(v.to_le_bytes());
        }
        assert_eq!(part.len(), 48);
        part.extend(z);
        part.resize(part.len().next_multiple_of(4), 0);
        let mut out = b"DXBC".to_vec();
        out.resize(0x1C, 0);
        out.extend(2u32.to_le_bytes());
        out.extend([0; 8]);
        for (i, (name, data)) in [(b"DXIL", &part[..]), (b"STAT", &[7u8; 12][..])].into_iter().enumerate() {
            let here = out.len() as u32;
            put(&mut out, 0x20 + 4 * i, here).unwrap();
            out.extend(name);
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data);
        }
        let size = out.len() as u32;
        put(&mut out, 0x18, size).unwrap();
        out
    }

    fn native(container: &[u8]) -> Vec<u8> {
        let c = larp_shader::Container::parse(container).unwrap();
        let p = c.part(larp_shader::FourCC::DXIL).unwrap().data;
        let (from, len) = (u32_at(p, 40).unwrap() as usize, u32_at(p, 44).unwrap() as usize);
        unpacked(&p[from..from + len]).unwrap()
    }

    #[test]
    fn only_the_numbers_change_and_the_parts_after_stay_whole() {
        for times in [1, 2] {
            let old = container(&code(times));
            let new = changed(&old, times).expect("as expected");
            let (a, b) = (native(&old), native(&new));
            assert_eq!(a.len(), b.len());
            let differ = a.chunks(4).zip(b.chunks(4)).filter(|(x, y)| x != y).count();
            assert_eq!(differ, 4 * times);
            assert!(NUMBERS.iter().all(|&(o, n, each)| places(&b, o).is_empty() && places(&b, n).len() == each * times));
            assert_eq!(places(&b, SPREAD).len(), times, "SPREAD stays intact");
            let c = larp_shader::Container::parse(&new).unwrap();
            assert_eq!((c.size, c.parts[1].data), (new.len(), &[7u8; 12][..]));
        }
    }

    #[test]
    fn spread_guard_and_unexpected_counts_leave_program_alone() {
        // Missing SPREAD guard must reject even when all 3 noise constants are present.
        let mut without_spread = code(1);
        for at in places(&without_spread, SPREAD) {
            put(&mut without_spread, at, 0x3f80_0000).unwrap();
        }
        assert!(changed(&container(&without_spread), 1).is_none(), "missing SPREAD guard");
        assert!(changed(&container(&code(1)), 2).is_none(), "another count");
        assert!(changed(&container(&[0; 64]), 1).is_none(), "no noise in it");
        assert!(changed(b"DXBC", 1).is_none());
        let other = container(&code(1));
        assert!(matches!(of(0x1234_5678_9abc_def0, Stage::Compute, &other), Cow::Borrowed(_)), "not one of the four");
        assert!(matches!(of(PROGRAMS[0].0, Stage::Pixel, &other), Cow::Borrowed(_)), "wrong stage");
    }

    #[test]
    fn a_long_program_is_stored_in_more_than_one_block() {
        let long: Vec<u8> = (0..200_000u32).map(|i| (i * 31 >> 3) as u8).collect();
        let mut z = b"XBCH".to_vec();
        let s = stored(&long);
        for v in [3, s.len() as u32, 0, long.len() as u32, 0] {
            z.extend(v.to_le_bytes());
        }
        z.extend(s);
        assert_eq!(unpacked(&z).unwrap(), long);
    }
}
