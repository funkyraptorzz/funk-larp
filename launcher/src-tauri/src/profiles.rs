//! One-click graphics profiles. Each sets the console profile, upscaling,
//! frame generation, textures, distances and post-processing together, and
//! leaves the player's resolution, FPS cap and HDR alone. NVIDIA cards get
//! DLSS, Reflex and the MFG-Unlocker; AMD and Intel cards get FSR.

use std::collections::BTreeMap;

use serde::Serialize;

/// The post-processing a profile asks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Post {
    /// Motion blur, depth of field, vignettes and heat haze all off.
    AllOff,
    /// Motion blur and depth of field off, the rest as the game has them.
    BlurOff,
    /// Everything as the game has it.
    Default,
}

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    pub id: &'static str,
    pub label: &'static str,
    pub tag: &'static str,
    pub console: &'static str,
    /// `upscaler_mode`: native, quality, balanced or performance.
    mode: &'static str,
    frame_gen: bool,
    texture: &'static str,
    draw: &'static str,
    crowds: &'static str,
    traffic: &'static str,
    post: Post,
    ray_reconstruction_off: bool,
    extra: &'static [(&'static str, &'static str)],
}

pub const PROFILES: &[Profile] = &[
    Profile {
        id: "max_fps",
        label: "Max FPS",
        tag: "Reddit Performance",
        console: "series-s",
        mode: "performance",
        frame_gen: true,
        texture: "1 level down",
        draw: "80%",
        crowds: "65%",
        traffic: "65%",
        post: Post::AllOff,
        ray_reconstruction_off: false,
        extra: &[],
    },
    Profile {
        id: "smooth_60",
        label: "Smooth 60",
        tag: "Recommended",
        console: "series-s",
        mode: "quality",
        frame_gen: true,
        texture: "full",
        draw: "100%",
        crowds: "100%",
        traffic: "100%",
        post: Post::BlurOff,
        ray_reconstruction_off: false,
        extra: &[],
    },
    Profile {
        id: "balanced_plus",
        label: "Balanced",
        tag: "Console+",
        console: "series-x",
        mode: "quality",
        frame_gen: false,
        texture: "full",
        draw: "100%",
        crowds: "100%",
        traffic: "100%",
        post: Post::Default,
        ray_reconstruction_off: false,
        extra: &[],
    },
    Profile {
        id: "visual",
        label: "Visual Quality",
        tag: "Native / DLAA",
        console: "series-x",
        mode: "native",
        frame_gen: false,
        texture: "full",
        draw: "125%",
        crowds: "100%",
        traffic: "100%",
        post: Post::Default,
        ray_reconstruction_off: false,
        extra: &[],
    },
    Profile {
        id: "vram_8gb",
        label: "8 GB VRAM Safe",
        tag: "Low memory",
        console: "series-s",
        mode: "balanced",
        frame_gen: false,
        texture: "1 level down",
        draw: "80%",
        crowds: "75%",
        traffic: "75%",
        post: Post::Default,
        ray_reconstruction_off: true,
        extra: &[],
    },
    Profile {
        id: "ps5_pro",
        label: "PS5 Pro",
        tag: "12-16 GB VRAM",
        console: "series-x",
        mode: "quality",
        frame_gen: true,
        texture: "full",
        draw: "100%",
        crowds: "100%",
        traffic: "100%",
        post: Post::Default,
        ray_reconstruction_off: false,
        extra: &[
            ("aniso_16", "on"),
            ("rt_ultra", "crisp"),
            ("vrs_enabled", "off"),
            ("async_compute_enabled", "off"),
            ("bvh_quality", "ultra"),
            ("vehicle_texture_limit", "ultra"),
            ("lighting_quality", "high"),
            ("global_illumination_quality", "high"),
            ("reflection_quality", "high"),
            ("mirror_quality", "high"),
            ("particle_quality", "high"),
            ("subsurface_scatter_quality", "high"),
            ("tessellation", "high"),
            ("texture_quality", "high"),
            ("water_quality", "high"),
            ("decal_quality", "high"),
            ("deepsurface_quality", "high"),
            ("fur_display_quality", "high"),
            ("hair_gpu_memory_budget", "high"),
            ("hair_simulation_quality", "high"),
            ("pom_quality", "high"),
            ("directional_shadow_quality", "high"),
            ("local_shadow_quality", "high"),
            ("shadow_soft_shadows", "high"),
            ("shadow_alpha_shadow_quality", "full"),
            ("shadow_grass_shadows", "high"),
            ("people_texture_limit", "ultra"),
            ("people_props_texture_limit", "ultra"),
            ("water_lighting_quality", "high"),
            ("water_simulation_quality", "high"),
            ("water_surface_wave_sim_quality", "high"),
            ("volumetrics_quality", "medium"),
            ("volumetrics_lighting_quality", "medium"),
            ("texture_streaming_quality", "high"),
            ("weapon_texture_limit", "high"),
            ("timecycle_quality", "medium"),
            ("rt_directional_shadows", "low"),
            ("tree_tessellation_enabled", "off"),
            ("rt_lod_light_shadows", "on"),
            ("rt_dynamic_shadows", "on"),
            ("shadow_alpha_tinted_shadows", "on"),
            ("shadow_long_shadows", "on"),
            ("shadow_particle_shadows", "on"),
            ("volumetrics_raymarch_resolution_unclamped", "on"),
        ],
    },
    Profile {
        id: "pc_high_plus",
        label: "PC High+",
        tag: "1440p / 4K",
        console: "series-x",
        mode: "quality",
        frame_gen: false,
        texture: "full",
        draw: "125%",
        crowds: "100%",
        traffic: "100%",
        post: Post::Default,
        ray_reconstruction_off: false,
        extra: &[
            ("aniso_16", "on"),
            ("rt_local_shadows", "full"),
            ("rt_directional_shadows", "full"),
            ("rt_ultra", "crisp"),
            ("stream_budget", "4096"),
            ("kept_mips_mb", "1024"),
        ],
    },
    Profile {
        id: "pc_ultra",
        label: "PC Ultra",
        tag: "Enthusiast",
        console: "series-x",
        mode: "quality",
        frame_gen: false,
        texture: "full",
        draw: "125%",
        crowds: "100%",
        traffic: "100%",
        post: Post::Default,
        ray_reconstruction_off: false,
        extra: &[
            ("aniso_16", "on"),
            ("rt_local_shadows", "full"),
            ("rt_directional_shadows", "full"),
            ("rt_ultra", "crisp"),
            ("stream_budget", "5000"),
            ("kept_mips_mb", "1024"),
        ],
    },
    Profile {
        id: "pc_extreme",
        label: "PC Extreme",
        tag: "24 GB+ VRAM",
        console: "series-x",
        mode: "native",
        frame_gen: false,
        texture: "full",
        draw: "125%",
        crowds: "100%",
        traffic: "100%",
        post: Post::Default,
        ray_reconstruction_off: false,
        extra: &[
            ("aniso_16", "on"),
            ("rt_local_shadows", "full"),
            ("rt_directional_shadows", "full"),
            ("rt_ultra", "max"),
            ("stream_budget", "6236"),
            ("kept_mips_mb", "2048"),
        ],
    },
];

