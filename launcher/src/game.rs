//! The game's settings (settings.ini in the player's data folder, the F10 menu's file) as the launcher shows them. What
//! there is, the values, what a setting is without the player and the switch that stands for it are the program's own
//! table, `crates\larp-game\src\settings.rs`, compiled in here: the two can not say different things. Here are the names
//! and the short lines of the settings that have a row, and how the program reads a value.

use real::{Controller, Page, SETTINGS, Setting, Target};

#[path = "../../crates/larp-game/src/settings.rs"]
#[allow(dead_code)]
pub mod real;

pub use real::{WITH_FULL, renamed_key};

/// A setting with a row of its own.
pub struct Named {
    pub key: &'static str,
    pub label: &'static str,
    pub about: &'static str,
}

const fn n(key: &'static str, label: &'static str, about: &'static str) -> Named {
    Named { key, label, about }
}

pub const ROWS: &[Named] = &[
    // DISPLAY
    n("resolution", "Resolution", "The size the game's picture is made at."),
    n("display_mode", "Display mode", "Borderless covers the whole display. Alt+Enter switches in the game."),
    n("frame_rate", "Frame rate", "The most real frames a second; frame generation comes on top."),
    n("hdr", "HDR", "HDR10 output. HDR must be on in Windows for the display."),
    n("hdr_interface_white", "HUD and menu brightness", "With HDR on: the HUD's brightness."),
    n("hdr_brightest", "Display peak", "With HDR on: the screen's brightest."),
    n("exposure", "Exposure", "Makes the whole picture darker or brighter."),
    n("gamma", "Gamma", "The picture's gamma. 15 is the console's."),
    n("vignette", "Vignette", "Dark corners. Off removes them."),
    n("aim_vignette", "Vignette while aiming", "Darker corners while aiming or moving fast."),
    n("dark_edges", "Dark edges", "The dark gradient at the screen's edges."),
    n("heat_haze", "Heat haze", "The shimmer over hot ground."),
    n("no_yellow_tint", "No yellow tint", "Removes the yellow-green summer haze on hot clear days; keeps rain and storms natural."),
    n("color_filter", "Color filter", "Live Leonida color look (11 custom presets)."),
    n("color_filter_strength", "Color filter strength", "Blend strength of the active color filter (10% to 100%)."),
    n("smooth_steering", "Smooth steering", "Gentler non-linear left-stick steering curve in vehicles."),
    n("gyro_aim", "DualSense gyro aim", "Aim with the DualSense 6-axis motion sensor while holding L2 on foot."),
    n("gyro_sensitivity", "Gyro aim sensitivity", "Sensitivity multiplier for DualSense gyro aiming."),
    n("nofilter_vignette", "No filter: vignette", "Removes the game's timecycle vignette and dark edges."),
    n("nofilter_color", "No filter: colour filter", "Removes the warm yellow/green colour tint."),
    n("nofilter_grain", "No filter: film grain", "Removes timecycle film grain."),
    n("nofilter_lens", "No filter: lens effects", "Removes chromatic aberration and lens distortion."),
    n("depth_of_field", "Depth of field", "Blur of what the camera is not focused on."),
    n("no_letterbox", "No letterbox in cutscenes", "On: no black bars above and below cutscenes. Off by default."),
    n("motion_blur", "Motion blur", "The game's motion blur."),
    n("motion_blur_scale", "Motion blur strength", "1 is the console's."),
    n("hud_placement", "HUD placement", "Where the radar sits on an ultrawide screen."),
    n("hud_scale", "HUD scale", "The radar's size on an ultrawide screen."),
    n("perf_overlay", "Performance panel at start", "F9 changes it in the game."),
    n("panel_scale", "Panel size", "The size of the performance panel."),
    n("panel_corner", "Panel corner", "Where the performance panel sits."),
    // UPSCALING
    n("upscaler", "Upscaler", "What makes the full picture from a smaller one."),
    n("upscaler_mode", "Upscaler quality", "The size the game renders at before upscaling."),
    n("dlss_preset", "DLSS preset", "The DLSS model used."),
    n("neural_rendering", "DLSS 5 Neural Rendering", "Runs NVIDIA DLSS 5 Neural Rendering (nvngx_dlssnr.dll) on the 3D scene before HUD and Frame Generation."),
    n("neural_rendering_scale", "Neural Rendering scale", "Working resolution scale for DLSS 5 Neural Rendering (100% sharpest, 75% or 50% faster)."),
    n("upscaler_sharpening", "Sharpening", "Sharpens the upscaled picture."),
    n("texture_sharpness", "Texture sharpness", "Softer textures under DLSS, against dark lines on clothes."),
    n("frame_generation", "Frame generation", "Pictures generated between the game's frames."),
    n("frame_generator", "Frame generator", "What generates them: NVIDIA DLSS, Skodar's way of it, or Intel XeSS."),
    n("mfg_unlocker", "MFG Unlocker", "3x to 6x on RTX 40 cards. Changes NVIDIA's library in memory."),
    n("reflex", "NVIDIA Reflex", "Lowers the delay from input to picture."),
    n("frame_warp", "Reflex 2 Frame Warp", "Warps each HUDless 3D frame to your latest aim right before display. Needs nvngx_latewarp.dll."),
    n("frame_warp_reach", "Frame Warp reach", "Degrees Frame Warp may turn a frame (1.9 keeps NGX's cleanest kernel)."),
    // RAY TRACING
    n("ray_reconstruction", "Ray Reconstruction", "NVIDIA's AI denoiser for ray tracing. RTX cards; experimental."),
    n("global_illumination_quality", "Global illumination", "Bounced light, and the reflections with it. Higher is Ultra with a quarter of its probes: most of the look for much less work."),
    n("reflection_quality", "Reflections", "Quality of reflections. The game treats every level above Low the same."),
    n("bvh_quality", "Ray-tracing detail", "How detailed the world is to the rays, in shadows and reflections. Ultra+ is above the game's own Ultra."),
    n("ambient_lighting_quality", "Ambient lighting", "Quality of the light in shade. The console uses Medium."),
    n("lighting_quality", "Direct lighting", "Quality of the lights themselves. The game treats every level above Low the same."),
    n("mirror_quality", "Mirrors", "Quality of mirror reflections."),
    n("rt_directional_shadows", "Ray-traced sun shadows", "Full also sets Sun shadow map to 1536, screen-space shadows to 0. Turned down again, they go back."),
    n("rt_local_shadows", "Ray-traced lamp shadows", "Full also sets Lamp shadow maps to Low. For street lights and other lamps. Turned down again, they go back."),
    n("rt_dynamic_shadows", "Moving objects in ray-traced shadows", "Ray-traced shadows of people and vehicles as they move."),
    n("rt_lod_light_shadows", "Distant lights in ray-traced shadows", "Ray-traced shadows of lights far away."),
    // GRAPHICS
    n("directional_shadow_quality", "Sun shadow map", "Size of the sun's shadow map. Full ray-traced sun shadows set it to 1536."),
    n("local_shadow_quality", "Lamp shadow maps", "Quality of the shadow maps of lamps. Full ray-traced lamp shadows set it to Low."),
    n("directional_screen_space_shadow_quality", "Sun screen-space shadows", "Strength of the sun's small contact shadows. Full ray-traced sun shadows set it to 0."),
    n("shadow_soft_shadows", "Soft shadows", "Quality of the soft edges of shadows."),
    n("shadow_grass_shadows", "Grass shadows", "Shadows of grass. The game treats every level above Low the same."),
    n("tree_quality", "Trees", "How far trees keep their detailed models."),
    n("object_detail_distance", "Object distance", "How far objects keep their detail: a factor on every distance."),
    n("texture_distance_all", "Texture distance", "How far textures keep their detail: a factor on every distance. More takes more graphics memory."),
    n("texture_streaming_quality", "Texture streaming", "Quality of texture streaming."),
    n("night_lights", "Nightlight Fix", "crsN's lit windows and street lamps at night, near and far. Off by default."),
    n("vehicle_hd_count", "Detailed vehicles", "How many vehicles are in full detail at once."),
    n("tessellation", "Tessellation", "Extra shape on nearby surfaces."),
    n("volumetrics_raymarch_quality", "Fog and light shafts", "How finely fog and light shafts are traced. The console uses Medium."),
    n("volumetrics_lighting_quality", "Lighting in fog", "Quality of the light inside fog."),
    n("particle_quality", "Particles", "Quality of smoke, sparks and dust."),
    n("particle_lighting_quality", "Lighting on particles", "Quality of the light on smoke, sparks and dust. The console uses Low."),
    n("subsurface_scatter_quality", "Skin lighting", "Light inside skin."),
    n("hair_simulation_quality", "Hair movement", "Quality of the hair simulation."),
    n("water_lighting_quality", "Water lighting", "Quality of the light on water. The game treats every level above Low the same."),
    n("water_simulation_quality", "Water movement", "Quality of the water simulation."),
    n("water_tessellation_quality", "Water surface detail", "How finely the water's surface is shaped."),
    // PERFORMANCE
    n("texture_detail", "Texture detail", "Coarser textures take less graphics memory."),
    n("draw_scale", "Draw distance", "How far objects and grass are drawn. Less takes less of the processor."),
    n("crowd_density", "People", "How many people are in the streets."),
    n("traffic_density", "Traffic", "How many vehicles are on the roads."),
    n("async_compute", "Async compute", "A second GPU queue. On uses 5 recording threads, not 8."),
    // CONTROLLER
    n("ds_triggers", "Adaptive triggers", "A DualSense's adaptive triggers."),
    n("ds_trigger_strength", "Trigger resistance", "How hard the triggers push back."),
    n("ds_haptics", "DualSense haptics", "Fine vibration from a DualSense."),
    n("haptics_gain", "Haptics strength", "How strong the vibration is."),
    n("ds_speaker", "DualSense speaker", "The phone and the police radio, on the controller."),
    n("ds_lightbar", "Light bar", "The light bar's colour."),
    n("ds_touchpad", "Touchpad", "The map, swipes and clicks."),
    n("pad_view_first_person", "Hold touchpad / View for first person", "Hold touchpad click (or View) for 0.5 s to toggle first person."),
    // GAME
    n("first_person", "First person", "The view from the character's eyes. F7 switches it."),
    n("fov_first_on_foot", "First-person FOV (on foot)", "Degrees from side to side at 16:9 on foot."),
    n("fov_first_vehicle", "First-person FOV (vehicle)", "Degrees from side to side at 16:9 in a vehicle."),
    n("language", "Language of the F10 menu", "The language of the F10 menu and the performance panel."),
];

