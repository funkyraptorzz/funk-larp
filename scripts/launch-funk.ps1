# Universal launcher for FUNK (fork of larp).
# Works on Intel Core Ultra (hybrid), Core i5/i7/i9, and AMD Ryzen 5/7/9 CPUs.
param(
    [switch]$Intro,
    [switch]$SeriesS,
    [switch]$Profile,
    [switch]$AsyncCompute,
    # Prepare Shaders: a LARP_PRELOAD=1 session with the same profile, catalog,
    # cache and adapter as Play; compiles every catalog pipeline to its blob, then exits.
    [switch]$Preload,
    # Run -Preload without showing a game window (used by funk-launcher.exe background shader prep).
    [switch]$Headless,
    [string]$Resolution,
    [string]$FrameRate,
    [string]$Cores,
    [string]$RecordingThreads
)
$ErrorActionPreference = 'Stop'
# One start at a time (two Play clicks started the game twice and their logs clashed). Held until this
# script ends, i.e. through Prepare Shaders or the game; a start that finds it held says so and stops.
# An abandoned one (a start that was killed) is taken over.
$script:oneStart = New-Object System.Threading.Mutex($false, 'Local\funk-larp-start')
$held = $false
try { $held = $script:oneStart.WaitOne(0) } catch [System.Threading.AbandonedMutexException] { $held = $true }
if (-not $held) {
    Write-Host 'FUNK is already starting or running (another start holds it): this start stopped. Close the game first.' -ForegroundColor Yellow
    exit 1
}
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

# Verify runtime DLLs are installed (D3D12 Agility SDK).
$d3d12Core = Join-Path $bin 'D3D12\D3D12Core.dll'
if (-not (Test-Path -LiteralPath $d3d12Core)) {
    Write-Host 'Runtime DLLs not found yet! Please run setup-runtime.cmd first.' -ForegroundColor Yellow
    Write-Host "Expected: $d3d12Core"
    exit 1
}
if (-not (Test-Path -LiteralPath (Join-Path $bin 'SDL3.dll'))) {
    Write-Host 'SDL3.dll is missing (DualSense/DualShock support). Run setup-runtime.cmd to repair.' -ForegroundColor Yellow
}

# Prompt for game folder on first run if game-dir.txt does not exist.
$gameFile = Join-Path $here 'game-dir.txt'
if (-not (Test-Path -LiteralPath $gameFile)) {
    Write-Host 'First-time setup: paste the full folder path containing game_scarlett_master.exe' -ForegroundColor Cyan
    Write-Host 'Example: C:\Games\MyTitle'
    $entered = (Read-Host 'Game folder').Trim().Trim('"')
    if (-not $entered -or -not (Test-Path -LiteralPath (Join-Path $entered 'game_scarlett_master.exe'))) {
        throw "Could not find game_scarlett_master.exe inside '$entered'"
    }
    Set-Content -LiteralPath $gameFile -Value $entered -Encoding UTF8
}
$gameDir = (Get-Content -LiteralPath $gameFile -TotalCount 1).Trim().Trim('"')
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path -LiteralPath $title)) {
    throw "Game executable not found at $title (edit or delete $gameFile to reconfigure)"
}

$ini = Join-Path $here 'options.ini'
$opt = @{
    resolution          = '2560x1440'
    frame_rate          = 'default'
    recording_threads   = '8'
    cores               = 'fast'
    fg_backend          = 'streamline'
    dlss_preset         = 'default'
    ray_reconstruction  = 'default'
    rr_raw              = 'default'
    descriptor_stripes  = '1'
    hot_pipelines       = 'default'
    bg_prewarm          = 'off'
    bg_prewarm_threads  = '2'
    quad_fallback       = 'on'
    patch_zen2          = 'on'
    reflex_sleep        = 'on'
    kept_mips_mb        = 'default'
    stream_budget       = 'default'
    audio_gain          = '1'
    audio_reverb        = 'on'
    audio_lock          = 'off'
    display_mode        = 'borderless'
    vsync               = 'off'
    shader_wait         = 'full'
    dualsense_triggers  = 'on'
    no_vignette         = 'off'
    no_aim_vignette     = 'off'
    no_dark_edges       = 'off'
    no_screen_overlay   = 'off'
    no_lens_flare       = 'off'
    no_dof              = 'off'
    nv_fast_float       = 'off'
    memory_fast_fault   = 'on'
    bvh_same_page       = 'on'
    memory_waterfall    = 'off'
    mesh_dynamic_counts = 'on'
    opt_cfg_merge       = 'on'
    copy_slabs          = 'on'
    buffer_ahead        = 'on'
    memory_saver        = 'on'
    wc_keep             = 'on'
    rt_struct_cache     = 'off'
    rt_fast_build       = 'off'
    virtual_hud         = 'off'
    hud_placement       = 'default'
    hud_scale           = 'default'
    f16_native          = 'on'
    interp_high_half    = 'on'
    trainer             = 'off'
    upscaler_mode       = 'default'
    hdr                 = 'off'
    hdr_paper_white     = 'default'
    renodx_hdr          = 'off'
    alias_share         = 'default'
    data_dir            = 'default'
    cache_dir           = 'default'
    ultimate_edition    = 'off'
    vice_city_pack      = 'off'
    mfg_dll             = 'default'
    shader_replace_dir  = 'default'
    dlss_int8           = 'off'
    dlss_sharpener      = 'default'
    shader_prep         = 'auto'
    warm_mode           = 'selective'
    lazy_pipelines      = 'off'
    weather_fix         = 'on'
    rain_fix            = 'on'
    rt_ultra            = 'off'
    texture_bias        = 'off'
    aniso_16            = 'on'
}
if (Test-Path -LiteralPath $ini) {
    foreach ($line in Get-Content -LiteralPath $ini) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $parts = $t -split '=', 2
        # Unknown or retired keys are passed over with a warning, so an options.ini from another
        # version (or a launcher that knows more keys) never stops the game from starting.
        if ($parts.Count -lt 2) { Write-Warning "${ini}: not an option, passed over: $line"; continue }
        $k = $parts[0].Trim().ToLowerInvariant()
        $v = $parts[1].Trim().Trim('"').Trim("'").Trim()
        if ($k -notin @('data_dir', 'cache_dir', 'mfg_dll', 'shader_replace_dir')) { $v = $v.ToLowerInvariant() }
        if ($k -in @('pipeline_wait_ms', 'pipeline_drop_ms')) {
            Write-Warning "${ini}: ignoring removed v1.4 option '$k' (use shader_wait = full or skip instead)"
            continue
        }
        if ($null -eq $v -or -not $opt.ContainsKey($k)) { Write-Warning "${ini}: unknown option, passed over: $line"; continue }
        $opt[$k] = $v
    }
}

