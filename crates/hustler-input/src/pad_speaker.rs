//! The speaker in the pad (`LARP_DS_SPEAKER`, on by default; `0`: off): the phone, the police radio and whatever else the PS5 plays on
//! it, on a DualSense while its haptics play ([`crate::haptics`] plays both, on one endpoint; over Bluetooth [`crate::bt_haptics`]).
//! With headphones as Windows' output ([`crate::output`]) all of it stays in them.
//!
//! From Fidelity, whose own it is after larp-frontier (cuddlyblanket/larp-frontier `main`, RC12: 4f842f9c57, 7fef5b8d21, 53c5fa0336),
//! larpcity/larp#3116 (a-elkaim), larpcity/larp#3351 (Fama Roman) and Chris346logo/dualsense-ps5-parity (GPL-3.0-or-later).
//!
//! What the pad's speaker is to play carries effect route 6. The PS5's program has a mix group for it, `Pad`, made right after
//! `PadHaptics`; its route switch sends 6 to `Pad` and 7 to `PadHaptics`. The Xbox's program makes no `Pad`, its switch
//! (`0x144de7250`) has group 0, the main mix, for route 6, and before the switch is asked the voice path (`0x144de6730`) makes a 2 of the 6,
//! because the manager says that there is no speaker in the pad. So the phone plays where everything else does.
//!
//! Here the title makes the group after all, by its own maker and where the PS5 does ([`after_pad_haptics`]). While the pad plays, route 6
//! stays a 6 ([`ROUTE_SIX`]), takes the voice path's ordinary send, and the switch gives that group for it ([`speaker_route`]). While it
//! does not (no such pad, the haptics or this off), all is as the Xbox has it.
//!
//! The police radio: on the PS5 its emitter makes the sound with route 6 when there is a speaker in the pad, on the Xbox with the usual
//! one, which nobody hears. Ours does as the PS5's ([`radio_stub`]), and when the speaker starts or stops, a radio that is talking begins
//! anew on its other route ([`radio_update`]). While the player has headphones on, the radio keeps the 6 and the voice path makes its 2 of
//! it: so it is heard in them, with the phone.

use std::sync::{LazyLock, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use crate::haptics::{self, GROUP_COUNT, GROUP_SIZE, GROUPS};

/// In the manager of the mix groups: how many groups there is room for (u32, 132 of them).
const GROUP_CAPACITY: usize = 0x10;
/// In it too: the groups the mixer runs though they have no output (pointers), and their count (i32), which `register_group` appends to.
const REGISTERED: usize = 0x1240;
const REGISTERED_COUNT: usize = 0x12d0;
const REGISTERED_MAX: i32 = ((REGISTERED_COUNT - REGISTERED) / 8) as i32;

/// `PadHaptics`'s maker ends in a jump to `register_group(manager, group)`, here.
const PAD_HAPTICS_TAIL: usize = 0x5cb_302b;
const PAD_HAPTICS_TAIL_BYTES: [u8; 5] = [0xe9, 0x70, 0x8a, 0xc4, 0xff];
/// `register_group(manager, group)`.
const REGISTER_GROUP: usize = 0x58f_baa0;
const REGISTER_GROUP_ENTRY: [u8; 7] = [0x48, 0x63, 0x81, 0xd0, 0x12, 0x00, 0x00];
/// `create_group(manager, name, channels, u8 1, u8 0, i32 -1) -> group`.
const CREATE_GROUP: usize = 0x180_e380;
const CREATE_GROUP_ENTRY: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38];

/// The route switch's table (i32 distances from the table itself, for routes 2 to 14), and the two entries that are compared: route 6's, the
/// switch's end with group 0, and route 7's, `PadHaptics`.
const ROUTE_TABLE: usize = 0x674_f470;
const ROUTE_FIRST: usize = 2;
const ROUTE_SPEAKER: usize = 6;
const ROUTE_HAPTICS: usize = 7;
const ROUTE_NONE_TARGET: usize = 0x4de_7317;
const ROUTE_HAPTICS_TARGET: usize = 0x4de_7344;

