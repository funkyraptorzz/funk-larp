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
//!
//! The sources are hashed as the compiler reads them for a shipped build
//! ([`normalize`]): comments (doc comments too) are left out, every run of
//! whitespace outside a literal is one space, and code compiled only for
//! tests is left out - an inline `#[cfg(test)] mod x { .. }` and the files of
//! a `#[cfg(test)] mod x;` ([`test_only`]). An update that only rewords
//! comments, reformats, or adds the regression tests every PR has to carry
//! keeps the warm manifest; any change to a token of shipped code changes it.

use std::collections::{BTreeMap, BTreeSet};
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
    let (sources, files, tests) = source_fingerprint(&rustc_version);
    println!("cargo:rustc-env=LARP_PIPELINE_SOURCES={sources}");
    // Comma-separated (the paths are crate-root-relative and hold no commas);
    // a newline would split the `cargo:rustc-env` directive.
    println!("cargo:rustc-env=LARP_PIPELINE_SOURCE_FILES={}", files.join(","));
    // Those of them hashed by path only: compiled for tests alone.
    println!("cargo:rustc-env=LARP_PIPELINE_TEST_ONLY_FILES={}", tests.join(","));

    compile_d3d12ma();
}

/// `tests/pipeline_sources.rs` compiles this file as a module to run its
/// tests, without the `cc` build dependency.
#[cfg(test)]
fn compile_d3d12ma() {}

