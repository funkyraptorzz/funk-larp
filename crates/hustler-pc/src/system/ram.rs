//! Whether the PC's memory runs slower than its modules are made for: XMP or EXPO is off in the firmware's setup then, and a game that waits for the
//! processor has fewer frames. Only the log says so. (After Fidelity's `advisor.rs`; `LARP_NO_ADVISOR=1`: nobody looks.)
use windows_sys::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

/// Says it, if it is so.
pub(crate) fn look() {
    if std::env::var("LARP_NO_ADVISOR").is_ok_and(|text| text.trim() == "1") {
        return;
    }
    if let Some([is, made_for]) = tables().and_then(|all| slowest(&all)) {
        tracing::warn!("the PC's memory runs at {is} MT/s, and its modules are made for {made_for}: XMP or EXPO seems to be off in the firmware's setup");
    }
}

/// The firmware's list of what is in the PC.
fn tables() -> Option<Vec<u8>> {
    /// What Windows puts before it.
    const HEAD: usize = 8;
    // SAFETY: without room it only says how much there is.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    let mut all = vec![0; Some(size).filter(|size| (16..=4 << 20).contains(size))? as usize];
    // SAFETY: room for so many bytes.
    let got = unsafe { GetSystemFirmwareTable(RSMB, 0, all.as_mut_ptr(), size) };
    (got <= size && got as usize > HEAD).then(|| all[HEAD..got as usize].to_vec())
}

/// Of the modules that run well below what they are made for the slowest: how fast it is and could be.
fn slowest(tables: &[u8]) -> Option<[u16; 2]> {
    const MODULE: u8 = 17;
    /// Where one has its size (nought: the slot is empty; the last number: nobody knows), what it is made for, and how fast it runs.
    const PLACES: [usize; 3] = [0x0C, 0x15, 0x20];
    let (mut rest, mut slowest) = (tables, None::<[u16; 2]>);
    while let Some(&[kind, long, ..]) = rest.first_chunk::<4>() {
        let Some((one, after)) = rest.split_at_checked(long.into()).filter(|(one, _)| one.len() >= 4) else { break };
        if kind == MODULE && one.len() >= PLACES[2] + 2 {
            let [size, made_for, is] = PLACES.map(|at| u16::from_le_bytes([one[at], one[at + 1]]));
            let below = !matches!(size, 0 | u16::MAX) && (2400..20_000).contains(&made_for) && is >= 1600 && is.saturating_add(200) < made_for;
            if below && slowest.is_none_or(|[slow, _]| is < slow) {
                slowest = Some([is, made_for]);
            }
        }
        // (Its texts follow, and end with two noughts.)
        let Some(end) = after.windows(2).position(|two| two == [0, 0]) else { break };
        rest = &after[end + 2..];
    }
    slowest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(size: u16, made_for: u16, is: u16, texts: &[u8]) -> Vec<u8> {
        let mut one = vec![0; 0x28];
        (one[0], one[1]) = (17, 0x28);
        for (at, value) in [(0x0C, size), (0x15, made_for), (0x20, is)] {
            one[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
        [one, texts.to_vec(), vec![0; if texts.is_empty() { 2 } else { 1 }]].concat()
    }

    #[test]
    fn the_slowest_module_below_its_speed_is_named() {
        let mut all = [&[0, 8, 0, 0, 0, 0, 0, 0][..], b"BIOS\0\0", &module(16384, 3200, 3200, b"DIMM_A1\0")].concat();
        assert_eq!(slowest(&all), None);
        all.extend(module(16384, 3600, 2666, b"DIMM_A2\0"));
        all.extend(module(16384, 3200, 2133, b"DIMM_B2\0"));
        assert_eq!(slowest(&all), Some([2133, 3200]));
        // Empty slots, sizes and speeds nobody knows.
        for (size, is) in [(0, 2133), (u16::MAX, 2133), (16384, u16::MAX), (16384, 0)] {
            assert_eq!(slowest(&module(size, 3200, is, &[])), None, "{size} {is}");
        }
    }

    #[test]
    fn a_list_that_ends_too_early_is_read_as_far_as_it_goes() {
        assert_eq!([&[][..], &[17, 2, 0, 0], &[17, 0x28, 0, 0, 0, 0]].map(slowest), [None; 3]);
        let all = module(16384, 3200, 2133, &[]);
        assert_eq!(slowest(&all[..all.len() - 1]), Some([2133, 3200]));
        // (What this PC has, whatever it is, is read without harm.)
        tables().and_then(|all| slowest(&all));
    }
}
