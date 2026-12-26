//! A screen in HDR: what it can do, and that the window's buffers are made for it (`settings.ini`: `hdr = on`, or `LARP_HDR=1`).
//!
//! The engine makes a picture for such a screen by itself once it is told of one ([`range`]). Then the window's buffers have ten bits a colour and say
//! which colours they are ([`tell`]); what nobody made for HDR (the interface, a film, our panels) is brought there by the draw, its white at [`white`].
//!
//! What is asked of the display and what the buffers are told is as in LMB 0.8.1 (`larp-gpu`'s `hdr.rs`, GPL-3.0-or-later; larp-more-better and those it
//! credits).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use larp_game::settings::Target;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::Interface;

/// The format of a window's buffers in HDR.
pub(super) const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R10G10B10A2_UNORM;
const COLOURS: DXGI_COLOR_SPACE_TYPE = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;

/// The darkest and the brightest the screen shows, and the brightest all over, in nits. `None`: HDR is not asked for, or Windows has no screen in it.
pub(crate) fn range() -> Option<[f32; 3]> {
    static RANGE: OnceLock<Option<[f32; 3]>> = OnceLock::new();
    *RANGE.get_or_init(|| {
        if crate::settings::wanted(Target::Hdr) != Some(1.0) {
            return None;
        }
        let Some(d) = screen() else {
            tracing::warn!("HDR: Windows has no screen in HDR (Settings, System, Display, HDR); the picture is an ordinary one");
            return None;
        };
        let range = held(sensible([d.MinLuminance, d.MaxLuminance, d.MaxFullFrameLuminance]), crate::settings::wanted(Target::HdrBrightest));
        tracing::info!("HDR: the screen shows {} to {} nits, {} all over; white of the interface at {} nits", range[0], range[1], range[2], paper());
        Some(range)
    })
}

/// How bright white is that nobody made for HDR, in nits. 0: the screen is not in HDR.
pub(super) fn white() -> f32 {
    if range().is_some() { paper() } else { 0.0 }
}

/// (Fidelity's. The usual one for films is 203.)
const USUAL: f32 = 150.0;
/// (The bits of an f32.)
static WHITE: AtomicU32 = AtomicU32::new(USUAL.to_bits());

/// The player says how bright that is, in nits; none: as usual. It counts with the next picture.
pub(crate) fn white_is(nits: Option<f64>) {
    WHITE.store(paper_of(nits).to_bits(), Relaxed);
}

fn paper() -> f32 {
    f32::from_bits(WHITE.load(Relaxed))
}

fn paper_of(nits: Option<f64>) -> f32 {
    nits.map_or(USUAL, |n| n as f32).clamp(40.0, 1000.0)
}

#[cfg(test)]
fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
}

/// The first screen that Windows has in HDR.
fn screen() -> Option<DXGI_OUTPUT_DESC1> {
    // SAFETY: plain questions.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let cards = (0..).map_while(|i| factory.EnumAdapters1(i).ok());
        let mut screens = cards.flat_map(|card| (0..).map_while(move |i| card.EnumOutputs(i).ok()));
        screens.find_map(|s| s.cast::<IDXGIOutput6>().ok()?.GetDesc1().ok().filter(|d| d.ColorSpace == COLOURS))
    }
}

/// Some screens say nothing of themselves, or nonsense.
fn sensible([least, most, all_over]: [f32; 3]) -> [f32; 3] {
    let or = |v: f32, above: f32, instead: f32| if v.is_finite() && v > above { v } else { instead };
    let most = or(most, 100.0, 1000.0);
    [or(least, 0.0, 0.001), most, or(all_over, 100.0, most)]
}

/// The player may know better how bright the screen gets than it does itself (nought: not so).
fn held([least, most, all_over]: [f32; 3], player: Option<f64>) -> [f32; 3] {
    match player.filter(|&n| n > 0.0) {
        Some(n) => {
            let most = (n as f32).clamp(200.0, 10000.0);
            [least, most, all_over.min(most)]
        }
        None => [least, most, all_over],
    }
}

