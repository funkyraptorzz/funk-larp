# Regenerates tools\funk-gate\fixtures (synthetic data in Run-Profile.ps1's output format).
# base\ is a healthy baseline/candidate pair; each cases\<name>\overlay\ replaces only what that case breaks.
# The .dxil files are short text placeholders, not shaders.
$ErrorActionPreference = 'Stop'
$Fix = Join-Path $PSScriptRoot 'fixtures'
$inv = [Globalization.CultureInfo]::InvariantCulture
if (Test-Path -LiteralPath $Fix) { Remove-Item -LiteralPath $Fix -Recurse -Force }
$utf8 = New-Object Text.UTF8Encoding($false)

function Save([string]$Path, [string[]]$Lines) {
    New-Item -ItemType Directory -Force (Split-Path $Path) | Out-Null
    [IO.File]::WriteAllText($Path, (($Lines -join "`n") + "`n"), $utf8)
}
function N($v) { ([double]$v).ToString($inv) }

# The layer's line when it has read shader-replace.
function Replace-Line([int]$Refused) {
    "2026-01-01T12:00:02.000000Z  INFO larp_gpu::shader_replace: shader replacements: folder read folder=shader-replace usable=2 with_structure_views=1 with_interface=1 refused=$Refused"
}

# scene -> fps, 1% low, p99 ms, launch-to-world s, peak VRAM MiB
function Scenes-Base { [ordered]@{ 'ss-openworld' = @{ fps = 50.0; low = 45.5; p99 = 22.0; world = 44; vram = 7600; crashed = 'False'; log = '' }
        'sx-openworld' = @{ fps = 36.0; low = 33.3; p99 = 30.0; world = 45; vram = 10400; crashed = 'False'; log = '' } } }

function Write-Run([string]$Dir, $Scenes) {
    $csv = @('"scene","to_world_s","crashed","larp_fps","larp_present_p99_worst_ms","larp_low1_fps","larp_present_p99_avg_ms","vram_mb"')
    $run = @('12:00:00 profile bench: build synthetic fixture, admin=False, PresentMon=off')
    $md = @('# Profile: synthetic fixture', '', '| scene | avg fps |', '|---|---|')
    foreach ($s in $Scenes.Keys) {
        $v = $Scenes[$s]
        $csv += '"{0}","{1}","{2}","{3}","{4}","{5}","{6}","{7}"' -f $s, $v.world, $v.crashed, (N $v.fps), (N ($v.p99 + 4)), (N $v.low), (N $v.p99), ($v.vram - 100)
        $run += "12:00:01 $s-clean : started pid 1000 (synthetic)"
        $run += "12:00:45 $s-clean : in the world after $($v.world) s"
        $run += "12:01:05 $s-clean : measuring 45 s"
        $md += "| $s | $(N $v.fps) (translator) |"
        $log = @('[advisor] NVIDIA shader heap is at default 512 MiB (can cause 0x887A0005 Device Lost crashes).',
            (Replace-Line 0),
            '2026-01-01T12:00:40.000000Z DEBUG larp_gpu::cardmem: card memory: pool pressure refused=7 (not a shader)',
            "2026-01-01T12:00:45.000000Z  INFO larp_gpu::host: $(N $v.fps) fps, 20.0 ms/frame; the card about 90% busy; vram $(N ([math]::Round($v.vram / 1024, 1)))/15.9 GB (shared 0.6 GB)")
        if ($v.log) { $log += $v.log }
        Save (Join-Path $Dir "$s-clean.game.log") $log
        Save (Join-Path $Dir "$s-clean.gpu.csv") @('t,util_pct,mem_util_pct,clock_mhz,mem_clock_mhz,power_w,temp_c,vram_mb',
            "0,99,10,2900,14000,200,60,$($v.vram - 200)", "2,99,10,2900,14000,200,60,$($v.vram)", "4,99,10,2900,14000,200,60,$($v.vram - 100)")
    }
    Save (Join-Path $Dir 'summary.csv') $csv
    Save (Join-Path $Dir 'run.log') $run
    Save (Join-Path $Dir 'report.md') $md
}

# The candidate's usual run: a hair off the baseline, inside every limit.
function Scenes-Candidate {
    $s = Scenes-Base
    foreach ($k in @($s.Keys)) { $s[$k].fps = [math]::Round($s[$k].fps * 0.998, 3); $s[$k].vram += 40; $s[$k].world += 1 }
    return $s
}
function Write-Cold([string]$Dir, $All) {
    $one = [ordered]@{ 'ss-openworld' = $All['ss-openworld'] }
    Write-Run $Dir $one
}

$base = Join-Path $Fix 'base'
foreach ($i in 1, 2) {
    Write-Run (Join-Path $base "baseline\run$i") (Scenes-Base)
    Write-Run (Join-Path $base "candidate\run$i") (Scenes-Candidate)
}
Write-Cold (Join-Path $base 'baseline\cold') (Scenes-Base)
Write-Cold (Join-Path $base 'candidate\cold') (Scenes-Candidate)
$shaders = @{ '0000000000000001.compute.dxil' = 'synthetic dxil A'; '0000000000000002.pixel.dxil' = 'synthetic dxil B'
    '0000000000000001.compute.views' = 'synthetic views'; '0000000000000001.compute.interface' = 'synthetic interface'; 'heap-2097152\0000000000000001.compute.dxil' = 'synthetic dxil A heap' }
