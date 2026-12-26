//! The presets built into the launcher: each one is the console the game sees and the quality settings that differ from
//! the defaults. Applying one sets every setting some preset names ([`OPTIONS`], [`GAME`]), to its value or back to the
//! default, and nothing else: the resolution, HDR, frame generation, the controls and the folders stay.

pub struct Preset {
    pub name: &'static str,
    pub about: &'static str,
    pub series_s: bool,
    /// options.ini's.
    pub options: &'static [(&'static str, &'static str)],
    /// The game's settings.ini's.
    pub game: &'static [(&'static str, &'static str)],
}

/// How many of [`PRESETS`] come before the ones for less graphics memory.
pub const FULL: usize = 6;

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Series X",
        about: "Stock Xbox Series X picture with all engine fixes enabled. For 16 GB cards and up.",
        series_s: false,
        options: &[],
        game: &[],
    },
    Preset {
        name: "Ray tracing High",
        about: "GI Higher, Ultra ray-tracing detail, ray-traced sun and lamp shadows. 16 GB.",
        series_s: false,
        options: &[],
        game: &[
            ("global_illumination_quality", "higher"),
            ("reflection_quality", "full"),
            ("bvh_quality", "ultra"),
            ("rt_directional_shadows", "full"),
            ("rt_local_shadows", "full"),
            ("directional_shadow_quality", "1536"),
            ("directional_screen_space_shadow_quality", "0"),
            ("local_shadow_quality", "low"),
        ],
    },
    Preset {
        name: "Ray tracing Ultra",
        about: "GI Ultra, Ultra+ ray-tracing detail, ray-traced sun and lamp shadows. 16 GB or more.",
        series_s: false,
        options: &[],
        game: &ULTRA,
    },
    Preset {
        name: "Ultra + Ray Reconstruction",
        about: "Ray tracing Ultra with DLSS Ray Reconstruction. NVIDIA RTX, 16 GB or more.",
        series_s: false,
        options: &[],
        game: &ULTRA_RR,
    },
    Preset {
        name: "Performance",
        about: "Lighter lighting, shadows and fog; DLSS at Performance.",
        series_s: false,
        options: &[],
        game: &[
            ("upscaler_mode", "performance"),
            ("global_illumination_quality", "low"),
            ("reflection_quality", "low"),
            ("ambient_lighting_quality", "low"),
            ("local_shadow_quality", "low"),
            ("volumetrics_raymarch_quality", "low"),
            ("volumetrics_lighting_quality", "low"),
        ],
    },
    Preset {
        name: "PS5 Pro",
        about: "Enhanced GI, Full reflections, Ultra BVH, DLSS Quality + Ray Reconstruction, High lamp/soft shadows, and unclamped volumetrics (12-16 GB+).",
        series_s: false,
        options: &[],
        game: &[
            ("ray_reconstruction", "on"),
            ("global_illumination_quality", "higher"),
            ("reflection_quality", "full"),
            ("bvh_quality", "ultra"),
            ("lighting_quality", "full"),
            ("local_shadow_quality", "high"),
            ("shadow_soft_shadows", "high"),
            ("directional_screen_space_shadow_quality", "1"),
            ("rt_directional_shadows", "low"),
            ("rt_local_shadows", "low"),
            ("volumetrics_raymarch_quality", "high"),
            ("volumetrics_lighting_quality", "high"),
            ("water_lighting_quality", "full"),
            ("hair_simulation_quality", "high"),
        ],
    },
    Preset {
        name: "12 GB card",
        about: "Series X, 3000 MB for textures.",
        series_s: false,
        options: &[("stream_budget", "3000")],
        game: &[],
    },
    Preset {
        name: "8 GB card",
        about: "Series S, with the memory for textures that fits the card.",
        series_s: true,
        options: &[],
        game: &[],
    },
    Preset {
        name: "6 GB card (low-end)",
        about: "Series S, 1500 MB for textures, coarser ones, DLSS at Performance.",
        series_s: true,
        options: &[("stream_budget", "1500")],
        game: &[("texture_detail", "2 levels down"), ("upscaler_mode", "performance")],
    },
];

