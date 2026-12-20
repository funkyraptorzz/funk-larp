//! The title's graphics settings the layer offers the player (the
//! settings file and the menu over the game, `larp_hle::settings`):
//! where each lies in the title's settings block, its type, the values
//! offered, and when a change reaches the picture.
//!
//! The block (0x6F8 bytes) is the one `frame_settings_mgr_apply` takes
//! and makes current: a profile part at +0x10 and the system part at
//! +0x450, whose graphics part is at +0x460, its advanced graphics part
//! at +0x4E0 and its video part at +0x628. Offsets here are of the
//! block, as read in the title's code.

/// The size of a settings block.
pub const BLOCK_SIZE: usize = 0x6F8;

/// How a field is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One byte, 0 or 1.
    Bool,
    U32,
    I32,
    F32,
}

/// What an option sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A field of the title's settings block, at this offset.
    Field { at: usize, kind: Kind },
    /// The render size while an upscaler of ours answers the title's, as
    /// a part of the output size (`apps/larp` `fsr_render_size`).
    UpscalerScale,
    /// The driver's low latency mode (`larp_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// Native experimental Frame Warp (`larp_gpu::framewarp`): 0 off
    /// (default), 1 on (NVIDIA Reflex 2, `nvngx_latewarp.dll`).
    FrameWarp,
    /// The most Frame Warp turns a frame, in degrees
    /// (`larp_gpu::framewarp::set_reach`): 1.0 to 4.0, default 1.9.
    FrameWarpReach,
    /// AMD Radeon Anti-Lag 2 (`larp_gpu::antilag`): 0 off, 1 on.
    AntiLag2,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// DLSS Ray Reconstruction (`larp_gpu::rr`): 0 off, 1 on.
    RayReconstruction,
    /// DLSS 5 neural rendering on the finished picture
    /// (`larp_gpu::dlss::nr`, experimental): 0 off, 1 on.
    NeuralRendering,
    /// The size its model works at, each side as a part of the picture's
    /// (`larp_gpu::dlss::nr::ask_scale`): 1, 0.75 or 0.5.
    NeuralRenderingScale,
    /// Live exposure brightness offset in EV (`larp_gpu::planes`): -2.0 to +2.0.
    Exposure,
    /// Live color grading preset (`larp_gpu::planes`): 0 off, 1 neutral, 2 crisp natural, 3 cool, 4 vivid.
    ColorPreset,
    /// Live additive color temperature (`larp_gpu::planes`): -1.0 cooler to +1.0 warmer.
    ColorTemperature,
    /// Live additive color tint (`larp_gpu::planes`): -0.5 magenta to +0.5 green.
    ColorTint,
    /// Nits the title's interface planes and the layer's overlays are
    /// shown at on an HDR10 output (`larp_gpu::hdr::ask_paper_white`).
    HdrPaperWhite,
    /// Native RenoDX HDR10 tone-mapping curve (`larp_gpu::hdr::ask_tone_map`).
    HdrToneMap,
    /// Native RenoDX diffuse/game paper white in nits (`RenoDx::GameNits`).
    HdrSceneWhite,
    /// Native RenoDX UI paper white in nits (`RenoDx::UiNits`, 0 = auto).
    HdrUiWhite,
    /// Native RenoDX black-floor / flare fix (`RenoDx::Flare`).
    HdrBlackFloor,
    /// Live contrast multiplier (`larp_gpu::planes`): 0.8 to 1.3.
    ColorContrast,
    /// Live saturation multiplier (`larp_gpu::planes`): 0.5 to 1.4.
    ColorSaturation,
    HudPlacement,
    HudScale,
    /// The pictures frame generation makes to each of the title's frames
    /// (`larp_gpu::dlssfg`): 0 none, 1 to 5.
    FrameGeneration,
    /// What generates them (`larp_gpu::dlssfg`): 1 DLSS, 2 FSR.
    FrameGenerator,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`larp_gpu::cardmem` `ask_texture_drop`): 0 to 2.
    TextureDetail,
    /// Opt-in NVAPI CPU-Visible VRAM (CVV) for NVIDIA GPUs with Resizable BAR /
    /// expanded BAR1 (> 256 MiB) when D3D12 `GPU_UPLOAD` is unavailable: 0 off, 1 on.
    NvapiCvv,
    /// Heat-haze shimmer distortion in `PS_EarlyComposite_HeatHaze_*` and
    /// `CS_*ApplyDiffusionInScattering_HeatHaze` (`larp_gpu::postfx`): 0 off, 1 on.
    HeatHaze,
    /// One group of the title's screen filters held at its neutral
    /// timecycle values (`apps/larp` `timecycle`, native nofilter): the
    /// group's bit ([`NOFILTER_VIGNETTE`] ...); 0 the title's, 1 off.
    NoFilter(u8),
    /// Free-roam rain (`apps/larp` `rain`), a live override of `LARP_RAIN_FIX`:
    /// `None` follows the variable (off when unset), 0 off, 1 on.
    RainFix,
    /// The title's first-person view (`larp_hle::firstperson`): 0 off,
    /// 1 on.
    FirstPerson,
    /// The gameplay camera's horizontal field of view at 16:9 in one view,
    /// degrees (`larp_hle::fov`).
    Fov(FovView),
    /// The layer's cap on pictures shown a second (`larp_gpu::framecap`):
    /// 0 off, 1 auto (just under the monitor's refresh), else the number.
    FrameCap,
    /// The layer's frame pacing (`larp_gpu::framecap`): 0 the cap alone,
    /// 1 smooth.
    FramePacing,
    /// Display language for the layer's menu, overlay and advisor
    /// (`larp_core::i18n`): index into `LANGUAGE_TAGS`, or `None` for auto.
    Language,
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
}

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default; `None` for a field of the title's, whose default is the
    /// title's value.
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("DLSS where the card has it, else FSR"),
            Target::UpscalerScale => Some("quality"),
            Target::Sharpening => Some("0.2"),
            Target::RayReconstruction => Some("off"),
            Target::NeuralRendering => Some("off"),
            Target::NeuralRenderingScale => Some("100%"),
            Target::Exposure => Some("0.0 EV"),
            Target::ColorPreset => Some("off"),
            Target::ColorTemperature => Some("0.0"),
            Target::ColorTint => Some("0.0"),
            Target::HdrPaperWhite => Some("150"),
            Target::HdrToneMap => Some("renodrt"),
            Target::HdrSceneWhite => Some("203"),
            Target::HdrUiWhite => Some("0"),
            Target::HdrBlackFloor => Some("0"),
            Target::ColorContrast => Some("1.0"),
            Target::ColorSaturation => Some("1.0"),
            Target::HudPlacement => Some("centered"),
            Target::HudScale => Some("100%"),
            Target::Reflex => Some("on"),
            Target::FrameWarp => Some("off"),
            Target::FrameWarpReach => Some("1.9"),
            Target::AntiLag2 => Some("off"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::TextureDetail => Some("full"),
            Target::NvapiCvv => Some("off"),
            Target::HeatHaze => Some("on"),
            Target::NoFilter(_) => Some("off"),
            Target::RainFix => Some("LARP_RAIN_FIX, else on"),
            Target::Language => Some("auto"),
            Target::FirstPerson => Some("off"),
            Target::Fov(_) => Some("the title's own"),
            Target::FrameCap => Some("off"),
            Target::FramePacing => Some("cap"),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => true,
            Target::UpscalerScale
            | Target::Reflex
            | Target::FrameWarp
            | Target::FrameWarpReach
            | Target::AntiLag2
            | Target::Upscaler
            | Target::Sharpening
            | Target::RayReconstruction
            | Target::NeuralRendering
            | Target::NeuralRenderingScale
            | Target::HudPlacement
            | Target::HudScale
            | Target::Exposure
            | Target::ColorPreset
            | Target::ColorTemperature
            | Target::ColorTint
            | Target::HdrPaperWhite
            | Target::HdrToneMap
            | Target::HdrSceneWhite
            | Target::HdrUiWhite
            | Target::HdrBlackFloor
            | Target::ColorContrast
            | Target::ColorSaturation
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::NvapiCvv
            | Target::HeatHaze
            | Target::NoFilter(_)
            | Target::RainFix
            | Target::FirstPerson
            | Target::Fov(_)
            | Target::FrameCap
            | Target::FramePacing
            | Target::Language => false,
        }
    }
}

/// Native nofilter's groups, the bits of [`Target::NoFilter`] (after
/// nofilter.luau's four settings): the vignette and screen gradient, the
/// colour filter, film grain, lens effects.
pub const NOFILTER_VIGNETTE: u8 = 1 << 0;
pub const NOFILTER_COLOR: u8 = 1 << 1;
pub const NOFILTER_GRAIN: u8 = 1 << 2;
pub const NOFILTER_LENS: u8 = 1 << 3;
/// Every group.
pub const NOFILTER_ALL: u8 = NOFILTER_VIGNETTE | NOFILTER_COLOR | NOFILTER_GRAIN | NOFILTER_LENS;