if ($Resolution) { $opt['resolution'] = $Resolution }
if ($FrameRate) { $opt['frame_rate'] = $FrameRate }
if ($Cores) { $opt['cores'] = $Cores }
if ($RecordingThreads) { $opt['recording_threads'] = $RecordingThreads }
if ($Profile -and -not $FrameRate) { $opt['frame_rate'] = '60' }

# A Prepare Shaders run may come as -Preload or as an inherited LARP_PRELOAD=1
# (e.g. `set LARP_PRELOAD=1 && play-funk.cmd`): read it before the clean-up below.
$inheritedPreload = $env:LARP_PRELOAD
$inheritedFlushS = $env:LARP_PRELOAD_FLUSH_S
$inheritedPreloadHeadless = $env:LARP_PRELOAD_HEADLESS
$preloadRun = $Preload.IsPresent -or ($inheritedPreload -and ($inheritedPreload.Trim().ToLowerInvariant() -in @('1', 'on', 'true', 'yes')))
$preloadHeadless = $Headless.IsPresent -or ($inheritedPreloadHeadless -and ($inheritedPreloadHeadless.Trim().ToLowerInvariant() -in @('1', 'on', 'true', 'yes')))

# Start with a clean LARP_* environment.
Get-ChildItem env:LARP_* -ErrorAction SilentlyContinue | ForEach-Object { Remove-Item "env:$($_.Name)" }

$funkRoot = Join-Path $env:LOCALAPPDATA 'funk-larp'
$localCache = Join-Path $here 'cache'
$localData  = Join-Path $here 'data'
if ($opt['cache_dir'] -in @('portable', 'local')) {
    $env:LARP_CACHE_DIR = $localCache
} elseif ($opt['cache_dir'] -and $opt['cache_dir'] -ne 'default') {
    $env:LARP_CACHE_DIR = $opt['cache_dir']
} elseif ((Test-Path -LiteralPath $localCache -PathType Container) -and (Get-ChildItem -LiteralPath $localCache -Force -ErrorAction SilentlyContinue | Select-Object -First 1)) {
    $env:LARP_CACHE_DIR = $localCache
} else {
    $env:LARP_CACHE_DIR = Join-Path $funkRoot 'cache'
}
if ($opt['data_dir'] -in @('portable', 'local')) {
    $env:LARP_DATA_DIR = $localData
} elseif ($opt['data_dir'] -and $opt['data_dir'] -ne 'default') {
    $env:LARP_DATA_DIR = $opt['data_dir']
} elseif ((Test-Path -LiteralPath $localData -PathType Container) -and (Get-ChildItem -LiteralPath $localData -Force -ErrorAction SilentlyContinue | Select-Object -First 1)) {
    $env:LARP_DATA_DIR = $localData
} else {
    $env:LARP_DATA_DIR = Join-Path $env:APPDATA 'funk-larp\data'
}

