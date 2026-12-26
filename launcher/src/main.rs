//! Fidelity's launcher in egui (Fidelity-Enhance's, ported from bandaid-enhance's) for Hustler, made for the mouse, in
//! Kelvaroq's look: PLAY and PRESETS, the settings by what they do, the controls and the machine (launcher.rs `PAGES`). It
//! reads and writes options.ini, game-dir.txt, env.ini, profiles\*.ini, bindings.ini and the game's settings.ini, makes
//! the game's PC program from the player's copy as SETUP.cmd does, and starts it as START.cmd does.
//!
//! `Fidelity-Enhance [--root <folder>]`: the launcher (the folder: where START.cmd and bin\hustler_game.dll are; found
//! above the program when left out).
//! `Fidelity-Enhance --shot <file.png> [--root <folder>]`: a picture of each page (and of an open list),
//! settled after its arrival, as `<file>-NN-<page>.png` beside `<file.png>`; nothing is written but those
//! pictures and nothing is started. The window opens off the screen and inactive, and closes when done.
//! `--feature-test <dir>`: every row worked through the window's handler of clicks and keys, in a folder made for it in
//! `<dir>` (see check.rs); 0 if all is as it has to be. `--sample <dir>` (with --shot, and --click-test for a run of clicks
//! that change the files) takes such a folder, too.
//! `--onscreen` (with --shot): the window on the screen at (40, 40), above the others and inactive, for checks of
//! what only the screen shows (the window's square corners, maximising).
//! `Fidelity-Enhance --raise-shader-heap <MB> <program>`: no window; what the launcher starts as an administrator, for one
//! setting of NVIDIA's driver (see heap.rs).

#![windows_subsystem = "windows"]

mod app;
mod game;
mod gpumem;
mod heap;
mod ini;
mod launcher;
mod launcher_more;
mod more;
mod png;
mod presets;
mod sauce;
mod sys;
mod theme;

use std::path::PathBuf;

use eframe::egui;