/// Before the lookup, where the voice path makes a 2 of route 6: `mov edi, 2`, and the jump back to the lookup, which stays.
const ROUTE_REWRITE: usize = 0x4de_69cf;
const ROUTE_REWRITE_BYTES: [u8; 10] = [0xbf, 0x02, 0x00, 0x00, 0x00, 0xe9, 0xdf, 0xfd, 0xff, 0xff];
/// After the lookup, the voice path has a branch of its own for route 6 (`cmp ebp, 6; je 0x144de6fbc`) that sends nothing unless the voice has
/// a flag (`+0x5cc` & 0x10), where the PS5's sends it like any other route. A 6 only comes this far while the pad plays, so the `je` goes.
const ROUTE_SIX_BRANCH: usize = 0x4de_6bc0;
const ROUTE_SIX_BRANCH_BYTES: [u8; 6] = [0x0f, 0x84, 0xf6, 0x03, 0x00, 0x00];
const NOTHING: [u8; 6] = [0x66, 0x0f, 0x1f, 0x44, 0x00, 0x00];

/// Where the police radio's emitter puts its sound's mix group (`ScannerFE`) in the parameters it starts it with: `mov word [r12+0x382], ax`.
/// (Its sound in the world, `ScannerPos`, stays in the world, as on the PS5.)
const RADIO_GROUP_STORE: usize = 0xb9_a3bd;
const RADIO_GROUP_STORE_BYTES: [u8; 9] = [0x66, 0x41, 0x89, 0x84, 0x24, 0x82, 0x03, 0x00, 0x00];
/// `mov byte [r12+0x394], 6`: the route in the same parameters.
const RADIO_ROUTE_STORE: [u8; 9] = [0x41, 0xc6, 0x84, 0x24, 0x94, 0x03, 0x00, 0x00, 0x06];
/// The emitter's update, `fn(emitter, _, owner_is_player: u32, _: u32)`, and what stops its sound there (as at `0xb9a142`): the sound of the
/// handle at `emitter+0x18`, and `stop(sound, 1, 0x7585d45d)`. The update then makes the sound again.
const RADIO_UPDATE: usize = 0xb9_9f80;
const RADIO_UPDATE_ENTRY: [u8; 19] =
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x08, 0x04, 0x00, 0x00];
const RADIO_SOUND: usize = 0x18;
const SOUND_OF_HANDLE: usize = 0x4da_31b0;
const SOUND_OF_HANDLE_ENTRY: [u8; 5] = [0x44, 0x0f, 0xb6, 0x41, 0x06];
const SOUND_STOP: usize = 0x95_19a0;
const SOUND_STOP_ENTRY: [u8; 6] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const SOUND_STOP_HASH: u32 = 0x7585_d45d;

/// How many emitters are remembered ([`RADIO_SEEN`]).
const EMITTERS: usize = 64;

/// The `Pad` group's channels: 8, all that a send can name. The voice path's ordinary send places a sound by the layout of Windows' output, and
/// a sound without a place, such as the phone's, sits in the centre: with 5.1 or 7.1 that is a channel which a group of two does not have, and
/// the speaker stayed silent (larp-frontier's issue 21). [`haptics`] folds what arrives down to two.
const CHANNELS: u32 = 8;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
/// All of it is in its place.
static PLACED: AtomicBool = AtomicBool::new(false);
/// The player's choice: 0 off, 1 on; anything else: none, the environment's word counts.
static CHOSEN: AtomicU8 = AtomicU8::new(NOT_CHOSEN);
const NOT_CHOSEN: u8 = 0xff;

/// Windows plays on headphones ([`crate::output`]): the player hears the phone in them, not on the pad.
static HEADPHONES: AtomicBool = AtomicBool::new(false);

/// The group the title made (0: none yet), its number, and the manager it belongs to.
static GROUP: AtomicUsize = AtomicUsize::new(0);
static ID: AtomicU32 = AtomicU32::new(0);
static MANAGER: AtomicUsize = AtomicUsize::new(0);

