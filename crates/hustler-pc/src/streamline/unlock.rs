//! More than 2x on an RTX 40: Fidelity's unlocker (F10 Picture, `LARP_MFG_UNLOCKER=1`; off unless the player asks).
//!
//! NVIDIA's library puts more than one picture between two for an RTX 50 alone. What keeps the others out is one branch in its code (`test dl, dl; jz no;
//! mov esi, most`, and `no` begins with `cmp r8d, 1`). Without that branch an RTX 40 makes them too. It is taken out in this process' memory, never in a
//! file, for an RTX 40 alone, and only where the code is that to the byte, there once, and in functions of that library. Else the log says why, and 2x
//! stays the most: a newer library may be another one.
//!
//! An RTX 50 needs none of it. An RTX 20 or 30 makes no pictures this way at all; the release of Hustler has a `winmm.dll` for those.
//!
//! After Fidelity's `mfg.rs` (`larp-gpu`, GPL-3.0-or-later).
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use larp_game::settings::Target;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, VirtualQuery};
use windows::Win32::System::ProcessStatus::EnumProcessModules;
use windows::Win32::System::Threading::GetCurrentProcess;

/// Where the branch begins `no`: `cmp r8d, 1`.
const NO: [u8; 4] = [0x41, 0x83, 0xf8, 0x01];
/// `jz` with 32 bits, and what stands there instead: a jump over the four bytes that are left of it.
const SHUT: [u8; 2] = [0x0f, 0x84];
const OPEN: [u8; 2] = [0xeb, 0x04];

/// The branch in a library's code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Branch {
    /// The address of [`SHUT`], and the one it goes to.
    at: usize,
    no: usize,
    /// The most pictures between two that come after it: 3 or 5.
    most: u32,
    open: bool,
}

/// These 13 bytes at `at` are the branch.
fn branch(at: usize, bytes: &[u8]) -> Option<Branch> {
    let &[0x84, 0xd2, a, b, d0, d1, d2, d3, 0xbe, most @ (3 | 5), 0, 0, 0] = bytes else { return None };
    let open = match [a, b] {
        SHUT => false,
        OPEN => true,
        _ => return None,
    };
    let far = i32::from_le_bytes([d0, d1, d2, d3]);
    (0x10..=0x400).contains(&far).then(|| Branch { at: at + 2, no: at + 8 + far as usize, most: most.into(), open })
}

/// The branch of a library with this code (`inside`: whether an address is in one of its functions). The error says why it stays as it is.
fn find(code: &[&[u8]], inside: impl Fn(usize) -> bool) -> Result<Branch, String> {
    let all: Vec<_> = code.iter().flat_map(|run| run.windows(13).enumerate().filter_map(|(i, w)| branch(run.as_ptr() as usize + i, w))).collect();
    let [found] = all[..] else {
        return Err(if all.is_empty() { "its code is another one".into() } else { format!("what is looked for is {} times in its code", all.len()) });
    };
    let goes_there = code.iter().any(|run| found.no.checked_sub(run.as_ptr() as usize).and_then(|i| run.get(i..i + NO.len())) == Some(&NO));
    if !goes_there || !inside(found.at) || !inside(found.no + NO.len() - 1) {
        return Err("its code is nearly the known one, but not quite".into());
    }
    Ok(found)
}

/// Whether the card is an RTX 40, by its name (Ada, which the workstations' cards have in theirs).
fn of_forties(card: &str) -> bool {
    let card = card.to_ascii_uppercase();
    let mut words = card.split(|c: char| !c.is_ascii_alphanumeric());
    !card.contains("QUADRO") && (card.contains("RTX 40") || card.contains("NVIDIA L40") || words.any(|word| word == "ADA"))
}

/// Whether the library makes such pictures: the one beside the game, or a newer one that NVIDIA's driver keeps.
fn makes_them(file: &Path) -> bool {
    let file = file.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
    let name = file.rsplit('\\').next().unwrap_or_default();
    name.contains("nvngx_dlssg") || file.contains("\\models\\dlssg\\") && name.ends_with(".bin")
}

/// The libraries of this process.
fn libraries() -> Vec<(HMODULE, PathBuf)> {
    use std::os::windows::ffi::OsStringExt;
    let mut all = vec![HMODULE::default(); 1024];
    let mut bytes = 0;
    // SAFETY: a place for so many, and for the size of all there are.
    if unsafe { EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), size_of_val(&*all) as u32, &mut bytes) }.is_err() {
        return Vec::new();
    }
    all.truncate(bytes as usize / size_of::<HMODULE>());
    let mut name = vec![0; 2048];
    let named = |library: HMODULE| {
        // SAFETY: a library of this process, and a place for its name.
        let long = unsafe { GetModuleFileNameW(Some(library), &mut name) } as usize;
        (library, PathBuf::from(std::ffi::OsString::from_wide(&name[..long])))
    };
    all.into_iter().map(named).collect()
}

