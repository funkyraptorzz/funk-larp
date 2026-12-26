//! Everything compiled before play (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! What the driver makes of a pipeline is of use to that driver alone. So in a first start, with a new driver or with new programs, the game would
//! stand still at every first sight of something, for hours of play. As other games of the PC do, the start then has everything compiled that the
//! engine is known to create, and shows how far that is ([`waiting`]). Whoever does not want to wait goes on at once, and the next start goes on where
//! this one stopped.
//!
//! A process of its own does it ([`compile_everything`]), so that what the compiler takes and leaves behind is not the game's. It is this program once
//! more, from the same place: half of what is compiled Windows keeps for the program's path alone ([`driver`]), and says nowhere for what, so that is written
//! down here ([`Finished`]). The two processes share a [`Sheet`].
//!
//! Whether something is missing takes two seconds to find out. So once nothing is, that is written down with all it depends on ([`Ready`]).
use std::cmp::Reverse;
use std::collections::{HashSet, VecDeque};
use std::ops::Deref;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use super::ahead::{Wanted, in_order};
use super::compiled::{self, Compiled, NAMELESS, Name};
use super::desc::Pipeline;
use super::driver::Place;
use super::finished::Finished;
use super::pack::Pack;
use super::pipelines::{Missing, Pipelines, wants_memory};
use super::rows::{probe_words, view_numbers};
use super::start::{Places, folder, kept, known};
use super::{card, created, driver, fidelity, rows, trial};
use crate::panels::waiting::{self, Wish};
use crate::system::{gone, roomy};

/// So many threads do it (1: all of the processor's but two), and then the process ends.
const COMPILES: &str = "LARP_PC_RENDER_COMPILE";
/// `0`: the start does not look whether something is missing.
const LOOKS: &str = "LARP_PC_RENDER_PREPARE";
/// For the process that compiles: handles of the sheet and of the game's process.
const SHARED: &str = "HUSTLER_SHARED";

/// With less to do than this there is no window: it would be gone before anybody had read it. (See [`Far::work`]; here that is four seconds.)
const SEEN: u32 = 60_000;
/// Nor when it takes no longer than this. (On a slow drive it may take longer only to find out what is missing.)
const LONG: Duration = Duration::from_secs(6);
/// Until it says how much there is to do, the other process gives a sign of life within this time, or it is taken for one that hangs.
const SILENT: Duration = Duration::from_secs(120);
/// What a pipeline costs whose programs the driver has just had, as [`Pipelines::work`] counts.
const AGAIN: u32 = 3;
/// And one of which the first half is kept: so many times less than the whole.
const REST: u32 = 6;
/// How often each process looks at what the other says, and how often the log says how far it is.
const LOOK: Duration = Duration::from_millis(50);
const SAID: Duration = Duration::from_secs(10);
/// How long the other process has to end what it has begun when nobody wants to wait any more. (A few pipelines take the driver seconds.)
const PATIENCE: Duration = Duration::from_secs(12);
/// How long the driver's own threads are waited for at the end.
const BETTERED: Duration = Duration::from_secs(30);
/// How long Fidelity's programs are waited for ([`super::fidelity`]). (They take some seconds. Well below [`SILENT`].)
const FIDELITY: Duration = Duration::from_secs(80);
/// When so many could not be written, there is no room on the disk, and the rest would be compiled for nothing.
const LOST: u64 = 64;

// ---- Whether there is anything to do -----------------------------------------------------------------------------------------------------

/// What says that nothing is missing: for which card, driver and Direct3D, programs and lists that was so.
struct Ready {
    folder: PathBuf,
    /// What the files of kept pipelines begin with.
    card: [u8; compiled::HEAD],
    /// One for each path the program is started from ([`Place`]).
    file: PathBuf,
    of: Name,
}

impl Ready {
    /// (2 did not know which pipelines fade in a first start: [`super::ahead::in_order`]. 3 may have been said while Windows' file was off:
    /// [`super::finished`]. 4 also when the card had stopped, or memory had run out, and nothing could be compiled for that: [`Failed`], [`with_memory`].
    /// 5 is of Fidelity-Hustler 4, whose list is another file.)
    const TAG: &[u8; 8] = b"HPCDONE6";

