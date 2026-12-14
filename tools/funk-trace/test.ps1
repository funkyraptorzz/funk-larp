#requires -Version 5.1
# Run with powershell -NoProfile -ExecutionPolicy Bypass -File tools/funk-trace/test.ps1
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$cli = Join-Path $PSScriptRoot 'funk-trace.ps1'
$dir = Join-Path $PSScriptRoot ([guid]::NewGuid().ToString())
$null = New-Item -ItemType Directory -Path $dir
function Assert-Equal($Actual, $Expected) {
    if ($Actual -ne $Expected) { throw "Expected [$Expected], got [$Actual]" }
}
try {
    $a = Join-Path $dir 'a.log'
    $b = Join-Path $dir 'b.log'
    $map = Join-Path $dir 'map.csv'
    $program = '0123456789abcdef'
    $module = 'abcdef0123456789'
    $pixel = '1234567890abcdef'
    $prefix = "INFO the card's time by what ran (LARP_CARD_TIMES), per frame over"
    $header = 'frames: graphics queue 10.00 ms in 4 kinds, compute queue 0.00 ms in 0 kinds, 0.0 marks not taken (list full); the heaviest as ms a frame (stretches a frame, the longest stretch in ms):'
    $rollup = "the draws of all pipelines by their last stage's program (the pixel program where there is one), the heaviest thirty of 1 as ms a frame:"
    $draw = "draws: mesh 123456789abcdef0 + Lit [pixel $pixel]"
    $esc = [char]27
    @(
        "shader replaced $esc[3mhash$esc[0m=""$program"" stage=""compute"" blake3=$module vkd3d_hash=0000000000000000"
        "shader replacement refused: test hash=$pixel stage=pixel"
        "$prefix 10 $header between lists 9.000 (1.0, 9.0); GI [compute $program] 1.000 (1.0, 1.000); $draw 0.500 (1.0, 0.500); $rollup Lit [pixel $pixel] 0.500"
        "$prefix 30 $header compute $program 3.000 (1.0, 3.000); $rollup pixel $pixel 1.500"
    ) | Set-Content -LiteralPath $a -Encoding UTF8
    "$prefix 20 $header compute $program 2.000 (1.0, 2.000); compute $program (compute queue) 0.500 (1.0, 0.500); $rollup pixel $pixel 1.750" |
        Set-Content -LiteralPath $b -Encoding UTF8
    $result = & $cli -Log $a -CompareLog $b -Json | ConvertFrom-Json
    Assert-Equal $result.A.CardFrames 40
    Assert-Equal $result.A.Passes.Count 2
    Assert-Equal $result.A.Passes[0].Ms 2.5
    Assert-Equal $result.A.Passes[0].LogEvidence[0].Blake3 $module
    Assert-Equal $result.A.Passes[1].Key "draws: mesh 123456789abcdef0 + pixel $pixel"
    Assert-Equal $result.A.Passes[1].Frames 10
    Assert-Equal $result.A.Draws[0].LogEvidence[0].Status 'refused'
    Assert-Equal $result.Diff.Passes[0].Delta -0.5
    Assert-Equal $result.Diff.Passes[0].Change 'faster'
    Assert-Equal $result.Diff.Draws[0].Change 'slower'
    Assert-Equal $result.Diff.Draws[0].Delta 0.5
    Assert-Equal ($result.Diff.Passes.Change -contains 'A only') $true
    Assert-Equal ($result.Diff.Passes.Change -contains 'B only') $true
    @(
        'capture,frame,range,api_set,start_ms,end_ms,range_ms,top_shader,top_shader_stage,top_shader_sample_pct,replacement_byte_match'
        "one,1,Dispatch (1),Dispatch,1,3,2,[main - 0x$module],compute,60,"
        "one,1,Dispatch (1),Dispatch,3,4,1,[main - 0x$module],compute,80,"
        "two,2,Dispatch (2),Dispatch,1,2,1,[main - 0x$module],compute,90,"
    ) | Set-Content -LiteralPath "$dir/passes.csv"
    @(
        'capture,frame,shader,stage,pc_samples,replacement_byte_match'
        "one,1,[main - 0x$module],compute,43,$program"
    ) | Set-Content -LiteralPath "$dir/shaders.csv"
    @(
        'capture,frame,queue,kind,name,action_index,start_ns,end_ns,duration_ns'
        'one,1,graphics,actions,Dispatch (1),8,3000000,4000000,1000000'
        'one,1,graphics,actions,Dispatch (1),5,1000001,3000000,1999999'
    ) | Set-Content -LiteralPath "$dir/events.csv"
    $run = & $cli -Capture $dir -Log $a -Json | ConvertFrom-Json
    Assert-Equal $run.Ranges[0].Action '5'
    Assert-Equal $run.Ranges[0].FrameSamples 43
    Assert-Equal $run.Ranges[0].LogEvidence[0].Vkd3d '0000000000000000'
    Assert-Equal $run.Leaders[0].Ms 2.999999
    Assert-Equal $run.Leaders[0].Frames 1
    Assert-Equal $run.Leaders.Count 2
    Assert-Equal ($run.Ranges.Status -contains 'unmatched') $true
    "capture,frame,stage,module,program,status","two,2,compute,$module,$program,translated" | Set-Content -LiteralPath $map
    $mapped = & $cli -Capture $dir -Map $map -Json | ConvertFrom-Json
    Assert-Equal $mapped.Leaders[0].Frames 2
    Assert-Equal ($mapped.Ranges.Status -contains 'translated') $true
    Assert-Equal $mapped.Profiles[0].Program $program
    # A new module and different event label still name the same program in B.
    $after = Join-Path $dir 'after'
    $null = New-Item -ItemType Directory -Path $after
    @(
        'capture,frame,range,api_set,start_ms,end_ms,range_ms,top_shader,top_shader_stage,top_shader_sample_pct,replacement_byte_match'
        "three,3,Dispatch (42),Dispatch,1,2,1,[main - 0x0000000000000001],compute,92,$program"
    ) | Set-Content -LiteralPath "$after/passes.csv"
    $comparison = & $cli -Capture $dir -CompareCapture $after -Json | ConvertFrom-Json
    Assert-Equal $comparison.Diff.Groups[0].Delta -1.999999
    Assert-Equal $comparison.Diff.Groups[1].Change 'A only'
    "one,1,compute,$module,$pixel,translated" | Add-Content -LiteralPath $map
    try {
        & $cli -Capture $dir -Map $map
        throw 'Expected a conflict'
    } catch { if ($_.Exception.Message -notlike 'Conflicting byte matches*') { throw } }
    'Funk Ghost Trace tests passed'
} finally {
    foreach ($file in 'a.log','b.log','map.csv','passes.csv','shaders.csv','events.csv','after/passes.csv') {
        $path = Join-Path $dir $file
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
    }
    if (Test-Path -LiteralPath "$dir/after") { [IO.Directory]::Delete("$dir/after") }
    [IO.Directory]::Delete($dir)
}
