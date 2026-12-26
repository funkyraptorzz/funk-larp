//! Windows' file and folder pickers, opening a file or folder, the console's letters, and starting the game and what makes it ready,
//! without a console: what a program writes goes into a file, and a message comes back when it has ended.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, RECT, WAIT_TIMEOUT};
use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar, WC_NO_BEST_FIT_CHARS, WideCharToMultiByte};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SPI_GETWORKAREA, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
use windows::core::{BOOL, HSTRING, PCSTR, PCWSTR, PWSTR, w};

/// COM for the pickers (the window's thread, apartment-threaded as Windows' dialogs want it).
pub fn init_com() {
    // SAFETY: once on the main thread before any window; a second call only returns S_FALSE.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
}

/// The picker of a program (`folder` false: `.exe` files) or a folder, opening at `start` (or its folder) when
/// it is there, over the launcher's window. `None` when cancelled.
pub fn pick(folder: bool, title: &str, start: Option<&Path>) -> Option<PathBuf> {
    unsafe {
        let owner: HWND = GetForegroundWindow();
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut options = dialog.GetOptions().ok()?;
        options |= FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        if folder {
            options |= FOS_PICKFOLDERS;
        }
        dialog.SetOptions(options).ok()?;
        if !folder {
            let types = [
                COMDLG_FILTERSPEC { pszName: w!("Programs (*.exe)"), pszSpec: w!("*.exe") },
                COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
            ];
            let _ = dialog.SetFileTypes(&types);
        }
        let _ = dialog.SetTitle(&HSTRING::from(title));
        let at = start.and_then(|p| if p.is_dir() { Some(p.to_owned()) } else { p.parent().map(Path::to_owned) });
        if let Some(at) = at.filter(|p| p.is_dir()) {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(at.as_os_str()), None) {
                let _ = dialog.SetFolder(&item);
            }
        }
        let owner = if owner.0.is_null() { None } else { Some(owner) };
        dialog.Show(owner).ok()?;
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(PathBuf::from)
    }
}

/// Opens `path` in its program (the log in the text editor, a folder in Explorer).
pub fn open(path: &Path) -> bool {
    let r = unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(path.as_os_str()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    r.0 as isize > 32
}

/// Opens a web URL in the default browser.
pub fn open_url(url: &str) -> bool {
    let r = unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(url), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    r.0 as isize > 32
}

/// A program to start, without a console: what it writes goes into `log`, from the file's beginning.
#[derive(Clone, Debug)]
pub struct Start {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Its switches. What this process has of them itself is not handed on: only what the player chose counts.
    pub env: Vec<(&'static str, String)>,
    pub log: PathBuf,
}

impl Start {
    /// As one line, for the tests' record.
    pub fn line(&self) -> String {
        let env: String = self.env.iter().map(|(name, value)| format!("{name}={value} ")).collect();
        let args: String = self.args.iter().map(|arg| format!(" {arg}")).collect();
        format!("{env}{}{args} > {}", self.program.display(), self.log.display())
    }
}

/// The exit code of what was stopped by [`stop`]: Windows' own for a program that was told to end.
pub const STOPPED: u32 = 0xC000_013A;

/// Starts it in `dir`. When it has ended, its exit code comes on `done` with `tag` (`u32::MAX`: nobody can say), and `wake` is called. `playing`: the
/// file that is there while the game runs; a game that ends and begins itself anew has not ended yet. Its process's number.
pub fn run<T: Send + 'static>(
    start: &Start,
    dir: &Path,
    playing: Option<PathBuf>,
    tag: T,
    done: Sender<(T, u32)>,
    wake: impl FnOnce() + Send + 'static,
) -> std::io::Result<u32> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if let Some(folder) = start.log.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let log = std::fs::File::create(&start.log)?;
    let mut command = Command::new(&start.program);
    for (name, _) in std::env::vars_os() {
        let known = name.to_string_lossy().to_ascii_uppercase();
        if known.starts_with("LARP_") || known.starts_with("HUSTLER_") {
            command.env_remove(&name);
        }
    }
    command.args(&start.args).envs(start.env.iter().map(|(name, value)| (name, value))).current_dir(dir);
    command.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log).creation_flags(CREATE_NO_WINDOW);
    let mut child = command.spawn()?;
    let (id, program) = (child.id(), start.program.clone());
    std::thread::spawn(move || {
        let mut code = child.wait().ok().and_then(|s| s.code()).map_or(u32::MAX, |c| c as u32);
        if let Some(playing) = playing {
            let mut seen = vec![id];
            // (What compiles for the game is the same program: it does not play, and its end is not the game's.)
            while code == 0 && let Some((next, process)) = another(&program, &seen) {
                seen.push(next);
                if let Some(end) = process.end(&playing) {
                    code = end;
                }
            }
        }
        let _ = done.send((tag, code));
        wake();
    });
    Ok(id)
}

