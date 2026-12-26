//! An output of a size the engine does not have itself. (Where the picture and the interface lie in it then is in `wide.rs`.)
//!
//! The engine looks its output's size up in a list of five, all 16:9, and takes 2560x1440 for one that is not there. The last of them is the largest, and no
//! output that is wider than it is high needs it: it becomes the player's size. So does any other with as many pixels as that size has, or more. The
//! engine's settings name the size too, and that the interface has a picture of its own ([`crate::settings`]); the memory for the back buffers is
//! measured for both ([`super::budget`]).
//!
//! The shape of the camera's picture should follow from the output by itself: Fidelity shows such outputs without a change to the camera. VI-Ultrawide
//! changes it, though. So it is measured once the world is drawn ([`frame`]), said in the log, and only if it is another than the picture's for good the
//! engine is given the picture's, in the six places VI-Ultrawide found. `LARP_WIDE_CAMERA=ours` gives it from the start, `=own` never.
//!
//! From Fidelity's native output (Darner's; GPL-3.0-or-later) and VI-Ultrawide v0.1.9 by outcome (`larp-ultrawide`; GPL-3.0).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use larp_game::settings::title_lists;

/// Width, height, pictures a second, 1.
type Size = [u32; 4];

const LIST: usize = 0x0615_C0C0;
const LARGEST: Size = [3840, 2160, 60, 1];

fn list(mut sizes: [Size; 5], [w, h]: [u32; 2]) -> [Size; 5] {
    let pixels = |w: u32, h: u32| u64::from(w) * u64::from(h);
    let last = sizes.len() - 1;
    for (i, size) in sizes.iter_mut().enumerate() {
        if i == last || pixels(size[0], size[1]) >= pixels(w, h) {
            [size[0], size[1]] = [w, h];
        }
    }
    sizes
}

/// If the engine's list is another than expected, the output is one of its own sizes, and the log says so.
///
/// # Safety
/// As for [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let Some(output @ [w, h]) = crate::wide::output() else { return };
    // SAFETY: by contract.
    if let Err(why) = unsafe { takes(base, output) } {
        crate::wide::refuse();
        tracing::warn!("no output of {w}x{h}: {why}");
        return;
    }
    tracing::info!("the engine: its list of sizes has {w}x{h}");
    if let Some(stage) = crate::wide::wants_stage() {
        // SAFETY: by contract.
        match unsafe { super::stage::install(base, stage) } {
            Ok(()) => crate::wide::lays_out_for(stage),
            Err(why) => tracing::warn!("{why}: the interface stays as it is"),
        }
    }
    // SAFETY: by contract.
    if let Err(why) = unsafe { camera(base, output) } {
        tracing::warn!("{why}");
    }
}

/// # Safety
/// As for [`super::install`].
unsafe fn takes(base: usize, output: [u32; 2]) -> Result<(), String> {
    // SAFETY: by contract: twenty numbers in the engine's data, which nobody reads yet.
    let is = unsafe { ((base + LIST) as *const [Size; 5]).read_unaligned() };
    if is[4] != LARGEST || !is.iter().all(|size| title_lists(size[0], size[1])) {
        return Err(format!("the engine's list of sizes at +{LIST:#x} is another one: {is:?}"));
    }
    let bytes = |sizes: [Size; 5]| sizes.as_flattened().iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
    // SAFETY: by contract.
    unsafe { super::change(base, LIST, &bytes(is), &bytes(list(is, output)), "its list of sizes") }
}

// ---- The camera's shape --------------------------------------------------------------------------------------------------------------------

/// Where the engine's cameras ask for the shape of their picture: calls of one function, which gives it (width by height, a float).
const ASKED: [(usize, [u8; 5]); 5] = [
    (0x0416_3225, [0xE8, 0xA6, 0x8E, 0x5D, 0xFC]),
    (0x0417_98AA, [0xE8, 0x21, 0x28, 0x5C, 0xFC]),
    (0x0417_AB11, [0xE8, 0xBA, 0x15, 0x5C, 0xFC]),
    (0x0418_AAC9, [0xE8, 0x02, 0x16, 0x5B, 0xFC]),
    (0x0419_3A69, [0xE8, 0x62, 0x86, 0x5A, 0xFC]),
];
const ANSWERS: usize = 0x0073_C0D0;
/// An instruction that counts an angle for the usual shape has where that is (a float) in its last four bytes, which stand here.
const USUAL_AT: usize = 0x0416_3244;
const USUAL: usize = 0x0615_A1C0;