    /// `card`: names the card and what belongs to it ([`compiled::card`]); `forms`: which forms of the programs there are. `files`: a file that is another
    /// one has another length or time.
    fn new(folder: &Path, program: &Path, card: &[u8; compiled::HEAD], forms: &[u8], files: &[PathBuf]) -> Ready {
        let of = files.iter().fold(compiled::name(compiled::name(NAMELESS, card), forms), |of, file| {
            let is = std::fs::metadata(file).ok();
            let time = is.as_ref().and_then(|m| m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_nanos());
            compiled::name(compiled::name(of, &is.map_or(u64::MAX, |m| m.len()).to_le_bytes()), &time.to_le_bytes())
        });
        Ready { folder: folder.to_owned(), card: *card, file: Self::file(folder, program), of }
    }

    fn file(folder: &Path, program: &Path) -> PathBuf {
        let program = compiled::name(NAMELESS, program.to_string_lossy().to_lowercase().as_bytes());
        folder.join(format!("ready-{:016x}.bin", program as u64))
    }

    /// Whether somebody may still play an older version with what that one kept in `folder`. Each has a file like this one there for every place it is
    /// started from, once it is through. If one of another place says so, or none of this place: then nobody knows whose it is.
    fn older_played(folder: &Path, program: &Path) -> bool {
        let own = Self::file(folder, program);
        let older = |file: &Path| std::fs::read(file).is_ok_and(|have| !have.starts_with(Self::TAG));
        let ready = |file: &Path| file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("ready-"));
        !older(&own) || std::fs::read_dir(folder).is_ok_and(|all| all.flatten().map(|f| f.path()).any(|file| file != own && ready(&file) && older(&file)))
    }

    /// How long the list of what is kept is now. (Nought if the files are another card's or driver's by now, or one of them is gone: opened, both begin
    /// anew.)
    fn kept(&self) -> u64 {
        if !compiled::ours(&self.folder, &self.card) {
            return 0;
        }
        std::fs::metadata(self.folder.join(compiled::LIST)).map_or(0, |m| m.len())
    }

    /// (Somebody may have deleted what is kept: then the list is shorter than it was, or Windows' file is another one.)
    fn is(&self) -> bool {
        let have = std::fs::read(&self.file).unwrap_or_default();
        let have = have.strip_prefix(Self::TAG).and_then(|have| have.strip_prefix(&self.of.to_le_bytes()));
        let Some(([len, made, bytes], name)) = have.and_then(|have| have.split_first_chunk::<24>()).map(|(numbers, name)| {
            let [len, made, bytes] = [0, 8, 16].map(|at| u64::from_le_bytes(numbers[at..at + 8].try_into().expect("eight bytes")));
            ([len, made, bytes], String::from_utf8_lossy(name).into_owned())
        }) else {
            return false;
        };
        len > 0 && self.kept() >= len && (name.is_empty() || Place { name, made, bytes }.is_there())
    }

    /// `place`: where Windows keeps its half, if that is known.
    fn say(&self, place: Option<&Place>) -> std::io::Result<()> {
        let (name, made, bytes) = place.map_or(("", 0, 0), |p| (&*p.name, p.made, p.bytes));
        let numbers = [self.kept(), made, bytes].map(u64::to_le_bytes).concat();
        std::fs::write(&self.file, [&Self::TAG[..], &self.of.to_le_bytes(), &numbers, name.as_bytes()].concat())
    }

    fn no_longer(&self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

// ---- What the two processes tell each other ----------------------------------------------------------------------------------------------

/// How far it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Far {
    /// So many of those the engine creates have been looked at, to find out what is missing.
    looked: u32,
    /// So many pipelines have to be compiled, and so many of them are.
    missing: u32,
    made: u32,
    /// The same by what they cost ([`Pipelines::work`]): half of them take the driver a few seconds, and one alone may take it fifteen.
    work: u32,
    done: u32,
}

/// (Noughts at first.)
#[repr(C)]
struct Sheet {
    /// [`Far`], in its order.
    far: [AtomicU32; 5],
    /// The game wants to begin now.
    stop: AtomicU32,
    /// Everything is kept that can be.
    whole: AtomicU32,
    /// The files the driver and Windows keep something of it in: so many bytes, a line for each.
    len: AtomicU32,
    text: [AtomicU8; 16 << 10],
}

