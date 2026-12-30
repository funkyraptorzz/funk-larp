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
    /// DLSS model preset for DLSS/DLAA: 1 A, 2 B, ..., 15 O (`dlss/ngx.rs`).
    DlssPreset,
    /// The driver's low latency mode (`larp_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// Native experimental Frame Warp (`render::framewarp`): 0 off
    /// (default), 1 on (NVIDIA Reflex 2, `nvngx_latewarp.dll`).
    FrameWarp,
    /// The most Frame Warp turns a frame, in degrees
    /// (`render::framewarp::set_reach`): 1.0 to 4.0, default 1.9.
    FrameWarpReach,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// Which sharpening filter runs on DLSS output (`larp_gpu::sharpen`):
    /// 0 AMD RCAS (default), 1 AMD CAS.
    Sharpener,
    /// DLSS Ray Reconstruction: 0 off, 1 on.
    RayReconstruction,
    /// DLSS 5 neural rendering on the finished picture
    /// (`larp_gpu::dlss::nr`, experimental): 0 off, 1 on.
    NeuralRendering,
    /// The size its model works at, each side as a part of the picture's
    /// (`larp_gpu::dlss::nr::ask_scale`): 1, 0.75 or 0.5.
    NeuralRenderingScale,
    /// The pictures frame generation makes to each of the title's frames
    /// (`larp_gpu::dlssfg`): 0 none, 1 to 3.
    FrameGeneration,
    /// What generates them (`hustler-pc` `streamline`): 1 DLSS, 5 Skodar's way of it, 6 XeSS.
    FrameGenerator,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`larp_gpu::cardmem` `ask_texture_drop`): 0 to 2.
    TextureDetail,
    /// crsN's lit windows and street lamps at night: 0 off, 1 on, from the
    /// next start on.
    NightLights,
    /// How much softer than the title asks its upscaler's samplers are (`hustler-pc` `render::samplers`), in levels:
    /// 0, 0.5, 1 or 2 (all of what it adds for the upscaler left out).
    TextureSharpness,
    /// More than one generated picture between two on an RTX 40 (`hustler-pc` `streamline::unlock`): 0 off, 1 on.
    MfgUnlocker,
    /// The title's first-person camera: 0 off, 1 on.
    FirstPerson,
    /// The black bars of cutscenes and the idle camera left out (`hustler-pc` `engine::letterbox`): 0 off, 1 on.
    NoLetterbox,
    /// Horizontal field of view in whole degrees at 16:9 while on foot in first person. Default leaves the camera alone.
    FirstPersonFovOnFoot,
    /// Horizontal field of view in whole degrees at 16:9 while in a vehicle in first person. Default leaves the camera alone.
    FirstPersonFovVehicle,
    /// One group of the title's screen filters held at its neutral
    /// timecycle values (`hustler-pc` `engine::timecycle`, native nofilter): the
    /// group's bit ([`NOFILTER_VIGNETTE`] ...); 0 the title's, 1 off.
    NoFilter(u8),
    /// Dynamic summer yellow-green tint cap (`engine::timecycle`, Leonida): 0 off, 1 on.
    NoYellowTint,
    /// Custom timecycle color filter look (`engine::timecycle`, Leonida): 0 off, 1..=11 preset.
    ColorFilter,
    /// Strength of the active color filter (`engine::timecycle`): 0.1..=1.0.
    ColorFilterStrength,
    /// Non-linear smooth left-stick steering curve in vehicles (`hustler-input`): 0 off, 1 on.
    SmoothSteering,
    /// DualSense 6-axis gyro aim while holding L2 on foot (`hustler-input`): 0 off, 1 on.
    GyroAim,
    /// DualSense gyro aim sensitivity multiplier (`hustler-input`): 0.25..=3.0.
    GyroSensitivity,
    /// One of the title's screen effects ([`ScreenEffect`]): 0 left out, 1 kept (the
    /// title's own look).
    ScreenEffect(ScreenEffect),
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
    /// Where the radar stands in an output wider than 16:9: 0 at the edge of
    /// the interface, which is 16:9 in the middle, 1 at that of the screen.
    HudPlacement,
    /// The radar's size in such an output, as a part of the title's.
    HudScale,
    /// How the presentation window is shown (`larp_gpu::ask_display_mode`):
    /// 0 windowed, 1 borderless fullscreen (default; Alt+Enter toggles).
    DisplayMode,
    /// HDR10 output (`larp_gpu::hdr::ask_hdr`): 0 off (SDR), 1 on (HDR10).
    Hdr,
    /// How bright white is, in nits, in what the title makes no HDR version of (its interface, films, the panels).
    HdrWhite,
    /// The screen's brightest, in nits, as the title is told; 0: what the screen says of itself.
    HdrBrightest,
    /// So many stops brighter (or darker) the finished picture is, without the interface.
    Exposure,
    /// Composite draw distance scale (`lod_scale`, `grass_lod`, and inverse
    /// `small_cull_threshold` for `< 100%`) applied dynamically to un-overridden fields.
    DrawScale,
    /// Live ambient & scenario pedestrian crowd density multiplier (`larp_hle::population`).
    CrowdDensity,
    /// Live road & parked vehicle traffic density multiplier (`larp_hle::population`).
    TrafficDensity,
    /// The engine's async compute: 0 off, 1 kept, with the five recording threads it needs.
    AsyncCompute,
    /// The F9 performance overlay that is there from the start: 0 none,
    /// 1 the medium one, 2 the small one.
    Figures,
    /// F9 performance overlay size relative to the monitor's text scale.
    PanelScale,
    /// The corner the F9 performance overlay sits in: 0 top left, 1 top
    /// right, 2 bottom left, 3 bottom right.
    PanelCorner,
    /// How much its ground covers, of what it can.
    PanelOpacity,
    /// The colour of its ground, by its place in the choices.
    PanelColour,
    /// The frame time and the slowest hundredth in the small one: 0 off, 1 on.
    PanelDetail,
    /// How large the text of the menu is.
    MenuText,
    /// How much of the game shows through the ground of the menu.
    MenuSee,
    /// What a PlayStation pad does (`hustler_input::controller`).
    Controller(Controller),
    /// The language of the menu (`larp_core::i18n`), by its place in the choices.
    Language,
}

/// What of a PlayStation pad an option is for ([`Target::Controller`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Controller {
    /// The PS5's haptic sounds in a DualSense's grips: 0 off, 1 on,
    /// [`BY_ITSELF`] with a PlayStation pad.
    Haptics,
    /// How strong they are, in dB.
    HapticsGain,
    /// What the PS5 plays on the speaker in the pad: 0 off, 1 on.
    Speaker,
    /// A DualSense's triggers, its light bar by the game and the PS5's
    /// vibration: as [`Controller::Haptics`].
    Triggers,
    /// How strong the triggers' resistance is: 0 strong, 1 medium, 2 weak,
    /// 3 none.
    TriggerStrength,
    /// The light bar: red, green and blue as 0xRRGGBB, or -1 for the game's.
    LightBar,
    /// Swipes on the touchpad: 0 off, 1 on, 2 on and with a click of its
    /// right half as Menu.
    Touchpad,
    /// Hold View (or DualSense touchpad click) alone for 0.5 s to toggle
    /// first-person view: 0 off, 1 on.
    ViewFirstPerson,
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

/// The choice "auto" of a [`Controller`]'s: on with a PlayStation pad. (No
/// small number: `LARP_DS_TRIGGERS` has tests at 2 and 3.)
pub const BY_ITSELF: f64 = 9.0;

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default; `None` for a field of the title's, whose default is the
    /// title's value.
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("dlss"),
            Target::UpscalerScale => Some("quality"),
            Target::DlssPreset => Some("M"),
            Target::Sharpening => Some("off"),
            Target::RayReconstruction => Some("off"),
            Target::NeuralRendering => Some("off"),
            Target::NeuralRenderingScale => Some("100%"),
            Target::Sharpener => Some("rcas"),
            Target::Reflex => Some("on"),
            Target::FrameWarp => Some("off"),
            Target::FrameWarpReach => Some("1.9"),
            Target::AsyncCompute => Some("off"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerator => Some("dlss"),
            Target::TextureDetail => Some("full"),
            Target::NightLights => Some("off"),
            Target::TextureSharpness => Some("sharp"),
            Target::MfgUnlocker => Some("off"),
            Target::FirstPerson => Some("off"),
            Target::NoLetterbox => Some("off"),
            Target::FirstPersonFovOnFoot | Target::FirstPersonFovVehicle => Some("game"),
            Target::NoFilter(_) | Target::NoYellowTint | Target::ColorFilter | Target::SmoothSteering | Target::GyroAim => Some("off"),
            Target::ColorFilterStrength => Some("100%"),
            Target::GyroSensitivity => Some("1.0"),
            Target::ScreenEffect(_) => Some("on"),
            Target::HudPlacement => Some("centered"),
            Target::DisplayMode => Some("borderless"),
            Target::Hdr => Some("off"),
            Target::HdrWhite => Some("150"),
            Target::HdrBrightest => Some("screen"),
            Target::Exposure => Some("0"),
            Target::DrawScale | Target::CrowdDensity | Target::TrafficDensity | Target::PanelScale | Target::HudScale => Some("100%"),
            Target::Figures => Some("off"),
            Target::PanelOpacity => Some("100%"),
            Target::PanelCorner => Some("top right"),
            Target::PanelColour => Some("hustler"),
            Target::PanelDetail => Some("on"),
            Target::MenuText => Some("small"),
            Target::MenuSee => Some("0%"),
            Target::Controller(Controller::Haptics | Controller::Triggers) => Some("auto"),
            Target::Controller(Controller::HapticsGain) => Some("20 dB"),
            Target::Controller(Controller::Speaker | Controller::Touchpad | Controller::ViewFirstPerson) => Some("on"),
            Target::Controller(Controller::TriggerStrength) => Some("strong"),
            Target::Controller(Controller::LightBar) => Some("dynamic"),
            Target::Language => Some("auto"),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } | Target::DrawScale => true,
            Target::UpscalerScale
            | Target::DlssPreset
            | Target::Reflex
            | Target::FrameWarp
            | Target::FrameWarpReach
            | Target::Upscaler
            | Target::Sharpening
            | Target::Sharpener
            | Target::RayReconstruction
            | Target::NeuralRendering
            | Target::NeuralRenderingScale
            | Target::FrameGeneration
            | Target::FrameGenerator
            | Target::TextureDetail
            | Target::NightLights
            | Target::TextureSharpness
            | Target::MfgUnlocker
            | Target::FirstPerson
            | Target::NoLetterbox
            | Target::FirstPersonFovOnFoot
            | Target::FirstPersonFovVehicle
            | Target::NoFilter(_)
            | Target::NoYellowTint
            | Target::ColorFilter
            | Target::ColorFilterStrength
            | Target::SmoothSteering
            | Target::GyroAim
            | Target::GyroSensitivity
            | Target::ScreenEffect(_)
            | Target::HudPlacement
            | Target::HudScale
            | Target::DisplayMode
            | Target::Hdr
            | Target::HdrWhite
            | Target::HdrBrightest
            | Target::Exposure
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::AsyncCompute
            | Target::Figures
            | Target::PanelScale
            | Target::PanelCorner
            | Target::PanelOpacity
            | Target::PanelColour
            | Target::PanelDetail
            | Target::MenuText
            | Target::MenuSee
            | Target::Controller(_)
            | Target::Language => false,
        }
    }
}