/// Where the program of this build is mapped, if its output is one of ours.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Where the numbers are that the engine's code reads from then on: whether the shape is ours, that shape, and what the usual one is.
static OURS: AtomicUsize = AtomicUsize::new(0);

/// `f32 shape()`: that of the numbers at `ours` if it counts, else that of the engine's function at `engines`.
fn shape(ours: usize, engines: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0xB8]; // mov rax, ours
    code.extend(ours.to_le_bytes());
    code.extend([0x83, 0x38, 0x00, 0x74, 0x06]); // cmp dword ptr [rax], 0; je the engine's
    code.extend([0xC5, 0xFA, 0x10, 0x40, 0x04, 0xC3]); // vmovss xmm0, [rax + 4]; ret
    code.extend([0x48, 0xB8]); // mov rax, engines
    code.extend(engines.to_le_bytes());
    code.extend([0xFF, 0xE0]); // jmp rax
    code
}

/// # Safety
/// As for [`super::install`].
unsafe fn camera(base: usize, [w, h]: [u32; 2]) -> Result<(), String> {
    let failed = |e| format!("the engine: the camera's shape: {e}");
    BASE.store(base, Relaxed);
    if says("own") {
        return Ok(());
    }
    let at = base + USUAL_AT;
    let ours = larp_loader::near_data(at, 12).map_err(failed)?;
    let displacement = |to: usize| i32::try_from(to as i64 - (at + 4) as i64).map(i32::to_le_bytes).map_err(|_| "the engine: the camera's shape is out of reach".to_owned());
    // SAFETY: by contract; the twelve bytes are ours, and the engine's number is read as one; the bytes of the code are compared.
    unsafe {
        let numbers = ours as *mut u32;
        numbers.add(1).write((w as f32 / h as f32).to_bits());
        numbers.add(2).write(((base + USUAL) as *const u32).read_unaligned());
        for (site, call) in ASKED {
            larp_loader::call_stub(base + site, &call, &shape(ours, base + ANSWERS)).map_err(failed)?;
        }
        super::change(base, USUAL_AT, &displacement(base + USUAL)?, &displacement(ours + 8)?, "the camera's usual shape")?;
    }
    OURS.store(ours, Relaxed);
    if says("ours") {
        give();
    }
    Ok(())
}

fn says(word: &str) -> bool {
    std::env::var("LARP_WIDE_CAMERA").is_ok_and(|text| text.trim().eq_ignore_ascii_case(word))
}

/// From here on the cameras have the picture's shape from us.
fn give() {
    let ours = OURS.load(Relaxed);
    if ours != 0 {
        // SAFETY: our three numbers, which the engine's code only reads, and which stay.
        let [counts, shape, usual] = [0, 4, 8].map(|at| unsafe { AtomicU32::from_ptr((ours + at) as *mut u32) });
        usual.store(shape.load(Relaxed), Relaxed);
        counts.store(1, Relaxed);
    }
}

/// So many frames one after the other have to say the same.
const SURE: u32 = 120;

/// What the frames so far say.
#[derive(Default)]
struct Measured {
    shape: f32,
    frames: u32,
}

impl Measured {
    /// Another frame had this shape; whether it is the shape for good.
    fn one(&mut self, shape: f32) -> bool {
        if !(0.2..=10.0).contains(&shape) {
            *self = Self::default();
            return false;
        }
        if (shape - self.shape).abs() > 0.001 {
            *self = Self { shape, frames: 0 };
        }
        self.frames += 1;
        self.frames >= SURE
    }
}

/// The camera of the threads that draw: its nearest and farthest distance, its angle from top to bottom in degrees, and its shape.
///
/// # Safety
/// The program of this build is mapped at `base`.
unsafe fn seen(base: usize) -> Option<[f32; 4]> {
    let v = super::places().ok()?.viewports.as_ref()?;
    // SAFETY: by contract: an index and the record it is of, in the engine's data. (Another thread may be writing it: then it is a number of one of two frames.)
    unsafe {
        let index = ((base + v.index[1]) as *const i32).read_volatile();
        (0..16).contains(&index).then(|| ((base + v.table + index as usize * v.record + v.perspective) as *const [f32; 4]).read_volatile())
    }
}

/// What a camera's shape says of the engine, in a picture that is `wants` as wide as high: that it goes by the output, or by the usual 16:9. Another one is
/// a camera's own, a scope's or a screen's in the world, and says nothing.
fn goes_by_the_output(shape: f32, wants: f32) -> Option<bool> {
    let is = |other: f32| (shape - other).abs() / other < 0.01;
    if is(wants) { Some(true) } else { is(16.0 / 9.0).then_some(false) }
}