/// What the voice path makes of route 6 (its code reads this): a 6 while the pad plays, else a 2 as before.
static ROUTE_SIX: AtomicU32 = AtomicU32::new(2);
/// Whether the police radio's sound gets route 6 (its code reads this): 1 or 0.
static RADIO: AtomicU32 = AtomicU32::new(0);
/// One more whenever either changed; each emitter begins its sound anew once for each ([`RADIO_SEEN`]: the emitter, and the last it saw).
static RADIO_CHANGES: AtomicU32 = AtomicU32::new(0);
static RADIO_SEEN: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
static RADIO_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Whether the player wants the pad's speaker to play.
fn wanted() -> bool {
    static FROM_ENVIRONMENT: LazyLock<bool> = LazyLock::new(|| !haptics::says_off("LARP_DS_SPEAKER"));
    match CHOSEN.load(Ordering::Acquire) {
        NOT_CHOSEN => *FROM_ENVIRONMENT,
        on => on != 0,
    }
}

/// The player's choice; `None`: none, and the environment's word counts. Off: the phone plays where the other sounds do from its next sound
/// on, and the police radio, which has no other place, is silent.
pub(super) fn choose(on: Option<bool>) {
    CHOSEN.store(on.map_or(NOT_CHOSEN, u8::from), Ordering::Release);
    refresh();
}

/// Whether the pad's speaker could play now: there is a pad that plays, and the player wants it to.
fn ready() -> bool {
    haptics::streams() && GROUP.load(Ordering::Acquire) != 0 && wanted()
}

/// Whether the pad's speaker plays now.
pub(super) fn live() -> bool {
    ready() && !HEADPHONES.load(Ordering::Acquire)
}

/// Windows plays on headphones, or no more.
pub(super) fn headphones(on: bool) {
    HEADPHONES.store(on, Ordering::Release);
    refresh();
}

/// Whether `group` is the pad's speaker's. (Before the first there is none, and no group is at 0.)
pub(super) fn is_its_group(group: usize) -> bool {
    group == GROUP.load(Ordering::Acquire)
}

/// Tells the title's code whether the speaker plays. For whenever that may have changed.
pub(super) fn refresh() {
    static ONE: Mutex<()> = Mutex::new(());
    // (One after the other: the last one here has seen what is so now.)
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (ready, live) = (ready(), live());
    let told = (if live { ROUTE_SPEAKER as u32 } else { 2 }, u32::from(ready));
    if (ROUTE_SIX.swap(told.0, Ordering::AcqRel), RADIO.swap(told.1, Ordering::AcqRel)) != told {
        RADIO_CHANGES.fetch_add(1, Ordering::AcqRel);
        tracing::debug!(ready, live, "haptics: the pad's speaker");
    }
}

/// `register_group`, and then the group for the pad's speaker, as the PS5 does it.
///
/// # Safety
/// Called by the title as it begins its sound, in the place of `register_group`.
unsafe extern "system" fn after_pad_haptics(manager: usize, group: usize) -> usize {
    let base = IMAGE.load(Ordering::Acquire);
    // SAFETY: the title's function with the arguments it was going to get; then its manager, as it begins its sound.
    unsafe {
        let result = std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize) -> usize>(base + REGISTER_GROUP)(manager, group);
        make_group(base, manager);
        result
    }
}

