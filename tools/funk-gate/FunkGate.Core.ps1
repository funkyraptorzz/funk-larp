# Funk Gate evaluation library: shader freshness, benchmark result parsing, thresholds, reports.
# Dot-sourced by scripts\funk-gate.ps1. Windows PowerShell 5.1; keep this file ASCII.
# Nothing here builds or launches anything.

$script:Inv = [Globalization.CultureInfo]::InvariantCulture

function New-GateState {
    [pscustomobject]@{
        Failures = New-Object Collections.Generic.List[object]
        Warnings = New-Object Collections.Generic.List[object]
    }
}

function Add-GateFailure($State, [string]$Code, [string]$Scene, [string]$Message) {
    $State.Failures.Add([ordered]@{ code = $Code; scene = $Scene; message = $Message })
}

function Add-GateWarning($State, [string]$Code, [string]$Scene, [string]$Message) {
    $State.Warnings.Add([ordered]@{ code = $Code; scene = $Scene; message = $Message })
}

function ConvertTo-GateNumber($Value) {
    $x = 0.0
    if ($null -ne $Value -and [double]::TryParse([string]$Value, [Globalization.NumberStyles]::Float, $script:Inv, [ref]$x)) { return $x }
    return $null
}

function Get-GateMedian([double[]]$Values) {
    if (-not $Values -or $Values.Count -eq 0) { return $null }
    $s = [double[]]($Values.Clone()); [Array]::Sort($s)
    $m = [int][math]::Floor($s.Count / 2)
    if ($s.Count % 2) { return $s[$m] }
    return ($s[$m - 1] + $s[$m]) / 2
}

function Format-GateNumber($Value, [int]$Digits = 2) {
    if ($null -eq $Value) { return '-' }
    return [math]::Round([double]$Value, $Digits).ToString($script:Inv)
}

# ---------------------------------------------------------------- shader freshness

# Relative path -> SHA-256 of every compiled replacement under $Dir (variant folders included).
function Get-GateShaderHashes([string]$Dir) {
    $map = @{}
    $root = (Resolve-Path -LiteralPath $Dir).ProviderPath.TrimEnd('\')
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        foreach ($f in Get-ChildItem -LiteralPath $root -Recurse -File -Force) {
            if (@('.dxil', '.views', '.interface') -notcontains $f.Extension.ToLowerInvariant()) { continue }
            $rel = $f.FullName.Substring($root.Length + 1).ToLowerInvariant()
            $stream = [IO.File]::OpenRead($f.FullName)
            try { $map[$rel] = [BitConverter]::ToString($sha.ComputeHash($stream)) -replace '-', '' }
            finally { $stream.Dispose() }
        }
    } finally { $sha.Dispose() }
    return $map
}

# Every built replacement must be staged byte for byte, and nothing else may be staged: the game
# would load a left-over .dxil as readily as a current one.
function Test-GateShaderFreshness($State, [string]$BuiltDir, [string]$StagedDir) {
    $r = [ordered]@{ status = 'FAIL'; builtDir = $BuiltDir; stagedDir = $StagedDir; builtDxil = 0; verified = 0; missing = @(); stale = @(); orphan = @() }
    if (-not (Test-Path -LiteralPath $BuiltDir -PathType Container)) {
        Add-GateFailure $State 'shader_no_outputs' '' "Built shader folder does not exist: $BuiltDir"
        return $r
    }
    $built = Get-GateShaderHashes $BuiltDir
    $r.builtDxil = @($built.Keys | Where-Object { $_.EndsWith('.dxil') }).Count
    if ($r.builtDxil -eq 0) {
        Add-GateFailure $State 'shader_no_outputs' '' "No *.dxil in the built shader folder: $BuiltDir"
        return $r
    }
    if (-not (Test-Path -LiteralPath $StagedDir -PathType Container)) {
        Add-GateFailure $State 'shader_missing' '' "Staged shader folder does not exist: $StagedDir"
        return $r
    }
    $staged = Get-GateShaderHashes $StagedDir
    $missing = New-Object Collections.Generic.List[string]
    $stale = New-Object Collections.Generic.List[string]
    $orphan = New-Object Collections.Generic.List[string]
    foreach ($k in ($built.Keys | Sort-Object)) {
        if (-not $staged.ContainsKey($k)) { $missing.Add($k) }
        elseif ($staged[$k] -ne $built[$k]) { $stale.Add($k) }
        else { $r.verified++ }
    }
    foreach ($k in ($staged.Keys | Sort-Object)) { if (-not $built.ContainsKey($k)) { $orphan.Add($k) } }
    $r.missing = $missing.ToArray(); $r.stale = $stale.ToArray(); $r.orphan = $orphan.ToArray()
    foreach ($set in @(
            @('shader_missing', $missing, 'compiled but not staged'),
            @('shader_stale', $stale, 'staged copy differs from the compiled one (SHA-256)'),
            @('shader_orphan', $orphan, 'staged but no longer built'))) {
        $list = $set[1]
        if ($list.Count) {
            $shown = (@($list | Select-Object -First 5) -join ', ')
            if ($list.Count -gt 5) { $shown += ", and $($list.Count - 5) more" }
            Add-GateFailure $State $set[0] '' "$($list.Count) shader file(s) $($set[2]): $shown"
        }
    }
    if (-not ($missing.Count + $stale.Count + $orphan.Count)) { $r.status = 'PASS' }
    return $r
}

