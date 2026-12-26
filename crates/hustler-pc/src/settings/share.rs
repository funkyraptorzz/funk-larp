//! The player's settings as a file for others, and the menu's one step to a game that runs faster. (Both are Fidelity's. It reads the file we write, and
//! we read the one it writes.)
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::*};

use larp_game::settings::{Page, SETTINGS, Setting};

use super::file::File;
use super::{OTHERS, Opt, brought, choose_all, idle, read_as, state, waits_for_start, write};

/// That file, beside the settings.
pub(crate) const NAME: &str = "larp-settings-export.ini";
/// What is of this PC and its screen alone, or of whoever sits before it.
const OWN: [&str; 6] = ["resolution", "display_mode", "hdr", "hdr_interface_white", "hdr_brightest", "language"];
/// No list of settings is larger.
const LARGEST: u64 = 1 << 20;

/// An option of the menu that others can have use of.
fn shared(of: &Setting) -> bool {
    !of.ini_only() && !idle(of) && of.page != Page::Unread && !OWN.contains(&of.key)
}

/// The file's text, and how many options are in it.
fn text(opts: &[Opt]) -> (String, usize) {
    let lines: Vec<_> = opts.iter().filter(|o| shared(o.def)).map(|o| format!("{} = {}\r\n", o.def.key, o.chosen())).collect();
    let head = "; Settings of the game's menu (F10), for others: \"Import settings\" there takes them. What is of one PC alone is not in it: the screen, folders, the\r\n\
        ; language, and the keys.\r\n\r\n[larp-settings]\r\nformat = larp-settings\r\nversion = 1\r\n\r\n[settings]\r\n";
    (format!("{head}{}", lines.concat()), lines.len())
}

/// Writes that file, and shows it in its folder. How many options are in it.
pub(crate) fn export() -> Result<(usize, PathBuf), String> {
    let (path, (text, many)) = state().as_ref().map(|s| (s.path.with_file_name(NAME), text(&s.opts))).ok_or("there are no settings")?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    let name = path.display().to_string();
    // (Explorer has its own way to be told, and says 1 when all is well.)
    let shown = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", name.strip_prefix(r"\\?\").unwrap_or(&name))).spawn();
    if let Err(e) = shown {
        tracing::warn!("settings: Explorer does not show {name}: {e}");
    }
    Ok((many, path))
}

/// What a file for others says, as `settings.ini` would have it. (Fidelity's has another part for what it keeps beside its settings. The keys are left out:
/// here they are a file of their own.)
fn theirs(text: &str) -> Result<String, String> {
    let (mut settings, mut menu, mut part) = (String::new(), String::new(), String::new());
    for line in text.trim_start_matches('\u{feff}').lines() {
        if let Some(name) = line.trim().strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            part = name.trim().to_ascii_lowercase();
            continue;
        }
        let to = match &*part {
            "larp-settings" => match line.split_once('=').map(|(key, value)| (key.trim(), value.trim())) {
                Some(("version", version)) if version != "1" => return Err(format!("it is of a kind that is not known yet ({version})")),
                _ => continue,
            },
            "controls" => continue,
            "menu" => &mut menu,
            _ => &mut settings,
        };
        to.push_str(line);
        to.push('\n');
    }
    Ok(brought(&settings, &menu, &mut Vec::new()))
}

/// What came of a file: so many options are as it says, so many it has something for that cannot be, and so many nobody here knows; and whether some of them
/// count from the next start on.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Taken {
    pub(crate) options: usize,
    pub(crate) skipped: usize,
    pub(crate) unknown: usize,
    pub(crate) later: bool,
}