/// Settings that are never shown: what they do here is nothing, or not what they are called.
const HIDDEN: &[&str] = &["upscaler_sharpener", "sync_interval", "scaling_mode"];

/// The highest frame-rate cap the program takes: no cap.
pub const FPS_MAX: u32 = 1000;

/// What the game's frame rate is when nobody says one.
const FPS_USUAL: &str = "120";

/// The program's own entry for `key`.
pub fn setting(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.key == key)
}

/// The settings without a row that the player may have changed all the same, in the menu's order.
pub fn others() -> impl Iterator<Item = &'static Setting> {
    SETTINGS.iter().filter(|s| s.page != Page::Unread && !s.ini_only() && !HIDDEN.contains(&s.key) && ROWS.iter().all(|r| r.key != s.key))
}

/// What `key` is when nothing is chosen, if that is known and a value of it. (A field of view of the game's own and the
/// language of Windows are not: nothing is written for them.)
pub fn usual(key: &str) -> Option<&'static str> {
    if key == "frame_rate" {
        return Some(FPS_USUAL);
    }
    setting(key)?.target.layer_default().filter(|usual| words(key, usual).is_some())
}

/// The values offered for `key`, in the order of a list or a slider: `default` first if what it is then is not one of them.
pub fn values(key: &str) -> Vec<&'static str> {
    let Some(of) = setting(key) else { return Vec::new() };
    let mut all: Vec<_> = of.choices.iter().map(|c| c.text).collect();
    // (More of them than a list has room for.)
    match key {
        "gamma" => all.retain(|v| ["5", "8", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20", "22", "25"].contains(v)),
        "fov_first_on_foot" | "fov_first_vehicle" => all.retain(|v| v.ends_with(['0', '5'])),
        "resolution" => all.reverse(),
        _ => {}
    }
    if usual(key).is_none_or(|usual| !all.contains(&usual)) {
        all.insert(0, "default");
    }
    all
}

fn number(text: &str, least: f64, most: f64) -> Option<f64> {
    text.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(least, most))
}