# Core & runtime setup.
$env:LARP_CORES = $opt['cores']
$slInterposer = Join-Path $bin 'streamline\sl.interposer.dll'
if ($opt['fg_backend'] -eq 'streamline' -and (Test-Path -LiteralPath $slInterposer)) {
    $env:LARP_FG_BACKEND = 'streamline'
    $env:LARP_STREAMLINE_DIR = Join-Path $bin 'streamline'
} elseif ($opt['fg_backend'] -eq 'ngx') {
    $env:LARP_FG_BACKEND = 'ngx'
}
if (Test-Path -LiteralPath (Join-Path $bin 'dlss\nvngx_dlss.dll')) { $env:LARP_DLSS_PATH = Join-Path $bin 'dlss' }
if (Test-Path -LiteralPath (Join-Path $bin 'fsr\amd_fidelityfx_loader_dx12.dll')) { $env:LARP_FSR_PATH = Join-Path $bin 'fsr' }
if (Test-Path -LiteralPath (Join-Path $bin 'xess\libxess_fg.dll')) { $env:LARP_XESS_PATH = Join-Path $bin 'xess' }
$owned = @()
if ($opt['ultimate_edition'] -eq 'on') { $owned += '9PN4LLBR8RCH' }
if ($opt['vice_city_pack'] -eq 'on') { $owned += '9PLVSSH8849X' }
if ($owned.Count -gt 0) { $env:LARP_OWNED = ($owned -join ',') }
if ($opt['mfg_dll'] -and $opt['mfg_dll'] -ne 'default') { $env:LARP_MFG_UNLOCKER = $opt['mfg_dll'] }
if ($opt['shader_replace_dir'] -and $opt['shader_replace_dir'] -ne 'default') {
    $env:LARP_SHADER_REPLACE = $opt['shader_replace_dir']
} else {
    $env:LARP_SHADER_REPLACE = Join-Path $bin 'shader-replace'
}
if ($opt['dlss_int8'] -eq 'on') { $env:LARP_DLSS_INT8 = '1' }
if ($opt['dlss_sharpener'] -and $opt['dlss_sharpener'] -ne 'default') { $env:LARP_DLSS_SHARPENER = $opt['dlss_sharpener'] }
# warm_mode (selective | all) sets LARP_WARM; shader_prep overrides it:
#   auto     (default): Full (all) on a fresh install with no pipeline cache yet,
#                       then selective on every repeat launch / update (skips
#                       cached pipelines and only compiles new or changed ones).
#   full              : always warm the whole catalog up front (LARP_WARM=all).
#   balanced          : respect warm_mode directly.
#   fast              : only warm used pipelines (LARP_WARM=used).
if ($opt['warm_mode'] -and $opt['warm_mode'] -ne 'default') {
    if ($opt['warm_mode'] -notin @('selective', 'all')) { throw "${ini}: warm_mode must be default, selective or all" }
    $env:LARP_WARM = $opt['warm_mode']
}
if ($opt['shader_prep'] -eq 'auto') {
    $hasBlobCache = $false
    if ($env:LARP_CACHE_DIR -and (Test-Path -LiteralPath $env:LARP_CACHE_DIR)) {
        $pipeDirs = @(Get-ChildItem -LiteralPath $env:LARP_CACHE_DIR -Directory -Filter 'pipelines*' -ErrorAction SilentlyContinue)
        foreach ($pd in $pipeDirs) {
            if ((Get-ChildItem -LiteralPath $pd.FullName -File -Recurse -ErrorAction SilentlyContinue | Select-Object -First 10).Count -ge 10) {
                $hasBlobCache = $true
                break
            }
        }
        if (-not $hasBlobCache) {
            $manifestHit = Get-ChildItem -LiteralPath $env:LARP_CACHE_DIR -File -Filter '*manifest*' -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($manifestHit) { $hasBlobCache = $true }
        }
    }
    $env:LARP_WARM = if ($hasBlobCache) { 'selective' } else { 'all' }
} elseif ($opt['shader_prep'] -eq 'full') {
    $env:LARP_WARM = 'all'
} elseif ($opt['shader_prep'] -eq 'fast') {
    $env:LARP_WARM = 'used'; $env:LARP_PRELOAD_COLD = 'off'; $env:LARP_PRELOAD_THREADS = 'medium'
}
if ($opt['lazy_pipelines'] -eq 'on') { $env:LARP_PRELOAD = '0' }
foreach ($key in @('weather_fix', 'rain_fix')) {
    if ($opt[$key] -notin @('on', 'off')) { throw "${ini}: $key must be on or off" }
}
$env:LARP_WEATHER_FIX = $opt['weather_fix']
$env:LARP_RAIN_FIX = $opt['rain_fix']
# Set after the clean-up and after lazy_pipelines, so Prepare Shaders really runs a
# LARP_PRELOAD=1 session. LARP_PRELOAD and LARP_PRELOAD_FLUSH_S are runtime-only for
# the warm manifest, so the blobs it writes are the ones Play reads.
if ($preloadRun) {
    $env:LARP_PRELOAD = '1'
    $env:LARP_WARM = 'all'
    if ($preloadHeadless) { $env:LARP_PRELOAD_HEADLESS = '1' }
    Remove-Item Env:LARP_PRELOAD_COLD -ErrorAction SilentlyContinue
    if ($opt['shader_prep'] -eq 'fast') { Remove-Item Env:LARP_PRELOAD_THREADS -ErrorAction SilentlyContinue }
    if ($inheritedFlushS) { $env:LARP_PRELOAD_FLUSH_S = $inheritedFlushS.Trim() }
}

