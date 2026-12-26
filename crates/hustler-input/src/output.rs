//! What Windows plays on: with headphones as its default output (the one the
//! game plays on), the phone and the police radio stay in them, and the
//! speaker in the pad is left out ([`crate::pad_speaker`]). Where the default
//! output is SteelSeries Sonar's, the device behind it counts
//! ([`crate::sonar`]). From StuartVoid/dualsense-ps5-compatibility 1.2.3
//! (GPL-3.0-or-later); Sonar there is r1vage's.

use std::time::Duration;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ};
use windows::Win32::System::Variant::{VT_LPWSTR, VT_UI4};
use windows::core::{GUID, HSTRING};

use crate::{haptics, pad_speaker, sonar};

/// `PKEY_Device_FriendlyName` and `PKEY_AudioEndpoint_FormFactor`.
const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const FORM_FACTOR: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
/// `Headphones` and `Headset` of `EndpointFormFactor`.
const ON_THE_HEAD: [u32; 2] = [3, 5];

/// Whether an output is headphones: by its form, or by its name, since some
/// drivers call their headphone output speakers.
fn is_headphones(form: Option<u32>, name: &str) -> bool {
    let name = name.to_lowercase();
    form.is_some_and(|form| ON_THE_HEAD.contains(&form))
        || ["headphone", "headset", "earphone", "earbud"].iter().any(|word| name.contains(word))
}

/// Whether an output is headphones, and its name.
fn describe(device: &IMMDevice) -> windows::core::Result<(bool, String)> {
    // SAFETY: COM calls with parameters built here; each property is read by its type, then freed.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ)?;
        let (mut name, mut form) = (String::new(), None);
        if let Ok(mut value) = store.GetValue(&FRIENDLY_NAME) {
            let inner = &value.Anonymous.Anonymous;
            if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                name = inner.Anonymous.pwszVal.to_string().unwrap_or_default();
            }
            let _ = PropVariantClear(&mut value);
        }
        if let Ok(mut value) = store.GetValue(&FORM_FACTOR) {
            let inner = &value.Anonymous.Anonymous;
            if inner.vt == VT_UI4 {
                form = Some(inner.Anonymous.ulVal);
            }
            let _ = PropVariantClear(&mut value);
        }
        Ok((is_headphones(form, &name), name))
    }
}

/// Windows' default output, or the one behind it: whether it is headphones, and its name.
fn now(devices: &IMMDeviceEnumerator, lookup: &mut sonar::Lookup) -> windows::core::Result<(bool, String)> {
    // SAFETY: COM calls with parameters built here.
    let (on, name) = describe(&unsafe { devices.GetDefaultAudioEndpoint(eRender, eConsole) }?)?;
    let behind = sonar::channel(&name).and_then(|channel| lookup.device(channel)).and_then(|id| {
        // SAFETY: as above.
        describe(&unsafe { devices.GetDevice(&HSTRING::from(id)) }.ok()?).ok()
    });
    Ok(behind.map_or((on, name), |(on, real)| (on, format!("{real}, by SteelSeries Sonar"))))
}

/// Looks at it once a second, until the program ends.
pub(super) fn watch() {
    // SAFETY: COM on this thread of ours.
    let devices = unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .and_then(|()| CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL))
    };
    let devices = match devices {
        Ok(devices) => devices,
        Err(error) => return tracing::warn!(%error, "haptics: Windows' output is not looked at; the pad's speaker plays with headphones on, too"),
    };
    let (mut lookup, mut said) = (sonar::Lookup::default(), None);
    while !haptics::ends() {
        // (While the output changes there may be none; what was so before counts then.)
        if let Ok((on, name)) = now(&devices, &mut lookup)
            && said != Some(on)
        {
            said = Some(on);
            tracing::info!(output = name, headphones = on, "haptics: Windows' output; the phone and the police radio stay in headphones");
            pad_speaker::headphones(on);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headphones_are_known_by_their_form_or_their_name() {
        let all = [
            (Some(1), "Headphones (Razer USB Sound Card)", true),
            (Some(1), "Speakers (Realtek(R) Audio)", false),
            (Some(9), "S24E500 (NVIDIA High Definition Audio)", false),
            (Some(3), "Output", true),
            (Some(5), "Output", true),
            (None, "USB HEADSET", true),
            (None, "", false),
        ];
        for (form, name, want) in all {
            assert_eq!(is_headphones(form, name), want, "{name}");
        }
    }

    /// `cargo test -p hustler-input this_computers_output -- --ignored --nocapture`
    #[test]
    #[ignore = "needs this computer's sound devices"]
    fn this_computers_output() {
        // SAFETY: COM on this thread of ours.
        let devices: IMMDeviceEnumerator = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap()
        };
        println!("{:?}", now(&devices, &mut sonar::Lookup::default()));
    }
}
