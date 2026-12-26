//! What is known of a card that stopped answering: why, and with `LARP_D3D12_DRED=1` the address it could not read, what lies there, and what
//! it was at. (`LARP_D3D12_DRED=faults`: the address alone; `light`: what it was at alone, by our markers.)
//!
//! Without the switch nothing is kept, but the start after one in which the card stopped asks the player ([`QUESTION`]): with a yes the [`STARTS`] from there on
//! keep a record, and if the card stops again the log says at what; otherwise the game starts as always, and nobody is asked again until the card stops once
//! more. A small file beside their settings tells the one start of the other ([`begins`], [`stopped`]). (It was the next start alone, without a question, and
//! the next log a player sent was not of that one; then it was five, and players wondered why the game was slow.) The first of them keeps all of it, the
//! others the light form: what the whole costs depends on the card, and can be most of its speed. (Of another port of the game an RTX 5060 is told to have made
//! 5.7 pictures a second with the address alone, 19.6 with the light form and 20.4 without any, and an RTX 2080 Ti to have lost 37 ms a frame to the kinds of
//! all commands.)
//!
//! The runtime then keeps the kinds of the commands of each list and how many of them the card has finished, but not whose they are. So each
//! piece of our work has a marker in front of it, and what the markers stand for is kept here: the n-th marker in what the runtime kept of a
//! list is the n-th name of ours. In the light form it keeps the markers and nothing else.
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::recorder::Open;

/// So many names are told of a list that stopped, from the last one before the commands the card was at.
const NAMES: usize = 40;
/// So many commands of a list the runtime keeps, by its specification: later ones are written over the first.
const RING: usize = 65_536;

/// The names of the markers of each list, by the list's address, from when it was recorded last.
static LISTS: Mutex<BTreeMap<usize, Vec<String>>> = Mutex::new(BTreeMap::new());

fn lists() -> MutexGuard<'static, BTreeMap<usize, Vec<String>>> {
    LISTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the runtime keeps of the card's work.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Keeps {
    /// What it can say of an address the card could not read.
    address: bool,
    /// The commands of each list, and how far the card came.
    work: bool,
    /// Of these our markers alone.
    light: bool,
    /// Everything the card is given is looked at besides, however slow that is.
    looks: bool,
}

/// Whether the runtime keeps the commands. (`super::card` switches it on, before there is a device.)
pub(crate) fn on() -> bool {
    kept().work
}

/// Whether it keeps our markers alone: there should not be more of them than it takes to tell what the card was at.
pub(crate) fn light() -> bool {
    kept().light
}

/// Whether it keeps what it can say of an address the card could not read.
pub(crate) fn watched() -> bool {
    kept().address
}

/// Whether everything the card is given is looked at besides, however slow that is.
pub(crate) fn searched() -> bool {
    kept().looks
}

fn kept() -> Keeps {
    static KEPT: OnceLock<Keeps> = OnceLock::new();
    *KEPT.get_or_init(|| wanted(&std::env::var("LARP_D3D12_DRED").unwrap_or_default(), LAST.get().map_or(0, |last| last.1)))
}

/// What the switch asks for; `starts`: so many are to keep a record because the card stopped, this one among them (0: none is).
fn wanted(switch: &str, starts: u32) -> Keeps {
    const LIGHT: Keeps = Keeps { address: false, work: true, light: true, looks: false };
    match (switch.trim(), starts) {
        ("", 0) | ("0" | "off", _) => Keeps::default(),
        ("", STARTS) => Keeps { address: true, work: true, light: false, looks: false },
        ("" | "light", _) => LIGHT,
        ("faults", _) => Keeps { address: true, ..Keeps::default() },
        _ => Keeps { address: true, work: true, light: false, looks: true },
    }
}

/// So many starts keep a record if the player wants one, that one among them.
const STARTS: u32 = 5;

/// What the player is asked at the start after one in which the card stopped.
const QUESTION: &str = "The game ended last time because the graphics card stopped answering.\n\n\
     Write more into the log this time and the next four, to help find the cause?\n\n\
     Yes: the game may run much slower this time, and a little slower the next four. If it happens again, send logs\\play.log before you play again.\n\
     No: the game starts normally.\n\n\
     Without an answer it starts normally in 30 seconds.";
/// So long it waits for an answer: whoever plays with a controller from the sofa may have none to give.
const PATIENCE: Duration = Duration::from_secs(30);

/// How the file begins once the player wants a record. (Any other text is of a card that stopped and a player who was not asked yet, whatever version wrote it.)
const WANTED: &str = "A record of the graphics card's work is wanted. Starts that keep one: ";
/// ... and how version 4 began it, which asked nobody and counted its five starts: with fewer left there were some since in which the card did not stop.
const COUNTED: &str = "The graphics card stopped answering. Starts that keep a record of its work from here on: ";