/// Its code: the runs of its pages that are executed and not written.
fn code(library: HMODULE) -> Vec<&'static [u8]> {
    let mut all = Vec::new();
    let mut at = library.0 as usize;
    loop {
        let mut pages = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: a place for what is said of the address.
        let known = unsafe { VirtualQuery(Some(at as *const _), &mut pages, size_of_val(&pages)) };
        if known == 0 || pages.AllocationBase != library.0 || pages.RegionSize == 0 {
            return all;
        }
        if pages.State == MEM_COMMIT && pages.Protect == PAGE_EXECUTE_READ {
            // SAFETY: pages of a library that stays (NVIDIA's do until the game ends), which are there and can be read.
            all.push(unsafe { std::slice::from_raw_parts(pages.BaseAddress.cast::<u8>(), pages.RegionSize) });
        }
        at = pages.BaseAddress as usize + pages.RegionSize;
    }
}

/// Whether the address is in a function of this library.
fn inside(library: HMODULE, at: usize) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;
    let mut of = 0;
    // SAFETY: a question about an address; the answer is not followed.
    let entry = unsafe { RtlLookupFunctionEntry(at as u64, &mut of, std::ptr::null_mut()) };
    !entry.is_null() && of == library.0 as u64
}

/// Takes the branch out of this library. The most pictures between two after that.
fn open_one(library: HMODULE) -> Result<u32, String> {
    let found = find(&code(library), |at| inside(library, at))?;
    if !found.open {
        // SAFETY: the library's code, looked at just now. It runs when it is asked for pictures, which is done by this thread.
        unsafe { larp_loader::patch(found.at, &SHUT, &OPEN) }.map_err(|e| format!("its code cannot be changed ({e})"))?;
    }
    Ok(found.most)
}

/// Whether the player wants it, and the card is one of those. (Without: nothing here does anything.)
fn wanted() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| {
        let asked = crate::settings::wanted(Target::MfgUnlocker) == Some(1.0);
        let card = crate::render::card_name().unwrap_or_default();
        if asked && !of_forties(card) {
            tracing::info!("Streamline: the MFG unlocker is for RTX 40 cards: nothing is changed for {card}");
        }
        asked && of_forties(card)
    })
}

