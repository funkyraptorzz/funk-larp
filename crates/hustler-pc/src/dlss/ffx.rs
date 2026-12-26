//! What the game says to AMD's FidelityFX, as values.
//!
//! The descriptions are those of FidelityFX's public interface (`ffx_api.h`, `ffx_upscale.h`): a type first, then the fields. The places of the fields
//! and what stands in for numbers that are none come from LMB 0.8.1 (`larp-gpu`'s `dlss.rs`, GPL-3.0-or-later; larp-more-better and those it credits).

pub(crate) const OK: u32 = 0;
pub(crate) const UNKNOWN_TYPE: u32 = 2;
pub(crate) const PARAMETER: u32 = 6;

const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const QUERY_PHASES: u64 = 0x0001_0004;
const QUERY_JITTER: u64 = 0x0001_0005;
const QUERY_MEMORY: u64 = 0x0001_0008;

const HDR: u32 = 1 << 0;
const FULL_SIZE_MOTION: u32 = 1 << 1;
const JITTERED_MOTION: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
const AUTO_EXPOSURE: u32 = 1 << 5;

/// # Safety
/// There is a `T` in any place at `desc + offset`.
unsafe fn read<T: Copy>(desc: *const u8, offset: usize) -> T {
    // SAFETY: the caller's.
    unsafe { desc.add(offset).cast::<T>().read_unaligned() }
}

/// The type a description begins with, if it is the one that is wanted.
unsafe fn is(desc: *const u8, wanted: u64) -> Result<(), u32> {
    if desc.is_null() {
        return Err(PARAMETER);
    }
    // SAFETY: the caller's: a description begins with its type.
    if unsafe { read::<u64>(desc, 0) } == wanted { Ok(()) } else { Err(UNKNOWN_TYPE) }
}

/// What an upscaler is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Create {
    pub(crate) hdr: bool,
    /// The motion vectors are as many as the pixels of the output.
    pub(crate) full_size_motion: bool,
    pub(crate) jittered_motion: bool,
    pub(crate) depth_inverted: bool,
    pub(crate) auto_exposure: bool,
    pub(crate) most_render: [u32; 2],
    pub(crate) most_output: [u32; 2],
}

impl Create {
    /// Reconstructs the `FfxApiCreateContextUpscaleFlags` bitmask.
    pub(crate) fn ffx_flags(&self) -> u32 {
        let mut flags = 0;
        if self.hdr {
            flags |= HDR;
        }
        if self.full_size_motion {
            flags |= FULL_SIZE_MOTION;
        }
        if self.jittered_motion {
            flags |= JITTERED_MOTION;
        }
        if self.depth_inverted {
            flags |= DEPTH_INVERTED;
        }
        if self.auto_exposure {
            flags |= AUTO_EXPOSURE;
        }
        flags
    }

    /// # Safety
    /// `desc` is nothing, or a description as FidelityFX's interface has it.
    pub(crate) unsafe fn read(desc: *const u8) -> Result<Create, u32> {
        // SAFETY: the caller's; the fields are those of this type.
        unsafe {
            is(desc, CREATE_UPSCALE)?;
            let flags: u32 = read(desc, 0x10);
            Ok(Create {
                hdr: flags & HDR != 0,
                full_size_motion: flags & FULL_SIZE_MOTION != 0,
                jittered_motion: flags & JITTERED_MOTION != 0,
                depth_inverted: flags & DEPTH_INVERTED != 0,
                auto_exposure: flags & AUTO_EXPOSURE != 0,
                most_render: read(desc, 0x14),
                most_output: read(desc, 0x1C),
            })
        }
    }
}

/// One picture to be made large. The textures are the game's objects (0: none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dispatch {
    pub(crate) list: usize,
    pub(crate) colour: usize,
    pub(crate) depth: usize,
    pub(crate) motion: usize,
    pub(crate) exposure: usize,
    pub(crate) reactive: usize,
    pub(crate) transparency: usize,
    pub(crate) output: usize,
    pub(crate) jitter: [f32; 2],
    pub(crate) motion_scale: [f32; 2],
    pub(crate) render: [u32; 2],
    pub(crate) upscale: [u32; 2],
    pub(crate) frame_ms: f32,
    pub(crate) pre_exposure: f32,
    /// Nothing of the pictures before is of use.
    pub(crate) reset: bool,
    /// The nearest and the farthest the camera sees, and how far from top to bottom (radians).
    pub(crate) planes: [f32; 2],
    pub(crate) angle: f32,
    pub(crate) meters: f32,
    pub(crate) flags: u32,
}