pub fn find(id: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.id == id)
}

impl Profile {
    /// Every key the profile writes, for this vendor.
    pub fn changes(&self, nvidia: bool) -> Vec<(&'static str, &'static str)> {
        let upscaler = if nvidia { "dlss" } else { "fsr" };
        let mut out = vec![
            ("upscaler", upscaler),
            ("upscaler_mode", self.mode),
            ("frame_generation", if self.frame_gen { "2x" } else { "off" }),
            ("texture_detail", self.texture),
            ("draw_scale", self.draw),
            ("crowd_density", self.crowds),
            ("traffic_density", self.traffic),
            ("ray_reconstruction", if self.ray_reconstruction_off {
                "off"
            } else if nvidia && matches!(self.id, "ps5_pro" | "pc_high_plus" | "pc_ultra") {
                "on"
            } else {
                "default"
            }),
            ("rr_raw", if nvidia && matches!(self.id, "ps5_pro" | "pc_high_plus" | "pc_ultra") { "on" } else { "default" }),
        ];
        if self.frame_gen {
            out.push(("frame_generator", upscaler));
        }
        if nvidia {
            out.push(("reflex", "on"));
            if self.frame_gen {
                // The default path is the bundled MFG-Unlocker (mfg\MFGUnlocker.dll).
                out.push(("mfg_dll", "default"));
            }
        }
        let (blur, dof, rest) = match self.post {
            Post::AllOff => (true, true, true),
            Post::BlurOff => (true, true, false),
            Post::Default => (false, false, false),
        };
        out.push(("motion_blur", if blur { "off" } else { "default" }));
        out.push(("no_dof", if dof { "on" } else { "off" }));
        out.push(("no_vignette", if rest { "on" } else { "off" }));
        out.push(("no_aim_vignette", if rest { "on" } else { "off" }));
        out.push(("heat_haze", if rest { "off" } else { "default" }));
        // Reset the tunables used by the PC tiers when switching to any other
        // profile, so applying a profile always replaces the previous tier.
        out.extend([
            ("aniso_16", "on"),
            ("rt_ultra", "off"),
            ("rt_local_shadows", "low"),
            ("stream_budget", "default"),
            ("kept_mips_mb", "default"),
        ].into_iter().filter(|(key, _)| !self.extra.iter().any(|(extra_key, _)| extra_key == key)));
        out.extend_from_slice(self.extra);
        out
    }