/// The options a file for others has something for.
fn sorted(text: &str) -> Result<(Vec<(&'static Setting, String)>, Taken), String> {
    let file = File::parse(&theirs(text)?);
    let (mut all, mut taken) = (Vec::new(), Taken::default());
    for e in file.entries() {
        match SETTINGS.iter().find(|of| of.key == e.key) {
            Some(of) if shared(of) && read_as(of, e.value).is_some() => all.push((of, e.value.to_owned())),
            Some(_) => taken.skipped += 1,
            None if OTHERS.contains(&e.key) => {}
            None => taken.unknown += 1,
        }
    }
    if all.is_empty() {
        return Err("it has no settings".into());
    }
    taken.options = all.len();
    Ok((all, taken))
}

fn import(path: &Path) -> Result<Taken, String> {
    if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > LARGEST {
        return Err("it is too large to be a list of settings".into());
    }
    let (all, mut taken) = sorted(&larp_core::text::read(path).map_err(|e| e.to_string())?)?;
    taken.later = choose_all(&all)?.into_iter().any(waits_for_start);
    tracing::info!("settings: taken from {}: {taken:?}", path.display());
    Ok(taken)
}

/// Asks the player for such a file and takes what it says; `said` hears how that went (nothing: the player wants none after all). Not here: a window that asks
/// holds the thread it is on.
pub(crate) fn ask(said: impl FnOnce(Option<Result<Taken, String>>) + Send + 'static) -> Result<(), String> {
    static ASKS: AtomicBool = AtomicBool::new(false);
    if ASKS.swap(true, AcqRel) {
        return Err("a window asks for the file already".into());
    }
    let folder = state().as_ref().and_then(|s| s.path.parent().map(Path::to_owned)).unwrap_or_default();
    let asks = move || {
        said(chosen_by_the_player(&folder).map(|path| import(&path)));
        ASKS.store(false, Release);
    };
    std::thread::Builder::new().name("pc-import".into()).spawn(asks).map(|_| ()).map_err(|e| {
        ASKS.store(false, Release);
        e.to_string()
    })
}

fn chosen_by_the_player(folder: &Path) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (kinds, title, folder) = (wide("*.ini\0*.ini\0*.*\0*.*\0".as_ref()), wide("Import settings".as_ref()), wide(folder.as_ref()));
    let mut name = vec![0u16; 4096];
    let mut asks = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: kinds.as_ptr(),
        lpstrFile: name.as_mut_ptr(),
        nMaxFile: name.len() as u32,
        lpstrInitialDir: folder.as_ptr(),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: whole texts, room for the name, and all of it stays until the window is gone.
    let chosen = unsafe { GetOpenFileNameW(&mut asks) } != 0;
    chosen.then(|| OsString::from_wide(name.split(|&c| c == 0).next().unwrap_or_default()).into())
}

// ---- Faster --------------------------------------------------------------------------------------------------------------------------------

/// What makes the game faster at once, for a coarser picture.
const FASTER: [(&str, &str); 2] = [("upscaler_mode", "ultra performance"), ("texture_detail", "2 levels down")];
/// What they were before, beside the settings: it can be undone another day.
const BEFORE: &str = "before-performance.ini";

fn before() -> Option<PathBuf> {
    state().as_ref().map(|s| s.path.with_file_name(BEFORE))
}

/// The game runs faster by [`change_performance`].
pub(crate) fn faster() -> bool {
    before().is_some_and(|file| file.exists())
}

