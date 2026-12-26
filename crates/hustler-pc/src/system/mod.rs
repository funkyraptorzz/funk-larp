//! The game's side of the system: what it asked of the console, asked of Windows (docs/PC_SYSTEM.md).
mod absent;
mod alone;
mod ask;
pub mod census;
mod ending;
mod files;
mod heap_check;
mod heap_watch;
mod imports;
mod layouts;
mod memory;
mod movies;
mod network;
pub(crate) mod pieces;
pub mod program;
pub(crate) mod ram;
mod reads;
mod saves;
mod services;
mod skip;
mod store;
pub(crate) mod streamed;
mod streams;
mod tasks;
mod threads;
mod title;
mod user;
pub(crate) mod window;

use std::ffi::{CStr, c_char};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use windows::Win32::Foundation::{E_INVALIDARG, S_OK};
use windows::core::HRESULT;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

pub use alone::alone;
pub use ending::{after_the_one_before, end};
pub(crate) use ending::{again, gone, lost};
pub(crate) use imports::Ours;
pub(crate) use memory::{Allocate, Free, allocator};
pub use movies::libraries;
pub(crate) use larp_core::patience::Patience;
pub(crate) use saves::roomy;
pub use window::Messages;

/// The game as the system knows it.
pub struct Game {
    pub id: u32,
    /// The folder with its files, and the one for what it needs only for a while.
    pub folder: PathBuf,
    pub temporary: PathBuf,
    /// Where textures are kept as they are once unpacked, and how many bytes of them; nothing: they are unpacked each time.
    pub unpacked: Option<(PathBuf, u64)>,
    /// The folders for its saves and for what else it keeps, and how much the latter may hold.
    pub saves: PathBuf,
    pub storage: PathBuf,
    pub storage_bytes: u64,
    /// The machine it takes this one for.
    pub model: &'static str,
    /// The add-ons the player owns, by the store's names.
    pub owned: Vec<String>,
    /// Where copies of the libraries go that come with the game.
    pub copies: PathBuf,
    /// What else the program asks others for and gets from us: of gamepads and of sound.
    pub answers: Vec<(&'static str, &'static str, usize)>,
    /// Who gets the window's messages for keys and the mouse, and what stops gamepads at the end.
    pub messages: Messages,
    pub stop: fn(),
    /// What the sound has to say in the log every ten seconds.
    pub says: fn() -> String,
    /// How many bytes of the world the game should aim to have in memory; nothing: as many as it wants to.
    pub stream_budget: Option<u64>,
    /// How many threads read its files; nothing: as many as suit this PC.
    pub reading_threads: Option<usize>,
}

static GAME: OnceLock<Game> = OnceLock::new();

/// Where the game's program is mapped.
static BASE: AtomicUsize = AtomicUsize::new(0);
fn base() -> usize {
    BASE.load(Relaxed)
}

#[cfg(not(test))]
fn game() -> &'static Game {
    GAME.get().expect("the services are installed with a game")
}
#[cfg(test)]
fn game() -> &'static Game {
    GAME.get_or_init(|| {
        let folder = std::env::temp_dir().join(format!("hustler-system-{}", std::process::id()));
        Game {
            id: 0x1234_ABCD,
            folder: folder.join("game"),
            temporary: folder.join("temporary"),
            unpacked: None,
            saves: folder.join("saves"),
            storage: folder.join("storage"),
            storage_bytes: 1000,
            model: "A PC",
            owned: vec!["9ABC".into()],
            copies: folder.join("copies"),
            answers: Vec::new(),
            messages: |_, _, _, _| None,
            stop: || {},
            says: String::new,
            stream_budget: None,
            reading_threads: None,
        }
    })
}

/// What the program asks others for and gets from us.
fn ours(base: usize) -> Vec<Ours> {
    let lists = [
        memory::imports(base),
        files::imports(),
        title::imports(),
        window::imports(),
        ending::imports(),
        threads::imports(),
        network::imports(),
        layouts::imports(),
        crate::render::libraries::imports(),
    ];
    lists.concat()
}

/// What the process asks of Windows for as long as it runs. On its first thread, before there is a window.
pub fn process() {
    threads::process();
}