const ULTRA: [(&str, &str); 8] = [
    ("global_illumination_quality", "ultra"),
    ("reflection_quality", "full"),
    ("bvh_quality", "ultra+"),
    ("rt_directional_shadows", "full"),
    ("rt_local_shadows", "full"),
    ("directional_shadow_quality", "1536"),
    ("directional_screen_space_shadow_quality", "0"),
    ("local_shadow_quality", "low"),
];

const ULTRA_RR: [(&str, &str); 9] = {
    let mut all = [("ray_reconstruction", "on"); 9];
    let mut i = 0;
    while i < ULTRA.len() {
        all[i] = ULTRA[i];
        i += 1;
    }
    all
};

/// options.ini's keys a preset sets.
pub const OPTIONS: &[&str] = &["stream_budget"];

/// settings.ini's keys a preset sets.
pub const GAME: &[&str] = &[
    "ray_reconstruction", "global_illumination_quality", "reflection_quality", "bvh_quality", "ambient_lighting_quality",
    "lighting_quality", "rt_directional_shadows", "rt_local_shadows", "directional_shadow_quality", "local_shadow_quality",
    "shadow_soft_shadows", "directional_screen_space_shadow_quality", "volumetrics_raymarch_quality",
    "volumetrics_lighting_quality", "water_lighting_quality",
    "hair_simulation_quality", "texture_detail", "upscaler_mode",
];

/// The preset for a card with `vram_mb` of its own memory; none when it is not known.
pub fn for_card(vram_mb: u64) -> Option<usize> {
    // (a 16 GB card says a little under 16 GiB)
    let name = match vram_mb {
        0 => return None,
        15_000.. => "Series X",
        11_000.. => "12 GB card",
        7_500.. => "8 GB card",
        _ => "6 GB card (low-end)",
    };
    PRESETS.iter().position(|p| p.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_set_only_what_they_manage_to_values_that_are_taken() {
        for p in PRESETS {
            for (k, v) in p.options {
                assert!(OPTIONS.contains(k), "{}: {k} is not managed", p.name);
                assert!(crate::ini::check(k, v).is_none(), "{}: {k} = {v}", p.name);
            }
            for (k, v) in p.game {
                assert!(GAME.contains(k), "{}: {k} is not managed", p.name);
                assert_eq!(crate::game::words(k, v).as_deref(), Some(*v), "{}: {k} = {v}", p.name);
                // (What a preset names is not what the setting is anyway: another preset would look the same.)
                assert_ne!(crate::game::usual(k), Some(*v), "{}: {k} = {v}", p.name);
            }
        }
        assert!(OPTIONS.iter().all(|k| crate::ini::extra(k).is_some()));
        for k in GAME {
            assert!(crate::game::ROWS.iter().any(|r| r.key == *k), "{k} has no row");
            assert!(PRESETS.iter().any(|p| p.game.iter().any(|g| g.0 == *k)), "{k}: no preset names it");
        }
        assert_eq!(for_card(24_564).map(|i| PRESETS[i].name), Some("Series X"));
        assert_eq!(for_card(16_303).map(|i| PRESETS[i].name), Some("Series X"));
        assert_eq!(for_card(12_282).map(|i| PRESETS[i].name), Some("12 GB card"));
        assert_eq!(for_card(10_240).map(|i| PRESETS[i].name), Some("8 GB card"));
        assert_eq!(for_card(8_188).map(|i| PRESETS[i].name), Some("8 GB card"));
        assert_eq!(for_card(6_144).map(|i| PRESETS[i].name), Some("6 GB card (low-end)"));
        assert_eq!(for_card(0), None);
    }
}