/// One of the title's screen effects the layer can leave out ([`Target::ScreenEffect`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenEffect {
    /// Depth of field: the circle of confusion made 0 (`larp_gpu::shader_cache`).
    DepthOfField,
    /// The vignette of the final composite (`larp_gpu::shader_cache`).
    Vignette,
    /// The darker vignette when aiming or moving fast (`apps/larp` `hooks::aim_vignette`).
    AimVignette,
    /// The screen gradient behind the dark screen edges, in the composite and the
    /// local-exposure grid (`larp_gpu::shader_cache`).
    DarkEdges,
    /// Heat-haze shimmer distortion in `PS_EarlyComposite_HeatHaze_*` and
    /// `CS_*ApplyDiffusionInScattering_HeatHaze` (`larp_gpu::shader_cache`).
    HeatHaze,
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

/// The output sizes in the title's own fixed mode list (all 16:9). Any
/// other size of the Resolution option ([`WIDE_SIZES`]) has to be put into
/// that list before the title runs (`hustler-pc`'s `engine::wide`).
pub const TITLE_SIZES: [(u32, u32); 5] = [
    (3840, 2160),
    (2560, 1440),
    (1920, 1080),
    (1664, 936),
    (1280, 720),
];

/// The sizes wider than 16:9 that the Resolution option has as well: 21:9
/// and 32:9 screens.
pub const WIDE_SIZES: [(u32, u32); 5] = [
    (5120, 2160),
    (5120, 1440),
    (3840, 1600),
    (3440, 1440),
    (2560, 1080),
];

/// Whether the title lists `(width, height)` itself ([`TITLE_SIZES`]).
pub fn title_lists(width: u32, height: u32) -> bool {
    TITLE_SIZES.contains(&(width, height))
}

/// The largest the title's UI plane (its second set of back buffers) gets
/// for a `width` x `height` output, for the back-buffer budget: 3840x2160
/// for the sizes it lists; for any other, the size `larp-ultrawide` lays
/// the UI out at with default HUD scale, including the pause map adjustment
/// at native scale. On Series S the patches set the plane's target to this
/// size while `larp_hle` keeps `uiResolution` at 3840x2160.
pub fn ui_plane(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 || title_lists(width, height) {
        return (3840, 2160);
    }
    let (w, h) = (f64::from(width), f64::from(height));
    let mut k = (2160.0 / h)
        .max(3840.0 / w)
        .max(1.0)
        .min(16384.0 / w.max(h));
    if (k - 1.0).abs() <= 1e-3 {
        if u64::from(width) * 9 == u64::from(height) * 16 {
            return (width, height);
        }
        k = 1.01;
    }
    ((w * k).round() as u32, (h * k).round() as u32)
}

/// The size a `LARP_RESOLUTION`-style text names, if it is one of the
/// Resolution option's choices (case ignored, e.g. `2560x1600`).
pub fn output_choice(text: &str) -> Option<(u32, u32)> {
    let def = SETTINGS
        .iter()
        .find(|s| matches!(s.target, Target::OutputSize { .. }))?;
    def.choices
        .iter()
        .find(|c| c.text.eq_ignore_ascii_case(text.trim()))
        .map(|c| size_of(c.value))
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
    /// At the next start, for the reason given. Only [`Setting::at_launch`]
    /// options are excluded from the file and menu.
    Start(&'static str),
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code, and the layer's
    /// own option.
    Picture,
    /// What a PlayStation pad does.
    Controller,
    /// Fields the title reads whose effect on this host is not known.
    Untested,
    /// Fields no code of the title reads while it runs, nor looks up by
    /// name: a trace of the title's settings code (build 1.0.2.1) found no
    /// reader of them. Not offered by the menu and not written; a settings
    /// file's value for one is said in the log and let go.
    Unread,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as the field's kind; for one of the layer's own options, as its
/// [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option: of the file and the menu, or given at the launch alone
/// ([`Setting::at_launch`]).
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key (ours, not the title's); the option's name in the log.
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
    /// Parsed and preserved in settings.ini, never listed by either settings UI.
    pub const fn ini_only(&self) -> bool {
        false
    }

    /// The offered choice of the number `n`, or the one the title does the
    /// same with ([`FORMER_LEVELS`]); none for a number it does not take.
    pub fn choice_of(&self, n: f64) -> Option<usize> {
        let at = |v: f64| self.choices.iter().position(|c| (c.value - v).abs() < 1e-4);
        at(n).or_else(|| {
            let &(_, now) = former_levels(self.key)?.same.iter().find(|&&(was, _)| (was - n).abs() < 1e-4)?;
            at(now)
        })
    }

    /// The offered choice named `text` (any case), or the one a level of
    /// before so named reads as ([`FORMER_LEVELS`]).
    pub fn choice_named(&self, text: &str) -> Option<usize> {
        if let Some(i) = self.choices.iter().position(|c| c.text.eq_ignore_ascii_case(text)) {
            return Some(i);
        }
        let level = former_levels(self.key)?.levels.iter().find(|c| c.text.eq_ignore_ascii_case(text))?;
        self.choice_of(level.value)
    }

    /// Whether the option is given at the launch alone, by its environment
    /// variable: the output size, which the launcher passes through
    /// `LARP_RESOLUTION` instead of writing into `settings.ini`.
    pub const fn at_launch(&self) -> bool {
        matches!(self.target, Target::OutputSize { .. })
    }
}

/// An option given at the launch alone has a variable to be given by.
const _: () = {
    let mut i = 0;
    while i < SETTINGS.len() {
        assert!(!SETTINGS[i].at_launch() || SETTINGS[i].env.is_some());
        i += 1;
    }
};

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

// Keep the INI text and the slider's numeric steps identical.
macro_rules! degrees {
    ($($angle:literal),+ $(,)?) => {
        &[$(c(stringify!($angle), $angle as f64)),+]
    };
}

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// The title's quality levels (its enum table 0x146D70D18 also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];
/// [`QUALITY`] and the table's level 4 as `ultra+`, for the ray-tracing structures alone
/// (`bvh_quality`). What 4 does there was not read here: larp-rt-ultra's guide (sov87) reads a
/// case of its own for it in the title's code (the detailed meshes at full size for rays, 16 of
/// 16 slices, wider build radii) and offers it the same way. The engine's own pools hold it only
/// with what `hustler_pc` `engine::ultra_plus` changes.
const BVH_QUALITY: &[Choice] =
    &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0), c("ultra+", 4.0)];
/// [`QUALITY`] and `higher` between high and ultra, for the global illumination alone
/// (`global_illumination_quality`): the title's ultra with its screen probes every 16 pixels,
/// two a cell at scale 2.0 (larp-rt-ultra's `16px`, sov87), four times the probes of high's 32
/// pixels and a quarter of ultra's 8. The field takes the title's levels only: [`GI_HIGHER`] is
/// given to it as ultra ([`gi_title_level`]), and `hustler_pc` `engine::reflections` puts higher's
/// probes in Ultra's row of the ray-tracing quality table before each reset of the reflections.
const GI_QUALITY: &[Choice] =
    &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("higher", GI_HIGHER), c("ultra", 3.0)];
/// The global illumination's `higher` ([`GI_QUALITY`]): a number of ours, between high's and
/// ultra's, that no field of the title holds.
pub const GI_HIGHER: f64 = 2.5;
/// Where the global illumination's level (i32) lies in the settings block.
pub const GI_AT: usize = 0x4a8;

/// Whether a value of the global illumination's level is [`GI_HIGHER`].
pub fn is_gi_higher(v: f64) -> bool {
    (v - GI_HIGHER).abs() < 1e-4
}

/// The level the title's field is given for a value of the global illumination's: [`GI_HIGHER`]
/// as ultra (3), any other as it is.
pub fn gi_title_level(v: f64) -> f64 {
    if is_gi_higher(v) { 3.0 } else { v }
}

// The levels of options whose [`QUALITY`] levels the title does not all tell
// apart, by a trace of its settings code (build 1.0.2.1): levels that do the
// same are offered as one, at the lowest of their values (for the top one, the
// trace's highest level that still changes anything), and [`FORMER_LEVELS`]
// reads the others as it.

/// Low, or the whole effect at the title's medium (high and ultra do the
/// same): lighting, water lighting, reflections, light through thin
/// surfaces, grass shadows and the ray-traced sun and local shadows. The
/// title's low is not necessarily off: for reflections it halves a size the
/// others set (128 rather than 256).
const LOW_FULL_AT_MEDIUM: &[Choice] = &[c("low", 0.0), c("full", 1.0)];
/// Low (the title's medium does the same), or the whole effect at its high
/// (ultra does the same): subsurface scattering, decals, fur.
const LOW_FULL_AT_HIGH: &[Choice] = &[c("low", 0.0), c("full", 2.0)];
/// Imposters: the title's low and medium do the same.
const IMPOSTER_LEVELS: &[Choice] = &[c("low", 0.0), c("high", 2.0), c("ultra", 3.0)];
/// The sun's shadow map, texels a side, in order of size: the title's medium
/// (1280) is below its low (1536).
const SUN_SHADOW_SIZES: &[Choice] = &[c("1280", 1.0), c("1536", 0.0), c("2048", 2.0), c("4096", 3.0)];
/// What goes with ray-traced shadows at `full`: their option, the option that
/// draws the same shadows without rays, and its value then (both drawn is
/// work twice over). The menu sets them together.
pub const WITH_FULL: &[(&str, &str, &str)] = &[
    ("rt_local_shadows", "local_shadow_quality", "low"),
    ("rt_directional_shadows", "directional_shadow_quality", "1536"),
    ("rt_directional_shadows", "directional_screen_space_shadow_quality", "0"),
];
/// The see-through shadows' resolution, as a part of the full one: the
/// title's ultra is a half again, below its high, so it is not offered.
const SEE_THROUGH_SIZES: &[Choice] = &[c("1/4", 0.0), c("1/2", 1.0), c("full", 2.0)];
/// A strength from 0 to 1: the title takes any number above 1 as 1.
const UNIT_STRENGTH: &[Choice] = &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0)];
/// The numbers the screen-space and height-map shadows offered before.
const FOUR_NUMBERS: &[Choice] = &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)];

