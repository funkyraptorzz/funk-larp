#requires -Version 5.1
<#
.SYNOPSIS
Rank Nsight GPU Trace tables and LARP card timings, optionally against a second build.
.EXAMPLE
.\funk-trace.ps1 -Capture .\before -Log .\before.log -CompareCapture .\after -CompareLog .\after.log
#>
[CmdletBinding()]
param(
    [Parameter(Position=0)][string]$Capture,
    [string]$Log,
    [string]$Map,
    [string]$CompareCapture,
    [string]$CompareLog,
    [string]$CompareMap,
    [ValidateRange(1,100000)][int]$Top = 10,
    [switch]$Json
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$hex = '[0-9a-f]{16}'
$stagePattern = 'compute|pixel|mesh|vertex'

function Read-Table($Dir, $Name, $Fields) {
    $path = Join-Path $Dir "$Name.csv"
    if (!(Test-Path -LiteralPath $path -PathType Leaf)) { return }
    $checked = $false
    Import-Csv -LiteralPath $path -Encoding UTF8 | ForEach-Object {
        if (!$checked) {
            foreach ($field in $Fields.Split(' ')) {
                if ($_.PSObject.Properties.Name -notcontains $field) { throw "$path missing column $field" }
            }
            $checked = $true
        }
        $_
    }
}

# A timing row is one observation. Card timings are already per frame.
# Multiple ranges led by the same module in one frame must be summed first.
function Add-Cost($Table, $Key, $Ms, $Frames) {
    if (!$Table.ContainsKey($Key)) {
        $Table[$Key] = [pscustomobject]@{ Key=$Key; TotalMs=0.0; Frames=0 }
    }
    $Table[$Key].TotalMs += $Ms * $Frames
    $Table[$Key].Frames += $Frames
}

function Get-Ranking($Table) {
    $Table.Values | ForEach-Object {
        [pscustomobject]@{ Key=$_.Key; Ms=[math]::Round($_.TotalMs / $_.Frames, 6); Frames=$_.Frames }
    } | Sort-Object @{Expression='Ms'; Descending=$true}, Key
}

function Read-RunLog($Path, $State) {
    $reader = [IO.File]::OpenText((Get-Item -LiteralPath $Path).FullName)
    try {
        while ($null -ne ($line = $reader.ReadLine())) {
            $line = $line -replace '\x1b\[[0-9;]*m',''
            if ($line -match 'shader (replaced|replacement (refused|skipped|not used))\b') {
                $status = $Matches[1] -replace '^replacement ',''
                if ($line -notmatch "\bhash=""?($hex)\b") { continue }
                $hash = $Matches[1].ToLowerInvariant()
                if ($line -match "\bstage=""?($stagePattern)\b") { $stage = $Matches[1] }
                elseif ($hash -eq '191ecaed66eea3b1' -and $status -eq 'skipped') { $stage = 'compute' }
                else { continue }
                $blake = $vkd = $null
                if ($line -match "\bblake3=""?($hex)\b") { $blake = $Matches[1] }
                if ($line -match "\bvkd3d_hash=""?($hex)\b") { $vkd = $Matches[1] }
                $key = "$stage $hash"
                $State.Fingerprints["$key $status $blake $vkd"] = [pscustomobject]@{
                    Key=$key; Status=$status; Blake3=$blake; Vkd3d=$vkd
                }
                continue
            }
            if ($line -notmatch "the card's time by what ran \(LARP_CARD_TIMES\), per frame over (\d+) frames") { continue }
            $frames = [int]$Matches[1]
            if ($frames -le 0 -or $line -notmatch '([\d.]+) marks not taken.*?longest stretch in ms\): (.*?); the draws of all pipelines .*?as ms a frame: (.*)$') {
                throw "Unrecognized card timing line in $Path"
            }
            $State.CardFrames += $frames
            if ([double]$Matches[1] -gt 0) { $State.FullWindows++ }
            $passes = $Matches[2]
            $draws = $Matches[3]
            foreach ($entry in $passes -split '; ') {
                if (!$entry -or $entry.StartsWith('between lists')) { continue }
                if ($entry -notmatch '^(.+) ([\d.]+) \([\d.]+, [\d.]+\)$') { throw "Invalid card pass '$entry'" }
                $name = $Matches[1]
                $ms = [double]$Matches[2]
                # Drop optional LARP_SHADER_NAMES labels for stable comparisons.
                $name = ($name -split ' \+ ' | ForEach-Object {
                    $_ -replace "^(draws: )?.*?\[(($stagePattern) $hex)\]",'$1$2'
                }) -join ' + '
                Add-Cost $State.Passes $name $ms $frames
            }
            foreach ($entry in $draws -split '; ') {
                if (!$entry) { continue }
                if ($entry -notmatch '^(.+) ([\d.]+)$') { throw "Invalid last stage '$entry'" }
                $name = $Matches[1] -replace "^.*\[(($stagePattern) $hex)\]$",'$1'
                Add-Cost $State.Draws $name ([double]$Matches[2]) $frames
            }
        }
    } finally { $reader.Dispose() }
}

function Get-ModuleId($Name) {
    if ($Name -match "\b0x($hex)\b") { return $Matches[1].ToLowerInvariant() }
    return $Name
}

function Get-LogEvidence($Key, $Index) {
    foreach ($match in [regex]::Matches($Key, "\b($stagePattern) ($hex)\b")) {
        foreach ($record in $Index[$match.Value]) { $record }
    }
}

function Add-Identity($Index, $Scope, $Program, $Status) {
    if (!$Program) { return }
    if ($Program -notmatch "^$hex$") { throw "Invalid program '$Program' for $Scope" }
    $value = "$($Program.ToLowerInvariant()) $Status"
    if ($Index.ContainsKey($Scope) -and $Index[$Scope] -ne $value) {
        throw "Conflicting byte matches for $Scope"
    }
    $Index[$Scope] = $value
}

function Read-Run($Dir, $Path, $MapPath) {
    $state = @{ Passes=@{}; Draws=@{}; Fingerprints=@{}; CardFrames=0; FullWindows=0 }
    if ($Path) { Read-RunLog $Path $state }
    $byProgram = @{}
    foreach ($record in $state.Fingerprints.Values) { $byProgram[$record.Key] += @($record) }
    $frames = $mix = $shaders = $passes = @()
    $events = @{}
    $ids = @{}
    if ($Dir) {
        $frames = @(Read-Table $Dir summary 'capture frame frame_ms gfx_action_union_ms AS_build_API_calls AS_containing_ms AS_only_ms hardware_event_overflow time_every_action')
        $mix = @(Read-Table $Dir mix 'capture frame api_set ranges union_ms')
        $shaders = @(Read-Table $Dir shaders 'capture frame shader stage pc_samples replacement_byte_match')
        $passes = @(Read-Table $Dir passes 'capture frame range api_set start_ms end_ms range_ms top_shader top_shader_stage top_shader_sample_pct replacement_byte_match')
        if (!$passes.Count) { throw "No passes in $Dir\passes.csv" }
        Read-Table $Dir events 'capture frame queue kind name action_index start_ns end_ns duration_ns' | ForEach-Object {
            if ($_.queue -eq 'graphics' -and $_.kind -eq 'actions') {
                $key = "$($_.capture) $($_.frame) $($_.name)"
                $events[$key] += @($_)
            }
        }
    } elseif ($MapPath) { throw 'A byte map requires a capture directory' }
    if ($MapPath) {
        foreach ($row in Import-Csv -LiteralPath $MapPath -Encoding UTF8) {
            if ($row.module -notmatch "^$hex$" -or $row.status -notin 'translated','replacement' -or !$row.program) {
                throw "Invalid byte map row for $($row.module)"
            }
            Add-Identity $ids "$($row.capture) $($row.frame) $($row.stage) $($row.module)" $row.program $row.status
        }
    }
    # Keep module IDs, program hashes and runtime fingerprints in separate namespaces.
    $samples = @{}
    foreach ($row in $shaders) {
        $module = Get-ModuleId $row.shader
        $stage = $row.stage -replace '^fragment$','pixel'
        $scope = "$($row.capture) $($row.frame) $stage $module"
        Add-Identity $ids $scope $row.replacement_byte_match 'replacement'
        $samples[$scope] += [long]$row.pc_samples
    }
    foreach ($row in $passes) {
        $stage = $row.top_shader_stage -replace '^fragment$','pixel'
        $scope = "$($row.capture) $($row.frame) $stage $(Get-ModuleId $row.top_shader)"
        Add-Identity $ids $scope $row.replacement_byte_match 'replacement'
    }
    # Keep whole-frame samples for secondary shaders too. Never convert them to ms.
    $profiles = foreach ($scope in $samples.Keys) {
        $captureId, $number, $stage, $module = $scope -split ' ',4
        $program = $null
        $status = 'unmatched'
        if ($ids.ContainsKey($scope)) { $program, $status = $ids[$scope].Split(' ') }
        [pscustomobject]@{
            Capture=$captureId; Frame=$number; Stage=$stage; Module=$module
            Program=$program; Status=$status; PcSamples=$samples[$scope]
        }
    }
    $perFrame = @{}
    $ranges = foreach ($row in $passes) {
        $frame = "$($row.capture) $($row.frame)"
        $module = Get-ModuleId $row.top_shader
        $stage = $row.top_shader_stage -replace '^fragment$','pixel'
        $scope = "$frame $stage $module"
        $program = $null
        $status = 'unmatched'
        $id = "module $module"
        if ($ids.ContainsKey($scope)) {
            $program, $status = $ids[$scope].Split(' ')
            $id = "program $program"
        } elseif ($module -notmatch "^$hex$") {
            $id = $module
            $status = 'n/a'
        }
        $action = $null
        $ms = [double]$row.range_ms
        if ($row.range_ms -notmatch '^\d+(\.\d+)?$') { throw "Invalid duration in $scope" }
        # Event names repeat. Allow the CSV's four-place ms rounding on both edges.
        foreach ($event in $events["$frame $($row.range)"]) {
            if ([math]::Abs([long]$event.start_ns - 1e6 * [double]$row.start_ms) -le 51 -and
                [math]::Abs([long]$event.end_ns - 1e6 * [double]$row.end_ms) -le 51) {
                if ($null -ne $action) { throw "Ambiguous action in $scope" }
                $action = $event.action_index
                $ms = [long]$event.duration_ns / 1e6
            }
        }
        if (!$perFrame.ContainsKey($frame)) { $perFrame[$frame] = @{} }
        $costs = $perFrame[$frame]
        $costs["$stage $id | $($row.api_set)"] += $ms
        if ($module -match "^$hex$") { $costs["$stage $id"] += $ms }
        [pscustomobject]@{
            Capture=$row.capture; Frame=$row.frame; Action=$action; Range=$row.range; Api=$row.api_set
            Ms=$ms; Stage=$stage; Module=$module; Share=[double]$row.top_shader_sample_pct
            Program=$program; Status=$status; FrameSamples=$samples[$scope]
            LogEvidence=@(Get-LogEvidence "$stage $program" $byProgram)
        }
    }
    $groups = @{}
    $leaders = @{}
    foreach ($costs in $perFrame.Values) {
        foreach ($key in $costs.Keys) {
            if ($key.Contains(' | ')) { Add-Cost $groups $key $costs[$key] 1 }
            else { Add-Cost $leaders $key $costs[$key] 1 }
        }
    }
    if (!$Dir -and !$state.CardFrames -and !$state.Fingerprints.Count) { throw 'Supply -Capture or a log with card timings or shader replacements' }
    $cardPasses = @(Get-Ranking $state.Passes)
    $lastStages = @(Get-Ranking $state.Draws)
    foreach ($row in $cardPasses + $lastStages) {
        $row | Add-Member -NotePropertyName LogEvidence -NotePropertyValue @(Get-LogEvidence $row.Key $byProgram)
    }
    [pscustomobject]@{
        Summary=$frames; Mix=@($mix | Sort-Object {[double]$_.union_ms} -Descending)
        Ranges=@($ranges | Sort-Object Ms -Descending); Groups=@(Get-Ranking $groups)
        Leaders=@(Get-Ranking $leaders); Profiles=@($profiles | Sort-Object PcSamples -Descending)
        CardFrames=$state.CardFrames; FullWindows=$state.FullWindows
        Passes=$cardPasses; Draws=$lastStages
        Fingerprints=@($state.Fingerprints.Values | Sort-Object Key,Status)
    }
}

function Compare-Cost($Before, $After) {
    $left = @{}
    $right = @{}
    foreach ($row in $Before) { $left[$row.Key] = $row }
    foreach ($row in $After) { $right[$row.Key] = $row }
    $keys = @($left.Keys) + @($right.Keys) | Sort-Object -Unique
    $rows = foreach ($key in $keys) {
        $a = $left[$key]
        $b = $right[$key]
        $delta = $null
        $change = 'A only'
        if (!$a) { $change = 'B only' }
        elseif ($b) {
            $delta = [math]::Round($b.Ms - $a.Ms, 6)
            $change = if ($delta -gt 0) { 'slower' } elseif ($delta -lt 0) { 'faster' } else { 'same' }
        }
        [pscustomobject]@{ Key=$key; A=$a; B=$b; Delta=$delta; Change=$change }
    }
    $rows | Sort-Object @{Expression={if ($null -eq $_.Delta) { -1 } else { [math]::Abs($_.Delta) }}; Descending=$true}, Key
}

function Format-Evidence($Row) {
    if ($Row.LogEvidence.Count) {
        $tags = foreach ($record in $Row.LogEvidence) { "$($record.Key.Split(' ')[0]) $($record.Status)" }
        "  [log $($tags -join ', ')]"
    }
}

function Show-Report($Run) {
    foreach ($f in $Run.Summary) {
        "Frame $($f.frame)  $($f.frame_ms) ms  gfx $($f.gfx_action_union_ms) ms  AS $($f.AS_build_API_calls) calls  pure/mixed-inclusive $($f.AS_only_ms)/$($f.AS_containing_ms) ms"
        if ($f.hardware_event_overflow -eq 'true' -or $f.time_every_action -eq 'No') {
            "  Event overflow=$($f.hardware_event_overflow)  Time Every Action=$($f.time_every_action)"
        }
    }
    if ($Run.Ranges.Count) {
        ''
        'Graphics ranges by elapsed ms | leading shader share is sampled warps, never a time split'
        '      ms  frame  action  range                       stage     module             share  program / evidence'
        foreach ($r in $Run.Ranges | Select-Object -First $Top) {
            '{0,8:F4}  {1,5}  {2,6}  {3,-26}  {4,-8}  {5,-16}  {6,6:F2}%  {7} {8}{9}' -f $r.Ms,$r.Frame,$r.Action,$r.Range,$r.Stage,$r.Module,$r.Share,$r.Program,$r.Status,(Format-Evidence $r)
        }
        if ($Run.Mix.Count) {
            ''
            'Largest API sets by union ms'
            foreach ($m in $Run.Mix | Select-Object -First ([math]::Min(5,$Top))) {
                '{0,8:F4}  frame {1}  {2,5} ranges  {3}' -f [double]$m.union_ms,$m.frame,$m.ranges,$m.api_set
            }
        }
    }
    if ($Run.CardFrames) { "Card timings over $($Run.CardFrames) frames, $($Run.FullWindows) windows with dropped marks" }
    foreach ($section in $sections.Keys) {
        if (!$Run.$section.Count) { continue }
        ''
        "$($sections[$section]) | ms per observed frame"
        foreach ($r in $Run.$section | Select-Object -First $Top) {
            $tag = if ($section -in 'Passes','Draws') { Format-Evidence $r }
            '{0,8:F4}  {1,5} frames  {2}{3}' -f $r.Ms,$r.Frames,$r.Key,$tag
        }
    }
    if ($Run.Fingerprints.Count) {
        ''
        "Runtime replacement records ($($Run.Fingerprints.Count))"
        foreach ($r in $Run.Fingerprints | Select-Object -First $Top) {
            "$($r.Key)  $($r.Status)  blake3=$($r.Blake3)  vkd3d=$($r.Vkd3d)"
        }
    }
}

$sections = [ordered]@{
    Leaders='Visible range totals by leading shader (inclusive)'
    Groups='Visible range totals by leading shader and API set'
    Passes='Card passes (queues may overlap)'
    Draws='Card draws grouped by last stage (separate rollup)'
}
$a = Read-Run $Capture $Log $Map
if ($CompareCapture -or $CompareLog -or $CompareMap) {
    $b = Read-Run $CompareCapture $CompareLog $CompareMap
    $diff = [ordered]@{}
    foreach ($section in $sections.Keys) {
        $diff[$section] = @(Compare-Cost $a.$section $b.$section)
    }
    if ($Json) {
        [pscustomobject]@{ A=$a; B=$b; Diff=$diff } | ConvertTo-Json -Depth 7
    } else {
        'Funk Ghost Trace | ms per observed frame | delta = B - A | missing means unobserved'
        foreach ($section in $sections.Keys) {
            if (!$diff[$section].Count) { continue }
            ''
            $sections[$section]
            '       A         B     delta  change    frames A/B  identity'
            foreach ($r in $diff[$section] | Select-Object -First $Top) {
                $left = $right = $delta = $na = $nb = '-'
                if ($r.A) { $left = $r.A.Ms; $na = $r.A.Frames }
                if ($r.B) { $right = $r.B.Ms; $nb = $r.B.Frames }
                if ($null -ne $r.Delta) { $delta = $r.Delta }
                '{0,8:F4}  {1,8:F4}  {2,8:+0.0000;-0.0000;0.0000}  {3,-7}  {4,10}  {5}' -f $left,$right,$delta,$r.Change,"$na/$nb",$r.Key
            }
        }
    }
} elseif ($Json) { $a | ConvertTo-Json -Depth 6 }
else {
    'Funk Ghost Trace'
    Show-Report $a
}