/// The file that says that the card stopped lately, and for how many starts it counted at this one.
static LAST: OnceLock<(PathBuf, u32)> = OnceLock::new();

/// A start with the player's things in `data`, before anything of the card is made.
pub(crate) fn begins(data: &Path) {
    let file = data.join("card-stopped.txt");
    let switch = std::env::var("LARP_D3D12_DRED").is_ok_and(|v| !v.trim().is_empty());
    let mut asked = false;
    let starts = take(&file, || {
        // (Who has set the switch has said what they want.)
        asked = !switch;
        asked && crate::question::asked(QUESTION, false, Some(PATIENCE)).unwrap_or(false)
    });
    if LAST.set((file, starts)).is_err() || switch {
        return;
    }
    if starts != 0 {
        let costs = if light() { "a little speed" } else { "speed, on some cards much of it, in this start and not in the next ones" };
        tracing::info!(
            "PC renderer: the card stopped answering in one of the last {STARTS} starts and the player wants a record, so this start keeps one of what the card is \
             given, which costs {costs}: if it stops again, this log says at what (LARP_D3D12_DRED=0: never)"
        );
    } else if asked {
        tracing::info!("PC renderer: the card stopped answering in the start before this one, and the player was asked: no record is kept (LARP_D3D12_DRED=1: always)");
    }
}

/// For how many starts a record is wanted, this one among them (0: none is, or there is no file). `wants`: asks the player, if nobody has since the card stopped.
/// The file goes with a no; this start is taken off it only when the game begins ([`counts`]).
fn take(file: &Path, wants: impl FnOnce() -> bool) -> u32 {
    let Ok(text) = std::fs::read(file) else { return 0 };
    let text = String::from_utf8_lossy(&text);
    let number = |of: &str| text.strip_prefix(of).map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0));
    let starts = match (number(WANTED), number(COUNTED)) {
        (Some(n @ 1..), _) => return n.min(STARTS),
        (Some(0), _) | (None, Some(0..STARTS)) => 0,
        _ if wants() => STARTS,
        _ => 0,
    };
    left(file, starts);
    starts
}

/// So many starts are to keep a record from here on.
fn left(file: &Path, starts: u32) {
    if starts == 0 || std::fs::write(file, format!("{WANTED}{starts}. This file goes with the last of them.\r\n")).is_err() {
        // (Better none than one that never goes.)
        let _ = std::fs::remove_file(file);
    }
}

/// The game begins: this start was one of those. (One that ended before, by a window that was closed while shaders were compiled, is none: the first of them
/// alone keeps the whole record.)
pub(crate) fn counts() {
    if let Some((file, starts @ 1..)) = LAST.get() {
        left(file, starts - 1);
    }
}

/// The card stopped: the next start is to know.
pub(crate) fn stopped() {
    if let Some((file, _)) = LAST.get()
        && let Err(e) = std::fs::write(file, "The graphics card stopped answering. The next start asks whether to keep a record of its work.\r\n")
    {
        tracing::warn!("PC renderer: the next start will not know that the card stopped: {e}");
    }
}

/// What follows in the list is this.
pub(super) fn mark(open: &mut Open, name: String) {
    // (A text nobody reads, as the runtime wants one: two letters of 16 bits, the second its end.)
    const TEXT: [u16; 2] = [b'.' as u16, 0];
    // SAFETY: a list that is being recorded; the text is copied.
    unsafe { open.list.SetMarker(0, Some(TEXT.as_ptr().cast()), 4) };
    open.crumbs.push(name);
}

/// The list ends here: what comes behind the last marker is told from what is over by one more.
pub(super) fn ends(open: &mut Open) {
    if light() {
        mark(open, "the list's end".into());
    }
}

/// The list is about to run.
pub(super) fn sent(open: &mut Open) {
    if on() {
        lists().insert(open.list.as_raw() as usize, std::mem::take(&mut open.crumbs));
    }
}

/// Who can say what lies at one of the card's addresses.
type Where = Box<dyn Fn(u64) -> Option<String> + Send + Sync>;
static WHERE: OnceLock<Where> = OnceLock::new();

/// `says` is asked what lies at the address a card could not read.
pub(crate) fn ask(says: Where) {
    let _ = WHERE.set(says);
}