/// Lets the title make the group, once for each manager, if the manager has room for one more.
///
/// # Safety
/// `manager` is the title's, and the title is beginning its sound on this thread.
unsafe fn make_group(base: usize, manager: usize) {
    if manager == 0 || !PLACED.load(Ordering::Acquire) || MANAGER.swap(manager, Ordering::AcqRel) == manager {
        return;
    }
    // SAFETY: fields of the title's manager, and two functions of the title's, called as it does for `PadHaptics`.
    unsafe {
        let capacity = std::ptr::read_volatile((manager + GROUP_CAPACITY) as *const u32);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let registered = std::ptr::read_volatile((manager + REGISTERED_COUNT) as *const i32);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        if count >= capacity || groups == 0 || !(0..REGISTERED_MAX).contains(&registered) {
            tracing::warn!(count, capacity, registered, "haptics: no room for the pad's speaker; its sounds stay where the others are");
            return;
        }
        let create: unsafe extern "system" fn(usize, *const u8, u32, u8, u8, i32) -> usize = std::mem::transmute(base + CREATE_GROUP);
        let group = create(manager, c"Pad".as_ptr().cast(), CHANNELS, 1, 0, -1);
        if group < groups || !(group - groups).is_multiple_of(GROUP_SIZE) {
            tracing::warn!("haptics: the title made no group for the pad's speaker");
            return;
        }
        let register: unsafe extern "system" fn(usize, usize) -> usize = std::mem::transmute(base + REGISTER_GROUP);
        register(manager, group);
        let id = ((group - groups) / GROUP_SIZE) as u32;
        ID.store(id, Ordering::Relaxed);
        GROUP.store(group, Ordering::Release);
        tracing::info!(id, "haptics: the title has a mix group for the pad's speaker");
    }
    refresh();
}

/// Route 6 of the title's switch, in the place of its end with 0. Reached by the switch's jump, with its caller's return address on the stack.
extern "system" fn speaker_route(_engine: usize, _route: u32, _flag: u32) -> i32 {
    if live() { ID.load(Ordering::Relaxed) as i32 } else { 0 }
}

/// Whether `emitter` has not yet begun its sound anew for the `changes`-th change; from now on it has.
fn begins_anew(seen: &mut Vec<(usize, u32)>, emitter: usize, changes: u32) -> bool {
    if changes == 0 {
        return false;
    }
    if let Some((_, saw)) = seen.iter_mut().find(|(known, _)| *known == emitter) {
        return std::mem::replace(saw, changes) != changes;
    }
    if seen.len() >= EMITTERS {
        seen.remove(0);
    }
    seen.push((emitter, changes));
    true
}

/// The update of a police radio's emitter: stops its sound first if the speaker started or stopped since; then the title's makes it again.
extern "system" fn radio_update(emitter: usize, a: usize, b: usize, c: usize) -> usize {
    let changes = RADIO_CHANGES.load(Ordering::Acquire);
    if emitter != 0 && begins_anew(&mut RADIO_SEEN.lock().unwrap_or_else(|e| e.into_inner()), emitter, changes) {
        let base = IMAGE.load(Ordering::Acquire);
        // SAFETY: two functions of the title's, called as this update itself calls them, on its thread.
        unsafe {
            let sound_of: extern "system" fn(usize) -> usize = std::mem::transmute(base + SOUND_OF_HANDLE);
            let stop: extern "system" fn(usize, u8, u32) = std::mem::transmute(base + SOUND_STOP);
            let sound = sound_of(emitter + RADIO_SOUND);
            if sound != 0 {
                stop(sound, 1, SOUND_STOP_HASH);
            }
        }
    }
    // SAFETY: the title's own update, by its displaced beginning.
    let original: extern "system" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(RADIO_ORIGINAL.load(Ordering::Acquire)) };
    original(emitter, a, b, c)
}

/// In the place of `mov edi, 2`: `mov edi, [route]`.
fn route_stub(route: &'static AtomicU32) -> [u8; 13] {
    let mut code = [0x48, 0xbf, 0, 0, 0, 0, 0, 0, 0, 0, 0x8b, 0x3f, 0xc3]; // mov rdi, imm64; mov edi, [rdi]; ret
    code[2..10].copy_from_slice(&(route.as_ptr() as u64).to_le_bytes());
    code
}

/// In the place of the store of the radio's mix group: the same store, and that of route 6 if `on` is 1.
fn radio_stub(on: &'static AtomicU32) -> [u8; 39] {
    let mut code = [0; 39];
    code[..9].copy_from_slice(&RADIO_GROUP_STORE_BYTES);
    code[9..12].copy_from_slice(&[0x50, 0x48, 0xb8]); // push rax; mov rax, imm64
    code[12..20].copy_from_slice(&(on.as_ptr() as u64).to_le_bytes());
    code[20..26].copy_from_slice(&[0xf7, 0x00, 1, 0, 0, 0]); // test dword [rax], 1
    code[26..29].copy_from_slice(&[0x58, 0x74, RADIO_ROUTE_STORE.len() as u8]); // pop rax; je over the next
    code[29..38].copy_from_slice(&RADIO_ROUTE_STORE);
    code[38] = 0xc3; // ret
    code
}

