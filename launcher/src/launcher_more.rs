//! `Launcher`'s side of `crate::more`: the rows that are made from the files, their choices and what a choice writes, the
//! player's own presets (profiles), the copies of the saves, this PC's lines and the runs. (Fidelity-Enhance's, after the
//! launcher of bandaid-enhance.)

use std::path::PathBuf;
use std::time::Instant;

use crate::game;
use crate::gpumem;
use crate::heap;
use crate::ini::{self, Place};
use crate::launcher::{Ask, Control, DwmVram, FOLDER_KEYS, Heap, Item, Job, Launcher, ModEntry, PAGES, Row, Tone, capital, page, short, style_of};
use crate::more::{self, KEY_OPTIONS};
use crate::presets;

/// How long a button that asks for a second click waits for it.
const CONFIRM_FOR: f64 = 4.0;

/// Switches for playing that have a name of their own here.
const NAMES: &[(&str, &str)] = &[
    ("LARP_GAME_LANGUAGE", "Language of the game"),
    ("LARP_VSYNC", "Wait for the screen (VSync)"),
    ("LARP_ANISO", "Texture filtering"),
    ("LARP_WATER_DISTURBER_ORDER", "Ripples in order"),
    ("LARP_RT_PREFER_STATIC_TRACE", "Ray structures that are fast to trace"),
    ("LARP_SUN_TILES", "Sun shadows without dark squares"),
    ("LARP_HAIR_TILE_SHADOWS", "Hair shadowed in the sun"),
    ("LARP_RT_ROOM", "Ultra's room for ray structures"),
    ("LARP_FAST_MULTIPLY", "Plain multiplications (experimental)"),
    ("LARP_STEADY_CONSTANTS", "Steady constants (NVIDIA)"),
    ("LARP_WINDOW_FENCE", "Steady windows far away"),
    ("LARP_PROBE_WORDS", "Light for every probe (GI Ultra)"),
    ("LARP_VIEW_LIMIT", "No texture behind the end of the list"),
    ("LARP_WEATHER_FIX", "Weather by the seasons"),
    ("LARP_RAIN_FIX", "Rain between missions"),
    ("LARP_PARACHUTE_GUARD", "Guard for the parachute mission"),
    ("LARP_WIDE_MAP", "Map on a wide screen"),
    ("LARP_DUALSENSE", "PlayStation pads"),
    ("LARP_DARK_TITLE", "Dark title bar"),
    ("LARP_IME_DETACH", "Keep input methods out of the game"),
];

/// Values of a switch that are offered besides what its document quotes, and what is shown for them.
const OFFERED: &[(&str, &[(&str, &str)])] = &[
    ("LARP_ANISO", &[("", "16x"), ("8", "8x"), ("4", "4x"), ("2", "2x"), ("0", "Off")]),
    ("LARP_WATER_DISTURBER_ORDER", &[("", "On"), ("0", "Off"), ("probe", "Off, and counted")]),
    ("LARP_WIDE_MAP", &[("", "Ordinary"), ("interface", "By the interface")]),
    ("LARP_STEADY_CONSTANTS", &[("", "On NVIDIA cards"), ("1", "On every card"), ("0", "Off")]),
    ("LARP_RT_ROOM", &[("", "From 10 GB on"), ("1", "On every card"), ("0", "Off")]),
    ("LARP_DARK_TITLE", &[("", "As Windows"), ("1", "On"), ("0", "Off")]),
    (
        "LARP_GAME_LANGUAGE",
        &[
            ("", "Windows' language"),
            ("en-US", "English"),
            ("de-DE", "Deutsch"),
            ("fr-FR", "Français"),
            ("it-IT", "Italiano"),
            ("es-ES", "Español"),
            ("es-MX", "Español (México)"),
            ("pt-BR", "Português (Brasil)"),
            ("pl-PL", "Polski"),
            ("ru-RU", "Русский"),
            ("ja-JP", "Japanese"),
            ("ko-KR", "Korean"),
            ("zh-CN", "Chinese (simplified)"),
            ("zh-TW", "Chinese (traditional)"),
        ],
    ),
];

/// Switches that are not the matter of a preset: where the player's things are, and what they own.
const NOT_OF_PRESETS: [&str; 5] = ["LARP_DATA_DIR", "LARP_CACHE_DIR", crate::launcher::FIDELITY, "LARP_GAME_DIR", "LARP_OWNED"];

/// Actionable "This PC" warnings checked on interactive startup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PcWarnings {
    pub heap_low: bool,
    pub dwm_vram_high: bool,
    pub items: Vec<String>,
}

impl PcWarnings {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Names in a sentence, each once.
fn listed(names: &[&str]) -> String {
    let mut all: Vec<&str> = Vec::new();
    for name in names {
        if !all.contains(name) {
            all.push(name);
        }
    }
    match all.len() {
        0..=5 => all.join(", "),
        n => format!("{} and {} more", all[..4].join(", "), n - 4),
    }
}

impl Launcher {
    // ---- where things are ------------------------------------------------------------------------------------

    /// The launcher's own folder of state, runs, their logs and the copies of the saves.
    pub fn data_dir(&self) -> PathBuf {
        self.paths.root.join("launcher-data")
    }

    fn profiles_dir(&self) -> PathBuf {
        self.paths.root.join("profiles")
    }

    /// The bindings.ini that the game reads (`crates\hustler-input\src\mnk.rs`, `resolve_bindings_path`), if there is one.
    pub(crate) fn bindings(&self) -> Option<PathBuf> {
        if let Some(named) = self.env_value("LARP_MNK_BINDINGS") {
            return Some(self.under_root(named)).filter(|file| file.is_file());
        }
        let data = self.folder_path(1).map(|dir| dir.join("larp"));
        [Some(self.paths.root.clone()), Some(self.paths.bin.clone()), data].into_iter().flatten().map(|dir| dir.join("bindings.ini")).find(|file| file.is_file())
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        self.folder_path(0)
    }

    // ---- loading ---------------------------------------------------------------------------------------------

    /// The launcher's state, the files' rows, this PC's lines.
    pub fn more_load(&mut self) {
        for (key, value) in more::pairs(&self.data_dir().join("state.ini")) {
            match key.as_str() {
                "include_keys" => self.include_keys = value == "on",
                "auto_backup" => self.auto_backup = value != "off",
                "skip_intro" => self.skip_intro = value != "off",
                "profile" if !value.is_empty() => self.profile = Some(value),
                "console" => self.series_s = value == "s",
                "made_from" if !value.is_empty() => self.made_from = Some(value),
                _ => {}
            }
        }
        self.look_at_library();
        self.more_reload();
        self.look_at_pc();
    }

    fn look_at_pc(&mut self) {
        self.pc = Some(more::pc(&self.cache_dir().unwrap_or_else(|| self.paths.root.clone())));
    }

    /// Actionable "This PC" warnings (low NVIDIA shader heap, missing VC++ runtime, HAGS off, low RAM/pagefile, etc.).
    pub fn pc_warnings(&self) -> PcWarnings {
        let mut out = PcWarnings::default();
        let Some(pc) = &self.pc else { return out };
        if pc.nvidia.is_some() {
            if let Heap::Room(room) = self.heap {
                if !room.is_enough() {
                    out.heap_low = true;
                    out.items.push(format!(
                        "NVIDIA shader heap is only {} (should be {}) \u{2014} the game can crash with so little.",
                        heap::size(room.has).replace(' ', "\u{a0}"),
                        heap::size(room.wants).replace(' ', "\u{a0}"),
                    ));
                }
            }
        }
        if let DwmVram::Mb(mb) = self.dwm_vram {
            if mb >= gpumem::STUCK_DWM_MB {
                out.dwm_vram_high = true;
                out.items.push(format!(
                    "Windows desktop (dwm.exe) is holding {mb} MB of stuck VRAM \u{2014} freeing it gives the game more GPU memory."
                ));
            }
        }
        if !pc.runtime && !self.paths.bin.join("vcruntime140.dll").is_file() {
            out.items.push("Microsoft Visual C++ 2015\u{2013}2022 Redistributable (x64) is missing.".into());
        }
        if let Some(why) = self.processor() {
            out.items.push(format!("{}.", capital(why)));
        }
        if (1..26_100).contains(&pc.build) {
            out.items.push(format!("{} is below Windows 11 24H2 (build 26100).", pc.windows));
        }
        if pc.hags == Some(false) {
            out.items.push("Hardware-accelerated GPU scheduling is Off (required for Frame Generation).".into());
        }
        if (1..15_000).contains(&pc.ram_mb) {
            out.items.push(format!("System RAM is {:.0} GB (under 16 GB \u{2014} game may not start).", pc.ram_mb as f64 / 1024.0));
        }
        if (1..47_000).contains(&pc.commit_mb) {
            out.items.push(format!(
                "Memory + page file is {:.0} GB (48 GB+ recommended \u{2014} let Windows manage the page file).",
                pc.commit_mb as f64 / 1024.0
            ));
        }
        if pc.disk_free_gb > 0.0 && pc.disk_free_gb < 20.0 {
            out.items.push(format!("Only {:.0} GB free on the cache drive (20 GB+ recommended).", pc.disk_free_gb));
        }
        out
    }

    /// The files' rows read again (settings.ini, env.ini, profiles, runs).
    pub fn more_reload(&mut self) {
        self.env_now = more::env_values(&self.paths.env);
        self.somebody_plays();
        self.game_rows = self.read_game_rows();
        self.fold();
        // Those of env.ini first (what has a row of its own by another name is not one more), then what else there is for
        // who plays.
        let own = |name: &str| ["LARP_OWNED", "LARP_DATA_DIR", "LARP_CACHE_DIR", "LARP_CONSOLE"].contains(&name);
        let mut rows: Vec<more::SwitchRow> = Vec::new();
        for (name, value) in self.env_now.iter().filter(|(name, _)| !own(name)) {
            if rows.iter().any(|r| r.name == name) {
                continue;
            }
            rows.push(more::documented().iter().find(|r| r.name == name).cloned().unwrap_or_else(|| more::SwitchRow {
                name: more::intern(name),
                values: Some(value.clone()).filter(|value| !value.is_empty()).into_iter().collect(),
                about: "a line of env.ini; not one of the documented switches".into(),
                playing: false,
            }));
        }
        let offered = |r: &&more::SwitchRow| r.playing && !ini::has_row(r.name) && (!r.values.is_empty() || OFFERED.iter().any(|o| o.0 == r.name));
        let set = rows.len();
        rows.extend(more::documented().iter().filter(offered).filter(|r| self.env_now.iter().all(|(name, _)| name != r.name)).cloned());
        rows[set..].sort_by_key(|r| NAMES.iter().position(|n| n.0 == r.name).unwrap_or(NAMES.len()));
        self.switch_rows = rows;
        self.profiles = more::profile_names(&self.profiles_dir());
        self.runs = more::runs(&self.data_dir().join("runs.txt"));
        self.refresh_mods();
    }

