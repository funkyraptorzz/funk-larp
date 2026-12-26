//! Pictures wider than 16:9: where the picture and the engine's interface lie in the window, and what of the interface lies elsewhere.
//!
//! The engine draws its interface into a picture of its own of 3840x2160 ([`INTERFACE`]) and lays it out for that one, whatever the output is. The
//! present lays it over the middle of the engine's picture with its shape kept (`render/screen.rs`): in an output of 3440x1440 it is 2560 wide. Who
//! makes a place in the window one of the interface, as the mouse does on the menus and the map, asks here too ([`areas`]). How such an output comes
//! about at all is in `engine/wide.rs`.
//!
//! The radar may stand at the screen's left edge instead, and be larger or smaller (`hud_placement`, `hud_scale`). Then the interface's picture is laid over
//! all of the engine's, and every draw into it goes to the middle but the radar's (`render/recorder.rs`, [`place`]).
//!
//! Or all of the interface goes by these two settings (`LARP_EXPERIMENTAL_VIRTUAL_HUD=1`, experimental): then the engine lays it out for a picture of
//! another size ([`interface`]), with the output's shape, and draws it there itself (`engine/stage.rs`).
//!
//! From Fidelity (GPL-3.0-or-later): Darner's native output profile, DexNom's front end, and the radar's place; the map's two areas by 808squigg.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use larp_game::settings::title_lists;

use crate::render::textures::Shape;
use crate::system::window;

/// How large the engine's picture of its interface is by itself.
pub(crate) const INTERFACE: [u32; 2] = [3840, 2160];
/// And how large it is in this run, if that is another size.
static STAGE: OnceLock<[u32; 2]> = OnceLock::new();

/// How large the engine's picture of its interface is.
pub(crate) fn interface() -> [u32; 2] {
    STAGE.get().copied().unwrap_or(INTERFACE)
}

/// The engine lays its interface out for a picture of this size in this run.
pub(crate) fn lays_out_for(stage: [u32; 2]) {
    let _ = STAGE.set(stage);
}

/// Left, top, width, height.
pub(crate) type Place = [f32; 4];

/// The engine does not take a size it does not have itself.
static REFUSED: AtomicBool = AtomicBool::new(false);

/// The output is one of the engine's own sizes in this run, whatever the player wants. (Before anybody else asks.)
pub(crate) fn refuse() {
    REFUSED.store(true, Relaxed);
}

pub(crate) fn refused() -> bool {
    REFUSED.load(Relaxed)
}

/// The output, if it is none of the engine's own sizes.
pub(crate) fn output() -> Option<[u32; 2]> {
    static OUTPUT: OnceLock<Option<[u32; 2]>> = OnceLock::new();
    if refused() {
        return None;
    }
    *OUTPUT.get_or_init(|| crate::settings::output().filter(|&(w, h)| !title_lists(w, h)).map(|(w, h)| [w, h]))
}

/// The part of the width of an output that the engine can draw. It sorts its lamps into squares of 16 pixels, and a square's number in its row has eight
/// bits: what is drawn beyond 4096 pixels is lit by none. (VI-Ultrawide found it, and gives the engine's programs a ninth bit.)
pub(crate) fn lit(width: u32) -> f64 {
    (4096.0 / f64::from(width.max(1))).min(1.0)
}

/// Where a picture of the size `what` lies in one of the size `room`: in the middle, as large as it fits in with its shape kept.
fn fitted(what: [u32; 2], room: [u32; 2]) -> Place {
    let [w, h, across, down] = [what[0].max(1), what[1].max(1), room[0], room[1]].map(|n| n as f32);
    let by = (across / w).min(down / h);
    // (Of the same shape but for a part of a pixel: all of it.)
    let side = |side: f32, all: f32| if all - side < 1.0 { all } else { side };
    let (wide, high) = (side(w * by, across), side(h * by, down));
    [(across - wide) / 2.0, (down - high) / 2.0, wide, high]
}

