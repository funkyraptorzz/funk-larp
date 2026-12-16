# HANDOFF: `feat/v162-hdr` (Agent D, HDR10 / RenoDX)

Glue for files this branch does not own. Everything here calls `pub` functions
that already exist in `larp-gpu` on this branch. Nothing in this branch was
built with cargo or run in the title; see "Verification" at the end.

## Part 1: live HDR controls and startup refresh (VODKA `1c0235c5`, `Cache: NONE`)

Already active without any glue (HDR10 on only; SDR words are unchanged):

- F9/F10/progress panels are written in PQ at the paper white on an HDR10
  output (they were display values shown as PQ) and are redrawn in the same
  frame when the paper white moves.
- `dlss/nr.rs` takes `scene_paper_white()`, which a live change never moves.

Needs the glue below: the F10 sliders and the startup refresh.

### 1.1 `crates/larp-game/src/settings.rs`

Add the target, and put it in the three `match`es over `Target`:

```rust
// enum Target
    /// Nits the title's interface planes and the layer's overlays are
    /// shown at on an HDR10 output (`larp_gpu::hdr::ask_paper_white`).
    HdrPaperWhite,
// the default-text match (beside `Target::ColorTint => Some("0.0")`)
            Target::HdrPaperWhite => Some("150"),
// the not-in-the-block match (beside `| Target::ColorTint`)
            | Target::HdrPaperWhite
```

Above `SETTINGS`:

```rust
// Keeps the INI text and the numeric step identical.
macro_rules! numbers {
    ($($n:literal),+ $(,)?) => { &[$(c(stringify!($n), $n as f64)),+] };
}
/// Nits for the title's HDR peak brightness.
const HDR_PEAKS: &[Choice] = numbers![
    400, 500, 600, 700, 800, 900, 1000, 1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000,
    2500, 3000, 4000,
];
/// The title's 0 to 100 HDR sliders, in steps of 5.
const HDR_LEVELS: &[Choice] = numbers![
    0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100,
];
/// Nits for the interface's white on an HDR10 output (BT.2408 puts it at 203).
const HDR_PAPER_WHITES: &[Choice] = numbers![80, 100, 120, 150, 180, 203, 250, 300, 400, 500];
```

In `SETTINGS`, after `resolution`:

```rust
    // Fields of the title's graphics part (offsets and effects measured
    // upstream on HDR10 captures); taken at its settings manager's apply.
    Setting {
        key: "hdr_peak_brightness",
        page: Page::Picture,
        label: "HDR peak brightness",
        about: "Brightest highlights in HDR, in nits. Set it to your display's peak brightness. The game's default is 1000.",
        target: field(0x484, Kind::U32),
        choices: HDR_PEAKS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_black_level",
        page: Page::Picture,
        label: "HDR black level",
        about: "How dark the shadows get in HDR. Lower gives deeper blacks. The game's default is 50.",
        target: field(0x488, Kind::U32),
        choices: HDR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_brightness",
        page: Page::Picture,
        label: "HDR brightness",
        about: "Overall brightness of the picture in HDR. Highlights stay under the peak brightness. The game's default is 50.",
        target: field(0x474, Kind::U32),
        choices: HDR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_paper_white",
        page: Page::Picture,
        label: "HDR HUD brightness",
        about: "Brightness of the HUD, the game's menus and the F9 and F10 overlays in HDR, in nits. The default is 150.",
        target: Target::HdrPaperWhite,
        choices: HDR_PAPER_WHITES,
        when: When::Now,
        env: Some("LARP_HDR_PAPER_WHITE"),
    },
```

The doc comment on `SETTINGS` says the HDR fields are left out; change it.

### 1.2 `crates/larp-hle/src/settings.rs`

```rust
// fn env(), in its match over the target
        Target::HdrPaperWhite => larp_gpu::hdr::parse_paper_white(&text).map(f64::from),
// fn ours()
        Target::HdrPaperWhite => larp_gpu::hdr::ask_paper_white(value.map(|v| v as f32)),
// fn get() and fn put(), in the lists of targets that are not in the block
            | Target::HdrPaperWhite
```

`ours_status` takes the option, so that the three title fields can answer:

```rust
fn ours_status(def: &Setting) -> String {
    if matches!(def.key, "hdr_peak_brightness" | "hdr_black_level" | "hdr_brightness" | "hdr_paper_white") {
        if !larp_gpu::hdr::hdr_active() {
            return "No effect while HDR10 is inactive.".into();
        }
        if def.key == "hdr_peak_brightness"
            && let Some([_, peak, _]) = larp_gpu::hdr::display_info()
        {
            return format!("HDR10 display peak used by the game is {peak:.0} nits.");
        }
    }
    match def.target {
        Target::HdrPaperWhite => larp_gpu::hdr::status(),
        // ... the rest as it is
```

Callers: `settings/menu.rs:1468` `super::ours_status(o.def.target)` becomes
`super::ours_status(o.def)`; `settings/look.rs:861`
`super::ours_status(opt.def.target)` becomes `super::ours_status(opt.def)`.