# ---------------------------------------------------------------- result folders

function Get-GateGameLog([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return $null }
    return , @(Get-Content -LiteralPath $Path | ForEach-Object { $_ -replace "\x1b\[[0-9;]*m", '' })
}

# First line that shows the game died. The preflight/advisor lines only warn about a device loss.
function Find-GateCrashLine($Lines) {
    foreach ($l in $Lines) {
        if ($l -match '^\s*\[(advisor|preflight)\]') { continue }
        if ($l -match "panicked at|DXGI_ERROR_DEVICE_(REMOVED|HUNG|RESET)|\bERROR\b.*(device (was )?removed|0x887A000[567])|; device removed:|STATUS_ACCESS_VIOLATION") { return $l }
    }
    return $null
}

# Every way the layer says a replacement shader it should run was not used (shader_replace.rs).
# 'not used' is counted apart from refused=: the program does not translate and its .interface is
# missing, so the folder still reads refused=0. Only shader replacement lines: pagers log refused= too.
function Get-GateReplacementFaults($Lines) {
    $faults = New-Object Collections.Generic.List[string]
    foreach ($l in $Lines) {
        $hit = $l -match 'shader replacement( interface)? refused:|shader replacement not used:'
        if (-not $hit -and $l -match 'shader replacements: folder read|shader replacements since the start') {
            $hit = $l -match '\b(refused|untranslated)=0*[1-9]'
        }
        if ($hit) { $faults.Add($l.Trim()) }
    }
    return , $faults.ToArray()
}

