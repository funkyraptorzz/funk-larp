//! Self Radio scaffold (non-invasive): play the player's own music from a
//! `music\` folder beside the title while it runs.
//!
//! There is no host audio output backend in this build yet, so the actual
//! playback is a stub: the module still scans the folder, keeps the playlist
//! and its state, and answers the toggle / skip hotkeys, so a real backend
//! only has to fill in the mix and the track's clock. When the folder is
//! missing or empty the whole module is a graceful no-op: `tick` returns at
//! once and the hotkeys do nothing.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Toggle playback (default `F7`).
pub const TOGGLE_KEY: u8 = 0x76;
/// Skip to the next track (default `F8`).
pub const SKIP_KEY: u8 = 0x77;

const EXTENSIONS: [&str; 4] = ["wav", "mp3", "flac", "m4a"];

/// Whether `path` is a file Self Radio plays (by extension, case-insensitive).
pub fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The playable tracks of `dir`, in a stable order. A missing or unreadable
/// folder gives none, as does a folder with no supported files.
pub fn scan_dir(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut tracks: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && supported(p))
        .collect();
    tracks.sort();
    tracks
}

/// The playlist and its place in it. Playback starts on the first track as
/// soon as the playlist is non-empty; a later audio backend drives `advance`
/// from the track's clock and supplies the mix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    tracks: Vec<PathBuf>,
    index: usize,
    playing: bool,
}

impl Playlist {
    pub const fn empty() -> Self {
        Self { tracks: Vec::new(), index: 0, playing: false }
    }

    pub fn from_tracks(tracks: Vec<PathBuf>) -> Self {
        Self { playing: !tracks.is_empty(), tracks, index: 0 }
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Whether a track is actually playing (a non-empty playlist, not paused).
    pub fn playing(&self) -> bool {
        self.playing && !self.tracks.is_empty()
    }

    pub fn current(&self) -> Option<&Path> {
        self.tracks.get(self.index).map(PathBuf::as_path)
    }

    /// Toggle pause / resume; nothing without a track.
    pub fn toggle(&mut self) {
        if !self.tracks.is_empty() {
            self.playing = !self.playing;
        }
    }

    /// Skip to the next track (and stay playing). Nothing without a track.
    pub fn skip(&mut self) {
        if self.tracks.is_empty() {
            return;
        }
        self.advance();
        self.playing = true;
    }

    /// Advance to the next track, wrapping; used when a track ends.
    pub fn advance(&mut self) {
        if !self.tracks.is_empty() {
            self.index = (self.index + 1) % self.tracks.len();
        }
    }
}

static PLAYLIST: Mutex<Playlist> = Mutex::new(Playlist::empty());

struct Hotkeys {
    toggle_was_down: bool,
    skip_was_down: bool,
}

static HOTKEYS: Mutex<Hotkeys> = Mutex::new(Hotkeys { toggle_was_down: false, skip_was_down: false });

/// A key's press edge: down now and not down last call.
fn pressed(now_down: bool, was_down: &mut bool) -> bool {
    let edge = now_down && !*was_down;
    *was_down = now_down;
    edge
}

/// Whether each Self Radio key is held now.
fn key_states() -> (bool, bool) {
    #[cfg(windows)]
    {
        // SAFETY: plain Win32 queries, no pointers.
        let down = |vk| unsafe {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(i32::from(vk)) < 0
        };
        (down(TOGGLE_KEY), down(SKIP_KEY))
    }
    #[cfg(not(windows))]
    {
        (false, false)
    }
}

/// Load the playlist from `music_dir` (next to the title). Missing, empty, or
/// unreadable folders leave an empty playlist and the module off.
pub fn install(music_dir: &Path) {
    let tracks = scan_dir(music_dir);
    let playlist = Playlist::from_tracks(tracks);
    let count = playlist.len();
    if let Ok(mut held) = PLAYLIST.lock() {
        *held = playlist;
    }
    if count == 0 {
        tracing::debug!(dir = %music_dir.display(), "self radio: no music in the folder; off");
    } else {
        tracing::info!(dir = %music_dir.display(), tracks = count, "self radio: playlist loaded");
    }
}

/// Poll the hotkeys and step the playlist. Call once a frame on the game
/// thread. No-op when the playlist is empty.
pub fn tick() {
    if PLAYLIST.lock().map(|p| p.is_empty()).unwrap_or(true) {
        return;
    }
    let (toggle_down, skip_down) = key_states();
    let mut keys = HOTKEYS.lock().unwrap_or_else(|e| e.into_inner());
    let toggle_edge = pressed(toggle_down, &mut keys.toggle_was_down);
    let skip_edge = pressed(skip_down, &mut keys.skip_was_down);
    drop(keys);
    if !toggle_edge && !skip_edge {
        return;
    }
    let mut playlist = PLAYLIST.lock().unwrap_or_else(|e| e.into_inner());
    if skip_edge {
        playlist.skip();
        tracing::info!(track = %playlist.current().map_or("<none>".into(), |p| p.display().to_string()), "self radio: skip");
    } else if toggle_edge {
        playlist.toggle();
        tracing::info!(playing = playlist.playing(), "self radio: toggled");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_recognizes_the_four_extensions_case_insensitively() {
        for name in ["a.wav", "b.WAV", "c.mp3", "d.MP3", "e.flac", "f.Flac", "g.m4a", "h.M4A"] {
            assert!(supported(Path::new(name)), "{name}");
        }
        for name in ["a.ogg", "b.opus", "c.txt", "d", "e.wav.bak"] {
            assert!(!supported(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn scan_dir_collects_only_supported_files_in_order() {
        let dir = std::env::temp_dir().join("larp-self-radio-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["b.mp3", "a.wav", "c.txt", "d.flac", "sub.m4a", "e.ogg"] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let got = scan_dir(&dir);
        let names: Vec<String> = got.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["a.wav", "b.mp3", "d.flac", "sub.m4a"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_dir_of_a_missing_folder_is_empty() {
        assert!(scan_dir(Path::new("no-such-self-radio-folder")).is_empty());
    }

    #[test]
    fn playlist_is_a_noop_when_empty() {
        let mut empty = Playlist::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert!(!empty.playing());
        assert_eq!(empty.current(), None);
        empty.toggle();
        empty.skip();
        empty.advance();
        assert!(!empty.playing());
        assert_eq!(empty.current(), None);
    }

    #[test]
    fn playlist_starts_playing_and_skips_and_toggles() {
        let mut p = Playlist::from_tracks(vec![
            PathBuf::from("one.wav"),
            PathBuf::from("two.mp3"),
        ]);
        assert_eq!(p.len(), 2);
        assert!(p.playing());
        assert_eq!(p.current(), Some(Path::new("one.wav")));
        p.skip();
        assert_eq!(p.current(), Some(Path::new("two.mp3")));
        p.toggle();
        assert!(!p.playing());
        p.toggle();
        assert!(p.playing());
        p.advance();
        assert_eq!(p.current(), Some(Path::new("one.wav")));
    }

    #[test]
    fn press_edges_fire_once_per_key_down() {
        let mut was = false;
        assert!(!pressed(false, &mut was));
        assert!(pressed(true, &mut was));
        assert!(!pressed(true, &mut was));
        assert!(!pressed(false, &mut was));
        assert!(pressed(true, &mut was));
    }
}
