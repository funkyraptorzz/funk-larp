//! LLVM 3.7 optimisation of emitted DXIL by Microsoft's `dxcompiler.dll`
//! (`IDxcOptimizer`), each result checked by `dxil.dll`'s validator.
//! Off by default on every host; opt-in with `LARP_DXC_OPT=1`. The native
//! Rust D2 DXIL optimizer covers the default path, and external
//! `dxcompiler.dll` builds crashed the process (Windows SDK / pre-1.8 copies).
//!
//! DXIL is LLVM 3.7 bitcode; `IDxcOptimizer::RunOptimizer` takes the
//! `DXIL` part's program (24-byte program header, then the bitcode; a whole
//! container and bare bitcode work too) and gives back bare bitcode, which
//! [`rewrap`] puts back into the container (program header sizes, part
//! size, container size and hash).
//!
//! Every pass of [`PASSES`] is exact: none uses fast-math freedoms (no
//! reassociation or contraction of floats; NaN, ±0 and denormals as the
//! IEEE operations have them), none moves code into or out of loops
//! (`-licm`, `-loop-rotate`, `-loop-unroll`: the ray-query `Proceed` loops
//! DXC rotated ran 3.7 → 6.4 ms on Blackwell), none duplicates blocks
//! (`-jump-threading`). The wave operations the emitter declares are
//! `nounwind` calls, so CSE and dead-code passes neither merge nor move
//! them. `-gvn`, `-reassociate`, `-correlated-propagation` and `-bdce` were
//! measured too: under 0.1% more instructions removed for 15–70% more time.
//!
//! A result is kept only if `dxil.dll` validates it ([`optimise_with`]):
//! dead-code removal can take the last use of an operation whose feature
//! the shader flags declare ("Flags must match usage", 0.5% of programs),
//! and the input then stays as it was. Bitcode bytes are no measure of the
//! gain: `dxcompiler.dll` writes the same module about 12% smaller than our
//! writer, and `-instcombine` adds `nuw`/`nsw` flags and constants that make
//! it larger again with fewer instructions. Only a result that grew past
//! [`MAX_GROWTH`] is left out.
//!
//! With `LARP_DXC_OPT` unset or `0`, with no `dxcompiler.dll` or `dxil.dll`
//! to load, or under Wine (the programs go to vkd3d-proton's dxil-spirv,
//! whose structurizer takes the module as the lowering made it), nothing
//! changes.
//!
//! `dxcompiler.dll` is looked for in `LARP_DXC_DIR` (a developer override),
//! then beside the running executable; nowhere else at runtime. A copy under
//! a `Windows Kits` folder, or one whose file version is older than DXC 1.8,
//! is refused ([`refusal`]). `dxil.dll` is taken from strictly beside it (or
//! `LARP_DXIL`); tests alone also fall back to the newest Windows SDK's.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
    LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};

use super::validator::Validator;

/// The passes, in order (`IDxcOptimizer` option names).
pub const PASSES: &[&str] = &[
    "-simplifycfg",
    "-early-cse",
    "-sccp",
    "-instcombine",
    "-adce",
    "-simplifycfg",
    "-early-cse",
    "-dse",
    "-dce",
];

/// Programs whose bitcode is smaller than this are left alone: there is
/// next to nothing to remove, and the round trip costs a millisecond.
pub const MIN_BITCODE: usize = 1024;

/// A result whose bitcode is more than 1/`MAX_GROWTH` larger than ours is
/// left out: the passes only remove and fold, and the largest growth on
/// the corpus is far below this; past it something went wrong.
pub const MAX_GROWTH: usize = 4;

type Hresult = i32;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const CLSID_DXC_OPTIMIZER: Guid = Guid(
    0xae2c_d79f,
    0xcc22,
    0x453f,
    [0x9b, 0x6b, 0xb1, 0x24, 0xe7, 0xa5, 0x20, 0x4c],
);
const IID_IDXC_OPTIMIZER: Guid = Guid(
    0x2574_0e2e,
    0x9cba,
    0x401b,
    [0x91, 0x19, 0x4f, 0xb4, 0x2f, 0x39, 0xf2, 0x70],
);

type CreateInstance =
    unsafe extern "system" fn(*const Guid, *const Guid, *mut *mut c_void) -> Hresult;

/// COM object: a pointer to a table of method pointers.
type Object = *mut *const usize;

unsafe fn method<F: Copy>(obj: Object, slot: usize) -> F {
    // SAFETY: the caller names a slot of the object's interface.
    unsafe { std::mem::transmute_copy(&*(*obj).add(slot)) }
}

unsafe fn release(obj: Object) {
    if !obj.is_null() {
        // SAFETY: slot 2 of every COM interface is Release.
        unsafe { method::<unsafe extern "system" fn(Object) -> u32>(obj, 2)(obj) };
    }
}

/// The bytes of an `IDxcBlob` (GetBufferPointer 3, GetBufferSize 4).
unsafe fn blob_bytes<'a>(blob: Object) -> &'a [u8] {
    // SAFETY: `blob` is a live IDxcBlob.
    unsafe {
        let ptr: unsafe extern "system" fn(Object) -> *const u8 = method(blob, 3);
        let len: unsafe extern "system" fn(Object) -> usize = method(blob, 4);
        let (p, n) = (ptr(blob), len(blob));
        if p.is_null() || n == 0 { &[] } else { std::slice::from_raw_parts(p, n) }
    }
}

/// An `IDxcBlob` over our bytes, on the caller's stack: QueryInterface,
/// AddRef, Release, GetBufferPointer, GetBufferSize. The optimizer reads
/// it during the call and keeps no reference.
#[repr(C)]
struct Blob {
    vtable: *const BlobVtable,
    data: *const u8,
    len: usize,
}

const IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
const IDXC_BLOB: [u8; 16] = [
    0x08, 0xfb, 0xa5, 0x8b, 0x95, 0x51, 0xe2, 0x40, 0xac, 0x58, 0x0d, 0x98, 0x9c, 0x3a, 0x01, 0x02,
];