/// A process somebody else started.
struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: a handle of ours.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    /// Waits until it has ended: with which code, if it was the game (`playing` was there meanwhile).
    fn end(&self, playing: &Path) -> Option<u32> {
        let mut played = false;
        loop {
            played |= playing.exists();
            // SAFETY: a handle that may be waited for.
            if unsafe { WaitForSingleObject(self.0, Duration::from_millis(500).as_millis() as u32) } != WAIT_TIMEOUT {
                break;
            }
        }
        let mut code = u32::MAX;
        // SAFETY: a handle that may be asked, and a place for the answer.
        let _ = unsafe { GetExitCodeProcess(self.0, &mut code) };
        played.then_some(code)
    }

    fn program(&self) -> Option<PathBuf> {
        let mut name = [0u16; 1024];
        let mut length = name.len() as u32;
        // SAFETY: a handle that may be asked, and room for so many letters.
        unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut length) }.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&name[..length as usize])))
    }
}

/// A running process of `program` that is none of these.
fn another(program: &Path, seen: &[u32]) -> Option<(u32, Process)> {
    let name = program.file_name()?.to_string_lossy().into_owned();
    let same = |a: &Path| a.as_os_str().eq_ignore_ascii_case(program.as_os_str());
    // SAFETY: a list of our own, which is given back.
    let list = Process(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?);
    let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: the list, and an entry with its size.
    let mut more = unsafe { Process32FirstW(list.0, &mut entry) }.is_ok();
    while more {
        let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
        let id = entry.th32ProcessID;
        if !seen.contains(&id) && String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(&name) {
            // SAFETY: a plain call; the handle is given back.
            if let Ok(process) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, id) } {
                let process = Process(process);
                if process.program().is_some_and(|its| same(&its)) {
                    return Some((id, process));
                }
            }
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(list.0, &mut entry) }.is_ok();
    }
    None
}

/// Ends a program that [`run`] started and that may be broken off at any time. (Its number is nobody else's as long as its thread waits for it.)
pub fn stop(id: u32) -> bool {
    // SAFETY: a process of ours; the handle is given back.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, id) else { return false };
        TerminateProcess(Process(process).0, STOPPED).is_ok()
    }
}

/// A text in the letters of Windows' console: START.cmd and SETUP.cmd read and write game-dir.txt so.
pub fn from_console(bytes: &[u8]) -> String {
    let mut wide = vec![0u16; bytes.len()];
    // SAFETY: no text has more letters than bytes.
    let length = unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..length.max(0) as usize])
}