/// All that is known of a device that is gone, for the end of a message.
pub(crate) fn told(device: &ID3D12Device) -> String {
    let mut text = String::new();
    // SAFETY: a plain query.
    if let Err(why) = unsafe { device.GetDeviceRemovedReason() } {
        let _ = write!(text, "; the card's device is gone: {why}");
    }
    if watched() {
        text += &fault(device);
    }
    if on() {
        text += &lists_of(device);
    }
    text + &super::parts::most() + &super::pipelines::newest()
}

/// The address the card could not read, what is there now, and what was there and went lately.
fn fault(device: &ID3D12Device) -> String {
    let Ok(kept) = device.cast::<ID3D12DeviceRemovedExtendedData>() else { return "; the runtime keeps nothing".into() };
    // SAFETY: what the runtime kept is there as long as the device; the nodes are walked as they are linked, their names end with a nought.
    unsafe {
        let found = match kept.GetPageFaultAllocationOutput() {
            Ok(found) if found.PageFaultVA != 0 => found,
            Ok(_) => return "; no address it could not read".into(),
            Err(e) => return format!("; nothing of an address it could not read ({e})"),
        };
        let mut text = format!("; it could not read {:#x}", found.PageFaultVA);
        if let Some(what) = WHERE.get().and_then(|says| says(found.PageFaultVA)) {
            let _ = write!(text, ": {what}");
        }
        for (what, mut node) in [("there now", found.pHeadExistingAllocationNode), ("gone lately", found.pHeadRecentFreedAllocationNode)] {
            let mut all = Vec::new();
            while let Some(n) = node.as_ref()
                && all.len() < 12
            {
                let name = if n.ObjectNameW.is_null() { "without a name".into() } else { n.ObjectNameW.to_string().unwrap_or_default() };
                all.push(format!("{name} (kind {})", n.AllocationType.0));
                node = n.pNext;
            }
            let _ = write!(text, "; {what}: {}", if all.is_empty() { "nothing".into() } else { all.join(", ") });
        }
        text
    }
}

/// What the runtime kept of our lists the card did not finish.
fn lists_of(device: &ID3D12Device) -> String {
    let mut text = String::new();
    let Ok(kept) = device.cast::<ID3D12DeviceRemovedExtendedData>() else { return text };
    // SAFETY: what the runtime kept is there as long as the device; the nodes are walked as they are linked, each record has its count.
    unsafe {
        let Ok(crumbs) = kept.GetAutoBreadcrumbsOutput() else { return text };
        let lists = lists();
        let mut node = crumbs.pHeadAutoBreadcrumbNode;
        while let Some(n) = node.as_ref() {
            node = n.pNext;
            let done = n.pLastBreadcrumbValue.as_ref().map_or(0, |&d| d as usize);
            let Some(names) = n.pCommandList.as_ref().and_then(|l| lists.get(&(l.as_raw() as usize))) else { continue };
            if done == 0 || done >= n.BreadcrumbCount as usize || n.pCommandHistory.is_null() {
                continue;
            }
            let count = n.BreadcrumbCount as usize;
            let _ = write!(text, "; a list of the PC renderer stopped at command {done} of {count}: ");
            if count > RING {
                text += "they are more than the runtime keeps";
                continue;
            }
            text += &at(std::slice::from_raw_parts(n.pCommandHistory, count), names, done, light());
        }
    }
    text
}