unsafe extern "system" fn blob_qi(this: *mut Blob, iid: *const [u8; 16], out: *mut *mut c_void) -> Hresult {
    // SAFETY: the caller passes valid pointers.
    unsafe {
        if *iid == IUNKNOWN || *iid == IDXC_BLOB {
            *out = this.cast();
            0
        } else {
            *out = std::ptr::null_mut();
            0x8000_4002_u32 as i32 // E_NOINTERFACE
        }
    }
}
unsafe extern "system" fn blob_ref(_: *mut Blob) -> u32 {
    1
}
unsafe extern "system" fn blob_ptr(this: *mut Blob) -> *const u8 {
    // SAFETY: `this` is our blob.
    unsafe { (*this).data }
}
unsafe extern "system" fn blob_len(this: *mut Blob) -> usize {
    // SAFETY: `this` is our blob.
    unsafe { (*this).len }
}

#[repr(C)]
struct BlobVtable {
    qi: unsafe extern "system" fn(*mut Blob, *const [u8; 16], *mut *mut c_void) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut Blob) -> u32,
    release: unsafe extern "system" fn(*mut Blob) -> u32,
    ptr: unsafe extern "system" fn(*mut Blob) -> *const u8,
    len: unsafe extern "system" fn(*mut Blob) -> usize,
}

static BLOB_VTABLE: BlobVtable = BlobVtable {
    qi: blob_qi,
    add_ref: blob_ref,
    release: blob_ref,
    ptr: blob_ptr,
    len: blob_len,
};

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.encode_wide().chain([0]).collect()
}

/// `dxcompiler.dll`, loaded once per process and never unloaded.
struct Dll {
    create: CreateInstance,
    path: PathBuf,
}

/// Where `dxcompiler.dll` is looked for, in order: `LARP_DXC_DIR`, then beside
/// `larp.exe` (`bin\dxcompiler.dll`). Never falls back to random system /
/// Windows 10 SDK copies at runtime (older Windows SDK `dxil.dll` builds crash
/// with `0xC0000005` on SM 6.6 validation); each is checked by [`refusal`].
fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::var_os("LARP_DXC_DIR") {
        out.push(PathBuf::from(dir).join("dxcompiler.dll"));
    }
    if let Some(dir) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        out.push(dir.join("dxcompiler.dll"));
    }
    out
}

/// The oldest `dxcompiler.dll` file version taken (DXC 1.8).
const MIN_DXC_VERSION: [u16; 4] = [1, 8, 0, 0];

/// Why the `dxcompiler.dll` at `path` (file version `version`, if it has one)
/// is not loaded: a copy under a `Windows Kits` folder (the SDK's builds crash
/// in `dxcompiler.dll` on our SM 6.6 programs), or one older than
/// [`MIN_DXC_VERSION`]. `None`: it may be loaded.
fn refusal(path: &Path, version: Option<[u16; 4]>) -> Option<String> {
    let text = path.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    if text.contains("\\windows kits\\") {
        return Some("a Windows Kits (SDK) copy".to_owned());
    }
    match version {
        Some(v) if v < MIN_DXC_VERSION => Some(format!(
            "version {}.{}.{}.{} is older than DXC {}.{}",
            v[0], v[1], v[2], v[3], MIN_DXC_VERSION[0], MIN_DXC_VERSION[1]
        )),
        _ => None,
    }
}

/// The file version of `path` from its version resource, if it has one.
fn file_version(path: &Path) -> Option<[u16; 4]> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let name = wide(path.as_os_str());
    // SAFETY: NUL-terminated names, a buffer of the size asked for, and a
    // fixed-info pointer into that buffer checked for its length.
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        if GetFileVersionInfoW(name.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut info: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let root = wide("\\".as_ref());
        if VerQueryValueW(block.as_ptr().cast(), root.as_ptr(), &mut info, &mut len) == 0
            || info.is_null()
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let fixed = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        Some([
            (fixed.dwFileVersionMS >> 16) as u16,
            fixed.dwFileVersionMS as u16,
            (fixed.dwFileVersionLS >> 16) as u16,
            fixed.dwFileVersionLS as u16,
        ])
    }
}

/// `file` in the newest Windows SDK's `bin\<version>\x64` that has it (tests only).
#[cfg(test)]
fn newest_kit(file: &str) -> Option<PathBuf> {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(&kits)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let version = e.file_name().to_str()?.split('.').map(str::parse).collect::<Result<Vec<u32>, _>>().ok()?;
            let path = e.path().join("x64").join(file);
            path.exists().then_some((version, path))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, p)| p)
}

/// `dxcompiler.dll` at `path`, unless it is missing or [`refusal`] refuses it.
fn load_dll(path: &Path) -> Option<Dll> {
    if !path.exists() {
        return None;
    }
    if let Some(why) = refusal(path, file_version(path)) {
        tracing::warn!(path = %path.display(), "dxcompiler.dll refused: {why}; DXIL not optimised by it");
        return None;
    }
    let dll = open_dll(path)?;
    tracing::info!(path = %dll.path.display(), version = ?file_version(&dll.path), "dxcompiler.dll loaded");
    Some(dll)
}

/// `dxcompiler.dll` at `path`, unchecked.
fn open_dll(path: &Path) -> Option<Dll> {
    // SAFETY: plain Win32 calls with NUL-terminated names.
    unsafe {
        let module = LoadLibraryExW(wide(path.as_os_str()).as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH);
        if module.is_null() {
            return None;
        }
        let create = GetProcAddress(module, c"DxcCreateInstance".as_ptr().cast())?;
        let mut name = vec![0u16; 1024];
        let n = GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) as usize;
        let path = PathBuf::from(String::from_utf16_lossy(&name[..n]));
        Some(Dll { create: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateInstance>(create), path })
    }
}

/// Whether the process runs under Wine (`ntdll` exports `wine_get_version`).
pub(crate) fn on_wine() -> bool {
    // SAFETY: plain Win32 calls with NUL-terminated names.
    unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll".as_ref()).as_ptr());
        !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
    }
}

fn dll() -> Option<&'static Dll> {
    static DLL: OnceLock<Option<Dll>> = OnceLock::new();
    DLL.get_or_init(|| {
        let found = candidates().iter().find_map(|p| load_dll(p));
        // Tests alone may take the newest Windows SDK's copy, for the probes.
        #[cfg(test)]
        let found = found.or_else(|| newest_kit("dxcompiler.dll").and_then(|p| open_dll(&p)));
        found
    })
    .as_ref()
}