impl Sheet {
    fn is(&self, far: Far) {
        let Far { looked, missing, made, work, done } = far;
        self.far.iter().zip([looked, missing, made, work, done]).for_each(|(to, n)| to.store(n, Release));
    }

    fn far(&self) -> Far {
        let [looked, missing, made, work, done] = std::array::from_fn(|i| self.far[i].load(Acquire));
        Far { looked, missing, made, work, done }
    }

    /// (As many of them as there is room for.)
    fn write(&self, names: &[String]) {
        let mut len = 0;
        for name in names.iter().map(|n| format!("{n}\n")) {
            let Some(room) = self.text.get(len..len + name.len()) else { break };
            room.iter().zip(name.bytes()).for_each(|(to, byte)| to.store(byte, Relaxed));
            len += name.len();
        }
        self.len.store(len as u32, Release);
    }

    fn names(&self) -> Vec<String> {
        let len = (self.len.load(Acquire) as usize).min(self.text.len());
        let text: Vec<u8> = self.text[..len].iter().map(|b| b.load(Relaxed)).collect();
        String::from_utf8_lossy(&text).lines().map(str::to_owned).collect()
    }
}

/// A handle that goes with its owner.
struct Owned(HANDLE);
// SAFETY: a number for something of Windows' that any thread may use.
unsafe impl Send for Owned {}
// SAFETY: as above.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Owned {
    /// Its number, for a process that inherits it.
    fn number(&self) -> usize {
        self.0.0 as usize
    }
}

/// The sheet in this process, for as long as this lives.
struct Shared {
    memory: Owned,
    at: *const Sheet,
}
// SAFETY: a view of memory that is all atomics.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Shared {
    /// A new one. A process started from here on can have it, too.
    fn new() -> Result<Shared, String> {
        let inherited = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
        // SAFETY: a plain creation: memory without a file or a name.
        let memory = unsafe { CreateFileMappingW(INVALID_HANDLE_VALUE, Some(&inherited), PAGE_READWRITE, 0, size_of::<Sheet>() as u32, None) };
        Self::of(Owned(memory.map_err(|e| format!("memory for two processes: {e}"))?))
    }

    fn of(memory: Owned) -> Result<Shared, String> {
        // SAFETY: a view of all of it.
        let at = unsafe { MapViewOfFile(memory.0, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, size_of::<Sheet>()) }.Value;
        if at.is_null() {
            return Err(format!("memory of two processes: {}", windows::core::Error::from_thread()));
        }
        Ok(Shared { memory, at: at.cast() })
    }
}

impl Deref for Shared {
    type Target = Sheet;

    fn deref(&self) -> &Sheet {
        // SAFETY: a view as large as a sheet, there as long as this; whatever its bytes are, they are one.
        unsafe { &*self.at }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: the view made in `of`, once.
        let _ = unsafe { UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at.cast_mut().cast() }) };
    }
}

// ---- The game's side ---------------------------------------------------------------------------------------------------------------------

