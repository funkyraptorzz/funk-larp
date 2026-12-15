//! The warm manifest's identity now comes from a source-closure fingerprint
//! computed in `build.rs` (`LARP_PIPELINE_SOURCES`) instead of a hash of the
//! running executable. That fingerprint must cover every module under
//! `crates/larp-gpu/src/pipeline/`: a module added there that `build.rs` did not
//! hash would be a pipeline-affecting change the warm manifest would not see,
//! so this test fails closed (it fails) rather than pass over it.
//!
//! `build.rs` hashes every `.rs` file under `crates/larp-gpu/src/` and
//! `crates/larp-shader/src/` and publishes their crate-prefixed, `/`-separated
//! paths in `LARP_PIPELINE_SOURCE_FILES`, comma-separated; those compiled only
//! for tests, covered by their path alone, in `LARP_PIPELINE_TEST_ONLY_FILES`.
//! `build.rs`'s own tests (its source normalizer) run here too.

use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../build.rs"]
mod build_script;

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_pipeline_module_is_in_the_build_fingerprint() {
    let hashed: std::collections::HashSet<&str> =
        env!("LARP_PIPELINE_SOURCE_FILES").split(',').filter(|p| !p.is_empty()).collect();
    assert!(!hashed.is_empty(), "build.rs emitted no hashed sources");
    // The translator's sources are part of the closure too.
    assert!(
        hashed.contains("larp-shader/src/lib.rs"),
        "the translator's sources are not in the build fingerprint"
    );

    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pipeline = manifest_dir.join("src").join("pipeline");
    let mut files = Vec::new();
    rust_files(&pipeline, &mut files);
    assert!(!files.is_empty(), "no modules under src/pipeline/");

    let on_disk: std::collections::HashSet<String> = files
        .iter()
        .map(|path| {
            path.strip_prefix(manifest_dir)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();

    // Every pipeline module on disk is hashed by `build.rs`.
    let mut missing: Vec<String> = on_disk
        .iter()
        .map(|name| format!("larp-gpu/{name}"))
        .filter(|key| !hashed.contains(key.as_str()))
        .collect();
    missing.sort();
    assert!(
        missing.is_empty(),
        "pipeline modules missing from the build-time fingerprint: {missing:?}"
    );

    // And nothing else claims to be a pipeline module: a path that is not on
    // disk would mean `build.rs` and this test walk different directories.
    let mut extra: Vec<&str> = hashed
        .iter()
        .copied()
        .filter(|key| key.starts_with("larp-gpu/src/pipeline/"))
        .filter(|key| !on_disk.contains(key.strip_prefix("larp-gpu/").unwrap()))
        .collect();
    extra.sort_unstable();
    assert!(
        extra.is_empty(),
        "the build-time fingerprint names pipeline modules that are not on disk: {extra:?}"
    );
}

/// The files left out of the fingerprint's contents are those compiled only
/// for tests: the blobs' test modules are, the pipeline modules a shipped
/// build compiles are not, and each of them is still covered by its path.
#[test]
fn only_test_modules_are_hashed_by_path_alone() {
    let hashed: std::collections::HashSet<&str> =
        env!("LARP_PIPELINE_SOURCE_FILES").split(',').filter(|p| !p.is_empty()).collect();
    let tests: std::collections::HashSet<&str> =
        env!("LARP_PIPELINE_TEST_ONLY_FILES").split(',').filter(|p| !p.is_empty()).collect();
    for test in &tests {
        assert!(hashed.contains(test), "{test} is test-only but not covered");
    }
    for test in ["larp-gpu/src/pipeline/blobs/tests.rs", "larp-gpu/src/pipeline/blobs/hardware_test.rs"] {
        assert!(tests.contains(test), "{test} is not recognised as test-only: {tests:?}");
    }
    for shipped in [
        "larp-gpu/src/lib.rs",
        "larp-gpu/src/pipeline.rs",
        "larp-gpu/src/pipeline/blobs.rs",
        "larp-gpu/src/pipeline/manifest.rs",
        "larp-gpu/src/pipeline/make.rs",
        "larp-gpu/src/pipeline/host.rs",
        "larp-gpu/src/shader_cache.rs",
        "larp-gpu/src/shader_replace.rs",
        "larp-shader/src/lib.rs",
    ] {
        assert!(hashed.contains(shipped), "{shipped} is not hashed");
        assert!(!tests.contains(shipped), "{shipped} is shipped code but hashed by path alone");
    }
}
