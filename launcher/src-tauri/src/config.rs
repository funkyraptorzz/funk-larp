//! `options.ini` and `settings.ini`: which keys the launcher edits, their
//! values and presets, and a writer that keeps every other byte of the file
//! (comments, unknown keys, line endings, BOM) and replaces it atomically
//! after taking a backup.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Serialize;

/// How many `.bak` files are kept for each INI.
const KEPT_BACKUPS: usize = 30;

/// An INI file as its lines, each with its own line ending.
#[derive(Debug, Clone, Default)]
pub struct Ini {
    bom: bool,
    lines: Vec<(String, String)>,
}

/// The key and value of a `key = value` line, without an inline comment or
/// surrounding quotes.
fn entry(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = t.split_once('=')?;
    let value = value.split([';', '#']).next().unwrap_or("").trim();
    Some((key.trim(), value.trim_matches(['"', '\'']).trim()))
}

impl Ini {
    pub fn parse(text: &str) -> Ini {
        let bom = text.starts_with('\u{FEFF}');
        let lines = text
            .trim_start_matches('\u{FEFF}')
            .split_inclusive('\n')
            .map(|l| {
                let body = l.trim_end_matches(['\r', '\n']);
                (body.to_owned(), l[body.len()..].to_owned())
            })
            .collect();
        Ini { bom, lines }
    }

    /// Reads a file; a missing one is empty. A file that is not UTF-8 is an
    /// error, so that it is never rewritten with damaged characters.
    pub fn load(path: &Path) -> Result<Ini, String> {
        match fs::read(path) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|t| Ini::parse(&t))
                .map_err(|_| format!("{} is not UTF-8. Save it as UTF-8 first.", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Ini::default()),
            Err(e) => Err(format!("Cannot read {}: {e}", path.display())),
        }
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        if self.bom {
            out.push('\u{FEFF}');
        }
        for (body, eol) in &self.lines {
            out.push_str(body);
            out.push_str(eol);
        }
        out
    }

    /// The value of the key's last line, as the launch script and the engine
    /// read it.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries()
            .filter(|(k, _)| k.eq_ignore_ascii_case(key))
            .last()
            .map(|(_, v)| v)
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.lines.iter().filter_map(|(l, _)| entry(l))
    }

    fn newline(&self) -> String {
        self.lines
            .iter()
            .find(|(_, e)| !e.is_empty())
            .map_or_else(|| "\r\n".to_owned(), |(_, e)| e.clone())
    }

    fn insert(&mut self, at: usize, body: String) {
        let eol = self.newline();
        if let Some(previous) = at.checked_sub(1).and_then(|i| self.lines.get_mut(i))
            && previous.1.is_empty()
        {
            previous.1 = eol.clone();
        }
        self.lines.insert(at, (body, eol));
    }

    /// Replaces the value on the key's last line, keeping its spacing and
    /// inline comment. A new key goes after the last entry of `section`
    /// (made at the end if missing), or at the end of a file without one.
    pub fn set(&mut self, key: &str, value: &str, section: Option<&str>) {
        let found = self
            .lines
            .iter()
            .rposition(|(l, _)| entry(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)));
        if let Some(i) = found {
            let line = &self.lines[i].0;
            let eq = line.find('=').unwrap_or(line.len() - 1);
            let after = &line[eq + 1..];
            let lead = &after[..after.len() - after.trim_start().len()];
            let comment = after.find([';', '#']).map(|at| {
                let gap = after[..at].len() - after[..at].trim_end().len();
                let start = at - gap;
                if gap == 0 {
                    format!(" {}", &after[at..])
                } else {
                    after[start..].to_owned()
                }
            });
            let value_was_empty =
                after.trim().is_empty() || after.trim_start().starts_with([';', '#']);
            let lead = if value_was_empty { " " } else { lead };
            self.lines[i].0 = format!(
                "{}{lead}{value}{}",
                &line[..=eq],
                comment.unwrap_or_default()
            );
            return;
        }
        let new = format!("{key} = {value}");
        let Some(section) = section else {
            self.insert(self.lines.len(), new);
            return;
        };
        let header = format!("[{section}]");
        match self
            .lines
            .iter()
            .position(|(l, _)| l.trim().eq_ignore_ascii_case(&header))
        {
            Some(start) => {
                let end = self.lines[start + 1..]
                    .iter()
                    .position(|(l, _)| l.trim().starts_with('['))
                    .map_or(self.lines.len(), |n| start + 1 + n);
                let after = (start + 1..end)
                    .rev()
                    .find(|&i| entry(&self.lines[i].0).is_some())
                    .unwrap_or(start);
                self.insert(after + 1, new);
            }
            None => {
                if !self.lines.is_empty() {
                    self.insert(self.lines.len(), String::new());
                }
                self.insert(self.lines.len(), header);
                self.insert(self.lines.len(), new);
            }
        }
    }
}

/// Copies `path` into `backup_dir` before it is replaced.
pub fn backup_file(path: &Path, backup_dir: &Path) -> Result<Option<PathBuf>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file.ini");
    fs::create_dir_all(backup_dir)
        .map_err(|e| format!("Cannot create {}: {e}", backup_dir.display()))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f");
    let dest = backup_dir.join(format!("{name}.{stamp}.bak"));
    fs::copy(path, &dest).map_err(|e| format!("Cannot back up {name}: {e}"))?;
    let mut old: Vec<PathBuf> = fs::read_dir(backup_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{name}.")) && n.ends_with(".bak"))
        })
        .collect();
    old.sort();
    let extra = old.len().saturating_sub(KEPT_BACKUPS);
    for p in old.into_iter().take(extra) {
        let _ = fs::remove_file(p);
    }
    Ok(Some(dest))
}

/// Writes through a temporary file in the same folder and renames it over the
/// target, so a crash leaves the old file or the new one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("The path has no folder")?;
    fs::create_dir_all(dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = fs::File::create(&tmp)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, path));
    result.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Cannot write {}: {e}", path.display())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileKind {
    /// `options.ini` in the install folder, read by the launch script.
    Options,
    /// `settings.ini` in the title's data folder, read by the engine (F10).
    Settings,
}

/// One setting the launcher shows.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Field {
    pub key: &'static str,
    pub group: u8,
    pub name: &'static str,
    pub note: &'static str,
    pub hint: &'static str,
    pub values: &'static [&'static str],
    pub default: &'static str,
    pub file: FileKind,
    pub section: Option<&'static str>,
    pub when: &'static str,
    /// Any text is accepted (a folder), not only one of `values`.
    pub free: bool,
}

const fn opt(
    group: u8,
    key: &'static str,
    name: &'static str,
    note: &'static str,
    values: &'static [&'static str],
    default: &'static str,
) -> Field {
    Field {
        key,
        group,
        name,
        note,
        hint: "",
        values,
        default,
        file: FileKind::Options,
        section: None,
        when: "Restart",
        free: false,
    }
}

/// An `options.ini` key that takes a folder or a word such as `portable`.
const fn path_opt(
    group: u8,
    key: &'static str,
    name: &'static str,
    note: &'static str,
) -> Field {
    let mut f = opt(group, key, name, note, &["default", "portable"], "default");
    f.free = true;
    f
}

const fn set(
    group: u8,
    key: &'static str,
    name: &'static str,
    note: &'static str,
    values: &'static [&'static str],
    section: &'static str,
) -> Field {
    Field {
        key,
        group,
        name,
        note,
        hint: "",
        values,
        default: "default",
        file: FileKind::Settings,
        section: Some(section),
        when: "Live in F10",
        free: false,
    }
}