    /// One line a player can read: what the profile sets on this vendor.
    pub fn summary(&self, nvidia: bool) -> String {
        let console = if self.console == "series-s" { "Series S" } else { "Series X" };
        let upscale = match (nvidia, self.mode) {
            (true, "native") => "DLAA".to_owned(),
            (false, "native") => "FSR Native AA".to_owned(),
            (true, mode) => format!("DLSS {}", title(mode)),
            (false, mode) => format!("FSR {}", title(mode)),
        };
        let mut parts = vec![console.to_owned(), upscale];
        parts.push(if self.frame_gen { "2× Frame Gen".into() } else { "Frame Gen off".into() });
        if nvidia {
            parts.push(if self.frame_gen { "Reflex + MFG-Unlocker".into() } else { "Reflex".into() });
        }
        parts.push(if self.texture == "full" { "Full textures".into() } else { "Textures −1".into() });
        parts.push(format!("Draw {}", self.draw));
        parts.push(if self.crowds == self.traffic {
            format!("Crowds & traffic {}", self.crowds)
        } else {
            format!("Crowds {} · Traffic {}", self.crowds, self.traffic)
        });
        if self.ray_reconstruction_off {
            parts.push("Ray Reconstruction off".into());
        }
        parts.push(
            match self.post {
                Post::AllOff => "Blur, DoF, vignettes & heat haze off",
                Post::BlurOff => "Motion blur & DoF off",
                Post::Default => "Post-processing default",
            }
            .into(),
        );
        parts.join(" · ")
    }
}

fn title(mode: &str) -> String {
    let mut c = mode.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// Whether two values of a key mean the same thing to the game.
fn same(key: &str, want: &str, now: Option<&str>) -> bool {
    let now = now.unwrap_or("default");
    now == want
        || (key == "texture_detail" && want == "full" && now == "default")
        || (matches!(key, "draw_scale" | "crowd_density" | "traffic_density") && want == "100%" && now == "default")
}

/// The profile whose console and every value (except `skip`, the keys this
/// build does not have) match, else `custom`.
pub fn detect(values: &BTreeMap<String, String>, console: &str, nvidia: bool, skip: &[&str]) -> &'static str {
    PROFILES
        .iter()
        .filter(|p| {
            p.console == console
                && p.changes(nvidia)
                    .iter()
                    .filter(|(k, _)| !skip.contains(k))
                    .all(|(k, v)| same(k, v, values.get(*k).map(String::as_str)))
        })
        .max_by_key(|p| p.extra.len())
        .map_or("custom", |p| p.id)
}

#[derive(Serialize)]
pub struct View {
    pub id: &'static str,
    pub label: &'static str,
    pub tag: &'static str,
    pub summary: String,
}