impl Dispatch {
    /// A number that is none would stay in the upscaler's memory of earlier pictures for good, so such are replaced here.
    ///
    /// # Safety
    /// As [`Create::read`].
    pub(crate) unsafe fn read(desc: *const u8) -> Result<Dispatch, u32> {
        let or = |v: f32, good: bool, instead: f32| if v.is_finite() && good { v } else { instead };
        // SAFETY: the caller's; the fields are those of this type.
        unsafe {
            is(desc, DISPATCH_UPSCALE)?;
            let jitter: [f32; 2] = read(desc, 0x168);
            let scale: [f32; 2] = read(desc, 0x170);
            let (frame_ms, pre_exposure): (f32, f32) = (read(desc, 0x190), read(desc, 0x194));
            let meters: f32 = read(desc, 0x1A8);
            let [render, upscale]: [[u32; 2]; 2] = [read(desc, 0x178), read(desc, 0x180)];
            Ok(Dispatch {
                list: read(desc, 0x10),
                colour: read(desc, 0x18),
                depth: read(desc, 0x48),
                motion: read(desc, 0x78),
                exposure: read(desc, 0xA8),
                reactive: read(desc, 0xD8),
                transparency: read(desc, 0x108),
                output: read(desc, 0x138),
                jitter: jitter.map(|v| or(v, true, 0.0)),
                motion_scale: scale.map(|v| or(v, v != 0.0, 1.0)),
                render,
                upscale,
                frame_ms: or(frame_ms, frame_ms >= 0.0, 16.667),
                pre_exposure: or(pre_exposure, pre_exposure > 0.0, 1.0),
                reset: read::<u8>(desc, 0x198) != 0,
                planes: read(desc, 0x19C),
                angle: read(desc, 0x1A4),
                meters: or(meters, meters >= 0.0, 1.0),
                flags: read(desc, 0x1AC),
            })
        }
    }
}

/// How many places within a pixel the pictures go through: DLSS wants 8 for each pixel of the output that a drawn one covers, and 16 at the least.
fn phases(render: u32, output: u32) -> i32 {
    let ratio = output as f32 / render.max(1) as f32;
    ((8.0 * ratio * ratio).ceil() as i32).max(16)
}

/// Halton's sequence, as FidelityFX has it.
fn halton(index: i32, base: i32) -> f32 {
    let (mut part, mut sum, mut left) = (1.0f32, 0.0f32, index);
    while left > 0 {
        part /= base as f32;
        sum += part * (left % base) as f32;
        left /= base;
    }
    sum
}

/// Where in a pixel picture `index` is drawn.
fn jitter(index: i32, count: i32) -> [f32; 2] {
    let i = index.rem_euclid(count) + 1;
    [halton(i, 2) - 0.5, halton(i, 3) - 0.5]
}