const fn hint(mut f: Field, hint: &'static str) -> Field {
    f.hint = hint;
    f
}

const fn default_is(mut f: Field, default: &'static str) -> Field {
    f.default = default;
    f
}

const fn on_restart(mut f: Field) -> Field {
    f.when = "Restart";
    f
}

const TOGGLE: &[&str] = &["off", "on"];
const RT: &[&str] = &["default", "low", "full"];
/// The engine's draw distance and density scales (VODKA v0.7.2 `settings.rs`).
const DRAW_SCALE: &[&str] = &["default", "20%", "30%", "40%", "50%", "60%", "70%", "80%", "90%", "100%", "125%", "150%"];
const DENSITY: &[&str] = &["default", "0%", "10%", "25%", "40%", "50%", "65%", "75%", "85%", "100%", "125%", "150%"];

#[rustfmt::skip]
pub const FIELDS: &[Field] = &[
    opt(0, "resolution", "Resolution", "Set output size, including native ultrawide and custom sizes.",
        &["1280x720", "1664x936", "1920x1080", "2560x1440", "3840x2160", "2560x1600", "2880x1800", "3840x2400", "2560x1080", "3440x1440", "3840x1600", "5120x1440", "5120x2160"], "2560x1440"),
    opt(0, "display_mode", "Window mode", "Use a borderless display or a movable window.", &["borderless", "windowed"], "borderless"),
    hint(opt(0, "hdr", "HDR output", "Auto and On both use HDR10 when Windows HDR is active.", &["auto", "on", "off"], "off"), "Auto and On follow Windows HDR."),
    hint(opt(0, "hdr_paper_white", "Paper white", "Set HDR menu brightness in nits. Default is 150.", &["default", "80", "100", "120", "150", "200", "250", "300", "350", "400", "450", "500"], "default"), "Brightness in nits. Default is 150."),
    hint(opt(0, "vsync", "V-Sync", "Sync presentation to the display. Streamline ignores it.", TOGGLE, "off"), "Requires NGX under Performance & Scaling."),
    opt(0, "virtual_hud", "Ultrawide HUD", "Extend the HUD to the full native ultrawide output. Series X only; Series S falls back to the normal HUD.", TOGGLE, "off"),
    set(0, "hud_placement", "HUD placement", "Anchor the radar to the center area or the screen edges. Screen edges moves only the radar; use Ultrawide HUD for a full-width HUD.", &["default", "centered", "screen edges"], "picture"),
    set(0, "hud_scale", "HUD scale", "Resize the radar around its bottom-left corner.", &["default", "50%", "75%", "100%", "125%", "150%"], "picture"),

    hint(opt(1, "frame_rate", "FPS cap", "Limit game frames before generation. Default follows F10.", &["default", "30", "40", "60"], "default"), "Applies before frame generation."),
    set(1, "upscaler", "Upscaler", "Choose the renderer used to scale the picture. XeSS shows on builds that ship it.", &["default", "off", "dlss", "fsr", "dittosr", "xess"], "picture"),
    set(1, "upscaler_mode", "Upscaler mode", "Set the render scale. It stays editable live in F10.", &["default", "native", "ultra quality", "quality", "balanced", "performance", "ultra performance"], "picture"),
    hint(set(1, "frame_generation", "Frame generation", "Insert frames between rendered frames. Requires upscaling.", &["default", "off", "2x", "3x", "4x", "5x", "6x"], "picture"), "Requires an upscaler."),
    // `xess` is Intel's XeSS frame generation: a startup swap chain (LARP_XESS_FG, chosen at launch), not one of the
    // engine's live `frame_generator` choices (dlss, fsr, mvfg, ditto). launch-funk.ps1 turns `xess` plus the
    // `frame_generation` multiplier (2x/3x/4x) into LARP_XESS_FG.
    set(1, "frame_generator", "Frame generator", "Select the frame interpolation engine independently of scaling.", &["default", "dlss", "fsr", "mvfg", "ditto", "xess"], "picture"),
    opt(1, "fg_backend", "FG backend", "Choose Streamline or NGX for NVIDIA frame generation.", &["streamline", "ngx"], "streamline"),
    hint(set(1, "reflex", "NVIDIA Reflex", "Reduce input latency. Boost also holds the GPU clock high.", &["default", "off", "on", "boost"], "picture"), "Boost keeps the GPU clock high."),
    opt(1, "cores", "CPU placement", "Fast picks core placement automatically. Free leaves it to Windows.", &["fast", "hybrid", "free"], "fast"),
    opt(1, "recording_threads", "Recording threads", "Set how many workers record graphics commands.", &["5", "6", "7", "8"], "8"),

    set(2, "texture_detail", "Texture detail", "Use coarser textures to reduce video memory use.", &["default", "full", "1 level down", "2 levels down"], "picture"),
    set(2, "ray_reconstruction", "Ray reconstruction", "Denoise traced lighting with DLSS and nvngx_dlssd.dll.", &["default", "off", "on"], "picture"),
    hint(on_restart(set(2, "rr_raw", "Beer RR (Raw Reflections)", "Feeds DLSS Ray Reconstruction raw reflection signals with water and glass guides.", &["default", "off", "on"], "layer")), "Needs DLSS + Ray Reconstruction. Restart."),
    opt(2, "dlss_preset", "DLSS model", "Choose a DLSS preset. Default picks K, M, or L automatically for your GPU and quality mode.", &["default", "k", "l", "j", "e"], "default"),
    hint(on_restart(set(2, "rt_local_shadows", "RT local shadows", "Low avoids known blocky shadows from indoor lights.", RT, "untested")), "Low reduces blocky indoor shadows. Restart."),
    set(2, "rt_directional_shadows", "RT sun shadows", "Set the detail of ray-traced outdoor shadows.", RT, "untested"),
    opt(2, "no_vignette", "Remove vignette", "Keep the corners of the picture bright.", TOGGLE, "off"),
    opt(2, "no_dof", "Remove depth of field", "Keep near and distant objects in focus.", TOGGLE, "off"),
    opt(2, "no_lens_flare", "Remove lens flare", "Hide flare from bright light sources.", TOGGLE, "off"),
    opt(2, "no_dark_edges", "Remove dark edges", "Disable the screen-edge gradient.", TOGGLE, "off"),
    opt(2, "no_screen_overlay", "Remove screen overlay", "Disable the full-screen overlay effect.", TOGGLE, "off"),

    opt(3, "audio_gain", "Audio gain", "Scale the output volume. A value of 1 keeps the original level.", &["0.25", "0.5", "0.75", "1", "1.25", "1.5"], "1"),
    opt(3, "audio_reverb", "Reverb", "Process room reflections in the audio mix.", TOGGLE, "on"),
    hint(opt(3, "audio_lock", "Audio lock", "Keep up to 1 GiB of audio memory in RAM to reduce paging.", TOGGLE, "off"), "Reserves up to 1 GiB of RAM."),
    opt(3, "dualsense_triggers", "DualSense triggers", "Use adaptive trigger resistance on a supported controller.", TOGGLE, "on"),

    hint(opt(4, "stream_budget", "Streaming budget", "Limit memory for streamed assets in MB.", &["default", "2500", "3000", "3500", "4096", "5000", "6236"], "default"), "In MB"),
    hint(opt(4, "kept_mips_mb", "Texture retention", "Keep texture mip levels in memory. Default is 512 MiB.", &["default", "512", "1024", "2048"], "default"), "In MiB. Default is 512."),
    hint(opt(4, "alias_share", "Shared render targets", "Default shares memory on GPUs with less than 10 GB.", &["default", "off", "on"], "default"), "Default enables sharing below 10 GB of VRAM."),
    hint(opt(4, "shader_wait", "Pipeline wait", "Full (Strict) waits for a late pipeline and never skips a draw. Skip (Relaxed) skips a draw whose pipeline is not compiled yet.", &["full", "skip"], "full"), "Strict is recommended after one Prepare Shaders run."),
    hint(opt(4, "warm_mode", "Startup shader warm-up", "Selective (default) compiles only needed or changed pipelines at startup. All compiles the whole recorded catalog up front.", &["all", "selective"], "selective"), "Only applies when Shader preparation is Balanced."),
    opt(4, "hot_pipelines", "Startup pipelines", "Limit the number of frequently used pipelines loaded at startup.", &["default", "0", "2000", "4000", "8000"], "default"),
    opt(4, "bg_prewarm", "Background prewarm", "Prepare additional pipelines in the background.", TOGGLE, "off"),
    opt(4, "bg_prewarm_threads", "Prewarm workers", "Limit CPU workers used during background preparation.", &["1", "2", "3", "4"], "2"),
    opt(4, "quad_fallback", "Quad fallback", "Draw the base pipeline while a fade variant compiles.", TOGGLE, "on"),
    hint(opt(4, "patch_zen2", "Zen 2 compatibility", "Patch missing instructions on Intel CPUs. Ryzen skips this step.", TOGGLE, "on"), "Skipped on Ryzen CPUs."),
    opt(4, "memory_saver", "Memory saver", "Release idle copies in system memory sooner.", TOGGLE, "on"),
    // Engine tuning of the launch script: the rest of its option table.
    opt(4, "descriptor_stripes", "Descriptor lock stripes", "1 gives 1024 cache-line locks, which removes contention between recording threads.", &["default", "1"], "1"),
    opt(4, "reflex_sleep", "Pre-tick Reflex sleep", "On (default) keeps mouse input smooth under Reflex and Frame Generation. Off skips pre-tick CPU sleep.", TOGGLE, "on"),
    opt(4, "nv_fast_float", "NVIDIA fast float", "Shader float optimisation for NVIDIA GPUs.", TOGGLE, "off"),
    opt(4, "memory_fast_fault", "Fast page faults", "Faster handling of first-touch memory pages.", TOGGLE, "on"),
    opt(4, "bvh_same_page", "BVH same page", "Keep ray-tracing BVH data in one page (Blackwell 16 B layout).", TOGGLE, "on"),
    hint(opt(4, "memory_waterfall", "Memory waterfall", "Keep this off on every GPU. On an AMD RX 9000 it can crash amdxc64.dll.", TOGGLE, "off"), "Keep off on all GPUs."),
    opt(4, "mesh_dynamic_counts", "Mesh dynamic counts", "Use dynamic mesh shader counts.", TOGGLE, "on"),
    opt(4, "opt_cfg_merge", "Shader CFG merge", "Merge basic blocks in translated shaders.", TOGGLE, "on"),
    opt(4, "copy_slabs", "Copy slabs", "Serve small host copies from standing heaps.", TOGGLE, "on"),
    opt(4, "buffer_ahead", "Buffer ahead", "Make host copies of buffer view writes on a worker ahead of the draw.", TOGGLE, "on"),
    opt(4, "wc_keep", "Write-combined keep", "Keep write-combined mappings between frames.", TOGGLE, "on"),
    opt(4, "rt_struct_cache", "RT structure cache", "Opt-in cache of ray-tracing structures. Experimental.", TOGGLE, "off"),
    opt(4, "rt_fast_build", "RT fast build", "Opt-in fast ray-tracing builds. Off keeps the stock flags.", &["off", "tlas", "dynamic", "all"], "off"),
    hint(opt(4, "rt_ultra", "RT Ultra presets", "Opt-in ray-tracing tuning presets (LARP_RT_ULTRA). Off keeps the game's own values.", &["off", "auto", "crisp", "max", "raw"], "off"), "Opt-in. Applies at the next start."),
    opt(4, "texture_bias", "Texture LOD bias", "Texture LOD softening under upscalers (LARP_TEXTURE_BIAS). Off (default) keeps the title's sharp mip bias; auto softens to curb moire.", &["off", "auto", "0", "0.25", "0.5", "1", "1.5", "2"], "off"),
    opt(4, "aniso_16", "16x anisotropic filtering", "Raise plain anisotropic texture filtering to 16x (LARP_ANISO_16). Shadow and min/max samplers keep the title's own.", TOGGLE, "on"),
    opt(4, "f16_native", "Native half floats", "Bit-exact native half-float shader conversion (LARP_F16_NATIVE). Replaces 43-op emulation; toggling recompiles shaders.", TOGGLE, "on"),
    opt(4, "interp_high_half", "Interpolant high half", "Fixes opaque smoke/fire/vortex rectangles (LARP_INTERP_HIGH_HALF). Toggling recompiles shaders.", TOGGLE, "on"),
    opt(4, "trainer", "Trainer controller hold", "Pause pad input while a Z-ROX trainer menu is open.", TOGGLE, "off"),
    opt(2, "no_aim_vignette", "Remove aim vignette", "Disable the darkening around the picture while aiming.", TOGGLE, "off"),
    // Overrides: where the launch script keeps data and cache.
    path_opt(4, "data_dir", "Save and settings folder", "default, portable (.\\data beside the launcher) or a folder path."),
    path_opt(4, "cache_dir", "Shader and pipeline cache folder", "default, portable (.\\cache beside the launcher) or a folder path."),
    // Reflex 2 (NVIDIA latency): written to settings.ini, read live by builds that have it.
    // DLSS 5 neural rendering: the same settings.ini key as VODKA v0.7.2, off unless turned on.
    hint(default_is(set(1, "neural_rendering", "Neural Rendering (DLSS 5)", "Experimental. Needs an RTX 50-series GPU, DLSS, FSR or XeSS upscaling and NVIDIA's signed nvngx_dlssnr.dll in bin\\dlss. Uses extra GPU time and VRAM.", TOGGLE, "picture"), "off"), "Experimental. RTX 50-series only."),
    // Draw distance and densities: read live by builds whose engine has them.
    hint(set(2, "draw_scale", "Draw distance", "Scale object and grass detail distances. Below 100% also culls more small objects to cut CPU draw calls.", DRAW_SCALE, "picture"), "100% is the game's own distance."),
    set(2, "crowd_density", "Crowd density", "Scale ambient pedestrian and scenario spawns to cut CPU AI and draw load.", DENSITY, "picture"),
    set(2, "traffic_density", "Traffic density", "Scale road and parked vehicle spawns to cut CPU simulation and draw load.", DENSITY, "picture"),
    hint(set(1, "frame_warp", "Reflex 2 Frame Warp", "Warp each frame to the latest camera aim just before display. Needs nvngx_latewarp.dll and a build with Reflex 2.", &["default", "off", "on"], "picture"), "Experimental. NVIDIA only."),
];