/// ... and a text for it. One with a letter that the console does not have stays as it is, in UTF-8.
pub fn to_console(text: &str) -> Vec<u8> {
    if text.is_ascii() {
        return text.as_bytes().to_vec();
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut out = vec![0u8; wide.len() * 4];
    let mut lost = BOOL(0);
    // SAFETY: room for four bytes a letter, and a place for whether one was lost.
    let length = unsafe { WideCharToMultiByte(CP_OEMCP, WC_NO_BEST_FIT_CHARS, &wide, Some(&mut out), PCSTR::null(), Some(&raw mut lost)) };
    out.truncate(length.max(0) as usize);
    if out.is_empty() || lost.as_bool() { text.as_bytes().to_vec() } else { out }
}

/// The main display's work area in pixels (the screen less the taskbar), if Windows says.
pub fn work_area() -> Option<(i32, i32)> {
    let mut r = RECT::default();
    // SAFETY: SPI_GETWORKAREA writes one RECT.
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut r).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }
        .ok()?;
    Some((r.right - r.left, r.bottom - r.top))
}

/// The main display's scale (1.0 at 96 DPI).
pub fn system_scale() -> f32 {
    // SAFETY: no arguments.
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForSystem() };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

// ---- the window's corners (square on Windows 11, as Kelvaroq's) ----

#[repr(C)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [u16; 128],
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const std::ffi::c_void, size: u32) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
}

/// Windows' build number (RtlGetVersion, which is not shimmed the way GetVersionEx is).
pub fn windows_build() -> u32 {
    let mut info = OsVersionInfoW { size: std::mem::size_of::<OsVersionInfoW>() as u32, major: 0, minor: 0, build: 0, platform: 0, csd: [0; 128] };
    if unsafe { RtlGetVersion(&mut info) } == 0 { info.build } else { 0 }
}

/// Square corners for the window (DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_DONOTROUND) and a dark frame
/// (DWMWA_USE_IMMERSIVE_DARK_MODE): only this window's own DWM attributes, no system setting. False where DWM refuses
/// it (before Windows 11, which does not round them).
pub fn square_window(hwnd: isize) -> bool {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWCP_DONOTROUND: u32 = 1;
    unsafe {
        let dark: u32 = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&dark as *const u32).cast(), 4);
        let corners: u32 = DWMWCP_DONOTROUND;
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&corners as *const u32).cast(), 4) >= 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(line: &str, log: &Path) -> Start {
        let program = PathBuf::from(std::env::var_os("ComSpec").unwrap_or_else(|| r"C:\windows\system32\cmd.exe".into()));
        Start { program, args: ["/d", "/c", line].map(str::to_owned).into(), env: vec![("LARP_OF_THE_TEST", "1".into())], log: log.to_owned() }
    }

    #[test]
    fn what_was_started_writes_into_its_file_and_its_end_is_heard_of() {
        let dir = std::env::temp_dir().join(format!("hustler-launcher-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let log = dir.join("logs").join("a.log");
        run(&shell("echo %LARP_OF_THE_TEST%& exit 3", &log), &dir, None, 'a', tx.clone(), || ()).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(60)).unwrap(), ('a', 3));
        assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "1");
        // One that would run on is stopped.
        let id = run(&shell("pause", &dir.join("b.log")), &dir, None, 'b', tx, || ());
        let id = id.unwrap();
        if rx.recv_timeout(Duration::from_millis(300)).is_err() {
            assert!(stop(id));
            assert_eq!(rx.recv_timeout(Duration::from_secs(60)).unwrap(), ('b', STOPPED));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_running_program_is_found_by_its_path() {
        let own = std::env::current_exe().unwrap();
        let (id, process) = another(&own, &[]).unwrap();
        assert_eq!(id, std::process::id());
        assert!(process.program().unwrap().as_os_str().eq_ignore_ascii_case(own.as_os_str()));
        assert!(another(&own, &[id]).is_none());
        assert!(another(&own.with_file_name("nobody.exe"), &[]).is_none());
    }

    #[test]
    fn the_consoles_letters_come_back() {
        for text in ["D:\\Games\\The game", "D:\\Spiele\\M\u{fc}ll", "D:\\\u{65e5}\u{672c}"] {
            let bytes = to_console(text);
            let back = std::str::from_utf8(&bytes).map_or_else(|_| from_console(&bytes), str::to_owned);
            assert_eq!(back, text);
        }
    }
}