/// Says to Windows which colours are in the window's buffers: they hold a picture for HDR now. An error: they do not, and it is an ordinary window.
pub(super) fn tell(swap: &IDXGISwapChain3) -> Result<(), String> {
    let range = range().ok_or("no screen is in HDR")?;
    // SAFETY: the window's own buffers; the numbers live for the call.
    unsafe {
        let can = swap.CheckColorSpaceSupport(COLOURS).map_err(crate::d3d::err("HDR of a window"))?;
        if can & DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT.0 as u32 == 0 {
            return Err("the window's buffers take no colours for HDR".into());
        }
        swap.SetColorSpace1(COLOURS).map_err(crate::d3d::err("HDR of a window"))?;
        // (A screen that hears of the picture's brightest does not make it darker once more. Without it there is a picture, too.)
        if let Ok(swap) = swap.cast::<IDXGISwapChain4>() {
            let about = about(range);
            let bytes = std::slice::from_raw_parts((&raw const about).cast::<u8>(), size_of_val(&about));
            let _ = swap.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes));
        }
    }
    Ok(())
}

/// What a screen is told of a picture: BT.2020's colours, and no light it does not have.
fn about([least, most, all_over]: [f32; 3]) -> DXGI_HDR_METADATA_HDR10 {
    // (In steps of 0.00002.)
    let xy = |x: f64, y: f64| [(x * 50000.0).round() as u16, (y * 50000.0).round() as u16];
    let nits = |n: f32| n.clamp(0.0, 10000.0).round() as u16;
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: xy(0.708, 0.292),
        GreenPrimary: xy(0.170, 0.797),
        BluePrimary: xy(0.131, 0.046),
        WhitePoint: xy(0.3127, 0.3290),
        MaxMasteringLuminance: u32::from(nits(most)),
        // (In steps of 0.0001 nits.)
        MinMasteringLuminance: (least.clamp(0.0, 1.0) * 10000.0).round() as u32,
        MaxContentLightLevel: nits(most),
        MaxFrameAverageLightLevel: nits(all_over),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_is_asked_for_in_the_usual_ways() {
        assert!(["1", " 1 ", "on", "TRUE"].into_iter().all(|v| asked(Some(v))));
        assert!([None, Some("0"), Some("off"), Some("")].into_iter().all(|v| !asked(v)));
    }

    #[test]
    fn what_a_screen_says_of_itself_is_made_sensible() {
        assert_eq!(sensible([0.0001, 1000.0, 250.0]), [0.0001, 1000.0, 250.0]);
        assert_eq!(sensible([0.0, 0.0, 0.0]), [0.001, 1000.0, 1000.0]);
        assert_eq!(sensible([f32::NAN, 600.0, f32::INFINITY]), [0.001, 600.0, 600.0]);
    }

    #[test]
    fn the_player_may_know_better() {
        let screen = [0.001, 1000.0, 400.0];
        let all = [None, Some(0.0), Some(800.0), Some(300.0), Some(5.0), Some(1e9)].map(|v| held(screen, v));
        assert_eq!(all, [screen, screen, [0.001, 800.0, 400.0], [0.001, 300.0, 300.0], [0.001, 200.0, 200.0], [0.001, 10000.0, 400.0]]);
    }

    #[test]
    fn white_stays_within_reason() {
        assert_eq!([None, Some(204.0), Some(5.0), Some(9999.0)].map(paper_of), [150.0, 204.0, 40.0, 1000.0]);
    }

    #[test]
    fn a_screen_hears_of_its_own_light() {
        let a = about([0.001, 1000.0, 250.0]);
        assert_eq!((a.MaxMasteringLuminance, a.MinMasteringLuminance, a.MaxContentLightLevel, a.MaxFrameAverageLightLevel), (1000, 10, 1000, 250));
        assert_eq!((a.RedPrimary, a.WhitePoint), ([35400, 14600], [15635, 16450]));
    }
}