/// The title's HDR sliders as VODKA 1c0235c5 lists them (`HDR_PEAKS` in nits,
/// `HDR_LEVELS` 0 to 100 in steps of 5).
const HDR_PEAKS: &[&str] = &[
    "default", "400", "500", "600", "700", "800", "900", "1000", "1100", "1200", "1300", "1400", "1500", "1600", "1700", "1800",
    "1900", "2000", "2500", "3000", "4000",
];
const HDR_LEVELS: &[&str] = &[
    "default", "0", "5", "10", "15", "20", "25", "30", "35", "40", "45", "50", "55", "60", "65", "70", "75", "80", "85", "90",
    "95", "100",
];

/// Build-dependent extras.
/// `settings.ini` keys stay locked on a `larp.exe` that does not name them
/// (`ENGINE_ONLY` in lib.rs); `options.ini` keys stay off until the launch
/// script lists them (`Settings::unsupported`), so they are kept apart from
/// `FIELDS`, whose keys the repository's script must all accept.
#[rustfmt::skip]
pub const EXTRA_FIELDS: &[Field] = &[
    hint(opt(2, "weather_fix", "Weather fix", "Dynamic weather progression and seasonal schedule fixes (sov87's community fix, LARP_WEATHER_FIX=1). Off keeps the game's own weather.", TOGGLE, "on"), "Applies at the next start."),
    hint(default_is(set(2, "rain_fix", "Rain fix", "Restores missing free-roam rain on build 1.0.2.1. Missions and cutscenes keep their own rain.", TOGGLE, "picture"), "on"), "Live in F10."),
    default_is(set(2, "nofilter_vignette", "No filter: vignette", "Holds the title's vignette and dark screen edges at neutral (timecycle). Build 1.0.2.1 only.", TOGGLE, "picture"), "off"),
    default_is(set(2, "nofilter_color", "No filter: colour filter", "Removes the warm yellow/green tint of the title's colour temperature (timecycle). Build 1.0.2.1 only.", TOGGLE, "picture"), "off"),
    default_is(set(2, "nofilter_grain", "No filter: film grain", "Removes the film grain some of the title's screen effects add (timecycle). Build 1.0.2.1 only.", TOGGLE, "picture"), "off"),
    default_is(set(2, "nofilter_lens", "No filter: lens effects", "Removes chromatic aberration and lens distortion from the title's screen effects (timecycle). Build 1.0.2.1 only.", TOGGLE, "picture"), "off"),
    hint(opt(0, "renodx_hdr", "RenoDX HDR tone mapping", "Opt-in RenoDX-style HDR tone mapping of the final picture. Needs HDR output on and a build that has it.", TOGGLE, "off"), "Experimental. Needs HDR on."),
    hint(set(0, "hdr_peak_brightness", "HDR peak brightness", "Brightest highlights in HDR, in nits. Set it to your display's peak. The game's default is 1000.", HDR_PEAKS, "picture"), "In nits. Game default 1000."),
    hint(set(0, "hdr_black_level", "HDR black level", "How dark the shadows get in HDR. Lower gives deeper blacks. The game's default is 50.", HDR_LEVELS, "picture"), "0 to 100. Game default 50."),
    hint(set(0, "hdr_brightness", "HDR brightness", "Overall brightness of the picture in HDR. Highlights stay under the peak brightness. The game's default is 50.", HDR_LEVELS, "picture"), "0 to 100. Game default 50."),
];