# Reads one Run-Profile.ps1 results folder into a hashtable scene -> run record.
# 'problems' lists anything that makes a scene's data unusable; 'refusals' the replacement shaders not used.
function Read-GateResults([string]$Dir) {
    $out = @{ dir = $Dir; scenes = @{}; problems = New-Object Collections.Generic.List[object]; refusals = New-Object Collections.Generic.List[object] }
    $summary = Join-Path $Dir 'summary.csv'
    $report = Join-Path $Dir 'report.md'
    if (-not (Test-Path -LiteralPath $summary)) {
        $out.problems.Add(@{ code = 'missing_data'; scene = ''; message = "No summary.csv in $Dir" })
        return $out
    }
    if (-not (Test-Path -LiteralPath $report)) {
        $out.problems.Add(@{ code = 'missing_data'; scene = ''; message = "No report.md in $Dir (the run did not finish)" })
    }

    # run.log: "HH:mm:ss <scene>-clean : in the world after 44 s" is the launch-to-world time.
    $toWorld = @{}; $never = @{}; $exited = @{}
    $runLog = Join-Path $Dir 'run.log'
    if (Test-Path -LiteralPath $runLog) {
        foreach ($l in Get-Content -LiteralPath $runLog) {
            if ($l -match ' (\S+)-clean : in the world after ([\d.,\s]+?) s\s*$') {
                $toWorld[$Matches[1]] = ConvertTo-GateNumber ($Matches[2] -replace '[,\s]', '')
            } elseif ($l -match ' (\S+)-clean : never reached the world') { $never[$Matches[1]] = $true }
            elseif ($l -match ' (\S+)-clean : game exited \(code (.*)\)') { $exited[$Matches[1]] = $Matches[2] }
        }
    }

    foreach ($row in @(Import-Csv -LiteralPath $summary)) {
        $scene = $row.scene
        if (-not $scene) { continue }
        $rec = @{ scene = $scene; metrics = @{}; toWorld = $null; crashed = $false }

        # world_seconds (time spent inside the world) is deliberately not read: only launch-to-world.
        $times = @()
        if ($toWorld.ContainsKey($scene)) { $times += $toWorld[$scene] }
        $csvT = ConvertTo-GateNumber $row.to_world_s
        if ($null -ne $csvT -and $csvT -ge 0) { $times += $csvT }
        if ($times.Count) { $rec.toWorld = ($times | Measure-Object -Maximum).Maximum }

        if ($row.crashed -eq 'True' -or $exited.ContainsKey($scene)) {
            $rec.crashed = $true
            $how = ''; if ($exited.ContainsKey($scene)) { $how = " (exit code $($exited[$scene]))" }
            $out.problems.Add(@{ code = 'crash'; scene = $scene; message = "Game exited during the run$how" })
        }
        if ($never.ContainsKey($scene) -or $null -eq $rec.toWorld) {
            $out.problems.Add(@{ code = 'missing_data'; scene = $scene; message = 'Never reached the world: no launch-to-world time' })
        }

        $log = Get-GateGameLog (Join-Path $Dir "$scene-clean.game.log")
        $vramLog = $null
        if ($null -eq $log) {
            $out.problems.Add(@{ code = 'missing_data'; scene = $scene; message = "No $scene-clean.game.log" })
        } else {
            $hit = Find-GateCrashLine $log
            if ($hit) {
                $rec.crashed = $true
                if ($hit.Length -gt 240) { $hit = $hit.Substring(0, 240) + '...' }
                $out.problems.Add(@{ code = 'crash'; scene = $scene; message = "Game log: $hit" })
            }
            $faults = Get-GateReplacementFaults $log
            if ($faults.Count) {
                $first = $faults[0]; if ($first.Length -gt 240) { $first = $first.Substring(0, 240) + '...' }
                $out.refusals.Add(@{ scene = $scene; message = "$($faults.Count) log line(s) report replacement shaders not used, first: $first" })
            }
            foreach ($l in $log) {
                if ($l -match 'vram ([\d.]+)/[\d.]+ GB') {
                    $v = (ConvertTo-GateNumber $Matches[1]) * 1024
                    if ($null -eq $vramLog -or $v -gt $vramLog) { $vramLog = $v }
                }
            }
        }

        # Each metric keeps its source; only equal sources are compared.
        foreach ($pick in @(
                @('avg_fps', @('avg_fps', 'larp_fps')),
                @('low1_fps', @('low1_fps', 'larp_low1_fps')),
                @('p99_ms', @('p99_ms', 'larp_present_p99_avg_ms', 'larp_present_p99_worst_ms')))) {
            $found = @{}
            foreach ($col in $pick[1]) {
                $v = ConvertTo-GateNumber $row.$col
                if ($null -ne $v -and $v -gt 0) { $found[$col] = $v }
            }
            $rec.metrics[$pick[0]] = @{ order = $pick[1]; values = $found }
        }
        $vram = @{}
        $gpuCsv = Join-Path $Dir "$scene-clean.gpu.csv"
        if (Test-Path -LiteralPath $gpuCsv) {
            $peak = @(Import-Csv -LiteralPath $gpuCsv | ForEach-Object { ConvertTo-GateNumber $_.vram_mb } | Where-Object { $null -ne $_ })
            if ($peak.Count) { $vram['nvidia-smi peak'] = ($peak | Measure-Object -Maximum).Maximum }
        }
        if ($null -ne $vramLog) { $vram['game log peak'] = $vramLog }
        $rec.metrics['vram_peak_mib'] = @{ order = @('nvidia-smi peak', 'game log peak'); values = $vram }
        $out.scenes[$scene] = $rec
    }
    return $out
}