/// Before the game begins: has everything compiled that is missing for this card, its driver and these programs. Whatever comes of it, the game can
/// begin behind this; what is not kept is compiled when it is first drawn with.
pub(super) fn before_play(device: &ID3D12Device, places: &Places) {
    let Some(folder) = folder(places) else { return };
    // (Why there is no card to name is said where what is kept is opened.)
    let Ok(card) = compiled::card(device) else { return };
    let Ok(program) = std::env::current_exe() else { return };
    let played = Ready::older_played(&folder, &program);
    compiled::takes_over(&folder, &card, compiled::leaves(&folder, played));
    if std::env::var(LOOKS).is_ok_and(|v| v.trim() == "0") {
        return;
    }
    let steady: &[u8] = if rows::wanted() { rows::TAG } else { &[] };
    let probes: &[u8] = if probe_words::asked() { probe_words::TAG } else { &[] };
    let limit: &[u8] = if view_numbers::wanted() { view_numbers::TAG } else { &[] };
    let forms = [super::sun_tiles::tag(), &fidelity::state(&folder), steady, probes, limit].concat();
    let ready = Ready::new(&folder, &program, &card, &forms, &depends(places));
    if ready.is() {
        return;
    }
    // (What another driver left goes as the files are opened, and what older versions left behind that. That is the room for what comes.)
    drop(Compiled::open(&folder, card));
    compiled::forget_before(&folder, &card, compiled::leaves(&folder, played));
    if !roomy(&folder, compiled::STAYS) {
        tracing::warn!("PC renderer: whether pipelines are missing is not looked at: there is too little room for them in {}", folder.display());
        return;
    }
    ready.no_longer();
    let (began, mut speed) = (Instant::now(), Speed::default());
    let (mut tried, mut shown, mut said, mut last) = (false, false, false, Far::default());
    let mut look = |far: Far| {
        last = far;
        if !tried && (far.work >= SEEN || began.elapsed() >= LONG) {
            tried = true;
            shown = waiting::open();
        }
        if !said && far.missing > 0 {
            said = true;
            let n = far.missing;
            tracing::info!("PC renderer: {n} of the engine's pipelines are not finished for this driver, these programs and this place: that is done before play");
        }
        if !shown {
            return true;
        }
        waiting::at(far.done as f32 / far.work.max(1) as f32, speed.left(Instant::now(), far));
        let wish = waiting::wish();
        // (What the other process has begun may take some more seconds.)
        match wish {
            Wish::Wait => {}
            Wish::GoOn => waiting::begins(),
            Wish::End => waiting::over(),
        }
        wish == Wish::Wait
    };
    let mut other = Command::new(&program);
    other.env(COMPILES, "1");
    if fidelity::words::expected() {
        other.env(fidelity::words::EXPECTS, "1");
    }
    fidelity::night::hand_on(&mut other);
    let came = by_another(other, &mut look);
    let (Far { looked, missing, made, work, done }, minutes) = (last, began.elapsed().as_secs_f64() / 60.0);
    match came {
        Ok((true, names)) => {
            tracing::info!("PC renderer: everything is compiled before play: {missing} pipelines, {minutes:.1} minutes");
            if let Err(why) = ready.say(Place::among(&names).as_ref()) {
                tracing::warn!("PC renderer: {}: {why}; the next start looks again", folder.display());
            }
        }
        Ok(_) if missing == 0 => {
            tracing::info!("PC renderer: {looked} pipelines were looked at in {minutes:.1} minutes, and nobody waited for the rest; the next start looks again");
        }
        Ok(_) => {
            let part = f64::from(done) / f64::from(work.max(1)) * 100.0;
            tracing::info!(
                "PC renderer: {made} of {missing} pipelines ({part:.0} % of the work) are compiled before play, {minutes:.1} minutes; the next start goes \
                 on there"
            );
        }
        Err(why) => tracing::warn!(why, "PC renderer: pipelines are not compiled before play"),
    }
    if shown && waiting::wish() == Wish::End {
        tracing::info!("the player closed the window before the game had begun");
        gone(0);
    }
    // (It goes when the game's own window is there.)
    waiting::begins();
}

/// What the names of kept pipelines come from: the programs, and the lists that do not grow while the game runs. (This PC's own is looked at beside
/// the game: [`Programs::keep`](super::programs::Programs::keep).)
fn depends(places: &Places) -> Vec<PathBuf> {
    let own = own_list(places);
    std::iter::once(places.programs.clone()).chain(known(places).into_iter().filter(|list| *list != own)).collect()
}

/// This PC's own list ([`super::met`]).
pub(super) fn own_list(places: &Places) -> PathBuf {
    places.pipelines.join("pc").join(super::met::PIPELINES)
}