/// The game becomes faster, or is again as it was before; which of them. Nothing: switches of the environment say what it would change.
pub(crate) fn change_performance() -> Result<Option<bool>, String> {
    let wrong = |e: std::io::Error| e.to_string();
    let file = before().ok_or("there are no settings")?;
    let option = |key: &str| SETTINGS.iter().find(|of| of.key == key);
    if let Some(text) = super::read(&file).map_err(wrong)? {
        let was: Vec<_> = File::parse(&text).entries().filter_map(|e| Some((option(e.key)?, e.value.to_owned()))).collect();
        choose_all(&was)?;
        return std::fs::remove_file(&file).map(|()| Some(false)).map_err(wrong);
    }
    let is = |(key, _): &(&str, &str)| state().as_ref()?.opts.iter().find(|o| o.def.key == *key && o.env.is_none()).map(|o| format!("{key} = {}\r\n", o.chosen()));
    let was = FASTER.iter().filter_map(is).collect::<String>();
    if was.is_empty() {
        return Ok(None);
    }
    write(&file, None, &format!("; What these were before \"Performance preset\" in the menu (F10): there it brings them back.\r\n{was}")).map_err(wrong)?;
    let all: Vec<_> = FASTER.iter().filter_map(|&(key, value)| Some((option(key)?, value.to_owned()))).collect();
    choose_all(&all).map(|_| Some(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::options;

    fn opts(text: &str) -> Vec<Opt> {
        options(Path::new("settings.ini"), &File::parse(text))
    }

    #[test]
    fn a_file_for_others_has_all_but_what_is_of_this_pc() {
        let mine = opts("resolution = 3440x1440\nhdr = on\nlanguage = de\nupscaler_mode = 0.7\nds_lightbar = ff8800\nglobal_illumination_quality = higher\n");
        let (text, many) = text(&mine);
        for line in ["version = 1", "upscaler_mode = 0.7", "ds_lightbar = ff8800", "global_illumination_quality = higher", "reflex = default"] {
            assert!(text.lines().any(|l| l == line), "{line}\n{text}");
        }
        assert!(OWN.iter().all(|key| !text.contains(&format!("\n{key} = "))), "{text}");
        let (all, taken) = sorted(&text).unwrap();
        assert_eq!((all.len(), taken), (many, Taken { options: many, ..Taken::default() }));
        // Read again it is the same, to the last option.
        let again = opts(&all.iter().map(|(of, value)| format!("{} = {value}\n", of.key)).collect::<String>());
        let differ: Vec<_> = again.iter().zip(&mine).filter(|(a, b)| shared(a.def) && a.chosen() != b.chosen()).map(|(a, _)| a.def.key).collect();
        assert!(differ.is_empty(), "{differ:?}");
    }

    #[test]
    fn fidelitys_file_is_read_too() {
        let text = "[larp-settings]\nformat = larp-settings\nversion = 1\n\n[settings]\nlod_scale = 2\nupscaler_mode = ultra quality\nresolution = 1280x720\nreflex = sometimes\nnobody = 1\ntexture_detail_fix = off\n\
            [menu]\nstyle = new\npanel_scale = 80\npanel_corner = bottom-right\n[controls]\nsprint = J\n";
        let (all, taken) = sorted(text).unwrap();
        let all: Vec<_> = all.iter().map(|(of, value)| format!("{} = {value}", of.key)).collect();
        for line in ["object_detail_distance = 2", "upscaler_mode = ultra quality", "panel_scale = 80%", "panel_corner = bottom right"] {
            assert!(all.iter().any(|l| l == line), "{line}: {all:?}");
        }
        // (What was an option once is not one that nobody knows.)
        assert_eq!((all.len(), taken), (4, Taken { options: 4, skipped: 2, unknown: 1, later: false }));
        assert!(sorted(&text.replace("version = 1", "version = 2")).is_err());
        assert!(sorted("sprint = J\n").is_err() && sorted("").is_err());
    }

    #[test]
    #[ignore = "it is alone with the settings of the whole program"]
    fn faster_and_back_again() {
        let folder = std::env::temp_dir().join(format!("hustler-faster-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (file, before) = (folder.join("settings.ini"), folder.join(BEFORE));
        let mine = "[picture]\r\nupscaler_mode = 0.7 ; mine\r\nhdr = on\r\n";
        std::fs::write(&file, mine).unwrap();
        crate::settings::load(file.clone());
        assert!(!faster());
        assert_eq!(change_performance(), Ok(Some(true)));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("upscaler_mode = ultra performance ; mine") && text.contains("texture_detail = 2 levels down") && text.contains("hdr = on"), "{text}");
        assert!(faster() && before.is_file());
        // Another day.
        crate::settings::load(file.clone());
        assert_eq!((change_performance(), faster()), (Ok(Some(false)), false));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("upscaler_mode = 0.7 ; mine") && text.contains("texture_detail = default"), "{text}");
        // What others have: at once, and with one word in the file for each.
        std::fs::write(folder.join(NAME), "[larp-settings]\nversion = 1\n[settings]\nupscaler_mode = quality\nhdr = off\ntaa = default\nresolution = 1280x720\nfast = 1\n").unwrap();
        assert_eq!(import(&folder.join(NAME)), Ok(Taken { options: 2, skipped: 2, unknown: 1, later: true }));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("upscaler_mode = quality ; mine") && text.contains("hdr = on"), "{text}");
        assert!(import(&folder.join("nothing.ini")).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
