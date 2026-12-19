fn main() {
    // Load static imports strictly from System32 so game mod proxy DLLs
    // (winmm.dll, dxgi.dll, d3d12.dll, version.dll) sitting beside the launcher
    // never load into or crash funk-launcher.exe. Child larp.exe keeps normal search.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        println!("cargo:rustc-link-arg-bin=funk-launcher=/DEPENDENTLOADFLAG:0x800");
    }
    tauri_build::build()
}
