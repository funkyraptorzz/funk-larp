//! The black bars of film scenes, for frame generation.
//!
//! In such a scene the engine's last draw into its picture covers less than all of it: its scissor leaves out as many rows above as below. Frame
//! generation moves what is in a picture, and would pull what lies at the edge of a bar into it. So the bars go with the interface, which stays where it
//! is (`screen.rs`, and `alone` in `shaders/screen.hlsl`).
//!
//! From Fidelity's `hudless.rs` (GPL-3.0-or-later; LarpCity #2061, by SophieTheDoe and kowalskies).
use std::sync::Mutex;

use super::submit::lock;

/// Left, top, right, bottom.
type Scissor = [i32; 4];

/// The scissors of that draw, by the number of the texture it went to, since that was last shown. (`None`: several, and not the same.)
static DRAWN: Mutex<Vec<(u32, Option<Scissor>)>> = Mutex::new(Vec::new());
/// The engine has two pictures that it shows in turn. (Some are never shown: it makes them anew now and then.)
const PICTURES: usize = 4;

/// That draw goes to the texture with this number.
pub(super) fn drawn(picture: u32, scissor: Scissor) {
    remember(&mut lock(&DRAWN), picture, scissor);
}

fn remember(drawn: &mut Vec<(u32, Option<Scissor>)>, picture: u32, scissor: Scissor) {
    if let Some((_, was)) = drawn.iter_mut().find(|(of, _)| *of == picture) {
        *was = was.filter(|was| *was == scissor);
        return;
    }
    if drawn.len() == PICTURES {
        drawn.remove(0);
    }
    drawn.push((picture, Some(scissor)));
}

/// The rows of the texture with this number that the film has, the first and the one behind the last. It is shown now. `None`: it is no film with bars.
pub(super) fn rows(picture: u32, size: [u32; 2]) -> Option<[u32; 2]> {
    take(&mut lock(&DRAWN), picture, size)
}

fn take(drawn: &mut Vec<(u32, Option<Scissor>)>, picture: u32, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
    let at = drawn.iter().position(|(of, _)| *of == picture)?;
    let [left, top, right, bottom] = drawn.swap_remove(at).1?;
    if width == 0 || left != 0 || right != i32::try_from(width).ok()? || top < 1 || bottom <= top {
        return None;
    }
    let (above, end) = (top as u32, bottom as u32);
    let below = height.checked_sub(end)?;
    // (As wide as the picture, both bars alike, and neither more than three tenths of it.)
    (below > 0 && above.abs_diff(below) <= 2 && above.max(below) <= height.saturating_mul(3) / 10).then_some([above, end])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILM: Scissor = [0, 104, 3840, 2056];
    const SIZE: [u32; 2] = [3840, 2160];

    #[test]
    fn only_two_bars_that_are_alike_are_a_films() {
        for (scissor, rows) in [
            (FILM, Some([104, 2056])),
            ([0, 102, 3840, 2056], Some([102, 2056])),
            ([0, 101, 3840, 2056], None),
            ([0, 0, 3840, 2160], None),
            ([1, 104, 3840, 2056], None),
            ([0, 104, 3839, 2056], None),
            ([0, 1, 3840, 2160], None),
            ([0, -1, 3840, 2056], None),
            ([0, 104, 3840, 2161], None),
            ([0, 700, 3840, 1460], None),
            ([0, 104, 3840, 104], None),
        ] {
            let mut drawn = Vec::new();
            remember(&mut drawn, 1, scissor);
            assert_eq!(take(&mut drawn, 1, SIZE), rows, "{scissor:?}");
            assert!(drawn.is_empty());
        }
        // A picture wider than 16:9 may have them too.
        let mut drawn = Vec::new();
        remember(&mut drawn, 1, [0, 97, 3440, 1343]);
        assert_eq!(take(&mut drawn, 1, [3440, 1440]), Some([97, 1343]));
    }

    #[test]
    fn every_picture_has_its_own_and_has_it_once() {
        let mut drawn = Vec::new();
        let other = [0, 106, 3840, 2054];
        for (picture, scissor) in [(1, FILM), (1, FILM), (2, FILM), (2, other), (2, FILM), (3, other)] {
            remember(&mut drawn, picture, scissor);
        }
        assert_eq!([1, 2, 3, 4].map(|picture| take(&mut drawn, picture, SIZE)), [Some([104, 2056]), None, Some([106, 2054]), None]);
        assert_eq!(take(&mut drawn, 1, SIZE), None);
        // Those nobody shows make room.
        (10..20).for_each(|picture| remember(&mut drawn, picture, FILM));
        assert_eq!((drawn.len(), drawn[0].0), (PICTURES, 16));
    }
}