/// The window shows another picture of the world.
pub(crate) fn frame() {
    static SETTLED: OnceLock<()> = OnceLock::new();
    static MEASURED: Mutex<Option<Measured>> = Mutex::new(None);
    let base = BASE.load(Relaxed);
    if base == 0 || SETTLED.get().is_some() {
        return;
    }
    // SAFETY: the program of this build is there.
    let (Some([w, h]), Some([near, far, angle, shape])) = (crate::wide::output(), unsafe { seen(base) }) else { return };
    let mut measured = MEASURED.lock().unwrap_or_else(PoisonError::into_inner);
    let wants = w as f32 / h as f32;
    if !measured.get_or_insert_default().one(shape) {
        return;
    }
    let Some(right) = goes_by_the_output(shape, wants) else { return };
    if SETTLED.set(()).is_err() {
        return;
    }
    let camera = format!("the engine's camera: {angle:.1} degrees from top to bottom, from {near} to {far}, {shape:.4} as wide as high");
    if right {
        tracing::info!("{camera}, as the picture is");
    } else if OURS.load(Relaxed) != 0 {
        give();
        tracing::warn!("{camera}; the picture is {wants:.4}: from here on the camera has that (LARP_WIDE_CAMERA=own leaves it as it is)");
    } else {
        tracing::warn!("{camera}; the picture is {wants:.4}");
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    use super::*;

    #[test]
    fn the_players_size_takes_the_place_of_the_largest() {
        // (In what order the engine has the other four is not known here.)
        let is = [[1280, 720, 60, 1], [1664, 936, 60, 1], [1920, 1080, 60, 1], [2560, 1440, 60, 1], LARGEST];
        let sizes = |output| list(is, output).map(|size| (size[0], size[1]));
        for output in [[3440, 1440], [5120, 1440], [3840, 1600], [5120, 2160]] {
            let ours = (output[0], output[1]);
            assert_eq!(sizes(output), [(1280, 720), (1664, 936), (1920, 1080), (2560, 1440), ours]);
        }
        // This one has fewer pixels than the fourth has.
        assert_eq!(sizes([2560, 1080]), [(1280, 720), (1664, 936), (1920, 1080), (2560, 1080), (2560, 1080)]);
        assert!(list(is, [3440, 1440]).iter().zip(is).all(|(new, old)| new[2..] == old[2..]));
    }

    #[test]
    fn the_engines_calls_go_to_the_function_that_knows_the_shape() {
        for (site, call) in ASKED {
            let by = i32::from_le_bytes(call[1..].try_into().unwrap());
            assert_eq!((call[0], (site + 5).wrapping_add_signed(by as isize)), (0xE8, ANSWERS), "{site:#x}");
        }
    }

    #[test]
    fn the_shape_is_the_engines_until_it_is_ours() {
        extern "C" fn engines() -> f32 {
            1.5
        }
        let numbers = [AtomicU32::new(0), AtomicU32::new(2.25f32.to_bits())];
        let code = shape(numbers.as_ptr() as usize, engines as *const () as usize);
        assert!(code.len() <= 48, "as much room as the loader has for one");
        // SAFETY: memory of this test's own, and a function in it that takes nothing and gives a float.
        let asked: extern "C" fn() -> f32 = unsafe {
            let at = VirtualAlloc(None, code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!at.is_null());
            at.copy_from_nonoverlapping(code.as_ptr(), code.len());
            std::mem::transmute(at)
        };
        assert_eq!(asked(), 1.5);
        numbers[0].store(1, Relaxed);
        assert_eq!(asked(), 2.25);
    }

    #[test]
    fn a_shape_counts_once_it_has_been_there_for_a_while() {
        let mut m = Measured::default();
        assert!((1..SURE).all(|_| !m.one(16.0 / 9.0)));
        // A map or a phone in between: from the beginning.
        assert!(!m.one(1.0) && !m.one(f32::NAN));
        assert!((1..SURE).all(|_| !m.one(16.0 / 9.0)));
        assert!(m.one(16.0 / 9.0));
        assert!((m.shape - 1.7778).abs() < 1e-3);
        let of = |shape| goes_by_the_output(shape, 3440.0 / 1440.0);
        // (What is drawn is 2656x1104, which is a little wider.)
        assert_eq!([of(3440.0 / 1440.0), of(2656.0 / 1104.0), of(16.0 / 9.0), of(1.0), of(4.0 / 3.0)], [Some(true), Some(true), Some(false), None, None]);
    }
}