/// Has another process compile ([`compile_everything`]). `look` gets how far it is, again and again, and says whether to go on. Then whether everything
/// is finished that can be, and the files the driver and Windows have of it.
fn by_another(mut other: Command, look: &mut dyn FnMut(Far) -> bool) -> Result<(bool, Vec<String>), String> {
    let sheet = Shared::new()?;
    // SAFETY: a handle of this process that says no more than whether it still runs; one started from here on can have it.
    let own = Owned(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, true, std::process::id()) }.map_err(|e| format!("a handle of this process: {e}"))?);
    other.env(SHARED, format!("{},{}", sheet.memory.number(), own.number())).creation_flags(BELOW_NORMAL_PRIORITY_CLASS.0);
    let mut other = other.spawn().map_err(|e| format!("another process: {e}"))?;
    let ((mut heard, mut last), mut stopped) = ((Instant::now(), Far::default()), None::<Instant>);
    let ended = loop {
        match other.try_wait() {
            Ok(None) => {}
            Ok(Some(ended)) => break ended,
            Err(e) => {
                let _ = other.kill();
                return Err(format!("the process that compiles: {e}"));
            }
        }
        let far = sheet.far();
        if far != last {
            (heard, last) = (Instant::now(), far);
        }
        if !look(far) && stopped.is_none() {
            sheet.stop.store(1, Release);
            stopped = Some(Instant::now());
        }
        // (Later on one pipeline alone may take a slow processor longer than that, and there is a window to say so.)
        let hangs = far.missing == 0 && heard.elapsed() > SILENT;
        if hangs || stopped.is_some_and(|since| since.elapsed() > PATIENCE) {
            let _ = other.kill();
        }
        std::thread::sleep(LOOK);
    };
    look(sheet.far());
    let names = sheet.names();
    let freed = driver::forget(&names);
    if freed > 0 {
        tracing::info!("PC renderer: {} MiB that the driver had kept of the same are deleted", freed >> 20);
    }
    match (sheet.whole.load(Acquire) != 0, ended.success() || stopped.is_some()) {
        (whole, true) => Ok((whole, names)),
        (_, false) => Err(format!("the process that compiles ended with {ended}")),
    }
}

/// How fast it goes, by the last half minute.
#[derive(Default)]
struct Speed(VecDeque<(Instant, u32)>);

impl Speed {
    /// How long the rest takes; nothing: that is not known yet.
    fn left(&mut self, now: Instant, Far { done, work, .. }: Far) -> Option<Duration> {
        const BACK: Duration = Duration::from_secs(30);
        const FIRST: Duration = Duration::from_secs(5);
        if self.0.back().is_none_or(|(then, _)| now - *then >= Duration::from_secs(1)) {
            self.0.push_back((now, done));
        }
        while self.0.get(1).is_some_and(|(then, _)| now - *then >= BACK) {
            self.0.pop_front();
        }
        let &(then, was) = self.0.front()?;
        let (time, made) = (now - then, done.saturating_sub(was));
        (time >= FIRST && made > 0).then(|| time.mul_f64(f64::from(work.saturating_sub(done)) / f64::from(made)))
    }
}

// ---- The other process -------------------------------------------------------------------------------------------------------------------

/// Whether this process only compiles, and on how many threads.
pub fn only_compiles() -> Option<usize> {
    match std::env::var(COMPILES).ok()?.trim().parse().ok()? {
        0 => None,
        1 => Some(threads(std::thread::available_parallelism().map_or(4, |n| n.get()), left())),
        n => Some(n),
    }
}

/// Whether it does so for somebody who started it by hand, the launcher or `COMPILE-ALL.cmd`, and not for a game ([`ByGame`]).
pub fn compiles_by_hand() -> bool {
    only_compiles().is_some() && std::env::var_os(SHARED).is_none()
}

/// What a thread is given of the memory nobody uses.
const EACH: u64 = 512 << 20;

/// ... on a PC with so many processors and so many bytes of memory left. (The driver's compiler takes some hundred MiB for a large program: with a thread
/// for each processor a PC with many of them and little memory puts everything away on its disk.)
fn threads(processors: usize, left: u64) -> usize {
    const LEAST: usize = 4;
    processors.saturating_sub(2).clamp(1, LEAST.max((left / EACH) as usize))
}

/// The memory nobody uses now, that of the page file besides. (If Windows does not say: more than enough.)
fn left() -> u64 {
    // SAFETY: a question about the system; the structure says how large it is.
    unsafe {
        let mut all: MEMORYSTATUSEX = std::mem::zeroed();
        all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut all) == 0 { u64::MAX } else { all.ullAvailPhys }
    }
}

/// The game that started this process.
struct ByGame {
    sheet: Shared,
    process: Owned,
}

impl ByGame {
    /// (Without one somebody started the step by hand.)
    fn handed() -> Option<ByGame> {
        let of = std::env::var(SHARED).ok()?;
        let (sheet, process) = of.split_once(',')?;
        let [sheet, process] = [sheet, process].map(|n| n.parse::<usize>().ok().map(|n| Owned(HANDLE(n as *mut _))));
        Some(ByGame { sheet: Shared::of(sheet?).inspect_err(|why| tracing::warn!(why, "nobody hears how far it is")).ok()?, process: process? })
    }