/// `options.ini` keys of older launch scripts that the v1.6.2 script dropped
/// (it warns and ignores them; `shader_wait` replaces both). Shown only while
/// the install's script still lists them.
#[rustfmt::skip]
pub const LEGACY_FIELDS: &[Field] = &[
    opt(4, "pipeline_wait_ms", "Pipeline compile budget", "Per-frame time to wait for pipelines in ms. 0 waits cleanly for every pipeline. Older launch scripts only; v1.6.2 uses Pipeline wait.", &["0", "default"], "0"),
    opt(4, "pipeline_drop_ms", "Pipeline drop window", "Time after which a late pipeline is dropped in ms. 0 never drops one. Older launch scripts only; v1.6.2 uses Pipeline wait.", &["0", "default"], "0"),
];

/// Keys an older launch script ignores with a warning instead of stopping on
/// them. (The current `launch-funk.ps1` passes over any unknown key with a
/// warning; these are the ones every script it replaced accepted too.)
pub const IGNORED_KEYS: [&str; 2] = ["pipeline_wait_ms", "pipeline_drop_ms"];

/// An `options.ini` key that takes a file or folder inside the install, or
/// `default` for the place named in `note`.
const fn place_opt(key: &'static str, name: &'static str, note: &'static str, hint: &'static str) -> Field {
    let mut f = opt(4, key, name, note, &["default"], "default");
    f.free = true;
    f.hint = hint;
    f
}

/// The advanced options of the VODKA launch script. A script that does not
/// list a key leaves its control off (`Settings::unsupported`), and `apply`
/// refuses to write it, so an older script is never given a key it rejects.
/// They are kept apart from `FIELDS`, whose keys the repository's own script
/// must all accept.
#[rustfmt::skip]
pub const VODKA_FIELDS: &[Field] = &[
    opt(4, "ultimate_edition", "Ultimate Edition", "Own the Ultimate Edition: adds its entitlement to LARP_OWNED at launch.", TOGGLE, "off"),
    opt(4, "vice_city_pack", "Vice City Pack", "Own the Vice City Pack: adds its entitlement to LARP_OWNED at launch.", TOGGLE, "off"),
    place_opt("mfg_dll", "Custom MFG-Unlocker DLL", "A DLL for multi frame generation. default is mfg\\MFGUnlocker.dll beside the launcher.", "Default: mfg\\MFGUnlocker.dll"),
    place_opt("shader_replace_dir", "Shader replacements folder", "Folder of replacement shaders. default is shader-replace\\ beside the launcher.", "Default: shader-replace\\"),
    hint(opt(4, "dlss_int8", "DLSS INT8 acceleration", "Use INT8 math for DLSS on RTX 20 and 30 series GPUs.", TOGGLE, "off"), "RTX 20 and 30 series."),
    opt(4, "dlss_sharpener", "DLSS sharpener", "Sharpen the DLSS picture with RCAS or CAS. Default leaves the engine's choice.", &["default", "off", "rcas", "cas"], "default"),
    // Auto (default): Full (all) on a fresh install with no cache yet, then selective on every launch after.
    hint(opt(4, "shader_prep", "Shader preparation", "Auto (default) compiles the full catalog once on a fresh install, then switches to selective so repeat launches and updates only compile new or changed shaders. Full always warms everything; Fast warms only used pipelines.", &["auto", "full", "balanced", "fast"], "auto"), "Auto skips already-compiled shaders on repeat launches."),
    opt(4, "lazy_pipelines", "Lazy pipeline compilation", "Compile pipelines when first drawn instead of during preparation.", TOGGLE, "off"),
];

/// `options.ini` keys the launch script takes as command-line switches
/// (`-AsyncCompute`) instead of `$opt` table entries, so `script_defaults`
/// never lists them. `async_compute` is opt-in off (the script passes
/// `-AsyncCompute` to set `LARP_ASYNC_COMPUTE=1`).
#[rustfmt::skip]
pub const SWITCH_FIELDS: &[Field] = &[
    opt(4, "async_compute", "Async compute", "Run the title's compute queues on a true D3D12 compute queue so they overlap its graphics work. Off (default) is measured faster on most cards.", TOGGLE, "off"),
];

/// Whether an `options.ini` key reaches the game as a launch-script switch
/// (`SWITCH_FIELDS`) rather than an `$opt` table entry.
pub fn is_switch(key: &str) -> bool {
    SWITCH_FIELDS.iter().any(|f| f.key == key)
}

/// Every field the launcher can edit: the hand-written ones, then the
/// engine's own settings that none of them covers.
pub fn all_fields() -> &'static [Field] {
    static ALL: OnceLock<Vec<Field>> = OnceLock::new();
    ALL.get_or_init(|| {
        let taken: Vec<&str> = FIELDS
            .iter()
            .chain(VODKA_FIELDS)
            .chain(EXTRA_FIELDS)
            .chain(LEGACY_FIELDS)
            .chain(SWITCH_FIELDS)
            .map(|f| f.key)
            .collect();
        let mut all = FIELDS.to_vec();
        all.extend_from_slice(VODKA_FIELDS);
        all.extend_from_slice(EXTRA_FIELDS);
        all.extend_from_slice(LEGACY_FIELDS);
        all.extend_from_slice(SWITCH_FIELDS);
        all.extend(crate::advanced::engine_fields(&taken));
        all
    })
}

