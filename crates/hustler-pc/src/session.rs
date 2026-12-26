//! What the launcher reads of a session. When the game has ended, it looks through the log for which version ran, with which console's settings, how fast
//! it was and what stopped it, and shows that. It knows the words of the programs it was first made for: the lines here have them, and must keep them.
//! (What else there is to know the log says in its own words.)
use std::ffi::{CStr, c_char};
use std::path::Path;
use std::time::Duration;

use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW};

use crate::system::Game;

/// Under this name it looks for figures.
const NAME: &str = "larp_gpu::host";
/// By these words it knows that the card was lost.
pub(crate) const LOST: &str = "host GPU device removed";

/// A line of the log's head: what it is about, and what there is to know. (Lines without a time are the head's.)
fn head(about: &str, text: &str) {
    eprintln!("{}", line(about, text));
}

fn line(about: &str, text: &str) -> String {
    format!("{about:<15}{text}")
}

/// A session of this game begins, with the player's things in `data`.
pub(crate) fn begins(game: &Game, data: &Path) {
    head("console", game.model);
    head("title", &format!("{:08X}, storage {}/storage ({} MB)", game.id, data.display(), game.storage_bytes >> 20));
    // (What it runs on, as Fidelity's log has it. Nothing there names the player or the PC.)
    head("os", &system());
    head("cpu", &processor());
    head("memory", &memory());
    // (A sum over all of the program takes a moment, for which nobody has to wait.)
    let sums_up = || {
        if let Some(text) = program() {
            head("exe", &text);
        }
    };
    let _ = std::thread::Builder::new().name("program's sum".into()).spawn(sums_up);
}

/// Windows, by its numbers. (Its own that everybody can ask for is what a program says it was made for.)
fn system() -> String {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(of: *mut OSVERSIONINFOW) -> i32;
    }
    // SAFETY: plain questions; a structure that says how large it is, and Wine's own function, which gives a text that stays.
    unsafe {
        let mut of = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..std::mem::zeroed() };
        RtlGetVersion(&mut of);
        let windows = format!("Windows {}.{} build {}", of.dwMajorVersion, of.dwMinorVersion, of.dwBuildNumber);
        let Some(wine) = GetProcAddress(GetModuleHandleA(c"ntdll.dll".as_ptr().cast()), c"wine_get_version".as_ptr().cast()) else { return windows };
        let version = std::mem::transmute::<unsafe extern "system" fn() -> isize, extern "C" fn() -> *const c_char>(wine)();
        let version = if version.is_null() { "?".into() } else { CStr::from_ptr(version).to_string_lossy() };
        format!("Wine {version}; shown to the program as {windows}")
    }
}

/// The processor's own name for itself, and how many threads it has.
fn processor() -> String {
    use std::arch::x86_64::__cpuid;
    const NAMES: std::ops::RangeInclusive<u32> = 0x8000_0002..=0x8000_0004;
    let name = if __cpuid(0x8000_0000).eax < *NAMES.end() {
        "a processor without a name".into()
    } else {
        let words = NAMES.flat_map(|leaf| {
            let of = __cpuid(leaf);
            [of.eax, of.ebx, of.ecx, of.edx]
        });
        let bytes: Vec<u8> = words.flat_map(u32::to_le_bytes).take_while(|&b| b != 0).collect();
        // (Some have many spaces in them.)
        String::from_utf8_lossy(&bytes).split_whitespace().collect::<Vec<_>>().join(" ")
    };
    format!("{name}, {} logical processors", std::thread::available_parallelism().map_or(0, |n| n.get()))
}

/// The PC's memory, and how much Windows can promise in all: with a small page file that ends before the memory does, and programs crash.
fn memory() -> String {
    // SAFETY: a question about the system; the structure says how large it is. (Without an answer it stays as it is: noughts.)
    let all = unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut all);
        all
    };
    let [ram, limit, ram_free, limit_free] = [all.ullTotalPhys, all.ullTotalPageFile, all.ullAvailPhys, all.ullAvailPageFile].map(|bytes| bytes >> 20);
    format!("{ram} MB of RAM; commit limit {limit} MB (RAM and page file); free now: {ram_free} MB and {limit_free} MB")
}

/// The program's file. Its sum is how the launcher tells versions apart.
fn program() -> Option<String> {
    let path = std::env::current_exe().ok()?;
    let bytes = std::fs::read(&path).ok()?;
    let sum: String = sum(&bytes)?.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(format!("{} {} bytes, SHA-256 {sum}", path.file_name()?.display(), bytes.len()))
}

/// SHA-256, which Windows has.
fn sum(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut sum = [0; 32];
    // SAFETY: a plain calculation over bytes of ours, into a place of ours.
    let answer = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, bytes.as_ptr(), bytes.len().try_into().ok()?, sum.as_mut_ptr(), sum.len() as u32)
    };
    (answer == 0).then_some(sum)
}

/// What the player has set, of so many options: what counts, and what this program has nothing for (yet), which the launcher does not look at.
pub(crate) fn settings(file: &Path, set: &[(&str, String)], later: &[(&str, String)], of: usize) {
    head("settings", &options(file, set, later, of));
}