/// "75%", "0.75".
fn part(text: &str, from: f64, to: f64) -> Option<f64> {
    let part = match text.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f64>().ok()? / 100.0,
        None => text.parse().ok()?,
    };
    (from..=to).contains(&part).then_some(part)
}

/// How settings.ini says what somebody means with `text` for `key` (a line of that file, a switch's value, an old
/// option's), by the program's own rules (`crates\hustler-pc\src\settings\mod.rs`, `choice` and `meant`); none: the program
/// would leave it out.
pub fn words(key: &str, text: &str) -> Option<String> {
    let of = setting(key).filter(|s| s.page != Page::Unread)?;
    let text = text.trim();
    if text.eq_ignore_ascii_case("default") {
        return Some("default".into());
    }
    let pick = |i: usize| Some(of.choices[i].text.to_owned());
    if let Some(i) = of.choice_named(text) {
        return pick(i);
    }
    let word = text.to_ascii_lowercase();
    let plain = |n: f64| (n * 10_000.0).round() / 10_000.0;
    let free = match of.target {
        Target::Field { .. } if key == "frame_rate" => text.parse::<u32>().ok().filter(|n| (1..=FPS_MAX).contains(n)).map(f64::from),
        Target::DrawScale => part(text, 0.2, 1.5),
        Target::CrowdDensity | Target::TrafficDensity => part(text, 0.0, 1.5),
        Target::PanelScale => part(text, 0.25, 4.0),
        Target::HdrWhite => number(text, 40.0, 1000.0),
        Target::HdrBrightest => number(text, 200.0, 10_000.0),
        Target::Exposure => number(text, -2.0, 2.0),
        Target::UpscalerScale => part(text, 0.33, 1.0),
        Target::Controller(Controller::HapticsGain) => {
            let db = number(word.trim_end_matches("db").trim(), -24.0, 24.0)?;
            return of.choice_of(db).map_or_else(|| Some(format!("{db} dB")), pick);
        }
        Target::Controller(Controller::LightBar) => {
            let digits = word.trim_start_matches('#');
            let colour = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
            // (Without the #, which begins a comment there.)
            return colour.then(|| digits.to_owned());
        }
        _ => None,
    };
    if let Some(n) = free {
        return of.choice_of(n).map_or_else(|| Some(plain(n).to_string()), pick);
    }
    let known = match of.target {
        Target::DisplayMode => match &*word {
            "window" | "0" => Some("windowed"),
            "borderless-fullscreen" | "borderless_fullscreen" | "fullscreen" | "exclusive" | "1" => Some("borderless"),
            _ => None,
        },
        Target::Figures => match &*word {
            "mini" | "simple" => Some("small"),
            "full" | "large" => Some("medium"),
            _ => None,
        },
        Target::FrameGeneration if let Ok(n @ 1..) = word.parse::<u32>() => return of.choice_named(&format!("{}x", n.max(2))).and_then(pick),
        _ => None,
    };
    if let Some(known) = known {
        return Some(known.to_owned());
    }
    if let Some(i) = text.parse::<f64>().ok().and_then(|n| of.choice_of(n)) {
        return pick(i);
    }
    match &*word {
        "off" | "false" | "no" => of.choice_of(0.0).and_then(pick),
        "on" | "true" | "yes" => of.choice_of(1.0).and_then(pick),
        _ => None,
    }
}

