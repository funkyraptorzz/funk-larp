//! No cinematic black bars on ultrawide outputs (`LARP_NO_LETTERBOX`), ported from
//! larp-frontier's `effects.rs`. The aim vignette and lens flare patches stay in
//! `larp_loader::vi_patch` (wired in `run.rs`); this file holds only the letterbox.
//!
//! DriveLab's patch site (MIT, `src/helpers/test_letterbox_code.py`), as weedude12's vodka
//! PR #340 applies it. At +0x1914942 (game_scarlett_master.exe 1.0.2.1, image offset) the title
//! scales the bars' height (`vmulps xmm0, xmm2, xmm0`); `vxorps xmm0, xmm2, xmm2` makes it 0.
//! The bars are drawn at 16:9, so on a 21:9 or 32:9 output they stop short of the sides:
//! `auto` (the default) removes them there only; `1`/`on` always, `0`/`off` never. The intro
//! title cards are a movie with the bars in it and keep them. The title's bytes are compared
//! first (the instruction and eight bytes either side): another build is left alone.

/// `vmulps xmm0, xmm2, xmm0`: the cinematic bars' height, and the bytes checked either side of it.
const LETTERBOX: (usize, &[u8]) = (0x191_4942, &[0xc5, 0xe8, 0x59, 0xc0]);
const LETTERBOX_BEFORE: (usize, &[u8]) = (0x191_4932, &[0xc5, 0xfb, 0x10, 0x15, 0x92, 0xcd, 0xfa, 0x07]);
const LETTERBOX_AFTER: (usize, &[u8]) = (0x191_4946, &[0xc5, 0xf8, 0x13, 0x05, 0x8a, 0xcd, 0xfa, 0x07]);

/// The image's bytes at `at`, if they are `bytes`.
fn matches(base: usize, size: usize, at: usize, bytes: &[u8]) -> bool {
    if at.checked_add(bytes.len()).is_none_or(|end| end > size) {
        return false;
    }
    // SAFETY: inside the mapped image (checked against its size).
    unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) == bytes }
}

/// Applies `LARP_NO_LETTERBOX` to the title image of `size` bytes at `base`. Call before the
/// title runs, after the settings are loaded (for `auto`'s output size).
pub fn install(base: usize, size: usize) {
    let mode = std::env::var("LARP_NO_LETTERBOX").ok();
    if no_letterbox(mode.as_deref(), larp_hle::settings::requested_resolution()) {
        tracing::info!("title patch: {}", letterbox(base, size));
    }
}

/// `LARP_NO_LETTERBOX`: `1`/`on` on, `0`/`off` off, else (`auto`, unset) on when the output
/// is wider than 16:9.
fn no_letterbox(mode: Option<&str>, output: Option<(u32, u32)>) -> bool {
    match mode.map(|m| m.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on") => true,
        Some("0" | "off") => false,
        _ => output.is_some_and(|(w, h)| h > 0 && f64::from(w) / f64::from(h) > 16.0 / 9.0 * 1.01),
    }
}

fn letterbox(base: usize, size: usize) -> String {
    if ![LETTERBOX, LETTERBOX_BEFORE, LETTERBOX_AFTER].iter().all(|&(at, bytes)| matches(base, size, at, bytes)) {
        return "LARP_NO_LETTERBOX left out: the title's bytes are not the ones expected (another build?)".into();
    }
    let at = base + LETTERBOX.0 + 2;
    // SAFETY: the last two bytes of a 4-byte VEX instruction of this image, compared above;
    // `vxorps xmm0, xmm2, xmm2` has the same length; no title code runs yet.
    match unsafe { larp_loader::patch(at, &[0x59, 0xc0], &[0x57, 0xc2]) } {
        Ok(()) => "no cinematic black bars (LARP_NO_LETTERBOX)".into(),
        Err(e) => format!("LARP_NO_LETTERBOX: title+{:#x} not patched: {e}", at - base),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_removes_the_bars_only_wider_than_16_9() {
        assert!(!no_letterbox(None, Some((1920, 1080))));
        assert!(!no_letterbox(Some("auto"), Some((3840, 2160))));
        assert!(!no_letterbox(None, None));
        assert!(!no_letterbox(None, Some((2560, 0))));
        assert!(no_letterbox(None, Some((2560, 1080))));
        assert!(no_letterbox(Some("auto"), Some((5120, 1440))));
        assert!(no_letterbox(Some(" 1 "), Some((1920, 1080))));
        assert!(no_letterbox(Some("ON"), None));
        assert!(!no_letterbox(Some("off"), Some((3440, 1440))));
        assert!(!no_letterbox(Some("0"), Some((3440, 1440))));
    }

    #[test]
    fn the_checked_bytes_sit_either_side_of_the_site() {
        assert_eq!(LETTERBOX_BEFORE.0 + 16, LETTERBOX.0);
        assert_eq!(LETTERBOX.0 + LETTERBOX.1.len(), LETTERBOX_AFTER.0);
        assert_eq!(&LETTERBOX.1[2..], &[0x59, 0xc0]);
    }

    #[test]
    fn other_bytes_are_left_alone() {
        let image = vec![0xccu8; LETTERBOX_AFTER.0 + 0x100];
        assert!(letterbox(image.as_ptr() as usize, image.len()).contains("left out"));
        assert!(letterbox(image.as_ptr() as usize, 16).contains("left out"));
    }
}