fn options(file: &Path, set: &[(&str, String)], later: &[(&str, String)], of: usize) -> String {
    let list = |some: &[(&str, String)]| some.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(", ");
    let mut text = format!("{}: {} of {of} options set: {}", file.display(), set.len() + later.len(), list(set));
    if !later.is_empty() {
        text += &format!("; not in this program yet: {}", list(later));
    }
    text
}

/// How many bytes NVIDIA's driver has for this program's programs.
pub(crate) fn room_for_programs(bytes: u32) {
    head("nvidia", &format!("shader heap: {} MiB, from the driver profile", bytes >> 20));
}

/// Some seconds of play: how long each of their frames took (milliseconds), how long all of them, how many draws they had; and of the card's memory
/// what is in use, how much there is, and what lies beside it (bytes).
pub(crate) fn figures(times: &mut [f32], all: Duration, draws: u64, memory: Option<[u64; 3]>) {
    for line in rate(times, all, draws).into_iter().flatten().chain(memory.map(in_use)) {
        tracing::info!(target: NAME, "{line}");
    }
}

/// (The times come before the rate they belong to.)
fn rate(times: &mut [f32], all: Duration, draws: u64) -> Option<[String; 2]> {
    let (n, last) = (times.len(), times.len().checked_sub(1)?);
    times.sort_by(f32::total_cmp);
    let at = |hundredths: usize| times[(last * hundredths + 50) / 100];
    let (seconds, each) = (all.as_secs_f64(), n as f64);
    Some([
        format!(
            "times between presents over {n} frames: shortest {:.1} ms, median {:.1}, 95th percentile {:.1}, 99th {:.1}, longest {:.1}",
            times[0],
            at(50),
            at(95),
            at(99),
            times[last]
        ),
        format!("{:.1} fps, {:.1} ms/frame, {} draws/frame", each / seconds, seconds * 1000.0 / each, draws / n as u64),
    ])
}

fn in_use([used, room, beside]: [u64; 3]) -> String {
    let mb = |bytes: u64| bytes >> 20;
    format!("card memory: the card's own in use {} MB of a budget of {} MB, the PC's shared with the card in use {} MB", mb(used), mb(room), mb(beside))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_has_the_words_the_launcher_looks_for() {
        let [size, rate, upscaler] = [("resolution", "2560x1440"), ("frame_rate", "60"), ("upscaler", "dlss")].map(|(key, value)| (key, value.to_owned()));
        let settings = |later: &[_]| line("settings", &options(Path::new(r"D:\Data\7952987A\settings.ini"), &[size.clone(), rate.clone()], later, 60));
        assert_eq!(settings(&[]), r"settings       D:\Data\7952987A\settings.ini: 2 of 60 options set: resolution=2560x1440, frame_rate=60");
        // (Its list ends at a semicolon.)
        let some = r"settings       D:\Data\7952987A\settings.ini: 3 of 60 options set: resolution=2560x1440, frame_rate=60; not in this program yet: upscaler=dlss";
        assert_eq!(settings(&[upscaler]), some);
        assert_eq!(line("console", "Xbox Series S"), "console        Xbox Series S");
        // The program of these tests, as Windows' own tool for such sums has it.
        let text = program().unwrap();
        let (name, sum) = (std::env::current_exe().unwrap(), text.split("SHA-256 ").nth(1).unwrap());
        assert!(text.starts_with(&*name.file_name().unwrap().to_string_lossy()) && sum.len() == 64, "{text}");
        let known = super::sum(b"abc").unwrap();
        assert_eq!(known[..4], [0xba, 0x78, 0x16, 0xbf]);
    }

    #[test]
    fn the_head_says_what_the_game_runs_on() {
        let (system, processor, memory) = (system(), processor(), memory());
        println!("{system}\n{processor}\n{memory}");
        let number = |after: &str| system.split(after).nth(1).and_then(|rest| rest.split([' ', '.']).next()?.parse::<u32>().ok());
        assert!(number("Windows ").is_some_and(|n| n >= 10) && number(" build ").is_some_and(|n| n > 10_000), "{system}");
        assert!(processor.ends_with(" logical processors") && !processor.contains("  ") && processor.len() > 25, "{processor}");
        let mb: Vec<u64> = memory.split(' ').filter_map(|word| word.parse().ok()).collect();
        assert!(matches!(mb[..], [ram, limit, ram_free, limit_free] if ram > 1000 && ram_free <= ram && limit_free <= limit), "{memory}");
    }

    #[test]
    fn the_figures_have_the_words_the_launcher_looks_for() {
        // A hundred frames: 95 of 20 ms, four of 40, one of 300.
        let mut times: Vec<f32> = (0..100).map(|n| if n == 50 { 300.0 } else if n % 25 == 3 { 40.0 } else { 20.0 }).collect();
        let [presents, fps] = rate(&mut times, Duration::from_secs(5), 512_345).unwrap();
        assert_eq!(presents, "times between presents over 100 frames: shortest 20.0 ms, median 20.0, 95th percentile 20.0, 99th 40.0, longest 300.0");
        assert_eq!(fps, "20.0 fps, 50.0 ms/frame, 5123 draws/frame");
        assert!(rate(&mut [], Duration::from_secs(5), 1).is_none());
        let memory = in_use([7249 << 20, 11175 << 20, 898 << 20]);
        assert_eq!(memory, "card memory: the card's own in use 7249 MB of a budget of 11175 MB, the PC's shared with the card in use 898 MB");
    }
}