/// How the levels of an option were before they were merged or put in order
/// of what they do ([`FORMER_LEVELS`]).
#[derive(Debug)]
pub struct Former {
    pub key: &'static str,
    /// The levels a settings file of before may name.
    pub levels: &'static [Choice],
    /// Values the title does the same with as an offered one: the value,
    /// then the offered value.
    pub same: &'static [(f64, f64)],
}

const fn was(key: &'static str, levels: &'static [Choice], same: &'static [(f64, f64)]) -> Former {
    Former { key, levels, same }
}

/// Options whose levels were merged or put in order of what they do, so that
/// a settings file of before reads as it did: a level the title
/// does the same with as an offered one reads as that one, and the
/// see-through shadows' ultra, a half resolution, as their `1/2`.
pub const FORMER_LEVELS: &[Former] = &[
    was("directional_shadow_quality", QUALITY, &[]),
    was("lighting_quality", QUALITY, &[(2.0, 1.0), (3.0, 1.0)]),
    was("reflection_quality", QUALITY, &[(2.0, 1.0), (3.0, 1.0)]),
    was("subsurface_scatter_quality", QUALITY, &[(1.0, 0.0), (3.0, 2.0)]),
    was("alpha_transmission", QUALITY, &[(2.0, 1.0), (3.0, 1.0)]),
    was("decal_quality", QUALITY, &[(1.0, 0.0), (3.0, 2.0)]),
    was("directional_screen_space_shadow_quality", FOUR_NUMBERS, &[(2.0, 1.0), (3.0, 1.0)]),
    was("fur_display_quality", QUALITY, &[(1.0, 0.0), (3.0, 2.0)]),
    was("rt_directional_shadows", QUALITY, &[(2.0, 1.0), (3.0, 1.0)]),
    was("rt_local_shadows", QUALITY, &[(2.0, 1.0), (3.0, 1.0)]),
    was("shadow_alpha_shadow_quality", QUALITY, &[(3.0, 1.0)]),
    was("shadow_grass_shadows", QUALITY, &[(2.0, 1.0), (3.0, 1.0)]),
    was("imposter_quality", QUALITY, &[(1.0, 0.0)]),
    was("water_lighting_quality", QUALITY, &[(2.0, 1.0), (3.0, 1.0)]),
    was("world_height_shadow_quality", FOUR_NUMBERS, &[(2.0, 1.0), (3.0, 1.0)]),
    was("panel_corner", &[c("left", 0.0), c("right", 1.0)], &[]),
];

/// How an option's levels were before ([`FORMER_LEVELS`]); none for an
/// option whose levels are as they were.
pub fn former_levels(key: &str) -> Option<&'static Former> {
    FORMER_LEVELS.iter().find(|f| f.key == key)
}

const DRAW_SCALE: &[Choice] = &[
    c("20%", 0.20),
    c("30%", 0.30),
    c("40%", 0.40),
    c("50%", 0.50),
    c("60%", 0.60),
    c("70%", 0.70),
    c("80%", 0.80),
    c("90%", 0.90),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
];
const PANEL_SCALES: &[Choice] = &[
    c("50%", 0.50),
    c("75%", 0.75),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
    c("200%", 2.0),
    c("250%", 2.5),
];

/// Off, on, or on with a PlayStation pad.
const BY_ITSELF_OR_NOT: &[Choice] = &[c("off", 0.0), c("on", 1.0), c("auto", BY_ITSELF)];
/// How strong a DualSense's haptics are.
const HAPTICS_GAINS: &[Choice] = &[
    c("0 dB", 0.0),
    c("4 dB", 4.0),
    c("6 dB", 6.0),
    c("8 dB", 8.0),
    c("10 dB", 10.0),
    c("12 dB", 12.0),
    c("14 dB", 14.0),
    c("16 dB", 16.0),
    c("18 dB", 18.0),
    c("20 dB", 20.0),
    c("22 dB", 22.0),
    c("24 dB", 24.0),
];
/// The game's own light bar colours (its control settings), and none.
const LIGHT_BARS: &[Choice] = &[
    c("dynamic", -1.0),
    c("off", 0.0),
    c("blue", 0x00_0040 as f64),
    c("red", 0xFF_0000 as f64),
    c("amber", 0x94_4F00 as f64),
    c("magenta", 0xF3_30D9 as f64),
    c("white", 0xFF_FFFF as f64),
];

/// The F9 overlays. (Fidelity's numbers for them.)
const FIGURES: &[Choice] = &[c("off", 0.0), c("small", 2.0), c("medium", 1.0)];
/// The F9 overlay's corner.
const PANEL_CORNERS: &[Choice] = &[c("top left", 0.0), c("top right", 1.0), c("bottom left", 2.0), c("bottom right", 3.0)];
const PARTS: &[Choice] = &[c("0%", 0.0), c("25%", 0.25), c("50%", 0.5), c("75%", 0.75), c("100%", 1.0)];
/// The colours of a panel's ground: its own, and Fidelity's (`hustler-pc`'s `panels::page::GROUNDS`).
const PANEL_COLOURS: &[Choice] = &[
    c("hustler", 0.0),
    c("black", 1.0),
    c("plum", 2.0),
    c("graphite", 3.0),
    c("navy", 4.0),
    c("petrol", 5.0),
    c("forest", 6.0),
    c("wine", 7.0),
    c("violet", 8.0),
    c("brown", 9.0),
    c("midnight", 10.0),
];
const TEXT_SIZES: &[Choice] = &[c("small", 1.0), c("medium", 1.12), c("large", 1.25), c("extra large", 1.4)];
const SEE_THROUGH: &[Choice] = &[
    c("0%", 0.0),
    c("10%", 0.1),
    c("20%", 0.2),
    c("30%", 0.3),
    c("40%", 0.4),
    c("50%", 0.5),
    c("60%", 0.6),
    c("70%", 0.7),
    c("80%", 0.8),
];

const DENSITY_SCALE: &[Choice] = &[
    c("0%", 0.0),
    c("10%", 0.10),
    c("25%", 0.25),
    c("40%", 0.40),
    c("50%", 0.50),
    c("65%", 0.65),
    c("75%", 0.75),
    c("85%", 0.85),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
];

const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