# ---------------------------------------------------------------- comparison

# The first source every run of both sides has, else $null.
function Select-GateSource($Records, [string]$Metric) {
    foreach ($src in $Records[0].metrics[$Metric].order) {
        $all = $true
        foreach ($r in $Records) { if (-not $r.metrics[$Metric].values.ContainsKey($src)) { $all = $false; break } }
        if ($all) { return $src }
    }
    return $null
}

# Positive = worse.
function Get-GateRegression([string]$Metric, [double]$Base, [double]$Cand) {
    if ($Metric -eq 'vram_peak_mib') { return $Cand - $Base }
    if ($Metric -eq 'p99_ms') { return ($Cand - $Base) / $Base * 100 }
    return ($Base - $Cand) / $Base * 100
}

# $Runs: one Read-GateResults per pair, same order on both sides. $Cold: at most one per side
# (first launch with an empty cache; only its startup time and health count).
function Compare-GateResults($State, [object[]]$BaseRuns, [object[]]$CandRuns, $BaseCold, $CandCold, [string[]]$Scenes, $Thresholds) {
    $all = @()
    foreach ($side in @(@('baseline', $BaseRuns, $BaseCold), @('candidate', $CandRuns, $CandCold))) {
        $i = 0
        foreach ($res in @($side[1])) { $i++; $all += , @($side[0], "run $i", $res) }
        if ($side[2]) { $all += , @($side[0], 'cold start', $side[2]) }
    }
    foreach ($entry in $all) {
        foreach ($p in $entry[2].problems) { Add-GateFailure $State $p.code $p.scene "$($entry[0]) $($entry[1]): $($p.message)" }
        # A baseline released with the fault must not block the candidate that fixes it.
        foreach ($p in $entry[2].refusals) {
            $text = "$($entry[0]) $($entry[1]): $($p.message)"
            if ($entry[0] -eq 'candidate') { Add-GateFailure $State 'replacement_refused' $p.scene $text }
            else { Add-GateWarning $State 'replacement_refused' $p.scene $text }
        }
    }

    if (@($BaseRuns).Count -ne @($CandRuns).Count -or @($BaseRuns).Count -eq 0) {
        Add-GateFailure $State 'missing_data' '' "Unpaired runs: $(@($BaseRuns).Count) baseline, $(@($CandRuns).Count) candidate"
        return @()
    }
    if (-not $Scenes -or $Scenes.Count -eq 0) {
        $seen = @{}
        foreach ($res in @($BaseRuns) + @($CandRuns)) { foreach ($k in $res.scenes.Keys) { $seen[$k] = $true } }
        $Scenes = @($seen.Keys | Sort-Object)
    }
    if (-not $Scenes.Count) { Add-GateFailure $State 'missing_data' '' 'No scene data at all'; return @() }

    # Hard startup limit: every single candidate launch, cold or warm.
    $candAll = @($CandRuns); if ($CandCold) { $candAll += $CandCold }
    foreach ($res in $candAll) {
        foreach ($rec in $res.scenes.Values) {
            if ($null -ne $rec.toWorld -and $rec.toWorld -gt $Thresholds.startupHardLimitSec) {
                Add-GateFailure $State 'startup_hard_limit' $rec.scene "Launch-to-world took $(Format-GateNumber $rec.toWorld 0) s, hard limit $($Thresholds.startupHardLimitSec) s"
            }
        }
    }

    $sceneReports = New-Object Collections.Generic.List[object]
    foreach ($scene in $Scenes) {
        $metrics = [ordered]@{}
        $b = @(); $c = @(); $complete = $true
        for ($i = 0; $i -lt @($BaseRuns).Count; $i++) {
            foreach ($side in @(@('baseline', @($BaseRuns)[$i]), @('candidate', @($CandRuns)[$i]))) {
                if (-not $side[1].scenes.ContainsKey($scene)) {
                    Add-GateFailure $State 'missing_data' $scene "$($side[0]) run $($i + 1): scene has no data"
                    $complete = $false
                }
            }
            if ($complete) { $b += $BaseRuns[$i].scenes[$scene]; $c += $CandRuns[$i].scenes[$scene] }
        }
        if ($complete) {
            # Warm startup: median of the measured launches.
            $metrics['startup_warm_s'] = Compare-GateStartup $State $scene 'warm' $b $c $Thresholds
            foreach ($m in @(
                    @('avg_fps', $Thresholds.avgFpsPct, '%', 'Avg FPS'),
                    @('low1_fps', $Thresholds.low1FpsPct, '%', '1% low FPS'),
                    @('p99_ms', $Thresholds.p99Pct, '%', 'p99 frametime'),
                    @('vram_peak_mib', $Thresholds.vramMiB, ' MiB', 'Peak VRAM'))) {
                $name = $m[0]; $limit = [double]$m[1]
                $src = Select-GateSource (@($b) + @($c)) $name
                if (-not $src) {
                    Add-GateFailure $State 'missing_data' $scene "$($m[3]): no source that every run has"
                    $metrics[$name] = [ordered]@{ status = 'MISSING' }
                    continue
                }
                $bv = [double[]]@($b | ForEach-Object { $_.metrics[$name].values[$src] })
                $cv = [double[]]@($c | ForEach-Object { $_.metrics[$name].values[$src] })
                $reg = [double[]]@(for ($i = 0; $i -lt $bv.Count; $i++) { Get-GateRegression $name $bv[$i] $cv[$i] })
                $median = Get-GateMedian $reg
                $over = @($reg | Where-Object { $_ -gt $limit }).Count
                $status = 'PASS'
                $code = @{ avg_fps = 'avg_fps'; low1_fps = 'low1_fps'; p99_ms = 'p99_frametime'; vram_peak_mib = 'vram_peak' }[$name]
                $text = "$($m[3]) worse by $(Format-GateNumber $median)$($m[2]) (limit $(Format-GateNumber $limit)$($m[2]); $(Format-GateNumber (Get-GateMedian $bv)) -> $(Format-GateNumber (Get-GateMedian $cv)), $over of $($reg.Count) pairs over, source $src)"
                # Repeatable: the median is over the limit and so are most pairs.
                if ($median -gt $limit -and $over * 2 -gt $reg.Count) { $status = 'FAIL'; Add-GateFailure $State $code $scene $text }
                elseif ($over -gt 0) { $status = 'WARN'; Add-GateWarning $State $code $scene "Not repeatable: $text" }
                $metrics[$name] = [ordered]@{
                    status = $status; source = $src
                    baseline = [math]::Round((Get-GateMedian $bv), 3); candidate = [math]::Round((Get-GateMedian $cv), 3)
                    regression = [math]::Round($median, 3); limit = $limit; unit = $m[2].Trim(); pairs = $reg.Count; pairsOver = $over
                }
            }
        }
        # Cold startup, where a cold launch of this scene was made.
        $inB = $BaseCold -and $BaseCold.scenes.ContainsKey($scene)
        $inC = $CandCold -and $CandCold.scenes.ContainsKey($scene)
        if ($inB -or $inC) {
            if ($inB -and $inC) { $metrics['startup_cold_s'] = Compare-GateStartup $State $scene 'cold' @($BaseCold.scenes[$scene]) @($CandCold.scenes[$scene]) $Thresholds }
            else { Add-GateFailure $State 'missing_data' $scene 'Cold start data on one side only' }
        }
        $sceneReports.Add([ordered]@{ scene = $scene; metrics = $metrics })
    }
    return $sceneReports.ToArray()
}