if ($opt['dlss_preset'] -and $opt['dlss_preset'] -ne 'default') { $env:LARP_DLSS_PRESET = $opt['dlss_preset'].ToUpperInvariant() }
if ($opt['ray_reconstruction'] -eq 'on') { $env:LARP_RR = '1' } elseif ($opt['ray_reconstruction'] -eq 'off') { $env:LARP_RR = '0' } elseif ($opt['ray_reconstruction'] -ne 'default') { throw "${ini}: ray_reconstruction must be default, on or off" }
if ($opt['rr_raw'] -eq 'on') { $env:LARP_RR_RAW = '1' } elseif ($opt['rr_raw'] -eq 'off') { $env:LARP_RR_RAW = '0' } elseif ($opt['rr_raw'] -ne 'default') { throw "${ini}: rr_raw must be default, on or off" }
if ($opt['descriptor_stripes'] -and $opt['descriptor_stripes'] -ne 'default') { $env:LARP_DESCRIPTOR_STRIPES = $opt['descriptor_stripes'] }
if ($opt['frame_rate'] -and $opt['frame_rate'] -ne 'default') { $env:LARP_FRAME_RATE = $opt['frame_rate'] }
if ($opt['resolution'] -and $opt['resolution'] -ne 'default') { $env:LARP_RESOLUTION = $opt['resolution'] }
if ($opt['recording_threads'] -ne 'default') { $env:LARP_SUBRENDER_WORKERS = $opt['recording_threads'] }
if ($opt['hot_pipelines'] -and $opt['hot_pipelines'] -ne 'default') { $env:LARP_HOT_PIPELINES = $opt['hot_pipelines'] }
if ($opt['bg_prewarm'] -and $opt['bg_prewarm'] -ne 'default') { $env:LARP_BG_PREWARM = $opt['bg_prewarm'] }
if ($opt['bg_prewarm_threads'] -and $opt['bg_prewarm_threads'] -ne 'default') { $env:LARP_BG_PREWARM_THREADS = $opt['bg_prewarm_threads'] }
if ($opt['quad_fallback'] -eq 'off') { $env:LARP_QUAD_FALLBACK = '0' }
if ($opt['patch_zen2'] -eq 'off') { $env:LARP_PATCH_ZEN2 = '0' }
if ($opt['reflex_sleep'] -eq 'off') { $env:LARP_REFLEX_SLEEP = '0' }
if ($opt['upscaler_mode'] -and $opt['upscaler_mode'] -ne 'default') {
    $allowed = @('native', 'ultra quality', 'quality', 'balanced', 'performance', 'ultra performance')
    if ($allowed -notcontains $opt['upscaler_mode']) { throw "${ini}: upscaler_mode must be default or one of: $($allowed -join ', ')" }
    $env:LARP_UPSCALER_SCALE = $opt['upscaler_mode']
}
if ($opt['hdr'] -eq 'on' -or $opt['hdr'] -eq 'auto') { $env:LARP_HDR = '1' }
elseif ($opt['hdr'] -ne 'off') { throw "${ini}: hdr must be auto, on or off" }
if ($opt['hdr_paper_white'] -and $opt['hdr_paper_white'] -ne 'default') { $env:LARP_HDR_PAPER_WHITE = $opt['hdr_paper_white'] }
if ($opt['renodx_hdr'] -and $opt['renodx_hdr'] -ne 'off') {
    $env:LARP_RENODX = if ($opt['renodx_hdr'] -eq 'on') { '1' } else { $opt['renodx_hdr'] }
}
if ($opt['alias_share'] -eq 'off') { $env:LARP_ALIAS_SHARE = '0' } elseif ($opt['alias_share'] -eq 'on') { $env:LARP_ALIAS_SHARE = '1' } elseif ($opt['alias_share'] -ne 'default') { throw "${ini}: alias_share must be default, on or off" }
if ($opt['kept_mips_mb'] -and $opt['kept_mips_mb'] -ne 'default') { $env:LARP_KEPT_MIPS_MB = $opt['kept_mips_mb'] }
if ($Profile) { $env:LARP_CARD_TIMES = '1' }
if ($AsyncCompute) { $env:LARP_ASYNC_COMPUTE = '1' }
if ($opt['audio_reverb'] -eq 'off') { $env:LARP_DSP_CONVOLVE = '0' }
if ($opt['audio_gain'] -ne 'default') { $env:LARP_DSP_GAIN = $opt['audio_gain'] }
if ($opt['audio_lock'] -eq 'on') { $env:LARP_AUDIO_LOCK = '1' }
if ($opt['display_mode'] -eq 'borderless') { $env:LARP_DISPLAY_MODE = 'borderless' }
if ($opt['vsync'] -eq 'on') { $env:LARP_VSYNC = '1' }
if ($opt['shader_wait'] -eq 'skip') { $env:LARP_WAIT_PIPELINES = '0' }
if ($opt['dualsense_triggers'] -eq 'on') { $env:LARP_DS_TRIGGERS = '1' }
if ($opt['no_vignette'] -eq 'on') { $env:LARP_NO_VIGNETTE = '1' }
if ($opt['no_aim_vignette'] -eq 'on') { $env:LARP_NO_AIM_VIGNETTE = '1' }
if ($opt['no_dark_edges'] -eq 'on') { $env:LARP_NO_SCREEN_GRADIENT = '1' }
if ($opt['no_screen_overlay'] -eq 'on') { $env:LARP_NO_SCREEN_OVERLAY = '1' }
if ($opt['no_lens_flare'] -eq 'on') { $env:LARP_NO_LENS_FLARE = '1' }
if ($opt['no_dof'] -eq 'on') { $env:LARP_NO_DOF = '1' }
if ($opt['nv_fast_float'] -eq 'off') { $env:LARP_NV_FAST_FLOAT = '0' } else { $env:LARP_NV_FAST_FLOAT = 'all' }
# Proven low-risk submission/copy-queue wins (from 74-snapshot GPU profile):
$env:LARP_EARLY_COPY_KICK = '1'
$env:LARP_COPY_QUEUE_HIGH_PRIO = '1'
$env:LARP_DIRECT_COPY_KB = '256'
$env:LARP_COPY_MEMO = '1'
if ($opt['memory_fast_fault'] -eq 'off') { $env:LARP_MEMORY_FAST_FAULT = '0' }
if ($opt['bvh_same_page'] -eq 'off') { $env:LARP_BVH_SAME_PAGE = '0' }
if ($opt['memory_waterfall'] -eq 'on') { $env:LARP_MEMORY_WATERFALL = '1' }
if ($opt['mesh_dynamic_counts'] -eq 'off') { $env:LARP_MESH_DYNAMIC_COUNTS = '0' }
if ($opt['opt_cfg_merge'] -eq 'off') { $env:LARP_OPT_CFG_MERGE = '0' }
if ($opt['copy_slabs'] -eq 'off') { $env:LARP_COPY_SLABS = '0'; $env:LARP_ONE_MAKER = '0' }
if ($opt['buffer_ahead'] -eq 'off') { $env:LARP_BUFFER_AHEAD = '0' }
if ($opt['memory_saver'] -eq 'off') { $env:LARP_MEMORY_SAVER = '0' }
if ($opt['wc_keep'] -eq 'off') { $env:LARP_WC_KEEP = '0' }
if ($opt['rt_struct_cache'] -eq 'on') {
    $env:LARP_RT_STRUCT_CACHE = '1'
    $env:LARP_RT_STRUCT_CACHE_MB = '128'
    $env:LARP_RT_STRUCT_CACHE_SECS = '45'
}
if ($opt['rt_fast_build'] -and $opt['rt_fast_build'] -ne 'off') { $env:LARP_RT_FAST_BUILD = $opt['rt_fast_build'] }
if ($opt['virtual_hud'] -eq 'on') { $env:LARP_EXPERIMENTAL_VIRTUAL_HUD = '1' }
# Radar placement / scale on native ultrawide (F10 -> Picture). default leaves F10's own choice;
# any other value fixes it for the run. An unknown value warns and stays default.
$hudPlacement = @{ 'default' = $null; 'centered' = 'centered'; 'screen edges' = 'screen edges'; 'edges' = 'screen edges' }
if (-not $hudPlacement.ContainsKey($opt['hud_placement'])) {
    Write-Warning "${ini}: hud_placement must be default, centered or screen edges; default is used"
} elseif ($hudPlacement[$opt['hud_placement']]) { $env:LARP_HUD_PLACEMENT = $hudPlacement[$opt['hud_placement']] }
$hudScale = @{ 'default' = $null; '50%' = '50%'; '0.5' = '50%'; '75%' = '75%'; '0.75' = '75%'; '100%' = '100%'; '1' = '100%'; '1.0' = '100%'; '125%' = '125%'; '1.25' = '125%'; '150%' = '150%'; '1.5' = '150%' }
if (-not $hudScale.ContainsKey($opt['hud_scale'])) {
    Write-Warning "${ini}: hud_scale must be default, 50%, 75%, 100%, 125% or 150%; default is used"
} elseif ($hudScale[$opt['hud_scale']]) { $env:LARP_HUD_SCALE = $hudScale[$opt['hud_scale']] }
if ($opt['f16_native'] -eq 'on') { $env:LARP_F16_NATIVE = '1' }
if ($opt['interp_high_half'] -eq 'on') { $env:LARP_INTERP_HIGH_HALF = '1' }
if ($opt['trainer'] -eq 'on') { $env:LARP_TRAINER = '1' }
# Opt-in RT Ultra tuning presets (off by default). An unknown value warns and stays off.
$rtUltraValues = @('off', 'auto', 'crisp', 'max', 'raw')
if ($rtUltraValues -notcontains $opt['rt_ultra']) {
    Write-Warning "${ini}: rt_ultra must be one of: $($rtUltraValues -join ', '); off is used"
    $opt['rt_ultra'] = 'off'
}
if ($opt['rt_ultra'] -ne 'off') { $env:LARP_RT_ULTRA = $opt['rt_ultra'] }
# Texture LOD bias softening (LARP_TEXTURE_BIAS): off (default, the title's sharp mip bias), auto (upscaler softening), 0, or softening offset 0.25..2.
$textureBiasValues = @('auto', 'off', '0', '0.25', '0.5', '1', '1.5', '2')
if ($textureBiasValues -notcontains $opt['texture_bias']) {
    Write-Warning "${ini}: texture_bias must be one of: $($textureBiasValues -join ', '); off is used"
    $opt['texture_bias'] = 'off'
}
# Always passed on: the engine's own default (unset) is off, so auto must be named to soften.
$env:LARP_TEXTURE_BIAS = $opt['texture_bias']
# 16x anisotropic floor for plain anisotropic samplers (LARP_ANISO_16): on (default) or off.
if (@('on', 'off') -notcontains $opt['aniso_16']) {
    Write-Warning "${ini}: aniso_16 must be on or off; on is used"
    $opt['aniso_16'] = 'on'
}
$env:LARP_ANISO_16 = if ($opt['aniso_16'] -eq 'off') { '0' } else { '1' }
# Depth of field off: its blur is 0, so its two passes are not run at all, added to any LARP_SKIP_PIPELINES
# already asked for: 456f02b52910aabc the composite (PS_CompositeIndirectDrawBlend, blending the blur back in),
# 03c01507703d7449 the blur (CS_MainBlur). The hashes are of the game's own programs (crates\larp-gpu\src\dof.rs).
if ($env:LARP_NO_DOF -eq '1') {
    $skip = [System.Collections.Generic.List[string]]::new()
    foreach ($h in @(($env:LARP_SKIP_PIPELINES -split '[,;\s]+') + @('456f02b52910aabc', '03c01507703d7449'))) {
        if ($h -and -not $skip.Contains($h.ToLowerInvariant())) { $skip.Add($h.ToLowerInvariant()) }
    }
    $env:LARP_SKIP_PIPELINES = $skip -join ','
}
$env:LARP_STALL_S = '5'