/// A value of `key` as a row shows it.
pub fn shown(key: &str, value: &str) -> String {
    let nits = |v: &str| format!("{v} nits");
    let is = |v: &str| value.eq_ignore_ascii_case(v);
    match key {
        "frame_rate" if is("default") => format!("Default ({FPS_USUAL} fps)"),
        "frame_rate" if value == "1000" || is("uncapped") => "Uncapped".into(),
        "frame_rate" => format!("{value} fps"),
        "resolution" if is("default") => "The console's".into(),
        "hdr_brightest" if is("screen") => "The display's".into(),
        "hdr_interface_white" | "hdr_brightest" => nits(value),
        "exposure" if value == "0" => "Off".into(),
        "exposure" if value.starts_with('-') => format!("{value} EV"),
        "exposure" => format!("+{value} EV"),
        "upscaler" | "frame_generator" if is("dlss") => "NVIDIA DLSS".into(),
        "frame_generator" if is("xess") => "Intel XeSS".into(),
        "upscaler_mode" if is("native") => "DLAA (native)".into(),
        "fov_first_on_foot" | "fov_first_vehicle" if is("default") => "The game's".into(),
        "fov_first_on_foot" | "fov_first_vehicle" => format!("{value} degrees"),
        "ds_lightbar" if is("dynamic") => "The game's".into(),
        "ds_lightbar" if value.len() == 6 && value.bytes().all(|b| b.is_ascii_hexdigit()) => format!("#{value}"),
        "ds_touchpad" if is("on") => "Map and gestures".into(),
        "ds_touchpad" if is("map") => "Map only".into(),
        "ds_touchpad" if is("split") => "Left and right click".into(),
        "language" if is("default") => "Windows' language".into(),
        "language" => language(value).map_or_else(|| value.to_owned(), str::to_owned),
        _ => crate::launcher::capital(value),
    }
}