function Compare-GateStartup($State, [string]$Scene, [string]$Kind, $Base, $Cand, $Thresholds) {
    $bv = [double[]]@($Base | Where-Object { $null -ne $_.toWorld } | ForEach-Object { $_.toWorld })
    $cv = [double[]]@($Cand | Where-Object { $null -ne $_.toWorld } | ForEach-Object { $_.toWorld })
    # The reason is already recorded by Read-GateResults.
    if (-not $bv.Count -or -not $cv.Count) { return [ordered]@{ status = 'MISSING' } }
    $bm = Get-GateMedian $bv; $cm = Get-GateMedian $cv
    $reg = 0.0; if ($bm -gt 0) { $reg = ($cm - $bm) / $bm * 100 }
    $status = 'PASS'
    if ($reg -gt $Thresholds.startupPct) {
        $status = 'FAIL'
        Add-GateFailure $State 'startup_regression' $Scene "Launch-to-world ($Kind cache) slower by $(Format-GateNumber $reg 1)% ($(Format-GateNumber $bm 0) s -> $(Format-GateNumber $cm 0) s, limit $($Thresholds.startupPct)%)"
    }
    return [ordered]@{ status = $status; source = 'run.log'; baseline = $bm; candidate = $cm; regression = [math]::Round($reg, 3); limit = $Thresholds.startupPct; unit = '%' }
}