/// The work between the barriers around command `done`, which may all have been under way: nothing there waits for another. (Of markers alone: what
/// stands behind the last one the card came to, and its neighbours.)
fn at(history: &[D3D12_AUTO_BREADCRUMB_OP], names: &[String], done: usize, light: bool) -> String {
    let barrier = |op: &D3D12_AUTO_BREADCRUMB_OP| *op == D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER || *op == D3D12_AUTO_BREADCRUMB_OP_BARRIER;
    let marker = |op: &&D3D12_AUTO_BREADCRUMB_OP| **op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
    if light {
        // (Among them can be events of the upscaler's and the list's own beginning.)
        let Some(here) = history[..done].iter().filter(marker).count().checked_sub(1) else { return "it was before the first marker".into() };
        let mut text = format!("it was behind the marker of \"{}\"; around it:", names.get(here).map_or("?", |n| n));
        for (i, name) in names.iter().enumerate().skip(here.saturating_sub(NAMES / 2)).take(NAMES) {
            let _ = write!(text, " [{i}{} {name}]", if i == here { " HERE" } else { "" });
        }
        return text;
    }
    let from = history[..done].iter().rposition(barrier).map_or(0, |b| b + 1);
    let to = history[done..].iter().position(barrier).map_or(history.len(), |b| (done + b).max(done + 1));
    // The marker in front of the first of them stands for it, wherever it is.
    let first = history[..from].iter().filter(marker).count().saturating_sub(1);
    let here = history[..=done].iter().filter(marker).count().saturating_sub(1);
    let last = history[..to].iter().filter(marker).count();
    let mut text = format!("commands {from} to {to} between barriers, it was at op {} of \"{}\"; there:", history[done].0, names.get(here).map_or("?", |n| n));
    for (i, name) in names.iter().enumerate().take(last).skip(first.max(here.saturating_sub(NAMES / 2))).take(NAMES) {
        let _ = write!(text, " [{i}{} {name}]", if i == here { " HERE" } else { "" });
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_start_keeps_everything_and_the_others_what_costs_little() {
        let light = Keeps { address: false, work: true, light: true, looks: false };
        let whole = Keeps { address: true, work: true, light: false, looks: false };
        assert_eq!((0..=STARTS).map(|n| wanted("", n)).collect::<Vec<_>>(), [Keeps::default(), light, light, light, light, whole]);
        assert_eq!([wanted("0", STARTS), wanted("off", 1)], [Keeps::default(); 2]);
        assert_eq!([wanted("faults", STARTS), wanted("light", 0)], [Keeps { address: true, ..Keeps::default() }, light]);
        assert_eq!([wanted(" 1 ", 0), wanted("1", 2)], [Keeps { looks: true, ..whole }; 2]);
    }

    #[test]
    fn a_player_is_asked_once_after_a_card_that_stopped() {
        let file = std::env::temp_dir().join(format!("hustler-card-stopped-{}.txt", std::process::id()));
        let never = || -> bool { panic!("asked without a cause") };
        assert_eq!(take(&file, never), 0);
        // Ours, and those of older versions, which had not asked.
        for text in [
            "The graphics card stopped answering. The next start asks whether to keep a record of its work.\r\n",
            "The graphics card stopped answering. The next start keeps a record.\r\n",
            "The graphics card stopped answering. Starts that keep a record of its work from here on: 5. This file goes with the last of them.\r\n",
            "",
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!((take(&file, || false), file.exists()), (0, false), "a no is one until the card stops again");
            std::fs::write(&file, text).unwrap();
            assert_eq!(take(&file, || true), STARTS);
            for starts in (1..=STARTS).rev() {
                // (Twice: the first of the two ended before the game began.)
                assert_eq!([take(&file, never), take(&file, never)], [starts; 2]);
                left(&file, starts - 1);
            }
            assert!(!file.exists(), "it goes with the last");
        }
        // Version 4 had counted some starts since, in which the card did not stop.
        std::fs::write(&file, format!("{COUNTED}3. This file goes with the last of them.\r\n")).unwrap();
        assert_eq!((take(&file, never), file.exists()), (0, false));
        // It stops again while a record is kept: asked again.
        left(&file, 3);
        assert_eq!(take(&file, never), 3);
        std::fs::write(&file, "The graphics card stopped answering.").unwrap();
        assert_eq!(take(&file, || true), STARTS);
        // What somebody wrote into it is no reason for more, nor to fall over.
        for (text, starts) in [(format!("{WANTED}900."), STARTS), (format!("{WANTED}many"), 0), (WANTED.into(), 0)] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(take(&file, never), starts);
        }
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn the_name_of_the_command_the_card_was_at_is_found() {
        const M: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
        const D: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_DISPATCH;
        const B: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_BARRIER;
        let names: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        let history = [M, D, B, M, D, M, D, D, B, M, D];
        // At the second dispatch of "c", which "b" may still run beside; the markers' own places count as what they stand for.
        for done in [6, 7] {
            let says = at(&history, &names, done, false);
            assert!(says.contains("commands 3 to 8") && says.contains("of \"c\"") && says.contains("[1 b] [2 HERE c]") && !says.contains(" d]"), "{says}");
        }
        assert!(at(&history, &names, 10, false).contains("[3 HERE d]"));
        // A barrier between a marker and its command: the name is still told.
        assert!(at(&[M, B, D, D], &names, 2, false).contains("[0 HERE a]"));
        // Of the markers alone: the card came to that of "c", and not to that of "d".
        let says = at(&[M; 4], &names, 3, true);
        assert!(says.contains("of \"c\"") && says.contains("[1 b] [2 HERE c] [3 d]"), "{says}");
        let events = [D3D12_AUTO_BREADCRUMB_OP_BEGIN_COMMAND_LIST, M, M, D3D12_AUTO_BREADCRUMB_OP_BEGINEVENT, D3D12_AUTO_BREADCRUMB_OP_ENDEVENT, M];
        assert!(at(&events, &names, 4, true).contains("[1 HERE b]"), "within the upscaler's work");
        assert_eq!(at(&events, &names, 1, true), "it was before the first marker");
    }
}