    /// Tells it how far it is. Whether it wants more. (If it is gone, so is this process.)
    fn goes_on(&self, far: Far) -> bool {
        self.sheet.is(far);
        // SAFETY: a handle that is ours.
        if unsafe { WaitForSingleObject(self.process.0, 0) } != WAIT_TIMEOUT {
            tracing::info!("the game that wanted this is gone");
            gone(0);
        }
        self.sheet.stop.load(Acquire) == 0
    }
}

/// Compiles everything that is missing. This is all such a process does; behind [`super::card`].
pub fn compile_everything(places: &Places, threads: usize) -> Result<(), String> {
    let card::Card { device, graphics, .. } = card::get().ok_or("PC renderer: there is no device")?;
    let game = ByGame::handed();
    // (A game has done this itself: [`before_play`].)
    if let (None, Some(folder), Ok(card), Ok(program)) = (&game, folder(places), compiled::card(device), std::env::current_exe()) {
        let left = compiled::leaves(&folder, Ready::older_played(&folder, &program));
        compiled::takes_over(&folder, &card, left);
        compiled::forget_before(&folder, &card, left);
    }
    let (compiled, _, drawn) = kept(device, graphics, folder(places).as_deref());
    let compiled = compiled.ok_or("PC renderer: pipelines cannot be kept")?;
    let finished = finished(device, folder(places).as_deref());
    fidelity::host::tell(device, graphics);
    let pack = Pack::open(&places.programs)?.with_others(std::env::var_os("LARP_PC_RENDER_SWAP").map(Into::into)).with_fidelity(folder(places).as_deref());
    let probes = probe_words::wanted(&pack);
    let pack = pack.with_steady_constants(rows::wanted()).with_probe_words(probes).with_view_limit(view_numbers::wanted());
    pack.read_ahead();
    if let Some(fidelity) = pack.fidelity() {
        fidelity.settle(FIDELITY);
        tracing::info!("PC renderer: {}", fidelity.line());
    }
    let pipelines = Pipelines::with(device, Arc::new(pack), 0, Some(compiled))?.finishing(finished);
    if let Some(over) = trial::asked(&pipelines, &drawn, &known(places), threads) {
        return over;
    }
    work(pipelines, &known(places), drawn, threads, game)
}

/// What Windows has finished of what is kept in `folder`, for this program.
fn finished(device: &ID3D12Device, folder: Option<&Path>) -> Option<Finished> {
    let folder = folder?;
    // (It is opened when something is compiled.)
    driver::wake(device).inspect_err(|why| tracing::warn!(why, "PC renderer: the driver's compiler")).ok()?;
    let Some(place) = Place::among(&driver::files()) else {
        tracing::info!("PC renderer: Windows keeps nothing for this driver");
        return None;
    };
    let opened = compiled::card(device).and_then(|head| Finished::open(folder, &head, &place).map_err(|e| e.to_string()));
    opened.inspect_err(|why| tracing::warn!(why, "PC renderer: what is finished cannot be written down")).ok()
}

fn work(pipelines: Pipelines, lists: &[PathBuf], drawn: Vec<Wanted>, threads: usize, game: Option<ByGame>) -> Result<(), String> {
    let (said, whole) = all(&pipelines, lists, drawn, threads, &|far| game.as_ref().is_none_or(|g| g.goes_on(far)))?;
    // (While they are open.)
    let files = driver::files();
    // Behind this all of it is on disk.
    drop(pipelines);
    if let Some(game) = &game {
        game.sheet.write(&files);
        game.sheet.whole.store(whole.into(), Release);
    }
    tracing::info!("PC renderer: the driver and Windows have something of it in: {}", files.join("; "));
    let end = if whole { "every pipeline is compiled and there is nothing else to do" } else { "not every pipeline is compiled" };
    tracing::info!("PC renderer: {end}: {said}");
    Ok(())
}