/// Puts ours in the place of the console's, before any code of the game's runs. On the process's first thread, which the game goes on with.
///
/// # Safety
/// `base` is where the program whose BLAKE3 is `hash` is mapped.
pub unsafe fn install(hash: &str, base: usize, game: Game) -> Result<(), String> {
    if hash != crate::title::BUILD {
        return Err("the system's side is known for one build of the game, and this is another".into());
    }
    let own = program::own().ok_or("this is not the game's own PC program")?;
    BASE.store(base, Relaxed);
    let given = || crate::render::card_memory_used().map(|[_, room]| room);
    let asked = streamed::Asked { target: game.stream_budget.or_else(|| small_card(crate::render::card_memory(), given())), room, awaited: reads::into };
    let store = game.unpacked.as_ref().and_then(|(folder, bytes)| {
        let store = store::Store::open(folder, *bytes);
        store.inspect_err(|why| tracing::warn!("files: textures are unpacked each time, for {} cannot be used: {why}", folder.display())).ok()
    });
    let processors = std::thread::available_parallelism().map_or(4, |n| n.get());
    let memory = memory_of_this_pc().map(|all| all.ullTotalPhys >> 30);
    reads::install(reads::Threads::of(game.reading_threads, processors, memory), store)?;
    let _ = SAYS.set(game.says);
    window::tell(game.messages);
    ending::stops(game.stop);
    ending::install();
    let mut places = imports::places(&own.info, &[ours(base), game.answers.clone()].concat())?;
    places.extend(absent::places(&own.info)?);
    places.extend(movies::places(&own.info, &game.folder, &game.copies, &[memory::imports(base), threads::imports()].concat())?);
    // SAFETY: the build all of these are for, by its hash.
    unsafe {
        window::watched(base);
        files::install(base, &game.folder, &game.temporary)?;
        streams::install(base)?;
        services::install(base, game)?;
        memory::install(base)?;
        heap_check::install(base)?;
        heap_watch::install(base)?;
        streamed::install(base, asked)?;
        crate::render::read_back::install(base)?;
        imports::fill(base, &places)?;
        let empty = imports::empty(base, &own.info);
        if empty.is_empty() { Ok(()) } else { Err(format!("nobody has what the program asks for: {}", empty.join(", "))) }
    }
}

/// How much of the world the game should aim for with a card of so many bytes, of which Windows gives it so many: for one with less than 10 GiB, a third of
/// the card, but no more than half of what it gets. (Windows keeps some hundred MiB of every card. It is where other programs have much of it that a third
/// is too much: what is more than there is lies beside the card.)
fn small_card(bytes: u64, given: Option<u64>) -> Option<u64> {
    (bytes != 0 && bytes < 10 << 30).then(|| given.filter(|&room| room != 0).map_or(bytes / 3, |room| (bytes / 3).min(room / 2)))
}

/// What memory this PC has, and how much of it is left.
fn memory_of_this_pc() -> Option<MEMORYSTATUSEX> {
    // SAFETY: a question about the system; the structure says how large it is.
    unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut all) != 0).then_some(all)
    }
}

/// What the card and this PC have to give, now.
fn room() -> streamed::Room {
    let [used, given] = crate::render::card_memory_used().unwrap_or_default();
    let (free, promised) = memory_of_this_pc().map_or((0, 0), |all| (all.ullAvailPhys, all.ullAvailPageFile));
    streamed::Room { card: crate::render::card_memory(), given, used, free, promised }
}

/// How the game's memory stands, for the log; nothing if it is not ours.
pub(crate) fn line() -> Option<String> {
    let trap = heap_check::line().or_else(heap_watch::line).map_or_else(String::new, |trap| format!("; {trap}"));
    (base() != 0).then(|| format!("system: {}; {}; {}{trap}", streamed::line(), reads::line(), memory::line()))
}

static SAYS: OnceLock<fn() -> String> = OnceLock::new();

/// What the rest of the system has to say there.
pub(crate) fn others() -> Option<String> {
    SAYS.get().map(|says| says())
}

/// The caller's place for an answer, if it gave one.
fn put<T>(out: *mut T, value: T) -> HRESULT {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the game's place for a value of this type.
    unsafe { out.write(value) };
    S_OK
}

/// A text with its end into `size` bytes; `used` hears how many it took.
fn put_text(text: &str, size: usize, buffer: *mut u8, used: *mut usize) -> HRESULT {
    const TOO_SMALL: HRESULT = HRESULT(0x8007_007A_u32 as i32);
    if buffer.is_null() || size <= text.len() {
        return TOO_SMALL;
    }
    // SAFETY: the game's room, which holds this.
    unsafe {
        buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
        buffer.add(text.len()).write(0);
    }
    if !used.is_null() {
        let _ = put(used, text.len() + 1);
    }
    S_OK
}

/// A text of the game's, if it gave one.
fn text(at: *const c_char) -> Option<String> {
    // SAFETY: nothing, or a text with an end.
    (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_string_lossy().into_owned())
}

/// The number of a registration for something that never happens here.
fn registration() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_card_gets_a_smaller_world() {
        const MB: u64 = 1 << 20;
        const GB: u64 = 1 << 30;
        assert_eq!([small_card(0, None), small_card(10 * GB, Some(3 * GB)), small_card(24 * GB, None)], [None; 3]);
        // What Windows keeps for itself changes nothing.
        assert_eq!([None, Some(0), Some(7 * GB), Some(6 * GB), Some(6 * GB - 768 * MB)].map(|given| small_card(6 * GB, given)), [Some(2 * GB); 5]);
        assert_eq!(small_card(7956 * MB, Some((7956 - 768) * MB)), Some(2652 * MB));
        // Other programs have much of it.
        assert_eq!(small_card(8 * GB, Some(4 * GB)), Some(2 * GB));
    }
}