    /// Scans `mods\` and `bin\mods\` for native `.dll` / `.asi` mods (and `.disabled` toggled-off mods).
    pub fn refresh_mods(&mut self) {
        let mut found: Vec<ModEntry> = Vec::new();
        let dirs = [
            (self.paths.root.join("mods"), false),
            (self.paths.bin.join("mods"), true),
        ];
        for (dir, in_bin) in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let Some(fname) = path.file_name().and_then(|n| n.to_str()) else { continue };
                let lower = fname.to_ascii_lowercase();
                let (name, enabled) = if lower.ends_with(".dll") || lower.ends_with(".asi") {
                    (fname.to_owned(), true)
                } else if lower.ends_with(".dll.disabled") || lower.ends_with(".asi.disabled") {
                    let stripped = &fname[..fname.len() - ".disabled".len()];
                    (stripped.to_owned(), false)
                } else {
                    continue;
                };
                found.push(ModEntry { name, path, enabled, in_bin });
            }
        }
        found.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()).then_with(|| a.in_bin.cmp(&b.in_bin)));
        self.mods = found;
    }

    /// Enables or disables a mod by renaming `.dll`/`.asi` <-> `.disabled`.
    fn toggle_mod(&mut self, index: usize) {
        if !self.writable() {
            return;
        }
        let Some(entry) = self.mods.get(index).cloned() else { return };
        let target = if entry.enabled {
            let mut os = entry.path.as_os_str().to_os_string();
            os.push(".disabled");
            PathBuf::from(os)
        } else {
            entry.path.with_file_name(&entry.name)
        };
        match std::fs::rename(&entry.path, &target) {
            Ok(()) => {
                let state = if entry.enabled { "disabled" } else { "enabled" };
                self.set_note(format!("{} {state}.", entry.name), Tone::Now);
                self.refresh_mods();
            }
            Err(e) => self.set_note(format!("Could not toggle {}: {e}", entry.name), Tone::Fixed),
        }
    }

    /// The game's settings: those with a row first (`game::ROWS`), in its order, then all others.
    fn read_game_rows(&self) -> Vec<more::GameRow> {
        let file = self.settings_ini().map(|p| more::read_settings(&p)).unwrap_or_default();
        let row = |key: &'static str, label: &'static str, about: &'static str| more::GameRow {
            key,
            label,
            about,
            values: game::values(key),
            value: file.iter().find(|r| r.0 == key).map_or_else(|| "default".to_owned(), |r| r.1.clone()),
            usual: game::usual(key),
        };
        let own = game::ROWS.iter().map(|r| row(r.key, r.label, r.about));
        own.chain(game::others().map(|s| row(s.key, s.label, s.about))).collect()
    }

    fn game_row(&self, key: &str) -> Option<&more::GameRow> {
        self.game_rows.iter().find(|r| r.key == key)
    }

    /// The value the game's setting `key` has in settings.ini.
    fn game_value(&self, key: &str) -> &str {
        self.game_row(key).map_or("default", |r| r.value.as_str())
    }

    /// What changes with the game's setting `key` set to `to`: with ray-traced shadows turned to Full, the settings of
    /// `game::WITH_FULL`; turned from Full again, those that still have that value go back to what they were (the
    /// default, when Full is from an earlier start).
    fn with_full(&mut self, key: &str, to: &str) -> Vec<(&'static str, String)> {
        let full = to == "full";
        if full == (self.game_value(key) == "full") {
            return Vec::new();
        }
        let mut also = Vec::new();
        for &(_, k, value) in game::WITH_FULL.iter().filter(|w| w.0 == key) {
            let now = self.game_value(k).to_owned();
            let before = self.before_full.iter().position(|b| b.0 == k).map(|at| self.before_full.swap_remove(at).1);
            let next = if full {
                self.before_full.push((k, now.clone()));
                value.to_owned()
            } else if now == value {
                before.unwrap_or_else(|| "default".to_owned())
            } else {
                now.clone()
            };
            if next != now {
                also.push((k, next));
            }
        }
        also
    }

    /// A line of env.ini that counts over a row's own file: which switch.
    pub(crate) fn counts_over(&self, item: Item) -> Option<&'static str> {
        let set = |name: &&'static str| self.env_value(name).is_some();
        match item {
            Item::Extra(i) => ini::switches_of(ini::EXTRAS[i].key).into_iter().find(set),
            Item::GameSet(i) => game::setting(self.game_rows.get(usize::from(i))?.key)?.env.filter(set),
            _ => None,
        }
    }

    /// One place for each choice. What an options.ini of Fidelity's launcher says of a setting goes into settings.ini, what
    /// it says of the mouse into bindings.ini, and so does a switch of env.ini that a row stands for: as a switch it would
    /// count over the F10 menu, which could not change it any more. What Fidelity's menu kept in a file of its own goes into
    /// options.ini. All of them were in force before, so they are written over what they go into. The switches that a package of
    /// Fidelity's came with (play-set.txt) count least: what has no row of them goes into env.ini.
    fn fold(&mut self) {
        let Some(settings) = self.settings_ini().filter(|file| file.is_file()) else { return };
        if self.read_only || self.playing || matches!(self.job, Some((Job::Settle, _))) {
            return;
        }
        let mut set: Vec<(&'static str, String)> = Vec::new();
        let mut keys: Vec<(&'static str, String)> = Vec::new();
        let mut options: Vec<(&'static str, String)> = Vec::new();
        let mut names: Vec<&'static str> = Vec::new();
        let package = [&self.paths.root, &self.paths.bin].map(|dir| dir.join("play-set.txt")).into_iter().find(|file| file.is_file());
        let of_package = package.as_ref().filter(|_| !self.ini.get("play_set").eq_ignore_ascii_case("off")).map(|file| more::env_values(file)).unwrap_or_default();
        let mut rest: Vec<&(String, String)> = Vec::new();
        let unsaid = |key: &str| self.ini.get(key).eq_ignore_ascii_case(ini::default_of(key));
        for of in &of_package {
            match ini::owned(&of.0, &of.1) {
                Some((Place::Setting(key), value)) => set.push((key, value)),
                Some((Place::Option(key), value)) if unsaid(key) => options.push((key, value)),
                Some((Place::Option(_), _)) => {}
                None => rest.push(of),
            }
        }
        let said = |name: &str| ini::EXTRAS.iter().any(|e| !unsaid(e.key) && ini::switches_of(e.key).contains(&name));
        rest.retain(|(name, _)| !said(name) && self.env_now.iter().all(|(known, _)| known != name));
        if self.ini.is_old() {
            match self.ini.renew() {
                Ok(others) => {
                    let others_set: Vec<_> = others.iter().flat_map(|(key, value)| ini::moved(key, value)).collect();
                    set.retain(|s| others_set.iter().all(|other| other.0 != s.0));
                    set.extend(others_set);
                    keys.extend(others.iter().filter_map(|(key, value)| ini::moved_key(key, value)));
                }
                Err(e) => {
                    self.set_note(format!("options.ini not written: {e}"), Tone::Fixed);
                    return;
                }
            }
        }
        let mut gone: Vec<String> = Vec::new();
        for (name, value) in &self.env_now {
            match ini::owned(name, value) {
                Some((Place::Setting(key), value)) => {
                    set.retain(|s| s.0 != key);
                    set.push((key, value));
                }
                Some((Place::Option(key), value)) => {
                    options.retain(|o| o.0 != key);
                    options.push((key, value));
                }
                None if name == "LARP_CONSOLE" => {
                    self.series_s = value.eq_ignore_ascii_case("series-s");
                    names.push("the console");
                }
                None => continue,
            }
            gone.push(name.clone());
        }
        // (Only what its lines say without another switch: a row that shows nothing of it would not be true.)
        let menu = settings.with_file_name("menu_style.ini");
        let of_menu: Vec<_> = ["stretch", "stream_budget"].into_iter().filter_map(|key| Some((key, more::value_in(&menu, key)?))).collect();
        for (key, value) in &of_menu {
            let said = if *key == "stretch" { if value == "1" { "on" } else { "off" } } else { &**value };
            let free = self.ini.get(key).eq_ignore_ascii_case(ini::default_of(key)) && options.iter().all(|o| o.0 != *key);
            if free && !said.eq_ignore_ascii_case(ini::default_of(key)) && ini::check(key, said).is_none() {
                options.push((key, said.to_owned()));
            }
        }
        set.retain(|(key, value)| self.game_value(key) != value);
        keys.retain(|(key, value)| self.bindings().is_some_and(|file| more::value_in(&file, key).as_ref() != Some(value)));
        if set.is_empty() && keys.is_empty() && options.is_empty() && gone.is_empty() && of_menu.is_empty() && package.is_none() {
            return;
        }
        let mut trouble = None;
        if !set.is_empty() {
            let all: Vec<(&str, String)> = set.iter().map(|(key, value)| (*key, value.clone())).collect();
            trouble = trouble.or(more::write_settings(&settings, &all, false).err().map(|e| format!("settings.ini not written: {e}")));
        }
        if !options.is_empty() {
            let all: Vec<(&str, &str)> = options.iter().map(|(key, value)| (*key, &**value)).collect();
            trouble = trouble.or(self.ini.set_all(&all).err().map(|e| format!("options.ini not written: {e}")));
        }
        if let Some(file) = self.bindings() {
            for (key, value) in &keys {
                trouble = trouble.or(more::set_line(&file, key, Some(value)).err().map(|e| format!("bindings.ini not written: {e}")));
            }
        }
        for (name, value) in rest {
            trouble = trouble.or(more::set_line(&self.paths.env, name, Some(value)).err().map(|e| format!("env.ini not written: {e}")));
        }
        if let Some(trouble) = trouble {
            // (The lines they came from stay, and count.)
            self.set_note(trouble, Tone::Fixed);
            return;
        }
        if let Some(file) = &package {
            let _ = std::fs::rename(file, file.with_file_name("play-set.txt.before-launcher"));
        }
        for (key, _) in &of_menu {
            let _ = more::set_line(&menu, key, None);
        }
        for name in &gone {
            let _ = more::set_line(&self.paths.env, name, None);
        }
        names.extend(set.iter().map(|(key, _)| self.game_row(key).map_or(*key, |r| r.label)));
        names.extend(options.iter().map(|(key, _)| ini::extra(key).map_or(*key, |e| e.label)));
        names.extend(keys.iter().map(|(key, _)| KEY_OPTIONS.iter().find(|of| of.name == *key).map_or(*key, |of| of.label)));
        // (A line may have said what its row said already: it is gone, and nothing is different.)
        let text = if names.is_empty() { None } else { Some(format!("Moved to their rows: {}.", listed(&names))) };
        let console = names.contains(&"the console");
        self.env_now = more::env_values(&self.paths.env);
        self.game_rows = self.read_game_rows();
        if console {
            self.save_state();
        }
        if let Some(text) = text {
            self.set_note(text, Tone::Now);
        }
    }

    pub(crate) fn save_state(&self) {
        if self.read_only {
            return;
        }
        let on = |is: bool| if is { "on" } else { "off" };
        let _ = std::fs::create_dir_all(self.data_dir());
        let text = format!(
            "console = {}\r\nskip_intro = {}\r\ninclude_keys = {}\r\nauto_backup = {}\r\nprofile = {}\r\nmade_from = {}\r\n",
            if self.series_s { 's' } else { 'x' },
            on(self.skip_intro),
            on(self.include_keys),
            on(self.auto_backup),
            self.profile.as_deref().unwrap_or_default(),
            self.made_from.as_deref().unwrap_or_default(),
        );
        let _ = more::replace(&self.data_dir().join("state.ini"), text.as_bytes());
    }

    // ---- the pages' rows -------------------------------------------------------------------------------------

    /// A page's rows in sections: its own (`PAGES`), with those made from the files.
    pub fn page_groups(&self, name: &str) -> Vec<(&'static str, Vec<Item>)> {
        let n16 = |n: usize| n.min(u16::MAX as usize) as u16;
        let own = || PAGES[page(name)].groups.iter().map(|(title, items)| (*title, items.to_vec()));
        let mut g: Vec<(&'static str, Vec<Item>)> = match name {
            "PRESETS" => {
                let mut mine: Vec<Item> = (0..self.profiles.len()).map(|i| Item::Profile(n16(i))).collect();
                mine.push(Item::ProfileNew);
                if self.profile.is_some() {
                    mine.extend([Item::ProfileSave, Item::ProfileRename, Item::ProfileDelete]);
                }
                mine.extend([Item::ProfileKeys, Item::ProfilesFolder]);
                vec![
                    ("Presets", (0..presets::FULL).map(Item::Preset).collect()),
                    ("For less graphics memory", (presets::FULL..presets::PRESETS.len()).map(Item::Preset).collect()),
                    ("Your presets", mine),
                ]
            }
            "MODS" => {
                let installed: Vec<Item> = (0..self.mods.len()).map(|i| Item::Mod(n16(i))).collect();
                own().chain([("Installed mods", installed)]).collect()
            }
            "GRAPHICS" => {
                let changed = self.game_rows.iter().enumerate().skip(game::ROWS.len()).filter(|(_, r)| !r.is_default()).map(|(i, _)| Item::GameSet(n16(i)));
                own().chain([("Others changed in F10", changed.collect())]).collect()
            }
            "ADVANCED" => {
                let set = self.switch_rows.iter().take_while(|r| self.env_now.iter().any(|(name, _)| name == r.name)).count();
                let rows = |range: std::ops::Range<usize>| range.map(|i| Item::Switch(n16(i))).collect::<Vec<_>>();
                [("Switches in env.ini", rows(0..set))].into_iter().chain(own()).chain([("More switches", rows(set..self.switch_rows.len()))]).collect()
            }
            "THIS PC" => {
                let mut all: Vec<Item> = (0..9).map(Item::Pc).collect();
                if self.pc.as_ref().is_some_and(|pc| pc.nvidia.is_some()) {
                    // (After the card and its memory.)
                    all.insert(2, Item::Heap);
                    all.insert(3, Item::FreeVram);
                } else {
                    all.insert(2, Item::FreeVram);
                }
                vec![("This PC", all)]
            }
            "RUNS" => vec![("Last runs", (0..self.runs.len()).map(|i| Item::Run(n16(i))).collect())],
            _ => own().collect(),
        };
        g.retain(|(_, items)| !items.is_empty());
        g
    }

    /// A choice row's key and values: what its file has, and what is shown.
    pub(crate) fn more_choices(&self, item: Item) -> Option<(&'static str, Vec<(String, String)>)> {
        let pair = |v: &(&str, &str)| (v.0.to_owned(), v.1.to_owned());
        Some(match item {
            Item::GameSet(i) => {
                let r = self.game_rows.get(usize::from(i))?;
                let shown = |v: &&'static str| ((*v).to_owned(), game::shown(r.key, v));
                // (Its row has a place to type any number.)
                let values = if r.key == "frame_rate" { ["default", "uncapped"].iter().map(shown).collect() } else { r.values.iter().map(shown).collect() };
                (r.key, values)
            }
            Item::Switch(i) => {
                let r = self.switch_rows.get(usize::from(i))?;
                let documented = more::documented().iter().any(|d| d.name == r.name);
                let values = match (OFFERED.iter().find(|o| o.0 == r.name), &r.values[..]) {
                    (Some((_, all)), _) => all.iter().map(pair).collect(),
                    (None, [one]) if documented && one == "1" => vec![pair(&("", "Off")), pair(&("1", "On"))],
                    (None, [none]) if documented && none == "0" => vec![pair(&("", "On")), pair(&("0", "Off"))],
                    (None, all) => std::iter::once((String::new(), "Not set".to_owned())).chain(all.iter().map(|v| (v.clone(), v.clone()))).collect(),
                };
                (r.name, values)
            }
            Item::KeyOption(i) => {
                let of = &KEY_OPTIONS[usize::from(i)];
                (of.name, of.values.iter().map(pair).collect())
            }
            _ => return None,
        })
    }

    /// The value such a row holds now, as its file has it (empty: a switch that is not set).
    pub(crate) fn more_now(&self, item: Item) -> String {
        match item {
            Item::GameSet(i) => match self.game_rows.get(usize::from(i)) {
                Some(r) if r.key == "frame_rate" && r.is_default() => "default".into(),
                Some(r) => r.now().to_owned(),
                None => String::new(),
            },
            Item::Switch(i) => self.switch_rows.get(usize::from(i)).and_then(|r| self.env_value(r.name)).unwrap_or_default().to_owned(),
            Item::KeyOption(i) => {
                let of = &KEY_OPTIONS[usize::from(i)];
                let said = self.bindings().and_then(|file| more::value_in(&file, of.name)).filter(|said| !said.is_empty());
                said.map_or_else(|| of.usual.to_owned(), |said| more::key_value(of, &said))
            }
            _ => String::new(),
        }
    }

    /// Sets such a row to `value`; `shown`: what is said for it.
    pub(crate) fn more_choose(&mut self, item: Item, value: &str, shown: &str) {
        if !self.writable() {
            return;
        }
        match item {
            Item::GameSet(i) => self.choose_setting(usize::from(i), value, shown),
            Item::Switch(i) => {
                let Some(r) = self.switch_rows.get(usize::from(i)) else { return };
                let name = r.name;
                let label = NAMES.iter().find(|n| n.0 == name).map_or(name, |n| n.1);
                match more::set_line(&self.paths.env, name, (!value.is_empty()).then_some(value)) {
                    Ok(()) => self.set_note(if value.is_empty() { format!("{label}: {shown}. Its line is out of env.ini.") } else { format!("{label}: {shown}, for the next start.") }, Tone::Later),
                    Err(e) => self.set_note(format!("env.ini not written: {e}"), Tone::Fixed),
                }
                self.more_reload();
            }
            Item::KeyOption(i) => {
                let of = &KEY_OPTIONS[usize::from(i)];
                let Some(file) = self.bindings() else {
                    self.set_note("There is no bindings.ini yet: the game's first start makes it.", Tone::Fixed);
                    return;
                };
                match more::set_line(&file, of.name, Some(value)) {
                    Ok(()) => self.set_note(format!("{}: {shown}.", of.label), Tone::Later),
                    Err(e) => self.set_note(format!("bindings.ini not written: {e}"), Tone::Fixed),
                }
            }
            _ => {}
        }
    }

    fn choose_setting(&mut self, at: usize, value: &str, shown: &str) {
        if self.somebody_plays() {
            self.set_note("The game is running: change it in its F10 menu now (it writes its settings itself).", Tone::Fixed);
            return;
        }
        if !self.settled() {
            return;
        }
        let Some(path) = self.settings_ini() else { return };
        let Some(row) = self.game_rows.get(at) else { return };
        let (key, label) = (row.key, row.label);
        let Some(value) = game::words(key, value) else {
            self.set_note(format!("{label}: the game does not know {value}."), Tone::Fixed);
            return;
        };
        // (What it is anyway is no choice: a later version may do better.)
        let value = if row.usual.is_some_and(|usual| usual.eq_ignore_ascii_case(&value)) { "default".to_owned() } else { value };
        let mut set = vec![(key, value.clone())];
        set.extend(self.with_full(key, &value));
        let all: Vec<(&str, String)> = set.iter().map(|(key, value)| (*key, value.clone())).collect();
        if let Err(e) = more::write_settings(&path, &all, false) {
            self.set_note(format!("settings.ini not written: {e}"), Tone::Fixed);
            return;
        }
        let mut also = Vec::new();
        for (k, v) in set {
            if let Some(row) = self.game_rows.iter_mut().find(|r| r.key == k) {
                if k != key {
                    also.push(format!("{} to {}", row.label, game::shown(k, &v)));
                }
                row.value = v;
            }
        }
        self.set_note(
            if also.is_empty() { format!("{label}: {shown}, for the next start.") } else { format!("{label}: {shown}, and {}, for the next start.", also.join(" and ")) },
            Tone::Later,
        );
    }

    pub(crate) fn more_reset(&mut self, item: Item) {
        let value = match item {
            Item::GameSet(_) => "default",
            Item::KeyOption(i) => KEY_OPTIONS[usize::from(i)].usual,
            _ => "",
        };
        let shown = match item {
            // (By its own words, if it is known what it is then.)
            Item::GameSet(i) => self.game_rows.get(usize::from(i)).map_or(String::new(), |r| game::shown(r.key, r.usual.unwrap_or("default"))),
            _ => self.more_choices(item).and_then(|(_, list)| list.into_iter().find(|c| c.0 == value)).map_or(String::new(), |c| c.1),
        };
        self.more_choose(item, value, &shown);
    }

    /// A second click within a few seconds: true (and the ask cleared); else the ask is set and false.
    fn confirmed(&mut self, item: Item, what: &str) -> bool {
        if self.confirm.is_some_and(|(i, at)| i == item && at.elapsed().as_secs_f64() < CONFIRM_FOR) {
            self.confirm = None;
            return true;
        }
        self.confirm = Some((item, Instant::now()));
        self.set_note(format!("{what}: click again to confirm."), Tone::Fixed);
        false
    }

    /// Opens a folder of the launcher's own (made if it is not there).
    fn open_own(&mut self, dir: PathBuf, what: &str) {
        if !self.writable() {
            return;
        }
        let _ = std::fs::create_dir_all(&dir);
        if !self.open(&dir) {
            self.set_note(format!("{what} could not be opened."), Tone::Fixed);
        }
    }

    pub(crate) fn more_activate(&mut self, item: Item) {
        match item {
            Item::OwnedDlc => self.ask = Some(Ask::OwnedDlc),
            Item::SwitchOther => self.ask = Some(Ask::Switch),
            Item::Profile(i) => {
                if let Some(name) = self.profiles.get(usize::from(i)).cloned() {
                    self.apply_profile(&name);
                }
            }
            Item::ProfileNew => self.ask = Some(Ask::ProfileNew),
            Item::ProfileSave => match self.profile.clone() {
                Some(name) => self.save_profile(&name),
                None => self.ask = Some(Ask::ProfileNew),
            },
            Item::ProfileRename => {
                if self.profile.is_some() {
                    self.ask = Some(Ask::ProfileRename);
                } else {
                    self.set_note("None of your presets is in use: apply or save one first.", Tone::Fixed);
                }
            }
            Item::ProfileDelete => {
                let Some(name) = self.profile.clone() else {
                    self.set_note("None of your presets is in use: apply the one to delete first.", Tone::Fixed);
                    return;
                };
                if self.writable() && self.confirmed(item, &format!("Delete {name}")) {
                    match std::fs::remove_file(self.profiles_dir().join(format!("{name}.ini"))) {
                        Ok(()) => self.set_note(format!("{name} deleted."), Tone::Now),
                        Err(e) => self.set_note(format!("Not deleted: {e}"), Tone::Fixed),
                    }
                    self.profile = None;
                    self.save_state();
                    self.more_reload();
                }
            }
            Item::ProfileKeys => {
                self.include_keys = !self.include_keys;
                self.save_state();
            }
            Item::ProfilesFolder => self.open_own(self.profiles_dir(), "The presets' folder"),
            Item::KeysFile => match self.bindings() {
                Some(file) => {
                    if !self.open(&file) {
                        self.set_note("bindings.ini could not be opened.", Tone::Fixed);
                    }
                }
                None => self.set_note("There is no bindings.ini yet: the game's first start makes it.", Tone::Dim),
            },
            Item::Pc(_) => {
                self.look_at_pc();
                self.look_at_heap();
                self.look_at_vram();
                self.set_note("This PC read again.", Tone::Dim);
            }
            Item::FreeVram => self.free_stuck_vram(),
            Item::Heap => match self.heap {
                Heap::Room(room) if !room.is_enough() => {
                    if let Some((job, _)) = self.job {
                        let compiles = job == Job::Compile;
                        let why = if compiles { "Not while everything is compiled: stop that first, or wait for its end." } else { "The game is being set up: one moment." };
                        self.set_note(why, Tone::Fixed);
                    } else if self.writable() {
                        self.raise_heap();
                    }
                }
                _ => {
                    self.look_at_heap();
                    self.set_note("NVIDIA's shader heap read again.", Tone::Dim);
                }
            },
            Item::CacheOpen => match self.cache_dir() {
                Some(d) if d.is_dir() => {
                    if !self.open(&d) {
                        self.set_note("The cache folder could not be opened.", Tone::Fixed);
                    }
                }
                _ => self.set_note("There is no cache yet: the first start makes it.", Tone::Dim),
            },
            Item::CacheClear => {
                if self.somebody_plays() || self.job.is_some() {
                    self.set_note("The game, or what is done for it, is running: close it first.", Tone::Fixed);
                } else if let Some(d) = self.cache_dir().filter(|d| d.is_dir()) {
                    if self.writable() && self.confirmed(item, "Clear the cache (the next start compiles everything again)") {
                        match more::clear_cache(&d) {
                            Ok(0) => self.set_note("There was nothing of the game's in it.", Tone::Dim),
                            Ok(_) => self.set_note("The cache is empty.", Tone::Now),
                            Err(e) => self.set_note(format!("Not cleared: {e}"), Tone::Fixed),
                        }
                    }
                } else {
                    self.set_note("There is no cache to clear.", Tone::Dim);
                }
            }
            Item::AutoBackup => {
                self.auto_backup = !self.auto_backup;
                self.save_state();
            }
            Item::BackupNow => {
                if self.writable() {
                    self.backup_saves(true);
                }
            }
            Item::BackupsFolder => self.open_own(self.data_dir().join("save-backups"), "The copies' folder"),
            Item::Run(i) => {
                if let Some(r) = self.runs.get(usize::from(i)) {
                    let log = self.data_dir().join("logs").join(&r.log);
                    if log.is_file() {
                        if !self.open(&log) {
                            self.set_note("The run's log could not be opened.", Tone::Fixed);
                        }
                    } else {
                        self.set_note("That run's log is no longer kept.", Tone::Dim);
                    }
                }
            }
            Item::Mod(i) => self.toggle_mod(usize::from(i)),
            Item::ModsFolder => self.open_own(self.paths.root.join("mods"), "The mods folder"),
            Item::ModsRefresh => {
                self.refresh_mods();
                let n = self.mods.len();
                let enabled = self.mods.iter().filter(|m| m.enabled).count();
                self.set_note(
                    if n == 0 {
                        "No .dll or .asi mods found in mods\\.".into()
                    } else {
                        format!("Found {n} mod{} ({enabled} enabled).", if n == 1 { "" } else { "s" })
                    },
                    Tone::Dim,
                );
            }
            _ => {}
        }
    }

    // ---- prompts ---------------------------------------------------------------------------------------------

    /// The text typed into the window's prompt.
    pub fn prompt_done(&mut self, ask: Ask, text: &str) {
        match ask {
            Ask::ProfileNew => {
                let name = more::clean_name(text);
                if name.is_empty() {
                    self.set_note("A preset needs a name.", Tone::Fixed);
                } else if self.profiles_dir().join(format!("{name}.ini")).exists() {
                    self.set_note(format!("There is a preset {name} already. Apply it, and Update the preset in use writes over it."), Tone::Fixed);
                } else {
                    self.save_profile(&name);
                }
            }
            Ask::ProfileRename => {
                let (Some(old), new) = (self.profile.clone(), more::clean_name(text)) else { return };
                if new.is_empty() || new == old || !self.writable() {
                    return;
                }
                let dir = self.profiles_dir();
                // (In other letters of the same it is the same file.)
                if !new.eq_ignore_ascii_case(&old) && dir.join(format!("{new}.ini")).exists() {
                    self.set_note(format!("There is a preset {new} already."), Tone::Fixed);
                    return;
                }
                match std::fs::rename(dir.join(format!("{old}.ini")), dir.join(format!("{new}.ini"))) {
                    Ok(()) => {
                        self.set_note(format!("{old} is now {new}."), Tone::Now);
                        self.profile = Some(new);
                        self.save_state();
                    }
                    Err(e) => self.set_note(format!("Not renamed: {e}"), Tone::Fixed),
                }
                self.more_reload();
            }
            Ask::OwnedDlc => self.save_owned_dlc(text),
            Ask::ShaderHeap => self.raise_heap(),
            Ask::PcWarnings => {}
            Ask::Switch => {
                let (name, value) = text.trim().split_once('=').map_or((text.trim(), ""), |(n, v)| (n.trim(), v.trim()));
                let name = name.to_ascii_uppercase();
                let known = name.strip_prefix("LARP_").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_'));
                if !known || value.contains(['\r', '\n']) {
                    self.set_note("A switch is LARP_NAME=value (letters, digits and _).", Tone::Fixed);
                    return;
                }
                if FOLDER_KEYS.contains(&&*name) {
                    self.set_note("That folder has a row on the GAME page.", Tone::Fixed);
                    return;
                }
                if name == "LARP_OWNED" {
                    self.save_owned_dlc(value);
                    return;
                }
                if self.writable() {
                    match more::set_line(&self.paths.env, &name, (!value.is_empty()).then_some(value)) {
                        Ok(()) if value.is_empty() => self.set_note(format!("{name} is out of env.ini."), Tone::Later),
                        Ok(()) => self.set_note(format!("{name} = {value} in env.ini, for the next start."), Tone::Later),
                        Err(e) => self.set_note(format!("env.ini not written: {e}"), Tone::Fixed),
                    }
                    self.more_reload();
                }
            }
        }
    }

    /// What a prompt with nothing to type says: its title, its text, and its No and Yes.
    pub fn question(&self, ask: Ask) -> (&'static str, String, [&'static str; 2]) {
        match (ask, &self.heap) {
            (Ask::ShaderHeap, Heap::Room(room)) => (
                "More room for shaders",
                format!(
                    "NVIDIA's driver keeps only {} for this game's shaders, and the game can crash with so little. With your card it should be {}.\n\n\
                     Windows asks for administrator rights to change it. They are for this one setting: the game itself starts without them.\n\n\
                     This is asked once. The page This PC can do it later, too.",
                    // (A number and its unit stay on one line.)
                    heap::size(room.has).replace(' ', "\u{a0}"),
                    heap::size(room.wants).replace(' ', "\u{a0}"),
                ),
                ["Leave it", "Raise it"],
            ),
            _ => ("", String::new(), ["No", "Yes"]),
        }
    }

    /// The prompt was left with nothing said, or with No.
    pub fn prompt_left(&mut self, ask: Ask) {
        if ask == Ask::ShaderHeap {
            self.job_ended(Job::Heap, heap::DECLINED);
        }
    }

    /// The add-ons env.ini names.
    pub fn owned_dlc(&self) -> &str {
        self.env_value("LARP_OWNED").unwrap_or_default()
    }

    pub(crate) fn valid_dlc_list(text: &str) -> bool {
        text.split(',').map(str::trim).all(|id| id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
    }

    fn save_owned_dlc(&mut self, text: &str) {
        if !self.writable() {
            return;
        }
        if !Self::valid_dlc_list(text) {
            self.set_note("Nothing changed. An add-on's ID has letters and digits; commas stand between them.", Tone::Fixed);
            return;
        }
        let mut ids: Vec<&str> = Vec::new();
        for id in text.split(',').map(str::trim).filter(|id| !id.is_empty()) {
            if !ids.iter().any(|known| known.eq_ignore_ascii_case(id)) {
                ids.push(id);
            }
        }
        let list = ids.join(",");
        match more::set_line(&self.paths.env, "LARP_OWNED", (!list.is_empty()).then_some(list.as_str())) {
            Ok(()) => {
                self.more_reload();
                self.set_note(if list.is_empty() { "No add-ons." } else { "Your add-ons are saved, for the next start." }, Tone::Later);
            }
            Err(e) => self.set_note(format!("env.ini not written: {e}"), Tone::Fixed),
        }
    }

    // ---- profiles --------------------------------------------------------------------------------------------

    /// Everything the launcher manages into `profiles\<name>.ini`: options.ini's, the settings that are not at their default,
    /// env.ini's switches, and the keys if they are to be with them.
    pub fn save_profile(&mut self, name: &str) {
        if !self.writable() {
            return;
        }
        let mut out = format!("; A preset of the launcher's: {name}, saved {}\r\n", more::when_text(more::now_secs()));
        out += &format!("console = {}\r\n", if self.series_s { 's' } else { 'x' });
        for e in ini::EXTRAS {
            out += &format!("launcher.{} = {}\r\n", e.key, self.ini.get(e.key));
        }
        let game: Vec<_> = self.game_rows.iter().filter(|r| !r.is_default()).collect();
        out += "game.* = default\r\n";
        for r in &game {
            out += &format!("game.{} = {}\r\n", r.key, r.value);
        }
        let settings = game.len();
        out += "env.* = unset\r\n";
        for (k, v) in self.env_now.iter().filter(|(k, _)| !NOT_OF_PRESETS.contains(&&**k)) {
            out += &format!("env.{k} = {v}\r\n");
        }
        if self.include_keys {
            for (k, v) in self.bindings().map(|file| more::key_lines(&file)).unwrap_or_default() {
                out += &format!("bindings.{k} = {v}\r\n");
            }
        }
        match more::replace(&self.profiles_dir().join(format!("{name}.ini")), out.as_bytes()) {
            Ok(()) => {
                self.profile = Some(name.to_owned());
                self.save_state();
                self.set_note(format!("Saved {name}: the options, {settings} game settings, env.ini{}.", if self.include_keys { " and the keys" } else { "" }), Tone::Now);
            }
            Err(e) => self.set_note(format!("{name} not written: {e}"), Tone::Fixed),
        }
        self.more_reload();
    }

    /// A profile applied: each file gets the lines the profile has for it (and is copied once, before the first time). One of
    /// Fidelity's launcher is understood as far as there is the same here.
    pub fn apply_profile(&mut self, name: &str) {
        if !self.writable() {
            return;
        }
        if self.somebody_plays() {
            self.set_note("The game is running: close it before applying a preset (it writes its settings itself).", Tone::Fixed);
            return;
        }
        if !self.settled() {
            return;
        }
        let lines = more::whole_pairs(&self.profiles_dir().join(format!("{name}.ini")));
        if lines.is_empty() {
            self.set_note(format!("{name} is empty or cannot be read."), Tone::Fixed);
            return;
        }
        self.before_full.clear();
        let mut skipped = 0;
        let (mut game_reset, mut env_unset) = (false, false);
        let mut options: Vec<(&'static str, String)> = Vec::new();
        let mut game: Vec<(&'static str, String)> = Vec::new();
        let mut env: Vec<(String, String)> = Vec::new();
        let mut keys: Vec<(String, String)> = Vec::new();
        for (k, v) in &lines {
            if k == "console" || k == "launcher._console" {
                self.series_s = v.eq_ignore_ascii_case("s");
            } else if k == "game.*" {
                game_reset = v.eq_ignore_ascii_case("default");
            } else if k == "env.*" {
                env_unset = v.eq_ignore_ascii_case("unset");
            } else if let Some(key) = k.strip_prefix("launcher.") {
                let (settings, mouse) = (ini::moved(key, v), ini::moved_key(key, v));
                if let Some(e) = ini::extra(key).filter(|_| ini::check(key, v).is_none()) {
                    options.push((e.key, v.to_ascii_lowercase()));
                } else if !settings.is_empty() || mouse.is_some() {
                    // (An option of Fidelity's launcher was a switch, which counted over its F10.)
                    for (key, value) in settings {
                        game.retain(|g| g.0 != key);
                        game.push((key, value));
                    }
                    keys.extend(mouse.map(|(key, value)| (key.to_owned(), value)));
                } else if !["", "*", "default", "auto", "display", "none", "portable"].contains(&&*v.to_ascii_lowercase()) {
                    skipped += 1;
                }
            } else if let Some(key) = k.strip_prefix("game.") {
                let key = game::renamed_key(key).unwrap_or(key);
                match (game::setting(key), game::words(key, v)) {
                    (Some(of), Some(value)) => {
                        // (What an option said of it before counts more.)
                        if game.iter().all(|g| g.0 != of.key) {
                            game.push((of.key, value));
                        }
                    }
                    _ => skipped += 1,
                }
            } else if let Some(key) = k.strip_prefix("env.") {
                let key = key.to_ascii_uppercase();
                if key.starts_with("LARP_") && !NOT_OF_PRESETS.contains(&&*key) {
                    env.push((key, v.clone()));
                }
            } else if let Some(key) = k.strip_prefix("bindings.") {
                if self.include_keys {
                    keys.push((key.to_owned(), v.clone()));
                }
            } else if k.starts_with("keys.") || k.starts_with("style.") {
                skipped += 1;
            }
        }
        // (An option an old one of Fidelity's does not have goes back, too: a preset is all of it.)
        for e in ini::EXTRAS {
            if options.iter().all(|o| o.0 != e.key) {
                options.push((e.key, e.default.to_owned()));
            }
        }
        let mut problems: Vec<String> = Vec::new();
        let all: Vec<(&str, &str)> = options.iter().map(|(key, value)| (*key, &**value)).collect();
        if let Err(e) = self.ini.set_all(&all) {
            problems.push(format!("options.ini: {e}"));
        }
        let set: Vec<(&str, String)> = game.iter().map(|(key, value)| (*key, value.clone())).collect();
        match self.settings_ini() {
            Some(p) => {
                if let Err(e) = more::write_settings(&p, &set, game_reset) {
                    problems.push(format!("settings.ini: {e}"));
                }
            }
            None => problems.push("no data folder".into()),
        }
        let mut lines: Vec<(String, Option<String>)> = Vec::new();
        if env_unset {
            let old = self.env_now.iter().filter(|(k, _)| !NOT_OF_PRESETS.contains(&&**k) && more::documented().iter().any(|d| d.name == k) && env.iter().all(|(n, _)| n != k));
            lines.extend(old.map(|(k, _)| (k.clone(), None)));
        }
        lines.extend(env.iter().map(|(k, v)| (k.clone(), Some(v.clone()).filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("unset")))));
        if lines.iter().any(|(name, value)| more::set_line(&self.paths.env, name, value.as_deref()).is_err()) {
            problems.push("env.ini".into());
        }
        if !keys.is_empty() {
            match self.bindings() {
                Some(file) if keys.iter().all(|(key, value)| more::set_line(&file, key, Some(value)).is_ok()) => {}
                _ => problems.push("bindings.ini".into()),
            }
        }
        self.profile = Some(name.to_owned());
        self.save_state();
        self.ini = ini::Ini::load(&self.paths.ini);
        self.more_reload();
        let mut note = format!("{name} applied: the options, {} game settings, {} switches", game.len(), env.len());
        if !keys.is_empty() {
            note += &format!(", {} lines for the keys", keys.len());
        }
        if skipped > 0 {
            note += &format!("; {skipped} lines have nothing here and are left out");
        }
        if problems.is_empty() {
            self.set_note(note + ".", Tone::Now);
        } else {
            self.set_note(format!("{note}; not written: {}.", problems.join(", ")), Tone::Fixed);
        }
    }

    // ---- saves -----------------------------------------------------------------------------------------------

    /// The saves copied into `launcher-data\save-backups\<time>` (the last 10 kept).
    pub fn backup_saves(&mut self, say: bool) {
        let Some(data) = self.title_dir() else { return };
        match more::back_up_saves(&data, &self.data_dir().join("save-backups"), 10) {
            Ok(n) if say => self.set_note(format!("Saves copied ({n} files; the last 10 copies are kept)."), Tone::Now),
            Err(e) if say => self.set_note(format!("Saves not copied: {e}"), Tone::Fixed),
            _ => {}
        }
    }

    // ---- the rows as shown -----------------------------------------------------------------------------------

    pub(crate) fn more_row(&self, item: Item) -> Row {
        let row = |label: String, control: Control, value: String, about: String, effect: String, tone: Tone, fixed: bool| Row {
            item,
            label,
            value,
            control,
            about,
            effect,
            tone,
            fixed,
            is_default: true,
        };
        let action = |label: &str, verb: &'static str, value: String, about: &str, effect: String, tone: Tone, fixed: bool| {
            row(label.to_owned(), Control::Action(verb), value, about.to_owned(), effect, tone, fixed)
        };
        let toggle = |label: &str, on: bool, usual: bool, about: &str, effect: &str| Row {
            is_default: on == usual,
            ..row(label.to_owned(), Control::Toggle(on), if on { "On".into() } else { "Off".into() }, about.to_owned(), effect.to_owned(), Tone::Dim, false)
        };
        let choice = |label: &str, about: String, effect: String, tone: Tone, default: Option<&str>| {
            let Some((key, values)) = self.choices(item) else {
                return row(label.to_owned(), Control::Info, String::new(), about, effect, tone, false);
            };
            let at = self.at(item).unwrap_or(0);
            let default_at = default.and_then(|d| values.iter().position(|v| v.0.eq_ignore_ascii_case(d)));
            let style = style_of(key, &values);
            let value = values.get(at).map(|v| v.1.clone()).unwrap_or_default();
            let is_default = default_at.is_none_or(|d| d == at);
            Row { item, label: label.to_owned(), value, control: Control::Choice { key, values, at, default_at, style }, about, effect, tone, fixed: false, is_default }
        };
        let gone = || action("Gone", "Set", String::new(), "", String::new(), Tone::Dim, false);
        match item {
            Item::GameSet(i) => {
                let Some(r) = self.game_rows.get(usize::from(i)) else { return gone() };
                // Changed since Full set them, or Full from before the launcher did: both kinds of shadow drawn for the
                // same lights, twice the work. (The console's own screen-space strength is 0.)
                let twice = game::WITH_FULL
                    .iter()
                    .filter(|w| w.0 == r.key && r.value == "full")
                    .find(|&&(_, k, v)| self.game_value(k) != v && !(v == "0" && self.game_value(k) == "default"))
                    .and_then(|&(_, k, v)| self.game_row(k).map(|r| format!("Better with {} at {} (Graphics).", r.label, game::shown(k, v))));
                let (effect, tone) = if self.playing {
                    ("The game is running: change it in its F10 menu now.".to_owned(), Tone::Fixed)
                } else if let Some(name) = self.counts_over(item) {
                    (format!("{name} in env.ini counts over this."), Tone::Fixed)
                } else if let Some(twice) = twice {
                    (twice, Tone::Fixed)
                } else {
                    (r.about.to_owned(), Tone::Dim)
                };
                let usual = if r.key == "frame_rate" { "default" } else { r.usual.unwrap_or("default") };
                let more = game::setting(r.key).map_or(r.about, |s| s.about);
                choice(r.label, format!("{} (settings.ini: {})", capital(more), r.key), effect, tone, Some(usual))
            }
            Item::Switch(i) => {
                let Some(r) = self.switch_rows.get(usize::from(i)) else { return gone() };
                let about = format!("{}.", capital(r.about.trim_end_matches('.')));
                let label = NAMES.iter().find(|n| n.0 == r.name).map_or(r.name, |n| n.1);
                let row = choice(label, format!("{about} (env.ini: {})", r.name), about, if self.env_value(r.name).is_some() { Tone::Later } else { Tone::Dim }, Some(""));
                // (A line without a value takes a switch away: that is what "not set" is.)
                Row { is_default: row.is_default && self.env_now.iter().all(|(name, _)| name != r.name), ..row }
            }
            Item::KeyOption(i) => {
                let of = &KEY_OPTIONS[usize::from(i)];
                let (effect, tone) = if self.bindings().is_some() { (of.about.to_owned(), Tone::Dim) } else { ("The game's first start makes bindings.ini.".into(), Tone::Dim) };
                choice(of.label, format!("{} (bindings.ini: {})", of.about, of.name), effect, tone, Some(of.usual))
            }
            Item::KeysFile => action(
                "The keys' file",
                "Open",
                String::new(),
                "bindings.ini: every key and mouse button, one action a line. The game takes a change over as soon as the file is saved. F10, Controls, sets the same keys and says which are given twice.",
                match self.bindings() {
                    Some(_) => "bindings.ini, in the text editor.".into(),
                    None => "The game's first start makes it.".into(),
                },
                Tone::Dim,
                false,
            ),
            Item::OwnedDlc => {
                let current = self.owned_dlc();
                let valid = Self::valid_dlc_list(current);
                let count = current.split(',').filter(|id| !id.trim().is_empty()).count();
                let value = match count {
                    _ if !valid => "Look at it".to_owned(),
                    0 => "None".to_owned(),
                    1 => "1 ID".to_owned(),
                    n => format!("{n} IDs"),
                };
                action(
                    "Add-ons you own",
                    "Edit",
                    value,
                    "The Store IDs of the add-ons you own, with commas: the game takes them as yours without the store. Its log says which it asks for. Nothing is downloaded. (env.ini: LARP_OWNED)",
                    if valid { "Their Store IDs, for playing without the store.".into() } else { "An ID has letters and digits; commas stand between them.".into() },
                    if valid { Tone::Dim } else { Tone::Fixed },
                    false,
                )
            }
            Item::SwitchOther => action(
                "Another switch",
                "Add",
                String::new(),
                "Any other LARP_ switch, typed as LARP_NAME=value. It is a line of env.ini, which counts more than everything else. docs\\SWITCHES.md has them all. A name with nothing after its = takes the switch away.",
                "Typed as LARP_NAME=value.".into(),
                Tone::Dim,
                false,
            ),
            Item::Profile(i) => {
                let name = self.profiles.get(usize::from(i)).cloned().unwrap_or_default();
                let file = self.profiles_dir().join(format!("{name}.ini"));
                let saved = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
                let in_use = self.profile.as_deref() == Some(name.as_str());
                let effect = match (in_use, saved) {
                    (true, Some(s)) => format!("In use. Saved {}.", more::when_text(s)),
                    (true, None) => "In use.".into(),
                    (false, Some(s)) => format!("Saved {}.", more::when_text(s)),
                    (false, None) => String::new(),
                };
                action(
                    &name,
                    "Apply",
                    String::new(),
                    "Writes what the preset holds: options.ini, the game's settings, env.ini, and bindings.ini when the keys are included. Each file is copied once, before the launcher first writes it.",
                    effect,
                    if in_use { Tone::Now } else { Tone::Dim },
                    false,
                )
            }
            Item::ProfileNew => action(
                "Save as a new preset",
                "Save as",
                String::new(),
                "Everything the launcher manages, as it stands now, into profiles\\<name>.ini.",
                "Everything as it stands now. Asks for a name.".into(),
                Tone::Dim,
                false,
            ),
            Item::ProfileSave => action(
                "Update the preset in use",
                "Save",
                String::new(),
                "Your preset in use overwritten with everything as it stands now.",
                self.profile.as_ref().map_or("None in use: asks for a name.".into(), |p| format!("Overwrites {p} with everything as it stands now.")),
                Tone::Dim,
                false,
            ),
            Item::ProfileRename => {
                action("Rename the preset in use", "Rename", String::new(), "Its file renamed.", self.profile.clone().map_or(String::new(), |p| format!("{p}: asks for its new name.")), Tone::Dim, false)
            }
            Item::ProfileDelete => {
                let effect = self.profile.clone().map_or(String::new(), |p| format!("{p}: asks for a second click."));
                action("Delete the preset in use", "Delete", String::new(), "Its file deleted. Asks for a second click.", effect, Tone::Dim, false)
            }
            Item::ProfileKeys => toggle("Include the keys", self.include_keys, false, "Your presets keep and set the keys and the mouse's options, too (bindings.ini).", "Keys saved and applied with your presets."),
            Item::ProfilesFolder => {
                action("Your presets' folder", "Open", String::new(), "The profiles folder beside the launcher: one .ini a preset. A preset from FUNK 3 Launcher or earlier builds can be put there, too.", "Opens it in Explorer.".into(), Tone::Dim, false)
            }
            Item::Need(i) => {
                let pc = self.pc.clone().unwrap_or_default();
                let gb = |mb: u64| format!("{:.0} GB", mb as f64 / 1024.0);
                // (a card or a PC says a little less than its nominal size)
                let (label, has, series_x, series_s, need, low, short) = match i {
                    0 => ("Graphics memory", pc.vram_mb, 15_000, 7_500, "16 GB for Series X, 8 GB for Series S.", "16 GB for Series X. Presets has one for this card.", "8 GB for Series S. Use the 6 GB preset."),
                    1 => ("Memory", pc.ram_mb, 30_000, 15_000, "32 GB for Series X, 16 GB for Series S.", "32 GB for Series X. Close other programs while playing.", "16 GB for Series S. The game may not start."),
                    _ => ("Memory and page file", pc.commit_mb, 47_000, 47_000, "48 GB or more together.", "", "48 GB or more together. Let Windows manage the page file."),
                };
                let (effect, tone) = if has == 0 || has >= series_x {
                    (need.to_owned(), Tone::Dim)
                } else if has >= series_s {
                    (low.to_owned(), Tone::Fixed)
                } else {
                    (short.to_owned(), Tone::Fixed)
                };
                let about = match i {
                    0 => "The graphics card's own memory. Ultra ray tracing, high resolutions and frame generation all take more: with all three, a 16 GB card can fill up. Texture memory and Texture detail (Performance) give the most back.",
                    1 => "The PC's memory. The game keeps about as much as the console has, and the graphics driver adds to it.",
                    _ => "The most memory Windows can give out: the PC's memory and the page file together. The game asks for far more than it uses, and closes when Windows cannot give it. Windows: Advanced system settings, Performance, Advanced, Virtual memory.",
                };
                let value = if has == 0 { "Not known".to_owned() } else { format!("This PC: {}", gb(has)) };
                row(label.to_owned(), Control::Info, value, about.to_owned(), effect, tone, false)
            }
            Item::Pc(i) => {
                let pc = self.pc.clone().unwrap_or_default();
                let gb = |mb: u64| mb as f64 / 1024.0;
                // (As on the Play page: a little less than the nominal sizes.)
                let (label, value, effect, fixed) = match i {
                    0 => ("Graphics card", pc.card.clone(), "The card with the most memory of its own.".to_owned(), pc.card.is_empty()),
                    1 => {
                        let what = match pc.vram_mb {
                            0..7_500 => "Under 8 GB: Presets has one for this card.",
                            7_500..15_000 => "Under 16 GB: Presets has one for this card.",
                            _ => "Enough for Series X with ray tracing.",
                        };
                        ("Its memory", format!("{:.1} GB", gb(pc.vram_mb)), what.to_owned(), (1..7_500).contains(&pc.vram_mb))
                    }
                    2 => {
                        let what = match pc.ram_mb {
                            0..15_000 => "Under 16 GB: the game may not start.",
                            15_000..30_000 => "Enough for Series S. For Series X close other programs while playing.",
                            _ => "Enough.",
                        };
                        ("Memory", format!("{:.0} GB", gb(pc.ram_mb)), what.to_owned(), (1..15_000).contains(&pc.ram_mb))
                    }
                    3 => {
                        let why = self.processor();
                        let fine = if pc.avx512 { "It has AVX-512: either version runs on it." } else { "It has AVX2, which the game needs." };
                        ("Processor", pc.cpu.clone(), why.map_or_else(|| fine.to_owned(), |why| format!("{}.", capital(why))), why.is_some())
                    }
                    4 => ("Free disk", format!("{:.0} GB", pc.disk_free_gb), "On the cache folder's drive. The cache grows to about 20 GB. With under 2 GB free no compiled shaders are kept, and the game stutters.".to_owned(), pc.disk_free_gb > 0.0 && pc.disk_free_gb < 20.0),
                    5 => (
                        "Windows",
                        pc.windows.clone(),
                        "Windows 11 24H2 (build 26100) or newer, and Resizable BAR on in the PC's firmware. The game does not start without them.".to_owned(),
                        (1..26_100).contains(&pc.build),
                    ),
                    6 => (
                        "Hardware GPU scheduling",
                        match pc.hags {
                            Some(true) => "On".into(),
                            Some(false) => "Off".into(),
                            None => "Not set (the driver's choice)".into(),
                        },
                        "Frame generation needs it. Windows Settings, System, Display, Graphics.".to_owned(),
                        pc.hags == Some(false),
                    ),
                    7 => {
                        let there = pc.runtime || self.paths.bin.join("vcruntime140.dll").is_file();
                        (
                            "Visual C++ runtime",
                            if there { "Installed".to_owned() } else { "Missing".to_owned() },
                            if there { "Microsoft's, which the game's program is loaded with.".into() } else { "Install Microsoft's Visual C++ 2015-2022 Redistributable (x64), then Refresh.".into() },
                            !there,
                        )
                    }
                    _ => (
                        "Developer Mode",
                        if pc.developer { "On".to_owned() } else { "Off".to_owned() },
                        "On or off, Windows keeps what is compiled. (In earlier builds it did not while this was on, and there were more hitches.)".into(),
                        false,
                    ),
                };
                let tone = if fixed { Tone::Fixed } else { Tone::Dim };
                if i != 7 {
                    return row(label.to_owned(), Control::Info, value, "This PC as the launcher found it at its start.".into(), effect, tone, fixed);
                }
                action(label, "Refresh", value, "vcruntime140.dll and vcruntime140_1.dll in Windows' own folder. Refresh looks at the whole page again.", effect, tone, fixed)
            }
            Item::Heap => {
                let about = "The room that NVIDIA's driver keeps for a program's shaders: 512 MB, if nobody has told it otherwise. It is a setting of the driver's for FUNK.exe. Windows asks for administrator rights to raise it; the game itself starts without them.";
                let (button, value, effect, low) = match &self.heap {
                    Heap::Unknown => ("Refresh", "Reading\u{2026}".to_owned(), String::new(), false),
                    Heap::Unsaid(why) => ("Refresh", "Not known".into(), format!("The driver does not say: {why}."), false),
                    Heap::Room(room) if room.is_enough() => ("Refresh", heap::size(room.has), "As much as the game needs.".into(), false),
                    Heap::Room(room) => {
                        // (The beginning is what the row has room for.)
                        let why = self.heap_why.as_ref().map_or(String::new(), |why| format!("Not raised: {why}. "));
                        ("Raise", heap::size(room.has), format!("{why}It should be {}: the game can crash with so little.", heap::size(room.wants)), true)
                    }
                };
                action("NVIDIA shader heap", button, value, about, effect, if low { Tone::Fixed } else { Tone::Dim }, low)
            }
            Item::FreeVram => {
                let about = "Dedicated GPU memory currently held by Windows' Desktop Window Manager (dwm.exe). Over time dwm.exe can leak 1+ GB of VRAM; restarting it for this session releases the stuck memory (one UAC prompt, brief black flash). Not available while the game is running.";
                let button = if self.free_vram_busy { "Working\u{2026}" } else { "Free stuck VRAM" };
                let (value, effect, high) = match &self.dwm_vram {
                    DwmVram::Unknown => (
                        "Reading\u{2026}".to_owned(),
                        "Restarts Windows' desktop (dwm.exe) for this session to release leaked VRAM.".to_owned(),
                        false,
                    ),
                    DwmVram::Unsaid(why) => (
                        "Not known".to_owned(),
                        format!("Could not read GPU memory counter: {why}."),
                        false,
                    ),
                    DwmVram::Mb(mb) if *mb >= gpumem::STUCK_DWM_MB => (
                        format!("{mb} MB"),
                        format!("Holding {mb} MB of stuck VRAM (over 1,100 MB). Click Free stuck VRAM to restart dwm.exe."),
                        true,
                    ),
                    DwmVram::Mb(mb) => (
                        format!("{mb} MB"),
                        "Normal. Restarts Windows' desktop (dwm.exe) for this session to release leaked VRAM.".to_owned(),
                        false,
                    ),
                };
                action("Desktop VRAM (dwm.exe)", button, value, about, effect, if high { Tone::Fixed } else { Tone::Dim }, high)
            }
            Item::CacheOpen => action(
                "The cache",
                "Open",
                self.cache_dir().map(|d| short(&d.display().to_string(), 40)).unwrap_or_default(),
                "What can be made again: the programs compiled for the card, and unpacked textures (GAME, Folders, says where it is).",
                "Opens it in Explorer.".into(),
                Tone::Dim,
                false,
            ),
            Item::CacheClear => action(
                "Clear the cache",
                "Clear",
                String::new(),
                "Deletes what the game keeps there (the folders pipelines, images and dstorage): the next start compiles everything again, which takes long. Only when something is broken: a new version or driver replaces by itself what is too old. Asks for a second click.",
                "Only when something is broken. Asks for a second click.".into(),
                Tone::Dim,
                false,
            ),
            Item::AutoBackup => toggle(
                "Copy the saves before each Play",
                self.auto_backup,
                true,
                "Copies the saves before each Play from here. The last 10 copies are kept, in launcher-data\\save-backups.",
                "The last 10 copies are kept.",
            ),
            Item::BackupNow => action("Copy the saves now", "Copy", String::new(), "Copies the saves now, into launcher-data\\save-backups (the last 10 copies are kept).", "The last 10 copies are kept.".into(), Tone::Dim, false),
            Item::BackupsFolder => {
                action("The saves' copies", "Open", String::new(), "launcher-data\\save-backups: one folder a copy, named by the time it was made. To go back to one, close the game and copy its saves and storage into the data folder's 7952987A.", "Opens them in Explorer.".into(), Tone::Dim, false)
            }
            Item::Run(i) => {
                let Some(r) = self.runs.get(usize::from(i)) else { return gone() };
                action(
                    &more::when_text(r.start),
                    "Log",
                    more::duration_text(r.secs),
                    "A start from here: when, how long it ran, how it ended; Log opens its play.log, kept in launcher-data\\logs.",
                    more::end_said(r.code, "").unwrap_or_else(|| "Ended normally.".into()),
                    if r.code == 0 { Tone::Dim } else { Tone::Fixed },
                    r.code != 0,
                )
            }
            Item::Mod(i) => {
                let Some(m) = self.mods.get(usize::from(i)) else { return gone() };
                let where_from = if m.in_bin { "bin\\mods\\" } else { "mods\\" };
                let status = if m.enabled { "Enabled" } else { "Disabled" };
                let verb = if m.enabled { "Disable" } else { "Enable" };
                action(
                    &m.name,
                    verb,
                    status.into(),
                    "Native mod (.dll or .asi). Disabling renames it to .disabled so FUNK 3 skips loading it without deleting the file.",
                    format!("{where_from}{}", m.name),
                    if m.enabled { Tone::Now } else { Tone::Dim },
                    false,
                )
            }
            Item::ModsFolder => {
                let n = self.mods.len();
                let enabled = self.mods.iter().filter(|m| m.enabled).count();
                let effect = if n == 0 {
                    "No .dll or .asi mods found yet. Drop mods into mods\\ and click Refresh.".into()
                } else {
                    format!("{n} mod{} found ({enabled} enabled). Drop .dll or .asi mods here.", if n == 1 { "" } else { "s" })
                };
                action(
                    "Mods folder",
                    "Open",
                    short(&self.paths.root.join("mods").display().to_string(), 40),
                    "Opens the mods\\ folder in Explorer. Every .dll and .asi placed here (or in bin\\mods\\) is loaded automatically when Load mods is On.",
                    effect,
                    Tone::Dim,
                    false,
                )
            }
            Item::ModsRefresh => action(
                "Refresh mod list",
                "Refresh",
                format!("{} found", self.mods.len()),
                "Rescans mods\\ and bin\\mods\\ for newly added or removed .dll and .asi files.",
                "Updates the list below without restarting the launcher.".into(),
                Tone::Dim,
                false,
            ),
            _ => gone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::game;
    use crate::heap;
    use crate::ini;
    use crate::launcher::{Ask, Control, Ended, Heap, Item, Job, Launcher, PAGES, Then};
    use crate::more;
    use crate::presets::PRESETS;
    use std::path::{Path, PathBuf};

    fn write(at: &Path, text: &str) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn read(at: &Path) -> String {
        std::fs::read_to_string(at).unwrap()
    }

    /// A folder of its own in the temporary one, as the package is after a first start: options.ini, the data folder in it
    /// (env.ini says so), settings.ini, bindings.ini.
    fn package(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("hustler-launcher-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        write(&root.join("options.ini"), &ini::TEMPLATE.replace('\n', "\r\n"));
        write(&settings(&root), "; The game's settings.\r\n[picture]\r\n; Values: default, off, dlss.\r\nupscaler = off\r\nvignette = default\r\n");
        write(&root.join("env.ini"), &format!("; env\r\nLARP_DATA_DIR = {}\r\nLARP_OWNED = ABC\r\n", root.join("data").display()));
        write(&root.join("bindings.ini"), "# keys\r\nAimSensitivity = 0.0015\r\nJump = Space # up\r\n");
        root
    }

    fn settings(root: &Path) -> PathBuf {
        root.join("data").join("7952987A").join("settings.ini")
    }

    /// ... and what the game is started with: the files of bin, and a copy of the game.
    fn playable(root: &Path) -> PathBuf {
        for file in ["hustler_game.dll", "render.pack", "D3D12/D3D12Core.dll", "hustler_builder.exe", "vcruntime140.dll"] {
            write(&root.join("bin").join(file), "...LARP_PC_SETTLE...");
        }
        let game = root.join("game");
        write(&game.join(crate::launcher::PROGRAM), "the game");
        write(&root.join("game-dir.txt"), &format!("{}\r\n", game.display()));
        game
    }

    /// The launcher in that folder: it writes, and starts nothing.
    fn launcher(root: &Path) -> Launcher {
        let mut l = Launcher::new(Some(root.to_owned()), false);
        l.no_spawn = true;
        // (Not the matter of a test: what this PC has.)
        l.pc = None;
        l
    }

    fn setting(l: &Launcher, key: &str) -> Item {
        Item::GameSet(l.game_rows.iter().position(|r| r.key == key).unwrap() as u16)
    }

    fn set(l: &mut Launcher, item: Item, value: &str) {
        let list = l.choices(item).unwrap().1;
        let at = list.iter().position(|v| v.0 == value).unwrap_or_else(|| panic!("{value} is none of {list:?}"));
        l.choose(item, at);
    }

    fn note(l: &Launcher) -> &str {
        l.note.as_ref().map_or("", |n| &n.0)
    }

    #[test]
    fn a_profile_saved_and_applied_puts_every_file_back() {
        let root = package("profile");
        let mut l = launcher(&root);
        assert_eq!(l.game_rows.len(), game::ROWS.len() + game::others().count());
        l.include_keys = true;
        l.series_s = true;
        l.set_option("priority", "normal");
        l.save_profile("Mine");
        let kept = read(&root.join("profiles").join("Mine.ini"));
        for line in ["console = s", "launcher.priority = normal", "game.* = default", "game.upscaler = off", "env.* = unset", "bindings.Jump = Space"] {
            assert!(kept.contains(&format!("{line}\r\n")), "{line}: {kept}");
        }
        // Where the player's things are and what they own is not a preset's matter.
        assert!(!kept.contains("LARP_"), "{kept}");
        // Other settings, options, switches and keys; then the profile: all of them are as they were.
        let up = setting(&l, "upscaler");
        set(&mut l, up, "dlss");
        let vignette = setting(&l, "vignette");
        set(&mut l, vignette, "off");
        l.set_option("priority", "high");
        l.series_s = false;
        l.prompt_done(Ask::Switch, "larp_vsync=1");
        assert!(read(&root.join("env.ini")).contains("LARP_VSYNC = 1\r\n"));
        more::set_line(&root.join("bindings.ini"), "Jump", Some("K")).unwrap();
        // (What it is anyway is written as such.)
        assert!(read(&settings(&root)).contains("upscaler = default\r\n") && read(&settings(&root)).contains("vignette = off\r\n"));
        l.apply_profile("Mine");
        assert_eq!((l.game_value("upscaler"), l.game_value("vignette"), l.ini.get("priority").as_str(), l.series_s), ("off", "default", "normal", true), "{}", note(&l));
        let env = read(&root.join("env.ini"));
        assert!(env.contains("LARP_OWNED = ABC") && env.contains("LARP_DATA_DIR") && !env.contains("LARP_VSYNC"), "env.ini: {env}");
        assert_eq!(more::value_in(&root.join("bindings.ini"), "Jump").as_deref(), Some("Space"));
        assert_eq!(l.profile.as_deref(), Some("Mine"));
        // Each file was copied before the launcher first wrote it.
        assert!(root.join("data").join("7952987A").join("settings.ini.before-launcher").is_file());
        assert!(root.join("env.ini.before-launcher").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_profile_of_fidelitys_launcher_is_understood() {
        let root = package("old-profile");
        let text = "; Fidelity Enhance launcher preset Old\r\nconsole = x\r\nlauncher.frame_rate = 141\r\nlauncher.upscaler_quality = performance\r\nlauncher.fp16 = on\r\n\
                    launcher.no_tearing = on\r\nlauncher.data_dir = default\r\nlauncher.mouse_invert = on\r\ngame.* = default\r\ngame.lod_scale = 2\r\ngame.enhance_drt = renodrt\r\n\
                    game.frame_rate = 60\r\nstyle.style = new\r\nenv.* = unset\r\nenv.LARP_LOG = info;x\r\n";
        write(&root.join("profiles").join("Old.ini"), text);
        let mut l = launcher(&root);
        l.apply_profile("Old");
        // The launcher's option counted more than its F10.
        assert_eq!((l.game_value("frame_rate"), l.game_value("upscaler_mode"), l.game_value("object_detail_distance"), l.game_value("upscaler")), ("141", "performance", "2", "default"));
        assert_eq!((l.ini.get("no_tearing").as_str(), l.env_value("LARP_LOG")), ("on", Some("info;x")));
        assert_eq!(more::value_in(&root.join("bindings.ini"), "InvertY").as_deref(), Some("1"));
        assert!(note(&l).contains("3 lines have nothing here"), "{}", note(&l));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_add_ons_are_one_line_of_env_ini() {
        let root = package("owned-dlc");
        let file = root.join("env.ini");
        let initial = "; keep\r\nLARP_OWNED = TEST00000001\r\nLARP_OTHER = on\r\nLARP_OWNED = TEST00000002\r\n";
        write(&file, initial);
        let mut l = launcher(&root);
        assert_eq!(l.owned_dlc(), "TEST00000002");
        assert!(!l.switch_rows.iter().any(|r| r.name == "LARP_OWNED"));
        l.activate(Item::OwnedDlc);
        assert_eq!(l.ask.take(), Some(Ask::OwnedDlc));
        l.prompt_done(Ask::OwnedDlc, "TEST00000003;x");
        assert_eq!(read(&file), initial);
        l.prompt_done(Ask::OwnedDlc, " Test00000001, TEST00000002, test00000001 ,");
        assert_eq!(l.owned_dlc(), "Test00000001,TEST00000002");
        assert_eq!(read(&file), "; keep\r\nLARP_OWNED = Test00000001,TEST00000002\r\nLARP_OTHER = on\r\n");
        l.prompt_done(Ask::Switch, "LARP_OWNED=test00000003");
        assert_eq!(l.owned_dlc(), "test00000003");
        l.reset(Item::OwnedDlc);
        assert_eq!((l.owned_dlc(), read(&file).as_str()), ("", "; keep\r\nLARP_OTHER = on\r\n"));
        l.read_only = true;
        l.prompt_done(Ask::OwnedDlc, "TEST00000001");
        assert_eq!(read(&file), "; keep\r\nLARP_OTHER = on\r\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_pages_have_their_rows() {
        let root = package("pages");
        more::set_line(&root.join("env.ini"), "LARP_RR", Some("on")).unwrap();
        more::set_line(&root.join("env.ini"), "LARP_STALL_S", Some("10")).unwrap();
        more::set_line(&settings(&root), "tree_bias", Some("0")).unwrap();
        let mut l = launcher(&root);
        // env.ini's LARP_RR has a row: it is set there, and listed nowhere else.
        assert_eq!(l.game_value("ray_reconstruction"), "on");
        assert!(!read(&root.join("env.ini")).contains("LARP_RR"));
        assert_eq!(note(&l), "Moved to their rows: Ray Reconstruction.");
        let advanced = l.page_groups("ADVANCED");
        assert_eq!(advanced[0], ("Switches in env.ini", vec![Item::Switch(0)]));
        assert_eq!((l.switch_rows[0].name, l.row(Item::Switch(0)).value.as_str()), ("LARP_STALL_S", "10"));
        // One for playing that is not set is offered, with a name of its own; set, it is among the others.
        let (title, more_switches) = advanced.last().unwrap();
        assert_eq!(*title, "More switches");
        assert!(more_switches.iter().all(|it| l.row(*it).is_default));
        let rain = *more_switches.iter().find(|it| l.row(**it).label == "Rain between missions").unwrap();
        l.step(rain, 1);
        assert!(read(&root.join("env.ini")).contains("LARP_RAIN_FIX = 1\r\n"));
        assert_eq!(l.page_groups("ADVANCED")[0].1.len(), 2);
        let rain = Item::Switch(l.switch_rows.iter().position(|r| r.name == "LARP_RAIN_FIX").unwrap() as u16);
        l.reset(rain);
        assert!(!read(&root.join("env.ini")).contains("LARP_RAIN_FIX"));
        // What is set in F10 and has no row is on GRAPHICS as long as it is.
        let other = game::others().find(|s| game::values(s.key).len() > 2).unwrap().key;
        assert!(l.page_groups("GRAPHICS").iter().all(|g| g.0 != "Others changed in F10"));
        let value = *game::values(other).last().unwrap();
        more::write_settings(&settings(&root), &[(other, value.to_owned())], false).unwrap();
        l.more_reload();
        let graphics = l.page_groups("GRAPHICS");
        assert_eq!(graphics.last().unwrap(), &("Others changed in F10", vec![setting(&l, other)]));
        for page in &PAGES {
            for (_, items) in l.page_groups(page.name) {
                for it in items {
                    let row = l.row(it);
                    assert!(!row.label.is_empty() && row.label != "Gone", "{it:?}");
                    assert!(!row.effect.is_empty() && !row.about.is_empty() || matches!(it, Item::Profile(_) | Item::Pc(_)), "{it:?}: {}", row.label);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn full_ray_traced_shadows_set_the_shadow_maps_and_give_them_back() {
        let root = package("with-full");
        let mut l = launcher(&root);
        let file = settings(&root);
        let is = |l: &Launcher, key: &str, value: &str| {
            assert_eq!(l.game_value(key), value, "{key}");
            assert!(read(&file).contains(&format!("{key} = {value}\r\n")), "{key} = {value}");
        };
        let put = |l: &mut Launcher, key: &str, value: &str| {
            let item = setting(l, key);
            set(l, item, value);
        };
        // The lamps' alone; Low is not Full; and back.
        put(&mut l, "local_shadow_quality", "high");
        put(&mut l, "rt_local_shadows", "low");
        is(&l, "local_shadow_quality", "high");
        put(&mut l, "rt_local_shadows", "full");
        is(&l, "local_shadow_quality", "low");
        assert_eq!(l.game_value("directional_shadow_quality"), "default");
        assert_eq!(note(&l), "Ray-traced lamp shadows: Full, and Lamp shadow maps to Low, for the next start.");
        put(&mut l, "rt_local_shadows", "low");
        is(&l, "local_shadow_quality", "high");
        // The sun's two; one changed since stays.
        put(&mut l, "directional_screen_space_shadow_quality", "0.5");
        put(&mut l, "rt_directional_shadows", "full");
        is(&l, "directional_shadow_quality", "1536");
        is(&l, "directional_screen_space_shadow_quality", "0");
        put(&mut l, "directional_shadow_quality", "4096");
        put(&mut l, "rt_directional_shadows", "low");
        is(&l, "directional_shadow_quality", "4096");
        is(&l, "directional_screen_space_shadow_quality", "0.5");
        // Full since an earlier start: back to the default.
        put(&mut l, "rt_local_shadows", "full");
        l.before_full.clear();
        put(&mut l, "rt_local_shadows", "low");
        is(&l, "local_shadow_quality", "default");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A preset in a folder nobody has played in: the options, a settings.ini made for it, the console; then another, and
    /// all back.
    #[test]
    fn a_preset_sets_its_own_settings_and_no_others() {
        let root = package("preset");
        std::fs::remove_dir_all(root.join("data")).unwrap();
        let mut l = launcher(&root);
        l.type_rate("73");
        let hdr = setting(&l, "hdr");
        set(&mut l, hdr, "on");
        assert!(l.preset_in_use(0), "the defaults are the first preset");
        for i in 0..PRESETS.len() {
            l.apply_preset(i);
            let p = &PRESETS[i];
            let on: Vec<usize> = (0..PRESETS.len()).filter(|&j| l.preset_in_use(j)).collect();
            assert_eq!(on, [i], "{}: {}", p.name, note(&l));
            assert_eq!(l.series_s, p.series_s);
            let text = read(&settings(&root));
            for (k, v) in p.game {
                assert!(text.contains(&format!("{k} = {v}\r\n")), "{}: {k} in {text}", p.name);
            }
            assert_eq!((l.game_value("frame_rate"), l.game_value("hdr")), ("73", "on"));
        }
        // The console is kept for the next time.
        l.apply_preset(PRESETS.len() - 1);
        assert!(Launcher::new(Some(root.clone()), true).series_s);
        l.reset_all();
        assert!(l.preset_in_use(0) && l.game_value("frame_rate") == "default" && l.env_value("LARP_DATA_DIR").is_some());
        // While somebody plays, wherever they started it, the game writes its settings itself.
        let playing = settings(&root).with_file_name("playing");
        let held = more::hold(&playing).unwrap();
        l.apply_preset(2);
        assert!(l.preset_in_use(0) && note(&l).contains("running"));
        // Nobody plays any more, but the PC went off before the game could take its file away: it is no reason not to play again.
        drop(held);
        assert!(playing.is_file() && !l.somebody_plays());
        l.apply_preset(2);
        assert!(l.preset_in_use(2), "{}", note(&l));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn what_fidelitys_launcher_wrote_goes_to_its_rows() {
        let root = package("fold");
        let old = "; Fidelity Enhance's options.\r\nframe_rate = uncapped\r\nhdr = on\r\nhdr_paper_white = 150\r\nvignette = off\r\ndepth_of_field = on\r\nupscaler_quality = quality\r\n\
                   mouse_sensitivity = 2.0\r\nvehicle_camera = off\r\nmovies = logos\r\nstream_budget = default\r\nfp16 = on\r\n";
        write(&root.join("options.ini"), old);
        write(&root.join("env.ini"), &format!("LARP_DATA_DIR = {}\r\nLARP_REFLEX = boost\r\nLARP_HDR = 0\r\nLARP_CONSOLE = series-s\r\nLARP_PRIORITY = normal\r\nLARP_VSYNC = 1\r\n", root.join("data").display()));
        write(&settings(&root).with_file_name("menu_style.ini"), "style = new\r\nstretch = 1\r\nstream_budget = 3000\r\n");
        // What a package came with counts less than all of it.
        let package = root.join("play-set.txt");
        write(&package, "# played with\r\nLARP_RR=on\r\nLARP_REFLEX=off\r\nLARP_FRAME_RATE=90\r\nLARP_PRIORITY=above\r\nLARP_SKIP_BINK=1\r\nLARP_VSYNC=0\r\nLARP_ELSE=1\r\n");
        let l = launcher(&root);
        let said = read(&settings(&root));
        for line in ["frame_rate = uncapped", "vignette = off", "dark_edges = off", "aim_vignette = off", "upscaler_mode = quality", "reflex = boost", "upscaler = off", "ray_reconstruction = on"] {
            assert!(said.contains(&format!("{line}\r\n")), "{line}: {said}");
        }
        // env.ini counted more than options.ini; and what an option was by itself is no choice.
        assert!(!said.contains("hdr = on") && !said.contains("hdr_interface_white") && !said.contains("depth_of_field"), "{said}");
        assert_eq!(["movies", "stretch", "stream_budget", "priority"].map(|key| l.ini.get(key)), ["logos", "on", "3000", "normal"]);
        assert!(read(&root.join("options.ini")).starts_with(ini::MARK));
        assert_eq!(read(&root.join(ini::BEFORE)), old);
        assert_eq!(read(&settings(&root).with_file_name("menu_style.ini")), "style = new\r\n");
        assert_eq!(read(&root.join("bindings.ini")), "# keys\r\nAimSensitivity = 0.00300\r\nJump = Space # up\r\nVehicleAutoCenter = off\r\n");
        assert_eq!(l.env_now.iter().skip(1).map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>(), ["LARP_VSYNC=1", "LARP_ELSE=1"]);
        assert!(!package.exists() && root.join("play-set.txt.before-launcher").is_file());
        assert!(l.series_s && note(&l).starts_with("Moved to their rows: the console, "), "{}", note(&l));
        // The rows show it, and nothing moves a second time.
        assert_eq!(l.row(Item::KeyOption(more::KEY_OPTIONS.iter().position(|of| of.name == "AimSensitivity").unwrap() as u8)).value, "2.0");
        assert!(launcher(&root).note.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_switch_that_no_row_understands_stays_and_counts() {
        let root = package("over");
        more::set_line(&root.join("env.ini"), "LARP_STREAM_BUDGET_MB", Some("lots")).unwrap();
        let l = launcher(&root);
        let budget = Item::Extra(ini::EXTRAS.iter().position(|e| e.key == "stream_budget").unwrap());
        assert_eq!(l.row(budget).effect, "LARP_STREAM_BUDGET_MB in env.ini counts over this.");
        assert!(read(&root.join("env.ini")).contains("lots"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn any_frame_rate_can_be_typed() {
        let root = package("rate");
        let mut l = launcher(&root);
        let rate = setting(&l, "frame_rate");
        let usual = "Default (120 fps)";
        for (typed, set, shown, at) in
            [("73", "73", "73 fps", 2), ("7", "7", "7 fps", 2), ("240", "240", "240 fps", 2), ("0", "uncapped", "Uncapped", 1), ("9999", "uncapped", "Uncapped", 1), ("", "uncapped", "Uncapped", 1), ("120", "default", usual, 0)]
        {
            l.type_rate(typed);
            assert_eq!((l.game_value("frame_rate"), l.row(rate).value.as_str(), l.at(rate)), (set, shown, Some(at)), "{typed}");
            assert_eq!(l.choices(rate).unwrap().1.len(), at.max(1) + 1);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_game_is_started_as_its_command_file_does() {
        let root = package("start");
        let mut l = launcher(&root);
        l.launch(false);
        assert!(l.spawned.is_empty() && note(&l).contains("hustler_game.dll"), "{}", note(&l));
        // CoinToss's release was put over this version's files.
        playable(&root);
        write(&root.join("bin").join("hustler_game.dll"), "plain Hustler's");
        l.launch(false);
        assert!(l.spawned.is_empty() && note(&l).contains("not this version's"), "{}", note(&l));
        let game = playable(&root);
        l.launch(false);
        // Nobody has made the program yet: that comes first. (In the test modes the next step does not wait for it.)
        let [make, play] = &l.spawned[..] else { panic!("{:?}", l.spawned) };
        let at = |path: &Path| path.display().to_string();
        let (exe, log) = (root.join("bin").join("FUNK.exe"), root.join("launcher-data").join("make.log"));
        assert_eq!(*make, format!("{} pc-program {} {} d137 > {}", at(&root.join("bin").join("hustler_builder.exe")), at(&game.join(crate::launcher::PROGRAM)), at(&exe), at(&log)));
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Hustler").join("cache");
        assert_eq!(
            *play,
            format!(
                "LARP_GAME_DIR={} LARP_DATA_DIR={} LARP_CACHE_DIR={} LARP_DSTORAGE_CACHE_GB=15 LARP_CONSOLE=series-x {} -skipToIIS > {}",
                at(&game),
                at(&root.join("data")),
                at(&local),
                at(&exe),
                at(&root.join("logs").join("play.log"))
            )
        );
        // It is made once, and again when the copy of the game or the builder is another one.
        write(&exe, "the PC program");
        l.spawned.clear();
        l.step(Item::SkipIntro, 1);
        l.launch(true);
        assert_eq!(l.spawned.len(), 1, "{:?}", l.spawned);
        assert!(l.spawned[0].contains("LARP_CONSOLE=series-s") && !l.spawned[0].contains("-skipToIIS"));
        assert!(l.made_from.is_some());
        write(&game.join(crate::launcher::PROGRAM), "another copy of the game");
        l.spawned.clear();
        l.launch(false);
        assert_eq!(l.spawned.len(), 2, "{:?}", l.spawned);
        // Everything is compiled with the same folders, and a log of its own.
        l.spawned.clear();
        l.activate(Item::CompileAll);
        assert!(l.spawned.last().unwrap().contains("LARP_PC_RENDER_COMPILE=") && l.spawned.last().unwrap().ends_with("compile.log"), "{:?}", l.spawned);
        // Fidelity's things are taken over from a folder of the player's choice.
        l.spawned.clear();
        l.test_pick = Some(root.join("Fidelity"));
        l.activate(Item::TakeOver);
        let settle = l.spawned.last().unwrap();
        assert!(settle.contains("LARP_PC_SETTLE=1") && settle.contains(&format!("LARP_FIDELITY_DIR={}", root.join("Fidelity").display())), "{settle}");
        write(&root.join("launcher-data").join("settle.log"), "ERROR the game cannot start: LARP_FIDELITY_DIR: Fidelity has kept nothing in X\n");
        l.job_ended(Job::Settle, 1);
        assert_eq!(note(&l), "LARP_FIDELITY_DIR: Fidelity has kept nothing in X");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The launcher as it is opened, on a PC whose NVIDIA driver has nothing but its usual room for shaders.
    fn crowded(root: &Path) -> Launcher {
        let mut l = launcher(root);
        l.pc = Some(more::Pc { nvidia: Some(24 << 30), vram_mb: 24 << 10, avx2: true, ..Default::default() });
        l.heap = Heap::Room(heap::Room { has: 512 << 20, wants: 2 << 30 });
        l
    }

    #[test]
    fn the_player_is_asked_once_for_nvidias_shader_heap() {
        let root = package("heap");
        playable(&root);
        let exe = root.join("bin").join("FUNK.exe");
        write(&exe, "the PC program");
        let asked = root.join("launcher-data").join("shader-heap.txt");
        let raise = format!("as administrator: --raise-shader-heap 2048 \"{}\"", exe.display());
        // Nothing starts before the answer.
        let mut l = crowded(&root);
        l.launch(true);
        assert!(l.ask.take() == Some(Ask::ShaderHeap) && l.spawned.is_empty() && l.doing().is_some(), "{:?}: {}", l.spawned, note(&l));
        let (_, question, _) = l.question(Ask::ShaderHeap);
        assert!(question.contains("only 512\u{a0}MB") && question.contains("should be 2\u{a0}GB"), "{question}");
        // Yes: an administrator is asked for that alone, and the game starts as was wanted, without one.
        l.prompt_done(Ask::ShaderHeap, "");
        let [first, play] = &l.spawned[..] else { panic!("{:?}", l.spawned) };
        assert_eq!(*first, raise);
        assert!(play.contains("LARP_CONSOLE=series-s") && !play.contains("administrator"), "{play}");
        assert!(l.row(Item::Heap).value == "2 GB" && l.job.is_none() && !asked.exists());
        // It is enough now.
        l.launch(false);
        assert!(l.ask.is_none() && l.spawned.len() == 3, "{:?}", l.spawned);

        // No, here or to Windows, or the driver does not do it: the game starts all the same, and that was the only time.
        for refused in [None, Some(heap::DECLINED), Some(-137i32 as u32)] {
            let _ = std::fs::remove_file(&asked);
            let mut l = crowded(&root);
            l.activate(Item::CompileAll);
            assert!(l.ask.take() == Some(Ask::ShaderHeap) && l.spawned.is_empty(), "{:?}", l.spawned);
            match refused {
                None => l.prompt_left(Ask::ShaderHeap),
                Some(code) => l.job_ended(Job::Heap, code),
            }
            assert!(l.spawned.len() == 1 && l.spawned[0].contains("LARP_PC_RENDER_COMPILE=") && l.job.is_none() && asked.is_file(), "{:?}", l.spawned);
            // What went wrong is said, and can be read again: the window may be gone when the game starts.
            let row = l.row(Item::Heap).effect;
            let [said, kept, shown] = [note(&l) == "The shader heap stays at 512 MB: NVIDIA's driver answered -137.", read(&asked).contains("-137"), row.contains("-137")];
            assert_eq!([said, kept, shown], [refused == Some(-137i32 as u32); 3], "{}; {}; {row}", note(&l), read(&asked));
            let mut l = crowded(&root);
            l.launch(false);
            assert!(l.ask.is_none() && l.spawned.len() == 1, "{:?}", l.spawned);
        }
        // That the game itself does not start counts for more than why there is no more room. (Here nothing starts.)
        let mut l = crowded(&root);
        std::fs::remove_file(&asked).unwrap();
        l.launch(false);
        l.job_ended(Job::Heap, -137i32 as u32);
        assert!(l.spawned.len() == 1 && note(&l).starts_with("Could not start bin\\FUNK.exe"), "{}", note(&l));
        // Somebody else starts it while the player is asked: nothing is left over that would start it once more later.
        let mut l = crowded(&root);
        std::fs::remove_file(&asked).unwrap();
        l.launch(false);
        let playing = root.join("data").join("7952987A").join("playing");
        let held = more::hold(&playing).unwrap();
        l.prompt_left(Ask::ShaderHeap);
        assert_eq!(note(&l), "The game is running already.");
        drop(held);
        std::fs::remove_file(playing).unwrap();
        l.go_on();
        assert!(l.spawned.is_empty() && l.job.is_none(), "{:?}", l.spawned);
        // The page This PC can do it still, and what is not asked for any more is forgotten then.
        let mut l = crowded(&root);
        assert!(l.page_groups("THIS PC").iter().any(|g| g.1.contains(&Item::Heap)) && matches!(l.row(Item::Heap).control, Control::Action("Raise")));
        l.activate(Item::Heap);
        assert!(l.spawned == [raise] && !asked.exists() && matches!(l.row(Item::Heap).control, Control::Action("Refresh")), "{:?}", l.spawned);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn nobody_is_asked_where_nothing_can_be_raised() {
        let root = package("no-heap");
        playable(&root);
        write(&root.join("bin").join("FUNK.exe"), "the PC program");
        let low = heap::Room { has: 512 << 20, wants: 1 << 30 };
        let theirs = Some(8 << 30);
        for (nvidia, heap) in [
            (None, Heap::Unknown),
            (None, Heap::Room(low)),
            (theirs, Heap::Unknown),
            (theirs, Heap::Unsaid("nvapi64.dll: not there".into())),
            (theirs, Heap::Room(heap::Room { has: 1 << 30, ..low })),
        ] {
            let mut l = crowded(&root);
            l.pc.as_mut().unwrap().nvidia = nvidia;
            l.heap = heap;
            l.launch(false);
            assert!(l.ask.is_none() && l.job.is_none() && l.spawned.len() == 1, "{nvidia:?} {:?}: {:?}", l.heap, l.spawned);
            assert_eq!(l.page_groups("THIS PC").iter().any(|g| g.1.contains(&Item::Heap)), nvidia.is_some());
            assert!(!matches!(l.row(Item::Heap).control, Control::Action("Raise")) || nvidia.is_none());
        }
        assert!(!root.join("launcher-data").join("shader-heap.txt").exists());
        // A driver that takes its time: the game starts without a question. What has been heard by the next start counts for that.
        let mut l = crowded(&root);
        l.heap = Heap::Unknown;
        l.launch(false);
        assert!(l.ask.is_none() && l.spawned.len() == 1, "{:?}", l.spawned);
        l.heap = Heap::Room(low);
        l.launch(false);
        assert!(l.ask == Some(Ask::ShaderHeap) && l.spawned.len() == 1, "{:?}", l.spawned);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The first start, with programs that do nothing but end: what each of them would have written is written here.
    #[test]
    fn a_first_start_goes_step_by_step() {
        let root = package("first");
        std::fs::remove_dir_all(root.join("data")).unwrap();
        std::fs::remove_file(root.join("bindings.ini")).unwrap();
        std::fs::remove_file(root.join("options.ini")).unwrap();
        let game = playable(&root);
        write(&root.join("game-dir.txt"), &format!("\u{feff}{}\r\n", game.join(crate::launcher::PROGRAM).display()));
        let shell = std::env::var_os("ComSpec").map_or_else(|| PathBuf::from(r"C:\windows\system32\cmd.exe"), PathBuf::from);
        for name in ["hustler_builder.exe", "FUNK.exe"] {
            std::fs::copy(&shell, root.join("bin").join(name)).unwrap();
        }
        let mut l = launcher(&root);
        l.no_spawn = false;
        assert!(l.first_page() == 0 && l.ready().is_ok(), "{:?}", l.ready());
        // What there is has no mark of ours: it is taken as it is if it is not older than its builder. Then the first start's
        // part is done alone. Nothing may be written before that.
        l.set_note("", crate::launcher::Tone::Dim);
        let hdr = setting(&l, "hdr");
        let at = l.choices(hdr).unwrap().1.iter().position(|v| v.0 == "on").unwrap();
        l.choose(hdr, at);
        assert!(!settings(&root).exists() && !note(&l).is_empty());
        l.launch(false);
        // game-dir.txt is as START.cmd reads it, and options.ini is there.
        assert_eq!(read(&root.join("game-dir.txt")), format!("{}\r\n", game.display()));
        assert!(root.join("options.ini").is_file());
        if matches!(l.job, Some((Job::Make, _))) {
            wait(&mut l, Job::Make);
        }
        assert!(matches!(l.job, Some((Job::Settle, _))), "{:?}: {}", l.job, note(&l));
        // ... which the game would do: here its files are written by hand. (For that time it has the folder for itself, and nobody plays.)
        let playing = root.join("data").join("7952987A").join("playing");
        write(&playing, "");
        let held = more::hold(&playing).unwrap();
        assert!(!l.somebody_plays());
        drop(held);
        std::fs::remove_file(playing).unwrap();
        write(&settings(&root), "[picture]\r\nhdr = on\r\n");
        write(&root.join("bindings.ini"), "# keys\r\nAimSensitivity = 0.0015\r\n");
        wait(&mut l, Job::Settle);
        // Then it plays, as was asked for in the beginning; and that has an end, and a run.
        assert!(l.game_running && l.job.is_none(), "{}", note(&l));
        assert!(l.game_value("hdr") == "on");
        for _ in 0..600 {
            l.poll();
            if !l.game_running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!l.game_running && l.runs.len() == 1, "{}", note(&l));
        assert!(root.join("launcher-data").join("logs").join(&l.runs[0].log).is_file());

        // Nobody has asked yet whether there is a Fidelity to go on with: the next time the launcher is open that comes first, once.
        let opened = || {
            let mut l = launcher(&root);
            l.no_spawn = false;
            l.go_on();
            l
        };
        let mut l = opened();
        assert!(matches!(l.job, Some((Job::Settle, _))), "{}", note(&l));
        wait(&mut l, Job::Settle);
        l.go_on();
        assert!(l.job.is_none(), "{}", note(&l));
        let told = root.join("data").join("7952987A").join("fidelity.txt");
        write(&told, r"D:\Fidelity\data\7952987A");
        let mut l = opened();
        assert!(l.job.is_none(), "{}", note(&l));
        // Who names one is asked again, and nothing else counts then. (Nothing comes of it here.)
        more::set_line(&root.join("env.ini"), "LARP_FIDELITY_DIR", Some("none")).unwrap();
        l.more_reload();
        l.want(Then::TakeOver(root.join("Fidelity")));
        assert!(matches!(l.job, Some((Job::Settle, _))) && !told.exists() && !read(&root.join("env.ini")).contains("LARP_FIDELITY_DIR"), "{}", note(&l));
        wait(&mut l, Job::Settle);
        assert_eq!((read(&told).as_str(), note(&l)), (r"D:\Fidelity\data\7952987A", "Nothing was taken over: what is here stays."));
        let _ = std::fs::remove_dir_all(&root);

        fn wait(l: &mut Launcher, job: Job) {
            for _ in 0..600 {
                if l.job.is_none_or(|(now, _)| now != job) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                l.poll();
            }
            panic!("{job:?} does not end: {}", note(l));
        }
        let _ = Ended::Game;
    }

    #[test]
    fn shadermaker_builds_missing_render_pack() {
        let root = package("shadermaker");
        let game = playable(&root);
        let pack = root.join("bin").join("render.pack");
        std::fs::remove_file(&pack).unwrap();
        let mut l = launcher(&root);
        // Without shadermaker.exe, missing() guides to SETUP.cmd / shadermaker.exe.
        let why = l.missing().expect("render.pack should be reported missing");
        assert!(why.contains("render.pack") && why.contains("shadermaker.exe") && !why.contains("CoinToss"), "{why}");
        // With bin\shadermaker.exe alongside it, missing() clears and launch() runs shadermaker.exe first.
        let shadermaker = root.join("bin").join("shadermaker.exe");
        write(&shadermaker, "shadermaker");
        assert!(l.missing().is_none(), "{:?}", l.missing());
        assert!(l.row(Item::Runtime).effect.contains("shadermaker.exe"));
        l.launch(false);
        let [shaders, make, play] = &l.spawned[..] else { panic!("{:?}", l.spawned) };
        let at = |path: &Path| path.display().to_string();
        let local = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Hustler").join("cache");
        assert_eq!(
            *shaders,
            format!(
                "{} make {} {} --cache {} > {}",
                at(&shadermaker),
                at(&game),
                at(&pack),
                at(&local),
                at(&root.join("launcher-data").join("shadermaker.log"))
            )
        );
        assert!(make.contains("pc-program"), "{make}");
        assert!(play.contains("LARP_CONSOLE=series-x"), "{play}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn startup_pc_warnings_detect_heap_and_system_issues() {
        let root = package("pc-warnings");
        let mut l = launcher(&root);
        // No PC info -> no warnings.
        assert!(l.pc_warnings().is_empty());
        // Healthy PC with enough shader heap -> no warnings.
        l.pc = Some(more::Pc {
            nvidia: Some(16 << 30),
            vram_mb: 16 << 10,
            ram_mb: 32 << 10,
            commit_mb: 64 << 10,
            disk_free_gb: 120.0,
            avx2: true,
            build: 26_100,
            hags: Some(true),
            runtime: true,
            ..Default::default()
        });
        l.heap = Heap::Room(heap::Room { has: 2 << 30, wants: 2 << 30 });
        assert!(l.pc_warnings().is_empty());
        // Low shader heap, HAGS off, missing VC++ runtime, low commit -> all reported with heap_low = true.
        l.heap = Heap::Room(heap::Room { has: 512 << 20, wants: 2 << 30 });
        let pc = l.pc.as_mut().unwrap();
        pc.hags = Some(false);
        pc.runtime = false;
        pc.commit_mb = 32 << 10;
        let w = l.pc_warnings();
        assert!(w.heap_low);
        assert_eq!(w.items.len(), 4, "{:?}", w.items);
        assert!(w.items[0].contains("shader heap"));
        assert!(w.items.iter().any(|s| s.contains("Visual C++")));
        assert!(w.items.iter().any(|s| s.contains("GPU scheduling")));
        assert!(w.items.iter().any(|s| s.contains("page file")));
        // Once heap is raised, heap_low clears.
        l.heap = Heap::Room(heap::Room { has: 2 << 30, wants: 2 << 30 });
        assert!(!l.pc_warnings().heap_low);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn build_shaders_row_and_activation() {
        let root = package("build-shaders-row");
        let game = playable(&root);
        let shadermaker = root.join("bin").join("shadermaker.exe");
        write(&shadermaker, "shadermaker");
        let pack = root.join("bin").join("render.pack");
        let mut l = launcher(&root);
        // When render.pack exists, row shows Ready + size and button is Rebuild.
        let row = l.row(Item::BuildShaders);
        assert_eq!(row.label, "Native shaders");
        assert!(row.value.starts_with("Ready ("), "{}", row.value);
        assert!(matches!(row.control, Control::Action("Rebuild")));
        assert!(!row.fixed);
        // Clicking Rebuild spawns shadermaker.exe even when render.pack already exists.
        l.activate(Item::BuildShaders);
        assert_eq!(l.spawned.len(), 1, "{:?}", l.spawned);
        assert!(l.spawned[0].contains("shadermaker.exe make") && l.spawned[0].contains(&game.display().to_string()), "{:?}", l.spawned);
        // When render.pack is missing, row flags it as Missing with Build Native Shaders button.
        std::fs::remove_file(&pack).unwrap();
        let row = l.row(Item::BuildShaders);
        assert_eq!(row.value, "Missing");
        assert!(matches!(row.control, Control::Action("Build Native Shaders")));
        assert!(row.fixed);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dwm_vram_warning_and_free_vram_row() {
        use crate::launcher::DwmVram;
        let root = package("dwm-vram-row");
        let mut l = launcher(&root);
        l.pc = Some(more::Pc {
            nvidia: Some(24 << 30),
            vram_mb: 24 << 10,
            ram_mb: 32 << 10,
            commit_mb: 64 << 10,
            disk_free_gb: 100.0,
            avx2: true,
            build: 26_100,
            hags: Some(true),
            runtime: true,
            ..Default::default()
        });
        l.heap = Heap::Room(heap::Room { has: 2 << 30, wants: 2 << 30 });
        l.dwm_vram = DwmVram::Mb(450);
        assert!(l.pc_warnings().is_empty());
        assert!(!l.row(Item::FreeVram).fixed);
        assert_eq!(l.row(Item::FreeVram).value, "450 MB");
        assert!(l.page_groups("THIS PC").iter().any(|g| g.1.contains(&Item::FreeVram)));

        l.dwm_vram = DwmVram::Mb(1450);
        let w = l.pc_warnings();
        assert!(!w.heap_low && w.dwm_vram_high);
        assert!(w.items.iter().any(|s| s.contains("1450 MB") && s.contains("dwm.exe")));
        assert!(l.row(Item::FreeVram).fixed);

        // Refuses while game is running.
        l.game_running = true;
        l.activate(Item::FreeVram);
        assert!(l.spawned.is_empty());
        assert!(l.note.as_ref().is_some_and(|(s, ..)| s.contains("Close the game first")));

        // Succeeds in test mode when game is not running.
        l.game_running = false;
        l.activate(Item::FreeVram);
        assert_eq!(l.spawned, ["free-stuck-vram"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn play_stage_milestones_from_log() {
        use crate::launcher::play_stage_from_log;
        assert!(play_stage_from_log("INFO starting up\r\n").contains("Starting FUNK 3"));
        assert!(
            play_stage_from_log("INFO texture detail fix: patched 42 shaders\r\n")
                .contains("First launch: shaders patched")
        );
        assert!(
            play_stage_from_log("INFO texture detail fix: done\r\nINFO the picture waits for pipelines\r\n")
                .contains("Compiling GPU pipelines")
        );
        assert!(
            play_stage_from_log("INFO the picture waits for pipelines\r\nINFO Ray Reconstruction: made for 2560x1440\r\n")
                .contains("DLSS / Ray Reconstruction active")
        );
        assert!(
            play_stage_from_log("INFO DLSS: 1 pictures made\r\n")
                .contains("DLSS / Ray Reconstruction active")
        );
    }
}