const fn controller(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    what: Controller,
    choices: &'static [Choice],
    env: &'static str,
) -> Setting {
    Setting { key, page: Page::Controller, label, about, target: Target::Controller(what), choices, when: When::Now, env: Some(env) }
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

/// A field of [`Page::Unread`]: kept here with where it lies and what it
/// was offered as, but neither offered nor written.
const fn unread(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting { key, page: Page::Unread, label, about, target: field(at, kind), choices, when, env: None }
}

/// Keys of options renamed so that the file's key spells the menu's label
/// (old key, current key), as Fidelity names them; Hustler up to d137 has the
/// old ones. A settings file with an old key still loads: the line is read,
/// and saved again, under the current key.
pub const RENAMED_KEYS: &[(&str, &str)] = &[
    ("panel_side", "panel_corner"),
    ("first_person_fov", "fov_first_on_foot"),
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

/// Every option: those of the file and the menu in their order there, and
/// the one given at the launch alone. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and the HDR
/// fields (the layer's swap chain is not an HDR one).
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "resolution",
        page: Page::Picture,
        label: "Resolution",
        about: "Output size the title renders at: its window, its back buffers and the targets sized from the output. In one wider than 16:9 the HUD and the menus stay 16:9, in the middle. Takes effect at the next start; the game must be restarted.",
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        choices: &[
            c("5120x2160", size(5120, 2160)),
            c("5120x1440", size(5120, 1440)),
            c("3840x2160", size(3840, 2160)),
            c("3840x1600", size(3840, 1600)),
            c("3440x1440", size(3440, 1440)),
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
        key: "hud_placement",
        page: Page::Picture,
        label: "HUD placement",
        about: "Experimental. In a resolution wider than 16:9: the radar at the edge of the 16:9 HUD in the middle, or at that of the screen.",
        target: Target::HudPlacement,
        choices: &[c("centered", 0.0), c("screen edges", 1.0)],
        when: When::Now,
        env: Some("LARP_HUD_PLACEMENT"),
    },
    Setting {
        key: "hud_scale",
        page: Page::Picture,
        label: "HUD scale",
        about: "Experimental. In a resolution wider than 16:9: the radar's size, which stays at the bottom left.",
        target: Target::HudScale,
        choices: &[c("50%", 0.5), c("75%", 0.75), c("100%", 1.0), c("125%", 1.25), c("150%", 1.5)],
        when: When::Now,
        env: Some("LARP_HUD_SCALE"),
    },
    Setting {
        key: "display_mode",
        page: Page::Picture,
        label: "Window mode",
        about: "Borderless: fills the whole monitor with Direct Flip and instant Alt+Tab (default). Windowed: standard movable window with a frame. Alt+Enter toggles while playing.",
        target: Target::DisplayMode,
        choices: &[c("borderless", 1.0), c("windowed", 0.0)],
        when: When::Now,
        env: Some("LARP_DISPLAY_MODE"),
    },
    Setting {
        key: "hdr",
        page: Page::Picture,
        label: "HDR10",
        about: "HDR10 output (BT.2020 PQ). Requires Windows HDR turned on for your display; falls back cleanly to SDR otherwise.",
        target: Target::Hdr,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Start("the title queries HDR capability once at startup"),
        env: Some("LARP_HDR"),
    },
    Setting {
        key: "hdr_interface_white",
        page: Page::Picture,
        label: "HDR10: white of the interface",
        about: "How bright white is, in nits, in what the game makes no HDR version of: its interface, its films and these panels. Only with HDR10 on.",
        target: Target::HdrWhite,
        choices: &[c("100", 100.0), c("150", 150.0), c("203", 203.0), c("250", 250.0), c("300", 300.0), c("400", 400.0)],
        when: When::Now,
        env: Some("LARP_HDR_PAPER_WHITE"),
    },
    Setting {
        key: "hdr_brightest",
        page: Page::Picture,
        label: "HDR10: the screen's brightest",
        about: "The brightest the game makes its picture for, in nits. Default is what the screen says of itself, which some say wrong or not at all.",
        target: Target::HdrBrightest,
        choices: &[
            c("screen", 0.0),
            c("400", 400.0),
            c("600", 600.0),
            c("800", 800.0),
            c("1000", 1000.0),
            c("1500", 1500.0),
            c("2000", 2000.0),
            c("4000", 4000.0),
        ],
        when: When::Start("the title asks for it once at startup"),
        env: Some("LARP_HDR_MAX_NITS"),
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Makes the finished picture brighter or darker by so many stops. The interface stays as it is. 0 leaves the picture alone.",
        target: Target::Exposure,
        choices: &[
            c("-2", -2.0),
            c("-1.5", -1.5),
            c("-1", -1.0),
            c("-0.75", -0.75),
            c("-0.5", -0.5),
            c("-0.25", -0.25),
            c("0", 0.0),
            c("0.25", 0.25),
            c("0.5", 0.5),
            c("0.75", 0.75),
            c("1", 1.0),
            c("1.5", 1.5),
            c("2", 2.0),
        ],
        when: When::Now,
        env: Some("LARP_EXPOSURE"),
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
        // (Hustler, 12-12: up to 240 in the menu too, for frame generation's headroom; the launch's
        // LARP_FRAME_RATE already took any value. Added after the console's four, which keep their places.)
        choices: &[
            c("20", 20.0),
            c("30", 30.0),
            c("40", 40.0),
            c("60", 60.0),
            c("120", 120.0),
            c("144", 144.0),
            c("240", 240.0),
            c("uncapped", 1000.0),
        ],
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "Off uses the game's own upscaler (TAAU). DLSS uses NVIDIA DLSS / DLSS Super Resolution; FSR uses AMD FidelityFX Super Resolution 3.1 / 4; pick a mode below to set the render size (Native is DLAA).",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0)],
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Render size DLSS uses: Native is DLAA (full resolution), Quality draws 2/3 of the width and height, down to Ultra Performance at 1/3. Only applies when Upscaler is DLSS.",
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
        key: "dlss_preset",
        page: Page::Picture,
        label: "DLSS preset",
        about: "NVIDIA DLSS model preset from A to O (the usual lettered presets). M is the default; applies to DLSS and DLAA. NVIDIA marks A to I, N and O as removed or deprecated.",
        target: Target::DlssPreset,
        choices: &[
            c("A", 1.0),
            c("B", 2.0),
            c("C", 3.0),
            c("D", 4.0),
            c("E", 5.0),
            c("F", 6.0),
            c("G", 7.0),
            c("H", 8.0),
            c("I", 9.0),
            c("J", 10.0),
            c("K", 11.0),
            c("L", 12.0),
            c("M", 13.0),
            c("N", 14.0),
            c("O", 15.0),
        ],
        when: When::Now,
        env: Some("LARP_DLSS_PRESET"),
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening of the picture that DLSS or Ray Reconstruction made, by AMD's RCAS. None with the game's own upscaler. Off by default: it is a matter of taste.",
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
        key: "upscaler_sharpener",
        page: Page::Picture,
        label: "DLSS sharpener",
        about: "Sharpening filter used with DLSS: AMD RCAS (anti-ringing + denoise, default) or AMD CAS (contrast-adaptive micro-contrast). Switches live.",
        target: Target::Sharpener,
        choices: &[c("rcas", 0.0), c("cas", 1.0)],
        when: When::Now,
        env: Some("LARP_SHARPENER"),
    },
    Setting {
        key: "ray_reconstruction",
        page: Page::Picture,
        label: "Ray Reconstruction",
        about: "DLSS takes the noise out of ray-traced light, reflections and shadows itself, in the place of the game's own filters. Needs the upscaler DLSS and nvngx_dlssd.dll in the folder dlss; without them DLSS Super Resolution stays. Costs some of the card's time.",
        target: Target::RayReconstruction,
        choices: &[c("off", 0.0), c("on", 1.0)],
        when: When::Start("its model is loaded, and the programs for it are chosen, once when the game starts"),
        env: Some("LARP_RR"),
    },
    Setting {
        key: "neural_rendering",
        page: Page::Picture,
        label: "Neural Rendering (DLSS 5)",
        about: "Off by default. Native Windows + upscaler. Get Runtimes in System. RTX 50 uses NVIDIA-signed NGX. RTX 20/30/40 uses hash-pinned openNR.",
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
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Generated pictures between the game's frames: from 2x (1 generated) to 6x (5 generated), as many as the card makes. RTX 40 cards make 2x, and more with the MFG Unlocker below. Uses NVIDIA Streamline; needs Upscaler set to DLSS and Reflex on. RTX 30 needs the MFG Unlocker winmm.dll. Off and the count change at once in a game that was started with it.",
        target: Target::FrameGeneration,
        choices: &[c("off", 0.0), c("2x", 1.0), c("3x", 2.0), c("4x", 3.0), c("5x", 4.0), c("6x", 5.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION"),
    },
    Setting {
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "DLSS: NVIDIA DLSS Frame Generation through Hustler's Streamline path. Skodar: the Skodar FrameGen path, where Streamline's own proxy swap chain shows and paces generated frames. XeSS: Intel's XeSS Frame Generation, new and little tried; it needs an RTX card with DLSS as the upscaler, makes 2x, and its files lie in bin\\xess. RTX 30 needs the MFG Unlocker winmm.dll for DLSS and Skodar. Switching takes effect at the next start.",
        target: Target::FrameGenerator,
        choices: &[c("dlss", 1.0), c("skodar", 5.0), c("xess", 6.0)],
        when: When::Start("the window's buffers are made for one of them when the game starts"),
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: "mfg_unlocker",
        page: Page::Picture,
        label: "MFG Unlocker",
        about: "For RTX 40 cards: frame generation above 2x (up to 4x or 6x, depending on the version of NVIDIA's library). It takes one check out of that library in memory while the game runs; no file is changed. RTX 50 cards do not need it.",
        target: Target::MfgUnlocker,
        choices: SWITCH,
        when: When::Start("the library is changed before it is asked how many pictures it makes"),
        env: Some("LARP_MFG_UNLOCKER"),
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "Off, On, or Boost (holds the card at its highest clock). Streamline lowers input latency; frame generation requires Reflex, so it is switched on while frame generation is on.",
        target: Target::Reflex,
        choices: &[c("off", 0.0), c("on", 1.0), c("boost", 2.0)],
        when: When::Now,
        env: Some("LARP_REFLEX"),
    },
    Setting {
        key: "frame_warp",
        page: Page::Picture,
        label: "Reflex 2 Frame Warp",
        about: "Experimental NVIDIA Reflex 2 Frame Warp (needs nvngx_latewarp.dll in bin\\dlss\\ or bin\\streamline\\). Warps each HUDless 3D frame to your latest aim right before display while keeping the HUD unwarped. Works with Streamline DLSS-G (not other FG). Off by default.",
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
        key: "texture_sharpness",
        page: Page::Picture,
        label: "Texture sharpness",
        about: "How fine the textures are under DLSS. Sharp is the game's own, finer than the screen can show, so tight patterns (the weave of clothes, grilles, fences) can show dark curved lines or shimmer. Nyquist is one level softer, as fine as the screen can show, and takes most of those away; softer is halfway. Softest leaves the game's sharpening out: blurrier, for lines that stay with Ray Reconstruction.",
        target: Target::TextureSharpness,
        choices: &[c("sharp", 0.0), c("softer", 0.5), c("nyquist", 1.0), c("softest", 2.0)],
        when: When::Now,
        env: Some("LARP_TEXTURE_BIAS"),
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
        key: "night_lights",
        page: Page::Picture,
        label: "Nightlight Fix (windows and street lamps)",
        about: "crsN’s fix for the city at night. Rooms that are lit up close stay lit from afar, other rooms are lit each night, and globe street lamps light the street up to 850 m away without going on and off. The first start with it makes six shaders while you play.",
        target: Target::NightLights,
        choices: SWITCH,
        when: When::Start("which shaders the windows are drawn with is settled before the game begins"),
        env: Some("LARP_NIGHT_LIGHTS"),
    },
    Setting {
        key: "no_yellow_tint",
        page: Page::Picture,
        label: "No yellow tint",
        about: "Removes the heavy yellow-green haze on hot clear or hazy summer days while smoothly keeping natural colors during rain, storms, and overcast skies.",
        target: Target::NoYellowTint,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_NO_YELLOW_TINT"),
    },
    Setting {
        key: "color_filter",
        page: Page::Picture,
        label: "Color filter",
        about: "Live timecycle color look (ported from Leonida Enhanced Edition). Off keeps the game's default color grading.",
        target: Target::ColorFilter,
        choices: &[
            c("off", 0.0),
            c("mexico", 1.0),
            c("bleach", 2.0),
            c("cold blue", 3.0),
            c("matrix", 4.0),
            c("vivid", 5.0),
            c("deep black", 6.0),
            c("teal and orange", 7.0),
            c("faded 80s", 8.0),
            c("sepia", 9.0),
            c("clear day", 10.0),
            c("san andreas ps2", 11.0),
        ],
        when: When::Now,
        env: Some("LARP_COLOR_FILTER"),
    },
    Setting {
        key: "color_filter_strength",
        page: Page::Picture,
        label: "Color filter strength",
        about: "Blend strength of the active Color filter (10% to 100%).",
        target: Target::ColorFilterStrength,
        choices: &[
            c("10%", 0.1),
            c("20%", 0.2),
            c("30%", 0.3),
            c("40%", 0.4),
            c("50%", 0.5),
            c("60%", 0.6),
            c("70%", 0.7),
            c("80%", 0.8),
            c("90%", 0.9),
            c("100%", 1.0),
        ],
        when: When::Now,
        env: Some("LARP_COLOR_FILTER_STRENGTH"),
    },
    Setting {
        key: "smooth_steering",
        page: Page::Picture,
        label: "Smooth steering",
        about: "Applies a gentler non-linear response curve to small left-stick movements while driving vehicles. Skipped during minigames.",
        target: Target::SmoothSteering,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_SMOOTH_STEERING"),
    },
    Setting {
        key: "gyro_aim",
        page: Page::Picture,
        label: "DualSense gyro aim",
        about: "Aim with the DualSense 6-axis motion sensor while holding L2 on foot.",
        target: Target::GyroAim,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_GYRO_AIM"),
    },
    Setting {
        key: "gyro_sensitivity",
        page: Page::Picture,
        label: "Gyro aim sensitivity",
        about: "Sensitivity multiplier for DualSense gyro aiming.",
        target: Target::GyroSensitivity,
        choices: &[
            c("0.25", 0.25),
            c("0.5", 0.5),
            c("0.75", 0.75),
            c("1.0", 1.0),
            c("1.25", 1.25),
            c("1.5", 1.5),
            c("2.0", 2.0),
            c("2.5", 2.5),
            c("3.0", 3.0),
        ],
        when: When::Now,
        env: Some("LARP_GYRO_SENSITIVITY"),
    },
    Setting {
        key: "depth_of_field",
        page: Page::Picture,
        label: "Depth of field",
        about: "Off: no blur, everything stays in focus.",
        target: Target::ScreenEffect(ScreenEffect::DepthOfField),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_DEPTH_OF_FIELD"),
    },
    Setting {
        key: "first_person",
        page: Page::Picture,
        label: "First-person view",
        about: "Switches to the character's view on foot and while driving. F7 also toggles it. Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FIRST_PERSON"),
    },
    Setting {
        key: "fov_first_on_foot",
        page: Page::Picture,
        label: "FOV: first person, on foot",
        about: "Base horizontal field of view at 16:9 on foot in first person. Zoom still works.",
        target: Target::FirstPersonFovOnFoot,
        choices: degrees![
            70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
            80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
            90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
            100, 101, 102, 103, 104, 105, 106, 107, 108, 109,
            110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120,
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "fov_first_vehicle",
        page: Page::Picture,
        label: "FOV: first person, vehicle",
        about: "Base horizontal field of view at 16:9 in a vehicle in first person. Zoom still works.",
        target: Target::FirstPersonFovVehicle,
        choices: degrees![
            70, 71, 72, 73, 74, 75, 76, 77, 78, 79,
            80, 81, 82, 83, 84, 85, 86, 87, 88, 89,
            90, 91, 92, 93, 94, 95, 96, 97, 98, 99,
            100, 101, 102, 103, 104, 105, 106, 107, 108, 109,
            110, 111, 112, 113, 114, 115, 116, 117, 118, 119, 120,
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "vignette",
        page: Page::Picture,
        label: "Vignette",
        about: "Off: the corners of the picture are not darkened.",
        target: Target::ScreenEffect(ScreenEffect::Vignette),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_VIGNETTE"),
    },
    Setting {
        key: "aim_vignette",
        page: Page::Picture,
        label: "Aim and speed vignette",
        about: "Experimental, game build 1.0.2.1 only. Off: no dark vignette when aiming or moving fast; the exposure then stays as it is too.",
        target: Target::ScreenEffect(ScreenEffect::AimVignette),
        choices: SWITCH,
        when: When::Start("the title's code is patched for it once, before it runs"),
        env: Some("LARP_AIM_VIGNETTE"),
    },
    Setting {
        key: "dark_edges",
        page: Page::Picture,
        label: "Dark screen edges",
        about: "Off: the top, the bottom and the sides of the picture are not darkened.",
        target: Target::ScreenEffect(ScreenEffect::DarkEdges),
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_DARK_EDGES"),
    },
    Setting {
        key: "heat_haze",
        page: Page::Picture,
        label: "Heat haze",
        about: "Off: the air over hot ground does not shimmer.",
        target: Target::ScreenEffect(ScreenEffect::HeatHaze),
        choices: SWITCH,
        when: When::Now,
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
        key: "no_letterbox",
        page: Page::Picture,
        label: "No letterbox in cutscenes",
        about: "On: no black bars above and below the picture in cutscenes and on the idle camera. The picture behind them shows, and nothing is stretched. The title cards of the intro keep theirs: they are a film with the bars in it. Off by default. Game build 1.0.2.1 only.",
        target: Target::NoLetterbox,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_NO_LETTERBOX"),
    },
    Setting {
        key: "draw_scale",
        page: Page::Picture,
        label: "Draw distance scale",
        about: "Scales object and grass detail distances and raises small-object culling below 100% to cut CPU draw calls live.",
        target: Target::DrawScale,
        choices: DRAW_SCALE,
        when: When::Now,
        env: Some("LARP_DRAW_SCALE"),
    },
    Setting {
        key: "crowd_density",
        page: Page::Picture,
        label: "Crowd density",
        about: "Scales ambient pedestrian and scenario spawn density live (0% to 150%) to cut CPU AI and draw load (1.0.2.1).",
        target: Target::CrowdDensity,
        choices: DENSITY_SCALE,
        when: When::Now,
        env: Some("LARP_CROWD_DENSITY"),
    },
    Setting {
        key: "traffic_density",
        page: Page::Picture,
        label: "Traffic density",
        about: "Scales road and parked vehicle spawn density live (0% to 150%) to cut CPU simulation and draw load (1.0.2.1).",
        target: Target::TrafficDensity,
        choices: DENSITY_SCALE,
        when: When::Now,
        env: Some("LARP_TRAFFIC_DENSITY"),
    },
    Setting {
        key: "async_compute",
        page: Page::Picture,
        label: "Async compute",
        about: "The game’s own async compute: part of its compute work goes to a second GPU queue. The game then records on its own 5 threads instead of up to 8, so it can also be slower. Takes effect at the next start.",
        target: Target::AsyncCompute,
        choices: SWITCH,
        when: When::Start("the title's recording threads are set up once, before it runs"),
        env: Some("LARP_ASYNC_COMPUTE"),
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
        about: "The title's temporal anti-aliasing: 0 turns it off, above 0 on (1 is the title's default).",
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
    Setting {
        key: "perf_overlay",
        page: Page::Picture,
        label: "Performance panel at start (F9)",
        about: "The size the performance panel shows at from the start. F9 goes through small, medium and off while playing.",
        target: Target::Figures,
        choices: FIGURES,
        when: When::Now,
        env: Some("LARP_PERF_OVERLAY"),
    },
    Setting {
        key: "panel_scale",
        page: Page::Picture,
        label: "Performance overlay size",
        about: "Resize the F9 performance overlay and its text. Large sizes shrink to fit the screen.",
        target: Target::PanelScale,
        choices: PANEL_SCALES,
        when: When::Now,
        env: Some("LARP_PANEL_SCALE"),
    },
    Setting {
        key: "panel_corner",
        page: Page::Picture,
        label: "Panel corner",
        about: "The corner the small and medium panels sit in. Applied at once.",
        target: Target::PanelCorner,
        choices: PANEL_CORNERS,
        when: When::Now,
        env: Some("LARP_PANEL_CORNER"),
    },
    Setting {
        key: "panel_opacity",
        page: Page::Picture,
        label: "Panel background",
        about: "How solid the background behind the panels (F9) is. The text stays solid. Applied at once.",
        target: Target::PanelOpacity,
        choices: PARTS,
        when: When::Now,
        env: Some("LARP_PANEL_OPACITY"),
    },
    Setting {
        key: "panel_color",
        page: Page::Picture,
        label: "Panel colour",
        about: "The colour of the background behind the panels. Applied at once.",
        target: Target::PanelColour,
        choices: PANEL_COLOURS,
        when: When::Now,
        env: Some("LARP_PANEL_COLOR"),
    },
    Setting {
        key: "panel_small_detail",
        page: Page::Picture,
        label: "Frame time and 1% low",
        about: "The frame time and the 1% low after the frame rate (small panel). Applied at once.",
        target: Target::PanelDetail,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_PANEL_SMALL_DETAIL"),
    },
    Setting {
        key: "menu_text",
        page: Page::Picture,
        label: "Interface text size",
        about: "The size of this menu’s text and button prompts.",
        target: Target::MenuText,
        choices: TEXT_SIZES,
        when: When::Now,
        env: None,
    },
    Setting {
        key: "menu_see",
        page: Page::Picture,
        label: "Menu background transparency",
        about: "How much of the game shows through the menu's background. The text and the controls stay solid.",
        target: Target::MenuSee,
        choices: SEE_THROUGH,
        when: When::Now,
        env: None,
    },
    // (Their keys and values are Fidelity's, which keeps them in its `menu_style.ini`.)
    controller("ds_haptics", "DualSense haptics", "The PS5's haptic sounds in a DualSense's grips, by USB or Bluetooth. Auto: on with a PlayStation pad.", Controller::Haptics, BY_ITSELF_OR_NOT, "LARP_DS_HAPTICS"),
    controller("haptics_gain", "Haptics gain", "How strong the haptics are. 20 dB is what the PS5 has.", Controller::HapticsGain, HAPTICS_GAINS, "LARP_HAPTICS_GAIN_DB"),
    controller("ds_speaker", "DualSense speaker", "The phone, the police radio and other pad sounds on the DualSense's speaker, with the haptics on, unless you wear headphones. Off: the phone is heard with everything else, the radio not at all.", Controller::Speaker, SWITCH, "LARP_DS_SPEAKER"),
    controller("ds_triggers", "DualSense triggers", "Resistance in the triggers, the light bar by the game and the PS5's vibration. Auto: on with a PlayStation pad.", Controller::Triggers, BY_ITSELF_OR_NOT, "LARP_DS_TRIGGERS"),
    controller("ds_trigger_strength", "Trigger strength", "How strong the resistance in the triggers is.", Controller::TriggerStrength, &[c("strong", 0.0), c("medium", 1.0), c("weak", 2.0), c("off", 3.0)], "LARP_DS_TRIGGER_STRENGTH"),
    controller("ds_lightbar", "Light bar", "Dynamic: the colours the game gives it (police lights and the like). Or always one colour, or none.", Controller::LightBar, LIGHT_BARS, "LARP_DS_LIGHTBAR"),
    controller("ds_touchpad", "Touchpad", "One finger moves the map and two zoom it; elsewhere swipes are the D-pad. Split: a click on its right half is Options as well.", Controller::Touchpad, &[c("off", 0.0), c("map", 3.0), c("on", 1.0), c("split", 2.0)], "LARP_DS_TOUCHPAD"),
    controller("pad_view_first_person", "Touchpad / View first person", "On: hold the DualSense touchpad click (or Xbox View) alone for 0.5 s while playing to toggle first-person view.", Controller::ViewFirstPerson, SWITCH, "LARP_PAD_VIEW_FIRST_PERSON"),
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
    // ambientLightingQuality (the title's default is medium): a row of
    // values per level, among them the size of its textures (16, 32, 64,
    // 64), which a callback of the frame reset makes again.
    untested("ambient_lighting_quality", "Ambient lighting quality", "Quality of the ambient lighting.", 0x494, Kind::I32, QUALITY, When::Reset),
    unread("desired_fps", "Desired frame rate", "A frame rate the title keeps beside the cap; no reader of it was found.", 0x49c, Kind::U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)], When::Now),
    untested("directional_shadow_quality", "Sun shadow quality", "Size of the sun's shadow map, texels a side, listed by size: the title's medium (1280) is smaller than its low (1536).", 0x4a0, Kind::I32, SUN_SHADOW_SIZES, When::Reset),
    untested("global_illumination_quality", "Global illumination quality", "Quality of the global illumination, and with it of the reflections (ultra changes them most). Higher is ultra with a quarter of its screen probes (16-pixel spacing, four times high's).", GI_AT, Kind::I32, GI_QUALITY, When::Reset),
    unread("graphics_quality_preset", "Graphics quality preset", "The title's graphics preset number; no reader of it was found.", 0x4ac, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("lighting_quality", "Lighting quality", "Quality of the lighting.", 0x4b4, Kind::I32, LOW_FULL_AT_MEDIUM, When::Now),
    untested("local_shadow_quality", "Local shadow quality", "Quality of the shadows of local lights.", 0x4b8, Kind::I32, QUALITY, When::Reset),
    untested("mirror_quality", "Mirror quality", "Quality of mirror reflections.", 0x4bc, Kind::I32, QUALITY, When::Reset),
    untested("particle_quality", "Particle quality", "Quality of particles.", 0x4c0, Kind::I32, QUALITY, When::Now),
    // (A change of this one has the reflections torn down: `hustler_pc` `engine::reflections` keeps that from freeing an object twice.)
    untested("reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, LOW_FULL_AT_MEDIUM, When::Reset),
    untested("subsurface_scatter_quality", "Subsurface scattering", "Quality of subsurface scattering (skin and the like).", 0x4c8, Kind::I32, LOW_FULL_AT_HIGH, When::Reset),
    untested("tessellation", "Tessellation", "Tessellation level.", 0x4d0, Kind::I32, QUALITY, When::Now),
    unread("texture_quality", "Texture quality", "Texture quality; no reader of it was found.", 0x4d4, Kind::I32, QUALITY, When::Now),
    unread("volumetrics_quality", "Volumetrics quality", "Quality of volumetric effects (fog, light shafts).", 0x4d8, Kind::I32, QUALITY, When::Now),
    unread("water_quality", "Water quality", "Quality of water.", 0x4dc, Kind::I32, QUALITY, When::Now),
    unread("async_compute_enabled", "Asynchronous compute", "Lets the title run work on its asynchronous compute queue.", 0x4f0, Kind::Bool, SWITCH, When::Now),
    untested("alpha_transmission", "Light through thin surfaces", "Quality of light through thin surfaces (leaves, cloth).", 0x4f4, Kind::I32, LOW_FULL_AT_MEDIUM, When::Now),
    untested("bvh_quality", "Ray-tracing structure quality", "Quality of the ray-tracing structures.", 0x4f8, Kind::I32, BVH_QUALITY, When::Now),
    untested("damage_models_enabled", "Damage models", "Damage models of vehicles and objects.", 0x4fc, Kind::Bool, SWITCH, When::Now),
    untested("decal_quality", "Decal quality", "Quality of decals.", 0x500, Kind::I32, LOW_FULL_AT_HIGH, When::Now),
    untested("decoration_texture_shift", "Decoration texture shift", "Resolution of decoration textures, as a power-of-two shift down.", 0x504, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Reset),
    untested("deepsurface_quality", "Deep surface quality", "Quality of deep surfaces (snow, mud, sand that deforms).", 0x508, Kind::I32, QUALITY, When::Reset),
    untested("directional_screen_space_shadow_quality", "Sun screen-space shadows", "Strength of the sun's screen-space shadows, 0 to 1 (the title takes anything above 1 as 1).", 0x50c, Kind::F32, UNIT_STRENGTH, When::Now),
    untested("fur_display_quality", "Fur display quality", "Quality of fur.", 0x514, Kind::I32, LOW_FULL_AT_HIGH, When::Now),
    unread("grass_lod", "Grass detail distance", "Distance scale of grass detail.", 0x518, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("hair_gpu_memory_budget", "Hair memory budget", "Memory budget of hair on the card.", 0x51c, Kind::I32, QUALITY, When::Now),
    // hairQuality, of the graphics part, listed here beside the hair's other options. The title's
    // apply gives it to the function that takes the hair simulation's level (+0x2243767: the
    // dwords at +0x4B0 and +0x520 of the block, then the call of +0x59D8FC0; VIctory-Hydra, build
    // 1.0.2.1). What that function does with it was not read.
    untested("hair_quality", "Hair quality", "Quality of hair, separate from its simulation and memory budget. What it changes in the picture is not known yet.", 0x4b0, Kind::I32, QUALITY, When::Now),
    untested("hair_simulation_quality", "Hair simulation quality", "Quality of the hair simulation.", 0x520, Kind::I32, QUALITY, When::Now),
    untested("object_detail_distance", "Object detail distance", "Distance scale of object detail.", 0x524, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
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
    // particleLightingQuality (the title's default is low): a row per level,
    // filled from the title's data.
    untested("particle_lighting_quality", "Particle lighting quality", "Quality of the lighting of particles.", 0x578, Kind::I32, QUALITY, When::Reset),
    unread("people_texture_limit", "People texture limit", "Highest texture quality of people.", 0x57c, Kind::I32, QUALITY, When::Now),
    untested("people_props_texture_limit", "People props texture limit", "Highest texture quality of people's props.", 0x580, Kind::I32, QUALITY, When::Now),
    unread("pom_quality", "Parallax occlusion quality", "Quality of parallax occlusion mapping.", 0x584, Kind::I32, QUALITY, When::Now),
    untested("rt_directional_shadows", "Ray-traced sun shadows", "Ray-traced shadows of the sun.", 0x588, Kind::I32, LOW_FULL_AT_MEDIUM, When::Now),
    untested("rt_local_shadows", "Ray-traced local shadows", "Ray-traced shadows of local lights.", 0x58c, Kind::I32, LOW_FULL_AT_MEDIUM, When::Now),
    untested("rt_lod_light_shadows", "Ray-traced distant lights", "Ray-traced shadows of distant lights.", 0x590, Kind::Bool, SWITCH, When::Now),
    untested("rt_dynamic_shadows", "Ray-traced moving shadows", "Ray-traced shadows of moving objects.", 0x591, Kind::Bool, SWITCH, When::Now),
    untested("shadow_alpha_shadow_quality", "See-through shadow quality", "Resolution of the shadows of see-through surfaces, as a part of the full one (the title's ultra is half again, below its high, so it is not offered).", 0x59c, Kind::I32, SEE_THROUGH_SIZES, When::Now),
    untested("shadow_alpha_tinted_shadows", "Tinted see-through shadows", "Tinted shadows of see-through surfaces.", 0x5a0, Kind::Bool, SWITCH, When::Now),
    untested("shadow_grass_shadows", "Grass shadows", "Quality of grass shadows.", 0x5a4, Kind::I32, LOW_FULL_AT_MEDIUM, When::Now),
    unread("shadow_long_shadows", "Long shadows", "Long shadows.", 0x5a8, Kind::Bool, SWITCH, When::Now),
    untested("shadow_particle_shadows", "Particle shadows", "Shadows of particles.", 0x5a9, Kind::Bool, SWITCH, When::Now),
    untested("shadow_soft_shadows", "Soft shadows", "Soft shadows.", 0x5ac, Kind::I32, QUALITY, When::Reset),
    unread("sharpen_intensity", "Sharpening strength (adv.)", "A second sharpening strength, of the advanced part; no reader of it was found.", 0x5b4, Kind::F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)], When::Now),
    unread("ssro_sample_count", "Screen-space samples", "Samples of the screen-space reflection and occlusion.", 0x5b8, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)], When::Now),
    // terrainQuality: named by OverkillLabs3's list of the PS5 build's settings (ZiZc3/VI-Patch
    // #42), which has this block's fields in this block's order and sizes. That build's apply
    // copies it to a global of three readers; this build's code was not read for it.
    untested("terrain_quality", "Terrain quality", "Quality of the terrain. What it changes in the picture is not known yet.", 0x5bc, Kind::I32, QUALITY, When::Now),
    unread("transfer_queues_enabled", "Transfer queues", "Lets the title use its transfer queues.", 0x5c4, Kind::Bool, SWITCH, When::Now),
    untested("tree_quality", "Tree quality", "Quality of trees.", 0x5c8, Kind::I32, QUALITY, When::Now),
    untested("tree_tessellation_enabled", "Tree tessellation", "Tessellation of trees.", 0x5cc, Kind::Bool, SWITCH, When::Now),
    untested("imposter_quality", "Imposter quality", "Quality of imposters (flat stand-ins for distant objects).", 0x5d0, Kind::I32, IMPOSTER_LEVELS, When::Now),
    untested("vehicle_lod_bias", "Vehicle detail bias", "Detail bias of vehicles.", 0x5d4, Kind::F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("vehicle_texture_limit", "Vehicle texture limit", "Highest texture quality of vehicles.", 0x5d8, Kind::I32, QUALITY, When::Now),
    untested("vehicle_hd_count", "High-detail vehicles", "Vehicles in high detail at once.", 0x5dc, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)], When::Now),
    untested("volumetrics_lighting_quality", "Volumetric lighting quality", "Quality of the lighting of volumetric effects.", 0x5e0, Kind::I32, QUALITY, When::Reset),
    // volumetricsRaymarchQuality (the title's default is medium): a row of
    // ray-march values per level, no two alike.
    untested("volumetrics_raymarch_quality", "Volumetric ray-march quality", "Quality of the ray marching of volumetric effects.", 0x5e4, Kind::I32, QUALITY, When::Reset),
    untested("volumetrics_raymarch_resolution_unclamped", "Volumetric full resolution", "Ray marching of volumetric effects at an unclamped resolution.", 0x5e8, Kind::Bool, SWITCH, When::Reset),
    untested("water_lighting_quality", "Water lighting quality", "Quality of the lighting of water.", 0x5ec, Kind::I32, LOW_FULL_AT_MEDIUM, When::Reset),
    untested("water_reflection_res_x", "Water reflection width", "Width of the water reflection.", 0x5f0, Kind::I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)], When::Now),
    untested("water_reflection_res_y", "Water reflection height", "Height of the water reflection.", 0x5f4, Kind::I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)], When::Now),
    unread("water_reflection_ssr", "Water screen-space reflection", "Screen-space reflections on water.", 0x5f8, Kind::Bool, SWITCH, When::Now),
    untested("water_simulation_quality", "Water simulation quality", "Quality of the water simulation.", 0x604, Kind::I32, QUALITY, When::Reset),
    untested("water_surface_wave_sim_quality", "Water wave simulation", "Quality of the water surface wave simulation.", 0x608, Kind::I32, QUALITY, When::Now),
    untested("water_tessellation_quality", "Water tessellation", "Tessellation of water.", 0x60c, Kind::I32, QUALITY, When::Now),
    untested("weapon_texture_limit", "Weapon texture limit", "Highest texture quality of weapons.", 0x610, Kind::I32, QUALITY, When::Now),
    untested("world_height_shadow_quality", "Height-map shadow quality", "Strength of the world height-map shadows, 0 to 1 (the title takes anything above 1 as 1).", 0x614, Kind::F32, UNIT_STRENGTH, When::Now),
    unread("map_msaa", "Map multisampling", "Multisampling of the map.", 0x618, Kind::Bool, SWITCH, When::Now),
    untested("vrs_enabled", "Variable-rate shading", "Variable-rate shading.", 0x619, Kind::Bool, SWITCH, When::Now),
    untested("timecycle_quality", "Time-of-day quality", "Quality of the time-of-day effects.", 0x61c, Kind::I32, QUALITY, When::Now),
    untested("texture_level_bias", "Texture level bias", "Texture level bias added by hand (below 0 sharper, above 0 blurrier).", 0x620, Kind::F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: usize) -> usize {
        let mut lines = 1;
        let mut col = 0;
        for word in text.split_whitespace() {
            let w = word.chars().count();
            if col > 0 && col + 1 + w <= width {
                col += 1 + w;
            } else {
                if col > 0 {
                    lines += 1;
                }
                col = w;
            }
        }
        lines
    }

    #[test]
    fn resolution_offers_listed_and_patched_sizes_in_descending_order() {
        let def = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        let sizes: Vec<(u32, u32)> = def.choices.iter().map(|c| size_of(c.value)).collect();
        assert!(sizes.windows(2).all(|pair| pair[0] > pair[1]));
        for (w, h) in TITLE_SIZES {
            assert!(sizes.contains(&(w, h)), "{w}x{h}");
            assert!(title_lists(w, h));
        }
        for (w, h) in WIDE_SIZES {
            assert!(sizes.contains(&(w, h)), "{w}x{h}");
            assert!(!title_lists(w, h));
        }
        for c in def.choices {
            let (w, h) = size_of(c.value);
            assert_eq!(c.text, format!("{w}x{h}"));
            assert_eq!(output_choice(&c.text.to_uppercase()), Some((w, h)));
            // Only offer unlisted sizes that are put into the title's list.
            assert!(title_lists(w, h) || WIDE_SIZES.contains(&(w, h)), "{w}x{h}");
        }
        assert_eq!(ui_plane(2560, 1600), (3840, 2400));
        assert_eq!(ui_plane(1920, 1200), (3840, 2400));
        assert_eq!(ui_plane(3840, 2400), (3878, 2424));
        assert_eq!(ui_plane(5120, 2160), (5171, 2182));
        assert_eq!(ui_plane(1920, 1080), (3840, 2160));
        assert_eq!(output_choice(" 2560x1080 "), Some((2560, 1080)));
        assert!(!title_lists(2560, 1080));
        assert_eq!(output_choice("3441x1440"), None);
    }

    #[test]
    fn ultrawide_preset_requests_the_any_resolution_patches_at_launch() {
        let def = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        assert!(def.at_launch());
        assert_eq!(def.env, Some("LARP_RESOLUTION"));
        let (w, h) = output_choice(" 3440X1440 ").unwrap();
        assert_eq!((w, h), (3440, 1440));
        assert!(!title_lists(w, h));
        assert_eq!(ui_plane(w, h), (5160, 2160));
    }

    #[test]
    fn the_upscalers_modes_fit_the_menu() {
        let mode = SETTINGS.iter().find(|s| s.key == "upscaler_mode").unwrap();
        assert!(lines(mode.about, 74) <= 3);
        assert!(mode.choices.iter().any(|c| c.text == "native" && c.value == 1.0));
        assert!(mode.choices.iter().any(|c| c.text == "quality" && c.value == 2.0 / 3.0));
    }

    #[test]
    fn panel_scale_is_a_live_picture_setting() {
        let def = SETTINGS.iter().find(|s| s.key == "panel_scale").unwrap();
        assert_eq!(def.page, Page::Picture);
        assert_eq!(def.target, Target::PanelScale);
        assert_eq!(def.target.layer_default(), Some("100%"));
        assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only());
        assert_eq!(def.when, When::Now);
        assert_eq!(def.env, Some("LARP_PANEL_SCALE"));
        assert!(def.label.len() < 32 && lines(def.about, 74) <= 2);
        assert_eq!(def.choices.len(), 7);
        for (choice, percent) in def.choices.iter().zip([50, 75, 100, 125, 150, 200, 250]) {
            assert_eq!(choice.text, format!("{percent}%"));
            assert_eq!(choice.value, f64::from(percent) / 100.0);
        }
    }

    #[test]
    fn how_the_panels_look_is_a_live_picture_setting() {
        let at = |key| SETTINGS.iter().position(|s| s.key == key).unwrap();
        let looks = ["perf_overlay", "panel_scale", "panel_corner", "panel_opacity", "panel_color", "panel_small_detail", "menu_text", "menu_see"];
        for (i, key) in looks.into_iter().enumerate() {
            assert_eq!(at(key), at("perf_overlay") + i);
            let def = &SETTINGS[at(key)];
            assert_eq!((def.page, def.when), (Page::Picture, When::Now), "{key}");
            assert!(!def.target.in_block() && !def.at_launch() && !def.ini_only(), "{key}");
            assert!(def.choice_named(def.target.layer_default().unwrap()).is_some(), "{key}");
            assert!(def.label.len() < 32 && lines(def.about, 74) <= 2, "{key}");
        }
        // It was the side once, always at the top.
        let def = &SETTINGS[at("panel_corner")];
        let named = |text| def.choice_named(text).map(|i| def.choices[i].text);
        assert_eq!((named("left"), named("right"), def.target.layer_default()), (Some("top left"), Some("top right"), Some("top right")));
    }

    #[test]
    fn a_pads_options_are_ours_count_at_once_and_have_a_usual_choice() {
        let all: Vec<_> = SETTINGS.iter().filter(|s| s.page == Page::Controller).collect();
        assert_eq!(all.len(), 8);
        for s in all {
            assert!(matches!(s.target, Target::Controller(_)) && !s.target.in_block() && !s.at_launch() && !s.ini_only(), "{}", s.key);
            assert_eq!(s.when, When::Now, "{}", s.key);
            assert!(s.env.is_some_and(|env| env.starts_with("LARP_")), "{}", s.key);
            assert!(s.choice_named(s.target.layer_default().unwrap()).is_some(), "{}", s.key);
            assert!(s.label.len() < 32 && lines(s.about, 74) <= 3, "{}: {}", s.key, s.about);
        }
        // Fidelity's file has numbers for some of these words.
        let named = |key: &str, n: f64| SETTINGS.iter().find(|s| s.key == key).and_then(|s| Some(s.choices[s.choice_of(n)?].text));
        assert_eq!([named("ds_haptics", 1.0), named("ds_speaker", 0.0), named("haptics_gain", 14.0)], [Some("on"), Some("off"), Some("14 dB")]);
        assert_eq!(named("ds_triggers", 2.0), None, "a test's number in the environment");
    }

    #[test]
    fn every_key_is_in_the_table_once() {
        for (n, s) in SETTINGS.iter().enumerate() {
            assert!(SETTINGS[n + 1..].iter().all(|o| o.key != s.key), "{}", s.key);
            if let Some(env) = s.env {
                assert!(SETTINGS[n + 1..].iter().all(|o| o.env != Some(env)), "{env}");
            }
        }
    }

    #[test]
    fn cutscenes_keep_their_bars_unless_asked() {
        let s = SETTINGS.iter().find(|s| s.key == "no_letterbox").unwrap();
        assert_eq!((s.target, s.page, s.choices, s.when), (Target::NoLetterbox, Page::Picture, SWITCH, When::Now));
        assert_eq!((s.target.layer_default(), s.env), (Some("off"), Some("LARP_NO_LETTERBOX")));
        assert!(!s.target.in_block() && !s.at_launch());
    }

    #[test]
    fn the_screen_effects_keep_the_titles_look_unless_asked() {
        let keys = ["depth_of_field", "vignette", "aim_vignette", "dark_edges", "heat_haze"];
        for key in keys {
            let s = SETTINGS.iter().find(|s| s.key == key).expect(key);
            assert!(matches!(s.target, Target::ScreenEffect(_)), "{key}");
            assert_eq!(s.page, Page::Picture, "{key}");
            assert_eq!(s.choices, SWITCH, "{key}");
            assert_eq!(s.target.layer_default(), Some("on"), "{key}");
            assert!(!s.target.in_block(), "{key}");
            assert!(!s.at_launch(), "{key}");
            // (The one of them that is a jump in the engine's code is changed before that runs.)
            assert_eq!(matches!(s.when, When::Start(_)), key == "aim_vignette", "{key}");
            assert_eq!(s.env, Some(format!("LARP_{}", key.to_ascii_uppercase()).as_str()), "{key}");
            assert!(lines(s.about, 74) <= 2, "{key}: {}", s.about);
        }
    }
}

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
}