/// Where a picture lies in the window's buffer, which is as large as the picture and which Windows stretches over the window's inside (`client`): all of
/// it, or in the middle with black beside it if the window has another shape. (`LARP_STRETCH=1`: always all of it. So it is with frame generation, which
/// takes what it is told of depth and motion to be of all of the buffer.)
pub(crate) fn shown(client: Option<[u32; 2]>, picture: [u32; 2]) -> Place {
    static STRETCH: OnceLock<bool> = OnceLock::new();
    let stretch = *STRETCH.get_or_init(|| std::env::var("LARP_STRETCH").is_ok_and(|v| v.trim() == "1")) || crate::streamline::generates();
    kept_in_shape(client.filter(|_| !stretch), picture)
}

fn kept_in_shape(client: Option<[u32; 2]>, picture: [u32; 2]) -> Place {
    let [w, h] = picture.map(|n| n as f32);
    let whole = [0.0, 0.0, w, h];
    let Some([across, down]) = client.filter(|c| c[0] > 0 && c[1] > 0).map(|c| c.map(|n| n as f32)) else { return whole };
    let (its, the_windows) = (w / h, across / down);
    if (the_windows - its).abs() / its < 0.01 {
        whole
    } else if the_windows < its {
        let high = h * the_windows / its;
        [0.0, (h - high) / 2.0, w, high]
    } else {
        let wide = w * its / the_windows;
        [(w - wide) / 2.0, 0.0, wide, h]
    }
}

/// Says once that frame generation makes larger pictures than the window shows. (After Fidelity's `host.rs`, its issue 2445.)
pub(crate) fn generated_for(client: Option<[u32; 2]>, picture: [u32; 2]) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if let Some(why) = client.filter(|_| !SAID.load(Relaxed)).and_then(|client| wasted(client, picture)) {
        SAID.store(true, Relaxed);
        tracing::warn!("frame generation: {why}");
    }
}

/// What there is to say of it, if it is worth a word. (A window with a frame has a little less room than the picture's size.)
fn wasted(client: [u32; 2], picture: [u32; 2]) -> Option<String> {
    let kept = |i: usize| (f64::from(client[i]) / f64::from(picture[i].max(1))).min(1.0);
    let lost = 1.0 - kept(0) * kept(1);
    let ([w, h], [across, down]) = (picture, client);
    (!client.contains(&0) && lost >= 0.1).then(|| {
        format!(
            "it makes pictures of {w}x{h} for a window of {across}x{down}: {:.0}% of their pixels are made for nothing, and that can cost more frames than it \
             brings. A `resolution` as large as the window is better (settings.ini, or F10)",
            100.0 * lost
        )
    })
}

/// Where an interface of the size `interface` lies in the window's buffer, over a picture of the size `picture` that lies at `at` there.
pub(crate) fn laid(at: Place, picture: [u32; 2], interface: [u32; 2]) -> Place {
    if moved() { at } else { over(at, picture, interface) }
}

fn over(at: Place, picture: [u32; 2], interface: [u32; 2]) -> Place {
    let [x, y, w, h] = fitted(interface, picture);
    let [across, down] = [at[2] / picture[0].max(1) as f32, at[3] / picture[1].max(1) as f32];
    [at[0] + x * across, at[1] + y * down, w * across, h * down]
}

/// Where the engine's picture and its interface lie in a window with this inside: parts of it.
///
/// (The map's camera is taken to see all of the picture, as in Fidelity. VI-Ultrawide says that the engine draws the map's ground into the interface's
/// picture: then `LARP_WIDE_MAP=interface` is right, and what is dragged stays under the pointer only with that.)
pub(crate) fn areas(client: [u32; 2]) -> [Place; 2] {
    static ALL_IN_ONE: OnceLock<bool> = OnceLock::new();
    let picture = window::picture().map(|n| n.max(0) as u32);
    if picture.contains(&0) {
        return [[0.0, 0.0, 1.0, 1.0]; 2];
    }
    let [camera, interface] = shares(shown(Some(client), picture), picture);
    let one = *ALL_IN_ONE.get_or_init(|| std::env::var("LARP_WIDE_MAP").is_ok_and(|v| v.trim().eq_ignore_ascii_case("interface")));
    [if one { interface } else { camera }, interface]
}

