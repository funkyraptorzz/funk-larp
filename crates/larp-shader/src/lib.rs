//! Xbox Series shaders to host shaders.
//!
//! An Xbox Series shader is a standard DXBC container ([`dxbc`]). Its `DXIL`
//! part ([`dxil`]) may carry Xbox additions around the LLVM bitcode: an
//! `XDAT` table before it indexing blobs after it, among them `xbop`
//! (compiler options) and the zlib-compressed GFX10 code. The bitcode may use
//! console-only intrinsics, so the GFX10 code is translated in general.

pub mod bvh;
pub mod dxbc;
pub mod dxil;
pub mod emit;
pub mod gfx10;
pub mod io;
pub mod ir;
pub mod native;
pub mod resource;
pub mod spill;
pub mod structure;

pub use dxbc::{Container, FourCC, Part};
pub use dxil::{DxilProgram, ShaderKind, XboxExtras};
pub use native::{
    HwStage, NativeProgram, ResourceType, RootParam, RootType, UsedResource, native_programs,
};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ShaderError {
    #[error("not a DXBC container")]
    NotDxbc,
    #[error("malformed shader: {0}")]
    Malformed(&'static str),
    #[error("GFX10 code at {offset:#x}: {reason}")]
    Isa { offset: usize, reason: &'static str },
    /// Valid code the translator cannot handle yet: an opcode name or a construct.
    #[error("GFX10 code at {offset:#x}: {what} is not supported")]
    Unsupported { offset: usize, what: &'static str },
}

/// Subsystem sources included per-program via [`emit::rules_for`] rather than
/// hashing them into every shader's global key (`emit/rayquery.rs` and
/// `emit/sites/plan.rs` for inline ray-query sites, `emit/alike.rs` for
/// `by_hash::ALIKE`, `emit/own_bits.rs` for wave64 CS > 32 threads on wave32
/// hosts, `emit/bitcode/pairs.rs` for `Rule::LanePairs`, `emit/intersect.rs`
/// for BVH ray-intersection opcodes, `emit/lower/perm.rs` for `v_perm_b32` /
/// `v_movrel*`, and `emit/counted.rs` for shaders with backward branches).
pub(crate) const SCOPED_ALIKE: &str = include_str!("emit/alike.rs");
pub(crate) const SCOPED_OWN_BITS: &str = include_str!("emit/own_bits.rs");
pub(crate) const SCOPED_RAYQUERY: &str = include_str!("emit/rayquery.rs");
pub(crate) const SCOPED_SITES_PLAN: &str = include_str!("emit/sites/plan.rs");
pub(crate) const SCOPED_PAIRS: &str = include_str!("emit/bitcode/pairs.rs");
pub(crate) const SCOPED_INTERSECT: &str = include_str!("emit/intersect.rs");
pub(crate) const SCOPED_PERM: &str = include_str!("emit/lower/perm.rs");
pub(crate) const SCOPED_COUNTED: &str = include_str!("emit/counted.rs");

/// The translator's core sources, by which translations kept on disk tell
/// whether this translator made them (`larp-gpu` `shader_cache`): a
/// rebuild that changed no file here keeps them (the fork larp-amd,
/// 4436f8f1).
///
/// Excluded here (all verified in `tests/sources.rs`):
/// - Data files of rules by hash (`emit/by_hash/*.rs`, `emit/sites/table.rs`):
///   keyed per program via [`emit::rules_for`].
/// - Scoped subsystem implementations ([`scoped_sources`]): keyed per matching
///   program inside [`emit::rules_for`].
/// - Auxiliary/test/non-translator sources ([`aux_sources`]): never executed
///   by [`emit::translate`] or [`emit::translate_quad_masked`].
pub fn sources() -> &'static [&'static str] {
    &[
        include_str!("bvh.rs"),
        include_str!("dxbc.rs"),
        include_str!("dxil.rs"),
        include_str!("emit/bitcode.rs"),
        include_str!("emit/bitcode/opt.rs"),
        include_str!("emit/by_hash.rs"),
        include_str!("emit/container.rs"),
        include_str!("emit/f16native.rs"),
        include_str!("emit/halves.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/interphigh.rs"),
        include_str!("emit/lower.rs"),
        include_str!("emit/made.rs"),
        include_str!("emit/mod.rs"),
        include_str!("emit/sampler.rs"),
        include_str!("emit/shader.rs"),
        include_str!("emit/sites.rs"),
        include_str!("emit/switches.rs"),
        include_str!("emit/threading.rs"),
        include_str!("emit/wave.rs"),
        include_str!("gfx10/fields.rs"),
        include_str!("gfx10/mod.rs"),
        include_str!("gfx10/opcodes.rs"),
        include_str!("gfx10/sp3.rs"),
        include_str!("io.rs"),
        include_str!("ir.rs"),
        include_str!("ir/tests.rs"),
        include_str!("lib.rs"),
        include_str!("native.rs"),
        include_str!("resource.rs"),
        include_str!("spill.rs"),
        include_str!("structure.rs"),
    ]
}

/// Optional translation subsystems hashed per-program in [`emit::rules_for`]
/// rather than globally in [`sources`].
pub fn scoped_sources() -> &'static [&'static str] {
    &[
        SCOPED_ALIKE,
        SCOPED_OWN_BITS,
        SCOPED_RAYQUERY,
        SCOPED_SITES_PLAN,
        SCOPED_PAIRS,
        SCOPED_INTERSECT,
        SCOPED_PERM,
        SCOPED_COUNTED,
    ]
}

/// Crate source files outside shader translation (`emit::translate` /
/// `emit::translate_quad_masked`): offline tests, host D3D12 test runner,
/// DXIL validator wrapper, and the synthetic geometry shader `rect_list_gs`.
pub fn aux_sources() -> &'static [&'static str] {
    &[
        include_str!("emit/buffer_tests.rs"),
        include_str!("emit/host.rs"),
        include_str!("emit/rect.rs"),
        include_str!("emit/validator.rs"),
    ]
}