/// The `dxil.dll` that validates results: strictly beside `dxcompiler.dll`
/// (or `LARP_DXIL` if explicitly set). Never falls back to an unrelated
/// Windows 10 SDK copy at runtime.
fn validator_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LARP_DXIL") {
        return Some(PathBuf::from(p));
    }
    let beside = dll()
        .and_then(|d| d.path.parent())
        .map(|dir| dir.join("dxil.dll"))
        .filter(|p| p.exists());
    #[cfg(test)]
    return beside.or_else(Validator::default_path);
    #[cfg(not(test))]
    beside
}

/// What the shader cache keys on of the DLLs in `LARP_DXC_DIR` (None when it is unset): the
/// size and modification time of its `dxcompiler.dll` and `dxil.dll`, or that one is not
/// there. Its value (the folder's name) is keyed on as a switch already; this is so a DLL
/// replaced in place in the same folder translates again instead of reusing what the
/// one before optimised. Read once per process, without loading either DLL.
pub fn dxc_dir_fingerprint() -> Option<[u8; 32]> {
    let dir = std::env::var_os("LARP_DXC_DIR")?;
    Some(dir_fingerprint(Path::new(&dir)))
}

fn dir_fingerprint(dir: &Path) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    for name in ["dxcompiler.dll", "dxil.dll"] {
        h.update(name.as_bytes());
        h.update(&[0]);
        match std::fs::metadata(dir.join(name)) {
            Ok(m) => {
                let modified = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                h.update(&[1]);
                h.update(&m.len().to_le_bytes());
                h.update(&modified.to_le_bytes());
            }
            Err(_) => {
                h.update(&[0]);
            }
        }
    }
    *h.finalize().as_bytes()
}

/// One thread's `IDxcOptimizer`: the DXC objects are not to be shared
/// between threads, and the translation runs on many.
pub struct Optimizer {
    object: Object,
}

impl Optimizer {
    /// A new optimizer from the process's `dxcompiler.dll`.
    pub fn new() -> Result<Self, String> {
        let dll = dll().ok_or("no dxcompiler.dll")?;
        let mut object = std::ptr::null_mut();
        // SAFETY: DxcCreateInstance with valid GUIDs and out pointer.
        let hr = unsafe { (dll.create)(&CLSID_DXC_OPTIMIZER, &IID_IDXC_OPTIMIZER, &mut object) };
        if hr < 0 || object.is_null() {
            return Err(format!("DxcCreateInstance(optimizer) failed: {hr:#x}"));
        }
        Ok(Optimizer { object: object.cast() })
    }

    /// The option names of the passes this `dxcompiler.dll` offers.
    pub fn available_passes(&self) -> Vec<String> {
        let mut out = Vec::new();
        // SAFETY: IDxcOptimizer GetAvailablePassCount (3) / GetAvailablePass
        // (4); IDxcOptimizerPass GetOptionName (3), a CoTaskMemAlloc string.
        unsafe {
            let free = co_task_mem_free();
            let mut count = 0u32;
            let get_count: unsafe extern "system" fn(Object, *mut u32) -> Hresult = method(self.object, 3);
            if get_count(self.object, &mut count) < 0 {
                return out;
            }
            let get_pass: unsafe extern "system" fn(Object, u32, *mut Object) -> Hresult = method(self.object, 4);
            for i in 0..count {
                let mut pass: Object = std::ptr::null_mut();
                if get_pass(self.object, i, &mut pass) < 0 || pass.is_null() {
                    continue;
                }
                let get_name: unsafe extern "system" fn(Object, *mut *mut u16) -> Hresult = method(pass, 3);
                let mut name = std::ptr::null_mut();
                if get_name(pass, &mut name) >= 0 && !name.is_null() {
                    let len = (0..).take_while(|&k| *name.add(k) != 0).count();
                    out.push(String::from_utf16_lossy(std::slice::from_raw_parts(name, len)));
                    if let Some(free) = free {
                        free(name.cast());
                    }
                }
                release(pass);
            }
        }
        out
    }

    /// `RunOptimizer` on `input` (a DXIL program: program header and
    /// bitcode, or bare bitcode) with `passes`: the bitcode it gives, or
    /// the error and the text it gave.
    pub fn run(&self, input: &[u8], passes: &[&str]) -> Result<Vec<u8>, String> {
        self.run_with_text(input, passes).map(|(bitcode, _)| bitcode)
    }

    /// [`Optimizer::run`], with the text the passes printed (`-print-module`).
    pub fn run_with_text(&self, input: &[u8], passes: &[&str]) -> Result<(Vec<u8>, String), String> {
        let args: Vec<Vec<u16>> = passes.iter().map(|p| wide(p.as_ref())).collect();
        let ptrs: Vec<*const u16> = args.iter().map(|a| a.as_ptr()).collect();
        let mut blob = Blob { vtable: &BLOB_VTABLE, data: input.as_ptr(), len: input.len() };
        // SAFETY: IDxcOptimizer::RunOptimizer (slot 5) with our blob and
        // NUL-terminated options that outlive the call; the blobs it gives
        // are released here.
        unsafe {
            let run: unsafe extern "system" fn(Object, *mut Blob, *const *const u16, u32, *mut Object, *mut Object) -> Hresult =
                method(self.object, 5);
            let (mut module, mut text): (Object, Object) = (std::ptr::null_mut(), std::ptr::null_mut());
            let hr = run(self.object, &mut blob, ptrs.as_ptr(), ptrs.len() as u32, &mut module, &mut text);
            let text_of = || String::from_utf8_lossy(blob_bytes(text)).trim_end_matches('\0').to_owned();
            let out = if hr < 0 || module.is_null() {
                Err(format!("RunOptimizer: {hr:#x} {}", text_of().trim()))
            } else {
                let bytes = blob_bytes(module);
                if bytes.is_empty() {
                    Err(format!("RunOptimizer: no module {}", text_of().trim()))
                } else {
                    Ok((bytes.to_vec(), text_of()))
                }
            };
            release(module);
            release(text);
            out
        }
    }
}