fn shares(at: Place, picture: [u32; 2]) -> [Place; 2] {
    let [w, h] = picture.map(|n| n as f32);
    [at, over(at, picture, interface())].map(|[x, y, wide, high]| [x / w, y / h, wide / w, high / h])
}

// ---- The radar's place ---------------------------------------------------------------------------------------------------------------------

/// The radar stands at the left edge of the picture instead of that of the interface.
static EDGE: AtomicBool = AtomicBool::new(false);
/// How large it is, as a part of what it is by itself (a float).
static SCALE: AtomicU32 = AtomicU32::new(0x3F80_0000);

/// The player's settings for it.
pub(crate) fn radar_at_the_edge(on: bool) {
    EDGE.store(on, Relaxed);
}

pub(crate) fn radar_scale(part: f32) {
    SCALE.store(if part.is_finite() { part.clamp(0.5, 1.5) } else { 1.0 }.to_bits(), Relaxed);
}

/// Whether the radar has a place of its own. (Only in an output that is wider than 16:9.)
pub(crate) fn moved() -> bool {
    (EDGE.load(Relaxed) || SCALE.load(Relaxed) != 1.0f32.to_bits()) && output().is_some() && !all_of_it()
}

/// The two settings are for all of the interface, and count from the start.
fn all_of_it() -> bool {
    static ALL: OnceLock<bool> = OnceLock::new();
    *ALL.get_or_init(|| std::env::var("LARP_EXPERIMENTAL_VIRTUAL_HUD").is_ok_and(|v| v.trim() == "1"))
}

/// The size of the picture the engine is to lay its interface out for, if it is not the usual one.
pub(crate) fn wants_stage() -> Option<[u32; 2]> {
    let output = output().filter(|_| all_of_it())?;
    stage(output, EDGE.load(Relaxed), f32::from_bits(SCALE.load(Relaxed))).filter(|&stage| stage != INTERFACE)
}

/// One that is laid over all of the output, or over its middle with 16:9. All on it is as large as it always is: the larger the picture, the smaller that is
/// in the output.
fn stage([w, h]: [u32; 2], edges: bool, scale: f32) -> Option<[u32; 2]> {
    let high = f64::from(INTERFACE[1]) / f64::from(scale);
    let wide = high * if edges { f64::from(w) / f64::from(h) } else { 16.0 / 9.0 };
    // (No texture is larger.)
    (wide <= 16384.0 && high <= 16384.0).then(|| [wide, high].map(|n| n.round() as u32))
}

/// Where in the interface's picture a draw goes that covers all of it, while that picture is laid over all of an output of the size `output`.
fn place(output: [u32; 2], radar: bool, edge: bool, scale: f32) -> Place {
    let [w, h] = output.map(|n| n as f32);
    let [across, down] = INTERFACE.map(|n| n as f32);
    let part = (h * across) / (w * down);
    let scale = if radar { scale } else { 1.0 };
    let left = if radar && edge { 0.0 } else { across / 2.0 * (1.0 - part) };
    [left, down * (1.0 - scale), across * part * scale, down * scale]
}

/// What a draw into the interface's picture is allowed to touch, in the place it went to.
fn cut([left, top, right, bottom]: [i32; 4], [x, y, w, h]: Place) -> [i32; 4] {
    let [across, down] = INTERFACE.map(|n| n as f32);
    let (to_x, to_y) = (|n: i32| x + n as f32 * w / across, |n: i32| y + n as f32 * h / down);
    [to_x(left).floor() as i32, to_y(top).floor() as i32, to_x(right).ceil() as i32, to_y(bottom).ceil() as i32]
}

// ---- Draws with a place of their own -------------------------------------------------------------------------------------------------------

/// What a draw is by its programs, as far as anybody here asks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Role {
    #[default]
    Any,
    /// Lays the front end over the picture.
    FrontEnd,
    /// Draws the mask that a group of the interface's draws begins with: the radar's, and those of others.
    Mask,
    /// Draws a picture into the interface: the radar, and others.
    Sheet,
    /// Puts the picture of the world together. (Nothing here asks for it: `render/film.rs` does.)
    World,
}