/// Compiles every pipeline the engine is known to create (`lists`: [`created`]; one that is not there is passed over) that is not kept on disk yet.
/// It can be broken off at any time: what is written stays. `look` gets how far it is, again and again, and says whether to go on. What came of it, in
/// words, and whether it came to its end.
fn all(pipelines: &Pipelines, lists: &[PathBuf], drawn: Vec<Wanted>, threads: usize, look: &dyn Fn(Far) -> bool) -> Result<(String, bool), String> {
    let mut listed = Vec::new();
    for list in lists.iter().filter(|l| l.exists()) {
        match created::pipelines(list) {
            Ok(some) => listed.extend(some),
            Err(why) => tracing::warn!(why, "PC renderer: a list of pipelines is passed over"),
        }
    }
    if listed.is_empty() {
        return Err(format!("no list of the engine's pipelines is there: {lists:?}"));
    }
    let wanted = in_order(listed, drawn);
    let (failed, missing) = (Mutex::new(Failed::default()), Mutex::new(Vec::<(usize, Missing)>::new()));
    let is_there = || {
        // SAFETY: a plain question.
        let gone = unsafe { pipelines.device().GetDeviceRemovedReason() };
        gone.inspect_err(|why| lock(&failed).stopped = Some(why.to_string())).is_ok()
    };
    let mut looks = |n: usize| look(Far { looked: n as u32, ..Far::default() });
    let looked = each(wanted.len(), threads, &mut looks, &|i| match pipelines.missing(&wanted[i].1.0, wanted[i].1.1) {
        Ok(Missing::Nothing) => {}
        Ok(what) => lock(&missing).push((i, what)),
        Err(why) => lock(&failed).why.push(why),
    });
    let mut missing = missing.into_inner().unwrap_or_else(PoisonError::into_inner);
    missing.sort_unstable_by_key(|(i, _)| *i);
    let there = wanted.len() - missing.len() - lock(&failed).why.len();
    let turn = in_turn(&wanted, &missing, &|of| pipelines.work(of));
    let work: u32 = turn.iter().map(|(_, work)| work).sum();
    let (done, took, began) = (AtomicU32::new(0), AtomicU32::new(0), Instant::now());
    let said = |made: usize| {
        let (done, took, minutes, failed) = (done.load(Relaxed), took.load(Relaxed), began.elapsed().as_secs_f64() / 60.0, lock(&failed));
        format!(
            "{made} of {} compiled in {minutes:.1} minutes, {:.0} % of the work ({done} ms expected, {took} on {threads} threads), {there} of {} were \
             there, {} cannot be; {}{}",
            turn.len(),
            f64::from(done) / f64::from(work.max(1)) * 100.0,
            wanted.len(),
            failed.why.len(),
            pipelines.kept(),
            failed.why.first().map_or(String::new(), |f| format!("; the first that cannot be: {f}"))
        )
    };
    let (mut last, mut at) = (Instant::now(), 0);
    let mut looks = |made: usize| {
        at = made;
        if last.elapsed() >= SAID {
            last = Instant::now();
            tracing::info!("PC renderer: compiling before play: {}", said(made));
        }
        let far = Far { looked: wanted.len() as u32, missing: turn.len() as u32, made: made as u32, work, done: done.load(Relaxed) };
        look(far) && pipelines.not_kept() < LOST && is_there()
    };
    let whole = looked
        && with_memory(turn.len(), threads, &mut looks, &failed, &|| left() < EACH, &|k, again| {
            let (i, work) = turn[k];
            let (_, (of, quad)) = &wanted[i];
            let began = Instant::now();
            let kept = pipelines.keep(of, *quad, again).map(drop);
            took.fetch_add(began.elapsed().as_millis() as u32, Relaxed);
            // (What is asked for once more is not done yet.)
            let later = !again && kept.as_ref().is_err_and(|why| wants_memory(why));
            done.fetch_add(if later { 0 } else { work }, Relaxed);
            kept
        });
    if whole && !turn.is_empty() {
        // (What it gives Windows it betters behind everybody's back.)
        let since = Instant::now();
        driver::quiet(&mut |_| since.elapsed() < BETTERED && looks(turn.len()));
    }
    if pipelines.not_kept() >= LOST {
        tracing::warn!("PC renderer: what is compiled cannot be written: is the disk full?");
    }
    // (What failed for one of these is not to blame, and the next start is to look at it again.)
    let is_there = is_there();
    let said = said(at);
    let failed = failed.into_inner().unwrap_or_else(PoisonError::into_inner);
    if let Some(why) = &failed.stopped {
        tracing::warn!("PC renderer: the card stopped while pipelines were compiled: {why}");
    }
    Ok((said, whole && is_there))
}