/// Answers a question.
///
/// # Safety
/// As [`Create::read`]; where the description has places for answers, those can be written.
pub(crate) unsafe fn answer(desc: *const u8) -> u32 {
    if desc.is_null() {
        return PARAMETER;
    }
    // SAFETY: the caller's; the fields are those of each type.
    unsafe {
        match read::<u64>(desc, 0) {
            QUERY_PHASES => {
                let ([render, output], to): ([u32; 2], *mut i32) = (read(desc, 0x10), read(desc, 0x18));
                if render == 0 || to.is_null() {
                    return PARAMETER;
                }
                to.write_unaligned(crate::render::rr::places(phases(render, output)));
                OK
            }
            QUERY_JITTER => {
                let ([index, count], to): ([i32; 2], [*mut f32; 2]) = (read(desc, 0x10), read(desc, 0x18));
                if count <= 0 || to.iter().any(|to| to.is_null()) {
                    return PARAMETER;
                }
                to.iter().zip(jitter(index, count)).for_each(|(to, v)| to.write_unaligned(v));
                OK
            }
            QUERY_MEMORY => {
                let to: *mut [u64; 2] = read(desc, 0x10);
                if to.is_null() {
                    return PARAMETER;
                }
                to.write_unaligned([0, 0]);
                OK
            }
            _ => UNKNOWN_TYPE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Desc([u8; 0x1B0]);

    impl Desc {
        fn of(kind: u64) -> Desc {
            Desc([0; 0x1B0]).with(0, &kind.to_le_bytes())
        }
        fn with(mut self, at: usize, bytes: &[u8]) -> Desc {
            self.0[at..at + bytes.len()].copy_from_slice(bytes);
            self
        }
        fn f(self, at: usize, v: f32) -> Desc {
            self.with(at, &v.to_le_bytes())
        }
        fn u(self, at: usize, v: u32) -> Desc {
            self.with(at, &v.to_le_bytes())
        }
        fn p(self, at: usize, v: usize) -> Desc {
            self.with(at, &v.to_le_bytes())
        }
    }

    fn dispatch(d: &Desc) -> Dispatch {
        // SAFETY: a whole description.
        unsafe { Dispatch::read(d.0.as_ptr()) }.unwrap()
    }

    #[test]
    fn what_an_upscaler_is_made_for_is_read_from_its_places() {
        let d = Desc::of(CREATE_UPSCALE).u(0x10, HDR | DEPTH_INVERTED).u(0x14, 2560).u(0x18, 1440).u(0x1C, 3840).u(0x20, 2160);
        // SAFETY: a whole description.
        let c = unsafe { Create::read(d.0.as_ptr()) }.unwrap();
        assert!(c.hdr && c.depth_inverted && !c.full_size_motion && !c.jittered_motion && !c.auto_exposure);
        assert_eq!((c.most_render, c.most_output), ([2560, 1440], [3840, 2160]));
    }

    #[test]
    fn a_dispatch_is_read_from_its_places() {
        let d = Desc::of(DISPATCH_UPSCALE)
            .p(0x10, 1)
            .p(0x18, 2)
            .p(0x48, 3)
            .p(0x78, 4)
            .p(0xA8, 5)
            .p(0x138, 6)
            .f(0x168, 0.25)
            .f(0x16C, -0.5)
            .f(0x170, 2560.0)
            .f(0x174, 1440.0)
            .u(0x178, 2560)
            .u(0x17C, 1440)
            .u(0x180, 3840)
            .u(0x184, 2160)
            .f(0x190, 8.0)
            .f(0x194, 2.0)
            .with(0x198, &[1])
            .f(0x19C, 0.15)
            .f(0x1A0, 7000.0)
            .f(0x1A4, 0.9);
        let d = dispatch(&d);
        assert_eq!([d.list, d.colour, d.depth, d.motion, d.exposure, d.output], [1, 2, 3, 4, 5, 6]);
        assert_eq!((d.jitter, d.motion_scale), ([0.25, -0.5], [2560.0, 1440.0]));
        assert_eq!((d.render, d.upscale), ([2560, 1440], [3840, 2160]));
        assert_eq!((d.frame_ms, d.pre_exposure, d.reset), (8.0, 2.0, true));
        assert_eq!((d.planes, d.angle), ([0.15, 7000.0], 0.9));
    }

    #[test]
    fn a_number_that_is_none_is_replaced() {
        for wrong in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let d = [0x168, 0x16C, 0x170, 0x174, 0x190, 0x194].into_iter().fold(Desc::of(DISPATCH_UPSCALE), |d, at| d.f(at, wrong));
            let d = dispatch(&d);
            assert_eq!((d.jitter, d.motion_scale, d.frame_ms, d.pre_exposure), ([0.0; 2], [1.0; 2], 16.667, 1.0), "{wrong}");
        }
        let d = dispatch(&Desc::of(DISPATCH_UPSCALE).f(0x190, -1.0));
        assert_eq!((d.motion_scale, d.frame_ms, d.pre_exposure, d.reset), ([1.0; 2], 16.667, 1.0, false));
    }

    #[test]
    fn another_type_is_not_read() {
        let d = Desc::of(0x0002_0001);
        // SAFETY: a whole description, and nothing.
        unsafe {
            assert_eq!(Create::read(d.0.as_ptr()), Err(UNKNOWN_TYPE));
            assert_eq!(Dispatch::read(d.0.as_ptr()), Err(UNKNOWN_TYPE));
            assert_eq!(answer(d.0.as_ptr()), UNKNOWN_TYPE);
            assert_eq!(Create::read(std::ptr::null()), Err(PARAMETER));
            assert_eq!(answer(std::ptr::null()), PARAMETER);
        }
    }

    #[test]
    fn questions_are_answered_and_wrong_ones_are_not() {
        let (mut n, mut x, mut y) = (0i32, 9.0f32, 9.0f32);
        // SAFETY: whole descriptions with places for the answers.
        unsafe {
            for (render, output, want) in [(2560, 3840, 18), (1920, 3840, 32), (3840, 3840, 16)] {
                let d = Desc::of(QUERY_PHASES).u(0x10, render).u(0x14, output).p(0x18, &raw mut n as usize);
                assert_eq!((answer(d.0.as_ptr()), n), (OK, want));
            }
            let d = Desc::of(QUERY_PHASES).u(0x14, 3840).p(0x18, &raw mut n as usize);
            assert_eq!(answer(d.0.as_ptr()), PARAMETER);
            let mut d = |count: u32| Desc::of(QUERY_JITTER).u(0x14, count).p(0x18, &raw mut x as usize).p(0x20, &raw mut y as usize);
            assert_eq!(answer(d(0).0.as_ptr()), PARAMETER);
            assert_eq!(answer(d(18).0.as_ptr()), OK);
        }
        assert_eq!(x, 0.0);
        assert!((y - (1.0 / 3.0 - 0.5)).abs() < 1e-6);
        assert!((-40..40).flat_map(|i| jitter(i, 18)).all(|v| (-0.5..0.5).contains(&v)));
    }
}