fn main() {
    // (Before all else: with an administrator's rights nothing else is done.)
    let mut all = std::env::args_os().skip(1);
    if all.next().is_some_and(|first| first == heap::RAISE) {
        std::process::exit(heap::raise(all));
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let mut root = value("--root").map(PathBuf::from);
    let shot = value("--shot").map(PathBuf::from);
    // `--click-test` (with --shot and --root): clicks that change the files, for a copy of the folder.
    let clicks = args.iter().any(|a| a == "--click-test");
    let check = value("--feature-test").map(PathBuf::from);
    let onscreen = args.iter().any(|a| a == "--onscreen");
    if let Some(dir) = check.clone().or_else(|| value("--sample").filter(|_| shot.is_some()).map(PathBuf::from)) {
        match app::test_package(&dir) {
            Ok(made) => root = Some(made),
            Err(e) => {
                eprintln!("{}: {e}", dir.display());
                std::process::exit(2);
            }
        }
    }
    if clicks && (shot.is_none() || root.is_none()) {
        eprintln!("--click-test needs --shot <file.png> and --sample <dir>, or --root <a copy of the folder>");
        std::process::exit(2);
    }
    if args.iter().any(|a| a == "--shot") && shot.is_none() {
        eprintln!("--shot <file.png> [--root <folder>]");
        std::process::exit(2);
    }
    sys::init_com();

    // `--idle-test <seconds>`: the window off the screen for that long, then how many frames it drew (an idle
    // window should draw only its first few).
    let idle: Option<f64> = value("--idle-test").and_then(|v| v.parse().ok());
    let tested = shot.is_some() || idle.is_some() || check.is_some();
    let offscreen = tested && !onscreen;
    let mut l = launcher::Launcher::new(root, (shot.is_some() && !clicks) || idle.is_some());
    l.no_spawn = tested;
    // The layout is W x H points; on a screen too small for it the whole window is zoomed down to fit.
    let zoom = if tested {
        1.0
    } else {
        match sys::work_area() {
            Some((w, h)) => {
                let s = sys::system_scale();
                let (w, h) = (w as f32 / s, h as f32 / s);
                (w * 0.94 / app::W).min(h * 0.94 / app::H).min(1.0).max(0.6)
            }
            None => 1.0,
        }
    };
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("FUNK 3 Launcher")
        .with_inner_size([app::W * zoom, app::H * zoom])
        // Resizable from its edges and corners (app.rs's grips), down to MIN_W x MIN_H.
        .with_resizable(true)
        .with_maximize_button(true)
        .with_min_inner_size([app::MIN_W * zoom, app::MIN_H * zoom])
        .with_decorations(false)
        .with_icon(theme::window_icon());
    if onscreen && tested {
        viewport = viewport.with_position([40.0, 40.0]).with_active(false).with_taskbar(false).with_window_level(egui::WindowLevel::AlwaysOnTop);
    } else if offscreen {
        // Off the screen, not taking the focus, not on the taskbar: nothing of it shows while the pictures are made.
        viewport = viewport.with_position([-12000.0, -12000.0]).with_active(false).with_taskbar(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        centered: !tested,
        ..Default::default()
    };
    let shots = shot.as_deref().map(|p| app::Shots::new(p, clicks, onscreen));
    let check_dir = check.clone();
    if let Some(s) = &shots {
        if let Err(e) = std::fs::create_dir_all(&s.dir) {
            eprintln!("{}: {e}", s.dir.display());
            std::process::exit(1);
        }
    }
    let result_code = std::sync::Arc::new(std::sync::atomic::AtomicI32::new(0));
    let saved = std::sync::Arc::new(std::sync::Mutex::new(Vec::<PathBuf>::new()));
    let failed = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let frames = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (rc, sv, fl, fr) = (result_code.clone(), saved.clone(), failed.clone(), frames.clone());
    let run = eframe::run_native(
        "FUNK 3 Launcher",
        options,
        Box::new(move |cc| {
            let mut app = app::App::new(cc, l, zoom, shots, tested);
            app.check = check_dir.clone();
            if let Some(secs) = idle {
                let ctx = cc.egui_ctx.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs_f64(secs));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx.request_repaint();
                });
            }
            Ok(Box::new(Done { app, rc, sv, fl, fr }))
        }),
    );
    if let Err(e) = run {
        if shot.is_some() {
            eprintln!("the window could not start: {e}");
            std::process::exit(1);
        }
        message(&format!("The launcher could not start: {e}"));
        return;
    }
    if let Some(secs) = idle {
        println!("frames drawn in {secs} s: {}", frames.load(std::sync::atomic::Ordering::SeqCst));
        return;
    }
    if check.is_some() {
        std::process::exit(result_code.load(std::sync::atomic::Ordering::SeqCst));
    }
    if shot.is_some() {
        for p in saved.lock().unwrap().iter() {
            println!("{}", p.display());
        }
        if let Some(f) = failed.lock().unwrap().as_ref() {
            eprintln!("shot: {f}");
        }
        std::process::exit(result_code.load(std::sync::atomic::Ordering::SeqCst));
    }
}

/// The app, handing its pictures' outcome back to `main` when the window closes.
struct Done {
    app: app::App,
    rc: std::sync::Arc<std::sync::atomic::AtomicI32>,
    sv: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>,
    fl: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    fr: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl eframe::App for Done {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        eframe::App::logic(&mut self.app, ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        eframe::App::ui(&mut self.app, ui, frame);
        self.fr.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.app.shots.is_none() {
            self.rc.store(self.app.exit_code.load(std::sync::atomic::Ordering::SeqCst), std::sync::atomic::Ordering::SeqCst);
        }
        if let Some(s) = &self.app.shots {
            *self.sv.lock().unwrap() = s.saved.clone();
            *self.fl.lock().unwrap() = s.failed.clone();
            self.rc.store(self.app.exit_code.load(std::sync::atomic::Ordering::SeqCst), std::sync::atomic::Ordering::SeqCst);
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        eframe::App::raw_input_hook(&mut self.app, ctx, raw);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        eframe::App::clear_color(&self.app, visuals)
    }
}

fn message(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
    use windows::core::{HSTRING, w};
    // SAFETY: a plain message box with no owner.
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("FUNK 3 Launcher"), MB_ICONERROR);
    }
}