pub fn field(key: &str) -> Option<&'static Field> {
    all_fields().iter().find(|f| f.key == key)
}

/// A folder setting: a word, or a path with nothing the launch script's line
/// reader would cut or mangle.
fn valid_free_text(key: &str, value: &str) -> bool {
    let v = value.trim();
    if v != value || v.is_empty() || v.len() > 240 {
        return false;
    }
    if v.chars().any(|c| c.is_control() || matches!(c, ';' | '#' | '"' | '<' | '>' | '|' | '*' | '?')) {
        return false;
    }
    if matches!(key, "mfg_dll" | "shader_replace_dir") {
        // `default`, or a path (relative to the install or absolute) with no `..`.
        return v == "default"
            || !Path::new(v)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir));
    }
    if matches!(key, "data_dir" | "cache_dir") {
        return matches!(v, "default" | "portable" | "local") || Path::new(v).is_absolute();
    }
    false
}

/// A `WxH` size within what the engine accepts (1280x720 to 7680x4320).
pub fn valid_resolution(text: &str) -> bool {
    let number = |s: &str| {
        (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<u32>().ok())
            .flatten()
    };
    text.split_once('x')
        .and_then(|(w, h)| Some((number(w)?, number(h)?)))
        .is_some_and(|(w, h)| (1280..=7680).contains(&w) && (720..=4320).contains(&h))
}

/// A file's value as the launcher shows it: the spelling of the matching
/// choice (the engine reads any case and the numbers it stores), else the
/// text itself.
fn read_value(field: &Field, raw: &str) -> String {
    if field.free {
        return raw.trim().to_owned();
    }
    let v = canonical(field.key, raw);
    if field.file == FileKind::Settings
        && let Some(text) = crate::advanced::normalize(field.key, &v)
    {
        return text.to_owned();
    }
    field
        .values
        .iter()
        .find(|c| c.eq_ignore_ascii_case(&v))
        .map_or(v, |c| (*c).to_owned())
}

/// Older `settings.ini` level names that the engine still reads.
fn canonical(key: &str, value: &str) -> String {
    let v = value.trim().to_ascii_lowercase();
    if key.starts_with("rt_") && matches!(v.as_str(), "medium" | "high" | "ultra") {
        return "full".to_owned();
    }
    v
}

pub fn accepts(field: &Field, value: &str) -> bool {
    field.values.contains(&value)
        || (field.key == "resolution" && valid_resolution(value))
        || (field.free && valid_free_text(field.key, value))
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    pub console: &'static str,
    #[serde(skip)]
    pub values: &'static [(&'static str, &'static str)],
}

macro_rules! preset_values {
    ($res:literal, $fps:literal, $mode:literal, $texture:literal, $budget:literal) => {
        &[
            ("resolution", $res),
            ("frame_rate", $fps),
            ("upscaler", "default"),
            ("upscaler_mode", $mode),
            ("frame_generation", "off"),
            ("texture_detail", $texture),
            ("stream_budget", $budget),
        ]
    };
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "console",
        label: "Console Quality",
        console: "series-x",
        values: preset_values!("2560x1440", "30", "quality", "full", "default"),
    },
    Preset {
        id: "balanced",
        label: "Balanced",
        console: "series-x",
        values: preset_values!("2560x1440", "60", "balanced", "full", "default"),
    },
    // PS5 Pro: balanced ray tracing over a High quality base for 12-16 GB
    // GPUs. DLSS Quality + Ray Reconstruction + 2x frame generation with
    // Reflex boost; the resolution and frame cap are left to the monitor and
    // the user (frame_rate keeps the 30 FPS target).
    Preset {
        id: "ps5_pro",
        label: "PS5 Pro",
        console: "series-x",
        values: &[
            ("upscaler", "dlss"),
            ("ray_reconstruction", "on"),
            ("upscaler_mode", "quality"),
            ("frame_generation", "2x"),
            ("frame_generator", "dlss"),
            ("reflex", "boost"),
            ("frame_rate", "30"),
            ("aniso_16", "on"),
            ("rt_ultra", "crisp"),
            ("weather_fix", "on"),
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
            ("map_msaa", "on"),
            ("damage_models_enabled", "on"),
            ("motion_blur", "on"),
            ("directional_screen_space_shadow_quality", "2"),
            ("vehicle_hd_count", "2"),
        ],
    },
    // 7-8 GB: Series S at 1080p, Quality, no frame generation, a 2500 MB
    // streaming budget, full textures first (drop a level only if it
    // stutters or crashes).
    Preset {
        id: "low_vram_8gb",
        label: "8 GB Limited",
        console: "series-s",
        values: preset_values!("1920x1080", "40", "quality", "full", "2500"),
    },
    // 5-6 GB: experimental. Series S at 900p and 30 FPS, a texture level down.
    Preset {
        id: "low_vram_6gb",
        label: "6 GB Experimental",
        console: "series-s",
        values: preset_values!("1600x900", "30", "balanced", "1 level down", "2500"),
    },
];

/// The preset whose console profile and values all match, else `custom`.
pub fn detect_preset(values: &BTreeMap<String, String>, console: &str) -> &'static str {
    PRESETS
        .iter()
        .find(|p| {
            p.console == console
                && p.values.iter().all(|(k, v)| {
                    let now = values.get(*k).map(String::as_str);
                    // A full texture level and "default" are the same thing.
                    now == Some(*v)
                        || (*k == "texture_detail" && *v == "full" && now == Some("default"))
                })
        })
        .map_or("custom", |p| p.id)
}

/// `settings.ini` keys that older launchers kept in `options.ini`, where the
/// launch script turns them into `LARP_UPSCALER_SCALE` / `LARP_RR`. The engine
/// lets an environment variable win over `settings.ini`, which locks the
/// setting in F10, so they now live in `settings.ini` and the old line is put
/// back to `default`.
pub const FORMER_OPTIONS: [&str; 2] = ["upscaler_mode", "ray_reconstruction"];

/// Values an older launcher could write that the engine never had, and the
/// value that replaces each. Empty: Intel XeSS frame generation is now a
/// `frame_generator` value, so nothing an older launcher wrote is retired.
pub const RETIRED_VALUES: &[(&str, &str, &str)] = &[];

/// The `RETIRED_VALUES` the two files hold, as the changes that replace them.
fn retired(options: &Ini, settings: &Ini) -> Vec<(String, String)> {
    RETIRED_VALUES
        .iter()
        .filter(|(key, old, _)| {
            let ini = match field(key).map(|f| f.file) {
                Some(FileKind::Options) => options,
                Some(FileKind::Settings) => settings,
                None => return false,
            };
            ini.get(key).is_some_and(|v| v.eq_ignore_ascii_case(old))
        })
        .map(|(key, _, new)| ((*key).to_owned(), (*new).to_owned()))
        .collect()
}

/// The values `options.ini` still locks through the environment: each former
/// option set to something other than `default` (and valid, as the script
/// would refuse anything else).
fn env_locks(options: &Ini) -> Vec<(String, String)> {
    FORMER_OPTIONS
        .iter()
        .filter_map(|&key| {
            let f = field(key)?;
            let value = read_value(f, options.get(key)?);
            (value != "default" && accepts(f, &value)).then(|| (key.to_owned(), value))
        })
        .collect()
}

