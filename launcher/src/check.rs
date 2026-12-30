//! `--feature-test <dir>`: every row of every page is worked through the window's own handler of clicks and keys
//! (`App::apply`), in a folder made for it (`<dir>\launcher-test`, see [`package`]), and after each step the file is read that
//! has to say it. What each step did is a line of `<dir>\launcher-test.tsv`; what is not as it has to be is printed, and the
//! exit code is 1 then. Nothing is started or opened: what would have been is checked instead.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::*;
use crate::launcher::{Ask, Heap, OFTEN_MISSING, PROGRAM, TITLE};
use crate::{game, heap, ini, more};

/// A folder as the launcher finds it after a first start, with files that do nothing in the place of the programs. The
/// player's own folders are in there, too: `%LOCALAPPDATA%` is, for this process. (Called before there is another thread.)
pub fn package(dir: &Path) -> std::io::Result<PathBuf> {
    let dir = std::path::absolute(dir)?.join("launcher-test");
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    let root = dir.join("package");
    let data = dir.join("data").join(TITLE);
    let write = |at: PathBuf, text: &str| -> std::io::Result<()> {
        std::fs::create_dir_all(at.parent().unwrap_or(&dir))?;
        std::fs::write(at, text)
    };
    for file in ["hustler_builder.exe", "FUNK.exe", "render.pack", "render.pipelines", "D3D12/D3D12Core.dll", "vcruntime140.dll", "dlss/nvngx_dlss.dll", "dlss/nvngx_dlssd.dll", "streamline/sl.interposer.dll"] {
        write(root.join("bin").join(file), "a file of the launcher's test")?;
    }
    write(root.join("bin").join("hustler_game.dll"), "a file of the launcher's test: LARP_PC_SETTLE")?;
    let game = dir.join("game");
    write(game.join(PROGRAM), "a file of the launcher's test")?;
    write(game.join(OFTEN_MISSING), "a file of the launcher's test")?;
    write(root.join("game-dir.txt"), &format!("{}\r\n", game.display()))?;
    write(root.join("options.ini"), &ini::TEMPLATE.replace('\n', "\r\n"))?;
    write(root.join("env.ini"), &format!("LARP_DATA_DIR = {}\r\nLARP_CACHE_DIR = {}\r\n", dir.join("data").display(), dir.join("cache").display()))?;
    write(root.join("bindings.ini"), "# The keys.\r\nEnabled = 1\r\nAimSensitivity = 0.0015\r\nJump = Space\r\n")?;
    write(root.join("logs").join("play.log"), "INFO a log of the launcher's test\r\n")?;
    write(data.join("settings.ini"), "; The game's settings.\r\n[picture]\r\nupscaler = default\r\n\r\n[controller]\r\nds_haptics = default\r\n")?;
    write(data.join("saves").join("slot"), "a save")?;
    write(dir.join("cache").join("pipelines").join("some"), "made again")?;
    // SAFETY: there is one thread yet.
    unsafe { std::env::set_var("LOCALAPPDATA", dir.join("local")) };
    Ok(root)
}

/// What was looked at, and what is not as it has to be.
#[derive(Default)]
struct Record {
    lines: String,
    wrong: Vec<String>,
    looked: usize,
}

impl Record {
    fn same(&mut self, what: &str, is: &str, should: &str) {
        self.holds(&format!("{what}: {is:?}{}", if is == should { String::new() } else { format!(", not {should:?}") }), is == should);
    }

    fn holds(&mut self, what: &str, fine: bool) {
        self.looked += 1;
        let _ = writeln!(self.lines, "{}\t{}", if fine { "ok" } else { "WRONG" }, what.replace(['\r', '\n'], " "));
        if !fine {
            self.wrong.push(what.to_owned());
        }
    }
}