/// `upscaler_sharpening` left at default: a light 0.2, after Victory Bogdy
/// V2.5.0 (GPL-3.0). `off` (0) or another strength is kept as written.
/// [`Target::layer_default`] names it for the menu.
pub const DEFAULT_SHARPENING: f64 = 0.2;

/// The gameplay views that each have a field of view of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FovView {
    ThirdOnFoot,
    ThirdVehicle,
    FirstOnFoot,
    FirstVehicle,
}

/// A size as one number, a [`Choice`]'s value for [`Target::OutputSize`]:
/// width x 65536 + height. Both sides are below 65536, so the number is
/// below 2^32 and an f64 holds it exactly; [`size_of`] gives the two back.
pub const fn size(width: u32, height: u32) -> f64 {
    (width as u64 * 65536 + height as u64) as f64
}

/// The width and the height of a number made by [`size`].
pub fn size_of(v: f64) -> (u32, u32) {
    let n = v as u64;
    ((n >> 16) as u32, (n & 0xFFFF) as u32)
}

/// The smallest output size accepted: the title's own smallest.
pub const MIN_OUTPUT_SIZE: (u32, u32) = (1280, 720);
/// The largest: 8K, under D3D12's 16384 a side. It also keeps the two sides
/// within [`size`] and the title's UI memory pool within its `u32`.
pub const MAX_OUTPUT_SIZE: (u32, u32) = (7680, 4320);
/// The sizes in the title's own mode list. Any other needs the native output hook.
pub const TITLE_OUTPUT_SIZES: [(u32, u32); 5] =
    [(1280, 720), (1664, 936), (1920, 1080), (2560, 1440), (3840, 2160)];

/// `(width, height)` if both sides are within the accepted range, else why not.
pub fn validate_output_size(width: u32, height: u32) -> Result<(u32, u32), String> {
    let (min, max) = (MIN_OUTPUT_SIZE, MAX_OUTPUT_SIZE);
    if (min.0..=max.0).contains(&width) && (min.1..=max.1).contains(&height) {
        Ok((width, height))
    } else {
        Err(format!(
            "{width}x{height} is outside {}x{} to {}x{}",
            min.0, min.1, max.0, max.1
        ))
    }
}

/// A `WxH` text as a validated output size.
pub fn parse_output_size(text: &str) -> Result<(u32, u32), String> {
    let side = |s: &str| {
        let s = s.trim();
        // `parse` alone would take a leading `+`.
        s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse::<u32>().ok()).flatten()
    };
    let (width, height) = text
        .split_once(['x', 'X'])
        .and_then(|(w, h)| Some((side(w)?, side(h)?)))
        .ok_or_else(|| format!("`{}` is not a size written WIDTHxHEIGHT", text.trim()))?;
    validate_output_size(width, height)
}

/// When a changed value reaches the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// While it runs: the title does not list the field among those
    /// whose change needs a restart (`frame_settings_needs_restart_cmp`),
    /// and the change goes the way the title's own changes go (its
    /// settings manager's set, then its commit at the manager's update).
    Now,
    /// While it runs, by the title's frame reset: the title lists the
    /// field among those whose change it keeps apart
    /// (`frame_settings_needs_restart_cmp`). Its settings manager's set
    /// puts such a change into its restart-pending block and asks for a
    /// frame reset; at the next frame boundary the render thread commits
    /// the block, gives the alias pool back, runs the 48 callbacks that
    /// make the targets, pools and passes again from the current
    /// settings, and builds the pool anew (the frame reset).
    /// The change goes to the same set as one that takes
    /// effect at once.
    Reset,
    /// At the next start, for the reason given: the field's only reader
    /// runs once.
    Start(&'static str),
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code, and the layer's
    /// own option.
    Picture,
    /// Fields the title reads whose effect on this host is not known.
    Untested,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as the field's kind; for one of the layer's own options, as its
/// [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option of the file and the menu.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key (ours, not the title's).
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,
    /// An environment variable that sets the same thing and wins over
    /// the file.
    pub env: Option<&'static str>,
}

impl Setting {
    /// The offered choice of the number `n`, or the one the title does the
    /// same with ([`FORMER_LEVELS`]); none for a number it never took.
    pub fn choice_of(&self, n: f64) -> Option<usize> {
        let at = |v: f64| self.choices.iter().position(|c| (c.value - v).abs() < 1e-4);
        at(n).or_else(|| {
            let former = former_levels(self.key)?;
            let &(_, now) = former.same.iter().find(|&&(was, _)| (was - n).abs() < 1e-4)?;
            at(now)
        })
    }

    /// The offered choice named `text` (any case), or the one a former level
    /// of that name reads as ([`FORMER_LEVELS`]).
    pub fn choice_named(&self, text: &str) -> Option<usize> {
        if let Some(i) = self.choices.iter().position(|c| c.text.eq_ignore_ascii_case(text)) {
            return Some(i);
        }
        let former = former_levels(self.key)?;
        let level = former.levels.iter().find(|c| c.text.eq_ignore_ascii_case(text))?;
        self.choice_of(level.value)
    }
}

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// The title's quality levels (its enum table 0x146D70D18 also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];
/// The ray-tracing structures' levels and the title's hidden fifth (`ultra+`: full-detail meshes and
/// 16/16 slices; its case in the title is bounds-safe: sov87's larp-rt-ultra guide).
const QUALITY_BVH: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0), c("ultra+", 4.0)];

// Ray-traced and see-through shadows: the title does not tell all four of its
// levels apart (a static trace of build 1.0.2.1's settings code, from
// larp-RT, github.com/zeldapkmn/larp-RT, commit f42667c). Levels that do the
// same are offered as one, and [`FORMER_LEVELS`] reads the old names.

/// Low, or the whole effect at the title's medium (high and ultra do the
/// same): the ray-traced sun and local shadows.
const LOW_FULL_AT_MEDIUM: &[Choice] = &[c("low", 0.0), c("full", 1.0)];
/// The see-through shadows' resolution as a part of the full one. The title's
/// ultra is a half again, below its high.
const SEE_THROUGH_SIZES: &[Choice] = &[c("1/4", 0.0), c("1/2", 1.0), c("full", 2.0)];

/// The levels of an option before they were merged ([`FORMER_LEVELS`]).
#[derive(Debug)]
pub struct Former {
    pub key: &'static str,
    /// The levels a settings file or an export of before may name.
    pub levels: &'static [Choice],
    /// Values the title does the same with as an offered one: the value,
    /// then the offered value.
    pub same: &'static [(f64, f64)],
}

/// Options whose levels were merged, so that a settings file or an export of
/// before reads as it did.
pub const FORMER_LEVELS: &[Former] = &[
    Former { key: "rt_directional_shadows", levels: QUALITY, same: &[(2.0, 1.0), (3.0, 1.0)] },
    Former { key: "rt_local_shadows", levels: QUALITY, same: &[(2.0, 1.0), (3.0, 1.0)] },
    Former { key: "shadow_alpha_shadow_quality", levels: QUALITY, same: &[(3.0, 1.0)] },
];

/// How an option's levels were before; none for an option whose levels are as
/// they were.
pub fn former_levels(key: &str) -> Option<&'static Former> {
    FORMER_LEVELS.iter().find(|f| f.key == key)
}

/// Options whose field no code of the title was found to read while it runs
/// (the same trace). They are still offered, read and written, so that an
/// existing settings file keeps working; their texts say they do nothing.
pub const UNREAD_KEYS: &[&str] = &[
    "async_compute_enabled",
    "desired_fps",
    "graphics_quality_preset",
    "grass_lod",
    "map_msaa",
    "people_texture_limit",
    "pom_quality",
    "shadow_long_shadows",
    "sharpen_intensity",
    "ssro_sample_count",
    "texture_quality",
    "transfer_queues_enabled",
    "volumetrics_quality",
    "water_quality",
    "water_reflection_ssr",
];

/// Whether the option is one of [`UNREAD_KEYS`].
pub fn is_unread(key: &str) -> bool {
    UNREAD_KEYS.contains(&key)
}

/// Horizontal degrees at 16:9; `default` (the title's own, about 79) is the
/// narrowest.
const FOV: &[Choice] = &[
    c("80", 80.0),
    c("85", 85.0),
    c("90", 90.0),
    c("95", 95.0),
    c("100", 100.0),
    c("105", 105.0),
    c("110", 110.0),
    c("115", 115.0),
    c("120", 120.0),
];

const fn fov(key: &'static str, label: &'static str, about: &'static str, view: FovView) -> Setting {
    Setting { key, page: Page::Picture, label, about, target: Target::Fov(view), choices: FOV, when: When::Now, env: None }
}