/// The two files of one install.
pub struct Files {
    pub options: PathBuf,
    pub settings: PathBuf,
}

// The rain setting follows the launch option until a Picture override is saved.
fn file_default(field: &Field, defaults: &BTreeMap<String, String>, options: &Ini) -> String {
    if field.key == "rain_fix"
        && let Some(value) = options.get(field.key).or_else(|| defaults.get(field.key).map(String::as_str))
        && let Some(choice) = TOGGLE.iter().find(|choice| choice.eq_ignore_ascii_case(value))
    {
        return (*choice).to_owned();
    }
    default_of(field, defaults)
}

impl Files {
    pub fn path(&self, kind: FileKind) -> &Path {
        match kind {
            FileKind::Options => &self.options,
            FileKind::Settings => &self.settings,
        }
    }

    /// Each key's effective value: what the file says, else the default.
    pub fn values(
        &self,
        defaults: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, String>, String> {
        let options = Ini::load(&self.options)?;
        let settings = Ini::load(&self.settings)?;
        // An old `options.ini` lock wins in the game, so it is what is shown.
        let locks = env_locks(&options);
        Ok(all_fields()
            .iter()
            .map(|f| {
                if let Some((k, v)) = locks.iter().find(|(k, _)| k == f.key) {
                    return (k.clone(), v.clone());
                }
                let ini = match f.file {
                    FileKind::Options => &options,
                    FileKind::Settings => &settings,
                };
                let value = ini
                    .get(f.key)
                    .map(|v| read_value(f, v))
                    .unwrap_or_else(|| file_default(f, defaults, &options));
                (f.key.to_owned(), value)
            })
            .collect())
    }

    /// Writes `changes`, backing up each file that changes into the folder
    /// `backups` gives for it. Nothing is written if any value is invalid.
    pub fn apply(
        &self,
        changes: &[(String, String)],
        defaults: &BTreeMap<String, String>,
        backups: impl Fn(FileKind) -> PathBuf,
    ) -> Result<(), String> {
        let mut changes: Vec<(String, String)> = changes.to_vec();
        for (key, value) in &changes {
            let field = field(key).ok_or_else(|| format!("Unknown setting {key}"))?;
            if !accepts(field, value) {
                return Err(format!("{value} is not a value of {}", field.name));
            }
        }
        // An old `options.ini` lock moves into `settings.ini` (below, its
        // `options.ini` line goes back to `default`), unless it is changed now.
        let options = Ini::load(&self.options)?;
        for lock in env_locks(&options) {
            if !changes.iter().any(|(k, _)| *k == lock.0) {
                changes.insert(0, lock);
            }
        }
        // Combinations the engine cannot run are corrected, not stored.
        let current = self.values(defaults)?;
        let next = |changes: &[(String, String)], key: &str| {
            changes
                .iter()
                .rev()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| current.get(key).cloned().unwrap_or_default())
        };
        if next(&changes, "upscaler") == "off" {
            if !matches!(
                next(&changes, "frame_generation").as_str(),
                "off" | "default"
            ) {
                changes.push(("frame_generation".into(), "off".into()));
            }
            if next(&changes, "upscaler_mode") != "default" {
                changes.push(("upscaler_mode".into(), "default".into()));
            }
        }
        if next(&changes, "frame_generator") == "fsr"
            && !matches!(
                next(&changes, "frame_generation").as_str(),
                "off" | "default" | "2x"
            )
        {
            changes.push(("frame_generation".into(), "2x".into()));
        }

        let mut pending = Vec::new();
        for kind in [FileKind::Options, FileKind::Settings] {
            let path = self.path(kind);
            let mut ini = Ini::load(path)?;
            let before = ini.text();
            for (key, value) in &changes {
                let Some(f) = field(key).filter(|f| f.file == kind) else {
                    continue;
                };
                match ini.get(f.key) {
                    Some(old) if read_value(f, old) == *value => {}
                    // A missing key already means its default.
                    None if file_default(f, defaults, &options) == *value => {}
                    _ => ini.set(f.key, value, f.section),
                }
            }
            if kind == FileKind::Options {
                // Never lock an F10 setting through the environment.
                for key in FORMER_OPTIONS {
                    if ini.get(key).is_some_and(|v| !v.eq_ignore_ascii_case("default")) {
                        ini.set(key, "default", None);
                    }
                }
            }
            if ini.text() != before {
                pending.push((kind, ini.text()));
            }
        }
        for (kind, text) in pending {
            backup_file(self.path(kind), &backups(kind))?;
            write_atomic(self.path(kind), text.as_bytes())?;
        }
        Ok(())
    }

    /// Moves old `options.ini` locks of F10 settings into `settings.ini`, so
    /// the launch script passes no `LARP_*` variable for them. Writes nothing
    /// when there are none.
    pub fn release_env_locks(
        &self,
        defaults: &BTreeMap<String, String>,
        backups: impl Fn(FileKind) -> PathBuf,
    ) -> Result<(), String> {
        let options = Ini::load(&self.options)?;
        if FORMER_OPTIONS
            .iter()
            .all(|k| options.get(k).is_none_or(|v| v.eq_ignore_ascii_case("default")))
        {
            return Ok(());
        }
        self.apply(&env_locks(&options), defaults, backups)
    }

    /// Puts each `RETIRED_VALUES` line back to its replacement, with a backup
    /// of the file. Returns the keys it changed; writes nothing without any.
    pub fn release_retired(
        &self,
        defaults: &BTreeMap<String, String>,
        backups: impl Fn(FileKind) -> PathBuf,
    ) -> Result<Vec<String>, String> {
        let changes = retired(&Ini::load(&self.options)?, &Ini::load(&self.settings)?);
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        self.apply(&changes, defaults, backups)?;
        Ok(changes.into_iter().map(|(k, _)| k).collect())
    }
}

/// The install's own default for a key (from its launch script), else ours.
pub fn default_of(field: &Field, defaults: &BTreeMap<String, String>) -> String {
    match field.file {
        FileKind::Options => defaults
            .get(field.key)
            .cloned()
            .unwrap_or_else(|| field.default.to_owned()),
        FileKind::Settings => field.default.to_owned(),
    }
}