/// The switches the translation of a shader reads (`LARP_...`): part of
/// what a kept translation was made with.
pub const SWITCHES: &[&str] = &[
    "LARP_BVH_SAME_PAGE",
    "LARP_BVH_VEC16",
    "LARP_F16_NATIVE",
    "LARP_INTERP_HIGH_HALF",
    "LARP_LOOP_REPORT",
    "LARP_MEMORY_FAST_FAULT",
    "LARP_MEMORY_WATERFALL",
    "LARP_MESH_DYNAMIC_COUNTS",
    "LARP_MESH_EDGE_FLAGS",
    "LARP_NV_FAST_FLOAT",
    "LARP_OPT_CFG_MERGE",
    "LARP_SHADER_LOOP_LIMIT",
    "LARP_SHADER_OPT",
];

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// Every `.rs` under `dir`, recursively, relative to `root`.
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                out.push(path.strip_prefix(root).unwrap().to_path_buf());
            }
        }
    }

    /// `path` with `/` separators, as `sources()`'s entries are written.
    fn relative(path: &Path) -> String {
        path.components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Whether `sources()` leaves this file out: the data tables of the rules
    /// by hash and of the sites, which the registered code beside them reads
    /// ([`crate::emit::rules_for`]).
    fn exempt(relative: &str) -> bool {
        relative == "emit/sites/table.rs"
            || (relative.starts_with("emit/by_hash/") && relative.ends_with(".rs"))
    }

    /// The files `sources()` should list, with their bytes, sorted by path.
    fn source_contents() -> Vec<(String, Vec<u8>)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut paths = Vec::new();
        walk(&root, &root, &mut paths);
        let mut files: Vec<(String, Vec<u8>)> = paths
            .into_iter()
            .map(|path| relative(&path))
            .filter(|path| !exempt(path))
            .map(|path| {
                let bytes = std::fs::read(root.join(&path)).unwrap();
                (path, bytes)
            })
            .collect();
        files.sort();
        files
    }

    /// `files` must be exactly `registered`, as a multiset of contents: the
    /// first file whose bytes no entry has is named.
    fn check(files: &[(String, Vec<u8>)], registered: &[&str]) -> Result<(), String> {
        let mut remaining: Vec<&str> = registered.to_vec();
        for (path, content) in files {
            let Some(index) =
                remaining.iter().position(|entry| entry.as_bytes() == content)
            else {
                return Err(format!("{path}: not registered in sources()"));
            };
            remaining.remove(index);
        }
        if !remaining.is_empty() {
            return Err(format!(
                "{} registered sources() entries match no file",
                remaining.len()
            ));
        }
        Ok(())
    }

    /// `sources()` lists every source file of the crate but the exempt data
    /// tables: a file added without an entry would silently change what a
    /// kept translation is checked against.
    #[test]
    fn sources_lists_every_source_file() {
        let files = source_contents();
        check(&files, crate::sources()).unwrap();
        assert_eq!(files.len(), crate::sources().len());
    }

    /// The check fails on a file `sources()` does not list: the same files
    /// plus one that was never registered (nothing is written to disk).
    #[test]
    fn sources_check_catches_an_unregistered_file() {
        let mut files = source_contents();
        files.push((
            "emit/added_later.rs".to_string(),
            b"// a source added later\n".to_vec(),
        ));
        let error =
            check(&files, crate::sources()).expect_err("an unregistered source file must fail");
        eprintln!("simulated unregistered file: {error}");
        assert!(error.contains("emit/added_later.rs"), "{error}");
    }
}
