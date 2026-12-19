#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
fn restrict_dll_search_to_system32() {
    // Process-local flag (unlike SetDllDirectoryW, not inherited by child larp.exe):
    // keeps game mod proxies beside funk-launcher.exe from crashing the launcher.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetDefaultDllDirectories(directory_flags: u32) -> i32;
    }
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
}

fn main() {
    #[cfg(windows)]
    restrict_dll_search_to_system32();
    funk_launcher_lib::run()
}