const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

const fn untested(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting { key, page: Page::Untested, label, about, target: field(at, kind), choices, when, env: None }
}

/// Keys of options renamed so that the file's key spells the menu's label
/// (old key, current key). A settings file with an old key still loads: the
/// line is read, and saved again, under the current key.
pub const RENAMED_KEYS: &[(&str, &str)] = &[
    ("lod_scale", "object_detail_distance"),
    ("tex_lod_scale_global", "texture_distance_all"),
    ("tex_lod_scale_mat_high", "texture_distance_high_mat"),
    ("tex_lod_scale_mat_med", "texture_distance_medium_mat"),
    ("tex_lod_scale_mat_low", "texture_distance_low_mat"),
    ("tex_lod_scale_buildings", "texture_distance_buildings"),
    ("tex_lod_scale_objects", "texture_distance_objects"),
    ("tex_lod_scale_hd", "texture_distance_hd_models"),
    ("tex_lod_scale_orphan_hd", "texture_distance_lone_hd"),
    ("tex_lod_scale_lod", "texture_distance_distant"),
    ("tex_lod_scale_slod1", "texture_distance_far_1"),
    ("tex_lod_scale_slod2", "texture_distance_far_2"),
    ("tex_lod_scale_slod3", "texture_distance_far_3"),
    ("tex_lod_scale_slod4", "texture_distance_far_4"),
    ("max_tex_upgrades_per_frame", "texture_upgrades_a_frame"),
    ("decoration_resolution_shift", "decoration_texture_shift"),
    ("manual_mip_bias", "texture_level_bias"),
    ("ped_max_texture_quality", "people_texture_limit"),
    ("ped_prop_max_texture_quality", "people_props_texture_limit"),
    ("vehicle_max_texture_quality", "vehicle_texture_limit"),
    ("weapon_max_texture_quality", "weapon_texture_limit"),
];

/// The current key of a renamed option's old key; none for any other key.
pub fn renamed_key(key: &str) -> Option<&'static str> {
    RENAMED_KEYS.iter().find(|(old, _)| *old == key).map(|&(_, new)| new)
}