$logs = Join-Path $funkRoot 'logs'
New-Item -ItemType Directory -Force $env:LARP_CACHE_DIR, $env:LARP_DATA_DIR, $logs | Out-Null
$log = Join-Path $logs $(if ($preloadRun) { 'preload-funk.log' } else { 'play-funk.log' })
# The two runs before this one are kept: play-funk-1.log (the last) and play-funk-2.log. Prepare Shaders'
# log is written anew. A rotation that fails (a log held open) leaves the old one to be overwritten.
if (-not $preloadRun -and (Test-Path -LiteralPath $log)) {
    try {
        $one = Join-Path $logs 'play-funk-1.log'
        if (Test-Path -LiteralPath $one) { Move-Item -LiteralPath $one (Join-Path $logs 'play-funk-2.log') -Force }
        Move-Item -LiteralPath $log $one -Force
    } catch { }
}

# --- Safe, non-destructive save detection & one-step import -----------------
# FUNK reads the same 7952987A save folder as upstream larp and other LARP
# forks, so switching forks never costs your saves. If FUNK has no saves yet,
# look for a sibling fork's saves and offer to COPY them in. The source folder
# is never modified or removed.
$funkSaveDir = Join-Path $env:LARP_DATA_DIR '7952987A'
$funkHasSaves = (Test-Path -LiteralPath $funkSaveDir) -and
    (Get-ChildItem -LiteralPath $funkSaveDir -Force -ErrorAction SilentlyContinue | Select-Object -First 1)