pub(crate) fn role(vertex: Option<u64>, pixel: Option<u64>) -> Role {
    match (vertex, pixel) {
        (Some(0x0602_c238_4acb_b3b2), Some(0xa78d_088f_a55a_a495)) => Role::FrontEnd,
        (Some(0x2372_f66e_8b65_736f), _) => Role::Mask,
        (Some(0x67e8_14f3_c3be_6dac), Some(0x4644_7d58_f495_4cd1)) => Role::Sheet,
        (Some(0x7aff_bd5b_baa8_30f3), Some(0x7c64_9c42_2f62_08e4)) => Role::World,
        _ => Role::Any,
    }
}

/// Another viewport and scissor (left, top, right, bottom) for a draw.
pub(crate) type Elsewhere = (Place, [i32; 4]);

/// The front end's own draw goes by an output of 3840x2160 whatever that is: its vertices are the output's, but `projection` is for the other. With a viewport as
/// large as that they lie where they should. `viewport`: that of the draw, which covers the output. (Should it go by the interface's size, that is right too.)
pub(crate) fn front_end(viewport: Place, projection: &[f32; 16], scissor: [i32; 4]) -> Option<Elsewhere> {
    let output @ [w, h] = output()?;
    let [across, down] = [INTERFACE, interface()].into_iter().find(|&size| for_another_size(output, viewport, projection, size))?;
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| tracing::info!("PC renderer: the front end is laid out for {across}x{down} in an output of {w}x{h}: it is drawn as if that were its size"));
    Some(([0.0, 0.0, across as f32, down as f32], scissor))
}

fn for_another_size(output: [u32; 2], viewport: Place, projection: &[f32; 16], size: [u32; 2]) -> bool {
    let [w, h] = output.map(|n| n as f32);
    viewport == [0.0, 0.0, w, h] && *projection == projection_for(size)
}

#[rustfmt::skip]
fn projection_for(size: [u32; 2]) -> [f32; 16] {
    let [w, h] = size.map(|n| n as f32);
    [
        2.0 / w, 0.0, 0.0, 0.0,
        0.0, -2.0 / h, 0.0, 0.0,
        0.0, 0.0, -1.0, 0.0,
        -1.0, 1.0, 0.0, 1.0,
    ]
}

/// Whether a mask is the radar's: the first four of the floats that place it.
pub(crate) fn masks_radar(row: [f32; 4]) -> bool {
    (row[0] - 0.322_916_7).abs() < 1e-4 && (row[3] + 0.970_833_36).abs() < 1e-4
}

/// The picture the radar is drawn in, before it goes into the interface.
pub(crate) fn is_radar(shape: &Shape) -> bool {
    (shape.width, shape.height) == (994, 624) && matches!(shape.format, 87 | 90 | 91)
}

/// The picture the interface is drawn into.
pub(crate) fn is_interface(shape: &Shape) -> bool {
    [shape.width, shape.height.into()] == interface().map(u64::from) && matches!(shape.format, 27..=29)
}

