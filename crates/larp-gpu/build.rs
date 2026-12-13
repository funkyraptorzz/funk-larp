//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`. Only a Windows target has D3D12.
//!
//! Also computes the pipeline warm manifest's source-closure fingerprint
//! (`src/pipeline/manifest.rs`): a deterministic digest of the `larp-gpu` and
//! `larp-shader` source files, the `rustc` version and `Cargo.lock`, plus the
//! build's configuration (`LARP_BUILD_CONFIG`). The warm manifest's identity
//! used to hash the whole executable, so a change in the launcher, the audio,
//! the input code or the HLE layer threw away `warm-manifest-v1.bin` and made
//! every queued pipeline be described again; hashing only these two crates'
//! sources keeps it across such an upgrade. A change to a pipeline or
//! translator source still changes it, and `tests/pipeline_sources.rs` fails
//! closed if a module under `src/pipeline/` stops being covered here.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=d3d12ma");
    // The directory line covers files added or removed; these name the files
    // compiled below and the header both of them include, so an edit of one
    // reruns the build even where a directory timestamp would not.
    println!("cargo:rerun-if-changed=d3d12ma/D3D12MemAlloc.cpp");
    println!("cargo:rerun-if-changed=d3d12ma/D3D12MemAlloc.h");
    println!("cargo:rerun-if-changed=d3d12ma/shim.cpp");

    let rustc_version = rustc_version();
    println!("cargo:rustc-env=LARP_RUSTC_VERSION={rustc_version}");
    let build_config = build_config();
    println!("cargo:rustc-env=LARP_BUILD_CONFIG={build_config}");
    let (sources, files) = source_fingerprint(&rustc_version);
    println!("cargo:rustc-env=LARP_PIPELINE_SOURCES={sources}");
    // Comma-separated (the paths are crate-root-relative and hold no commas);
    // a newline would split the `cargo:rustc-env` directive.
    println!("cargo:rustc-env=LARP_PIPELINE_SOURCE_FILES={}", files.join(","));

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false)
        .compile("larp_d3d12ma");
}