#[cfg(not(test))]
fn compile_d3d12ma() {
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

/// The pipeline sources' fingerprint, the list of the files it covers
/// (crate-prefixed, crate-root-relative, `/`-separated, sorted) for
/// `tests/pipeline_sources.rs` to check coverage, and those of them compiled
/// only for tests ([`test_only`]), covered by their path alone.
fn source_fingerprint(rustc_version: &str) -> (String, Vec<String>, Vec<String>) {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let gpu = manifest.clone();
    let shader = manifest.join("../larp-shader");
    let lock = manifest.join("../../Cargo.lock");
    // Rerun the build script when a source file is added, removed or edited,
    // or when the lockfile changes.
    println!("cargo:rerun-if-changed={}", gpu.join("src").display());
    println!("cargo:rerun-if-changed={}", shader.join("src").display());
    println!("cargo:rerun-if-changed={}", lock.display());

    let mut sources: Vec<Source> = Vec::new();
    collect(&gpu, "larp-gpu", &mut sources);
    collect(&shader, "larp-shader", &mut sources);
    sources.sort_by(|a, b| a.key.cmp(&b.key));

    let lock_text = std::fs::read_to_string(&lock)
        .unwrap_or_else(|e| panic!("pipeline sources: cannot read {}: {e}", lock.display()));
    let (hex, tests) = digest_sources(rustc_version, &lock_text, &sources);
    let files = sources.iter().map(|s| s.key.clone()).collect();
    (hex, files, tests)
}

/// One source file: its crate-prefixed key, its path on disk, its text
/// [`normalize`]d and the modules it declares from files.
struct Source {
    key: String,
    path: PathBuf,
    normalized: String,
    children: Vec<Child>,
}

/// The fingerprint of `sources` (sorted by key) and the keys of those
/// compiled only for tests. Each input is length-prefixed so that one cannot
/// bleed into the next; a test-only file counts by its key and a marker.
fn digest_sources(rustc_version: &str, lock_text: &str, sources: &[Source]) -> (String, Vec<String>) {
    let tests = test_only(sources);
    let mut bytes = Vec::new();
    let feed = |out: &mut Vec<u8>, part: &[u8]| {
        out.extend_from_slice(&(part.len() as u64).to_le_bytes());
        out.extend_from_slice(part);
    };
    feed(&mut bytes, b"larp-pipeline-sources-v2");
    feed(&mut bytes, rustc_version.as_bytes());
    // The lockfile's line endings do not change it.
    let lock: Vec<u8> = lock_text.bytes().filter(|&b| b != b'\r').collect();
    feed(&mut bytes, &lock);
    for source in sources {
        feed(&mut bytes, source.key.as_bytes());
        if tests.contains(&source.key) {
            feed(&mut bytes, b"cfg(test)");
        } else {
            feed(&mut bytes, source.normalized.as_bytes());
        }
    }
    let digest = fnv1a_256(&bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    (hex, tests.into_iter().collect())
}

/// Every `.rs` file under `crate_root/src`, in a stable order. A file that
/// cannot be read fails the build (fail closed) rather than being silently
/// left out of the fingerprint.
fn collect(crate_root: &Path, prefix: &str, out: &mut Vec<Source>) {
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
        let (normalized, children) = normalize(&contents);
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        out.push(Source { key: format!("{prefix}/{rel}"), path, normalized, children });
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

/// A module a file declares from a file of its own, at the file's top level
/// (`mod name;`): with its `#[path]` if it has one, and whether it is
/// declared under `#[cfg(test)]` (that attribute first).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Child {
    name: String,
    path: Option<String>,
    test: bool,
}

/// The file a module `child` declared in the file at `parent` is read from:
/// beside the parent for `lib.rs`, `main.rs` and `mod.rs`, else in the
/// folder of the parent's name; a `#[path]` is beside the parent.
fn child_files(parent: &Path, child: &Child) -> Vec<PathBuf> {
    let dir = parent.parent().unwrap_or(Path::new("."));
    if let Some(path) = &child.path {
        return vec![dir.join(path)];
    }
    let stem = parent.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let base = if matches!(stem, "lib" | "main" | "mod") { dir.to_path_buf() } else { dir.join(stem) };
    vec![base.join(format!("{}.rs", child.name)), base.join(&child.name).join("mod.rs")]
}

/// The keys of the files compiled only for tests: reached from a crate's
/// root (`src/lib.rs`, `src/main.rs`) through a `#[cfg(test)] mod x;` and
/// not through modules of a shipped build. A file reached by neither (one
/// pulled in by `include!`, or declared inside an inline module) is hashed
/// whole, as is every file a shipped build compiles.
fn test_only(sources: &[Source]) -> BTreeSet<String> {
    let by_path: BTreeMap<PathBuf, usize> = sources.iter().enumerate().map(|(i, s)| (s.path.clone(), i)).collect();
    let find = |parent: usize, child: &Child| -> Option<usize> {
        child_files(&sources[parent].path, child)
            .into_iter()
            .find_map(|p| by_path.get(&std::fs::canonicalize(&p).unwrap_or(p)).copied())
    };
    let roots = sources
        .iter()
        .enumerate()
        .filter(|(_, s)| s.key.ends_with("/src/lib.rs") || s.key.ends_with("/src/main.rs"))
        .map(|(i, _)| i);
    // Shipped: reached through modules not under `#[cfg(test)]`.
    let mut shipped: BTreeSet<usize> = roots.collect();
    let mut todo: Vec<usize> = shipped.iter().copied().collect();
    let mut test_edges = Vec::new();
    while let Some(at) = todo.pop() {
        for child in &sources[at].children {
            let Some(found) = find(at, child) else { continue };
            if child.test {
                test_edges.push(found);
            } else if shipped.insert(found) {
                todo.push(found);
            }
        }
    }
    // Tests: reached through a test module, and every module under one.
    let mut tests: BTreeSet<usize> = BTreeSet::new();
    let mut todo = test_edges;
    while let Some(at) = todo.pop() {
        if shipped.contains(&at) || !tests.insert(at) {
            continue;
        }
        for child in &sources[at].children {
            if let Some(found) = find(at, child) {
                todo.push(found);
            }
        }
    }
    tests.into_iter().map(|i| sources[i].key.clone()).collect()
}

/// A token of Rust source, as far as [`normalize`] tells them apart.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok<'a> {
    /// Whitespace or a comment.
    Space,
    /// A string, byte string, raw string or character literal, verbatim.
    Lit(&'a str),
    /// An identifier, keyword, number or lifetime's name.
    Word(&'a str),
    Punct(char),
}

/// Splits `text` into [`Tok`]s. Never fails: what it does not know is
/// punctuation, kept verbatim.
fn lex(text: &str) -> Vec<Tok<'_>> {
    let bytes = text.as_bytes();
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let word = |b: u8| b == b'_' || b.is_ascii_alphanumeric() || b >= 0x80;
    let mut out = Vec::new();
    let mut i = 0;
    // The end of a quoted literal whose opening quote is at `open`.
    let quoted = |open: usize, quote: u8| -> usize {
        let mut j = open + 1;
        while j < bytes.len() {
            match bytes[j] {
                b'\\' => j += 2,
                b if b == quote => return j + 1,
                _ => j += 1,
            }
        }
        bytes.len()
    };
    while i < bytes.len() {
        let b = bytes[i];
        let start = i;
        if b.is_ascii_whitespace() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            out.push(Tok::Space);
        } else if b == b'/' && at(i + 1) == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(Tok::Space);
        } else if b == b'/' && at(i + 1) == b'*' {
            // Block comments nest.
            let mut depth = 0usize;
            while i < bytes.len() {
                if bytes[i] == b'/' && at(i + 1) == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && at(i + 1) == b'/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            out.push(Tok::Space);
        } else if b == b'"' {
            i = quoted(i, b'"');
            out.push(Tok::Lit(&text[start..i.min(bytes.len())]));
        } else if b == b'\'' {
            // A character literal, or a lifetime or label (`'a`).
            let next = text[i + 1..].chars().next();
            let after = next.map_or(i + 1, |c| i + 1 + c.len_utf8());
            if next == Some('\\') {
                i = quoted(i, b'\'');
                out.push(Tok::Lit(&text[start..i.min(bytes.len())]));
            } else if next.is_some() && at(after) == b'\'' {
                i = after + 1;
                out.push(Tok::Lit(&text[start..i]));
            } else {
                i += 1;
                out.push(Tok::Punct('\''));
            }
        } else if word(b) {
            // A raw string (`r"`, `r#"`, `br"`, `cr#"`) or a prefixed one
            // (`b"`, `c"`, `b'`) starts like a word.
            let prefix = if matches!(b, b'b' | b'c') && at(i + 1) == b'r' { 2 } else { usize::from(b == b'r') };
            let mut hashes = 0;
            while prefix > 0 && at(i + prefix + hashes) == b'#' {
                hashes += 1;
            }
            if prefix > 0 && at(i + prefix + hashes) == b'"' {
                let close: Vec<u8> = std::iter::once(b'"').chain(std::iter::repeat_n(b'#', hashes)).collect();
                let body = i + prefix + hashes + 1;
                i = bytes[body..]
                    .windows(close.len())
                    .position(|w| w == close.as_slice())
                    .map_or(bytes.len(), |p| body + p + close.len());
                out.push(Tok::Lit(&text[start..i]));
            } else if (b == b'b' && matches!(at(i + 1), b'"' | b'\'')) || (b == b'c' && at(i + 1) == b'"') {
                i = quoted(i + 1, at(i + 1));
                out.push(Tok::Lit(&text[start..i.min(bytes.len())]));
            } else {
                while i < bytes.len() && word(bytes[i]) {
                    i += 1;
                }
                out.push(Tok::Word(&text[start..i]));
            }
        } else {
            let c = text[i..].chars().next().unwrap_or('\u{fffd}');
            i += c.len_utf8();
            out.push(Tok::Punct(c));
        }
    }
    out
}

/// `text` as the fingerprint takes it in, and the modules it declares from
/// files of their own ([`Child`]): comments left out, each run of
/// whitespace one space, and every `#[cfg(test)] mod x { .. }` and
/// `#[cfg(test)] mod x;` left out (the latter's file goes to [`test_only`]).
/// Only an exact `#[cfg(test)]` that is a module's first attribute counts.
fn normalize(text: &str) -> (String, Vec<Child>) {
    let toks = lex(text);
    // The places of the tokens that are not space.
    let code: Vec<usize> = (0..toks.len()).filter(|&i| toks[i] != Tok::Space).collect();
    let tok = |c: usize| code.get(c).map(|&i| &toks[i]);
    let punct = |c: usize, p: char| tok(c) == Some(&Tok::Punct(p));
    let word = |c: usize, w: &str| tok(c) == Some(&Tok::Word(w));
    // The code place after the `]` closing the attribute whose `#` is at `c`.
    let attribute_end = |c: usize| -> Option<usize> {
        if !punct(c, '#') || !punct(c + 1, '[') {
            return None;
        }
        let mut depth = 0usize;
        for d in c + 1..code.len() {
            match tok(d) {
                Some(Tok::Punct('[')) => depth += 1,
                Some(Tok::Punct(']')) => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(d + 1);
                    }
                }
                _ => {}
            }
        }
        None
    };
    // A module declared at `c` (its attributes first): where it ends, its
    // name, its `#[path]`, whether it is a file's (`;`) and whether it is
    // under `#[cfg(test)]`.
    let module = |c: usize| -> Option<(usize, Child, bool)> {
        let test = (0..7).all(|k| {
            [Tok::Punct('#'), Tok::Punct('['), Tok::Word("cfg"), Tok::Punct('('), Tok::Word("test"), Tok::Punct(')'), Tok::Punct(']')]
                .get(k)
                .is_some_and(|t| tok(c + k) == Some(t))
        });
        let mut at = c;
        let mut path = None;
        while let Some(end) = attribute_end(at) {
            if end - at == 6
                && word(at + 2, "path")
                && punct(at + 3, '=')
                && let Some(Tok::Lit(lit)) = tok(at + 4)
            {
                path = lit.strip_prefix('"').and_then(|l| l.strip_suffix('"')).map(str::to_owned);
            }
            at = end;
        }
        if word(at, "pub") {
            at += 1;
            if punct(at, '(') {
                while !punct(at, ')') && at < code.len() {
                    at += 1;
                }
                at += 1;
            }
        }
        if !word(at, "mod") {
            return None;
        }
        let Some(Tok::Word(name)) = tok(at + 1) else { return None };
        let file = punct(at + 2, ';');
        if !file && !punct(at + 2, '{') {
            return None;
        }
        Some((at + 2, Child { name: (*name).to_owned(), path, test }, file))
    };

    let mut out = String::with_capacity(text.len());
    let mut children = Vec::new();
    let mut depth = 0usize;
    let mut c = 0;
    // Tokens before code place `c`, from the token after the last one written.
    let mut written = 0;
    let emit = |out: &mut String, written: &mut usize, upto: usize| {
        for t in &toks[*written..upto] {
            match t {
                Tok::Space => {
                    if !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
                Tok::Lit(s) | Tok::Word(s) => out.push_str(s),
                Tok::Punct(p) => out.push(*p),
            }
        }
        *written = upto;
    };
    while c < code.len() {
        // A declaration starts after `;`, `{`, `}` or at the start; one with
        // an attribute before its `#[cfg(test)]` is kept whole.
        let starts = c == 0 || matches!(tok(c - 1), Some(Tok::Punct(';' | '{' | '}')));
        if starts && let Some((end, child, file)) = module(c) {
            if child.test {
                emit(&mut out, &mut written, code[c]);
                let resume = if file {
                    end + 1
                } else {
                    // Past the inline module's matching `}`.
                    let mut inner = 0usize;
                    let mut d = end;
                    while d < code.len() {
                        match tok(d) {
                            Some(Tok::Punct('{')) => inner += 1,
                            Some(Tok::Punct('}')) => {
                                inner -= 1;
                                if inner == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        d += 1;
                    }
                    d + 1
                };
                if file && depth == 0 {
                    children.push(child);
                }
                written = code.get(resume).copied().unwrap_or(toks.len());
                if !out.ends_with(' ') {
                    out.push(' ');
                }
                c = resume;
                continue;
            }
            if file && depth == 0 {
                children.push(child);
            }
        }
        match tok(c) {
            Some(Tok::Punct('{')) => depth += 1,
            Some(Tok::Punct('}')) => depth = depth.saturating_sub(1),
            _ => {}
        }
        c += 1;
    }
    emit(&mut out, &mut written, toks.len());
    (out.trim().to_owned(), children)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(text: &str) -> String {
        normalize(text).0
    }

    #[test]
    fn comments_and_whitespace_do_not_count_but_tokens_do() {
        let base = norm("fn f(a: u32) -> u32 {\n    a + 1\n}\n");
        for same in [
            "fn f(a: u32) -> u32 { a + 1 }",
            "/// Adds one.\nfn f(a: u32) -> u32 {\r\n    // the sum\n    a + /* one */ 1\n}\n\n",
            "//! A module.\n\nfn   f(a: u32)\n    -> u32\n{\n\ta + 1\n}",
            "/* nested /* block */ comment */ fn f(a: u32) -> u32 { a + 1 }",
        ] {
            assert_eq!(norm(same), base, "{same:?}");
        }
        for other in [
            "fn f(a: u32) -> u32 { a + 2 }",
            "fn f(a: u32) -> u32 { a - 1 }",
            "fn g(a: u32) -> u32 { a + 1 }",
            "fn f(a: u64) -> u32 { a + 1 }",
        ] {
            assert_ne!(norm(other), base, "{other:?}");
        }
    }

    #[test]
    fn literals_are_kept_verbatim_with_what_looks_like_comments_in_them() {
        for (text, kept) in [
            (r#"let s = "a // b";"#, r#""a // b""#),
            (r#"let s = "a /* b */ c";"#, r#""a /* b */ c""#),
            (r#"let s = "say \"hi\" // x";"#, r#""say \"hi\" // x""#),
            ("let s = r#\"a \" // b\"#;", "r#\"a \" // b\"#"),
            ("let s = br##\"x\"# // y\"##;", "br##\"x\"# // y\"##"),
            (r#"let s = b"// x";"#, r#"b"// x""#),
            ("let c = '\"'; let d = \"//\";", "'\"'"),
            (r"let c = '\''; // gone", r"'\''"),
            ("let s = \"a   b\";", "\"a   b\""),
        ] {
            let out = norm(text);
            assert!(out.contains(kept), "{text:?} gave {out:?}");
            assert!(!out.contains("gone"), "{text:?} gave {out:?}");
        }
        // A literal's spaces count, those around it do not.
        assert_ne!(norm(r#"f("a b")"#), norm(r#"f("a  b")"#));
        assert_eq!(norm("f( \"a b\" )"), norm("f(\n\"a b\"\n)"));
        // A string after a lifetime and a char literal is still a string.
        let out = norm("fn f<'a>(x: &'a str) { let c = 'é'; let s = \"// kept\"; } // gone");
        assert!(out.contains("\"// kept\"") && !out.contains("gone"), "{out:?}");
    }

    #[test]
    fn test_modules_do_not_count_and_their_files_are_named() {
        let base = "fn shipped() -> u32 { 1 }\n";
        let with_tests = format!(
            "{base}\n#[cfg(test)]\nmod tests {{\n    use super::*;\n    #[test]\n    fn t() {{ let s = \"}}\"; assert_eq!(shipped(), 1); }}\n}}\n"
        );
        assert_eq!(norm(&with_tests), norm(base));
        let changed = with_tests.replace("assert_eq!(shipped(), 1)", "assert_eq!(shipped(), 1); assert!(true)");
        assert_eq!(norm(&changed), norm(base), "a test's change does not count");

        let (text, children) = normalize(
            "mod a;\npub(crate) mod b;\n#[cfg(test)]\n#[path = \"x/tests.rs\"]\nmod tests;\n#[cfg(test)] mod more;\nfn f() {}\n",
        );
        assert_eq!(text, norm("mod a;\npub(crate) mod b;\nfn f() {}"));
        assert_eq!(
            children,
            [
                Child { name: "a".into(), path: None, test: false },
                Child { name: "b".into(), path: None, test: false },
                Child { name: "tests".into(), path: Some("x/tests.rs".into()), test: true },
                Child { name: "more".into(), path: None, test: true },
            ]
        );

        // Only an exact `#[cfg(test)]` that comes first counts.
        for kept in [
            "#[cfg(any(test, feature = \"x\"))]\nmod tests { fn t() {} }",
            "#[cfg(not(test))]\nmod tests { fn t() {} }",
            "#[allow(dead_code)]\n#[cfg(test)]\nmod tests { fn t() {} }",
            "#[cfg(test)]\nfn helper() {}",
        ] {
            assert!(norm(kept).contains("fn"), "{kept:?} was left out");
        }
        // A module inside an inline one is not a file's.
        assert_eq!(normalize("mod outer { mod inner; }").1, []);
    }

    fn source(key: &str, path: &str, text: &str) -> Source {
        let (normalized, children) = normalize(text);
        Source { key: key.into(), path: PathBuf::from(path), normalized, children }
    }

    #[test]
    fn only_files_reached_through_test_modules_are_test_only() {
        let sources = vec![
            source("c/src/lib.rs", "/c/src/lib.rs", "mod a;\nmod shared;\n#[cfg(test)]\nmod t;\n"),
            source("c/src/a.rs", "/c/src/a.rs", "#[cfg(test)]\n#[path = \"a/tests.rs\"]\nmod tests;\n"),
            source("c/src/a/tests.rs", "/c/src/a/tests.rs", "mod deeper;\n"),
            source("c/src/a/tests/deeper.rs", "/c/src/a/tests/deeper.rs", "fn d() {}"),
            source("c/src/t.rs", "/c/src/t.rs", "fn t() {}"),
            // Declared by a test module too, but shipped through the root.
            source("c/src/shared.rs", "/c/src/shared.rs", "#[cfg(test)] mod x;"),
            source("c/src/shared/x.rs", "/c/src/shared/x.rs", "mod back;"),
            // Reached by nothing (an `include!`): hashed whole.
            source("c/src/table.rs", "/c/src/table.rs", "[1, 2]"),
        ];
        let tests: Vec<String> = test_only(&sources).into_iter().collect();
        assert_eq!(tests, ["c/src/a/tests.rs", "c/src/a/tests/deeper.rs", "c/src/shared/x.rs", "c/src/t.rs"]);

        let digest = |sources: &[Source]| digest_sources("rustc", "lock", sources).0;
        let base = digest(&sources);
        // A test file's change keeps the fingerprint, a shipped one's does not.
        let mut edited = sources;
        edited[4] = source("c/src/t.rs", "/c/src/t.rs", "fn t() { assert!(false) }");
        assert_eq!(digest(&edited), base);
        edited[7] = source("c/src/table.rs", "/c/src/table.rs", "[1, 3]");
        assert_ne!(digest(&edited), base);
    }
}
