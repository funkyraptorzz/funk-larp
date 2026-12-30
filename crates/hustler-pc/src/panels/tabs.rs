//! Which of the menu's pages an option is on, after Fidelity's menu: ours by name, the engine's own by what they are about. A page without any is not there.
use larp_game::settings::{Page, Setting};

/// Each page: the key of its name, its name, and the options that are on it by name, in this order.
pub(super) const TABS: [(&str, &str, &[&str]); 10] = [
    (
        "look.tab.display",
        "Display",
        &[
            "display_mode",
            "resolution",
            "hdr",
            "hdr_interface_white",
            "hdr_brightest",
            "frame_rate",
            "sync_interval",
            "gamma",
            "exposure",
            "first_person",
            "fov_first_on_foot",
            "fov_first_vehicle",
            "vignette",
            "dark_edges",
            "aim_vignette",
            "depth_of_field",
            "language",
        ],
    ),
    (
        "look.tab.hud",
        "HUD and stats",
        &[
            "hud_placement",
            "hud_scale",
            "perf_overlay",
            "panel_corner",
            "panel_scale",
            "panel_opacity",
            "panel_color",
            "panel_small_detail",
            "menu_text",
            "menu_see",
        ],
    ),
    (
        "look.tab.upscaling",
        "Upscaling",
        &[
            "upscaler",
            "upscaler_mode",
            "dlss_preset",
            "ray_reconstruction",
            "upscaler_sharpening",
            "upscaler_sharpener",
            "neural_rendering",
            "neural_rendering_scale",
            "scaling_mode",
            "taa",
            "texture_sharpness",
            "texture_detail",
        ],
    ),
    (
        "look.tab.frames",
        "Frames",
        &["frame_generation", "frame_generator", "mfg_unlocker", "reflex", "frame_warp", "async_compute", "motion_blur", "motion_blur_limit", "motion_blur_scale"],
    ),
    ("look.tab.quality", "Quality", &["draw_scale", "crowd_density", "traffic_density"]),
    ("look.tab.shadows", "Shadows", &[]),
    ("look.tab.textures", "Textures", &[]),
    ("look.tab.water", "Water and volumetrics", &[]),
    (
        "look.tab.enhancements",
        "Enhancements",
        &[
            "no_yellow_tint",
            "heat_haze",
            "color_filter",
            "color_filter_strength",
            "nofilter_vignette",
            "nofilter_color",
            "nofilter_grain",
            "nofilter_lens",
            "no_letterbox",
            "night_lights",
            "smooth_steering",
            "gyro_aim",
            "gyro_sensitivity",
        ],
    ),
    (
        "look.tab.controller",
        "Controller",
        &["ds_haptics", "haptics_gain", "ds_speaker", "ds_triggers", "ds_trigger_strength", "ds_lightbar", "ds_touchpad", "pad_view_first_person"],
    ),
];
const QUALITY: usize = 4;
const SHADOWS: usize = 5;
const TEXTURES: usize = 6;
const WATER: usize = 7;

/// The page an option is on, and its place there.
pub(super) fn place(of: &Setting) -> (usize, usize) {
    let by_name = TABS.iter().enumerate().find_map(|(tab, (.., keys))| Some((tab, keys.iter().position(|&key| key == of.key)?)));
    let key = of.key;
    let about = |words: &[&str]| words.iter().any(|&word| key.contains(word));
    by_name.unwrap_or(match of.page {
        // (One that is not in the lists yet is at the end of the first page.)
        Page::Picture => (0, usize::MAX),
        _ if key.contains("shadow") || key.starts_with("rt_") => (SHADOWS, usize::MAX),
        _ if key.starts_with("water") || key.starts_with("volumetrics") => (WATER, usize::MAX),
        _ if about(&["tex_", "lod", "texture", "mip", "cull", "decoration", "detail_distance"]) => (TEXTURES, usize::MAX),
        _ => (QUALITY, usize::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_game::settings::SETTINGS;

    #[test]
    fn every_option_has_a_page() {
        let on = |key: &str| TABS[place(SETTINGS.iter().find(|s| s.key == key).unwrap()).0].1;
        for (key, tab) in [
            ("language", "Display"),
            ("no_letterbox", "Enhancements"),
            ("no_yellow_tint", "Enhancements"),
            ("color_filter", "Enhancements"),
            ("smooth_steering", "Enhancements"),
            ("gyro_aim", "Enhancements"),
            ("menu_text", "HUD and stats"),
            ("reflex", "Frames"),
            ("upscaler_mode", "Upscaling"),
            ("global_illumination_quality", "Quality"),
            ("draw_scale", "Quality"),
            ("night_lights", "Enhancements"),
            ("rt_directional_shadows", "Shadows"),
            ("world_height_shadow_quality", "Shadows"),
            ("object_detail_distance", "Textures"),
            ("small_cull_threshold", "Textures"),
            ("vehicle_lod_bias", "Textures"),
            ("water_lighting_quality", "Water and volumetrics"),
            ("volumetrics_raymarch_quality", "Water and volumetrics"),
        ] {
            assert_eq!(on(key), tab, "{key}");
        }
        // No name is there twice, for it would be on the first of two pages.
        let mut names: Vec<_> = TABS.iter().flat_map(|(.., keys)| *keys).collect();
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all);
    }
}
