//! Remembers the launcher window's size and position between starts, in
//! `%LOCALAPPDATA%\funk-larp\launcher-window.json`. A saved place is used only
//! if it still overlaps a monitor, and is then clamped into that monitor's
//! work area, so an unplugged screen never leaves the window off-screen.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{PhysicalPosition, PhysicalSize, WebviewWindow, Window, WindowEvent};

pub const FILE: &str = "launcher-window.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

/// A monitor's work area (the screen without the taskbar), in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Its scale factor in percent (100 at 96 DPI).
    pub scale: u32,
}

/// The longest edge a saved window may have; anything larger is a damaged file.
const MAX_EDGE: u32 = 16_384;

fn overlap(pos: i32, len: u32, start: i32, size: u32) -> i64 {
    let end = (i64::from(pos) + i64::from(len)).min(i64::from(start) + i64::from(size));
    (end - i64::from(pos).max(i64::from(start))).max(0)
}

impl Placement {
    /// Where to put the window on these monitors, or `None` to let it centre.
    /// `min` is the window's logical minimum size.
    pub fn fit(self, areas: &[Area], min: (u32, u32)) -> Option<Placement> {
        if self.width == 0 || self.height == 0 || self.width > MAX_EDGE || self.height > MAX_EDGE {
            return None;
        }
        let (covered, area) = areas
            .iter()
            .map(|a| (overlap(self.x, self.width, a.x, a.width) * overlap(self.y, self.height, a.y, a.height), a))
            .max_by_key(|(covered, _)| *covered)?;
        if covered == 0 || area.width == 0 || area.height == 0 {
            return None;
        }
        let axis = |pos: i32, len: u32, start: i32, size: u32, min: u32| {
            let min = (u64::from(min) * u64::from(area.scale.max(100)) / 100) as u32;
            let len = len.max(min).min(size);
            let last = i64::from(start) + i64::from(size - len);
            (i64::from(pos).clamp(i64::from(start), last) as i32, len)
        };
        let (x, width) = axis(self.x, self.width, area.x, area.width, min.0);
        let (y, height) = axis(self.y, self.height, area.y, area.height, min.1);
        Some(Placement { x, y, width, height, ..self })
    }
}

pub fn read(dir: &Path) -> Option<Placement> {
    serde_json::from_slice(&fs::read(dir.join(FILE)).ok()?).ok()
}

pub fn write(dir: &Path, placement: &Placement) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(placement).map_err(|e| e.to_string())?;
    crate::config::write_atomic(&dir.join(FILE), &bytes)
}

fn areas(window: &WebviewWindow) -> Vec<Area> {
    window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let work = m.work_area();
            Area {
                x: work.position.x,
                y: work.position.y,
                width: work.size.width,
                height: work.size.height,
                scale: (m.scale_factor() * 100.0).round() as u32,
            }
        })
        .collect()
}

/// Puts a new (still hidden) window where it was last time, then shows it.
pub fn restore(window: &WebviewWindow, dir: &Path, min: (u32, u32)) {
    if let Some(p) = read(dir).and_then(|p| p.fit(&areas(window), min)) {
        let _ = window.set_size(PhysicalSize::new(p.width, p.height));
        let _ = window.set_position(PhysicalPosition::new(p.x, p.y));
        if p.maximized {
            let _ = window.maximize();
        }
    }
    let _ = window.show();
}

/// The last normal (not maximized or minimized) place seen.
#[derive(Default)]
pub struct Tracker(Mutex<Option<Placement>>);

impl Tracker {
    /// Follows moves and resizes, and writes the place when the window closes.
    pub fn event(&self, window: &Window, event: &WindowEvent, dir: &Path) {
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                if window.is_minimized().unwrap_or(true) || window.is_maximized().unwrap_or(true) {
                    return;
                }
                if let (Ok(pos), Ok(size)) = (window.outer_position(), window.inner_size())
                    && size.width > 0
                    && size.height > 0
                {
                    *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Placement {
                        x: pos.x,
                        y: pos.y,
                        width: size.width,
                        height: size.height,
                        maximized: false,
                    });
                }
            }
            WindowEvent::CloseRequested { .. } => {
                let last = *self.0.lock().unwrap_or_else(|e| e.into_inner());
                // The normal place is kept under a maximized window, so un-maximizing later lands there.
                if let Some(mut p) = last.or_else(|| read(dir)) {
                    p.maximized = window.is_maximized().unwrap_or(false);
                    let _ = write(dir, &p);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    const MIN: (u32, u32) = (720, 520);
    const SAVED: Placement = Placement { x: 100, y: 80, width: 1180, height: 760, maximized: false };

    fn screen(x: i32, width: u32) -> Area {
        Area { x, y: 0, width, height: 1040, scale: 100 }
    }

    #[test]
    fn a_place_on_a_present_monitor_is_kept() {
        assert_eq!(SAVED.fit(&[screen(0, 1920)], MIN), Some(SAVED));
        let left = Placement { x: -2000, ..SAVED };
        assert_eq!(left.fit(&[screen(0, 1920), screen(-2560, 2560)], MIN), Some(left));
    }

    #[test]
    fn a_place_hanging_off_the_edge_is_pulled_back_in() {
        let off = Placement { x: 1500, y: 900, ..SAVED };
        assert_eq!(off.fit(&[screen(0, 1920)], MIN), Some(Placement { x: 740, y: 280, ..SAVED }));
        let huge = Placement { width: 4000, height: 3000, ..SAVED };
        assert_eq!(
            huge.fit(&[screen(0, 1920)], MIN),
            Some(Placement { x: 0, y: 0, width: 1920, height: 1040, ..SAVED })
        );
    }

    #[test]
    fn the_minimum_size_follows_the_monitor_scale() {
        let small = Placement { width: 500, height: 400, ..SAVED };
        let scaled = Area { scale: 150, ..screen(0, 2560) };
        assert_eq!(small.fit(&[scaled], MIN), Some(Placement { width: 1080, height: 780, ..SAVED }));
    }

    #[test]
    fn unplugged_monitors_and_damaged_files_fall_back_to_centred() {
        let gone = Placement { x: 4000, ..SAVED };
        assert_eq!(gone.fit(&[screen(0, 1920)], MIN), None);
        assert_eq!(SAVED.fit(&[], MIN), None);
        for bad in [
            Placement { width: 0, ..SAVED },
            Placement { height: u32::MAX, ..SAVED },
            Placement { x: i32::MAX, ..SAVED },
            Placement { x: i32::MIN, ..SAVED },
        ] {
            assert_eq!(bad.fit(&[screen(0, 1920)], MIN), None, "{bad:?}");
        }
    }

    #[test]
    fn the_file_round_trips_and_a_damaged_one_reads_as_nothing() {
        let dir = TempDir::new("window");
        assert_eq!(read(dir.path()), None);
        let p = Placement { maximized: true, ..SAVED };
        write(dir.path(), &p).unwrap();
        assert_eq!(read(dir.path()), Some(p));
        fs::write(dir.path().join(FILE), "{broken").unwrap();
        assert_eq!(read(dir.path()), None);
        fs::write(dir.path().join(FILE), r#"{"x":1,"y":2,"width":900,"height":600}"#).unwrap();
        assert_eq!(read(dir.path()), Some(Placement { x: 1, y: 2, width: 900, height: 600, maximized: false }));
    }
}