impl App {
    /// What the file of a row says, in the row's words.
    fn in_file(&self, item: Item) -> String {
        match item {
            Item::Extra(i) => more::value_in(&self.l.paths.ini, ini::EXTRAS[i].key).unwrap_or_default(),
            Item::GameSet(i) => {
                let key = self.l.game_rows[usize::from(i)].key;
                let said = self.l.settings_ini().map(|file| more::read_settings(&file)).unwrap_or_default();
                let said = said.into_iter().find(|s| s.0 == key).map(|s| s.1).filter(|said| said != "default");
                said.unwrap_or_else(|| game::usual(key).filter(|_| key != "frame_rate").unwrap_or("default").to_owned())
            }
            Item::KeyOption(i) => self.l.bindings().and_then(|file| more::value_in(&file, more::KEY_OPTIONS[usize::from(i)].name)).unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn said(&self) -> &str {
        self.l.note.as_ref().map_or("", |n| &n.0)
    }

    fn in_env(&self, name: &str) -> String {
        more::env_values(&self.l.paths.env).into_iter().rfind(|(n, _)| n == name).map(|(_, value)| value).unwrap_or_default()
    }

    /// 7. The keyboard, by way of whole frames as eframe makes them (of a window that nobody sees): what a prompt, a question and
    /// a field get of it, and that a key held down does nothing twice. (`now`: the time in the window that there is.)
    fn keyboard_checks(&mut self, now: f64, rec: &mut Record) {
        use egui::{Event, Key as K};
        let ctx = egui::Context::default();
        theme::load_fonts(&ctx);
        theme::style(&ctx);
        let mut time = now;
        // A frame so many seconds after the one before, and what is pressed in it.
        let mut frame = |app: &mut App, after: f64, events: Vec<Event>| {
            time += after;
            let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(W, H))), time: Some(time), events, ..Default::default() };
            eframe::App::raw_input_hook(app, &ctx, &mut raw);
            // (What it would draw nobody draws.)
            ctx.run_ui(raw, |ui| app.frame(ui)).textures_delta.clear();
        };
        let key = |key: K, pressed: bool| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Default::default() };
        let (down, up) = (|k: K| vec![key(k, true)], |k: K| vec![key(k, false)]);
        let text = |text: &str| -> Vec<Event> {
            let letter = |c: char| {
                let k = K::from_name(&c.to_uppercase().to_string()).unwrap_or(K::Space);
                [key(k, true), Event::Text(c.to_string()), key(k, false)]
            };
            text.chars().flat_map(letter).collect()
        };
        let typed = |app: &App| app.prompt.as_ref().map_or_else(|| "no prompt".to_owned(), |(ask, text)| format!("{ask:?}: {text}"));
        let on = |app: &mut App, name: &str, stop: Stop, part: usize| {
            app.page = page(name);
            app.kb = Some(Focus::Page(stop, part));
        };

        // A name is typed. The Enter that opened the prompt does not close it, and the one that closes it opens nothing.
        on(self, "PRESETS", Stop::Row(Line::Item(Item::ProfileNew)), 0);
        frame(self, 0.1, down(K::Enter));
        frame(self, 0.1, Vec::new());
        frame(self, 0.6, down(K::Enter));
        rec.same("a prompt by Enter, which is still held", &typed(self), "ProfileNew: ");
        frame(self, 0.1, up(K::Enter));
        frame(self, 0.1, text("mines"));
        frame(self, 0.1, [down(K::Backspace), up(K::Backspace), down(K::Tab), up(K::Tab)].concat());
        rec.same("... and a name typed", &typed(self), "ProfileNew: mine");
        frame(self, 0.1, down(K::Enter));
        frame(self, 0.6, down(K::Enter));
        frame(self, 0.1, Vec::new());
        rec.same("... Enter takes it, once", &format!("{}; {}", self.l.profiles.join(","), typed(self)), "mine; no prompt");
        frame(self, 0.1, up(K::Enter));
        frame(self, 0.1, down(K::Enter));
        frame(self, 0.1, up(K::Enter));
        frame(self, 0.1, text("other"));
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        rec.same("... Esc leaves it", &format!("{}; {}", self.l.profiles.join(","), typed(self)), "mine; no prompt");
        // The arrow keys go through what is typed.
        self.l.ask = Some(Ask::ProfileNew);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("abc"));
        for _ in 0..2 {
            frame(self, 0.1, [down(K::ArrowLeft), up(K::ArrowLeft)].concat());
        }
        frame(self, 0.1, text("x"));
        rec.same("the arrow keys in a prompt", &typed(self), "ProfileNew: axbc");
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        // What is no list of add-ons is not taken, now or when it has become one.
        self.l.ask = Some(Ask::OwnedDlc);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("a!"));
        frame(self, 0.1, [down(K::Enter), up(K::Enter)].concat());
        frame(self, 0.1, [down(K::Backspace), up(K::Backspace)].concat());
        frame(self, 0.1, Vec::new());
        rec.same("add-ons", &typed(self), "OwnedDlc: a");
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());

        // The caret is behind what stands there, wherever it was the last time.
        let profile = self.l.profile.take();
        for (name, more) in [("ab", "c"), ("performance", "2")] {
            self.l.profile = Some(name.to_owned());
            self.l.ask = Some(Ask::ProfileRename);
            frame(self, 0.1, Vec::new());
            frame(self, 0.1, text(more));
            rec.same(&format!("another name for {name}"), &typed(self), &format!("ProfileRename: {name}{more}"));
            frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        }
        self.l.profile = profile;

        // The question: a held Enter says nothing, nor does a key right after it has come, which was meant for something else.
        let low = |app: &mut App| {
            app.l.heap = Heap::Room(heap::Room { has: 512 << 20, wants: 2 << 30 });
            app.l.heap_seen = false;
            app.l.spawned.clear();
        };
        // (What is started, but for the game's program, which is made anew here.)
        let started = |app: &App| -> String {
            let all = app.l.spawned.iter().filter(|line| !line.contains("hustler_builder.exe"));
            let what = |line: &String| if line.starts_with("as administrator: --raise-shader-heap 2048 ") { "raised" } else if line.contains("LARP_CONSOLE=") { "played" } else { "?" };
            format!("{}; {}", app.prompt.as_ref().map_or("no prompt", |_| "a prompt"), all.map(what).collect::<Vec<_>>().join(", "))
        };
        low(self);
        on(self, "PLAY", Stop::Hero, 1);
        frame(self, 0.1, down(K::Enter));
        frame(self, 0.1, Vec::new());
        frame(self, 1.1, down(K::Enter));
        frame(self, 0.1, up(K::Enter));
        rec.same("the question by Enter, which was still held", &started(self), "a prompt; ");
        frame(self, 0.1, down(K::Enter));
        rec.same("... Enter is Yes", &started(self), "no prompt; raised, played");
        frame(self, 1.1, down(K::Enter));
        rec.same("... once", &started(self), "no prompt; raised, played");
        frame(self, 0.1, up(K::Enter));
        low(self);
        self.l.launch(false);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, down(K::Escape));
        frame(self, 1.1, down(K::Escape));
        frame(self, 0.1, up(K::Escape));
        rec.same("the question has just come: no key counts", &started(self), "a prompt; ");
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        rec.same("... Esc is No", &started(self), "no prompt; played");
        let _ = std::fs::remove_file(self.l.paths.root.join("launcher-data").join("shader-heap.txt"));
        // ... nor does the end of a line that the player goes on with, not having looked.
        low(self);
        self.l.launch(false);
        frame(self, 0.1, Vec::new());
        for _ in 0..3 {
            frame(self, 0.9, text("a"));
        }
        frame(self, 0.9, [down(K::Enter), up(K::Enter)].concat());
        rec.same("the question while somebody types on, and their Enter", &started(self), "a prompt; ");
        frame(self, 0.2, [down(K::Escape), up(K::Escape)].concat());
        rec.same("... and Esc after it", &started(self), "no prompt; played");
        let _ = std::fs::remove_file(self.l.paths.root.join("launcher-data").join("shader-heap.txt"));
        // It comes while something is typed, which is there again after it.
        self.l.ask = Some(Ask::ProfileNew);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("half"));
        low(self);
        self.l.launch(false);
        frame(self, 0.1, text("x"));
        frame(self, 0.6, text("y"));
        rec.same("the question while something is typed", &typed(self), "ShaderHeap: ");
        frame(self, 1.1, [down(K::Escape), up(K::Escape)].concat());
        frame(self, 0.0, Vec::new());
        frame(self, 0.1, text("way"));
        rec.same("... which goes on after it", &typed(self), "ProfileNew: halfway");
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        let _ = std::fs::remove_file(self.l.paths.root.join("launcher-data").join("shader-heap.txt"));
        self.l.heap = Heap::Room(heap::Room { has: 2 << 30, wants: 2 << 30 });

        // The frame rate, in its row. A key that is let go where nobody hears of it is up all the same.
        let rate = setting("frame_rate");
        self.page = PAGES.iter().position(|p| p.items().any(|it| it == rate)).unwrap_or(0);
        frame(self, 0.1, down(K::Num7));
        frame(self, 0.1, vec![Event::WindowFocused(false)]);
        let (at, c) = (ctx.input(|i| i.time), ctx.clone());
        self.apply(vec![Act::TypeRate(rate)], &c, at);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("75"));
        frame(self, 0.1, [down(K::Enter), up(K::Enter)].concat());
        rec.same("a frame rate typed by keys", &self.in_file(rate), "75");
        self.apply(vec![Act::Reset(rate)], &c, at);
        // The question comes in the middle of that, and is answered by a click, which does not take what is only half typed.
        self.apply(vec![Act::TypeRate(rate)], &c, at);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("7"));
        low(self);
        self.l.launch(false);
        frame(self, 0.1, Vec::new());
        frame(self, 0.6, Vec::new());
        let no = ctx.read_response(Id::unique(("answer", false))).map_or(egui::Pos2::ZERO, |button| button.rect.center());
        let button = |pressed: bool| vec![Event::PointerButton { pos: no, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }];
        frame(self, 0.1, vec![Event::PointerMoved(no)]);
        frame(self, 0.1, button(true));
        frame(self, 0.1, button(false));
        frame(self, 0.1, Vec::new());
        rec.same("the question while one is typed, and a click on No", &format!("{}; {}; {}", started(self), self.in_file(rate), self.typing.is_some()), "no prompt; played; default; true");
        frame(self, 0.1, text("80"));
        frame(self, 0.1, [down(K::Enter), up(K::Enter)].concat());
        rec.same("... after which it goes on", &self.in_file(rate), "80");
        self.apply(vec![Act::Reset(rate)], &c, at);
        let _ = std::fs::remove_file(self.l.paths.root.join("launcher-data").join("shader-heap.txt"));
        self.l.heap = Heap::Room(heap::Room { has: 2 << 30, wants: 2 << 30 });
        // Out of view, what is typed counts as it does after a click elsewhere, and the keys are the launcher's again.
        let middle = self.main_rect.center();
        let wheel = |lines: f32| -> Vec<Event> {
            let (unit, phase, source) = (egui::MouseWheelUnit::Line, egui::TouchPhase::Move, egui::MouseWheelSource::Wheel);
            vec![Event::PointerMoved(middle), Event::MouseWheel { unit, delta: vec2(0.0, lines), phase, source, modifiers: Default::default() }]
        };
        self.apply(vec![Act::TypeRate(rate)], &c, at);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("6"));
        frame(self, 0.1, wheel(-1.0));
        frame(self, 0.6, Vec::new());
        frame(self, 0.1, text("0"));
        rec.same("a frame rate, with the wheel turned a little", &format!("{}; {}", self.in_file(rate), self.typing.is_some()), "default; true");
        frame(self, 0.1, wheel(-50.0));
        frame(self, 0.6, Vec::new());
        frame(self, 0.6, Vec::new());
        rec.same("... and turned till nobody sees it", &format!("{}; {}", self.in_file(rate), self.typing.is_some()), "60; false");
        self.kb = None;
        frame(self, 0.1, [down(K::ArrowDown), up(K::ArrowDown)].concat());
        rec.holds("... the arrow keys go on", self.kb.is_some());
        self.apply(vec![Act::Reset(rate)], &c, at);
        // Its box is opened behind a prompt, behind which the wheel turns nothing: it is typed into when that is gone.
        self.scroll[self.page] = 0.0;
        self.l.ask = Some(Ask::ProfileNew);
        frame(self, 0.6, Vec::new());
        self.apply(vec![Act::TypeRate(rate)], &c, at);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, wheel(-50.0));
        rec.same("the wheel behind a prompt", &self.scroll[self.page].to_string(), "0");
        frame(self, 0.1, text("name"));
        rec.same("a prompt in front of the frame rate's box", &typed(self), "ProfileNew: name");
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("90"));
        frame(self, 0.1, [down(K::Enter), up(K::Enter)].concat());
        rec.same("... which takes the keys after it", &self.in_file(rate), "90");
        self.apply(vec![Act::Reset(rate)], &c, at);
        // The game begins: what is only half typed does not wait for its end.
        self.apply(vec![Act::TypeRate(rate)], &c, at);
        frame(self, 0.1, Vec::new());
        frame(self, 0.1, text("1"));
        self.l.minimise = true;
        self.comes_and_goes(&c);
        frame(self, 0.1, Vec::new());
        rec.same("the game begins while one is typed", &format!("{}; {}", self.in_file(rate), self.typing.is_some()), "default; false");
        // A list opened by a key is where its row is.
        let list = setting("resolution");
        self.page = PAGES.iter().position(|p| p.items().any(|it| it == list)).unwrap_or(0);
        self.kb = Some(Focus::Page(Stop::Row(Line::Item(list)), 0));
        frame(self, 0.6, Vec::new());
        frame(self, 0.1, [down(K::Enter), up(K::Enter)].concat());
        let there = self.popup.as_ref().map(|list| list.anchor.is_positive() && ctx.content_rect().intersects(list.anchor));
        rec.same("a list opened by Enter", &format!("{there:?}"), "Some(true)");
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        // ... and not where nobody sees its row.
        self.scroll[self.page] = 1e6;
        frame(self, 0.6, Vec::new());
        frame(self, 0.1, [down(K::Enter), up(K::Enter)].concat());
        rec.holds("a list whose row is scrolled away", self.popup.is_none());
        frame(self, 0.1, [down(K::Escape), up(K::Escape)].concat());
        (self.popup, self.kb) = (None, None);
    }

    /// Runs the checks; the exit code.
    pub(super) fn feature_checks(&mut self, ctx: &egui::Context, dir: &Path) -> i32 {
        let now = ctx.input(|i| i.time);
        let mut rec = Record::default();
        let act = |app: &mut App, a: Act| app.apply(vec![a], ctx, now);
        let test = self.l.paths.root.parent().map(Path::to_owned).unwrap_or_default();
        rec.same("ready", &format!("{:?}", self.l.ready()), &format!("{:?}", Ok::<_, String>(test.join("game"))));
        rec.same("the page at the start", PAGES[self.l.first_page()].name, "PLAY");
        // (Whatever card this PC has: one of NVIDIA's, with room enough.)
        let room = heap::Room { has: 2 << 30, wants: 2 << 30 };
        let _ = self.l.pc.as_mut().map(|pc| pc.nvidia = Some(24 << 30));
        self.l.heap = Heap::Room(room);

        // 1. Every row of every page: each of its values, then back to its default.
        for (pi, page) in PAGES.iter().enumerate() {
            act(self, Act::Page(pi));
            let items: Vec<Item> = self.l.page_groups(page.name).into_iter().flat_map(|g| g.1).filter(|it| !matches!(it, Item::Switch(_))).collect();
            for item in items {
                let row = self.l.row(item);
                match row.control {
                    Control::Choice { key, values, .. } => {
                        for (j, (value, label)) in values.iter().enumerate() {
                            act(self, Act::Choose(item, j));
                            let what = format!("{}: {key} = {value}", page.name);
                            rec.same(&format!("{what}, shown"), &self.l.row(item).value, label);
                            rec.same(&format!("{what}, in the file"), &self.in_file(item), value);
                        }
                        act(self, Act::Reset(item));
                        rec.holds(&format!("{}: {key} back at its default ({})", page.name, self.l.row(item).value), self.l.row(item).is_default);
                    }
                    Control::Toggle(on) => {
                        act(self, Act::Step(item, 1));
                        rec.holds(&format!("{}: {} turned", page.name, row.label), matches!(self.l.row(item).control, Control::Toggle(is) if is != on));
                        act(self, Act::Reset(item));
                        rec.holds(&format!("{}: {} back", page.name, row.label), self.l.row(item).is_default);
                    }
                    _ => rec.holds(&format!("{}: {} ({}), {}", page.name, row.label, row.value, row.effect), !row.label.is_empty()),
                }
            }
        }
        // The switches go by their names: one that is set has another place.
        act(self, Act::Page(page("ADVANCED")));
        let names: Vec<&'static str> = self.l.switch_rows.iter().map(|r| r.name).collect();
        rec.holds(&format!("{} switches are offered", names.len()), names.len() > 5);
        for name in names {
            let of = |app: &App| app.l.switch_rows.iter().position(|r| r.name == name).map_or(Item::SwitchOther, |i| Item::Switch(i as u16));
            let values = self.l.choices(of(self)).map(|c| c.1).unwrap_or_default();
            for (j, (value, label)) in values.iter().enumerate().rev() {
                let item = of(self);
                act(self, Act::Choose(item, j));
                rec.same(&format!("{name} = {value}, in env.ini"), &self.in_env(name), value);
                rec.same(&format!("{name} = {value}, shown"), &self.l.row(of(self)).value, label);
            }
            rec.holds(&format!("{name} is not in env.ini any more"), more::env_values(&self.l.paths.env).iter().all(|(n, _)| n != name));
        }
        rec.holds("everything is at its default", self.l.preset_in_use(0) && self.l.game_rows.iter().all(|r| r.is_default()));

        // 2. The folders: Browse (the picker's answer given), Open, Default, Folder again, one that is refused.
        for (i, key) in FOLDER_KEYS.iter().enumerate() {
            let pick = test.join(format!("picked-{i}"));
            let _ = std::fs::create_dir_all(&pick);
            self.l.test_pick = Some(pick.clone());
            act(self, Act::Activate(Item::Folder(i)));
            rec.same(&format!("{key} chosen"), &self.in_env(key), &pick.display().to_string());
            rec.holds(&format!("{key}: its row says a folder"), matches!(self.l.row(Item::Folder(i)).control, Control::Folder { word: false, .. }));
            act(self, Act::OpenFolder(i));
            rec.same(&format!("{key} opened"), self.l.spawned.last().map_or("", |s| s), &format!("open {}", pick.display()));
            if i == 1 {
                rec.holds("the saves went along", pick.join(TITLE).join("saves").join("slot").is_file());
            }
            act(self, Act::FolderMode(i, false));
            rec.same(&format!("{key} as usual"), &self.in_env(key), "");
            act(self, Act::FolderMode(i, true));
            rec.same(&format!("{key} again"), &self.in_env(key), &pick.display().to_string());
            let tree = test.join("tree");
            let _ = std::fs::create_dir_all(tree.join("inside"));
            let _ = std::fs::write(tree.join(".larp-root"), "");
            self.l.test_pick = Some(tree.join("inside"));
            act(self, Act::Activate(Item::Folder(i)));
            rec.same(&format!("{key}: not in a source tree ({})", self.said()), &self.in_env(key), &pick.display().to_string());
        }

        // 3. The presets, then everything back (at the second click).
        for (i, p) in crate::presets::PRESETS.iter().enumerate() {
            act(self, Act::Activate(Item::Preset(i)));
            let on: Vec<usize> = (0..crate::presets::PRESETS.len()).filter(|&j| self.l.preset_in_use(j)).collect();
            rec.holds(&format!("{} is in use: {}", p.name, self.said()), on == [i] && self.l.series_s == p.series_s);
        }
        act(self, Act::ResetAll);
        rec.holds("everything back: asked first", !self.l.preset_in_use(0));
        act(self, Act::ResetAll);
        rec.holds("everything is back", self.l.preset_in_use(0) && self.l.game_rows.iter().all(|r| r.is_default()));
        // The frame rate: any number, 0 for none, and what is no number left alone.
        for (text, value) in [("73", "73"), ("240", "240"), ("1000", "uncapped"), ("0", "uncapped"), ("x", "uncapped"), ("120", "default")] {
            act(self, Act::Rate(setting("frame_rate"), text.to_owned()));
            rec.same(&format!("a frame rate typed: {text}"), &self.in_file(setting("frame_rate")), value);
        }
        // A page back to its defaults: other pages and the folders stay.
        let (tearing, hdr, priority) = (extra("no_tearing"), setting("hdr"), extra("priority"));
        for item in [tearing, hdr, priority] {
            act(self, Act::Step(item, 1));
        }
        let display = page("DISPLAY");
        act(self, Act::ResetPage(display));
        rec.holds("a page back: asked first", !self.l.row(hdr).is_default);
        act(self, Act::ResetPage(display));
        rec.holds("a page is back, and no other", [tearing, hdr].iter().all(|&it| self.l.row(it).is_default) && !self.l.row(priority).is_default);
        act(self, Act::Reset(priority));

        // 4. A preset of the player's: saved, applied after a change, renamed, deleted.
        act(self, Act::Step(hdr, 1));
        self.l.prompt_done(Ask::ProfileNew, "Mine");
        act(self, Act::Reset(hdr));
        act(self, Act::Activate(Item::Profile(0)));
        rec.holds(&format!("a preset of the player's: {}", self.said()), !self.l.row(hdr).is_default);
        self.l.prompt_done(Ask::ProfileRename, "Mine: 2");
        rec.same("... renamed", &self.l.profiles.join(","), "Mine_ 2");
        act(self, Act::Activate(Item::ProfileDelete));
        rec.holds("... deleted: asked first", self.l.profiles.len() == 1);
        act(self, Act::Activate(Item::ProfileDelete));
        rec.holds("... deleted", self.l.profiles.is_empty());
        act(self, Act::Reset(hdr));

        // 5. What the buttons would start or open.
        let bin = |file: &str| self.l.paths.bin.join(file).display().to_string();
        let (exe, bin_dir) = (bin("FUNK.exe"), self.l.paths.bin.display().to_string());
        let root = self.l.paths.root.clone();
        let under = |name: &str| format!("open {}", root.join(name).display());
        let started = |app: &mut App, a: Act| {
            let before = app.l.spawned.len();
            app.apply(vec![a], ctx, now);
            app.l.spawned.get(before..).unwrap_or_default().join(" | ")
        };
        let x = started(self, Act::Activate(Item::PlayX));
        rec.holds(&format!("Play: {x}"), x.contains("LARP_CONSOLE=series-x") && x.contains("-skipToIIS") && x.contains(&exe) && !x.contains(" | "));
        act(self, Act::Step(Item::SkipIntro, 1));
        let s = started(self, Act::Activate(Item::PlayS));
        rec.holds(&format!("Play as Series S, with the intro: {s}"), s.contains("LARP_CONSOLE=series-s") && !s.contains("-skipToIIS"));
        act(self, Act::Reset(Item::SkipIntro));
        // With too little room for its shaders the game waits for an answer: No, and the next time nobody asks; Yes, and it is raised.
        self.l.heap = Heap::Room(heap::Room { has: 512 << 20, ..room });
        self.l.heap_seen = false;
        let nothing = started(self, Act::Activate(Item::PlayX));
        rec.holds("NVIDIA's shader heap: asked first", nothing.is_empty() && self.l.ask.take() == Some(Ask::ShaderHeap));
        let before = self.l.spawned.len();
        self.l.prompt_left(Ask::ShaderHeap);
        rec.holds("... left as it is, and the game starts", self.l.spawned.len() == before + 1 && self.l.spawned[before].contains(&exe));
        let raised = started(self, Act::Activate(Item::Heap));
        rec.same("... raised", &raised, &heap::line(&self.l.paths.exe, 2 << 30));
        rec.same("... as its row says", &self.l.row(Item::Heap).value, "2 GB");
        let all = started(self, Act::Activate(Item::CompileAll));
        rec.holds(&format!("Compile: {all}"), all.contains("LARP_PC_RENDER_COMPILE="));
        for (item, opens) in [
            (Item::Log, under("logs\\play.log")),
            (Item::Logs, under("logs")),
            (Item::ZipLogs, under("logs")),
            (Item::EnvIni, under("env.ini")),
            (Item::KeysFile, under("bindings.ini")),
            (Item::ProfilesFolder, under("profiles")),
            (Item::BackupsFolder, under("launcher-data\\save-backups")),
            (Item::Runtime, format!("open {bin_dir}")),
            (Item::CacheOpen, format!("open {}", test.join("picked-0").display())),
        ] {
            let opened = started(self, Act::Activate(item));
            rec.same(&format!("{item:?}"), &opened, &opens);
        }
        let zip = std::fs::read_dir(root.join("logs")).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".zip"));
        rec.holds("the logs are in a zip", zip);
        act(self, Act::Activate(Item::BackupNow));
        rec.holds(&format!("the saves are copied: {}", self.said()), root.join("launcher-data").join("save-backups").read_dir().is_ok_and(|mut d| d.next().is_some()));
        // (Of a folder that the player chose for the cache only what the game made goes.)
        let [compiled, other] = ["picked-0/pipelines/some", "picked-0/somebody's"].map(|file| test.join(file));
        let _ = std::fs::create_dir_all(test.join("picked-0").join("pipelines"));
        let _ = (std::fs::write(&compiled, ""), std::fs::write(&other, ""));
        act(self, Act::Activate(Item::CacheClear));
        rec.holds("the cache: asked first", compiled.exists());
        act(self, Act::Activate(Item::CacheClear));
        rec.holds("the cache is empty, and nothing else is gone", !compiled.exists() && other.exists());
        // The game: the picker's answer, one that is something else, and what START.cmd reads then.
        self.l.test_pick = Some(PathBuf::from(&exe));
        act(self, Act::Activate(Item::Program));
        rec.holds(&format!("another program is refused: {}", self.said()), self.l.ready().is_ok() && self.said().contains(PROGRAM));
        let other = test.join("another copy");
        let _ = std::fs::create_dir_all(&other);
        let _ = std::fs::write(other.join(PROGRAM), "another");
        self.l.test_pick = Some(other.join(PROGRAM));
        act(self, Act::Activate(Item::Program));
        rec.same("game-dir.txt", &std::fs::read_to_string(&self.l.paths.game_file).unwrap_or_default(), &format!("{}\r\n", other.display()));
        // (That one has nothing but the program. A copy that is not whole is named, and may be played all the same.)
        let said = self.l.row(Item::Program).effect;
        rec.holds(&format!("a copy that is not whole: {said}"), said.contains(OFTEN_MISSING) && self.l.ready().is_ok());
        let missing = other.join(OFTEN_MISSING);
        let _ = missing.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(missing, "");
        let said = self.l.row(Item::Program).effect;
        rec.holds(&format!("... and a whole one: {said}"), said.ends_with("another copy"));

        // 6. The status beside the window's buttons.
        rec.same("the status when all is ready", &format!("{:?}", self.status()), "None");
        let pack = self.l.paths.bin.join("render.pack");
        let away = pack.with_extension("away");
        let _ = std::fs::rename(&pack, &away);
        rec.holds(&format!("... without render.pack: {:?}", self.status()), self.status().is_some_and(|s| s.0.contains("render.pack")));
        let _ = std::fs::rename(&away, &pack);
        if let Some(playing) = self.l.title_dir().map(|dir| dir.join("playing")) {
            let held = more::hold(&playing);
            self.l.reload();
            rec.holds(&format!("... while somebody plays: {:?}", self.status()), self.status().is_some_and(|s| s.0.contains("running")));
            let was = self.in_file(hdr);
            act(self, Act::Step(hdr, 1));
            rec.same("... no setting is written then", &self.in_file(hdr), &was);
            drop(held);
            self.l.reload();
            rec.same("... and when only its file is left", &format!("{}; {:?}", playing.is_file(), self.status()), "true; None");
            let _ = std::fs::remove_file(&playing);
            self.l.reload();
        }
        rec.same("... and after that", &format!("{:?}", self.status()), "None");

        self.keyboard_checks(now, &mut rec);

        let file = dir.join("launcher-test.tsv");
        if let Err(e) = std::fs::write(&file, &rec.lines) {
            eprintln!("{}: {e}", file.display());
            return 2;
        }
        println!("{} things looked at, {} of them wrong: {}", rec.looked, rec.wrong.len(), file.display());
        for wrong in &rec.wrong {
            println!("WRONG {wrong}");
        }
        i32::from(!rec.wrong.is_empty())
    }
}