// SAFETY: the object is only ever used by the thread that holds the
// `Optimizer` (`&self` calls from one thread at a time); moving it to
// another thread is what DXC's own per-thread use does.
unsafe impl Send for Optimizer {}

impl Drop for Optimizer {
    fn drop(&mut self) {
        // SAFETY: we own one reference.
        unsafe { release(self.object) };
    }
}

type CoTaskMemFree = unsafe extern "system" fn(*mut c_void);

/// `ole32!CoTaskMemFree`, for the strings the optimizer passes give.
fn co_task_mem_free() -> Option<CoTaskMemFree> {
    // SAFETY: plain Win32 calls with NUL-terminated names.
    unsafe {
        let ole = LoadLibraryExW(wide("ole32.dll".as_ref()).as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        if ole.is_null() {
            return None;
        }
        GetProcAddress(ole, c"CoTaskMemFree".as_ptr().cast())
            .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, CoTaskMemFree>(f))
    }
}

/// The `DXIL` part of `container`: its offset in the container (part
/// header first) and data.
fn dxil_part(container: &[u8]) -> Option<(usize, &[u8])> {
    let c = crate::dxbc::Container::parse(container).ok()?;
    let p = c.part(crate::dxbc::FourCC::DXIL)?;
    Some((p.offset, p.data))
}

/// The bitcode of a `DXIL` part's program (after its program header).
pub fn program_bitcode(program: &[u8]) -> Option<&[u8]> {
    let u32_at = |at: usize| Some(u32::from_le_bytes(program.get(at..at + 4)?.try_into().ok()?));
    if program.get(8..12)? != b"DXIL" {
        return None;
    }
    let start = 8 + u32_at(16)? as usize;
    program.get(start..start + u32_at(20)? as usize)
}

/// `container` with `bitcode` in place of its `DXIL` part's: program
/// header sizes, part size, container size and hash all follow; every other
/// part is kept as it was, in order.
pub fn rewrap(container: &[u8], bitcode: &[u8]) -> Option<Vec<u8>> {
    let c = crate::dxbc::Container::parse(container).ok()?;
    let old = c.part(crate::dxbc::FourCC::DXIL)?.data;
    program_bitcode(old)?;
    let offset = u32::from_le_bytes(old[16..20].try_into().ok()?) as usize;
    let mut program = old[..8 + offset].to_vec();
    program.extend(bitcode);
    program.resize(program.len().next_multiple_of(4), 0);
    let dwords = (program.len() / 4) as u32;
    program[4..8].copy_from_slice(&dwords.to_le_bytes());
    program[20..24].copy_from_slice(&(bitcode.len() as u32).to_le_bytes());
    let parts: Vec<(&[u8; 4], &[u8])> = c
        .parts
        .iter()
        .map(|p| (&p.fourcc.0, if p.fourcc == crate::dxbc::FourCC::DXIL { &program[..] } else { p.data }))
        .collect();
    Some(super::container::build(&parts))
}

/// `LARP_DXC_OPT`: off by default on every host (the native Rust D2 DXIL
/// optimizer runs instead; external `dxcompiler.dll` builds crashed the
/// process, and on AMD LLVM's `-early-cse` undid `#1723` `heap_index_kinds`
/// guards). `1` opts in when `dxcompiler.dll` and `dxil.dll` are available.
pub fn enabled() -> bool {
    static EXPLICIT: OnceLock<Option<bool>> = OnceLock::new();
    enabled_for(*EXPLICIT.get_or_init(|| parse_explicit(std::env::var("LARP_DXC_OPT").ok().as_deref())))
}

/// [`enabled`] for an explicit `LARP_DXC_OPT` value (`None`: unset).
fn enabled_for(explicit: Option<bool>) -> bool {
    explicit.unwrap_or(false)
}

fn parse_explicit(value: Option<&str>) -> Option<bool> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| !["0", "off", "false", "no"].iter().any(|n| v.eq_ignore_ascii_case(n)))
}

#[cfg(test)]
fn parse_switch(value: Option<&str>) -> bool {
    parse_explicit(value).unwrap_or(true)
}

/// What became of one program ([`optimise_with`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Optimised and validated: the new container.
    Kept(Vec<u8>),
    /// Left as it was: too small to gain, or the result grew past
    /// [`MAX_GROWTH`].
    Unchanged,
    /// Left as it was: the optimizer or the validator refused it.
    Refused(String),
}

/// `container` through `passes`, the result checked by `validator`.
pub fn optimise_with(
    optimizer: &Optimizer,
    validator: &mut Validator,
    container: &[u8],
    passes: &[&str],
) -> Outcome {
    let Some((_, program)) = dxil_part(container) else {
        return Outcome::Refused("no DXIL part".into());
    };
    let Some(bitcode) = program_bitcode(program) else {
        return Outcome::Refused("no DXIL program header".into());
    };
    if bitcode.len() < MIN_BITCODE {
        return Outcome::Unchanged;
    }
    let out = match optimizer.run(program, passes) {
        Ok(out) => out,
        Err(e) => return Outcome::Refused(e),
    };
    if out.len() > bitcode.len() + bitcode.len() / MAX_GROWTH {
        return Outcome::Unchanged;
    }
    let Some(mut new) = rewrap(container, &out) else {
        return Outcome::Refused("could not rewrap the bitcode".into());
    };
    // The validator signs in place (`validator::Validator::validate`): a
    // copy, so that the container keeps the hash `container::build` gave.
    let mut copy = new.clone();
    match validator.validate(&mut copy) {
        Ok(()) => {
            new.shrink_to_fit();
            Outcome::Kept(new)
        }
        Err(e) => Outcome::Refused(format!("dxil.dll: {e}")),
    }
}

/// Counts for [`stats`]: programs optimised, left unchanged, refused.
static KEPT: AtomicU64 = AtomicU64::new(0);
static UNCHANGED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

/// Programs [`optimise`] optimised, left unchanged and refused so far.
pub fn stats() -> [u64; 3] {
    [KEPT.load(Ordering::Relaxed), UNCHANGED.load(Ordering::Relaxed), REFUSED.load(Ordering::Relaxed)]
}