foreach ($k in $shaders.Keys) { foreach ($d in 'built', 'staged') { Save (Join-Path $base "shaders\$d\$k") @($shaders[$k]) } }

function New-Case([string]$Name, [string]$Expect, [string[]]$Codes = @(), [string[]]$Warnings = @(), [string[]]$Delete = @()) {
    $dir = Join-Path $Fix "cases\$Name"
    $def = [ordered]@{ expect = $Expect; codes = @($Codes); warnings = @($Warnings); delete = @($Delete) }
    Save (Join-Path $dir 'case.json') @((ConvertTo-Json -InputObject $def -Compress))
    return (Join-Path $dir 'overlay')
}
# Candidate measured runs with one change applied to the chosen scene(s).
function Break-Runs([string]$Overlay, [int[]]$Runs, [string]$Scene, [scriptblock]$Change) {
    foreach ($i in $Runs) {
        $s = Scenes-Candidate
        & $Change $s[$Scene]
        Write-Run (Join-Path $Overlay "candidate\run$i") $s
    }
}

New-Case 'good' 'PASS' | Out-Null
$o = New-Case 'good-one-noisy-pair' 'PASS' -Warnings 'avg_fps'
Break-Runs $o @(1) 'sx-openworld' { param($v) $v.fps = 34.9 }
$o = New-Case 'stale-dxil' 'FAIL' 'shader_stale'
Save (Join-Path $o 'shaders\staged\0000000000000002.pixel.dxil') @('synthetic dxil B from an older build')
New-Case 'missing-dxil' 'FAIL' 'shader_missing' -Delete 'shaders\staged\heap-2097152\0000000000000001.compute.dxil' | Out-Null
$o = New-Case 'orphan-dxil' 'FAIL' 'shader_orphan'
Save (Join-Path $o 'shaders\staged\00000000000000ff.compute.dxil') @('synthetic retired shader')
New-Case 'missing-interface' 'FAIL' 'shader_missing' -Delete 'shaders\staged\0000000000000001.compute.interface' | Out-Null
$o = New-Case 'replacement-refused-count' 'FAIL' 'replacement_refused'
Break-Runs $o @(1) 'ss-openworld' { param($v) $v.log = Replace-Line 1 }
# A missing .interface: the folder reads refused=0 and only this line tells.
$notUsed = '2026-01-01T12:00:30.000000Z  WARN larp_gpu::shader_replace: shader replacement not used: the program does not translate, and its binding interface comes from the translation hash="0000000000000001" stage="compute"'
$o = New-Case 'replacement-not-used' 'FAIL' 'replacement_refused'
Break-Runs $o @(2) 'sx-openworld' { param($v) $v.log = $notUsed }
$o = New-Case 'good-baseline-refused' 'PASS' -Warnings 'replacement_refused'
$s = Scenes-Base; $s['ss-openworld'].log = $notUsed; Write-Run (Join-Path $o 'baseline\run1') $s
$o = New-Case 'fps-drop-2.5pct' 'FAIL' 'avg_fps'
Break-Runs $o @(1, 2) 'sx-openworld' { param($v) $v.fps = 35.1 }
$o = New-Case 'low1-drop-4pct' 'FAIL' 'low1_fps'
Break-Runs $o @(1, 2) 'ss-openworld' { param($v) $v.low = 43.6 }
$o = New-Case 'p99-up-5pct' 'FAIL' 'p99_frametime'
Break-Runs $o @(1, 2) 'ss-openworld' { param($v) $v.p99 = 23.1 }
$o = New-Case 'vram-spike-350mib' 'FAIL' 'vram_peak'
Break-Runs $o @(1, 2) 'sx-openworld' { param($v) $v.vram = 10750 }
$o = New-Case 'startup-40pct-slower' 'FAIL' 'startup_regression'
$s = Scenes-Candidate; $s['ss-openworld'].world = 62; Write-Cold (Join-Path $o 'candidate\cold') $s
# Both sides near an hour: inside the 20% limit, stopped by the hard limit.
$o = New-Case 'startup-one-hour' 'FAIL' 'startup_hard_limit'
$s = Scenes-Base; $s['ss-openworld'].world = 3500; Write-Cold (Join-Path $o 'baseline\cold') $s
$s = Scenes-Candidate; $s['ss-openworld'].world = 3600; Write-Cold (Join-Path $o 'candidate\cold') $s
$o = New-Case 'crashed-scene' 'FAIL' 'crash'
Break-Runs $o @(2) 'sx-openworld' { param($v) $v.crashed = 'True' }
$o = New-Case 'device-removed-in-log' 'FAIL' 'crash'
Break-Runs $o @(1) 'ss-openworld' { param($v) $v.log = '2026-01-01T12:01:30.000000Z ERROR larp_gpu::host: host GPU device removed after a submission of 3 lists; device removed: 0x887A0006' }
$o = New-Case 'missing-scene' 'FAIL' 'missing_data'
$s = Scenes-Candidate; $s.Remove('sx-openworld'); Write-Run (Join-Path $o 'candidate\run2') $s

Write-Host "fixtures written to $Fix"