/// Every option, in the order of the file and the menu. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering).
// Keeps the INI text and the numeric step identical.
macro_rules! numbers {
    ($($n:literal),+ $(,)?) => { &[$(c(stringify!($n), $n as f64)),+] };
}
/// Nits for the title's HDR peak brightness.
const HDR_PEAKS: &[Choice] = numbers![
    400, 500, 600, 700, 800, 900, 1000, 1100, 1200, 1300, 1400, 1500, 1600, 1700, 1800, 1900, 2000,
    2500, 3000, 4000,
];
/// The title's 0 to 100 HDR sliders, in steps of 5.
const HDR_LEVELS: &[Choice] = numbers![
    0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 65, 70, 75, 80, 85, 90, 95, 100,
];
/// Nits for the interface's white on an HDR10 output (BT.2408 puts it at 203).
const HDR_PAPER_WHITES: &[Choice] = numbers![80, 100, 120, 150, 180, 203, 250, 300, 400, 500];
/// Nits for RenoDX UI paper white (0 = automatic, follows HDR HUD brightness).
const HDR_UI_WHITES: &[Choice] = &[
    c("auto", 0.0),
    c("80", 80.0),
    c("100", 100.0),
    c("120", 120.0),
    c("150", 150.0),
    c("180", 180.0),
    c("203", 203.0),
    c("250", 250.0),
    c("300", 300.0),
    c("400", 400.0),
    c("500", 500.0),
];
/// Native RenoDX black-floor / flare fix values.
const HDR_BLACK_FLOORS: &[Choice] = &[
    c("0", 0.0),
    c("0.05", 0.05),
    c("0.1", 0.1),
    c("0.15", 0.15),
    c("0.2", 0.2),
    c("0.3", 0.3),
    c("0.4", 0.4),
    c("0.5", 0.5),
];
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "language",
        page: Page::Picture,
        label: "Language",
        about: "Display language for the menu, performance overlay and advisor. Takes effect immediately.",
        target: Target::Language,
        choices: &[
            c("en", 0.0),
            c("de", 1.0),
            c("fr", 2.0),
            c("pl", 3.0),
            c("tr", 4.0),
            c("zh-CN", 5.0),
            c("zh-TW", 6.0),
            c("es", 7.0),
            c("pt-BR", 8.0),
            c("ru", 9.0),
            c("it", 10.0),
        ],
        when: When::Now,
        env: Some("LARP_LANGUAGE"),
    },
    Setting {
        key: "resolution",
        page: Page::Picture,
        label: "Resolution",
        about: "Output size the title renders at: its window, its back buffers and the targets sized from the output (the render size is a part of it).",
        // video.resolutionFullscreen: frame_settings_fill_device_cfg copies
        // it into the device config and takes the mode of that size from
        // the title's own fixed list (these five sizes; one not in it
        // becomes a listed one there, while the frame resets take the
        // setting as it is). rdev_init makes the window and the back
        // buffers at the config's size, once; nothing makes the back
        // buffers again for a changed size.
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        choices: &[
            c("5120x2160", size(5120, 2160)),
            c("3840x2400", size(3840, 2400)),
            c("3840x2160", size(3840, 2160)),
            c("5120x1440", size(5120, 1440)),
            c("3840x1600", size(3840, 1600)),
            c("3440x1440", size(3440, 1440)),
            c("2880x1800", size(2880, 1800)),
            c("2560x1600", size(2560, 1600)),
            c("2560x1440", size(2560, 1440)),
            c("2560x1080", size(2560, 1080)),
            c("1920x1080", size(1920, 1080)),
            c("1664x936", size(1664, 936)),
            c("1280x720", size(1280, 720)),
        ],
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: Some("LARP_RESOLUTION"),
    },
    Setting {
        key: "hdr_peak_brightness",
        page: Page::Picture,
        label: "HDR peak brightness",
        about: "Brightest highlights in HDR, in nits. Set it to your display's peak brightness. The game's default is 1000.",
        target: field(0x484, Kind::U32),
        choices: HDR_PEAKS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_black_level",
        page: Page::Picture,
        label: "HDR black level",
        about: "How dark the shadows get in HDR. Lower gives deeper blacks. The game's default is 50.",
        target: field(0x488, Kind::U32),
        choices: HDR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_brightness",
        page: Page::Picture,
        label: "HDR brightness",
        about: "Overall brightness of the picture in HDR. Highlights stay under the peak brightness. The game's default is 50.",
        target: field(0x474, Kind::U32),
        choices: HDR_LEVELS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_paper_white",
        page: Page::Picture,
        label: "HDR HUD brightness",
        about: "Brightness of the HUD, the game's menus and the F9 and F10 overlays in HDR, in nits. The default is 150.",
        target: Target::HdrPaperWhite,
        choices: HDR_PAPER_WHITES,
        when: When::Now,
        env: Some("LARP_HDR_PAPER_WHITE"),
    },
    Setting {
        key: "hdr_tone_map",
        page: Page::Picture,
        label: "RenoDX tone mapper",
        about: "Live tone-mapping curve when native RenoDX HDR is enabled (renodx_hdr = on in options.ini).",
        target: Target::HdrToneMap,
        choices: &[
            c("renodrt", 1.0),
            c("neutwo", 5.0),
            c("exprolloff", 6.0),
            c("psychov35", 7.0),
            c("vanilla+", 0.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_scene_white",
        page: Page::Picture,
        label: "RenoDX game brightness",
        about: "Diffuse/scene paper white in nits when native RenoDX HDR is enabled (default 203).",
        target: Target::HdrSceneWhite,
        choices: HDR_PAPER_WHITES,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_ui_white",
        page: Page::Picture,
        label: "RenoDX UI brightness",
        about: "UI brightness in nits when native RenoDX HDR is enabled (auto follows HDR HUD brightness).",
        target: Target::HdrUiWhite,
        choices: HDR_UI_WHITES,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hdr_black_floor",
        page: Page::Picture,
        label: "RenoDX black floor",
        about: "Smooth OLED black-floor / flare fix when native RenoDX HDR is enabled (0 = off).",
        target: Target::HdrBlackFloor,
        choices: HDR_BLACK_FLOORS,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock.",
        // video.frameRateLimit: frame_settings_apply_display_q makes the
        // target interval and the game timer's least step from it at
        // every apply.
        target: field(0x660, Kind::U32),
        choices: &[c("30", 30.0), c("40", 40.0), c("60", 60.0)],
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "What upscales the picture: NVIDIA DLSS, AMD FSR (FSR 4 on the AMD cards that have it, else FSR 3.1) or DittoSR (its folder dittosr beside larp.exe, or LARP_DITTOSR_PATH), in place of the title's own, which renders at two thirds of the output size (off).",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0), c("dittosr", 3.0)],
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Render size while DLSS, FSR or DittoSR upscales, each side as a part of the output's: native 1 (anti-aliasing alone), ultra quality 0.77, quality 0.667, balanced 0.58, performance 0.5, ultra performance 0.333, to the nearest multiple of 16 pixels.",
        target: Target::UpscalerScale,
        choices: &[
            c("native", 1.0),
            c("ultra quality", 0.77),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ],
        when: When::Reset,
        env: Some("LARP_UPSCALER_SCALE"),
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening of the upscaled picture: FSR's own under FSR, NVIDIA Image Scaling's under DLSS, none with the title's own upscaler. DittoSR sharpens by its own dittosr.ini (sharpness). The title's own sharpening never runs with an upscaler.",
        target: Target::Sharpening,
        choices: &[
            c("off", 0.0),
            c("0.1", 0.1),
            c("0.2", 0.2),
            c("0.3", 0.3),
            c("0.4", 0.4),
            c("0.5", 0.5),
            c("0.6", 0.6),
            c("0.7", 0.7),
            c("0.8", 0.8),
            c("0.9", 0.9),
            c("1", 1.0),
        ],
        when: When::Now,
        env: Some("LARP_SHARPENING"),
    },
    Setting {
        key: "ray_reconstruction",
        page: Page::Picture,
        label: "Ray Reconstruction",
        about: "Use DLSS to denoise ray-traced reflections and shadows. Requires nvngx_dlssd.dll in bin\\dlss\\. Off by default.",
        target: Target::RayReconstruction,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("LARP_RR"),
    },
    Setting {
        key: "neural_rendering",
        page: Page::Picture,
        label: "Neural Rendering (DLSS 5)",
        about: "Experimental. Needs RTX 50 and DLSS, FSR or XeSS upscaling. Supply NVIDIA's signed nvngx_dlssnr.dll in the dlss folder. Costs FPS and VRAM.",
        target: Target::NeuralRendering,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "neural_rendering_scale",
        page: Page::Picture,
        label: "Neural Rendering resolution",
        about: "Sets the model resolution. Lower settings reduce GPU work and fine detail. The display resolution stays the same.",
        target: Target::NeuralRenderingScale,
        choices: &[c("100%", 1.0), c("75%", 0.75), c("50%", 0.5)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "hud_placement",
        page: Page::Picture,
        label: "HUD placement",
        about: "Experimental radar placement on native ultrawide output. Screen edges moves the radar/minimap to the screen's corner; for a full-width HUD use virtual_hud = on (Series X).",
        target: Target::HudPlacement,
        choices: &[c("centered", 0.0), c("screen edges", 1.0)],
        when: When::Now,
        env: Some("LARP_HUD_PLACEMENT"),
    },
    Setting {
        key: "hud_scale",
        page: Page::Picture,
        label: "HUD scale",
        about: "Experimental radar size, anchored at the bottom left.",
        target: Target::HudScale,
        choices: &[c("50%", 0.5), c("75%", 0.75), c("100%", 1.0), c("125%", 1.25), c("150%", 1.5)],
        when: When::Now,
        env: Some("LARP_HUD_SCALE"),
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Live brightness offset in EV for the finished picture (-2.0 to +2.0 EV). Works immediately without restarting.",
        target: Target::Exposure,
        choices: &[
            c("-2.0", -2.0),
            c("-1.5", -1.5),
            c("-1.0", -1.0),
            c("-0.75", -0.75),
            c("-0.5", -0.5),
            c("-0.25", -0.25),
            c("0.0", 0.0),
            c("+0.25", 0.25),
            c("+0.5", 0.5),
            c("+0.75", 0.75),
            c("+1.0", 1.0),
            c("+1.5", 1.5),
            c("+2.0", 2.0),
        ],
        when: When::Now,
        env: Some("LARP_EXPOSURE"),
    },
    Setting {
        key: "color_preset",
        page: Page::Picture,
        label: "Color grade preset",
        about: "Live color-grading preset on the final frame (neutral cancels the warm yellow/green cast; crisp natural adds subtle contrast and vibrance). Works immediately with Streamline FG.",
        target: Target::ColorPreset,
        choices: &[
            c("off", 0.0),
            c("neutral", 1.0),
            c("crisp natural", 2.0),
            c("cool", 3.0),
            c("vivid", 4.0),
        ],
        when: When::Now,
        env: Some("LARP_COLOR_PRESET"),
    },
    Setting {
        key: "color_temperature",
        page: Page::Picture,
        label: "Color temperature",
        about: "Live white-balance temperature offset (-1.0 cooler / removes yellow, +1.0 warmer). Stacks on top of Color grade preset.",
        target: Target::ColorTemperature,
        choices: &[
            c("-1.0", -1.0),
            c("-0.75", -0.75),
            c("-0.5", -0.5),
            c("-0.35", -0.35),
            c("-0.25", -0.25),
            c("-0.15", -0.15),
            c("0.0", 0.0),
            c("+0.15", 0.15),
            c("+0.25", 0.25),
            c("+0.5", 0.5),
            c("+0.75", 0.75),
            c("+1.0", 1.0),
        ],
        when: When::Now,
        env: Some("LARP_COLOR_TEMP"),
    },
    Setting {
        key: "color_tint",
        page: Page::Picture,
        label: "Color tint",
        about: "Live green/magenta tint offset (-0.5 removes olive/green cast, +0.5 greener). Stacks on top of Color grade preset.",
        target: Target::ColorTint,
        choices: &[
            c("-0.5", -0.5),
            c("-0.35", -0.35),
            c("-0.25", -0.25),
            c("-0.15", -0.15),
            c("-0.08", -0.08),
            c("0.0", 0.0),
            c("+0.08", 0.08),
            c("+0.15", 0.15),
            c("+0.25", 0.25),
            c("+0.35", 0.35),
            c("+0.5", 0.5),
        ],
        when: When::Now,
        env: Some("LARP_COLOR_TINT"),
    },
    Setting {
        key: "color_contrast",
        page: Page::Picture,
        label: "Contrast",
        about: "Live mid-grey pivoted contrast multiplier (0.8 softer .. 1.3 punchier). Stacks on top of Color grade preset.",
        target: Target::ColorContrast,
        choices: &[
            c("0.8", 0.8),
            c("0.9", 0.9),
            c("0.95", 0.95),
            c("1.0", 1.0),
            c("1.05", 1.05),
            c("1.1", 1.1),
            c("1.15", 1.15),
            c("1.2", 1.2),
            c("1.3", 1.3),
        ],
        when: When::Now,
        env: Some("LARP_COLOR_CONTRAST"),
    },
    Setting {
        key: "color_saturation",
        page: Page::Picture,
        label: "Saturation",
        about: "Live Rec.709 color saturation multiplier (0.5 muted .. 1.4 vivid). Stacks on top of Color grade preset.",
        target: Target::ColorSaturation,
        choices: &[
            c("0.5", 0.5),
            c("0.75", 0.75),
            c("0.85", 0.85),
            c("0.95", 0.95),
            c("1.0", 1.0),
            c("1.05", 1.05),
            c("1.1", 1.1),
            c("1.15", 1.15),
            c("1.25", 1.25),
            c("1.4", 1.4),
        ],
        when: When::Now,
        env: Some("LARP_COLOR_SATURATION"),
    },
    Setting {
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Pictures generated between the title's frames: one to five to each (2x to 6x; FSR and DittoSR make one). Needs DLSS, FSR or DittoSR upscaling.",
        target: Target::FrameGeneration,
        choices: &[c("off", 0.0), c("2x", 1.0), c("3x", 2.0), c("4x", 3.0), c("5x", 4.0), c("6x", 5.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION"),
    },
    Setting {
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation, AMD FSR's, MVFG, the layer's own (any card, up to 6x), DittoSR's (its ini's frame_gen=1), or Intel XeSS (takes effect on restart / launcher via LARP_XESS_FG). Each works with each upscaler.",
        target: Target::FrameGenerator,
        choices: &[c("dlss", 1.0), c("fsr", 2.0), c("mvfg", 3.0), c("ditto", 4.0), c("xess", 5.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. Boost also holds the card at its highest clock. NVIDIA cards.",
        target: Target::Reflex,
        choices: &[c("off", 0.0), c("on", 1.0), c("boost", 2.0)],
        when: When::Now,
        env: Some("LARP_REFLEX"),
    },
    Setting {
        key: "frame_warp",
        page: Page::Picture,
        label: "Reflex 2 Frame Warp",
        about: "Experimental. Warps the 3D view to your aim, also with Streamline DLSS-G (not other FG). RTX, upscaler, Launcher -> Runtimes DLL. Off by default.",
        target: Target::FrameWarp,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "frame_warp_reach",
        page: Page::Picture,
        label: "Frame Warp reach",
        about: "Degrees Frame Warp may turn a frame (less in 3rd person, vehicles, low FPS). Above 1.9 leaves NGX's cleanest kernel: more edge smear.",
        target: Target::FrameWarpReach,
        choices: &[c("1.0", 1.0), c("1.5", 1.5), c("1.9", 1.9), c("2.5", 2.5), c("3.0", 3.0), c("4.0", 4.0)],
        when: When::Now,
        env: Some("LARP_FRAME_WARP_MAX_DEG"),
    },
    Setting {
        key: "antilag2",
        page: Page::Picture,
        label: "AMD Anti-Lag 2",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. AMD cards. Off by itself while frame generation runs.",
        target: Target::AntiLag2,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Now,
        env: Some("LARP_ANTILAG2"),
    },
    Setting {
        key: "texture_detail",
        page: Page::Picture,
        label: "Texture detail",
        about: "Streamed textures one or two levels coarser than the title asks for, at every distance: each level down takes about three quarters off the nearest textures' memory on the card. For a card whose memory fills (the VRAM row of the panel, F9).",
        target: Target::TextureDetail,
        choices: &[c("full", 0.0), c("1 level down", 1.0), c("2 levels down", 2.0)],
        when: When::Now,
        env: Some("LARP_TEXTURE_DETAIL"),
    },
    Setting {
        key: "nvapi_cvv",
        page: Page::Picture,
        label: "NVAPI CPU-Visible VRAM (CVV)",
        about: "Opt-in NVIDIA NVAPI CPU-visible VRAM for NVIDIA GPUs with Resizable BAR / expanded BAR1 (> 256 MiB) when D3D12 GPU_UPLOAD is unavailable (e.g. RTX 20 Turing or Windows 10 / pre-24H2 RTX 30/40/50). Off by default; takes effect on next start.",
        target: Target::NvapiCvv,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Start("host GPU upload buffers are chosen once at device startup"),
        env: Some("LARP_CVV"),
    },
    Setting {
        key: "first_person",
        page: Page::Picture,
        label: "First-person view",
        about: "The view from the character's eyes, on foot and driving (the title has it, no control of its reaches it). F7 switches it too. Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FIRST_PERSON"),
    },
    fov(
        "fov_third_on_foot",
        "FOV: third person, on foot",
        "Width of the view behind the character on foot, in horizontal degrees at 16:9. Default is the title's own. Supported console build only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.",
        FovView::ThirdOnFoot,
    ),
    fov(
        "fov_third_vehicle",
        "FOV: third person, vehicle",
        "Width of the view behind a vehicle you are in, in horizontal degrees at 16:9. Default is the title's own. Supported console build only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.",
        FovView::ThirdVehicle,
    ),
    fov(
        "fov_first_on_foot",
        "FOV: first person, on foot",
        "Width of the first-person view on foot, in horizontal degrees at 16:9. Default is the title's own. Supported console build only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.",
        FovView::FirstOnFoot,
    ),
    fov(
        "fov_first_vehicle",
        "FOV: first person, vehicle",
        "Width of the first-person view in a vehicle, in horizontal degrees at 16:9. Default is the title's own. Supported console build only. The number is exact for the title's normal view; where its camera is wider or tighter, so is yours.",
        FovView::FirstVehicle,
    ),
    Setting {
        key: "frame_cap",
        page: Page::Picture,
        label: "Pictures-shown cap",
        about: "The layer's cap on the pictures the screen shows a second, frame generation's included: off; auto, just under the monitor's refresh (144 Hz: 138) so variable refresh (G-SYNC, FreeSync) stays in its range; or a number. LARP_FRAME_CAP also takes any number from 30 to 360 (larp-dilih, after larp-frontier).",
        target: Target::FrameCap,
        choices: &[
            c("off", 0.0),
            c("auto", 1.0),
            c("60", 60.0),
            c("90", 90.0),
            c("120", 120.0),
            c("138", 138.0),
            c("144", 144.0),
            c("165", 165.0),
            c("225", 225.0),
            c("240", 240.0),
        ],
        when: When::Start("read once, at the first present"),
        env: Some("LARP_FRAME_CAP"),
    },
    Setting {
        key: "frame_pacing",
        page: Page::Picture,
        label: "Frame pacing",
        about: "cap: the game runs as fast as it can under the caps. smooth: its frames are held to the time they have lately taken, so they come at one even rate (and frame generation's pictures with them), at some cost in average frame rate where they are uneven (larp-dilih, after larp-frontier).",
        target: Target::FramePacing,
        choices: &[c("cap", 0.0), c("smooth", 1.0)],
        when: When::Start("read once, at the first present"),
        env: Some("LARP_FRAME_PACING"),
    },
    Setting {
        key: "scaling_mode",
        page: Page::Picture,
        label: "Render scale (title's)",
        about: "The title's own render size as a part of the output size; while DLSS or FSR upscales its size is used instead.",
        // advancedGraphics.scalingMode: frame_render_ratio_by_mode_q.
        target: field(0x594, Kind::I32),
        choices: &[
            c("1/1", 0.0),
            c("1/2", 1.0),
            c("2/3", 2.0),
            c("3/4", 3.0),
            c("4/5", 4.0),
            c("5/6", 5.0),
            c("7/8", 6.0),
            c("9/10", 7.0),
            c("11/12", 8.0),
            c("14/15", 9.0),
            c("29/30", 10.0),
        ],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "taa",
        page: Page::Picture,
        label: "Temporal anti-aliasing",
        about: "The title's temporal anti-aliasing: 0 turns it off, above 0 on. Under DLSS, FSR and DittoSR the title already runs its FidelityFX path instead of its own TAA2 pass, so leave it at default (the title's own value).",
        // graphics.taa: frame_settings_apply_sharpen_taa_fsr (> 0, == 1).
        target: field(0x4CC, Kind::I32),
        choices: &[c("0", 0.0), c("1", 1.0), c("2", 2.0)],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur",
        page: Page::Picture,
        label: "Motion blur",
        about: "The title's motion blur.",
        // advancedGraphics.motionBlur: frame_settings_apply_motion_blur.
        target: field(0x56C, Kind::Bool),
        choices: SWITCH,
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur_limit",
        page: Page::Picture,
        label: "Motion blur limit",
        about: "Longest blur, the limit of the motion blur's length (the title's default is 16).",
        // advancedGraphics.motionBlurLimit: read every frame by
        // frame_settings_apply_motion_blur.
        target: field(0x570, Kind::F32),
        choices: &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "motion_blur_scale",
        page: Page::Picture,
        label: "Motion blur scale",
        about: "Strength of the motion blur, a factor on its length (the title's default is 1).",
        target: field(0x574, Kind::F32),
        choices: &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "heat_haze",
        page: Page::Picture,
        label: "Heat haze",
        about: "Experimental. Off: skips heat shimmer distortion while keeping sky and atmosphere intact.",
        target: Target::HeatHaze,
        choices: SWITCH,
        when: When::Start("the title's shaders are translated with it once, at start"),
        env: Some("LARP_HEAT_HAZE"),
    },
    Setting {
        key: "nofilter_vignette",
        page: Page::Picture,
        label: "No filter: vignette",
        about: "On: holds the title's vignette and dark screen edges at neutral (timecycle). Live. Build 1.0.2.1 only. Off by default.",
        target: Target::NoFilter(NOFILTER_VIGNETTE),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_NOFILTER_VIGNETTE"),
    },
    Setting {
        key: "nofilter_color",
        page: Page::Picture,
        label: "No filter: colour filter",
        about: "On: removes the warm yellow/green tint of the title's colour temperature (timecycle). Live. Build 1.0.2.1 only. Off by default.",
        target: Target::NoFilter(NOFILTER_COLOR),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_NOFILTER_COLOR"),
    },
    Setting {
        key: "nofilter_grain",
        page: Page::Picture,
        label: "No filter: film grain",
        about: "On: removes the film grain some of the title's screen effects add (timecycle). Live. Build 1.0.2.1 only. Off by default.",
        target: Target::NoFilter(NOFILTER_GRAIN),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_NOFILTER_GRAIN"),
    },
    Setting {
        key: "nofilter_lens",
        page: Page::Picture,
        label: "No filter: lens effects",
        about: "On: removes chromatic aberration and lens distortion from the title's screen effects (timecycle). Live. Build 1.0.2.1 only.",
        target: Target::NoFilter(NOFILTER_LENS),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_NOFILTER_LENS"),
    },
    Setting {
        key: "rain_fix",
        page: Page::Picture,
        label: "Rain fix",
        about: "On: free-roam wet weather rains again. Missions and cutscenes keep their own rain. Live. Build 1.0.2.1 only.",
        target: Target::RainFix,
        choices: SWITCH,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "gamma",
        page: Page::Picture,
        label: "Gamma",
        about: "The picture's gamma, 2.4 at the title's default of 15 (gamma x 0.0533 + 1.6).",
        // graphics.gamma: frame_render_settings_init_q at the renderer's
        // start, and frame_settings_listener_gamma_q, a listener of the
        // settings manager's, at every apply that changes it.
        target: field(0x490, Kind::U32),
        choices: &[
            c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0), c("6", 6.0), c("7", 7.0),
            c("8", 8.0), c("9", 9.0), c("10", 10.0), c("11", 11.0), c("12", 12.0), c("13", 13.0), c("14", 14.0),
            c("15", 15.0), c("16", 16.0), c("17", 17.0), c("18", 18.0), c("19", 19.0), c("20", 20.0), c("21", 21.0),
            c("22", 22.0), c("23", 23.0), c("24", 24.0), c("25", 25.0), c("26", 26.0), c("27", 27.0), c("28", 28.0),
            c("29", 29.0), c("30", 30.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "sync_interval",
        page: Page::Picture,
        label: "Sync interval",
        about: "Display refreshes a frame; it sets the frame rate only while the frame-rate cap is 0.",
        // video.vSync: frame_settings_target_fps.
        target: field(0x664, Kind::U32),
        choices: &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)],
        when: When::Reset,
        env: None,
    },
    // ambientLightingQuality (the title's default is medium): a row of values
    // per level, applied at the frame reset.
    untested("ambient_lighting_quality", "Ambient lighting quality", "Quality of the ambient lighting.", 0x494, Kind::I32, QUALITY, When::Reset),
    untested("desired_fps", "Desired frame rate", "No effect found (the title has no reader of it): A frame rate the title keeps beside the cap.", 0x49c, Kind::U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)], When::Now),
    untested("directional_shadow_quality", "Sun shadow quality", "Quality of the sun's shadows.", 0x4a0, Kind::I32, QUALITY, When::Reset),
    untested("global_illumination_quality", "Global illumination quality", "Quality of the global illumination.", 0x4a8, Kind::I32, QUALITY, When::Reset),
    untested("graphics_quality_preset", "Graphics quality preset", "No effect found (the title has no reader of it): The title's graphics preset number.", 0x4ac, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("lighting_quality", "Lighting quality", "Quality of the lighting.", 0x4b4, Kind::I32, QUALITY, When::Now),
    untested("local_shadow_quality", "Local shadow quality", "Quality of the shadows of local lights.", 0x4b8, Kind::I32, QUALITY, When::Reset),
    untested("mirror_quality", "Mirror quality", "Quality of mirror reflections.", 0x4bc, Kind::I32, QUALITY, When::Reset),
    untested("particle_quality", "Particle quality", "Quality of particles.", 0x4c0, Kind::I32, QUALITY, When::Now),
    untested("reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, QUALITY, When::Reset),
    untested("subsurface_scatter_quality", "Subsurface scattering", "Quality of subsurface scattering (skin and the like).", 0x4c8, Kind::I32, QUALITY, When::Reset),
    untested("tessellation", "Tessellation", "Tessellation level.", 0x4d0, Kind::I32, QUALITY, When::Now),
    untested("texture_quality", "Texture quality", "No effect found (the title has no reader of it): Texture quality.", 0x4d4, Kind::I32, QUALITY, When::Now),
    untested("volumetrics_quality", "Volumetrics quality", "No effect found (the title has no reader of it): Quality of volumetric effects (fog, light shafts).", 0x4d8, Kind::I32, QUALITY, When::Now),
    untested("water_quality", "Water quality", "No effect found (the title has no reader of it): Quality of water.", 0x4dc, Kind::I32, QUALITY, When::Now),
    untested("async_compute_enabled", "Asynchronous compute", "No effect found (the title has no reader of it): Lets the title run work on its asynchronous compute queue.", 0x4f0, Kind::Bool, SWITCH, When::Now),
    untested("alpha_transmission", "Light through thin surfaces", "Quality of light through thin surfaces (leaves, cloth).", 0x4f4, Kind::I32, QUALITY, When::Now),
    untested("bvh_quality", "Ray-tracing structure quality", "Quality of the ray-tracing structures. Ultra+: the title's hidden PC level (full-detail meshes; more card memory).", 0x4f8, Kind::I32, QUALITY_BVH, When::Now),
    untested("damage_models_enabled", "Damage models", "Damage models of vehicles and objects.", 0x4fc, Kind::Bool, SWITCH, When::Now),
    untested("decal_quality", "Decal quality", "Quality of decals.", 0x500, Kind::I32, QUALITY, When::Now),
    untested("decoration_texture_shift", "Decoration texture shift", "Resolution of decoration textures, as a power-of-two shift down.", 0x504, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Reset),
    untested("deepsurface_quality", "Deep surface quality", "Quality of deep surfaces (snow, mud, sand that deforms).", 0x508, Kind::I32, QUALITY, When::Reset),
    untested("directional_screen_space_shadow_quality", "Sun screen-space shadows", "Quality of the sun's screen-space shadows.", 0x50c, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("fur_display_quality", "Fur display quality", "Quality of fur.", 0x514, Kind::I32, QUALITY, When::Now),
    untested("grass_lod", "Grass detail distance", "No effect found (the title has no reader of it): Distance scale of grass detail.", 0x518, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("hair_gpu_memory_budget", "Hair memory budget", "Memory budget of hair on the card.", 0x51c, Kind::I32, QUALITY, When::Now),
    untested("hair_simulation_quality", "Hair simulation quality", "Quality of the hair simulation.", 0x520, Kind::I32, QUALITY, When::Now),
    untested("object_detail_distance", "Object detail distance", "Distance scale of object detail.", 0x524, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.15", 1.15), c("1.25", 1.25), c("1.35", 1.35), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_distance_all", "Texture distance, all", "Texture detail distance scale, all textures.", 0x528, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_distance_high_mat", "Texture distance, high mat.", "Texture detail distance scale, high-detail materials.", 0x52c, Kind::F32, &[c("0.0625", 0.0625), c("0.125", 0.125), c("0.1875", 0.1875), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("texture_distance_medium_mat", "Texture distance, medium mat.", "Texture detail distance scale, medium-detail materials.", 0x530, Kind::F32, &[c("0.125", 0.125), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("2", 2.0)], When::Now),
    untested("texture_distance_low_mat", "Texture distance, low mat.", "Texture detail distance scale, low-detail materials.", 0x534, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_distance_buildings", "Texture distance, buildings", "Texture detail distance scale, buildings.", 0x538, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_distance_objects", "Texture distance, objects", "Texture detail distance scale, objects.", 0x53c, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_distance_hd_models", "Texture distance, HD models", "Texture detail distance scale, high-detail models.", 0x540, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_distance_lone_hd", "Texture distance, lone HD", "Texture detail distance scale, high-detail models without a parent.", 0x544, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_distance_distant", "Texture distance, distant", "Texture detail distance scale, distant models.", 0x548, Kind::F32, &[c("0.5", 0.5), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("texture_distance_far_1", "Texture distance, far 1", "Texture detail distance scale, far models, level 1.", 0x54c, Kind::F32, &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("16", 16.0)], When::Now),
    untested("texture_distance_far_2", "Texture distance, far 2", "Texture detail distance scale, far models, level 2.", 0x550, Kind::F32, &[c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("32", 32.0)], When::Now),
    untested("texture_distance_far_3", "Texture distance, far 3", "Texture detail distance scale, far models, level 3.", 0x554, Kind::F32, &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("64", 64.0)], When::Now),
    untested("texture_distance_far_4", "Texture distance, far 4", "Texture detail distance scale, far models, level 4.", 0x558, Kind::F32, &[c("8", 8.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("48", 48.0), c("64", 64.0), c("128", 128.0)], When::Now),
    untested("small_cull_threshold", "Small object cull size", "Size under which small objects are not drawn.", 0x55c, Kind::F32, &[c("0", 0.0), c("0.5", 0.5), c("1", 1.0), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("texture_upgrades_a_frame", "Texture upgrades a frame", "Texture detail upgrades the streamer makes a frame at most.", 0x560, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("5", 5.0), c("10", 10.0), c("20", 20.0), c("40", 40.0)], When::Now),
    untested("texture_streaming_quality", "Texture streaming quality", "Quality of texture streaming.", 0x564, Kind::I32, QUALITY, When::Now),
    untested("lens_flares_screen_res_div_exponent", "Lens flare resolution shift", "Resolution of lens flares, as a power-of-two division of the screen.", 0x568, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)], When::Now),
    // particleLightingQuality (the title's default is low).
    untested("particle_lighting_quality", "Particle lighting quality", "Quality of the lighting of particles.", 0x578, Kind::I32, QUALITY, When::Reset),
    untested("people_texture_limit", "People texture limit", "No effect found (the title has no reader of it): Highest texture quality of people.", 0x57c, Kind::I32, QUALITY, When::Now),
    untested("people_props_texture_limit", "People props texture limit", "Highest texture quality of people's props.", 0x580, Kind::I32, QUALITY, When::Now),
    untested("pom_quality", "Parallax occlusion quality", "No effect found (the title has no reader of it): Quality of parallax occlusion mapping.", 0x584, Kind::I32, QUALITY, When::Now),
    untested("rt_directional_shadows", "Ray-traced sun shadows", "Ray-traced shadows of the sun. Full: the title's medium, high and ultra, which do the same.", 0x588, Kind::I32, LOW_FULL_AT_MEDIUM, When::Now),
    untested("rt_local_shadows", "Ray-traced local shadows", "Ray-traced shadows of local lights. Full: the title's medium, high and ultra, which do the same. Started at low, turning them on takes effect at the next start: their pool is made once, at boot.", 0x58c, Kind::I32, LOW_FULL_AT_MEDIUM, When::Now),
    untested("rt_lod_light_shadows", "Ray-traced distant lights", "Ray-traced shadows of distant lights.", 0x590, Kind::Bool, SWITCH, When::Now),
    untested("rt_dynamic_shadows", "Ray-traced moving shadows", "Ray-traced shadows of moving objects.", 0x591, Kind::Bool, SWITCH, When::Now),
    untested("shadow_alpha_shadow_quality", "See-through shadow quality", "Resolution of the shadows of see-through surfaces, as a part of the full one.", 0x59c, Kind::I32, SEE_THROUGH_SIZES, When::Now),
    untested("shadow_alpha_tinted_shadows", "Tinted see-through shadows", "Tinted shadows of see-through surfaces.", 0x5a0, Kind::Bool, SWITCH, When::Now),
    untested("shadow_grass_shadows", "Grass shadows", "Quality of grass shadows.", 0x5a4, Kind::I32, QUALITY, When::Now),
    untested("shadow_long_shadows", "Long shadows", "No effect found (the title has no reader of it): Long shadows.", 0x5a8, Kind::Bool, SWITCH, When::Now),
    untested("shadow_particle_shadows", "Particle shadows", "Shadows of particles.", 0x5a9, Kind::Bool, SWITCH, When::Now),
    untested("shadow_soft_shadows", "Soft shadows", "Soft shadows.", 0x5ac, Kind::I32, QUALITY, When::Reset),
    untested("sharpen_intensity", "Sharpening strength (adv.)", "No effect found (the title has no reader of it): A second sharpening strength, of the advanced part.", 0x5b4, Kind::F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)], When::Now),
    untested("ssro_sample_count", "Screen-space samples", "No effect found (the title has no reader of it): Samples of the screen-space reflection and occlusion.", 0x5b8, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("transfer_queues_enabled", "Transfer queues", "No effect found (the title has no reader of it): Lets the title use its transfer queues.", 0x5c4, Kind::Bool, SWITCH, When::Now),
    untested("tree_quality", "Tree quality", "Quality of trees.", 0x5c8, Kind::I32, QUALITY, When::Now),
    untested("tree_tessellation_enabled", "Tree tessellation", "Tessellation of trees.", 0x5cc, Kind::Bool, SWITCH, When::Now),
    untested("imposter_quality", "Imposter quality", "Quality of imposters (flat stand-ins for distant objects).", 0x5d0, Kind::I32, QUALITY, When::Now),
    untested("vehicle_lod_bias", "Vehicle detail bias", "Detail bias of vehicles.", 0x5d4, Kind::F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("vehicle_texture_limit", "Vehicle texture limit", "Highest texture quality of vehicles.", 0x5d8, Kind::I32, QUALITY, When::Now),
    untested("vehicle_hd_count", "High-detail vehicles", "Vehicles in high detail at once.", 0x5dc, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)], When::Now),
    untested("volumetrics_lighting_quality", "Volumetric lighting quality", "Quality of the lighting of volumetric effects.", 0x5e0, Kind::I32, QUALITY, When::Reset),
    // volumetricsRaymarchQuality (the title's default is medium).
    untested("volumetrics_raymarch_quality", "Volumetric ray-march quality", "Quality of the ray marching of volumetric effects.", 0x5e4, Kind::I32, QUALITY, When::Reset),
    untested("volumetrics_raymarch_resolution_unclamped", "Volumetric full resolution", "Ray marching of volumetric effects at an unclamped resolution.", 0x5e8, Kind::Bool, SWITCH, When::Reset),
    untested("water_lighting_quality", "Water lighting quality", "Quality of the lighting of water.", 0x5ec, Kind::I32, QUALITY, When::Reset),
    untested("water_reflection_res_x", "Water reflection width", "Width of the water reflection.", 0x5f0, Kind::I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)], When::Now),
    untested("water_reflection_res_y", "Water reflection height", "Height of the water reflection.", 0x5f4, Kind::I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)], When::Now),
    untested("water_reflection_ssr", "Water screen-space reflection", "No effect found (the title has no reader of it): Screen-space reflections on water.", 0x5f8, Kind::Bool, SWITCH, When::Now),
    untested("water_simulation_quality", "Water simulation quality", "Quality of the water simulation.", 0x604, Kind::I32, QUALITY, When::Reset),
    untested("water_surface_wave_sim_quality", "Water wave simulation", "Quality of the water surface wave simulation.", 0x608, Kind::I32, QUALITY, When::Now),
    untested("water_tessellation_quality", "Water tessellation", "Tessellation of water.", 0x60c, Kind::I32, QUALITY, When::Now),
    untested("weapon_texture_limit", "Weapon texture limit", "Highest texture quality of weapons.", 0x610, Kind::I32, QUALITY, When::Now),
    untested("world_height_shadow_quality", "Height-map shadow quality", "Quality of the world height-map shadows.", 0x614, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("map_msaa", "Map multisampling", "No effect found (the title has no reader of it): Multisampling of the map.", 0x618, Kind::Bool, SWITCH, When::Now),
    untested("vrs_enabled", "Variable-rate shading", "Variable-rate shading.", 0x619, Kind::Bool, SWITCH, When::Now),
    untested("timecycle_quality", "Time-of-day quality", "Quality of the time-of-day effects.", 0x61c, Kind::I32, QUALITY, When::Now),
    untested("texture_level_bias", "Texture level bias", "Texture level bias added by hand (below 0 sharper, above 0 blurrier).", 0x620, Kind::F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
];

#[cfg(test)]
mod renamed_tests {
    use super::{RENAMED_KEYS, SETTINGS, renamed_key};

    #[test]
    fn a_renamed_key_leads_to_an_option_and_its_old_key_is_no_option() {
        for &(old, new) in RENAMED_KEYS {
            assert!(SETTINGS.iter().any(|s| s.key == new), "{new} is no option");
            assert!(SETTINGS.iter().all(|s| s.key != old), "{old} is still an option");
            assert_eq!(renamed_key(old), Some(new));
        }
        assert_eq!(renamed_key("texture_distance_all"), None);
    }

    #[test]
    fn a_texture_distance_key_spells_its_label() {
        // "Texture distance, high mat." is texture_distance_high_mat.
        for s in SETTINGS.iter().filter(|s| s.label.starts_with("Texture distance, ")) {
            let tail: String = s.label["Texture distance, ".len()..]
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                .collect();
            let tail = tail.trim_matches('_');
            assert_eq!(s.key, format!("texture_distance_{tail}"), "{}", s.label);
        }
    }

    #[test]
    fn heat_haze_keeps_the_titles_look_unless_asked() {
        let s = super::SETTINGS.iter().find(|s| s.key == "heat_haze").expect("heat_haze setting");
        assert_eq!(s.target, super::Target::HeatHaze);
        assert_eq!(s.page, super::Page::Picture);
        assert_eq!(s.choices, super::SWITCH);
        assert_eq!(s.target.layer_default(), Some("on"));
        assert!(!s.target.in_block());
        assert!(matches!(s.when, super::When::Start(_)));
        assert_eq!(s.env, Some("LARP_HEAT_HAZE"));
        assert!(s.about.starts_with("Experimental"));
    }
}

#[cfg(test)]
mod traced_tests {
    use super::{
        FORMER_LEVELS, Kind, QUALITY, QUALITY_BVH, SETTINGS, Setting, Target, UNREAD_KEYS, When, former_levels,
        is_unread,
    };

    fn option(key: &str) -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("no option {key}"))
    }

    fn offered(key: &str) -> Vec<(&'static str, f64)> {
        option(key).choices.iter().map(|c| (c.text, c.value)).collect()
    }

    #[test]
    fn the_traced_shadow_levels_are_those_the_title_tells_apart() {
        for key in ["rt_directional_shadows", "rt_local_shadows"] {
            assert_eq!(offered(key), [("low", 0.0), ("full", 1.0)], "{key}");
        }
        assert_eq!(offered("shadow_alpha_shadow_quality"), [("1/4", 0.0), ("1/2", 1.0), ("full", 2.0)]);
        // Every level of these does something of its own.
        for key in ["local_shadow_quality", "shadow_soft_shadows", "hair_gpu_memory_budget"] {
            assert_eq!(option(key).choices, QUALITY, "{key}");
        }
    }

    #[test]
    fn a_level_of_before_reads_as_the_one_it_does_the_same_as() {
        let named = |key: &str, text: &str| option(key).choice_named(text).map(|i| option(key).choices[i].text);
        for key in ["rt_directional_shadows", "rt_local_shadows"] {
            assert_eq!(named(key, "low"), Some("low"));
            for text in ["medium", "high", "ultra", "Full"] {
                assert_eq!(named(key, text), Some("full"), "{key} = {text}");
            }
            assert_eq!(named(key, "sharp"), None);
        }
        let see = "shadow_alpha_shadow_quality";
        assert_eq!(named(see, "low"), Some("1/4"));
        assert_eq!(named(see, "medium"), Some("1/2"));
        assert_eq!(named(see, "high"), Some("full"));
        assert_eq!(named(see, "ultra"), Some("1/2"));
        let of = |key: &str, n: f64| option(key).choice_of(n).map(|i| option(key).choices[i].text);
        assert_eq!(of("rt_local_shadows", 3.0), Some("full"));
        assert_eq!(of("rt_local_shadows", 7.0), None);
        assert_eq!(of("tree_quality", 4.0), None);
    }

    #[test]
    fn the_structure_quality_offers_the_titles_hidden_ultra_plus() {
        assert_eq!(option("bvh_quality").choices, QUALITY_BVH);
        assert_eq!(&QUALITY_BVH[..QUALITY.len()], QUALITY);
        assert_eq!(offered("bvh_quality").last(), Some(&("ultra+", 4.0)));
        let named = option("bvh_quality").choice_named("Ultra+").map(|i| option("bvh_quality").choices[i].value);
        assert_eq!(named, Some(4.0));
        assert_eq!(option("bvh_quality").choice_of(4.0).map(|i| option("bvh_quality").choices[i].text), Some("ultra+"));
    }

    #[test]
    fn every_former_level_reads_as_an_offered_one() {
        for f in FORMER_LEVELS {
            let s = option(f.key);
            assert!(former_levels(f.key).is_some());
            for level in f.levels {
                assert!(s.choice_named(level.text).is_some(), "{} = {}", f.key, level.text);
                assert!(s.choice_of(level.value).is_some(), "{} = {}", f.key, level.value);
            }
        }
    }

    #[test]
    fn the_title_fields_the_menu_lacked_are_options_left_at_the_titles_value() {
        for (key, at) in [
            ("ambient_lighting_quality", 0x494),
            ("particle_lighting_quality", 0x578),
            ("volumetrics_raymarch_quality", 0x5e4),
        ] {
            let s = option(key);
            assert_eq!(s.target, Target::Field { at, kind: Kind::I32 }, "{key}");
            assert_eq!(s.choices, QUALITY, "{key}");
            assert_eq!(s.when, When::Reset, "{key}");
            // `default` writes nothing: no value of the layer's, no variable.
            assert_eq!(s.target.layer_default(), None, "{key}");
            assert_eq!(s.env, None, "{key}");
        }
    }

    #[test]
    fn unread_options_stay_and_say_that_they_do_nothing() {
        for key in UNREAD_KEYS {
            assert!(option(key).about.starts_with("No effect found"), "{key}");
        }
        for s in SETTINGS {
            assert_eq!(s.about.starts_with("No effect found"), is_unread(s.key), "{}", s.key);
        }
        assert!(!is_unread("hair_gpu_memory_budget"), "it has a reader");
    }

    #[test]
    fn no_two_options_share_a_field() {
        let mut fields: Vec<usize> = SETTINGS
            .iter()
            .filter_map(|s| match s.target {
                Target::Field { at, .. } => Some(at),
                _ => None,
            })
            .collect();
        let all = fields.len();
        fields.sort_unstable();
        fields.dedup();
        assert_eq!(fields.len(), all);
    }

    #[test]
    fn frame_warp_stays_off_and_its_reach_is_a_live_picture_option() {
        use super::{Page, SETTINGS, Target, When};
        let warp = SETTINGS.iter().find(|s| s.key == "frame_warp").unwrap();
        assert_eq!(warp.page, Page::Picture);
        assert_eq!(warp.target.layer_default(), Some("off"));
        assert_eq!(warp.choices[0].value, 0.0, "off is the first choice");
        assert!(warp.about.contains("Launcher -> Runtimes") && warp.about.contains("Off by default"));
        assert!(warp.about.contains("Streamline DLSS-G (not other FG)"));
        let reach = SETTINGS.iter().find(|s| s.key == "frame_warp_reach").unwrap();
        assert_eq!(reach.page, Page::Picture);
        assert_eq!(reach.target, Target::FrameWarpReach);
        assert_eq!(reach.target.layer_default(), Some("1.9"));
        assert!(!reach.target.in_block());
        assert_eq!(reach.when, When::Now);
        assert_eq!(reach.env, Some("LARP_FRAME_WARP_MAX_DEG"));
        let values: Vec<f64> = reach.choices.iter().map(|c| c.value).collect();
        assert_eq!(values, [1.0, 1.5, 1.9, 2.5, 3.0, 4.0]);
        for choice in reach.choices {
            assert_eq!(choice.text.parse::<f64>().unwrap(), choice.value);
        }
    }

    #[test]
    fn rain_fix_is_a_live_switch_that_follows_its_variable_by_default() {
        use super::{Page, SETTINGS, Target, When};
        let def = SETTINGS.iter().find(|s| s.key == "rain_fix").unwrap();
        assert_eq!(def.page, Page::Picture);
        assert_eq!(def.target, Target::RainFix);
        assert_eq!(def.when, When::Now);
        assert_eq!(def.choices[0].text, "off");
        assert_eq!(def.env, None, "LARP_RAIN_FIX must not lock the F10 switch");
        assert!(def.target.layer_default().is_some_and(|d| d.contains("LARP_RAIN_FIX") && d.contains("on")));
        assert!(!def.target.in_block() && def.label.len() < 32);
    }

    #[test]
    fn resolution_offers_5k2k_ultrawide() {
        use super::{SETTINGS, size, validate_output_size};
        let res = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        let at = res.choices.iter().position(|c| c.text == "5120x2160").expect("5120x2160 offered");
        assert_eq!(res.choices[at].value, size(5120, 2160));
        assert_eq!(validate_output_size(5120, 2160), Ok((5120, 2160)));
        let mut texts: Vec<_> = res.choices.iter().map(|c| c.text).collect();
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), res.choices.len(), "no preset twice");
    }

    #[test]
    fn upscaler_sharpening_defaults_to_a_light_0_2_and_keeps_off_selectable() {
        use super::{DEFAULT_SHARPENING, SETTINGS, Target};
        let s = SETTINGS.iter().find(|s| s.key == "upscaler_sharpening").unwrap();
        assert_eq!(s.target, Target::Sharpening);
        assert_eq!(s.target.layer_default(), Some("0.2"));
        assert_eq!(DEFAULT_SHARPENING, 0.2);
        // The default is one of the menu's own choices, and off stays first.
        assert!(s.choices.iter().any(|c| c.text == "0.2" && c.value == DEFAULT_SHARPENING));
        assert_eq!((s.choices[0].text, s.choices[0].value), ("off", 0.0));
    }

    #[test]
    fn nofilter_rows_are_four_live_switches_off_by_default_one_bit_each() {
        use super::{NOFILTER_ALL, Page, SETTINGS, Target, When};
        let rows: Vec<_> = SETTINGS.iter().filter(|s| matches!(s.target, Target::NoFilter(_))).collect();
        let keys: Vec<_> = rows.iter().map(|s| s.key).collect();
        assert_eq!(keys, ["nofilter_vignette", "nofilter_color", "nofilter_grain", "nofilter_lens"]);
        let mut bits = 0u8;
        for s in rows {
            let Target::NoFilter(bit) = s.target else { unreachable!() };
            assert_eq!(bit.count_ones(), 1, "{}", s.key);
            assert_eq!(bits & bit, 0, "{} shares a bit", s.key);
            bits |= bit;
            assert_eq!(s.page, Page::Picture);
            assert_eq!(s.when, When::Now);
            assert_eq!(s.target.layer_default(), Some("off"), "{}", s.key);
            assert!(!s.target.in_block());
            assert_eq!(s.choices[0].text, "off");
            assert_eq!(s.choices[0].value, 0.0);
            let env = s.env.expect("a LARP_NOFILTER_ variable");
            assert!(env.starts_with("LARP_NOFILTER_"), "{env}");
            assert!(s.label.len() < 32);
        }
        assert_eq!(bits, NOFILTER_ALL);
    }
}