/// Whether [`optimise`] runs in this process, and why not if it does not.
pub fn status() -> Result<&'static Path, &'static str> {
    if !enabled() {
        return Err("LARP_DXC_OPT unset or 0 (opt-in)");
    }
    if on_wine() {
        return Err("under Wine");
    }
    match dll() {
        Some(d) => Ok(&d.path),
        None => Err("no dxcompiler.dll"),
    }
}

thread_local! {
    /// This thread's optimizer and validator, made on first use; `None`
    /// once either failed to load. Never released: a release from a
    /// thread-local destructor at process exit could run after the DLLs
    /// detached.
    static TOOLS: RefCell<Option<Option<ManuallyDrop<(Optimizer, Validator)>>>> = const { RefCell::new(None) };
}

/// `container` optimised ([`PASSES`]) and validated if [`status`] allows,
/// else as it was.
pub(crate) fn optimise(container: Vec<u8>) -> Vec<u8> {
    static ANNOUNCED: OnceLock<()> = OnceLock::new();
    let status = status();
    ANNOUNCED.get_or_init(|| match &status {
        Ok(path) => tracing::info!(path = %path.display(), passes = PASSES.len(), "DXIL optimised by dxcompiler.dll"),
        Err(why) => tracing::info!("DXIL not optimised by dxcompiler.dll ({why})"),
    });
    if status.is_err() {
        return container;
    }
    let _zone = larp_tracy::zone!("shader: dxc optimise");
    TOOLS.with_borrow_mut(|tools| {
        let tools = tools.get_or_insert_with(|| {
            let optimizer = Optimizer::new().ok()?;
            let vpath = validator_path()?;
            let validator = Validator::load(Some(&vpath)).ok()?;
            Some(ManuallyDrop::new((optimizer, validator)))
        });
        let Some(tools) = tools else { return container };
        let (optimizer, validator) = &mut **tools;
        match optimise_with(optimizer, validator, &container, PASSES) {
            Outcome::Kept(new) => {
                KEPT.fetch_add(1, Ordering::Relaxed);
                new
            }
            Outcome::Unchanged => {
                UNCHANGED.fetch_add(1, Ordering::Relaxed);
                container
            }
            Outcome::Refused(_) => {
                REFUSED.fetch_add(1, Ordering::Relaxed);
                container
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dxc_dir_fingerprint_follows_dlls_replaced_in_place() {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-dxc-fp-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let empty = dir_fingerprint(&dir);
        std::fs::write(dir.join("dxcompiler.dll"), b"one").unwrap();
        let one = dir_fingerprint(&dir);
        assert_ne!(empty, one, "a DLL appearing changes the fingerprint");
        assert_eq!(one, dir_fingerprint(&dir), "stable while nothing changes");
        // Same size, another modification time.
        let file = std::fs::OpenOptions::new().write(true).open(dir.join("dxcompiler.dll")).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000)).unwrap();
        drop(file);
        let touched = dir_fingerprint(&dir);
        assert_ne!(one, touched, "an in-place update with the same size changes it");
        std::fs::write(dir.join("dxil.dll"), b"validator").unwrap();
        assert_ne!(touched, dir_fingerprint(&dir), "the validator beside it counts too");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn external_optimizer_is_off_unless_opted_in() {
        // Literals, so flipping the default back fails here.
        assert!(!enabled_for(parse_explicit(None)));
        assert!(!enabled_for(parse_explicit(Some(""))));
        assert!(!enabled_for(parse_explicit(Some(" "))));
        assert!(!enabled_for(parse_explicit(Some("0"))));
        assert!(enabled_for(parse_explicit(Some("1"))));
        assert!(enabled_for(parse_explicit(Some("on"))));
    }

    #[test]
    fn windows_kits_and_pre_1_8_dlls_are_refused() {
        let kit = r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.22621.0\x64\dxcompiler.dll";
        assert!(refusal(Path::new(kit), None).is_some());
        assert!(refusal(Path::new(kit), Some([1, 8, 2407, 10])).is_some(), "the folder alone refuses it");
        assert!(refusal(Path::new(&kit.to_ascii_uppercase()), None).is_some(), "case-insensitive");
        assert!(refusal(Path::new(&kit.replace('\\', "/")), None).is_some(), "forward slashes");

        let beside = Path::new(r"D:\Games\larp\bin\dxcompiler.dll");
        assert!(refusal(beside, Some([1, 7, 2308, 12])).is_some());
        assert!(refusal(beside, Some([1, 6, 0, 0])).is_some());
        assert!(refusal(beside, Some([0, 0, 0, 0])).is_some());
        assert!(refusal(beside, Some([1, 8, 0, 0])).is_none());
        assert!(refusal(beside, Some([1, 8, 2407, 10])).is_none());
        assert!(refusal(beside, Some([1, 9, 0, 0])).is_none());
        assert!(refusal(beside, None).is_none(), "no version resource: the path alone decides");
        // A folder merely named like the SDK's, not a `Windows Kits` folder.
        assert!(refusal(Path::new(r"D:\WindowsKitsBackup\dxcompiler.dll"), None).is_none());
    }

    #[test]
    fn switch_parses() {
        assert!(parse_switch(None));
        assert!(parse_switch(Some("")));
        assert!(parse_switch(Some("1")));
        assert!(parse_switch(Some("on")));
        for off in ["0", "off", "OFF", "false", "no", " 0 "] {
            assert!(!parse_switch(Some(off)), "{off}");
        }
    }

    /// A small compute program of ours, as `translate` would emit it.
    fn sample_container() -> Vec<u8> {
        let mut s = super::super::shader::Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        s.m.terminate(b, super::super::bitcode::Term::Ret);
        s.finish()
    }

    #[test]
    fn rewrap_with_the_same_bitcode_is_identity() {
        let c = sample_container();
        let (_, program) = dxil_part(&c).unwrap();
        let bitcode = program_bitcode(program).unwrap().to_vec();
        assert_eq!(rewrap(&c, &bitcode).unwrap(), c);
    }

    /// What `RunOptimizer` takes (a whole container, a program with its
    /// header, bare bitcode) and gives (bare bitcode), and which passes
    /// this `dxcompiler.dll` has.
    #[test]
    fn probe_inputs_and_passes() {
        let Ok(opt) = Optimizer::new() else {
            eprintln!("no dxcompiler.dll: skipped");
            return;
        };
        eprintln!("dxcompiler: {}", dll().unwrap().path.display());
        let passes = opt.available_passes();
        eprintln!("{} passes: {}", passes.len(), passes.join(" "));
        for p in PASSES {
            assert!(passes.iter().any(|a| a == &p[1..]), "{p} missing from {passes:?}");
        }
        let c = sample_container();
        let (_, program) = dxil_part(&c).unwrap();
        let bitcode = program_bitcode(program).unwrap();
        for (what, input) in [("container", &c[..]), ("program", program), ("bitcode", bitcode)] {
            let out = opt.run(input, &["-dce"]).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(&out[..4], b"BC\xc0\xde", "{what}: bare bitcode");
        }
        let (_, text) = opt.run_with_text(program, &["-dce", "-print-module"]).unwrap();
        assert!(text.contains("define void @main()"), "{text}");
        let out = opt.run(program, PASSES).expect("the program header form");
        let new = rewrap(&c, &out).unwrap();
        let mut v = Validator::load(validator_path().as_deref()).expect("dxil.dll");
        v.validate(&mut new.clone()).expect("valid");
    }

    /// Instructions in `-print-module` text, by kind.
    #[derive(Debug, Default, Clone, Copy)]
    struct Counts {
        insts: usize,
        calls: usize,
        phis: usize,
        loads: usize,
        stores: usize,
        selects: usize,
        allocas: usize,
        proceeds: usize,
        blocks: usize,
    }

    fn counts(text: &str) -> Counts {
        let mut c = Counts::default();
        let mut body = false;
        for line in text.lines() {
            if line.starts_with("define ") {
                body = true;
                c.blocks += 1;
                continue;
            }
            if line.starts_with('}') {
                body = false;
                continue;
            }
            if body && line.starts_with("; <label>") {
                c.blocks += 1;
                continue;
            }
            if !body || line.trim().is_empty() || line.trim_start().starts_with(';') {
                continue;
            }
            if !line.starts_with(' ') {
                c.blocks += 1;
                continue;
            }
            c.insts += 1;
            let has = |s: &str| line.contains(s);
            c.calls += usize::from(has(" call "));
            c.phis += usize::from(has(" = phi "));
            c.loads += usize::from(has(" = load "));
            c.stores += usize::from(line.trim_start().starts_with("store "));
            c.selects += usize::from(has(" = select "));
            c.allocas += usize::from(has(" = alloca "));
            c.proceeds += usize::from(has("@dx.op.rayQuery_Proceed"));
        }
        c
    }

    const CORPUS: &str = r"C:\Users\finn\Downloads\activity-bench-kit(1)\activity-bench-kit\work\cache\funk15dev\pipelines\created-shaders.bin";

    /// The open-world hot spots of the RTX 5070 Ti trace, by container hash.
    const HOT: [&str; 15] = [
        "adc5c689b0552cc2", "64ea0f3428db6a24", "df4b2c7798c14c90", "d9fcb8a4425fc59b", "89a622617919c92a",
        "6539386abadf88c7", "776d835da5ffa646", "a6a6702e5c2a8ba9", "43fc2af1f70920f1", "34fb51b8a0312e82",
        "940c2635dc1312f4", "922e1d0ee1e19a85", "2dc364df5d3278b8", "df11dcd012cd7382", "f0c91b4d2578f5bf",
    ];

    /// The containers of a pipeline catalog's shader file (`VICPSHD1`, then
    /// each container behind its `u32` length).
    fn records(bytes: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        let Some(mut rest) = bytes.strip_prefix(b"VICPSHD1") else { return out };
        while let Some((len, tail)) = rest.split_first_chunk::<4>() {
            let len = u32::from_le_bytes(*len) as usize;
            let Some((c, tail)) = tail.split_at_checked(len) else { break };
            out.push(c);
            rest = tail;
        }
        out
    }

    struct Row {
        hash: String,
        stage: String,
        ours: usize,
        round_trip: usize,
        optimised: usize,
        before: Counts,
        after: Counts,
        ms: f64,
        translate_ms: f64,
        round_trip_ms: f64,
        validate_ms: f64,
        /// Pipeline creation on the host GPU, as emitted and optimised: ms
        /// or the driver's error.
        pso: Option<(Result<f64, String>, Result<f64, String>)>,
        /// The translation as emitted validates.
        original_valid: Result<(), String>,
        valid: Result<(), String>,
    }

    /// A pipeline of `s` (with a stub for the other stage) on the host GPU:
    /// the time `Create*PipelineState` took.
    fn pipeline_ms(host: &super::super::host::Host, s: &super::super::HostShader) -> Result<f64, String> {
        use super::super::host::{stub_ps, stub_vs};
        use crate::HwStage;
        let (vs, ps) = match s.stage {
            HwStage::Ps => (Some(stub_vs(s)?), None),
            HwStage::Cs => (None, None),
            _ => (None, Some(stub_ps())),
        };
        let t = std::time::Instant::now();
        match s.stage {
            HwStage::Cs => host.compute_pipeline(s).map(drop),
            HwStage::Ps => host.pipeline(vs.as_ref().unwrap(), s).map(drop),
            HwStage::Ms => host.mesh_pipeline(s, ps.as_ref().unwrap()).map(drop),
            _ => host.pipeline(s, ps.as_ref().unwrap()).map(drop),
        }?;
        Ok(t.elapsed().as_secs_f64() * 1e3)
    }

    fn stats(mut v: Vec<f64>) -> String {
        if v.is_empty() {
            return "-".into();
        }
        v.sort_by(f64::total_cmp);
        let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        format!(
            "avg {:.2} median {:.2} p95 {:.2} max {:.2}",
            v.iter().sum::<f64>() / v.len() as f64,
            at(0.5),
            at(0.95),
            at(1.0)
        )
    }

    /// The translations of real shaders (`created-shaders.bin`: `CORPUS`,
    /// or the file `LARP_DXC_OPT_CORPUS` names) through a pass list
    /// (`PASSES`, or `LARP_DXC_OPT_TRY`, space-separated), each result
    /// validated by `dxil.dll`: pass rate, instructions and bytes before
    /// and after, time per program, the hot spots one by one. Samples
    /// `LARP_DXC_OPT_SAMPLE` containers (500) besides the hot spots.
    #[test]
    #[ignore = "reads a local shader corpus; run by hand"]
    fn corpus_report() {
        use std::sync::Mutex;
        use std::sync::atomic::AtomicUsize;
        use std::time::Instant;

        let path = std::env::var("LARP_DXC_OPT_CORPUS").unwrap_or_else(|_| CORPUS.into());
        let Ok(bytes) = std::fs::read(&path) else {
            eprintln!("no corpus at {path}: skipped");
            return;
        };
        let tried = std::env::var("LARP_DXC_OPT_TRY").ok();
        let passes: Vec<&str> = tried.as_deref().map_or_else(|| PASSES.to_vec(), |t| t.split_whitespace().collect());
        let sample: usize = std::env::var("LARP_DXC_OPT_SAMPLE").ok().and_then(|s| s.parse().ok()).unwrap_or(500);
        super::super::set_host_nvidia(true);
        super::super::set_host_max_wave(32);

        let all = records(&bytes);
        let mut seen = std::collections::HashSet::new();
        let unique: Vec<(String, &[u8])> = all
            .iter()
            .map(|c| (blake3::hash(c).to_hex()[..16].to_owned(), *c))
            .filter(|(h, _)| seen.insert(h.clone()))
            .collect();
        let stride = (unique.len() / sample.max(1)).max(1);
        let chosen: Vec<(String, &[u8])> = unique
            .iter()
            .enumerate()
            .filter(|(i, (h, _))| HOT.contains(&h.as_str()) || i % stride == 0)
            .map(|(_, x)| x.clone())
            .collect();
        eprintln!(
            "corpus {path}: {} records, {} unique, {} chosen (stride {stride}); passes: {}",
            all.len(),
            unique.len(),
            chosen.len(),
            passes.join(" ")
        );

        let next = AtomicUsize::new(0);
        let rows = Mutex::new(Vec::new());
        let untranslated = AtomicUsize::new(0);
        let wall = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..12 {
                scope.spawn(|| {
                    super::super::set_host_nvidia(true);
                    let opt = Optimizer::new().expect("dxcompiler.dll");
                    let mut val = Validator::load(validator_path().as_deref()).expect("dxil.dll");
                    let host = std::env::var("LARP_DXC_OPT_PSO")
                        .is_ok_and(|v| v == "1")
                        .then(|| super::super::host::Host::new().expect("a D3D12 device"));
                    let mut with_print = passes.clone();
                    with_print.push("-print-module");
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((hash, c)) = chosen.get(i) else { break };
                        let t = Instant::now();
                        let translated = super::super::translate(c);
                        let translate_ms = t.elapsed().as_secs_f64() * 1e3;
                        let Ok(shader) = translated else {
                            untranslated.fetch_add(1, Ordering::Relaxed);
                            continue;
                        };
                        let container = shader.dxil.clone();
                        let (_, program) = dxil_part(&container).unwrap();
                        let ours = program_bitcode(program).unwrap().len();
                        let original_valid = val.validate(&mut container.clone());
                        let t = Instant::now();
                        let rt0 = opt.run(program, &[]).expect("round trip");
                        let round_trip_ms = t.elapsed().as_secs_f64() * 1e3;
                        let (rt, before) = opt.run_with_text(program, &["-print-module"]).expect("round trip");
                        assert_eq!(rt0, rt);
                        let t = Instant::now();
                        let result = opt.run(program, &passes);
                        let ms = t.elapsed().as_secs_f64() * 1e3;
                        let mut new_container = None;
                        let (optimised, after, valid, validate_ms) = match result {
                            Err(e) => (0, Counts::default(), Err(e), 0.0),
                            Ok(out) => {
                                new_container = rewrap(&container, &out);
                                let (again, text) = opt.run_with_text(program, &with_print).expect("second run");
                                assert_eq!(again, out, "{hash}: the optimizer is deterministic");
                                if std::env::var("LARP_DXC_OPT_DUMP").is_ok_and(|d| d == *hash) {
                                    std::fs::write(format!("{hash}.before.ll"), &before).unwrap();
                                    std::fs::write(format!("{hash}.after.ll"), &text).unwrap();
                                }
                                let mut new = rewrap(&container, &out).unwrap();
                                let t = Instant::now();
                                let valid = val.validate(&mut new);
                                (out.len(), counts(&text), valid, t.elapsed().as_secs_f64() * 1e3)
                            }
                        };
                        // Pipelines on this machine's GPU, as emitted and optimised
                        // (`LARP_DXC_OPT_PSO=1`): the driver's compile time.
                        let mut pso = None;
                        if let (Some(host), Some(new), true) = (&host, &new_container, valid.is_ok()) {
                            let optimised_shader = super::super::HostShader { dxil: new.clone(), ..shader.clone() };
                            let original = super::super::HostShader { dxil: container.clone(), ..shader.clone() };
                            let a = pipeline_ms(host, &original);
                            let b = pipeline_ms(host, &optimised_shader);
                            pso = Some((a, b));
                        }
                        rows.lock().unwrap().push(Row {
                            pso,
                            hash: hash.clone(),
                            stage: format!("{:?}", shader.stage),
                            ours,
                            round_trip: rt.len(),
                            optimised,
                            before: counts(&before),
                            after,
                            ms,
                            translate_ms,
                            round_trip_ms,
                            validate_ms,
                            original_valid,
                            valid,
                        });
                    }
                });
            }
        });
        let wall = wall.elapsed().as_secs_f64();
        let mut rows = rows.into_inner().unwrap();
        rows.sort_by(|a, b| a.hash.cmp(&b.hash));

        let base: Vec<&Row> = rows.iter().filter(|r| r.original_valid.is_ok()).collect();
        let passed: Vec<&Row> = base.iter().copied().filter(|r| r.valid.is_ok()).collect();
        eprintln!(
            "translated {} ({} did not translate); {} validate as emitted; optimised and valid: {}/{} ({:.2}%); wall {wall:.1} s",
            rows.len(),
            untranslated.load(Ordering::Relaxed),
            base.len(),
            passed.len(),
            base.len(),
            100.0 * passed.len() as f64 / base.len().max(1) as f64
        );
        let mut reasons: std::collections::BTreeMap<String, (usize, String)> = Default::default();
        for r in &base {
            if let Err(e) = &r.valid {
                let key: String = e.lines().find(|l| l.contains("error")).unwrap_or(e).chars().take(200).collect();
                reasons.entry(key).or_insert((0, r.hash.clone())).0 += 1;
            }
        }
        for (reason, (n, example)) in &reasons {
            eprintln!("  refused {n:4} (e.g. {example}): {reason}");
        }
        for r in rows.iter().filter(|r| r.original_valid.is_err()).take(3) {
            eprintln!("  invalid as emitted {}: {:.200}", r.hash, r.original_valid.as_ref().unwrap_err());
        }
        let col = |f: &dyn Fn(&Row) -> f64| stats(passed.iter().map(|r| f(r)).collect());
        eprintln!("bitcode bytes, ours:          {}", col(&|r| r.ours as f64));
        eprintln!("bitcode bytes, DXC no passes: {}", col(&|r| r.round_trip as f64));
        eprintln!("bitcode bytes, optimised:     {}", col(&|r| r.optimised as f64));
        eprintln!("instructions before:          {}", col(&|r| r.before.insts as f64));
        eprintln!("instructions after:           {}", col(&|r| r.after.insts as f64));
        eprintln!("instructions removed %:       {}", col(&|r| 100.0 * (1.0 - r.after.insts as f64 / r.before.insts.max(1) as f64)));
        eprintln!("optimise ms:                  {}", col(&|r| r.ms));
        eprintln!("validate ms:                  {}", col(&|r| r.validate_ms));
        eprintln!("translate ms (ours):          {}", col(&|r| r.translate_ms));
        eprintln!("DXC round trip ms (no pass):  {}", col(&|r| r.round_trip_ms));
        let sum = |f: &dyn Fn(&Row) -> usize| passed.iter().map(|r| f(r)).sum::<usize>();
        eprintln!(
            "totals before -> after: insts {} -> {}, calls {} -> {}, phis {} -> {}, loads {} -> {}, stores {} -> {}, selects {} -> {}, allocas {} -> {}, blocks {} -> {}, Proceed {} -> {}",
            sum(&|r| r.before.insts), sum(&|r| r.after.insts),
            sum(&|r| r.before.calls), sum(&|r| r.after.calls),
            sum(&|r| r.before.phis), sum(&|r| r.after.phis),
            sum(&|r| r.before.loads), sum(&|r| r.after.loads),
            sum(&|r| r.before.stores), sum(&|r| r.after.stores),
            sum(&|r| r.before.selects), sum(&|r| r.after.selects),
            sum(&|r| r.before.allocas), sum(&|r| r.after.allocas),
            sum(&|r| r.before.blocks), sum(&|r| r.after.blocks),
            sum(&|r| r.before.proceeds), sum(&|r| r.after.proceeds),
        );
        let more_proceeds = passed.iter().filter(|r| r.after.proceeds > r.before.proceeds).count();
        eprintln!("programs with more rayQuery_Proceed calls after: {more_proceeds}");
        let grown = passed.iter().filter(|r| r.after.insts > r.before.insts).count();
        let larger = passed.iter().filter(|r| r.optimised >= r.ours).count();
        eprintln!("programs with more instructions after: {grown}; with bitcode no smaller than ours: {larger}");
        let psos: Vec<_> = passed.iter().filter_map(|r| r.pso.as_ref().map(|p| (r, p))).collect();
        if !psos.is_empty() {
            let ok = |f: &dyn Fn(&(Result<f64, String>, Result<f64, String>)) -> &Result<f64, String>| {
                psos.iter().filter(|(_, p)| f(p).is_ok()).count()
            };
            eprintln!(
                "driver pipelines: {} pairs; created as emitted {}, optimised {}",
                psos.len(),
                ok(&|p| &p.0),
                ok(&|p| &p.1)
            );
            for (r, p) in psos.iter().filter(|(_, p)| p.0.is_ok() != p.1.is_ok()).take(5) {
                eprintln!("  driver disagrees on {}: {:?}", r.hash, p);
            }
            let both: Vec<(f64, f64)> = psos
                .iter()
                .filter_map(|(_, p)| Some((*p.0.as_ref().ok()?, *p.1.as_ref().ok()?)))
                .collect();
            eprintln!("driver compile ms as emitted: {}", stats(both.iter().map(|b| b.0).collect()));
            eprintln!("driver compile ms optimised:  {}", stats(both.iter().map(|b| b.1).collect()));
            eprintln!(
                "driver compile total: {:.0} -> {:.0} ms",
                both.iter().map(|b| b.0).sum::<f64>(),
                both.iter().map(|b| b.1).sum::<f64>()
            );
        }
        let mut by_stage: std::collections::BTreeMap<&str, (usize, usize, usize)> = Default::default();
        for r in &passed {
            let e = by_stage.entry(&r.stage).or_default();
            *e = (e.0 + 1, e.1 + r.before.insts, e.2 + r.after.insts);
        }
        for (stage, (n, b, a)) in by_stage {
            eprintln!("  {stage}: {n} programs, insts {b} -> {a} ({:.1}% fewer)", 100.0 * (1.0 - a as f64 / b.max(1) as f64));
        }
        eprintln!("hot spots (hash stage: bitcode ours -> DXC round trip -> optimised; insts; phis; ms; valid):");
        for h in HOT {
            match rows.iter().find(|r| r.hash == h) {
                Some(r) => eprintln!(
                    "  {} {:3}: {:7} -> {:7} -> {:7} B; {:5} -> {:5} insts ({:+.1}%); phis {} -> {}; {:.1} ms; {}",
                    r.hash, r.stage, r.ours, r.round_trip, r.optimised, r.before.insts, r.after.insts,
                    -100.0 * (1.0 - r.after.insts as f64 / r.before.insts.max(1) as f64),
                    r.before.phis, r.after.phis, r.ms,
                    match (&r.original_valid, &r.valid) {
                        (Err(_), _) => "invalid as emitted".to_owned(),
                        (_, Ok(())) => "valid".to_owned(),
                        (_, Err(e)) => format!("REFUSED {e:.120}"),
                    }
                ),
                None => eprintln!("  {h}: not in the corpus or did not translate"),
            }
        }
    }
}