$siblingSaves = @(@(
    (Join-Path $env:APPDATA 'larp\data\7952987A'),
    (Join-Path $env:APPDATA 'vodka\data\7952987A')
) | Where-Object {
    (Test-Path -LiteralPath $_ -PathType Container) -and
    (Get-ChildItem -LiteralPath $_ -Force -ErrorAction SilentlyContinue | Select-Object -First 1)
})
if (-not $funkHasSaves -and $siblingSaves.Count -gt 0) {
    Write-Host ''
    Write-Host '  Saves found from another launcher/fork (FUNK reads the same 7952987A save folder):' -ForegroundColor Cyan
    for ($i = 0; $i -lt $siblingSaves.Count; $i++) {
        Write-Host "    [$($i + 1)] $($siblingSaves[$i])" -ForegroundColor Cyan
    }
    Write-Host "  FUNK has no saves yet at: $funkSaveDir" -ForegroundColor Cyan
    Write-Host '  Importing COPIES them there and never touches the original folder.' -ForegroundColor Yellow
    $answer = ''
    try { $answer = (Read-Host '  Import detected saves now? [y/N]').Trim() } catch { }
    if ($answer -match '^(y|yes)$') {
        foreach ($src in $siblingSaves) {
            Copy-Item -LiteralPath $src -Destination $env:LARP_DATA_DIR -Recurse -Force
        }
        Write-Host "  Saves imported into $funkSaveDir" -ForegroundColor Green
    } else {
        Write-Host '  Skipped (nothing copied). See README > Quick Start to import manually.' -ForegroundColor Yellow
    }
}

Set-Location $here
$args_ = @('run', "`"$title`"", '--execute')
if ($SeriesS) { $args_ += @('--console', 'series-s') }
if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
$args_ += '--'
if (-not $Intro) { $args_ += '-skipToIIS' }

$exe = Join-Path $bin 'larp.exe'
if (-not (Test-Path -LiteralPath $exe)) { throw "Executable not found at $exe" }

# Pre-flight read-only check for NVIDIA default 512 MiB shader heap (main cause of exit -2005270523 / 0x887A0005).
$nvHeapDefault = $false
try {
    $prevPref = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $nvOut = (& $exe nv-profile 2>&1) -join "`n"
    $ErrorActionPreference = $prevPref
    if ($LASTEXITCODE -eq 0 -and $nvOut -match 'not set \(the driver''s 512 MiB\)') {
        $nvHeapDefault = $true
    }
} catch {}

