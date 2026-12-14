//! Replacement shaders in `bin\shader-replace\`. A shader that uses promoted
//! root bindings ships four binding sidecars beside its `.dxil`: `.cbvs`,
//! `.srvs`, `.tsrvs` and `.tuavs` (VODKA v0.7.2, `eeb86ae`). An updater that
//! copies the `.dxil` without them leaves a replacement the engine refuses, so
//! a set is complete only with all of them.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Serialize;

/// The binding sidecars a promoted replacement needs, in this order.
pub const SIDECARS: [&str; 4] = ["cbvs", "srvs", "tsrvs", "tuavs"];

/// Every extension a release may place in `shader-replace\`.
pub fn release_extension(ext: &str) -> bool {
    matches!(ext, "dxil" | "views" | "interface") || SIDECARS.contains(&ext)
}

/// How deep below `shader-replace\` replacements live (`heap-…\nvidia-od\…`).
const MAX_DEPTH: usize = 3;

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Audit {
    /// Whether the folder exists.
    pub present: bool,
    /// Replacement shaders found (one per `.dxil` or sidecar set).
    pub shaders: usize,
    /// Shaders that use promoted bindings (have any sidecar).
    pub promoted: usize,
    /// `name: missing a, b`, one per incomplete shader.
    pub incomplete: Vec<String>,
}

#[derive(Default)]
struct Set {
    dxil: bool,
    sidecars: [bool; 4],
}

fn scan(dir: &Path, rel: &str, depth: usize, sets: &mut BTreeMap<String, Set>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if path.is_dir() {
            if depth < MAX_DEPTH {
                scan(&path, &format!("{rel}{name}/"), depth + 1, sets);
            }
            continue;
        }
        let Some((stem, ext)) = name.rsplit_once('.') else { continue };
        let ext = ext.to_ascii_lowercase();
        let slot = SIDECARS.iter().position(|s| *s == ext);
        if ext != "dxil" && slot.is_none() {
            continue;
        }
        let set = sets.entry(format!("{rel}{stem}")).or_default();
        match slot {
            Some(i) => set.sidecars[i] = true,
            None => set.dxil = true,
        }
    }
}

/// Checks every replacement under `dir`: a shader with any sidecar must have
/// its `.dxil` and all four sidecars.
pub fn audit(dir: &Path) -> Audit {
    let mut out = Audit {
        present: dir.is_dir(),
        ..Audit::default()
    };
    let mut sets = BTreeMap::new();
    scan(dir, "", 0, &mut sets);
    for (stem, set) in &sets {
        out.shaders += 1;
        if !set.sidecars.iter().any(|&s| s) {
            continue;
        }
        out.promoted += 1;
        let mut missing: Vec<String> = SIDECARS
            .iter()
            .zip(set.sidecars)
            .filter(|(_, has)| !has)
            .map(|(ext, _)| format!(".{ext}"))
            .collect();
        if !set.dxil {
            missing.insert(0, ".dxil".into());
        }
        if !missing.is_empty() {
            out.incomplete.push(format!("{stem}: missing {}", missing.join(", ")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn promoted_sets_need_every_sidecar_and_their_dxil() {
        let tmp = TempDir::new("shader-audit");
        let dir = tmp.path().join("shader-replace");
        assert!(!audit(&dir).present);
        fs::create_dir_all(dir.join("heap-2097152")).unwrap();
        let stem = "2dc364df5d3278b8.compute";
        fs::write(dir.join(format!("{stem}.dxil")), b"x").unwrap();
        fs::write(dir.join("1111222233334444.pixel.dxil"), b"x").unwrap();
        fs::write(dir.join("1111222233334444.pixel.views"), b"x").unwrap();
        fs::write(dir.join("notes.txt"), b"x").unwrap();
        for ext in SIDECARS {
            fs::write(dir.join(format!("{stem}.{ext}")), b"x").unwrap();
        }
        let ok = audit(&dir);
        assert_eq!((ok.present, ok.shaders, ok.promoted), (true, 2, 1));
        assert!(ok.incomplete.is_empty(), "{:?}", ok.incomplete);

        // An old updater: the .dxil was replaced, one sidecar never arrived.
        fs::remove_file(dir.join(format!("{stem}.tuavs"))).unwrap();
        assert_eq!(audit(&dir).incomplete, [format!("{stem}: missing .tuavs")]);

        // Sidecars without their shader, one folder down.
        fs::write(dir.join("heap-2097152/aaaabbbbccccdddd.compute.srvs"), b"x").unwrap();
        let nested = audit(&dir);
        assert_eq!(nested.incomplete.len(), 2);
        assert_eq!(
            nested.incomplete[1],
            "heap-2097152/aaaabbbbccccdddd.compute: missing .dxil, .cbvs, .tsrvs, .tuavs"
        );
    }

    #[test]
    fn release_extensions_include_the_sidecars() {
        for ext in ["dxil", "views", "interface", "cbvs", "srvs", "tsrvs", "tuavs"] {
            assert!(release_extension(ext), "{ext}");
        }
        for ext in ["hlsl", "bak", "exe", "dll"] {
            assert!(!release_extension(ext), "{ext}");
        }
    }
}