The startup refresh. The decisions and their tests are in
`larp_gpu::hdr::refresh`; only the reads and writes of the title's block are
here. Move the `unsafe { vtable ... set(manager, block) }` call of
`hand_over` into a function both use:

```rust
/// Gives the manager a settings block; its set copies the block and returns
/// the change bit.
///
/// # Safety
/// As [`asking`]; `m` describes this manager, and `block` is an aligned,
/// readable copy of its current block with our changes.
unsafe fn give(manager: usize, m: &SettingsManager, block: *const u8) -> bool {
    // SAFETY: the manager and its vtable slot, of the caller's build.
    unsafe {
        let vtable = *(manager as *const usize);
        let set: extern "system" fn(usize, usize) -> u8 =
            std::mem::transmute(*((vtable + m.set_slot) as *const usize));
        set(manager, block as usize) & 1 != 0
    }
}

/// Where the title's settings block holds its HDR black level.
const HDR_BLACK_LEVEL_AT: usize = 0x488;

/// The startup HDR refresh (`larp_gpu::hdr::refresh`).
///
/// # Safety
/// As [`asking`].
unsafe fn hdr_step(manager: usize) {
    use larp_gpu::hdr::refresh;
    if !refresh::look() {
        return;
    }
    // Not held over the set: the title may apply inside it ([`applying`]).
    let Some(m) = state().as_ref().and_then(|s| s.manager) else { return };
    // SAFETY: the manager's flag bytes (the caller; offsets of the table).
    let busy = unsafe {
        ((manager + m.pending_flag_at) as *const u8).read() != 0
            || ((manager + m.restart_flag_at) as *const u8).read() != 0
    };
    if busy {
        return;
    }
    let mut copy = vec![0u128; BLOCK_SIZE.div_ceil(16)];
    let block = copy.as_mut_ptr().cast::<u8>();
    // SAFETY: the manager's current block, BLOCK_SIZE bytes, as in `hand_over`.
    unsafe { std::ptr::copy_nonoverlapping((manager + m.current_at) as *const u8, block, BLOCK_SIZE) };
    // SAFETY: our copy.
    let level = unsafe { read(block, HDR_BLACK_LEVEL_AT, Kind::U32) } as u32;
    let Some(to) = refresh::next(level) else { return };
    // SAFETY: our copy; then the caller's manager.
    let changed = unsafe {
        write(block, HDR_BLACK_LEVEL_AT, Kind::U32, f64::from(to));
        give(manager, m, block)
    };
    if !changed {
        refresh::no_change();
    }
    println!(
        "settings       startup HDR refresh: black level {level} -> {to}{}",
        if changed { "" } else { " (no change)" }
    );
    drop(copy);
}
```

In `asking`, before `hand_over(manager)`:

```rust
    // SAFETY: the caller's.
    unsafe { hdr_step(manager) };
```

In `applying`, right after `was` is read, so the step is never kept as the
title's own default:

```rust
        let was = if o.def.key == "hdr_black_level" {
            f64::from(larp_gpu::hdr::refresh::title_level(was as u32))
        } else {
            was
        };
```

and after the loop over `s.opts` (a set option of ours has just been written,
which would undo the step):

```rust
    // SAFETY: the caller's block, writable; a field of the table.
    unsafe {
        let level = read(block, HDR_BLACK_LEVEL_AT, Kind::U32) as u32;
        if let Some(to) = larp_gpu::hdr::refresh::applying(level) {
            write(block, HDR_BLACK_LEVEL_AT, Kind::U32, f64::from(to));
        }
    }
```

### 1.3 `crates/larp-hle/src/settings/look.rs`

The four keys go on the page that lists `color_tint` (near line 88), or the
menu will not show them.

### 1.4 `crates/larp-gpu/src/queue.rs` (`present`, before `capture::frame_drew`)

Without this the startup refresh waits for ever, which is the same as off.

```rust
    let total_draws = crate::draw::drawn();
    crate::hdr::presented(total_draws);
    crate::capture::frame_drew(frame, total_draws);
```

The detector is in `hdr.rs` here, not in `draw.rs` as upstream, so `draw.rs`,
`capture.rs` and `lib.rs` need nothing for part 1.

### 1.5 `crates/larp-gpu/src/pipeline/manifest.rs`

`RUNTIME_ONLY` (and the key list of its test): none of these changes a pipeline.

```rust
    "LARP_HDR_PAPER_WHITE",
    "LARP_HDR_MAX_NITS",
    "LARP_HDR_REFRESH",
```

### 1.6 `scripts/launch-funk.ps1`

- Line 337 warns about `hdr_paper_white` in `settings.ini`; with 1.1 that key
  belongs there, so take it out of the pattern.
- `LARP_HDR_PAPER_WHITE` from `options.ini` wins over F10 and fixes the slider.

New switch: `LARP_HDR_REFRESH=0` only, an escape hatch that goes when the cause
of the missed first apply is known.

## Verification

Done: `hdr.rs` and `overlay::encode` were taken out with stand-ins for the
`windows` and `tracing` crates and their unit tests run with plain `rustc`.
Not done: a cargo build, the crate's own test run, and any run in the title or
on an HDR display.