# HDR and V-Sync come from options.ini only; settings.ini (F10) has no hdr or vsync key.
$hdrNote = if ($opt['hdr'] -eq 'auto') { 'auto (HDR10 when the Windows display is in HDR mode, otherwise SDR)' }
    elseif ($opt['hdr'] -eq 'on') { 'on (same as auto; falls back to SDR if the display is not in HDR mode)' }
    else { 'off (SDR)' }
# Streamline's proxies present at sync interval 0, so V-Sync cannot apply while they are loaded.
$vsyncIgnored = ($opt['vsync'] -eq 'on') -and ($env:LARP_FG_BACKEND -eq 'streamline')
$vsyncNote = if ($vsyncIgnored) { 'on requested but IGNORED by Streamline (tearing possible)' }
    elseif ($opt['vsync'] -eq 'on') { 'on (no tearing, slightly more latency)' }
    else { 'off (tearing possible without G-SYNC / FreeSync; lowest latency)' }
$misplaced = @()
$fgGenerator = ''
$fgGeneration = ''
$settingsIni = Join-Path $env:LARP_DATA_DIR '7952987A\settings.ini'
if (Test-Path -LiteralPath $settingsIni) {
    try {
        foreach ($line in Get-Content -LiteralPath $settingsIni -ErrorAction Stop) {
            if ($line -match '^\s*(hdr|vsync)\s*=') { $misplaced += $Matches[1].ToLowerInvariant() }
            if ($line -match '^\s*frame_generator\s*=\s*([^;#]*)') { $fgGenerator = $Matches[1].Trim().Trim('"').Trim("'").Trim().ToLowerInvariant() }
            if ($line -match '^\s*frame_generation\s*=\s*([^;#]*)') { $fgGeneration = $Matches[1].Trim().Trim('"').Trim("'").Trim().ToLowerInvariant() }
        }
    } catch {}
}
$misplaced = @($misplaced | Select-Object -Unique)
# Intel XeSS frame generation (LARP_XESS_FG): frame_generator = xess in settings.ini, the multiplier from
# frame_generation (2x by default; 3x and 4x are opt-in, 5x/6x clamp to 4x). Past 2x on cards other than Intel's
# the checks are patched in memory (LARP_XESS_UNLOCK), unsupported by Intel. Intel's files go in bin\xess.
if ($fgGenerator -eq 'xess') {
    $env:LARP_XESS_FG = switch ($fgGeneration) {
        '3x' { '3' }
        '4x' { '4' }
        '5x' { '4' }
        '6x' { '4' }
        default { '2' }
    }
    if ($env:LARP_XESS_FG -in @('3', '4')) { $env:LARP_XESS_UNLOCK = '1' }
}

Write-Host 'funk-larp (portable x86-64-v3 build)' -ForegroundColor Cyan
$consoleName = if ($SeriesS) { 'Series S (-SeriesS)' } else {
    $menuIni = Join-Path $env:LARP_DATA_DIR '7952987A\menu_style.ini'
    $c = if (Test-Path -LiteralPath $menuIni) {
        Get-Content -LiteralPath $menuIni -ErrorAction SilentlyContinue |
            Where-Object { $_ -match '^\s*console\s*=' } | Select-Object -Last 1
    }
    if ($c -match '=\s*series-s\s*$') { 'Series S (menu_style.ini)' } else { 'Series X' }
}
Write-Host "  game:       $title ($consoleName)"
Write-Host "  display:    $($opt['resolution']) @ $($opt['frame_rate']) fps ($($opt['display_mode']), vsync=$($opt['vsync']))"
Write-Host "  cpu/fg:     cores=$($opt['cores']), rec_threads=$($opt['recording_threads']), fg=$(if ($env:LARP_FG_BACKEND) { $env:LARP_FG_BACKEND } else { 'ngx-builtin' }), shader_wait=$($opt['shader_wait'])"
Write-Host "  cache:      $($env:LARP_CACHE_DIR)"
Write-Host "  saves/data: $($env:LARP_DATA_DIR)"
Write-Host "  log:        $log"
if ($preloadRun) {
    Write-Host '  mode:       Prepare Shaders (LARP_PRELOAD=1): compiles every catalog pipeline, then exits' -ForegroundColor Cyan
}
Write-Host "  hdr:        $hdrNote"
Write-Host "  vsync:      $vsyncNote"
if ($vsyncIgnored) {
    Write-Host '  NOTE: for V-Sync, set fg_backend = ngx in options.ini (built-in Frame Gen still works),' -ForegroundColor Yellow
    Write-Host '        or keep Streamline and use G-SYNC / FreeSync or a frame_rate cap.' -ForegroundColor Yellow
}
if ($misplaced.Count -gt 0) {
    Write-Host "  NOTE: $settingsIni sets $($misplaced -join ', '), which it does not read." -ForegroundColor Yellow
    Write-Host "        Set it in $ini instead (e.g. hdr = auto / vsync = on)." -ForegroundColor Yellow
}
if ($nvHeapDefault) {
    Write-Host ''
    Write-Host '  WARNING: NVIDIA shader heap is still at the default 512 MiB!' -ForegroundColor Yellow
    Write-Host '  This commonly causes exit -2005270523 (0x887A0005 GPU Device Removed) after the loading screen.' -ForegroundColor Yellow
    Write-Host '  Run fix-nvidia-crash.cmd once (or change NVIDIA shader heap in F10) to raise it to 2048 MiB.' -ForegroundColor Yellow
}