#[cfg(test)]
mod level_tests {
    use super::{BVH_QUALITY, Kind, QUALITY, SETTINGS, field};

    #[test]
    fn level_4_is_offered_for_the_ray_tracing_structures_alone() {
        // The four levels a settings file of before names are what they were, in their places.
        assert_eq!(&BVH_QUALITY[..QUALITY.len()], QUALITY);
        assert_eq!(BVH_QUALITY.len(), QUALITY.len() + 1);
        let top = BVH_QUALITY[QUALITY.len()];
        assert_eq!((top.text, top.value), ("ultra+", 4.0));
        for s in SETTINGS.iter() {
            let offered = s.choices.iter().any(|c| c.text == "ultra+");
            assert_eq!(offered, s.key == "bvh_quality", "{}", s.key);
        }
        // It is stored as the field's kind: the dword at +0x4F8 of the block.
        let bvh = SETTINGS.iter().find(|s| s.key == "bvh_quality").expect("bvh_quality");
        assert_eq!(bvh.choices, BVH_QUALITY);
        assert_eq!(bvh.target, field(0x4f8, Kind::I32));
    }
}

#[cfg(test)]
mod traced_tests {
    use super::{FORMER_LEVELS, Page, SETTINGS, Setting, former_levels};

    fn option(key: &str) -> &'static Setting {
        SETTINGS.iter().find(|s| s.key == key).unwrap_or_else(|| panic!("no option {key}"))
    }

    fn offered(key: &str) -> Vec<(&'static str, f64)> {
        option(key).choices.iter().map(|c| (c.text, c.value)).collect()
    }

    /// The levels a trace of the title's settings code (build 1.0.2.1) tells
    /// apart, each at the value written: the lowest of those that do the same.
    #[test]
    fn the_offered_levels_are_those_the_title_tells_apart() {
        for key in [
            "lighting_quality",
            "water_lighting_quality",
            "reflection_quality",
            "alpha_transmission",
            "shadow_grass_shadows",
            "rt_directional_shadows",
            "rt_local_shadows",
        ] {
            assert_eq!(offered(key), [("low", 0.0), ("full", 1.0)], "{key}");
        }
        for key in ["subsurface_scatter_quality", "decal_quality", "fur_display_quality"] {
            assert_eq!(offered(key), [("low", 0.0), ("full", 2.0)], "{key}");
        }
        assert_eq!(offered("imposter_quality"), [("low", 0.0), ("high", 2.0), ("ultra", 3.0)]);
        // Listed by size: the title's medium (1) is the smallest map.
        assert_eq!(offered("directional_shadow_quality"), [("1280", 1.0), ("1536", 0.0), ("2048", 2.0), ("4096", 3.0)]);
        // Every level does something of its own: the local shadows' high has
        // the tile of their medium (512) but filters apart from it, the soft
        // shadows take a filter each, and texture streaming and the hair
        // budget set values of their own at each level.
        for key in ["local_shadow_quality", "shadow_soft_shadows", "texture_streaming_quality", "hair_gpu_memory_budget"] {
            assert_eq!(offered(key), [("low", 0.0), ("medium", 1.0), ("high", 2.0), ("ultra", 3.0)], "{key}");
            assert!(super::former_levels(key).is_none(), "{key}");
        }
        assert_eq!(offered("shadow_alpha_shadow_quality"), [("1/4", 0.0), ("1/2", 1.0), ("full", 2.0)]);
        for key in ["directional_screen_space_shadow_quality", "world_height_shadow_quality"] {
            assert_eq!(offered(key), [("0", 0.0), ("0.25", 0.25), ("0.5", 0.5), ("0.75", 0.75), ("1", 1.0)], "{key}");
        }
    }

    /// A settings file or an export of before reads as it did: a level the
    /// title does the same with as an offered one reads as that one.
    #[test]
    fn a_level_of_before_reads_as_the_one_it_does_the_same_as() {
        let named = |key: &str, text: &str| option(key).choice_named(text).map(|i| option(key).choices[i].text);
        assert_eq!(named("rt_local_shadows", "low"), Some("low"));
        // What goes with full ray-traced shadows is offered as it is named.
        for &(rt, key, value) in super::WITH_FULL {
            assert_eq!((named(rt, "full"), named(key, value)), (Some("full"), Some(value)), "{key}");
        }
        for text in ["medium", "high", "ultra"] {
            assert_eq!(named("rt_local_shadows", text), Some("full"), "{text}");
            assert_eq!(named("rt_directional_shadows", text), Some("full"), "{text}");
            assert_eq!(named("lighting_quality", text), Some("full"), "{text}");
        }
        assert_eq!(named("rt_directional_shadows", "low"), Some("low"));
        assert_eq!(named("directional_shadow_quality", "low"), Some("1536"));
        assert_eq!(named("directional_shadow_quality", "medium"), Some("1280"));
        assert_eq!(named("local_shadow_quality", "high"), Some("high"));
        // The see-through shadows' ultra was a half resolution.
        assert_eq!(named("shadow_alpha_shadow_quality", "ultra"), Some("1/2"));
        assert_eq!(named("shadow_alpha_shadow_quality", "high"), Some("full"));
        assert_eq!(named("subsurface_scatter_quality", "medium"), Some("low"));
        assert_eq!(named("decal_quality", "ultra"), Some("full"));
        assert_eq!(named("imposter_quality", "medium"), Some("low"));
        assert_eq!(named("directional_screen_space_shadow_quality", "3"), Some("1"));
        // Today's own texts in any case, and no other word.
        assert_eq!(named("rt_directional_shadows", "Full"), Some("full"));
        assert_eq!(named("rt_local_shadows", "sharp"), None);
        // An option whose levels are as they were takes no other's.
        assert_eq!(named("tree_quality", "on"), None);

        let of = |key: &str, n: f64| option(key).choice_of(n).map(|i| option(key).choices[i].text);
        assert_eq!(of("rt_local_shadows", 3.0), Some("full"));
        assert_eq!(of("subsurface_scatter_quality", 3.0), Some("full"));
        assert_eq!(of("world_height_shadow_quality", 2.0), Some("1"));
        assert_eq!(of("world_height_shadow_quality", 0.5), Some("0.5"));
        // A number the option never took is still none.
        assert_eq!(of("rt_local_shadows", 7.0), None);
        assert_eq!(of("tree_quality", 4.0), None);
    }

    #[test]
    fn every_former_level_reads_as_an_offered_one() {
        for f in FORMER_LEVELS {
            let s = option(f.key);
            // (The panel's corner was a side once; the others are levels of the title's quality.)
            assert!(s.page == Page::Untested || f.key == "panel_corner", "{}", f.key);
            assert_eq!(FORMER_LEVELS.iter().filter(|g| g.key == f.key).count(), 1, "{} is listed twice", f.key);
            assert!(former_levels(f.key).is_some(), "{}", f.key);
            for level in f.levels {
                assert!(s.choice_named(level.text).is_some(), "{} = {}", f.key, level.text);
                assert!(s.choice_of(level.value).is_some(), "{} = {}", f.key, level.value);
            }
            for &(was, now) in f.same {
                assert!(s.choices.iter().all(|c| (c.value - was).abs() > 1e-4), "{}: {was} is both offered and merged", f.key);
                assert!(s.choices.iter().any(|c| (c.value - now).abs() < 1e-4), "{}: {now} is not offered", f.key);
            }
        }
    }

    /// Fields the title reads that the menu did not offer before, named by
    /// its parser data: offered with all four levels (each picks a row of values of
    /// its own), applied by the frame reset as the title applies its own
    /// change of them. The sharpening switch is not an option: the pass it
    /// gates never runs on this build.
    #[test]
    fn the_title_fields_the_menu_lacked_are_options() {
        for (key, at) in [("ambient_lighting_quality", 0x494), ("particle_lighting_quality", 0x578), ("volumetrics_raymarch_quality", 0x5e4)] {
            let s = option(key);
            assert_eq!(s.page, Page::Untested, "{key}");
            assert_eq!(s.target, super::field(at, super::Kind::I32), "{key}");
            assert_eq!(s.choices, super::QUALITY, "{key}");
            assert_eq!(s.when, super::When::Reset, "{key}");
            assert!(former_levels(key).is_none(), "{key}");
        }
        assert!(SETTINGS.iter().all(|s| !matches!(s.target, super::Target::Field { at: 0x5b0, .. })));
    }

    /// The hair's and the terrain's own levels, which the menu lacked: a dword each, in a place of
    /// the block no other option has, and the title's value where the player picks none.
    #[test]
    fn hair_and_terrain_quality_are_options_at_fields_of_their_own() {
        for (key, at) in [("hair_quality", 0x4b0), ("terrain_quality", 0x5bc)] {
            let s = option(key);
            assert_eq!(s.page, Page::Untested, "{key}");
            assert_eq!(s.target, super::field(at, super::Kind::I32), "{key}");
            assert_eq!(s.target.layer_default(), None, "{key}");
            assert_eq!(s.choices, super::QUALITY, "{key}");
            assert_eq!(s.when, super::When::Now, "{key}");
            assert!(former_levels(key).is_none(), "{key}");
            for other in SETTINGS.iter().filter(|o| o.key != key) {
                if let super::Target::Field { at: theirs, kind } = other.target {
                    let size = if kind == super::Kind::Bool { 1 } else { 4 };
                    assert!(theirs + size <= at || at + 4 <= theirs, "{key} lies over {}", other.key);
                }
            }
        }
    }

    /// The fifteen fields the trace found no reader of while the title runs
    /// (the hair memory budget, said to be one more, has a reader: it sizes
    /// the hair's pools from the level).
    #[test]
    fn the_unread_fields_are_the_traced_fifteen() {
        let mut unread: Vec<&str> = SETTINGS.iter().filter(|s| s.page == Page::Unread).map(|s| s.key).collect();
        unread.sort_unstable();
        assert_eq!(
            unread,
            [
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
            ]
        );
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
            assert_eq!(bits & bit, 0, "unique bit for {}", s.key);
            bits |= bit;
            assert_eq!(s.page, Page::Picture);
            assert_eq!(s.when, When::Now);
            assert_eq!(s.target.layer_default(), Some("off"));
            let env = s.env.expect("a LARP_NOFILTER_ variable");
            assert!(env.starts_with("LARP_NOFILTER_"), "{env}");
        }
        assert_eq!(bits, NOFILTER_ALL);
    }
}
