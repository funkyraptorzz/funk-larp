//! Quick Play: a desktop shortcut that starts this launcher with `--play`.

use std::path::{Path, PathBuf};

pub const ARG: &str = "--play";
pub const NAME: &str = "Funk 2 Quick Play.lnk";

pub fn quick_play_requested(args: impl IntoIterator<Item = String>) -> bool {
    args.into_iter().skip(1).any(|a| a.eq_ignore_ascii_case(ARG))
}

#[cfg(windows)]
pub fn create(exe: &Path) -> Result<PathBuf, String> {
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::{
        System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, IPersistFile},
        UI::Shell::{IShellLinkW, ShellLink, SHGetKnownFolderPath, FOLDERID_Desktop},
    };

    if !exe.is_absolute() || !exe.is_file() { return Err("Could not locate the launcher program.".into()); }
    let dir = exe.parent().ok_or("The launcher has no folder")?;
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let target = wide(exe.as_os_str());
    let working = wide(dir.as_os_str());
    let args = wide(OsStr::new(ARG));
    let description = wide(OsStr::new("Start FUNK with your Funk 2 settings"));
    let mut initialized = false;
    // S_FALSE means COM was initialized successfully and still needs balancing.
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if init.is_ok() { initialized = true; }
    else if init.0 != 0x80010106u32 as i32 { return Err(format!("Windows could not create the shortcut: {init}")); }
    let result = (|| unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("Windows could not create the shortcut: {e}"))?;
        link.SetPath(PCWSTR(target.as_ptr())).map_err(|e| e.to_string())?;
        link.SetArguments(PCWSTR(args.as_ptr())).map_err(|e| e.to_string())?;
        link.SetWorkingDirectory(PCWSTR(working.as_ptr())).map_err(|e| e.to_string())?;
        link.SetIconLocation(PCWSTR(target.as_ptr()), 0).map_err(|e| e.to_string())?;
        link.SetDescription(PCWSTR(description.as_ptr())).map_err(|e| e.to_string())?;
        let desktop = SHGetKnownFolderPath(&FOLDERID_Desktop, windows::Win32::UI::Shell::KNOWN_FOLDER_FLAG(0), None)
            .map_err(|e| format!("Windows could not find the desktop folder: {e}"))?;
        let desktop_path = PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(desktop.0, (0..).take_while(|&i| *desktop.0.add(i) != 0).count())));
        CoTaskMemFree(Some(desktop.0 as _));
        let path = desktop_path.join(NAME);
        let save = wide(path.as_os_str());
        let persist: IPersistFile = link.cast().map_err(|e| e.to_string())?;
        persist.Save(PCWSTR(save.as_ptr()), true).map_err(|e| format!("Windows could not create the shortcut: {e}"))?;
        Ok(path)
    })();
    if initialized { unsafe { CoUninitialize(); } }
    result
}

#[cfg(not(windows))]
pub fn create(_exe: &Path) -> Result<PathBuf, String> {
    Err("Quick Play shortcuts are available on Windows only.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_play_argument_asks_for_quick_play() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(quick_play_requested(args(&["funk-launcher.exe", "--play"])));
        assert!(quick_play_requested(args(&["funk-launcher.exe", "--PLAY"])));
        assert!(!quick_play_requested(args(&["funk-launcher.exe"])));
        assert!(!quick_play_requested(args(&["--play"])));
        assert!(!quick_play_requested(args(&["funk-launcher.exe", "--playful"])));
    }
    #[test]
    fn shortcut_name_and_argument_are_stable() {
        assert_eq!(NAME, "Funk 2 Quick Play.lnk");
        assert_eq!(ARG, "--play");
        assert!(NAME.ends_with(".lnk"));
    }
    #[test]
    fn a_missing_launcher_is_refused() {
        assert!(create(Path::new("relative.exe")).is_err());
        assert!(create(&std::env::temp_dir().join("no-such-funk-launcher.exe")).is_err());
    }
}
