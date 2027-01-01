fn main() {
    println!("cargo:rerun-if-changed=src/guard.c");
    // Windows structured exceptions; on Linux the mod host guards the calls.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        cc::Build::new().file("src/guard.c").compile("vwe_guard");
    }
}
