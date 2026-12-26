//! What each program holds of the card's dedicated memory, as Task Manager counts it
//! (`GPU Process Memory`), plus a 1-click "Free stuck VRAM" action that restarts Windows'
//! Desktop Window Manager (`dwm.exe`) for the current session only.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HWND, WAIT_OBJECT_0, WIN32_ERROR};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

/// Above this threshold (in MB), `dwm.exe` is likely holding leaked/stuck VRAM that can starve the game.
pub const STUCK_DWM_MB: u64 = 1100;

/// One program and its dedicated VRAM usage in MB.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub name: String,
    pub mb: u64,
}

/// What Windows' desktop (`dwm.exe`) held before and after being restarted, in MB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Freed {
    pub before: u64,
    pub after: u64,
}

/// The desktop of this sign-in only. Ends without fault only if another one took its place.
const NEW_DESKTOP: &str = "$mine = (Get-Process -Id $PID).SessionId; \
    function now { Get-Process -Name dwm -ErrorAction SilentlyContinue | Where-Object SessionId -eq $mine }; \
    $old = (now).Id; if (-not $old) { exit 2 }; \
    Stop-Process -Id $old -Force -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 500; \
    if ((now).Id -eq $old) { taskkill.exe /F /PID $old | Out-Null }; \
    foreach ($i in 1..40) { $new = (now).Id; if ($new -and $new -ne $old) { exit 0 }; Start-Sleep -Milliseconds 250 }; exit 3";

/// Dedicated VRAM held by `dwm.exe`, in MB.
pub fn dwm_mb() -> Result<u64, String> {
    Ok(read()?.iter().find(|h| h.name.eq_ignore_ascii_case("dwm.exe")).map_or(0, |h| h.mb))
}

/// Starts Windows' desktop (`dwm.exe`) anew for the current session only, releasing VRAM it lost track of.
/// Windows itself brings it back. One UAC prompt; the screen is black for a moment. Refuses while the game
/// is running or within a 2-minute cooldown. The GPU itself is never touched.
pub fn free(window: isize) -> Result<Freed, String> {
    // Windows signs one out if its desktop goes again and again.
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() <= Duration::from_secs(120)) {
        return Err("This was just done. Wait two minutes before you do it again.".into());
    }
    let game = |name: &String| {
        matches!(
            name.to_ascii_lowercase().as_str(),
            "funk.exe" | "hustler.exe" | "hustler_builder.exe" | "shadermaker.exe"
        )
    };
    if names()?.values().any(game) {
        return Err("Close the game first.".into());
    }
    let before = dwm_mb()?;
    elevated_powershell(window, NEW_DESKTOP)?;
    *last = Some(Instant::now());
    // It takes back what it needs for the windows that are open.
    std::thread::sleep(Duration::from_secs(3));
    Ok(Freed { before, after: dwm_mb()? })
}

/// Runs `script` in an elevated hidden PowerShell (one UAC prompt, parented to `window`) and waits for it.
fn elevated_powershell(window: isize, script: &str) -> Result<(), String> {
    let args = HSTRING::from(format!("-NoProfile -NonInteractive -WindowStyle Hidden -Command \"{script}\""));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        hwnd: HWND(window as *mut _),
        lpVerb: w!("runas"),
        lpFile: w!("powershell.exe"),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    const NO_ANSWER: u32 = 0x2000_0001;
    const PATIENCE_MS: u32 = 30_000;
    // SAFETY: COM is initialized and uninitialized on this thread; `info` and `args` outlive the call;
    // the returned process handle is closed before returning.
    let code = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let started = ShellExecuteExW(&mut info);
        let mut code = NO_ANSWER;
        if let Err(e) = started {
            code = WIN32_ERROR::from_error(&e).map_or(NO_ANSWER, |e| e.0);
        } else if !info.hProcess.is_invalid() {
            if WaitForSingleObject(info.hProcess, PATIENCE_MS) == WAIT_OBJECT_0 {
                let _ = GetExitCodeProcess(info.hProcess, &mut code);
            }
            let _ = CloseHandle(info.hProcess);
        }
        if com.is_ok() {
            CoUninitialize();
        }
        code
    };
    match code {
        0 => Ok(()),
        c if c == ERROR_CANCELLED.0 => Err("Administrator approval was cancelled.".into()),
        c => Err(format!("The desktop could not be restarted (exit code {c}).")),
    }
}

