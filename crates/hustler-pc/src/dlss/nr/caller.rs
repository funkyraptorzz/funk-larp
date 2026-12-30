//! Scoped IAT hook on `GetModuleFileNameW`/`A` inside a direct-loaded
//! `nvngx_dlssnr.dll` so it sees `"nvngx.dll"` on the calling thread during
//! direct ABI calls. Adapted from Bedrock / larpcity/larp#3157 (GPL-3.0).

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HMODULE, SetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_DIRECTORY_ENTRY_IAT, IMAGE_NT_HEADERS64, IMAGE_NT_OPTIONAL_HDR64_MAGIC,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameA, GetModuleFileNameW, GetModuleHandleW, GetProcAddress,
};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

#[repr(C)]
#[derive(Default)]
struct ModuleInfo {
    lp_base_of_dll: *mut core::ffi::c_void,
    size_of_image: u32,
    entry_point: *mut core::ffi::c_void,
}

#[link(name = "psapi")]
unsafe extern "system" {
    fn K32GetModuleInformation(
        hprocess: *mut core::ffi::c_void,
        hmodule: HMODULE,
        lpmodinfo: *mut ModuleInfo,
        cb: u32,
    ) -> i32;
}

thread_local! {
    static CALLER: Cell<HMODULE> = const { Cell::new(std::ptr::null_mut()) };
}

pub(super) fn scoped<T>(call: impl FnOnce() -> T) -> T {
    struct Reset(HMODULE);
    impl Drop for Reset {
        fn drop(&mut self) {
            CALLER.set(self.0);
        }
    }
    // SAFETY: null queries the current executable without adding a ref.
    let _reset = Reset(CALLER.replace(unsafe { GetModuleHandleW(std::ptr::null()) }));
    call()
}

fn applies(module: HMODULE) -> bool {
    !module.is_null() && CALLER.get() == module
}

unsafe fn alias<T: From<u8>>(dst: *mut T, size: u32) -> u32 {
    const NAME: &[u8] = b"nvngx.dll";
    if dst.is_null() || size == 0 {
        // SAFETY: sets calling thread's last error.
        unsafe { SetLastError(ERROR_INSUFFICIENT_BUFFER) };
        return 0;
    }
    let n = NAME.len().min(size as usize - 1);
    for (index, &byte) in NAME[..n].iter().enumerate() {
        // SAFETY: caller provides `size` elements.
        unsafe { dst.add(index).write(T::from(byte)) };
    }
    // SAFETY: room reserved for NUL terminator.
    unsafe { dst.add(n).write(T::from(0)) };
    if n < NAME.len() {
        // SAFETY: Win32 returns size on truncation.
        unsafe { SetLastError(ERROR_INSUFFICIENT_BUFFER) };
        size
    } else {
        n as u32
    }
}

unsafe extern "system" fn wide(module: HMODULE, dst: *mut u16, size: u32) -> u32 {
    // SAFETY: exact GetModuleFileNameW ABI.
    unsafe {
        if applies(module) { alias(dst, size) } else { GetModuleFileNameW(module, dst, size) }
    }
}

unsafe extern "system" fn narrow(module: HMODULE, dst: *mut u8, size: u32) -> u32 {
    // SAFETY: exact GetModuleFileNameA ABI.
    unsafe {
        if applies(module) { alias(dst, size) } else { GetModuleFileNameA(module, dst, size) }
    }
}

struct Slot {
    address: usize,
    original: usize,
    replacement: usize,
}

impl Slot {
    fn swap(&self, from: usize, to: usize) -> Result<(), &'static str> {
        let mut old = 0u32;
        // SAFETY: aligned pointer inside the loaded DLL's IAT.
        if unsafe { VirtualProtect(self.address as _, size_of::<usize>(), PAGE_READWRITE, &mut old) } == 0 {
            return Err("cannot unprotect IAT for direct DLSS NR");
        }
        // SAFETY: aligned writable IAT slot.
        let changed = unsafe { AtomicUsize::from_ptr(self.address as *mut usize) }
            .compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok();
        let mut dummy = 0u32;
        // SAFETY: restore original page protection.
        unsafe { VirtualProtect(self.address as _, size_of::<usize>(), old, &mut dummy) };
        changed.then_some(()).ok_or("IAT slot mismatch for direct DLSS NR")
    }
}

pub(super) struct Imports(Vec<Slot>);

impl Drop for Imports {
    fn drop(&mut self) {
        for slot in self.0.drain(..).rev() {
            let _ = slot.swap(slot.replacement, slot.original);
        }
    }
}

impl Imports {
    /// # Safety
    /// `module` is a live mapped PE32+ DLL handle that outlives `Imports`.
    pub(super) unsafe fn install(module: HMODULE) -> Result<Self, &'static str> {
        let mut info = ModuleInfo::default();
        // SAFETY: valid process and module handle.
        if unsafe { K32GetModuleInformation(GetCurrentProcess(), module, &mut info, size_of::<ModuleInfo>() as u32) } == 0
            || info.lp_base_of_dll != module
            || info.size_of_image < 64
        {
            return Err("cannot read module info for direct DLSS NR");
        }
        let base = module.cast::<u8>();
        let size = info.size_of_image as usize;
        // SAFETY: mapped PE headers inside `size`.
        let offset = unsafe { base.add(0x3c).cast::<u32>().read_unaligned() } as usize;
        if offset + size_of::<IMAGE_NT_HEADERS64>() > size {
            return Err("invalid PE header for direct DLSS NR");
        }
        // SAFETY: NT header fits within `size`.
        let nt = unsafe { base.add(offset).cast::<IMAGE_NT_HEADERS64>().read_unaligned() };
        if nt.Signature != 0x4550
            || nt.OptionalHeader.Magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC
            || nt.OptionalHeader.NumberOfRvaAndSizes <= u32::from(IMAGE_DIRECTORY_ENTRY_IAT)
        {
            return Err("invalid NT header for direct DLSS NR");
        }
        let dir = nt.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IAT as usize];
        let start = dir.VirtualAddress as usize;
        let end = start + dir.Size as usize;
        let step = size_of::<usize>();
        if start == 0 || end > size || !start.is_multiple_of(step) || !end.is_multiple_of(step) {
            return Err("invalid IAT directory for direct DLSS NR");
        }
        // SAFETY: kernel32 is always loaded.
        let kernel = unsafe { GetModuleHandleW(windows_sys::w!("kernel32.dll")) };
        if kernel.is_null() {
            return Err("kernel32 not found");
        }
        let mut imports = Self(Vec::new());
        for (name, replacement) in [
            (c"GetModuleFileNameW", wide as *const () as usize),
            (c"GetModuleFileNameA", narrow as *const () as usize),
        ] {
            // SAFETY: live kernel32 handle and NUL-terminated name.
            let original = unsafe { GetProcAddress(kernel, name.as_ptr().cast()) }.ok_or("missing kernel32 export")? as usize;
            for off in (start..end).step_by(step) {
                // SAFETY: aligned resolved IAT entry.
                let ptr = unsafe { base.add(off).cast::<usize>() };
                if unsafe { ptr.read() } == original {
                    let slot = Slot { address: ptr as usize, original, replacement };
                    slot.swap(original, replacement)?;
                    imports.0.push(slot);
                }
            }
        }
        Ok(imports)
    }
}
