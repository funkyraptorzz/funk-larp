//! What a player of Fidelity has there already. The first time this program starts it takes a copy of it: the saves and what else the game keeps, which
//! both programs have on disk the same way, and the settings. Who has played here before is asked first, once. Nothing there is moved or changed, and
//! nothing of ours is written over: it makes room, if the player wants to go on with Fidelity's, and is kept.
use std::io::{Error, ErrorKind, Result as Io};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use larp_core::patience::Patience;

/// Fidelity's folder: what the player names, if it is not found by itself ("none": there is nothing to take).
const NAMED: &str = "LARP_FIDELITY_DIR";
/// What the game keeps.
const KEPT: [&str; 2] = ["saves", "storage"];
/// What the player chose in its menu. (The settings are [`crate::settings::brought`].)
const MENU: &str = "menu_style.ini";
/// The player's keys.
const KEYS: &str = "controls.ini";
/// Which Fidelity's data it was that came, or that the player did not want (nothing: there was none). While it is there nobody looks or asks again.
const TOLD: &str = "fidelity.txt";
/// Where that goes which was here before Fidelity's.
const ASIDE: &str = "before-fidelity";
/// How long somebody waits for files that others look into.
const PATIENCE: Duration = Duration::from_secs(5);

/// A Fidelity: where it keeps the game's data, and its own folder with the files of its launcher, if that is known.
#[derive(Clone, PartialEq, Debug)]
struct Place {
    data: PathBuf,
    folder: Option<PathBuf>,
}

/// The place that `folder` is of: Fidelity's own folder, its data's, or that of the game's data itself; none: it is none of them.
fn place(folder: &Path, local: Option<&Path>, id: &str) -> Option<Place> {
    let there = |data: &Path| data.join("saves").is_dir() || data.join("settings.ini").is_file();
    if let Some(place) = own(folder, local, id).filter(|place| there(&place.data)) {
        return Some(place);
    }
    let data = [folder.join(id), folder.to_owned()].into_iter().find(|data| there(data))?;
    // (`data/<id>` is in its own folder.)
    let above = data.parent().filter(|data| data.ends_with("data")).and_then(Path::parent).map(Path::to_owned);
    Some(Place { data, folder: above })
}

/// ... if `folder` is Fidelity's own: `data` in there, unless the files of its launcher say another folder.
fn own(folder: &Path, local: Option<&Path>, id: &str) -> Option<Place> {
    let data = match crate::switches::data_folder(folder) {
        None => folder.join("data"),
        // (Where it is without them.)
        Some(none) if none.as_os_str().is_empty() => local?.join("larp").join("data"),
        Some(named) => named,
    };
    Some(Place { data: data.join(id), folder: Some(folder.to_owned()) })
}

/// The folders in `of`, with their own.
fn in_there(of: &Path) -> Vec<PathBuf> {
    let folders = |of: &Path| -> Vec<PathBuf> {
        let all = std::fs::read_dir(of).into_iter().flatten().flatten();
        all.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect()
    };
    folders(of).into_iter().flat_map(|folder| std::iter::once(folder.clone()).chain(folders(&folder))).collect()
}

/// Every place it may be: `install`, this program's own folder, if that was unpacked over it (its program lies there still), near that (beside it or in
/// the folder around it, or in a folder there), and where it is without its launcher or as its own package installs it.
fn places(install: Option<&Path>, local: Option<&Path>, roaming: Option<&Path>, id: &str) -> Vec<Place> {
    let same = install.filter(|install| install.join("bin").join("larp.exe").is_file()).map(Path::to_owned);
    let around = install.into_iter().flat_map(|install| install.ancestors().skip(1).take(2)).flat_map(in_there);
    let around = around.filter(|folder| install.is_none_or(|install| !folder.starts_with(install)));
    let near = same.into_iter().chain(around).filter_map(|folder| own(&folder, local, id));
    let near = near.filter(|place| place.data.is_dir());
    let usual = [
        roaming.map(|dir| dir.join("funk-larp")),
        local.map(|dir| dir.join("funk-larp")),
        roaming.map(|dir| dir.join("vodka")),
        local.map(|dir| dir.join("vodka")),
        local.map(|dir| dir.join("larp")),
        local.map(|dir| dir.join("CNF-Larp-Community")),
    ]
    .into_iter()
    .flatten();
    let mut all: Vec<Place> = Vec::new();
    for place in near.chain(usual.filter_map(|folder| place(&folder, local, id))) {
        // (Two may have one folder for it, or one is found twice.)
        if all.iter().all(|other| other.data != place.data) {
            all.push(place);
        }
    }
    all
}