# ---------------------------------------------------------------- reports

function Write-GateReport($Report, [string]$OutDir) {
    New-Item -ItemType Directory -Force $OutDir | Out-Null
    $utf8 = New-Object Text.UTF8Encoding($false)
    [IO.File]::WriteAllText((Join-Path $OutDir 'gate-report.json'), (ConvertTo-Json -InputObject $Report -Depth 8), $utf8)

    $md = New-Object Collections.Generic.List[string]
    $md.Add("# Funk Gate: $($Report.verdict)"); $md.Add('')
    $md.Add("Mode $($Report.mode), $($Report.generatedUtc)")
    $md.Add("Baseline: ``$($Report.baseline.ref)`` $($Report.baseline.sha)")
    $md.Add("Candidate: ``$($Report.candidate.ref)`` $($Report.candidate.sha)")
    foreach ($set in @(@('Failures', $Report.failures), @('Warnings', $Report.warnings))) {
        if (@($set[1]).Count) {
            $md.Add(''); $md.Add("## $($set[0])"); $md.Add('')
            foreach ($f in $set[1]) {
                $where = ''; if ($f.scene) { $where = " [$($f.scene)]" }
                $md.Add("- **$($f.code)**$where $($f.message)")
            }
        }
    }
    if (@($Report.preflight).Count) {
        $md.Add(''); $md.Add('## Pre-flight'); $md.Add(''); $md.Add('| check | status | detail |'); $md.Add('|---|---|---|')
        foreach ($p in $Report.preflight) { $md.Add("| $($p.name) | $($p.status) | $($p.detail) |") }
    }
    $sc = $Report.shaderCheck
    $md.Add(''); $md.Add('## Shader deployment'); $md.Add('')
    if ($sc.status -eq 'SKIPPED') { $md.Add('Not checked.') }
    else { $md.Add("$($sc.status): $($sc.verified) files verified, $(@($sc.missing).Count) missing, $(@($sc.stale).Count) stale, $(@($sc.orphan).Count) orphaned (staged: ``$($sc.stagedDir)``)") }
    if (@($Report.scenes).Count) {
        $md.Add(''); $md.Add('## Benchmarks'); $md.Add('')
        $md.Add('Regression is positive when the candidate is worse.'); $md.Add('')
        $md.Add('| scene | metric | baseline | candidate | regression | limit | status |'); $md.Add('|---|---|---|---|---|---|---|')
        foreach ($s in $Report.scenes) {
            foreach ($k in $s.metrics.Keys) {
                $m = $s.metrics[$k]
                $md.Add("| $($s.scene) | $k | $(Format-GateNumber $m.baseline) | $(Format-GateNumber $m.candidate) | $(Format-GateNumber $m.regression) $($m.unit) | $(Format-GateNumber $m.limit) $($m.unit) | $($m.status) |")
            }
        }
    }
    [IO.File]::WriteAllText((Join-Path $OutDir 'gate-report.md'), (($md -join "`r`n") + "`r`n"), $utf8)
}