pub fn views(nvidia: bool) -> Vec<View> {
    PROFILES
        .iter()
        .map(|p| View {
            id: p.id,
            label: p.label,
            tag: p.tag,
            summary: p.summary(nvidia),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{self, Files};
    use crate::testutil::TempDir;

    const KEPT: [&str; 3] = ["resolution", "frame_rate", "hdr"];

    #[test]
    fn every_value_is_one_the_settings_accept_and_user_choices_are_kept() {
        for p in PROFILES {
            for nvidia in [true, false] {
                for (k, v) in p.changes(nvidia) {
                    let f = config::field(k).unwrap_or_else(|| panic!("{k} is not a setting"));
                    assert!(config::accepts(f, v), "{}: {k} = {v}", p.id);
                    assert!(!KEPT.contains(&k), "{} would change {k}", p.id);
                }
            }
        }
    }

    #[test]
    fn nvidia_gets_dlss_reflex_and_mfg_and_others_get_fsr() {
        let max = find("max_fps").unwrap();
        let nv = max.changes(true);
        assert!(nv.contains(&("upscaler", "dlss")) && nv.contains(&("frame_generator", "dlss")));
        assert!(nv.contains(&("reflex", "on")) && nv.contains(&("mfg_dll", "default")));
        let amd = max.changes(false);
        assert!(amd.contains(&("upscaler", "fsr")) && amd.contains(&("frame_generator", "fsr")));
        assert!(!amd.iter().any(|(k, _)| matches!(*k, "reflex" | "mfg_dll")));
        assert!(max.summary(true).starts_with("Series S · DLSS Performance · 2× Frame Gen · Reflex"));
        assert!(find("visual").unwrap().summary(false).contains("FSR Native AA"));
        assert!(find("vram_8gb").unwrap().changes(true).contains(&("ray_reconstruction", "off")));
    }

    #[test]
    fn each_profile_is_detected_after_it_is_applied_and_keeps_resolution() {
        let dir = TempDir::new("profiles");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        std::fs::write(&files.options, "resolution = 3440x1440\nframe_rate = 40\nhdr = on\n").unwrap();
        let defaults = BTreeMap::new();
        for nvidia in [true, false] {
            for p in PROFILES {
                let changes: Vec<_> = p.changes(nvidia).iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                files.apply(&changes, &defaults, |_| dir.path().join("b")).unwrap();
                let values = files.values(&defaults).unwrap();
                assert_eq!(detect(&values, p.console, nvidia, &[]), p.id, "nvidia={nvidia}");
                let other = if p.console == "series-s" { "series-x" } else { "series-s" };
                assert_eq!(detect(&values, other, nvidia, &[]), "custom");
                assert_eq!(
                    (values["resolution"].as_str(), values["frame_rate"].as_str(), values["hdr"].as_str()),
                    ("3440x1440", "40", "on")
                );
            }
        }
    }

    /// Profile keys the engine reads only from the launch script's
    /// environment: they have no `settings.ini` entry and no F10 control.
    const ENV_ONLY: [&str; 8] = [
        "mfg_dll", "no_dof", "no_vignette", "no_aim_vignette", "aniso_16", "rt_ultra",
        "stream_budget", "kept_mips_mb",
    ];

    #[test]
    fn profiles_leave_every_f10_setting_editable_in_game() {
        let dir = TempDir::new("profiles-f10");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        for nvidia in [true, false] {
            for p in PROFILES {
                let changes: Vec<_> = p.changes(nvidia).iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
                files.apply(&changes, &BTreeMap::new(), |_| dir.path().join("b")).unwrap();
                let options = config::Ini::load(&files.options).unwrap();
                for (k, _) in p.changes(nvidia) {
                    let f = config::field(k).unwrap();
                    if ENV_ONLY.contains(&k) {
                        assert_eq!(f.file, config::FileKind::Options, "{k}");
                    } else {
                        // In settings.ini, so the launch script sets no LARP_* variable for it.
                        assert_eq!(f.file, config::FileKind::Settings, "{} writes {k} to options.ini", p.id);
                        assert_eq!(options.get(k), None, "{k}");
                    }
                }
            }
        }
    }

    #[test]
    fn keys_a_build_lacks_are_skipped_when_detecting() {
        let p = find("smooth_60").unwrap();
        let mut values: BTreeMap<String, String> =
            p.changes(true).iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        values.insert("draw_scale".into(), "50%".into());
        assert_eq!(detect(&values, "series-s", true, &[]), "custom");
        assert_eq!(detect(&values, "series-s", true, &["draw_scale"]), "smooth_60");
    }
}