/// When anything in it was written last.
fn newest(folder: &Path) -> Option<SystemTime> {
    let entries = std::fs::read_dir(folder).ok()?.flatten();
    entries.filter_map(|entry| if entry.file_type().ok()?.is_dir() { newest(&entry.path()) } else { entry.metadata().ok()?.modified().ok() }).max()
}

fn is_empty(folder: &Path) -> bool {
    std::fs::read_dir(folder).map_or(true, |mut all| all.next().is_none())
}

fn copy_all(from: &Path, to: &Path) -> Io<u64> {
    std::fs::create_dir_all(to)?;
    let mut bytes = 0;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        bytes += if entry.file_type()?.is_dir() {
            copy_all(&from, &to)?
        } else {
            std::fs::copy(&from, &to)?;
            entry.metadata()?.len()
        };
    }
    Ok(bytes)
}

/// Where a folder is until all of it is there.
fn coming(to: &Path) -> PathBuf {
    to.with_extension("coming")
}

/// A folder is there whole or not at all: if this ends in the middle, the next start does it again.
fn take_folder(from: &Path, to: &Path) -> Io<u64> {
    let coming = coming(to);
    match std::fs::remove_dir_all(&coming) {
        Err(why) if why.kind() != ErrorKind::NotFound => return Err(why),
        _ => {}
    }
    let bytes = copy_all(from, &coming)?;
    // (An empty one is in the way.)
    match std::fs::remove_dir(to) {
        Err(why) if why.kind() != ErrorKind::NotFound => return Err(why),
        _ => {}
    }
    Patience::of(PATIENCE).with(|| std::fs::rename(&coming, to))?;
    Ok(bytes)
}

fn wrong(at: &Path) -> impl FnOnce(Error) -> String {
    move |why| format!("what Fidelity kept in {} cannot be copied: {why} ({NAMED}=none in env.ini starts without it)", at.display())
}

/// Takes what is `there` to `ours`, as far as that has nothing yet; of `switches` what the settings have no option for stays. What was taken.
fn take(there: &Place, ours: &Path, switches: &mut Vec<(String, String)>) -> Result<Vec<String>, String> {
    let mut came = Vec::new();
    // (Half of it would pass for all of it at the next start. Only what came just now goes again.)
    take_missing(there, ours, switches, &mut came).inspect_err(|_| came.iter().for_each(|at| remove(at)))
}

fn remove(at: &Path) {
    let gone = if at.is_dir() { std::fs::remove_dir_all(at) } else { std::fs::remove_file(at) };
    if let Err(why) = gone
        && why.kind() != ErrorKind::NotFound
    {
        tracing::error!("{} should not be there, and does not go: {why}", at.display());
    }
}

/// ... `came`: the files and folders that are ours now, or half of them.
fn take_missing(there: &Place, ours: &Path, switches: &mut Vec<(String, String)>, came: &mut Vec<PathBuf>) -> Result<Vec<String>, String> {
    let data = &there.data;
    let mut taken = Vec::new();
    // (The two belong together: with one of them the game takes the player for a new one.)
    if KEPT.iter().all(|name| is_empty(&ours.join(name))) {
        for name in KEPT.into_iter().filter(|name| !is_empty(&data.join(name))) {
            came.push(coming(&ours.join(name)));
            let bytes = take_folder(&data.join(name), &ours.join(name)).map_err(wrong(data))?;
            came.push(ours.join(name));
            taken.push(format!("{name} ({bytes} bytes)"));
        }
    }
    let settings = ours.join("settings.ini");
    if !settings.exists() {
        let menu = larp_core::text::read(&data.join(MENU)).unwrap_or_default();
        match larp_core::text::read(&data.join("settings.ini")) {
            Ok(text) => {
                came.push(settings.clone());
                std::fs::write(&settings, crate::settings::brought(&text, &menu, switches)).map_err(wrong(data))?;
                taken.push("settings.ini".into());
            }
            Err(why) if why.kind() == ErrorKind::NotFound => {}
            Err(why) => return Err(wrong(data)(why)),
        }
    }
    if data.join(MENU).is_file() && !ours.join(MENU).exists() {
        came.push(ours.join(MENU));
        std::fs::copy(data.join(MENU), ours.join(MENU)).map_err(wrong(data))?;
        taken.push(MENU.into());
    }
    if !ours.join(KEYS).exists() {
        came.push(ours.join(KEYS));
        match keys_in(there) {
            Some(file) => std::fs::copy(file, ours.join(KEYS)).map(|_| taken.push(KEYS.into())),
            // (Who has none has that layout there, and nothing else says so here.)
            None => std::fs::write(ours.join(KEYS), "; Fidelity had no such file: these are its usual keys.\r\nprofile = classic\r\n"),
        }
        .map_err(wrong(data))?;
    }
    Ok(taken)
}

