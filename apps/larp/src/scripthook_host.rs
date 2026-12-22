// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

const SUPPORTED_TIMESTAMP: u32 = 1_794_606_036;
const DLL_LOAD_DIR_AND_DEFAULT_DIRS: u32 = 0x1100;

#[repr(C)]
struct TitleInfo {
    struct_size: u32,
    version: u32,
    image_base: *mut c_void,
    image_size: u64,
    exe_path: *const u16,
}

const _: () = assert!(std::mem::size_of::<TitleInfo>() == 32);
type HostedStart = unsafe extern "C" fn(*const TitleInfo) -> i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(path: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
    fn FreeLibrary(module: *mut c_void) -> i32;
}

fn requested(host: Option<&std::ffi::OsStr>, builtin: Option<&std::ffi::OsStr>) -> bool {
    host == Some("1".as_ref()) && builtin != Some("1".as_ref())
}

#[test]
fn hosted_input_requires_explicit_opt_in_and_yields_to_builtin_coop() {
    let on = Some("1".as_ref());
    assert!(requested(on, None));
    assert!(!requested(None, None));
    assert!(!requested(Some("0".as_ref()), None));
    assert!(!requested(on, on));
}

fn folder() -> std::io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("VICTORY_SCRIPTHOOK_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir).canonicalize();
    }
    let exe = std::env::current_exe()?;
    exe.with_file_name("..").join("scripthook").canonicalize()
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Start the locally installed trainer core once the supported image is mapped
/// and bound, before the title runs. When disabled, perform no filesystem work.
pub(crate) fn start(title_dir: &Path, hash: &str, base: usize, size: u64, timestamp: u32) {
    if !requested(
        std::env::var_os("VICTORY_SCRIPTHOOK").as_deref(),
        std::env::var_os("LARP_COOP").as_deref(),
    ) {
        return;
    }
    if timestamp != SUPPORTED_TIMESTAMP {
        eprintln!("ScriptHook VI skipped: unsupported title timestamp {timestamp}.");
        return;
    }
    let paths = || -> std::io::Result<_> {
        let game = title_dir.canonicalize()?;
        let root = folder()?;
        let shvi = root.join("shvi").canonicalize()?;
        let dll = shvi.join("shvi_core.dll").canonicalize()?;
        if root.starts_with(&game) || !shvi.starts_with(&root) || !dll.starts_with(&shvi) {
            return Err(std::io::Error::other(
                "ScriptHook VI must be outside the game folder",
            ));
        }
        Ok((root, dll))
    };
    let (root, dll) = match paths() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("ScriptHook VI skipped: {error}.");
            return;
        }
    };

    // SAFETY: the absolute path is nul-terminated and all loader arguments are valid.
    let module = unsafe {
        LoadLibraryExW(
            wide(&dll).as_ptr(),
            std::ptr::null_mut(),
            DLL_LOAD_DIR_AND_DEFAULT_DIRS,
        )
    };
    if module.is_null() {
        eprintln!(
            "ScriptHook VI could not load the local core: {}.",
            std::io::Error::last_os_error()
        );
        return;
    }
    // SAFETY: this is a live module and the export name is a C string.
    let entry = unsafe { GetProcAddress(module, c"victory_on_title_mapped".as_ptr().cast()) };
    if entry.is_null() {
        // SAFETY: no exported function has been called and this is our loader reference.
        unsafe { FreeLibrary(module) };
        eprintln!("ScriptHook VI skipped: the local core has no hosted startup export.");
        return;
    }

    // The fake title path selects the local shvi directory. Keep it for the
    // life of the process, including any deferred initialization by the core.
    let path = Box::leak(wide(&root.join("game_scarlett_master.exe")).into_boxed_slice());
    let info = TitleInfo {
        struct_size: std::mem::size_of::<TitleInfo>() as u32,
        version: 1,
        image_base: base as *mut c_void,
        image_size: size,
        exe_path: path.as_ptr(),
    };
    // SAFETY: the named export has the published hosted ABI. The caller keeps
    // the bound image mapped throughout execution. Keep the loaded DLL alive
    // because hosted startup may have started a worker or installed callbacks.
    let result = unsafe { std::mem::transmute::<*const c_void, HostedStart>(entry)(&info) };
    if result == 0 {
        // The vehicle reader supplies pause/frontend state even with driving aids off.
        if hash.starts_with("b99f876b74d4a77f") {
            // SAFETY: this is the mapped 1.0.2.1 image checked by vehicle::install.
            unsafe { larp_hle::vehicle::know_image(base) };
        }
        if !larp_hle::modules::gameinput::enable_hosted_input() {
            eprintln!("ScriptHook VI input page unavailable. Keeping standard input.");
            return;
        }
        eprintln!(
            "ScriptHook VI accepted hosted startup. See the local shvi.log for initialization."
        );
    } else {
        eprintln!(
            "ScriptHook VI rejected hosted startup with code {result}. Continuing the title."
        );
    }
}