/// Opens those libraries that are there by now, each once. The most pictures between two they make since; none: what they say themselves counts.
pub(super) fn open() -> Option<u32> {
    static SEEN: Mutex<Vec<(usize, Option<u32>)>> = Mutex::new(Vec::new());
    if !wanted() {
        return None;
    }
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    for (library, file) in libraries().into_iter().filter(|(_, file)| makes_them(file)) {
        if seen.iter().any(|s| s.0 == library.0 as usize) {
            continue;
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let opened = open_one(library);
        match &opened {
            Ok(most) => tracing::info!("Streamline: up to {}x on this RTX 40: one branch of {name} is taken out in memory (MFG unlocker)", most + 1),
            Err(why) => tracing::warn!("Streamline: the MFG unlocker leaves {name} as it is, and 2x stays the most: {why}"),
        }
        seen.push((library.0 as usize, opened.ok()));
    }
    // (Which of several is asked is the library's own choice.)
    seen.iter().filter_map(|s| s.1).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library's code with the branch at each of `at`, which goes `far` bytes on.
    fn code_with(at: &[usize], far: i32, most: u8, two: [u8; 2]) -> Vec<u8> {
        let mut code = vec![0x90; 0x1000];
        for &at in at {
            let [a, b] = two;
            let [d0, d1, d2, d3] = far.to_le_bytes();
            code[at..at + 13].copy_from_slice(&[0x84, 0xd2, a, b, d0, d1, d2, d3, 0xbe, most, 0, 0, 0]);
            let no = at + 8 + far as usize;
            code[no..no + 4].copy_from_slice(&NO);
        }
        code
    }

    #[test]
    fn the_branch_is_found_where_it_is_the_known_one() {
        for (at, far, most, two, open) in [(0x40, 0x103, 5, SHUT, false), (0x41, 0x240, 3, SHUT, false), (0x40, 0x103, 5, OPEN, true)] {
            let code = code_with(&[at], far, most, two);
            let start = code.as_ptr() as usize;
            let found = find(&[&[0x90; 64], &code], |_| true).unwrap();
            assert_eq!(found, Branch { at: start + at + 2, no: start + at + 8 + far as usize, most: most.into(), open });
        }
    }

    #[test]
    fn anything_else_stays_as_it_is() {
        let refused = |code: &[u8]| find(&[code], |_| true).unwrap_err();
        // Another number, a branch too near, one too far, twice the same.
        assert!(refused(&code_with(&[0x40], 0x103, 7, SHUT)).contains("another one"));
        assert!(refused(&code_with(&[0x40], 8, 5, SHUT)).contains("another one"));
        assert!(refused(&code_with(&[0x40], 0x401, 5, SHUT)).contains("another one"));
        assert!(refused(&code_with(&[0x40, 0x200], 0x103, 5, SHUT)).contains("2 times"));
        // It goes to something else, or out of the code; the places are in no function of the library's.
        let mut other = code_with(&[0x40], 0x103, 5, SHUT);
        other[0x40 + 8 + 0x103] = 0x90;
        assert!(refused(&other).contains("not quite"));
        let whole = code_with(&[0x40], 0x103, 5, SHUT);
        assert!(refused(&whole[..0x80]).contains("not quite"));
        assert!(find(&[&whole], |_| false).unwrap_err().contains("not quite"));
    }

    #[test]
    fn the_forties_are_known_by_name() {
        for card in ["NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 4060 Laptop GPU", "NVIDIA RTX 6000 Ada Generation", "NVIDIA L40S", "nvidia geforce rtx 4070 ti super"] {
            assert!(of_forties(card), "{card}");
        }
        for card in ["NVIDIA GeForce RTX 5090", "NVIDIA GeForce RTX 3080", "Quadro RTX 4000", "NVIDIA RTX A4000", "AMD Radeon RX 7900 XTX", "NVIDIA RTX PRO 6000 Blackwell", ""] {
            assert!(!of_forties(card), "{card}");
        }
    }

    #[test]
    fn the_libraries_that_make_pictures_are_known() {
        for file in [r"C:\Hustler\bin\streamline\nvngx_dlssg.dll", r"C:\ProgramData\NVIDIA\NGX\models\dlssg\versions\190\files\190_E658703.bin"] {
            assert!(makes_them(Path::new(file)), "{file}");
        }
        for file in [r"C:\Hustler\bin\dlss\nvngx_dlss.dll", r"C:\ProgramData\NVIDIA\NGX\models\dlss\versions\190\files\190_E658703.bin", r"C:\nvngx_dlssg\other.dll"] {
            assert!(!makes_them(Path::new(file)), "{file}");
        }
    }

    // What NVIDIA's library has there, as far as it matters here: the most pictures between two, for a new card (`dl`) and for any other.
    std::arch::global_asm!(
        ".globl hustler_test_most",
        ".seh_proc hustler_test_most",
        "hustler_test_most:",
        "push rsi",
        ".seh_pushreg rsi",
        ".seh_endprologue",
        "test dl, dl",
        ".byte 0x0f, 0x84",
        ".long 3f - 2f",
        "2:",
        "mov esi, 5",
        "jmp 4f",
        ".fill 16, 1, 0x90",
        "3:",
        "cmp r8d, 1",
        "mov esi, 1",
        "4:",
        "mov eax, esi",
        "pop rsi",
        "ret",
        ".seh_endproc",
    );

    unsafe extern "system" {
        fn hustler_test_most(_: usize, new: bool, _: u32) -> u32;
    }

    #[test]
    fn without_the_branch_every_card_is_a_new_one() {
        // SAFETY: the function above.
        let most = || [false, true].map(|new| unsafe { hustler_test_most(0, new, 1) });
        assert_eq!(most(), [1, 5]);
        let here = hustler_test_most as *const () as usize;
        let (library, _) = libraries().into_iter().find(|(library, _)| inside(*library, here)).unwrap();
        assert_eq!((open_one(library), most()), (Ok(5), [5, 5]));
        // It is known again as it is now.
        assert_eq!((open_one(library), most()), (Ok(5), [5, 5]));
    }

    #[test]
    fn the_code_of_a_loaded_library_is_seen() {
        let all = libraries();
        let (library, _) = all.iter().find(|(_, file)| file.file_name().is_some_and(|name| name.eq_ignore_ascii_case("ntdll.dll"))).expect("ntdll is there");
        let code = code(*library);
        assert!(code.iter().map(|run| run.len()).sum::<usize>() > 0x1000);
        assert_eq!(open_one(*library), Err("its code is another one".into()));
        // This function is in the test's own program, and in no other.
        let here = the_code_of_a_loaded_library_is_seen as fn() as usize;
        assert!(all.iter().filter(|(library, _)| inside(*library, here)).count() == 1 && !inside(*library, here));
    }
}