/// The compiler this build runs with, as `rustc --version --verbose` gives it:
/// the toolchain is an input of the pipeline sources' fingerprint (a different
/// compiler can lay pipelines out otherwise).
fn rustc_version() -> String {
    println!("cargo:rerun-if-env-changed=RUSTC");
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    std::process::Command::new(rustc)
        .args(["--version", "--verbose"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// The build's configuration beyond the sources and `rustc`, for the pipeline
/// warm manifest's identity (`src/pipeline/manifest.rs`): the active features,
/// the target and its features, the profile, the opt-level and the flags given
/// to `rustc`. One line, the same for the same configuration. The flags go in
/// as a digest: they can hold local paths (`--remap-path-prefix`), which are
/// not to be written into the binary.
fn build_config() -> String {
    const VARS: [&str; 5] = [
        "TARGET",
        "PROFILE",
        "OPT_LEVEL",
        "CARGO_CFG_TARGET_FEATURE",
        "CARGO_ENCODED_RUSTFLAGS",
    ];
    for var in VARS {
        println!("cargo:rerun-if-env-changed={var}");
    }
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let mut features: Vec<String> = std::env::vars()
        .filter_map(|(k, _)| {
            k.strip_prefix("CARGO_FEATURE_")
                .map(str::to_ascii_lowercase)
        })
        .collect();
    features.sort();
    let mut target_features: Vec<String> = var("CARGO_CFG_TARGET_FEATURE")
        .split(',')
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect();
    target_features.sort();
    format!(
        "features={};target={};profile={};opt-level={};target-features={};rustflags={:032x}",
        features.join(","),
        var("TARGET"),
        var("PROFILE"),
        var("OPT_LEVEL"),
        target_features.join(","),
        fnv1a_128(var("CARGO_ENCODED_RUSTFLAGS").as_bytes()),
    )
}

/// The pipeline sources' fingerprint and the list of hashed files (crate-prefixed,
/// crate-root-relative, `/`-separated, sorted), for `tests/pipeline_sources.rs`
/// to check coverage.
fn source_fingerprint(rustc_version: &str) -> (String, Vec<String>) {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let gpu = manifest.clone();
    let shader = manifest.join("../larp-shader");
    let lock = manifest.join("../../Cargo.lock");
    // Rerun the build script when a source file is added, removed or edited,
    // or when the lockfile changes.
    println!("cargo:rerun-if-changed={}", gpu.join("src").display());
    println!("cargo:rerun-if-changed={}", shader.join("src").display());
    println!("cargo:rerun-if-changed={}", lock.display());

    let mut sources: Vec<(String, String)> = Vec::new();
    collect(&gpu, "larp-gpu", &mut sources);
    collect(&shader, "larp-shader", &mut sources);
    sources.sort_by(|a, b| a.0.cmp(&b.0));

    let lock_text = std::fs::read_to_string(&lock)
        .unwrap_or_else(|e| panic!("pipeline sources: cannot read {}: {e}", lock.display()));

    let mut bytes = Vec::new();
    // Each input is length-prefixed so that one cannot bleed into the next.
    let feed = |out: &mut Vec<u8>, part: &[u8]| {
        out.extend_from_slice(&(part.len() as u64).to_le_bytes());
        out.extend_from_slice(part);
    };
    feed(&mut bytes, b"larp-pipeline-sources-v1");
    feed(&mut bytes, rustc_version.as_bytes());
    feed(&mut bytes, lock_text.as_bytes());
    for (path, contents) in &sources {
        feed(&mut bytes, path.as_bytes());
        // Normalize CRLF to LF so a checkout's line endings do not change it.
        let normalized: Vec<u8> = contents.bytes().filter(|&b| b != b'\r').collect();
        feed(&mut bytes, &normalized);
    }

    let digest = fnv1a_256(&bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let files = sources.iter().map(|(path, _)| path.clone()).collect();
    (hex, files)
}

/// Every `.rs` file under `crate_root/src`, as `(prefix/<crate-root-relative
/// path>, contents)`, in a stable order. A file that cannot be read fails the
/// build (fail closed) rather than being silently left out of the fingerprint.
fn collect(crate_root: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    let src = crate_root.join("src");
    let mut paths = Vec::new();
    rust_files(&src, &mut paths);
    paths.sort();
    for path in paths {
        let rel = path
            .strip_prefix(crate_root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let contents = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("pipeline sources: cannot read {}: {e}", path.display()));
        out.push((format!("{prefix}/{rel}"), contents));
    }
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("pipeline sources: cannot read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// FNV-1a, 128 bits: a stable digest without a build dependency.
fn fnv1a_128(bytes: &[u8]) -> u128 {
    const OFFSET: u128 = 0x6c62272e07bb014262b821756295c58d;
    const PRIME: u128 = 0x0000000001000000000000000000013b;
    bytes.iter().fold(OFFSET, |h, &b| (h ^ u128::from(b)).wrapping_mul(PRIME))
}

/// A 256-bit digest: two FNV-1a 128 passes with different offset bases. The
/// fingerprint only tells whether a pipeline or translator source changed, so a
/// non-cryptographic digest is enough (a missed change would at worst make one
/// pipeline compile again; the driver still refuses a blob of another description).
fn fnv1a_256(bytes: &[u8]) -> [u8; 32] {
    const PRIME: u128 = 0x0000000001000000000000000000013b;
    let pass = |base: u128| bytes.iter().fold(base, |h, &b| (h ^ u128::from(b)).wrapping_mul(PRIME));
    let low = pass(0x6c62272e07bb014262b821756295c58d);
    let high = pass(0x9dc4e5c7d29c8c1a52dbf1e1b07d4f6d);
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(&low.to_be_bytes());
    out[16..].copy_from_slice(&high.to_be_bytes());
    out
}
