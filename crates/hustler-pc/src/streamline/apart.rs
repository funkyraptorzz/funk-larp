//! A frame's picture and its interface apart, for frame generation.
//!
//! It makes pictures between two of the engine's by moving what is in them. The interface does not move with the world: made out of the finished picture,
//! what is written there is torn along with whatever lies behind it. So the library gets the picture without it and the interface alone, and lays the one
//! over the other itself (its colour + the picture's * (1 - its alpha), as the window's own draw does).
//!
//! After Fidelity's `dlssfg.rs`, `slfg.rs` and `skodar.rs` (GPL-3.0-or-later; LarpCity #1971).
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_STATE_COMMON, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM};

use super::{VIEW, abi};

/// The interface's format. (Eight bits for how much it covers, also for a screen in HDR, whose own format has two.)
pub(crate) const INTERFACE: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;

/// Both are as large as the window's buffers, lie in the layout `COMMON`, and are not drawn into again before this frame was shown.
#[derive(Clone, Debug)]
pub(crate) struct Apart {
    /// As the window's buffer is, only without the interface.
    pub(crate) picture: ID3D12Resource,
    pub(crate) format: DXGI_FORMAT,
    /// Its colours are multiplied by how much it covers.
    pub(crate) interface: ID3D12Resource,
}

/// The library did not want them. It gets none any more until the window's buffers are made anew.
static REFUSED: AtomicBool = AtomicBool::new(false);

pub(super) fn wanted() -> bool {
    !REFUSED.load(Relaxed)
}

pub(super) fn refused(code: i32) {
    if !REFUSED.swap(true, Relaxed) {
        tracing::warn!("Streamline: it does not take the interface apart from the picture ({}, {code}); it goes on as before", abi::result_name(code));
    }
}

pub(super) fn again() {
    REFUSED.store(false, Relaxed);
}

/// Gives the library both for the frame of `token`, or takes away what it has. The picture's format, if it has them now (else 0).
pub(super) fn give(tag: abi::SlSetTagForFrame, token: *const abi::FrameToken, apart: Option<&Apart>, size: [u32; 2]) -> u32 {
    let state = D3D12_RESOURCE_STATE_COMMON.0 as u32;
    let mut both = apart.map(|a| [&a.picture, &a.interface].map(|t| abi::Resource::from_d3d12_texture(t, state)));
    let send = |both: Option<&mut [abi::Resource; 2]>| {
        let [picture, interface] = both.map_or([std::ptr::null_mut(); 2], |b| b.each_mut().map(std::ptr::from_mut));
        let tags = [(picture, abi::BUFFER_HUDLESS_COLOR), (interface, abi::BUFFER_UI_COLOR_AND_ALPHA)]
            .map(|(r, kind)| abi::ResourceTag::new(r, kind, abi::VALID_UNTIL_PRESENT, abi::Extent::sized(size)));
        // SAFETY: the library's function; descriptions that live for the call, of textures the caller keeps until the frame was shown.
        unsafe { tag(token, &VIEW, tags.as_ptr(), tags.len() as u32, std::ptr::null_mut()) }
    };
    let code = send(both.as_mut());
    match apart {
        Some(a) if code == abi::RESULT_OK => a.format.0 as u32,
        Some(_) => {
            refused(code);
            send(None);
            0
        }
        None => 0,
    }
}

/// Whether the library is told to lay the interface over its pictures. It is once some frames in a row came with both (a menu comes and goes, and each
/// change of its options costs a frame), and not any more as soon as one comes without.
#[derive(Default)]
pub(super) struct Row(u32);

impl Row {
    pub(super) const NONE: Row = Row(0);
    const ENOUGH: u32 = 8;

    /// `format`: what [`give`] said of this frame. What the options are to say.
    pub(super) fn next(&mut self, format: u32) -> u32 {
        self.0 = if format == 0 { 0 } else { self.0.saturating_add(1) };
        if self.0 >= Self::ENOUGH { format } else { 0 }
    }
}

/// Puts it into the options (0: as if there were none).
pub(super) fn tell(options: &mut abi::DlssgOptions, format: u32) {
    options.hud_less_buffer_format = format;
    options.ui_buffer_format = if format == 0 { 0 } else { INTERFACE.0 as u32 };
    options.enable_user_interface_recomposition = abi::boolean(format != 0);
}

/// Sets the options `set` makes, with the interface apart or, if the library does not want that, without. What it said last, and what it has now.
pub(super) fn ask(format: u32, mut set: impl FnMut(u32) -> i32) -> (i32, u32) {
    let good = |code| code == abi::RESULT_OK || code == abi::RESULT_WARN_OUT_OF_VRAM;
    let code = set(format);
    if format == 0 || good(code) {
        return (code, format);
    }
    // (As many pictures as before: that it does not take the interface is no reason for fewer.)
    let without = set(0);
    if good(without) {
        refused(code);
    }
    (without, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_frames_in_a_row_have_both_before_it_is_told() {
        let mut row = Row::default();
        assert!((0..7).all(|_| row.next(24) == 0));
        assert_eq!((row.next(24), row.next(24)), (24, 24));
        assert_eq!((row.next(0), row.next(24)), (0, 0));
    }

    #[test]
    fn what_it_does_not_want_it_does_not_get() {
        let mut asked = Vec::new();
        let mut set = |answers: [i32; 2]| {
            asked.clear();
            let got = ask(24, |f| {
                asked.push(f);
                answers[asked.len() - 1]
            });
            (got, asked.clone())
        };
        assert_eq!(set([0, 0]), ((0, 24), vec![24]));
        assert_eq!(set([abi::RESULT_WARN_OUT_OF_VRAM, 0]), ((abi::RESULT_WARN_OUT_OF_VRAM, 24), vec![24]));
        assert_eq!(set([32, 0]), ((0, 0), vec![24, 0]));
        // It wants neither: that is no matter of the interface.
        assert_eq!(set([32, 32]), ((32, 0), vec![24, 0]));
        let mut o = abi::DlssgOptions::new(abi::DLSSG_ON);
        tell(&mut o, 24);
        assert_eq!((o.hud_less_buffer_format, o.ui_buffer_format, o.enable_user_interface_recomposition), (24, 28, abi::TRUE));
        tell(&mut o, 0);
        assert_eq!((o.hud_less_buffer_format, o.ui_buffer_format, o.enable_user_interface_recomposition), (0, 0, abi::FALSE));
    }
}
