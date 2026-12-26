//! Whether the card, its driver and Windows have what a part of the library's wants, and what a player can do if they have not.
//!
//! After Fidelity's `slfg.rs` and `skodar.rs` (GPL-3.0-or-later).
use std::ffi::CStr;

use windows::Win32::Foundation::LUID;

use super::abi;

/// The library's two questions for it.
#[derive(Clone, Copy)]
pub(super) struct Needs {
    supported: abi::SlIsFeatureSupported,
    wants: abi::SlGetFeatureRequirements,
}

/// What each part is called.
const PARTS: [(u32, &str); 3] = [(abi::FEATURE_DLSS_G, "frame generation"), (abi::FEATURE_REFLEX, "Reflex"), (abi::FEATURE_PCL, "Reflex's markers")];

impl Needs {
    /// `find`: a function of the library's by its name. None: one of the two is not there, and nothing is asked.
    pub(super) fn of(find: impl Fn(&CStr) -> Result<usize, String>) -> Option<Needs> {
        let (supported, wants) = (find(c"slIsFeatureSupported").ok()?, find(c"slGetFeatureRequirements").ok()?);
        // SAFETY: the library's functions, with the signatures of its headers.
        Some(unsafe {
            Needs {
                supported: std::mem::transmute::<usize, abi::SlIsFeatureSupported>(supported),
                wants: std::mem::transmute::<usize, abi::SlGetFeatureRequirements>(wants),
            }
        })
    }

    /// An error says what is missing for a part, on this card.
    pub(super) fn met(&self, card: LUID, feature: u32) -> Result<(), String> {
        let info = abi::AdapterInfo {
            base: abi::BaseStructure::new(abi::ADAPTER_INFO, 1),
            device_luid: (&raw const card).cast(),
            device_luid_size: size_of_val(&card) as u32,
            vk_physical_device: std::ptr::null_mut(),
        };
        // SAFETY: the library's function; the description and the card's number live for the call.
        let code = unsafe { (self.supported)(feature, &info) };
        let name = PARTS.iter().find(|p| p.0 == feature).map_or("a part of it", |p| p.1);
        let wants = self.wants(feature);
        if code == abi::RESULT_OK {
            tracing::info!("Streamline: this PC has what {name} needs: {wants}");
            return Ok(());
        }
        Err(format!("this PC has not what {name} needs ({}, {code}){}; {wants}", abi::result_name(code), help(code)))
    }

    fn wants(&self, feature: u32) -> String {
        // SAFETY: numbers and pointers, for which nought is a value.
        let mut r: abi::FeatureRequirements = unsafe { std::mem::zeroed() };
        r.base = abi::BaseStructure::new(abi::FEATURE_REQUIREMENTS, 2);
        // SAFETY: the library's function, and a description it fills.
        if unsafe { (self.wants)(feature, &mut r) } != abi::RESULT_OK {
            return "what it wants is not known".into();
        }
        let also = [(abi::REQUIRES_HARDWARE_SCHEDULING, ", hardware-accelerated GPU scheduling"), (abi::REQUIRES_VSYNC_OFF, ", no v-sync")];
        let also: String = also.iter().filter(|(flag, _)| r.flags & flag != 0).map(|(_, text)| *text).collect();
        format!(
            "Windows {} (it has {}), driver {} (it has {}){also}",
            r.os_version_required, r.os_version_detected, r.driver_version_required, r.driver_version_detected
        )
    }
}

/// What a player can do about it.
pub(super) fn help(code: i32) -> &'static str {
    match code {
        abi::RESULT_DRIVER_OUT_OF_DATE => ": it wants a newer NVIDIA driver",
        abi::RESULT_OS_OUT_OF_DATE => ": it wants a newer Windows",
        abi::RESULT_OS_DISABLED_HWS => ": turn on hardware-accelerated GPU scheduling in Windows (System, Display, Graphics) and restart the PC",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn supported(feature: u32, on: *const abi::AdapterInfo) -> i32 {
        // SAFETY: the test's own call.
        let on = unsafe { &*on };
        assert_eq!(on.device_luid_size, 8);
        // SAFETY: as above: the card's number.
        assert_eq!(unsafe { on.device_luid.cast::<LUID>().read_unaligned() }, LUID { LowPart: 7, HighPart: 1 });
        if feature == abi::FEATURE_DLSS_G { abi::RESULT_OS_DISABLED_HWS } else { abi::RESULT_OK }
    }

    unsafe extern "C" fn wants(feature: u32, to: *mut abi::FeatureRequirements) -> i32 {
        if feature != abi::FEATURE_DLSS_G {
            return 25;
        }
        // SAFETY: as above.
        let to = unsafe { &mut *to };
        to.flags = abi::REQUIRES_D3D12 | abi::REQUIRES_HARDWARE_SCHEDULING;
        to.os_version_required = abi::Version { major: 10, minor: 0, build: 19041 };
        to.driver_version_detected = abi::Version { major: 572, minor: 16, build: 0 };
        abi::RESULT_OK
    }

    #[test]
    fn a_player_hears_what_is_missing() {
        let there = Needs::of(|name| match name.to_str().unwrap() {
            "slIsFeatureSupported" => Ok(supported as *const () as usize),
            "slGetFeatureRequirements" => Ok(wants as *const () as usize),
            other => Err(other.to_owned()),
        });
        let (needs, card) = (there.unwrap(), LUID { LowPart: 7, HighPart: 1 });
        assert_eq!(needs.met(card, abi::FEATURE_REFLEX), Ok(()));
        let why = needs.met(card, abi::FEATURE_DLSS_G).unwrap_err();
        for said in ["frame generation", "OS hardware scheduling disabled, 4", "turn on hardware-accelerated GPU scheduling", "Windows 10.0.19041 (it has 0.0.0), driver 0.0.0 (it has 572.16.0), hardware"] {
            assert!(why.contains(said), "{said}: {why}");
        }
        assert!(Needs::of(|name| if name == c"slIsFeatureSupported" { Ok(1) } else { Err(String::new()) }).is_none());
        assert_eq!(help(16), "");
    }
}
