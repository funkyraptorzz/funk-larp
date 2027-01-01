//! The DLL's `WeatherEvolved.log` beside it, started afresh each launch; under PengVIn, the log its
//! host keeps for the mod.

use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_os = "linux")]
pub use crate::pengvin::write_log as write;
#[cfg(windows)]
pub use file::{open, write};

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub fn set_verbose(on: bool) {
    VERBOSE.store(on, Ordering::Relaxed);
}

pub fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

#[cfg(windows)]
mod file {
    use std::fs::File;
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::Mutex;

    static FILE: Mutex<Option<File>> = Mutex::new(None);

    pub fn open(path: PathBuf) {
        if let Ok(f) = File::create(path) {
            *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
        }
    }

    pub fn write(line: &str) {
        let mut g = FILE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = g.as_mut() {
            let t = now();
            let _ = writeln!(f, "[{t}] {line}");
            let _ = f.flush();
        }
    }

    fn now() -> String {
        let mut st = windows_sys::Win32::Foundation::SYSTEMTIME {
            wYear: 0,
            wMonth: 0,
            wDayOfWeek: 0,
            wDay: 0,
            wHour: 0,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 0,
        };
        // SAFETY: writes the struct we pass.
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st) };
        format!("{:02}:{:02}:{:02}.{:03}", st.wHour, st.wMinute, st.wSecond, st.wMilliseconds)
    }
}

#[macro_export]
macro_rules! log {
    ($($a:tt)*) => { $crate::log::write(&format!($($a)*)) };
}

/// Only in development mode.
#[macro_export]
macro_rules! dlog {
    ($($a:tt)*) => { if $crate::log::verbose() { $crate::log::write(&format!($($a)*)) } };
}