/// The file with the player's keys: the first there is of the places where it looks for one.
fn keys_in(there: &Place) -> Option<PathBuf> {
    let folder = there.folder.as_deref();
    let named = folder.and_then(|folder| {
        let (_, file) = crate::switches::all(&[folder.to_owned()]).into_iter().rfind(|(name, _)| name == "LARP_CONTROLS_INI")?;
        Some(folder.join(file))
    });
    let all = [named, folder.map(|folder| folder.join(KEYS)), Some(there.data.join(KEYS)), folder.map(|folder| folder.join("bin").join(KEYS))];
    all.into_iter().flatten().find(|file| file.is_file())
}

/// A `bindings.ini` that is not there yet has the keys that the player had there. `ours`: the folder of the game's data.
pub(crate) fn keys(ours: &Path) {
    if let Ok(text) = larp_core::text::read(&ours.join(KEYS)) {
        hustler_input::mnk::begins_with(hustler_input::fidelity::bindings(Some(&text), |name| std::env::var(name).ok()));
    }
}

/// Switches that say where things are, which is not where they are here.
const FOLDERS: [&str; 8] =
    ["LARP_GAME_DIR", "LARP_DATA_DIR", "LARP_CACHE_DIR", "LARP_LOG_FILE", "LARP_DLSS_PATH", "LARP_FSR_PATH", "LARP_STREAMLINE_DIR", "LARP_CONTROLS_INI"];

/// What its launcher and the player's own list set, if Fidelity's own folder is known: each switch once, as the last word on it is.
fn switches_of(there: &Place) -> Vec<(String, String)> {
    let mut last: Vec<(String, String)> = Vec::new();
    for (name, value) in there.folder.as_ref().map(|folder| crate::switches::all(std::slice::from_ref(folder))).unwrap_or_default() {
        last.retain(|(other, _)| *other != name);
        last.push((name, value));
    }
    // (With nothing in it there is no such switch.)
    last.retain(|(name, value)| !FOLDERS.contains(&&**name) && !value.is_empty());
    last
}

/// Those of them that are no option of the settings go into a list of ours, unless the player has written one, and count from now on.
fn keep(switches: Vec<(String, String)>) {
    let Some(file) = crate::switches::folders().first().map(|folder| folder.join("env.ini")).filter(|_| !switches.is_empty()) else { return };
    if file.exists() {
        let names: Vec<_> = switches.iter().map(|(name, _)| &**name).collect();
        tracing::info!("Fidelity's switches that are no option of the menu stay where they are, for there is a list in {}: {}", file.display(), names.join(", "));
        return;
    }
    let lines = switches.iter().map(|(name, value)| format!("{name} = {value}\r\n")).collect::<String>();
    if let Err(why) = std::fs::write(&file, format!("; Switches from Fidelity's options.ini and env.ini. A line that is taken out counts no more.\r\n{lines}")) {
        tracing::warn!("Fidelity's switches count for this start only: {} is not written: {why}", file.display());
    }
    crate::switches::put(&switches);
}

/// A name like this one that nothing has yet.
fn free(at: PathBuf) -> PathBuf {
    let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
    std::iter::once(at.clone()).chain((2..).map(|n| at.with_file_name(format!("{n}-{name}")))).find(|at| !at.exists()).unwrap_or(at)
}

/// What the player has here makes room, all of it or nothing: it goes into a folder of its own in there, and the keys (`keys`, a file beside the program) get
/// another name. What was where, and is where now.
fn put_aside(ours: &Path, keys: Option<PathBuf>) -> Io<Vec<(PathBuf, PathBuf)>> {
    let aside = free(ours.join(ASIDE));
    std::fs::create_dir_all(&aside)?;
    let all = [KEPT[0], KEPT[1], "settings.ini", MENU, KEYS, "before-performance.ini"].map(|name| (ours.join(name), aside.join(name)));
    // (The program may be on another drive.)
    let keys = keys.map(|file| (file.clone(), free(file.with_file_name("bindings.before-fidelity.ini"))));
    let (patience, mut moved) = (Patience::of(PATIENCE), Vec::new());
    for (from, to) in all.into_iter().chain(keys).filter(|(from, _)| from.exists()) {
        if let Err(why) = patience.with(|| std::fs::rename(&from, &to)) {
            put_back(&moved);
            return Err(why);
        }
        moved.push((from, to));
    }
    Ok(moved)
}

fn put_back(moved: &[(PathBuf, PathBuf)]) {
    for (was, is) in moved {
        if let Err(why) = Patience::of(PATIENCE).with(|| std::fs::rename(is, was)) {
            tracing::error!("{} was {}, and does not go back there: {why}", is.display(), was.display());
        }
    }
    // (That folder is of no use without them.)
    let _ = moved.first().and_then(|(_, is)| is.parent()).map(std::fs::remove_dir);
}