/// Where a draw into all of the interface's picture goes while the radar has a place of its own; `radar`: it is part of that.
pub(crate) fn elsewhere(viewport: Place, scissor: [i32; 4], radar: bool) -> Option<Elsewhere> {
    let [w, h] = INTERFACE.map(|n| n as f32);
    if viewport != [0.0, 0.0, w, h] {
        return None;
    }
    let to = place(output()?, radar, EDGE.load(Relaxed), f32::from_bits(SCALE.load(Relaxed)));
    Some((to, cut(scissor, to)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Place, b: Place) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    }

    #[test]
    fn the_interface_lies_in_the_middle_with_its_shape_kept() {
        let at = |picture| fitted(INTERFACE, picture);
        assert_eq!(at([3440, 1440]), [440.0, 0.0, 2560.0, 1440.0]);
        assert_eq!(at([5120, 1440]), [1280.0, 0.0, 2560.0, 1440.0]);
        assert_eq!(at([5120, 2160]), [640.0, 0.0, 3840.0, 2160.0]);
        assert_eq!(at([2560, 1080]), [320.0, 0.0, 1920.0, 1080.0]);
        assert!(near(at([3840, 1600]), [497.778, 0.0, 2844.444, 1600.0]));
        // (Above and below there may be room as well.)
        assert_eq!(at([2560, 1600]), [0.0, 80.0, 2560.0, 1440.0]);
        // Of the same shape: all of it, to the last pixel.
        for (w, h) in larp_game::settings::TITLE_SIZES {
            assert_eq!(at([w, h]), [0.0, 0.0, w as f32, h as f32]);
        }
        assert_eq!(fitted([5160, 2160], [3440, 1440]), [0.0, 0.0, 3440.0, 1440.0]);
    }

    #[test]
    fn a_window_of_another_shape_has_black_beside_the_picture() {
        let whole = [0.0, 0.0, 3840.0, 2160.0];
        for client in [None, Some([0, 0]), Some([2560, 1440]), Some([1366, 768])] {
            assert_eq!(kept_in_shape(client, [3840, 2160]), whole, "{client:?}");
        }
        // What Windows makes of it then has the picture's shape: 2560 of 3440, 1080 of 1200.
        let [x, y, w, h] = kept_in_shape(Some([3440, 1440]), [3840, 2160]);
        assert!(near([x, y, w * 3440.0 / 3840.0, h], [491.163, 0.0, 2560.0, 2160.0]));
        let [x, y, w, h] = kept_in_shape(Some([1920, 1200]), [3840, 2160]);
        assert!(near([x, y, w, h * 1200.0 / 2160.0], [0.0, 108.0, 3840.0, 1080.0]));
    }

    #[test]
    fn no_more_is_drawn_than_the_engine_lights() {
        for width in [0, 1280, 2560, 3440, 3840, 4096] {
            assert_eq!(lit(width), 1.0, "{width}");
        }
        assert_eq!(lit(5120), 0.8);
        // (The engine multiplies floats and drops what is over.)
        assert_eq!((5120.0 * lit(5120) as f32) as u32, 4096);
    }

    #[test]
    fn pictures_made_larger_than_the_window_are_noticed() {
        let said = |client, picture| wasted(client, picture);
        assert!(said([2560, 1440], [3840, 2160]).is_some_and(|why| why.contains("3840x2160 for a window of 2560x1440: 56% of")));
        // Across it is made larger, down it is not.
        assert!(said([5120, 1440], [3840, 2160]).is_some_and(|why| why.contains(": 33% of")));
        for (client, picture) in [([3440, 1440], [3440, 1440]), ([3840, 2160], [2560, 1440]), ([3440, 1400], [3440, 1440]), ([0, 0], [3440, 1440])] {
            assert_eq!(said(client, picture), None, "{client:?} {picture:?}");
        }
    }

    #[test]
    fn the_picture_and_the_interface_have_their_shares_of_the_window() {
        let of = |client, picture| shares(kept_in_shape(Some(client), picture), picture);
        let all = [0.0, 0.0, 1.0, 1.0];
        let [camera, interface] = of([5120, 1440], [5120, 1440]);
        assert!(camera == all && near(interface, [0.25, 0.0, 0.5, 1.0]));
        assert!(near(of([3440, 1440], [3440, 1440])[1], [440.0 / 3440.0, 0.0, 2560.0 / 3440.0, 1.0]));
        assert_eq!(of([2560, 1440], [2560, 1440]), [all; 2]);
        // 16:9 in a wide window, and 21:9 in a wider one: beside both there is black.
        let [camera, interface] = of([5120, 1440], [3840, 2160]);
        assert!(near(camera, [0.25, 0.0, 0.5, 1.0]) && near(interface, camera));
        let [camera, interface] = of([5120, 1440], [3440, 1440]);
        assert!(near(camera, [840.0 / 5120.0, 0.0, 3440.0 / 5120.0, 1.0]) && near(interface, [0.25, 0.0, 0.5, 1.0]));
    }

    #[test]
    fn the_radar_goes_to_the_edge_and_the_rest_to_the_middle() {
        // What lands at 440 of 3440 pixels lies at 491 of the 3840 the interface's picture has.
        let middle = place([3440, 1440], false, true, 1.5);
        assert!(near(middle, [491.163, 0.0, 2857.674, 2160.0]));
        assert!(near(place([3440, 1440], true, true, 1.0), [0.0, 0.0, 2857.674, 2160.0]));
        assert!(near(place([3440, 1440], true, false, 1.0), middle));
        // Smaller, it stays at the bottom.
        assert!(near(place([3440, 1440], true, true, 0.5), [0.0, 1080.0, 1428.837, 1080.0]));
        assert_eq!(cut([0, 0, 3840, 2160], middle), [491, 0, 3349, 2160]);
        assert_eq!(cut([100, 200, 300, 400], [0.0, 1080.0, 1920.0, 1080.0]), [50, 1180, 150, 1280]);
    }

    #[test]
    fn all_of_the_interface_goes_to_the_edges_in_a_picture_of_the_outputs_shape() {
        assert_eq!(stage([3440, 1440], false, 1.0), Some(INTERFACE));
        assert_eq!(stage([3440, 1440], true, 1.0), Some([5160, 2160]));
        assert_eq!(stage([3440, 1440], true, 0.75), Some([6880, 2880]));
        assert_eq!(stage([5120, 1440], true, 1.0), Some([7680, 2160]));
        assert_eq!(stage([3440, 1440], false, 1.5), Some([2560, 1440]));
        assert_eq!(stage([5120, 1440], true, 0.45), None);
        // Such a picture covers all of the output, one of 16:9 its middle.
        assert_eq!(fitted([6880, 2880], [3440, 1440]), [0.0, 0.0, 3440.0, 1440.0]);
        assert_eq!(fitted([2560, 1440], [3440, 1440]), [440.0, 0.0, 2560.0, 1440.0]);
    }

    #[test]
    fn draws_are_told_apart_by_their_programs_and_what_they_read() {
        assert_eq!(role(Some(0x0602c2384acbb3b2), Some(0xa78d088fa55aa495)), Role::FrontEnd);
        assert_eq!(role(Some(0x0602c2384acbb3b2), Some(1)), Role::Any);
        assert_eq!(role(Some(0x2372f66e8b65736f), None), Role::Mask);
        assert_eq!(role(Some(0x67e814f3c3be6dac), Some(0x46447d58f4954cd1)), Role::Sheet);
        assert_eq!(role(Some(0x7affbd5bbaa830f3), Some(0x7c649c422f6208e4)), Role::World);
        assert_eq!(role(None, None), Role::Any);
        assert!(masks_radar([0.3229167, 0.0, 0.0, -0.97083336]));
        assert!(!masks_radar([0.3229167, 0.0, 0.0, 0.5]) && !masks_radar([f32::NAN; 4]));
        let whole = [0.0, 0.0, 3440.0, 1440.0];
        let usual = projection_for(INTERFACE);
        assert_eq!((usual[0], usual[5], usual[12..].to_vec()), (2.0 / 3840.0, -2.0 / 2160.0, vec![-1.0, 1.0, 0.0, 1.0]));
        assert!(for_another_size([3440, 1440], whole, &usual, INTERFACE));
        assert!(!for_another_size([3440, 1440], [0.0, 0.0, 3840.0, 2160.0], &usual, INTERFACE));
        // (Its own size: as it should be.)
        assert!(!for_another_size([3440, 1440], whole, &projection_for([3440, 1440]), INTERFACE));
        let shape = |width, height, format| Shape { dimension: 3, width, height, depth: 1, mips: 1, format, samples: 1, flags: 1 };
        assert!(is_radar(&shape(994, 624, 87)) && !is_radar(&shape(994, 624, 28)) && !is_radar(&shape(3840, 2160, 87)));
        assert!(is_interface(&shape(3840, 2160, 28)) && !is_interface(&shape(3440, 1440, 28)) && !is_interface(&shape(3840, 2160, 10)));
    }
}