/// Where the table's entry for `route` is.
const fn entry(route: usize) -> usize {
    ROUTE_TABLE + (route - ROUTE_FIRST) * 4
}

/// What the table's entry says for a target at `rva`.
const fn distance(rva: usize) -> [u8; 4] {
    (rva as i64 as i32 - ROUTE_TABLE as i32).to_le_bytes()
}

/// Puts all of it in its place, unless anything there is not as expected: then nothing is changed, and an error says what it was.
///
/// # Safety
/// `base` is where the title's image is mapped, and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    let expected: [(usize, &[u8], &str); 11] = [
        (PAD_HAPTICS_TAIL, &PAD_HAPTICS_TAIL_BYTES, "the end of the haptics' group's maker"),
        (REGISTER_GROUP, &REGISTER_GROUP_ENTRY, "the list of groups"),
        (CREATE_GROUP, &CREATE_GROUP_ENTRY, "the maker of groups"),
        (entry(ROUTE_SPEAKER), &distance(ROUTE_NONE_TARGET), "the speaker's route"),
        (entry(ROUTE_HAPTICS), &distance(ROUTE_HAPTICS_TARGET), "the haptics' route"),
        (ROUTE_REWRITE, &ROUTE_REWRITE_BYTES, "the change of the speaker's route"),
        (ROUTE_SIX_BRANCH, &ROUTE_SIX_BRANCH_BYTES, "the speaker's way through the voices"),
        (RADIO_GROUP_STORE, &RADIO_GROUP_STORE_BYTES, "the police radio's sound"),
        (RADIO_UPDATE, &RADIO_UPDATE_ENTRY, "the police radio"),
        (SOUND_OF_HANDLE, &SOUND_OF_HANDLE_ENTRY, "the sound of a handle"),
        (SOUND_STOP, &SOUND_STOP_ENTRY, "a sound's stop"),
    ];
    for (rva, bytes, what) in expected {
        // SAFETY: mapped code or data of this build.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) } != bytes {
            return Err(format!("{what} (+{rva:x}) is not as expected"));
        }
    }
    IMAGE.store(base, Ordering::Release);
    let after: unsafe extern "system" fn(usize, usize) -> usize = after_pad_haptics;
    let route: extern "system" fn(usize, u32, u32) -> i32 = speaker_route;
    let update: extern "system" fn(usize, usize, usize, usize) -> usize = radio_update;
    let table = base + ROUTE_TABLE;
    // SAFETY: each place compared above, whole instructions or a table's entry; the hooks have the signatures of what they stand for, the two stubs
    // leave every register but the one that the code they stand for wrote (and flags, which nobody reads there).
    let placed = unsafe {
        larp_loader::near_hook(table, route as usize).and_then(|ours| {
            let ours = i32::try_from(ours as i64 - table as i64).map_err(|_| larp_loader::DetourError::Reach(ours))?;
            larp_loader::replace(base + PAD_HAPTICS_TAIL, &PAD_HAPTICS_TAIL_BYTES, after as usize)?;
            larp_loader::patch(base + entry(ROUTE_SPEAKER), &distance(ROUTE_NONE_TARGET), &ours.to_le_bytes())?;
            larp_loader::patch(base + ROUTE_SIX_BRANCH, &ROUTE_SIX_BRANCH_BYTES, &NOTHING)?;
            larp_loader::call_stub(base + ROUTE_REWRITE, &ROUTE_REWRITE_BYTES[..5], &route_stub(&ROUTE_SIX))?;
            larp_loader::call_stub(base + RADIO_GROUP_STORE, &RADIO_GROUP_STORE_BYTES, &radio_stub(&RADIO))?;
            larp_loader::detour(base + RADIO_UPDATE, &RADIO_UPDATE_ENTRY, &[], update as usize, &RADIO_ORIGINAL)
        })
    };
    // (Should one of them have failed, the title makes no group, and those that are in their places do what stood there before.)
    placed.map_err(|error| error.to_string())?;
    PLACED.store(true, Ordering::Release);
    Ok(())
}