/// How long ago, in the words one uses.
fn ago(when: Option<SystemTime>) -> String {
    let Some(when) = when else { return "never".into() };
    let minutes = when.elapsed().map_or(0, |since| since.as_secs() / 60);
    match minutes {
        0..=1 => "just now".into(),
        2..=119 => format!("{minutes} minutes ago"),
        120..=2879 => format!("{} hours ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// What a player is asked who has played here before, and whether Fidelity's is what they played last.
fn question(there: &Path, ours: &Path) -> (String, bool) {
    let [theirs, own] = [there, ours].map(|data| newest(&data.join("saves")));
    let text = format!(
        "An earlier install (FUNK 2 / Fidelity / Larp) has saves, settings and keys of yours on this PC. FUNK 3 has some, too, from before.\n\n\
         FUNK 2 / Fidelity, last saved {}:\n{}\n\nFUNK 3, last saved {}:\n{}\n\n\
         Go on with a copy of the earlier install's data?\n\n\
         Yes: FUNK 3's own are kept in its folder \"{ASIDE}\". Nothing in the earlier install is changed.\n\
         No: everything stays as it is.\n\nThis is asked only once.",
        ago(theirs),
        there.display(),
        ago(own),
        ours.display()
    );
    (text, theirs > own)
}

/// What came of it: whose things they are, which of them came, and the switches that go with them if the settings did.
#[derive(Debug, PartialEq)]
struct Taken {
    there: Place,
    what: Vec<String>,
    switches: Option<Vec<(String, String)>>,
}

/// Takes over what there is, if `ours` has none of it. A player who has some of their own here is asked whether to go on with that of Fidelity's instead, once
/// for each Fidelity they name (`named`) and once for the one that is found without that. Of one that is named what is missing here is taken in any case: the
/// saves even if there are settings, and the keys even if there are both.
fn begin(
    ours: &Path,
    named: bool,
    keys: Option<PathBuf>,
    find: impl FnOnce() -> Result<Option<Place>, String>,
    asks: impl FnOnce(&str, bool) -> Option<bool>,
) -> Result<Option<Taken>, String> {
    let [no_saves, no_settings, no_keys] = [KEPT.iter().all(|name| is_empty(&ours.join(name))), !ours.join("settings.ini").exists(), !ours.join(KEYS).exists()];
    let new = no_saves && no_settings;
    let told = larp_core::text::read(&ours.join(TOLD)).ok();
    if !new && !named && told.is_some() {
        return Ok(None);
    }
    let missing = new || named && (no_saves || no_settings || no_keys);
    let there = match find() {
        // (It has done what it was there for.)
        Err(why) if !missing => {
            tracing::warn!("{why}");
            return Ok(None);
        }
        there => there?.filter(|there| there.data != ours),
    };
    let tell = |of: &str| {
        if told.as_deref().map(str::trim) != Some(of)
            && let Err(why) = std::fs::write(ours.join(TOLD), of)
        {
            tracing::warn!("{}: {why}", ours.join(TOLD).display());
        }
    };
    let Some(there) = there else {
        tell("");
        return Ok(None);
    };
    let name = there.data.display().to_string();
    let mut wants = None;
    if !new && told.as_deref().map(str::trim) != Some(&*name) {
        let (text, yes) = question(&there.data, ours);
        wants = asks(&text, yes);
        tracing::info!("Fidelity has things of the player's in {name}, too; whether to go on with them: {wants:?}");
        if wants.is_none() && !missing {
            return Ok(None);
        }
    }
    let instead = wants == Some(true);
    if !missing && !instead {
        tell(&name);
        return Ok(None);
    }
    let moved = if instead { put_aside(ours, keys).map_err(|why| format!("what is in {} does not make room for Fidelity's: {why}", ours.display()))? } else { Vec::new() };
    let mut switches = switches_of(&there);
    let what = take(&there, ours, &mut switches).inspect_err(|_| put_back(&moved))?;
    tell(&name);
    if let Some((_, now)) = moved.first() {
        tracing::info!("what was here before is kept: {}", now.parent().unwrap_or(now).display());
    }
    Ok(Some(Taken { there, what, switches: (no_settings || instead).then_some(switches) }))
}

/// The mods it has. They are not taken along: some may be made for its own renderer, and the player knows which they want.
fn mods_of(there: &Place) -> Vec<String> {
    let folders = there.folder.iter().flat_map(|folder| [folder.join("mods"), folder.join("bin").join("mods")]);
    let files = folders.filter_map(|folder| std::fs::read_dir(folder).ok()).flatten().flatten().map(|entry| entry.path());
    let is_mod = |file: &PathBuf| file.extension().is_some_and(|kind| ["dll", "asi"].iter().any(|mods| kind.eq_ignore_ascii_case(mods)));
    let mut names: Vec<_> = files.filter(is_mod).filter_map(|file| Some(file.file_name()?.to_string_lossy().into_owned())).collect();
    names.sort();
    names
}

/// The first thing of all with the player's data, before anything in `ours`, the folder of the game's data, is opened or made.
pub(crate) fn take_over(ours: &Path, id: &str) -> Result<(), String> {
    let named = std::env::var(NAMED).ok().map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
    if named.as_ref().is_some_and(|name| name.eq_ignore_ascii_case("none")) {
        return Ok(());
    }
    let find = || {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
        if let Some(folder) = &named {
            return place(Path::new(folder), local.as_deref(), id).ok_or_else(|| format!("{NAMED}: Fidelity has kept nothing in {folder}")).map(Some);
        }
        let install = crate::switches::folders().into_iter().next();
        let all = places(install.as_deref(), local.as_deref(), roaming.as_deref(), id).into_iter().filter(|place| place.data != ours);
        // (There may be several, of which the player played one last.)
        Ok(all.max_by_key(|place| newest(&place.data.join("saves"))))
    };
    let Some(taken) = begin(ours, named.is_some(), hustler_input::mnk::own_file(), find, |question, yes| crate::question::asked(question, yes, None))? else { return Ok(()) };
    if let Some(switches) = taken.switches {
        keep(switches);
    }
    let what = if taken.what.is_empty() { "nothing".into() } else { taken.what.join(", ") };
    tracing::info!("Fidelity kept the player's things in {}; copied from there: {what}", taken.there.data.display());
    let mods = mods_of(&taken.there);
    if !mods.is_empty() {
        tracing::info!("its mods are not copied (whoever wants one here puts it into the folder `mods` beside START.cmd): {}", mods.join(", "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "7952987A";

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let folder = std::env::temp_dir().join(format!("hustler-fidelity-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Folder(folder)
        }

        fn write(&self, at: &str, text: &str) {
            let file = self.0.join(at);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }

        fn read(&self, at: &str) -> Option<String> {
            std::fs::read_to_string(self.0.join(at)).ok()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_new_player_here_has_what_they_had_there() {
        let all = Folder::new("take");
        all.write("Fidelity/data/7952987A/saves/0009000000000001/c/slot~0123456789abcdef/v3/0", "a save");
        all.write("Fidelity/data/7952987A/storage/deep/er", "kept");
        all.write("Fidelity/data/7952987A/settings.ini", "[picture]\nvignette = off\n[untested]\nlod_scale = 2\n");
        all.write("Fidelity/data/7952987A/menu_style.ini", "panel_scale = 80\n");
        // (Its launcher and its menu write the keys into its own folder, and there it looks first.)
        all.write("Fidelity/controls.ini", "sprint = J\n");
        all.write("Fidelity/data/7952987A/controls.ini", "sprint = K\n");
        // An end in the middle of it, the last time.
        all.write("ours/saves.coming/half", "of it");
        std::fs::create_dir_all(all.0.join("ours/saves")).unwrap();
        let there = place(&all.0.join("Fidelity"), None, ID).unwrap();
        let taken = take(&there, &all.0.join("ours"), &mut Vec::new()).unwrap();
        assert_eq!(taken, ["saves (6 bytes)", "storage (4 bytes)", "settings.ini", "menu_style.ini", "controls.ini"]);
        assert_eq!(all.read("ours/controls.ini").as_deref(), Some("sprint = J\n"));
        assert_eq!(all.read("ours/saves/0009000000000001/c/slot~0123456789abcdef/v3/0").as_deref(), Some("a save"));
        assert_eq!(all.read("ours/storage/deep/er").as_deref(), Some("kept"));
        assert!(!all.0.join("ours/saves.coming").exists() && !all.0.join("ours/saves/half").exists());
        assert!(all.read("ours/settings.ini").unwrap().contains("object_detail_distance = 2"));
        // It is a copy, and once is enough.
        assert_eq!(all.read("Fidelity/data/7952987A/storage/deep/er").as_deref(), Some("kept"));
        assert!(take(&there, &all.0.join("ours"), &mut Vec::new()).unwrap().is_empty());
    }

    #[test]
    fn its_keys_are_where_it_reads_them_first() {
        let all = Folder::new("keys");
        all.write("Fidelity/data/7952987A/settings.ini", "");
        let there = place(&all.0.join("Fidelity"), None, ID).unwrap();
        assert_eq!(keys_in(&there), None);
        // Then the player has what everybody has there, and is told so here.
        assert_eq!(take(&there, &all.0.join("Fidelity"), &mut Vec::new()).unwrap(), ["settings.ini"]);
        let said = all.read("Fidelity/controls.ini").unwrap();
        assert!(hustler_input::fidelity::bindings(Some(&said), |_| None) == hustler_input::fidelity::bindings(None, |_| None), "{said}");

        all.write("Fidelity/bin/controls.ini", "");
        assert_eq!(keys_in(&there), Some(all.0.join("Fidelity").join("controls.ini")));
        std::fs::remove_file(all.0.join("Fidelity/controls.ini")).unwrap();
        assert_eq!(keys_in(&there), Some(all.0.join("Fidelity").join("bin").join("controls.ini")));
        all.write("Fidelity/keys/mine.ini", "");
        all.write("Fidelity/env.ini", "LARP_CONTROLS_INI = keys\\mine.ini\n");
        assert!(keys_in(&there).unwrap().ends_with("mine.ini"));
        // Data somewhere else has no folder of its around it, unless that says so.
        let mut elsewhere = Place { data: all.0.join("larp").join(ID), folder: None };
        all.write("larp/7952987A/controls.ini", "");
        assert_eq!(keys_in(&elsewhere), Some(elsewhere.data.join("controls.ini")));
        elsewhere.folder = there.folder;
        assert!(keys_in(&elsewhere).unwrap().ends_with("mine.ini"));
    }

    /// A Fidelity with everything in it, and ours with `has` of the same.
    fn both(name: &str, has: &[&str]) -> (Folder, PathBuf, Place) {
        let all = Folder::new(name);
        for file in ["saves/a", "storage/a", "settings.ini", "controls.ini"] {
            all.write(&format!("Fidelity/data/7952987A/{file}"), "; theirs");
            if has.contains(&file) {
                all.write(&format!("ours/{file}"), "; ours");
            }
        }
        std::fs::create_dir_all(all.0.join("ours")).unwrap();
        let there = place(&all.0.join("Fidelity"), None, ID).unwrap();
        (all, there.data.parent().unwrap().parent().unwrap().with_file_name("ours"), there)
    }

    #[test]
    fn who_played_here_already_gets_what_is_missing_only_by_saying_where_it_is() {
        let (saves, settings, keys) = ("saves/a", "settings.ini", "controls.ini");
        for (n, (has, by_itself, named)) in [
            (vec![], true, true),
            (vec![keys], true, true),
            (vec![settings], false, true),
            (vec![saves], false, true),
            (vec![saves, settings], false, true),
            (vec![saves, "storage/a", settings, keys], false, false),
        ]
        .into_iter()
        .enumerate()
        {
            for (names, takes) in [(false, by_itself), (true, named)] {
                let (all, ours, there) = both(&format!("missing-{n}-{names}"), &has);
                let mut questions = 0;
                let came = begin(&ours, names, None, || Ok(Some(there.clone())), |_, _| {
                    questions += 1;
                    Some(false)
                });
                assert_eq!(came.unwrap().is_some_and(|came| !came.what.is_empty()), takes, "{has:?}, {names}");
                // Nothing of theirs is written over, a new player is not asked, and nobody is asked twice.
                assert!(has.iter().all(|file| all.read(&format!("ours/{file}")).as_deref() == Some("; ours")), "{has:?}, {names}");
                assert_eq!(questions, usize::from(has.iter().any(|file| *file != keys)), "{has:?}, {names}");
                begin(&ours, names, None, || Ok(Some(there.clone())), |_, _| unreachable!()).unwrap();
            }
        }
    }

    #[test]
    fn who_played_here_already_may_go_on_with_what_they_had_there() {
        let (all, ours, there) = both("instead", &["saves/a", "settings.ini"]);
        all.write("ours/before-fidelity/of another day", "");
        all.write("bin/bindings.ini", "mine");
        let find = || Ok(Some(there.clone()));
        // Nobody there to ask: nothing happens, and the next start asks.
        assert_eq!(begin(&ours, false, None, find, |_, _| None), Ok(None));
        assert_eq!(all.read("ours/fidelity.txt"), None);
        let asks = |text: &str, _| {
            assert!(text.contains("Fidelity, last saved just now") && text.contains(&there.data.display().to_string()), "{text}");
            Some(true)
        };
        let taken = begin(&ours, false, Some(all.0.join("bin/bindings.ini")), find, asks).unwrap().unwrap();
        assert_eq!(taken.what, ["saves (8 bytes)", "storage (8 bytes)", "settings.ini", "controls.ini"]);
        for file in ["mods/Two.DLL", "mods/one.asi", "mods/one.ini", "bin/mods/three.dll", "bin/nvngx.dll"] {
            all.write(&format!("Fidelity/{file}"), "");
        }
        assert_eq!(mods_of(&taken.there), ["Two.DLL", "one.asi", "three.dll"]);
        assert!(taken.switches.is_some());
        for file in ["saves/a", "storage/a", "controls.ini"] {
            assert_eq!(all.read(&format!("ours/{file}")).as_deref(), Some("; theirs"), "{file}");
        }
        for file in ["saves/a", "settings.ini"] {
            assert_eq!(all.read(&format!("ours/2-before-fidelity/{file}")).as_deref(), Some("; ours"), "{file}");
        }
        assert_eq!((all.read("bin/bindings.ini"), all.read("bin/bindings.before-fidelity.ini").as_deref()), (None, Some("mine")));
        assert_eq!(all.read("ours/fidelity.txt").map(PathBuf::from).as_ref(), Some(&there.data));
        // That was all; and one that is gone since does not keep anybody from playing.
        assert_eq!(begin(&ours, false, None, || unreachable!(), |_, _| unreachable!()), Ok(None));
        assert_eq!(begin(&ours, true, None, || Err("it is gone".into()), |_, _| unreachable!()), Ok(None));
        // Another one they name is another question.
        all.write("other/7952987A/settings.ini", "");
        let other = place(&all.0.join("other"), None, ID).unwrap();
        let mut questions = 0;
        let no = |_: &str, yes: bool| {
            questions += 1;
            assert!(!yes);
            Some(false)
        };
        assert_eq!(begin(&ours, true, None, || Ok(Some(other)), no), Ok(None));
        assert_eq!(questions, 1);
        assert_eq!(all.read("ours/saves/a").as_deref(), Some("; theirs"));
    }

    #[test]
    fn what_cannot_be_taken_whole_is_not_taken() {
        let (all, ours, there) = both("whole", &["saves/a", "settings.ini"]);
        // (Nobody can read that.)
        std::fs::remove_file(there.data.join("settings.ini")).unwrap();
        std::fs::create_dir(there.data.join("settings.ini")).unwrap();
        for _ in 0..2 {
            assert!(begin(&ours, false, None, || Ok(Some(there.clone())), |_, _| Some(true)).is_err());
            assert_eq!([all.read("ours/saves/a"), all.read("ours/settings.ini")], [Some("; ours".into()), Some("; ours".into())]);
            assert_eq!(std::fs::read_dir(&ours).unwrap().count(), 2);
        }
        // A new player has nothing afterwards, or the next start would go on with half of it.
        let (_all, ours, there) = both("whole-new", &[]);
        std::fs::remove_file(there.data.join("settings.ini")).unwrap();
        std::fs::create_dir(there.data.join("settings.ini")).unwrap();
        assert!(begin(&ours, false, None, || Ok(Some(there)), |_, _| unreachable!()).is_err());
        assert_eq!(std::fs::read_dir(&ours).unwrap().count(), 0);
        // Who has no Fidelity plays without, and nobody looks for one again.
        assert_eq!(begin(&ours, false, None, || Ok(None), |_, _| unreachable!()), Ok(None));
        std::fs::write(ours.join("settings.ini"), "").unwrap();
        assert_eq!(begin(&ours, false, None, || unreachable!(), |_, _| unreachable!()), Ok(None));
    }

    #[test]
    fn it_is_said_how_long_ago_that_was() {
        let before = |minutes: u64| ago(Some(SystemTime::now() - Duration::from_secs(minutes * 60 + 5)));
        for (minutes, want) in [(0, "just now"), (45, "45 minutes ago"), (180, "3 hours ago"), (5 * 1440, "5 days ago")] {
            assert_eq!(before(minutes), want);
        }
        assert_eq!(ago(None), "never");
    }

    #[test]
    fn a_save_of_ours_is_never_written_over() {
        let all = Folder::new("keep");
        all.write("there/saves/a", "old");
        all.write("there/storage/a", "old");
        all.write("ours/saves/a", "new");
        assert!(take(&Place { data: all.0.join("there"), folder: None }, &all.0.join("ours"), &mut Vec::new()).unwrap().is_empty());
        assert_eq!((all.read("ours/saves/a").as_deref(), all.read("ours/storage/a")), (Some("new"), None));
    }

    #[test]
    fn it_is_found_beside_this_program_and_in_its_usual_places() {
        let all = Folder::new("find");
        all.write("games/Fidelity/data/7952987A/saves/a", "1");
        all.write("games/Hustler/data/7952987A/saves/a", "1");
        all.write("games/photos/data/x", "1");
        all.write("local/larp/data/7952987A/settings.ini", "");
        let local = all.0.join("local");
        let roaming = all.0.join("roaming");
        let find = || places(Some(&all.0.join("games/Hustler")), Some(&local), Some(&roaming), ID);
        let at = |data: &str, folder: Option<&str>| Place { data: all.0.join(data).join(ID), folder: folder.map(|folder| all.0.join(folder)) };
        assert_eq!(find(), [at("games/Fidelity/data", Some("games/Fidelity")), at("local/larp/data", Some("local/larp"))]);
        // FUNK 2 / vodka AppData locations (Roaming and Local) are found ahead of larp.
        all.write("roaming/funk-larp/data/7952987A/settings.ini", "");
        all.write("local/vodka/data/7952987A/settings.ini", "");
        assert_eq!(
            places(None, Some(&local), Some(&roaming), ID),
            [
                at("roaming/funk-larp/data", Some("roaming/funk-larp")),
                at("local/vodka/data", Some("local/vodka")),
                at("local/larp/data", Some("local/larp")),
            ]
        );
        std::fs::remove_dir_all(all.0.join("roaming")).unwrap();
        std::fs::remove_dir_all(all.0.join("local/vodka")).unwrap();
        // Unpacked over it: what is in this program's own folder is Fidelity's, as its program there says.
        all.write("games/Hustler/bin/larp.exe", "");
        assert_eq!(find()[0], at("games/Hustler/data", Some("games/Hustler")));
        assert_eq!(find().len(), 3);
        std::fs::remove_file(all.0.join("games/Hustler/bin/larp.exe")).unwrap();
        // Named, it may be any of three folders; its own one is known then.
        for named in ["games/Fidelity", "games/Fidelity/data", "games/Fidelity/data/7952987A"] {
            assert_eq!(place(&all.0.join(named), None, ID), Some(at("games/Fidelity/data", Some("games/Fidelity"))), "{named}");
        }
        assert_eq!(place(&all.0.join("games/photos"), None, ID), None);
        // Unpacked into a folder in a folder, and into one beside the one this lies in.
        all.write("games/old/Fidelity/data/7952987A/saves/a", "1");
        all.write("downloads/Fidelity/data/7952987A/saves/a", "1");
        let found = find();
        for more in ["games/old/Fidelity", "downloads/Fidelity"] {
            assert!(found.contains(&at(&format!("{more}/data"), Some(more))), "{more}: {found:?}");
        }
        // Its data may be elsewhere: where its launcher or the player's own list says, or with all others'.
        all.write("games/Fidelity/options.ini", "hdr = on\r\ndata_dir = ..\\kept ; with the others\r\n");
        all.write("games/kept/7952987A/settings.ini", "");
        let kept = place(&all.0.join("games/Fidelity"), Some(&local), ID).unwrap();
        assert_eq!((kept.data.canonicalize().unwrap(), &kept.folder), (all.0.join("games/kept").join(ID).canonicalize().unwrap(), &Some(all.0.join("games/Fidelity"))));
        assert_eq!(switches_of(&kept), [("LARP_HDR".to_owned(), "1".to_owned())]);
        // Its package's, its launcher's and the player's own: the last word on each.
        all.write("games/Fidelity/play-set.txt", "LARP_HDR=0\r\nLARP_RR=on\r\nLARP_REFLEX=off\r\n");
        all.write("games/Fidelity/env.ini", "LARP_RR =\r\nLARP_REFLEX = boost\r\nLARP_CACHE_DIR = D:\\cache\r\n");
        let switches: Vec<_> = switches_of(&kept).iter().map(|(name, value)| format!("{name}={value}")).collect();
        assert_eq!(switches, ["LARP_HDR=1", "LARP_REFLEX=boost"]);
        all.write("games/Fidelity/options.ini", "data_dir = default\r\n");
        assert_eq!(place(&all.0.join("games/Fidelity"), Some(&local), ID), Some(at("local/larp/data", Some("games/Fidelity"))));
        assert_eq!(find().iter().filter(|place| place.data == at("local/larp/data", None).data).count(), 1);
        all.write("games/Fidelity/env.ini", &format!("LARP_DATA_DIR = {}\r\n", all.0.join("downloads/Fidelity/data").display()));
        assert_eq!(place(&all.0.join("games/Fidelity"), Some(&local), ID), Some(at("downloads/Fidelity/data", Some("games/Fidelity"))));
        std::fs::create_dir_all(all.0.join("empty/er")).unwrap();
        assert!(newest(&all.0.join("games")).is_some() && newest(&all.0.join("empty")).is_none() && newest(&all.0.join("nowhere")).is_none());
    }
}