/// What could not be compiled.
#[derive(Default)]
struct Failed {
    why: Vec<String>,
    /// The card is gone, and with it everything after that.
    stopped: Option<String>,
}

/// [`each`], for something that may fail. Memory may have run out only because so many threads were at it: what failed for that is done once more, by one
/// thread (`again`). What fails then as well would at the next start, too, and is no reason to do all of this once more; unless nothing came of any of it and
/// there still is no memory (`short`): then something else has it all, and this is not through.
fn with_memory(
    n: usize,
    threads: usize,
    look: &mut dyn FnMut(usize) -> bool,
    failed: &Mutex<Failed>,
    is_short: &dyn Fn() -> bool,
    does: &(dyn Fn(usize, bool) -> Result<(), String> + Sync),
) -> bool {
    /// (What finds no memory fails at once. Without this a moment's want of it would go through hundreds of them.)
    const PAUSE: Duration = Duration::from_millis(500);
    let (short, through) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
    let does = |i: usize, again: bool| match does(i, again) {
        Err(why) if !again && wants_memory(&why) => {
            lock(&short).push(i);
            std::thread::sleep(PAUSE);
        }
        Err(why) => lock(failed).why.push(why),
        Ok(()) => _ = through.fetch_add(usize::from(again), Relaxed),
    };
    if !each(n, threads, look, &|i| does(i, false)) {
        return false;
    }
    let left = std::mem::take(&mut *lock(&short));
    if !left.is_empty() {
        tracing::warn!("PC renderer: memory ran out for {} pipelines: they are asked for once more, one after another", left.len());
    }
    let whole = each(left.len(), 1, &mut |_| look(n), &|k| does(left[k], true));
    whole && (left.is_empty() || through.load(Relaxed) > 0 || !is_short())
}

/// The order to compile `missing` in (places in `wanted`: [`in_order`]), each with what it costs.
///
/// When the driver has just had the programs of a pipeline it is through with it in no time; but two threads with the same programs at the same time do
/// all of it twice. So of what is wanted alike, one with each pair of programs goes first, and of these the largest: the game would stand still for
/// longest because of them, and at the end the last of them would keep everybody waiting for one thread.
fn in_turn(wanted: &[(u8, Wanted)], missing: &[(usize, Missing)], work: &dyn Fn(&Pipeline) -> u32) -> Vec<(usize, u32)> {
    let mut known = HashSet::new();
    let costs = |&(i, what): &(usize, Missing)| {
        let (of, quad) = &wanted[i].1;
        let new = known.insert(([of.compute, of.mesh, of.vertex, of.pixel], *quad));
        let whole = if new { work(of).max(AGAIN) } else { AGAIN };
        (i, if what == Missing::Rest { whole.div_ceil(REST) } else { whole })
    };
    let mut turn: Vec<_> = missing.iter().map(costs).collect();
    turn.sort_by_key(|&(i, work)| (wanted[i].0, Reverse(work)));
    turn
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does something for every number below `n`, on so many threads. Meanwhile `look` gets how many are done and says whether to go on; if not, what
/// is begun is brought to its end. Whether all were done.
fn each(n: usize, threads: usize, look: &mut dyn FnMut(usize) -> bool, does: &(dyn Fn(usize) + Sync)) -> bool {
    let (next, done, goes_on) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicBool::new(true));
    std::thread::scope(|s| {
        let work = || {
            while goes_on.load(Relaxed) {
                let i = next.fetch_add(1, Relaxed);
                if i >= n {
                    break;
                }
                does(i);
                done.fetch_add(1, Relaxed);
            }
        };
        let all: Vec<_> = (0..threads.max(1)).map(|_| s.spawn(work)).collect();
        while all.iter().any(|t| !t.is_finished()) {
            if !look(done.load(Relaxed)) {
                goes_on.store(false, Relaxed);
            }
            std::thread::sleep(LOOK);
        }
    });
    look(done.load(Relaxed));
    done.load(Relaxed) == n
}

#[cfg(test)]
#[path = "prepare_tests.rs"]
mod tests;