/// For a test in a process of its own: the title has made the group.
#[cfg(test)]
pub(super) fn show_group() {
    GROUP.store(0x1000, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    use super::*;

    /// What the title's code and its switch are told: the voice path's route, the switch's group, the radio's.
    fn told() -> (u32, i32, u32) {
        (ROUTE_SIX.load(Ordering::Relaxed), speaker_route(0, 6, 0), RADIO.load(Ordering::Relaxed))
    }

    fn changes() -> u32 {
        RADIO_CHANGES.load(Ordering::Relaxed)
    }

    #[test]
    fn the_places_are_the_build_s() {
        // Route 6's entry is the fifth (the table starts at route 2), route 7's the sixth; the list of groups holds 18.
        assert_eq!([entry(ROUTE_SPEAKER), entry(ROUTE_HAPTICS)], [0x674_f480, 0x674_f484]);
        assert_eq!(distance(ROUTE_NONE_TARGET), 0xfe69_7ea7_u32.to_le_bytes());
        assert_eq!(distance(ROUTE_HAPTICS_TARGET), 0xfe69_7ed4_u32.to_le_bytes());
        assert_eq!(REGISTERED_MAX, 18);
        let lands = |at: usize, code: &[u8]| {
            let far = i32::from_le_bytes(code[code.len() - 4..].try_into().unwrap());
            (at + code.len()).wrapping_add_signed(far as isize)
        };
        assert_eq!(lands(PAD_HAPTICS_TAIL, &PAD_HAPTICS_TAIL_BYTES), REGISTER_GROUP);
        // After the change of the route, on to the lookup; and the branch that goes.
        assert_eq!(lands(ROUTE_REWRITE, &ROUTE_REWRITE_BYTES), 0x4de_67b8);
        assert_eq!(lands(ROUTE_SIX_BRANCH, &ROUTE_SIX_BRANCH_BYTES), 0x4de_6fbc);
    }

    /// Code of a test's own: `code`, with the bytes at `at` replaced by a call to `stub`.
    fn code(code: &[u8], at: usize, old: &[u8], stub: &[u8]) -> usize {
        // SAFETY: a page of our own, and code that nothing runs yet.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(page, 0);
            (page as *mut u8).copy_from_nonoverlapping(code.as_ptr(), code.len());
            larp_loader::call_stub(page + at, old, stub).unwrap();
            page
        }
    }

    #[test]
    fn the_voice_path_gets_the_route_of_the_moment() {
        static ROUTE: AtomicU32 = AtomicU32::new(2);
        // push rdi; mov edi, 2; mov eax, edi; pop rdi; ret
        let at = code(&[0x57, 0xbf, 2, 0, 0, 0, 0x89, 0xf8, 0x5f, 0xc3], 1, &ROUTE_REWRITE_BYTES[..5], &route_stub(&ROUTE));
        // SAFETY: the code above.
        let route: extern "system" fn() -> u32 = unsafe { std::mem::transmute(at) };
        assert_eq!(route(), 2);
        ROUTE.store(6, Ordering::Relaxed);
        assert_eq!(route(), 6);
    }

    #[test]
    fn the_radios_sound_gets_its_group_and_only_now_and_then_the_route() {
        static ON: AtomicU32 = AtomicU32::new(0);
        // push r12; mov r12, rcx; mov eax, edx; <the store>; pop r12; ret
        let mut bytes = vec![0x41, 0x54, 0x49, 0x89, 0xcc, 0x89, 0xd0];
        let at = bytes.len();
        bytes.extend(RADIO_GROUP_STORE_BYTES);
        bytes.extend([0x41, 0x5c, 0xc3]);
        let at = code(&bytes, at, &RADIO_GROUP_STORE_BYTES, &radio_stub(&ON));
        // SAFETY: the code above.
        let start: extern "system" fn(*mut u8, u32) -> u64 = unsafe { std::mem::transmute(at) };
        for (on, route) in [(0, 0xee), (1, 6), (0, 0xee)] {
            ON.store(on, Ordering::Relaxed);
            let mut parameters = [0xee_u8; 0x400];
            assert_eq!(start(parameters.as_mut_ptr(), 0x1_2345), 0x1_2345, "the register keeps its value");
            let mut wanted = [0xee_u8; 0x400];
            wanted[0x382..0x384].copy_from_slice(&[0x45, 0x23]);
            wanted[0x394] = route;
            assert!(parameters == wanted);
        }
    }

    #[test]
    fn pulling_the_pad_out_sends_its_sounds_back_and_plugging_it_in_brings_them() {
        let _one = haptics::one_at_a_time();
        choose(Some(true));
        haptics::show_player(true);
        assert_eq!((told(), live()), ((2, 0, 0), false), "no group yet");
        GROUP.store(0x1000, Ordering::Release);
        ID.store(23, Ordering::Relaxed);
        for _ in 0..2 {
            let before = changes();
            haptics::show_player(true);
            assert_eq!((told(), live()), ((6, 23, 1), true));
            haptics::show_player(false);
            assert_eq!((told(), live()), ((2, 0, 0), false));
            assert_eq!(changes(), before + 2, "a radio that talks stops, and comes back");
        }
        // The row on the panel, while the pad goes on playing the haptics.
        haptics::show_player(true);
        let before = changes();
        choose(Some(false));
        assert_eq!((told(), haptics::plays()), ((2, 0, 0), true));
        choose(Some(false));
        choose(Some(true));
        assert_eq!((told(), changes()), ((6, 23, 1), before + 2));
        // With headphones on, the phone and the radio are where the other sounds are.
        headphones(true);
        assert_eq!((told(), live(), changes()), ((2, 0, 1), false, before + 3));
        headphones(true);
        assert_eq!(changes(), before + 3);
        headphones(false);
        assert_eq!((told(), live(), changes()), ((6, 23, 1), true, before + 4));
        haptics::show_player(false);
        // A pad on Bluetooth, while it has the stream.
        haptics::show_bluetooth(Some(5));
        assert_eq!((told(), haptics::plays()), ((6, 23, 1), false));
        haptics::show_bluetooth(None);
        assert_eq!(told(), (2, 0, 0));
        GROUP.store(0, Ordering::Release);
        choose(None);
        assert_eq!(told(), (2, 0, 0));
    }

    #[test]
    fn each_emitter_begins_anew_once_for_a_change() {
        let mut seen = Vec::new();
        assert!(!begins_anew(&mut seen, 0x10, 0), "nothing changed yet");
        assert!(begins_anew(&mut seen, 0x10, 1));
        assert!(!begins_anew(&mut seen, 0x10, 1));
        assert!(begins_anew(&mut seen, 0x20, 1));
        assert!(begins_anew(&mut seen, 0x10, 2));
        assert!(!begins_anew(&mut seen, 0x10, 2));
        for emitter in 0..100 {
            begins_anew(&mut seen, 0x1000 + emitter, 2);
        }
        assert_eq!(seen.len(), EMITTERS);
    }

    /// A program that is not as expected is left as it is.
    #[test]
    fn another_program_is_not_changed() {
        let size = CREATE_GROUP.max(ROUTE_TABLE) + 0x1000;
        // SAFETY: room of our own, all zero.
        let base = unsafe { VirtualAlloc(std::ptr::null(), size, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(base, 0);
        // SAFETY: that room, of which nothing runs.
        let refused = unsafe { install(base) }.unwrap_err();
        assert!(refused.contains("not as expected"), "{refused}");
        assert!(!PLACED.load(Ordering::Acquire));
        // SAFETY: that room.
        assert!(unsafe { std::slice::from_raw_parts((base + ROUTE_TABLE) as *const u8, 64) }.iter().all(|&byte| byte == 0));
    }
}
