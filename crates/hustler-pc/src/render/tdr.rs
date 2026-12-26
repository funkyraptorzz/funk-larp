//! What Windows does with a card that no longer answers: a setting of the PC's, which decides whether anybody hears of it.
//!
//! As a rule it waits two seconds and starts the card anew; the game ends then, and the log says at what (`crash.rs`). Some have switched that off, often against
//! slow frames that were taken for the end. Then the whole PC stands still, or stops with a blue screen, and no log says why. So this one does, from the start on.
//! (After Fidelity's `tdr.rs`, GPL-3.0-or-later: LarpCity's #1054.)
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::core::{PCWSTR, w};

/// None: as Windows has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Settings {
    /// 0: nothing; 1: a blue screen; 3: the card is started anew, as it is when nothing is set.
    level: Option<u32>,
    /// Seconds before that, for the card and for a call of its driver's.
    delay: Option<u32>,
    of_driver: Option<u32>,
}

impl Settings {
    fn read() -> Settings {
        Settings { level: number(w!("TdrLevel")), delay: number(w!("TdrDelay")), of_driver: number(w!("TdrDdiDelay")) }
    }

    /// What happens that is worse than the game's end.
    fn warning(self) -> Option<&'static str> {
        match self.level {
            Some(0) => Some("a card that hangs freezes the whole PC"),
            Some(1) => Some("a card that hangs stops the PC with a blue screen"),
            _ => None,
        }
    }
}

fn number(name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: constant names; room of our own for the number, whose size is said.
    let answer = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SYSTEM\\CurrentControlSet\\Control\\GraphicsDrivers"),
            name,
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (answer == ERROR_SUCCESS).then_some(value)
}

/// Has it in the log.
pub(super) fn say() {
    let set = Settings::read();
    let shown = |v: Option<u32>| v.map_or_else(|| "as usual".to_owned(), |v| v.to_string());
    tracing::info!("PC renderer: when the card does not answer: TdrLevel {}, TdrDelay {}, TdrDdiDelay {}", shown(set.level), shown(set.delay), shown(set.of_driver));
    if let Some(what) = set.warning() {
        tracing::warn!("PC renderer: {what}, for TdrLevel is {}: delete it from Windows' settings (or set it to 3). TdrDelay is what gives slow frames more time", shown(set.level));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_warns_where_nobody_would_hear_of_it() {
        let with = |level| Settings { level, delay: Some(60), of_driver: Some(60) }.warning();
        assert!(with(Some(0)).unwrap().contains("freezes") && with(Some(1)).unwrap().contains("blue screen"));
        assert_eq!([None, Some(2), Some(3)].map(with), [None; 3]);
        assert_eq!(number(w!("HustlerTestNoSuchValue")), None);
    }
}