# Windows "Remember this is a game" for larp.exe (kept per program path, so each install folder needs it):
# an entry in HKCU\System\GameConfigStore\Children as Game Bar writes one (Type 1, Flags 17, Parent the
# program's name sealed for this user). Lets Game Mode treat larp.exe as a game (and dual-CCD X3D core
# parking pick the V-Cache CCD). Fails quietly: nothing about the start depends on it.
if (-not $preloadRun) {
    try {
        $gbRoot = 'HKCU:\System\GameConfigStore\Children'
        if (Test-Path -LiteralPath $gbRoot) {
            $gbKnown = @(Get-ChildItem -LiteralPath $gbRoot -ErrorAction SilentlyContinue | Where-Object {
                (Get-ItemProperty -LiteralPath $_.PSPath -ErrorAction SilentlyContinue).MatchedExeFullPath -eq $exe
            })
            if ($gbKnown.Count -eq 0) {
                Add-Type -AssemblyName System.Security
                $gbKey = Join-Path $gbRoot ([guid]::NewGuid().ToString())
                New-Item -Path $gbKey -Force | Out-Null
                $gbParent = [Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::Unicode.GetBytes([IO.Path]::GetFileName($exe)), $null, 'CurrentUser')
                New-ItemProperty -LiteralPath $gbKey -Name Type -PropertyType DWord -Value 1 | Out-Null
                New-ItemProperty -LiteralPath $gbKey -Name Revision -PropertyType DWord -Value 1 | Out-Null
                New-ItemProperty -LiteralPath $gbKey -Name Flags -PropertyType DWord -Value 17 | Out-Null
                New-ItemProperty -LiteralPath $gbKey -Name Parent -PropertyType Binary -Value $gbParent | Out-Null
                New-ItemProperty -LiteralPath $gbKey -Name ExeParentDirectory -PropertyType String -Value (Split-Path -Parent $exe) | Out-Null
                New-ItemProperty -LiteralPath $gbKey -Name MatchedExeFullPath -PropertyType String -Value $exe | Out-Null
                Write-Host "  game mode:  $exe remembered as a game (Game Bar)"
            }
        }
    } catch { }
}

$p = Start-Process -FilePath $exe -ArgumentList $args_ -NoNewWindow -PassThru `
    -RedirectStandardOutput $log -RedirectStandardError "$log.err"
$null = $p.Handle
$p.WaitForExit()
if (Test-Path -LiteralPath "$log.err") {
    # larp.exe's output goes to the log; repeat its start-up advice here.
    Get-Content -LiteralPath "$log.err" -Encoding UTF8 |
        Where-Object { $_ -match '^\[(preflight|advisor)\]' } |
        ForEach-Object { Write-Host $_ -ForegroundColor Yellow }
    Get-Content -LiteralPath "$log.err" | Add-Content -LiteralPath $log
    Remove-Item -LiteralPath "$log.err" -Force
}
Write-Host "exit $($p.ExitCode)"
if ($preloadRun) {
    switch ($p.ExitCode) {
        0 { Write-Host 'Prepare Shaders: done, every pipeline blob is on disk.' -ForegroundColor Green }
        2 { Write-Host "Prepare Shaders: FAILED — either a compiler fault (amdxc64.dll) was caught or blobs/catalog could not be written (disk space / permissions of $($env:LARP_CACHE_DIR)). See $log for pipeline=/shaders= hashes." -ForegroundColor Red }
        3 { Write-Host "Prepare Shaders: incomplete, the blob writer did not finish in time (raise LARP_PRELOAD_FLUSH_S). See $log" -ForegroundColor Yellow }
        default { Write-Host "Prepare Shaders: did not finish (exit $($p.ExitCode)). See $log" -ForegroundColor Yellow }
    }
}
if ($p.ExitCode -eq -2005270523 -or $p.ExitCode -eq -2005270522) {
    Write-Host ''
    Write-Host '====================================================================' -ForegroundColor Red
    Write-Host " GPU Device Removed / Hung (exit $($p.ExitCode) / 0x887A0005)" -ForegroundColor Red
    Write-Host '====================================================================' -ForegroundColor Red
    if ($nvHeapDefault) {
        Write-Host ' Your NVIDIA driver shader heap is still at 512 MiB.' -ForegroundColor Yellow
        Write-Host ' Fix: run fix-nvidia-crash.cmd (sets larp.exe nv-profile --mb 2048, or 1024 on 8 GB cards).' -ForegroundColor Yellow
    } else {
        Write-Host ' NVIDIA: run fix-nvidia-crash.cmd (larp.exe nv-profile --mb 2048, or 1024 on 8 GB cards).' -ForegroundColor Yellow
    }
    Write-Host ' 8-12 GB VRAM / AMD: try play-series-s.cmd and set stream_budget = 2500 in options.ini.' -ForegroundColor Yellow
    Write-Host " Log saved to: $log" -ForegroundColor Cyan
}
exit $p.ExitCode