/// The languages' own names.
fn language(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "English",
        "de" => "Deutsch",
        "fr" => "Français",
        "pl" => "Polski",
        "tr" => "Türkçe",
        "zh-CN" => "Chinese (simplified)",
        "zh-TW" => "Chinese (traditional)",
        "es" => "Español",
        "pt-BR" => "Português (Brasil)",
        "ru" => "Русский",
        "it" => "Italiano",
        _ => return None,
    })
}

/// Which section of the file `key` is in.
pub fn section(key: &str) -> &'static str {
    match setting(key).map(|s| s.page) {
        Some(Page::Controller) => "[controller]",
        Some(Page::Untested | Page::Unread) => "[untested]",
        _ => "[picture]",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_a_setting_of_the_program() {
        for row in ROWS {
            let of = setting(row.key).unwrap_or_else(|| panic!("{}: the program has no such setting", row.key));
            assert!(of.page != Page::Unread && !of.ini_only() && !HIDDEN.contains(&row.key), "{}: nothing to choose there", row.key);
            assert!(!row.label.is_empty() && !row.about.is_empty(), "{}", row.key);
            assert_eq!(ROWS.iter().filter(|r| r.key == row.key).count(), 1, "{}: twice", row.key);
            let values = values(row.key);
            assert!(values.len() > 1, "{}: {values:?}", row.key);
            // What is offered is what the program understands, in its own words.
            for value in values {
                assert_eq!(words(row.key, value).as_deref(), Some(value), "{}", row.key);
                assert!(!shown(row.key, value).is_empty());
            }
        }
        assert!(HIDDEN.iter().all(|key| setting(key).is_some()));
        assert!(others().count() > 20);
    }

    #[test]
    fn what_a_setting_is_by_itself_is_known_where_the_program_says_so() {
        assert_eq!((usual("hdr"), usual("upscaler"), usual("frame_rate"), usual("gamma")), (Some("off"), Some("dlss"), Some("120"), None));
        assert_eq!((usual("language"), usual("fov_first_on_foot"), usual("fov_first_vehicle"), usual("ds_haptics")), (None, None, None, Some("auto")));
        assert_eq!(values("hdr"), ["off", "on"]);
        assert_eq!(values("gamma")[..2], ["default", "5"]);
        assert_eq!(values("resolution")[..2], ["default", "1280x720"]);
        assert_eq!(values("language")[..2], ["default", "en"]);
    }

    #[test]
    fn values_are_read_as_the_program_reads_them() {
        for (key, text, want) in [
            ("frame_rate", "141", Some("141")),
            ("frame_rate", "1000", Some("uncapped")),
            ("frame_rate", "1001", None),
            ("resolution", "3440X1440", Some("3440x1440")),
            ("resolution", "1x1", None),
            ("display_mode", "window", Some("windowed")),
            ("display_mode", "1", Some("borderless")),
            ("hdr", "1", Some("on")),
            ("hdr", "On", Some("on")),
            ("hdr_interface_white", "120", Some("120")),
            ("hdr_interface_white", "2000", Some("1000")),
            ("hdr_brightest", "1200", Some("1200")),
            ("exposure", "+0.25", Some("0.25")),
            ("exposure", "-0.3", Some("-0.3")),
            ("upscaler_mode", "1", Some("native")),
            ("upscaler_mode", "0.6667", Some("quality")),
            ("upscaler_mode", "0.7", Some("0.7")),
            ("upscaler", "fsr", Some("fsr")),
            ("upscaler", "bogus", None),
            ("upscaler_sharpening", "0.30", Some("0.3")),
            ("dlss_preset", "k", Some("K")),
            ("frame_generation", "4", Some("4x")),
            ("frame_generation", "6x", Some("6x")),
            ("frame_generation", "7x", None),
            ("reflex", "boost", Some("boost")),
            ("texture_detail", "1", Some("1 level down")),
            ("crowd_density", "0.6", Some("0.6")),
            ("crowd_density", "0.5", Some("50%")),
            ("perf_overlay", "mini", Some("small")),
            ("perf_overlay", "1", Some("medium")),
            ("haptics_gain", "20", Some("20 dB")),
            ("haptics_gain", "7", Some("7 dB")),
            ("ds_lightbar", "#FF8000", Some("ff8000")),
            ("ds_lightbar", "off", Some("off")),
            ("ds_triggers", "auto", Some("auto")),
            ("lighting_quality", "ultra", Some("full")),
            ("texture_quality", "ultra", None),
            ("no_such_thing", "on", None),
            ("vignette", " DEFAULT ", Some("default")),
        ] {
            assert_eq!(words(key, text).as_deref(), want, "{key} = {text}");
        }
    }
}