/// The `options.ini` keys and defaults of a `launch-funk.ps1`, from its
/// `$opt = @{ … }` table. The script passes over any other key with a warning
/// (older scripts stopped on it).
pub fn script_defaults(script: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut inside = false;
    for line in script.lines() {
        let t = line.trim();
        if !inside {
            inside = t.starts_with("$opt = @{");
            continue;
        }
        if t.starts_with('}') {
            break;
        }
        if let Some((k, v)) = t.split_once('=') {
            out.insert(k.trim().to_owned(), v.trim().trim_matches('\'').to_owned());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn an_unchanged_file_round_trips_byte_for_byte() {
        for text in [
            "\u{FEFF}; head\r\nresolution = 2560x1440 ; mine\r\n\r\nmystery=1\r\n",
            "a=1\nb = 2\r\nno newline at the end",
            "",
            include_str!("../../../scripts/options.funk.ini"),
        ] {
            assert_eq!(Ini::parse(text).text(), text);
        }
    }

    #[test]
    fn a_changed_value_keeps_comments_spacing_and_line_endings() {
        let mut ini = Ini::parse(
            "\u{FEFF}; head\r\n  frame_rate =   30   ; steady\r\nunknown_key = keep me\r\nhdr=off#x\r\n",
        );
        ini.set("frame_rate", "60", None);
        ini.set("hdr", "auto", None);
        ini.set("vsync", "on", None);
        assert_eq!(
            ini.text(),
            "\u{FEFF}; head\r\n  frame_rate =   60   ; steady\r\nunknown_key = keep me\r\nhdr=auto #x\r\nvsync = on\r\n"
        );
    }

    #[test]
    fn a_new_key_goes_into_its_section() {
        let mut ini = Ini::parse("[picture]\nreflex = on\n\n; about\n[layer]\na = 1");
        ini.set("upscaler", "fsr", Some("picture"));
        ini.set("rt_local_shadows", "low", Some("untested"));
        assert_eq!(
            ini.text(),
            "[picture]\nreflex = on\nupscaler = fsr\n\n; about\n[layer]\na = 1\n\n[untested]\nrt_local_shadows = low\n"
        );
    }

    #[test]
    fn apply_backs_up_replaces_and_keeps_the_rest() {
        let dir = TempDir::new("config");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("data/settings.ini"),
        };
        let original =
            "; keep\r\nresolution = 2560x1440\r\nframe_rate = default\r\ncustom_thing = 7\r\n";
        fs::write(&files.options, original).unwrap();
        let backups = dir.path().join("backups");
        let defaults = BTreeMap::new();
        files
            .apply(
                &[
                    ("frame_rate".into(), "60".into()),
                    ("upscaler".into(), "fsr".into()),
                    ("vsync".into(), "off".into()),
                ],
                &defaults,
                |_| backups.clone(),
            )
            .unwrap();
        assert_eq!(
            fs::read_to_string(&files.options).unwrap(),
            original.replace("default", "60")
        );
        assert_eq!(
            fs::read_to_string(&files.settings).unwrap(),
            "[picture]\r\nupscaler = fsr\r\n"
        );
        let saved: Vec<_> = fs::read_dir(&backups).unwrap().flatten().collect();
        assert_eq!(
            saved.len(),
            1,
            "only the existing file had something to back up"
        );
        assert_eq!(fs::read_to_string(saved[0].path()).unwrap(), original);
    }

    #[test]
    fn an_invalid_value_writes_nothing() {
        let dir = TempDir::new("invalid");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        for bad in [
            ("resolution", "640x480"),
            ("hdr", "maybe"),
            ("data_dir", "x"),
            ("frame_rate", "60\nhdr = on"),
        ] {
            let changes = [("vsync".into(), "on".into()), (bad.0.into(), bad.1.into())];
            assert!(
                files
                    .apply(&changes, &BTreeMap::new(), |_| dir.path().join("b"))
                    .is_err(),
                "{bad:?}"
            );
        }
        assert!(!files.options.exists());
    }

    #[test]
    fn turning_the_upscaler_off_turns_frame_generation_off() {
        let dir = TempDir::new("constraints");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        fs::write(&files.settings, "[picture]\nframe_generation = 4x\n").unwrap();
        files
            .apply(
                &[("upscaler".into(), "off".into())],
                &BTreeMap::new(),
                |_| dir.path().join("b"),
            )
            .unwrap();
        let values = files.values(&BTreeMap::new()).unwrap();
        assert_eq!(values["frame_generation"], "off");
    }

    #[test]
    fn old_options_locks_move_to_settings_and_leave_f10_free() {
        let dir = TempDir::new("env-locks");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        let options = "vsync = off\r\nupscaler_mode = quality ; mine\r\nray_reconstruction = off\r\n";
        fs::write(&files.options, options).unwrap();
        fs::write(&files.settings, "[picture]\r\nupscaler_mode = performance\r\n").unwrap();
        let defaults = BTreeMap::new();
        // The lock wins in the game, so it is the value shown.
        let values = files.values(&defaults).unwrap();
        assert_eq!((values["upscaler_mode"].as_str(), values["ray_reconstruction"].as_str()), ("quality", "off"));

        files.release_env_locks(&defaults, |_| dir.path().join("b")).unwrap();
        assert_eq!(
            fs::read_to_string(&files.options).unwrap(),
            "vsync = off\r\nupscaler_mode = default ; mine\r\nray_reconstruction = default\r\n"
        );
        let settings = Ini::load(&files.settings).unwrap();
        assert_eq!(settings.get("upscaler_mode"), Some("quality"));
        assert_eq!(settings.get("ray_reconstruction"), Some("off"));
        assert_eq!(files.values(&defaults).unwrap(), values);

        // Nothing left to release: nothing is written.
        let before = fs::read_dir(dir.path().join("b")).unwrap().count();
        files.release_env_locks(&defaults, |_| dir.path().join("b")).unwrap();
        assert_eq!(fs::read_dir(dir.path().join("b")).unwrap().count(), before);
    }

    #[test]
    fn a_change_to_a_locked_setting_replaces_the_lock() {
        let dir = TempDir::new("env-lock-change");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        fs::write(&files.options, "upscaler_mode = quality\nray_reconstruction = on\n").unwrap();
        files
            .apply(&[("upscaler_mode".into(), "default".into())], &BTreeMap::new(), |_| dir.path().join("b"))
            .unwrap();
        let values = files.values(&BTreeMap::new()).unwrap();
        assert_eq!((values["upscaler_mode"].as_str(), values["ray_reconstruction"].as_str()), ("default", "on"));
        let options = Ini::load(&files.options).unwrap();
        assert!(FORMER_OPTIONS.iter().all(|k| options.get(k) == Some("default")));
    }

    #[test]
    fn an_xess_frame_generator_is_kept_and_nothing_is_retired() {
        let dir = TempDir::new("retired");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        let backups = dir.path().join("b");
        let original = "[picture]\r\nupscaler = xess\r\nframe_generator = XeSS ; old launcher\r\n";
        fs::write(&files.settings, original).unwrap();
        assert!(accepts(field("frame_generator").unwrap(), "xess"), "XeSS frame generation is now a frame_generator");
        assert!(accepts(field("upscaler").unwrap(), "xess"), "XeSS stays an upscaler");

        // Nothing is retired any more, so the file is left as it is.
        assert!(files.release_retired(&BTreeMap::new(), |_| backups.clone()).unwrap().is_empty());
        assert_eq!(fs::read_to_string(&files.settings).unwrap(), original);
    }

    #[test]
    fn presets_are_detected_after_being_applied() {
        let dir = TempDir::new("presets");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        for preset in PRESETS {
            let changes: Vec<_> = preset
                .values
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            files
                .apply(&changes, &BTreeMap::new(), |_| dir.path().join("b"))
                .unwrap();
            let values = files.values(&BTreeMap::new()).unwrap();
            assert_eq!(detect_preset(&values, preset.console), preset.id);
        }
    }

    #[test]
    fn old_ray_tracing_levels_read_as_full() {
        assert_eq!(canonical("rt_local_shadows", "Ultra"), "full");
        assert_eq!(canonical("texture_detail", "full"), "full");
    }

    #[test]
    fn the_launch_scripts_table_covers_every_options_key() {
        let defaults = script_defaults(include_str!("../../../scripts/launch-funk.ps1"));
        assert_eq!(defaults["resolution"], "2560x1440");
        for f in FIELDS.iter().filter(|f| f.file == FileKind::Options) {
            assert!(
                defaults.contains_key(f.key),
                "launch-funk.ps1 would reject {}",
                f.key
            );
            assert_eq!(defaults[f.key], f.default, "{}", f.key);
        }
    }

    #[test]
    fn vodka_options_are_listed_once_and_only_take_safe_values() {
        let mut keys: Vec<&str> = all_fields().iter().map(|f| f.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all_fields().len(), "a key is listed twice");
        for f in VODKA_FIELDS {
            assert_eq!(f.file, FileKind::Options);
            assert!(accepts(f, f.default), "{}", f.key);
            assert!(field(f.key).is_some());
        }
        let dll = field("mfg_dll").unwrap();
        assert!(accepts(dll, "default"));
        assert!(accepts(dll, r"C:\mods\MFGUnlocker.dll"));
        assert!(accepts(dll, "mfg/MFGUnlocker.dll"));
        assert!(!accepts(dll, r"..\evil.dll"));
        assert!(!accepts(dll, "a;b"));
        assert!(!accepts(dll, ""));
        assert!(!accepts(field("shader_replace_dir").unwrap(), "x\"y"));
        assert!(accepts(field("dlss_sharpener").unwrap(), "rcas"));
        assert!(!accepts(field("dlss_sharpener").unwrap(), "fxaa"));
        assert!(!accepts(field("shader_prep").unwrap(), "slow"));
    }

    #[test]
    fn the_play_page_switches_take_only_their_two_values() {
        // The Play page writes these keys straight through `set_setting`.
        let script = include_str!("../../../scripts/launch-funk.ps1");
        let defaults = script_defaults(script);
        for (key, values) in [
            ("shader_wait", ["full", "skip"]),
            ("warm_mode", ["all", "selective"]),
        ] {
            let f = field(key).unwrap();
            assert_eq!(f.file, FileKind::Options, "{key}");
            assert_eq!(f.values, values, "{key}");
            assert_eq!(defaults[key], f.default, "{key}");
            assert!(!accepts(f, "bogus"), "{key}");
        }
        assert!(script.contains("$env:LARP_WARM = 'all'"));
    }

    #[test]
    fn async_compute_is_an_option_passed_as_a_script_switch() {
        let f = field("async_compute").unwrap();
        assert_eq!(f.file, FileKind::Options);
        assert!(is_switch("async_compute"));
        assert!(accepts(f, f.default));
        assert_eq!(f.values, ["off", "on"]);
        assert_eq!(f.default, "off");
        assert!(!accepts(f, "maybe"));
        // It is a `param()` switch, never an `$opt` table entry.
        let defaults = script_defaults(include_str!("../../../scripts/launch-funk.ps1"));
        assert!(!defaults.contains_key("async_compute"));
    }

    #[test]
    fn legacy_and_vodka_keys_follow_whichever_script_is_installed() {
        // The v1.6.2 script (engine branch) dropped the two pipeline budgets and
        // gives these defaults; the older one lists the budgets. Both must pass
        // `the_launch_scripts_table_covers_every_options_key`.
        let v162 = "$opt = @{\n    shader_wait = 'full'\n    dlss_sharpener      = 'default'\n    shader_prep         = 'auto'\n}\n";
        let defaults = script_defaults(v162);
        for f in VODKA_FIELDS.iter().filter(|f| defaults.contains_key(f.key)) {
            assert_eq!(defaults[f.key], f.default, "{}", f.key);
            assert!(accepts(f, &defaults[f.key]), "{}", f.key);
        }
        for f in LEGACY_FIELDS {
            assert!(IGNORED_KEYS.contains(&f.key));
            assert!(!FIELDS.iter().any(|g| g.key == f.key), "{} must not be required of every script", f.key);
        }
        let old = script_defaults(include_str!("../../../scripts/launch-funk.ps1"));
        for f in LEGACY_FIELDS.iter().filter(|f| old.contains_key(f.key)) {
            assert_eq!(old[f.key], f.default, "{}", f.key);
        }
    }

    #[test]
    fn extras_use_their_defaults_and_allow_overrides() {
        let dir = TempDir::new("opt-in");
        let files = Files {
            options: dir.path().join("options.ini"),
            settings: dir.path().join("settings.ini"),
        };
        let values = files.values(&BTreeMap::new()).unwrap();
        for f in EXTRA_FIELDS {
            assert!(field(f.key).is_some(), "{}", f.key);
            let want = match f.key {
                "weather_fix" | "rain_fix" => "on",
                _ if f.values == TOGGLE => "off",
                _ => "default",
            };
            assert_eq!(f.default, want, "{}", f.key);
            assert_eq!(values[f.key], want, "{} with no files", f.key);
            assert!(!FIELDS.iter().any(|g| g.key == f.key), "{} is listed twice", f.key);
            if f.file == FileKind::Settings {
                assert_eq!(f.section, Some("picture"), "{}", f.key);
            }
        }
        for key in ["weather_fix", "renodx_hdr"] {
            assert_eq!(field(key).unwrap().file, FileKind::Options);
        }
        for key in ["rain_fix", "nofilter_vignette", "nofilter_color", "nofilter_grain", "nofilter_lens", "hdr_peak_brightness", "hdr_black_level", "hdr_brightness"] {
            assert_eq!(field(key).unwrap().file, FileKind::Settings, "{key}");
        }
        assert!(accepts(field("hdr_peak_brightness").unwrap(), "4000"));
        assert!(!accepts(field("hdr_peak_brightness").unwrap(), "9999"));
        assert!(accepts(field("hdr_black_level").unwrap(), "0"));

        // Turning one on writes only that key, into [picture].
        files
            .apply(&[("nofilter_grain".into(), "on".into())], &BTreeMap::new(), |_| dir.path().join("b"))
            .unwrap();
        assert_eq!(fs::read_to_string(&files.settings).unwrap(), "[picture]\r\nnofilter_grain = on\r\n");
        assert!(!files.options.exists());

        let defaults = script_defaults(include_str!("../../../scripts/launch-funk.ps1"));
        let shipped = Ini::parse(include_str!("../../../scripts/options.funk.ini"));
        for key in ["weather_fix", "rain_fix"] {
            assert_eq!(defaults[key], "on");
            assert_eq!(shipped.get(key), Some("on"));
        }
        fs::write(&files.options, "weather_fix = off\nrain_fix = off\n").unwrap();
        let values = files.values(&defaults).unwrap();
        assert_eq!(values["weather_fix"], "off");
        assert_eq!(values["rain_fix"], "off");
        files
            .apply(&[("rain_fix".into(), "on".into())], &defaults, |_| dir.path().join("b"))
            .unwrap();
        assert_eq!(files.values(&defaults).unwrap()["rain_fix"], "on");
    }

    #[test]
    fn crisp_texture_defaults_agree_across_launcher_script_and_shipped_ini() {
        // texture_bias off (the title's sharp mip bias) and aniso_16 on.
        let defaults = script_defaults(include_str!("../../../scripts/launch-funk.ps1"));
        let shipped = Ini::parse(include_str!("../../../scripts/options.funk.ini"));
        for (key, want) in [("texture_bias", "off"), ("aniso_16", "on")] {
            let f = field(key).unwrap();
            assert_eq!(f.file, FileKind::Options, "{key}");
            assert_eq!(f.default, want, "{key}");
            assert_eq!(defaults[key], want, "{key}");
            assert_eq!(shipped.get(key), Some(want), "{key}");
        }
        assert!(accepts(field("texture_bias").unwrap(), "auto"));
        assert!(accepts(field("aniso_16").unwrap(), "off"));
        assert!(!accepts(field("aniso_16").unwrap(), "8"));
    }

    #[test]
    fn the_repository_script_does_not_list_the_vodka_options_yet() {
        // Until the script has them they stay off (`unsupported`) instead of
        // being written into a file the script would refuse.
        let defaults = script_defaults(include_str!("../../../scripts/launch-funk.ps1"));
        for f in VODKA_FIELDS {
            assert!(
                !defaults.contains_key(f.key) || defaults[f.key] == f.default,
                "{} default differs from the script's",
                f.key
            );
        }
    }
}
