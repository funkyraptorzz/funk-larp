//! What the mod needs from the system and the layer, once for each kind of library: the DLL calls
//! Windows (and guards its game calls with `guard.c`), the `.so` asks PengVIn's mod host.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