/// Dedicated VRAM per program (largest first, omitting programs under 8 MB).
pub fn read() -> Result<Vec<Holder>, String> {
    let names = names()?;
    let found = counter(w!("\\GPU Process Memory(*)\\Dedicated Usage"))?;
    Ok(merge(found.into_iter().filter_map(|(instance, bytes)| {
        Some((names.get(&pid(&instance)?).cloned().unwrap_or_else(|| "Windows".into()), bytes))
    })))
}

/// The process ID of a counter instance such as `pid_1234_luid_0x0_0xBEEF_phys_0`.
fn pid(instance: &str) -> Option<u32> {
    instance.strip_prefix("pid_")?.split('_').next()?.parse().ok()
}

/// Per program, the largest first, without those that hold next to nothing.
fn merge(items: impl IntoIterator<Item = (String, u64)>) -> Vec<Holder> {
    let mut by_name = BTreeMap::<String, u64>::new();
    for (name, bytes) in items {
        *by_name.entry(name).or_default() += bytes;
    }
    let mut list: Vec<_> = by_name
        .into_iter()
        .map(|(name, bytes)| Holder { name, mb: bytes >> 20 })
        .filter(|holder| holder.mb >= 8)
        .collect();
    list.sort_by(|a, b| b.mb.cmp(&a.mb));
    list
}

/// Every instance of a Windows PDH counter with its bytes, omitting zero entries.
fn counter(path: PCWSTR) -> Result<Vec<(String, u64)>, String> {
    struct Query(PDH_HQUERY);
    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: opened by PdhOpenQueryW and closed once.
            unsafe { PdhCloseQuery(self.0) };
        }
    }

    const MORE: u32 = 0x8000_07D2; // PDH_MORE_DATA
    let mut handle = PDH_HQUERY::default();
    // SAFETY: the query and the buffers outlive the calls, and each result is
    // checked before its output is read. Item names point into the buffer.
    unsafe {
        if PdhOpenQueryW(None, 0, &mut handle) != 0 {
            return Err("Windows' performance counters are not available".into());
        }
        let query = Query(handle);
        let mut counter = PDH_HCOUNTER::default();
        if PdhAddEnglishCounterW(query.0, path, 0, &mut counter) != 0 {
            return Err("Windows has no GPU memory counter".into());
        }
        if PdhCollectQueryData(query.0) != 0 {
            return Err("The GPU memory counter gave nothing".into());
        }
        let (mut bytes, mut count) = (0u32, 0u32);
        let status = PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut bytes, &mut count, None);
        if status != MORE || bytes == 0 {
            return Err("The GPU memory counter gave nothing".into());
        }
        // Eight-byte units keep the items aligned.
        let mut buffer = vec![0u64; bytes.div_ceil(8) as usize];
        let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let status = PdhGetFormattedCounterArrayW(counter, PDH_FMT_LARGE, &mut bytes, &mut count, Some(items));
        if status != 0 {
            return Err("The GPU memory counter changed while it was read".into());
        }
        let mut found = Vec::new();
        for item in std::slice::from_raw_parts(items, count as usize) {
            let Ok(name) = item.szName.to_string() else { continue };
            let held = item.FmtValue.Anonymous.largeValue;
            if item.FmtValue.CStatus <= 1 && held > 0 {
                found.push((name, held as u64));
            }
        }
        Ok(found)
    }
}

fn names() -> Result<HashMap<u32, String>, String> {
    let mut names = HashMap::new();
    // SAFETY: the entry carries its size, and the snapshot is closed after use.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(|e| e.to_string())?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            names.insert(entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..end]));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_desktop_is_started_anew() {
        for never in ["Disable-PnpDevice", "Enable-PnpDevice", "\"", "-Name dwm -Force"] {
            assert!(!NEW_DESKTOP.contains(never), "{never}");
        }
        assert!(NEW_DESKTOP.contains("SessionId -eq $mine") && !NEW_DESKTOP.contains('\n'));
    }

    #[test]
    fn holders_are_merged_per_program() {
        assert_eq!(pid("pid_1234_luid_0x00000000_0x0000D1F6_phys_0"), Some(1234));
        assert_eq!(pid("luid_0x0"), None);
        let list = merge([
            ("chrome.exe".into(), 300 << 20),
            ("dwm.exe".into(), 400 << 20),
            ("chrome.exe".into(), 200 << 20),
            ("x".into(), 1),
        ]);
        let list: Vec<_> = list.iter().map(|h| (h.name.as_str(), h.mb)).collect();
        assert_eq!(list, [("chrome.exe", 500), ("dwm.exe", 400)]);
    }
}
