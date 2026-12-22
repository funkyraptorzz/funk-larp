//! Running helper programs, and telling whether the game is running.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Our own short `larp.exe` helpers (`nv-profile`, `zip-logs`), which are not
/// the game.
static HELPERS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

pub fn in_new_console(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    command.creation_flags(CREATE_NEW_CONSOLE);
    command
}

pub fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Terminates a child process and its descendants (e.g. PowerShell + `larp.exe`).
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill.exe");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hidden(&mut cmd);
        let _ = cmd.status();
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

/// Runs a helper without a window and returns its output, stopping it after
/// `limit`.
pub fn capture(command: &mut Command, limit: Duration) -> Result<String, String> {
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    // Locked until the id is listed, so the game check cannot see it unlisted.
    let mut helpers = HELPERS.lock().unwrap();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let id = child.id();
    helpers.push(id);
    drop(helpers);
    let mut pipe = child.stdout.take();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe.as_mut() {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(30)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break Err("The helper did not finish in time".to_owned());
            }
        }
    };
    HELPERS.lock().unwrap().retain(|&p| p != id);
    let out = reader.join().unwrap_or_default();
    match status {
        Ok(s) if s.success() => Ok(out),
        Ok(s) => Err(format!("Helper exited with {s}")),
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
pub fn running_processes() -> Vec<(u32, String)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is used and closed here, and `entry` has its
    // size set as the API requires.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.push((
                entry.th32ProcessID,
                String::from_utf16_lossy(&entry.szExeFile[..len]),
            ));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    out
}

#[cfg(not(windows))]
pub fn running_processes() -> Vec<(u32, String)> {
    Vec::new()
}

pub fn is_game_process(name: &str) -> bool {
    name.eq_ignore_ascii_case("larp.exe") || name.eq_ignore_ascii_case(crate::paths::GAME_EXE)
}

pub fn game_running() -> bool {
    let helpers = HELPERS.lock().unwrap();
    running_processes()
        .iter()
        .any(|(id, name)| is_game_process(name) && !helpers.contains(id))
}

/// Opens a folder in Explorer.
pub fn open_folder(path: &Path) -> Result<(), String> {
    if !path.is_dir() {
        return Err(format!("{} does not exist yet", path.display()));
    }
    Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}
