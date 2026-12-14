<#
.SYNOPSIS
  One-command regression gate: build, check, benchmark baseline against candidate, PASS or FAIL.
.DESCRIPTION
  Exit code 0 = PASS, 1 = FAIL (do not ship), 2 = the gate itself could not run.
  Writes gate-report.json and gate-report.md to -OutDir. See tools\funk-gate\README.md.
.EXAMPLE
  .\scripts\funk-gate.ps1 -Baseline v1.5.5 -Candidate HEAD -Mode Fast
.EXAMPLE
  .\scripts\funk-gate.ps1 -Mode SelfTest
#>
param(
    [string]$Baseline = '',
    [string]$Candidate = '',                 # a git ref, or WORKTREE for this checkout as it is
    [ValidateSet('Fast', 'Full', 'SelfTest')][string]$Mode = 'Fast',
    [string]$OutDir = '',
    [string]$KitDir = "$env:USERPROFILE\Downloads\activity-bench-kit(1)\activity-bench-kit",
    [string]$WorkDir = "$env:LOCALAPPDATA\funk-gate",
    [string]$RuntimeTemplate = '',           # folder with the runtime DLLs; default: a run folder of the kit
    [string]$StagedShaderDir = '',           # a shader-replace folder about to ship, checked against the candidate build
    [string]$BuiltShaderDir = '',            # default: the candidate's target\shader-replace
    [string[]]$Scenes = @(),
    [int]$Pairs = 0, [int]$Warm = 20, [int]$Measure = 45,
    [switch]$Elevate,                        # ask for admin so Run-Profile can use PresentMon
    [switch]$PreflightOnly,                  # build, tests and shader check; no game launches
    # Evaluate existing Run-Profile result folders instead of building and running. ';' separates runs.
    [string[]]$BaselineResults = @(), [string[]]$CandidateResults = @(),
    [string]$BaselineColdResults = '', [string]$CandidateColdResults = '',
    # Thresholds.
    [double]$MaxStartupRegressionPct = 20, [int]$StartupHardLimitSec = 300,
    [double]$MaxAvgFpsRegressionPct = 1, [double]$MaxLow1RegressionPct = 3,
    [double]$MaxP99RegressionPct = 3, [double]$MaxVramIncreaseMiB = 256
)
$ErrorActionPreference = 'Stop'
$RepoRoot = Split-Path $PSScriptRoot -Parent
$GateDir = Join-Path $RepoRoot 'tools\funk-gate'
. (Join-Path $GateDir 'FunkGate.Core.ps1')

# ================================================================ self-test
# Each case = fixtures\base + the case's overlay, run through this very script in a child process.
function Invoke-SelfTest {
    $fixtures = Join-Path $GateDir 'fixtures'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) ("funk-gate-selftest-" + [guid]::NewGuid().ToString('N'))
    $cases = @(Get-ChildItem -LiteralPath (Join-Path $fixtures 'cases') -Directory | Sort-Object Name)
    if (-not $cases.Count) { Write-Host 'SELFTEST ERROR: no fixture cases'; return 2 }
    $bad = 0
    try {
        foreach ($case in $cases) {
            $def = Get-Content -LiteralPath (Join-Path $case.FullName 'case.json') -Raw | ConvertFrom-Json
            $root = Join-Path $tmp $case.Name
            New-Item -ItemType Directory -Force $root | Out-Null
            Copy-Item -Path (Join-Path $fixtures 'base\*') -Destination $root -Recurse -Force
            $overlay = Join-Path $case.FullName 'overlay'
            if (Test-Path -LiteralPath $overlay) { Copy-Item -Path (Join-Path $overlay '*') -Destination $root -Recurse -Force }
            foreach ($d in @($def.delete | Where-Object { $_ })) { Remove-Item -LiteralPath (Join-Path $root $d) -Force }

            $out = Join-Path $root 'out'
            $a = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $PSCommandPath, '-Mode', 'Fast',
                '-BaselineResults', "$root\baseline\run1;$root\baseline\run2",
                '-CandidateResults', "$root\candidate\run1;$root\candidate\run2",
                '-BaselineColdResults', "$root\baseline\cold", '-CandidateColdResults', "$root\candidate\cold",
                '-BuiltShaderDir', "$root\shaders\built", '-StagedShaderDir', "$root\shaders\staged", '-OutDir', $out)
            $console = @(& powershell.exe @a)
            $exit = $LASTEXITCODE

            $problems = @()
            $json = Join-Path $out 'gate-report.json'
            if (Test-Path -LiteralPath $json) {
                $rep = Get-Content -LiteralPath $json -Raw | ConvertFrom-Json
                $got = @($rep.failures | ForEach-Object { $_.code } | Sort-Object -Unique)
                $want = @($def.codes | Where-Object { $_ } | Sort-Object -Unique)
                $wantExit = 0; if ($def.expect -eq 'FAIL') { $wantExit = 1 }
                if ($rep.verdict -ne $def.expect) { $problems += "verdict $($rep.verdict), expected $($def.expect)" }
                if ($exit -ne $wantExit) { $problems += "exit code $exit, expected $wantExit" }
                if (($got -join ',') -ne ($want -join ',')) { $problems += "reason codes [$($got -join ', ')], expected [$($want -join ', ')]" }
                $warn = @($rep.warnings | ForEach-Object { $_.code } | Sort-Object -Unique)
                foreach ($w in @($def.warnings | Where-Object { $_ })) { if ($warn -notcontains $w) { $problems += "missing warning $w" } }
            } else { $problems += "no gate-report.json (exit $exit): $($console -join ' / ')" }

            $label = 'ok  '; if ($problems.Count) { $label = 'BAD '; $bad++ }
            Write-Host ("{0} {1,-22} expect {2,-4} got exit {3}" -f $label, $case.Name, $def.expect, $exit)
            if (-not $problems.Count) {
                foreach ($f in @($rep.failures)) { Write-Host "       FAIL $($f.code) $($f.scene): $($f.message)" }
                foreach ($w in @($rep.warnings)) { Write-Host "       WARN $($w.code) $($w.scene): $($w.message)" }
            } else { foreach ($p in $problems) { Write-Host "       !! $p" } }
        }
    } finally {
        if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue }
    }
    if ($bad) { Write-Host "SELFTEST FAILED: $bad of $($cases.Count) cases"; return 1 }
    Write-Host "SELFTEST PASSED: $($cases.Count) of $($cases.Count) cases"
    return 0
}

# ================================================================ build and run

# A native command with its output echoed and kept. Throws nothing on a non-zero exit.
function Invoke-Logged([string]$Exe, [string[]]$Arguments, [string]$Cwd, [string]$LogFile) {
    $old = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    Push-Location -LiteralPath $Cwd
    try {
        $lines = @(& $Exe @Arguments 2>&1 | ForEach-Object { $s = "$_"; Write-Host $s; $s })
        $code = $LASTEXITCODE
    } finally { Pop-Location; $ErrorActionPreference = $old }
    Set-Content -LiteralPath $LogFile -Value $lines -Encoding UTF8
    return [pscustomobject]@{ Code = $code; Lines = $lines }
}

function Invoke-Git([string[]]$Arguments) {
    $old = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    try { $o = @(& git -C $RepoRoot @Arguments 2>$null); $code = $LASTEXITCODE } finally { $ErrorActionPreference = $old }
    if ($code -ne 0) { throw "git $($Arguments -join ' ') failed (exit $code)" }
    return $o
}

# The source folder for one side: this checkout for WORKTREE, else a detached worktree kept under -WorkDir.
function Get-GateSource([string]$Ref, [string]$Role) {
    if ($Ref -eq 'WORKTREE') {
        $sha = @(Invoke-Git @('rev-parse', 'HEAD'))[0]
        if (@(Invoke-Git @('status', '--porcelain')).Count) { $sha += '-dirty' }
        return [pscustomobject]@{ Dir = $RepoRoot; Sha = $sha }
    }
    $sha = @(Invoke-Git @('rev-parse', '--verify', "$Ref^{commit}"))[0]
    $dir = Join-Path $WorkDir "src-$Role"
    if (Test-Path -LiteralPath (Join-Path $dir '.git')) {
        $old = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
        try { & git -C $dir checkout --force --detach $sha 2>$null | Out-Null; $code = $LASTEXITCODE } finally { $ErrorActionPreference = $old }
        if ($code -ne 0) { throw "could not check out $sha in $dir" }
    } else {
        New-Item -ItemType Directory -Force $WorkDir | Out-Null
        Invoke-Git @('worktree', 'add', '--detach', $dir, $sha) | Out-Null
    }
    return [pscustomobject]@{ Dir = $dir; Sha = $sha }
}

function Add-Preflight([string]$Name, [bool]$Ok, [string]$Detail) {
    $status = 'PASS'; if (-not $Ok) { $status = 'FAIL'; Add-GateFailure $script:State 'preflight' '' "${Name}: $Detail" }
    $script:Preflight.Add([ordered]@{ name = $Name; status = $status; detail = $Detail })
    Write-Host "[preflight] $status $Name - $Detail"
}

function Invoke-Build($Src, [string]$Role) {
    $r = Invoke-Logged 'cargo' @('build', '--release', '-p', 'larp') $Src.Dir (Join-Path $OutDir "build-$Role.log")
    Add-Preflight "release build ($Role)" ($r.Code -eq 0) "cargo build --release -p larp, exit $($r.Code)"
    return ($r.Code -eq 0)
}

# Tests that must have actually run and passed: a filter that matches nothing exits 0 too.
# The blob tests run on one thread: some read process-wide counters and fail at random side by side.
function Invoke-RequiredTest([string]$Name, [string[]]$Arguments, [string]$MustPass, $Src) {
    $r = Invoke-Logged 'cargo' $Arguments $Src.Dir (Join-Path $OutDir "test-$Name.log")
    $ran = [bool]($r.Lines | Where-Object { $_ -match "^test (\S+::)?$MustPass \.\.\. ok" })
    $detail = "exit $($r.Code), required test $MustPass " + $(if ($ran) { 'passed' } else { 'did NOT pass or did not run' })
    if ($r.Code -ne 0) { $detail += "; cargo test failed, see test-$Name.log" }
    Add-Preflight $Name ($r.Code -eq 0 -and $ran) $detail
}

function Get-KitBuildsDir {
    . (Join-Path $KitDir 'config.ps1')
    return $BuildsDir
}

# Makes the kit build "funkgate-<role>": run folder (runtimes, exe, shader-replace) and build-info json.
function Publish-KitBuild($Src, [string]$Role, [string]$Ref, [string]$BuildsDir) {
    $name = "funkgate-$Role"
    $run = Join-Path $BuildsDir "$name-run"
    if (Test-Path -LiteralPath $run) { Remove-Item -LiteralPath $run -Recurse -Force }
    New-Item -ItemType Directory -Force $run | Out-Null
    Get-ChildItem -LiteralPath $RuntimeTemplate -Force |
        Where-Object { @('shader-replace', 'results', 'imgui.ini') -notcontains $_.Name -and $_.Extension -ne '.exe' } |
        ForEach-Object { Copy-Item -LiteralPath $_.FullName -Destination $run -Recurse -Force }
    Copy-Item -LiteralPath (Join-Path $Src.Dir 'target\release\larp.exe') -Destination (Join-Path $run 'funkgate.exe')
    Copy-Item -LiteralPath (Join-Path $Src.Dir 'target\shader-replace') -Destination (Join-Path $run 'shader-replace') -Recurse
    $info = [ordered]@{ name = $name; display = "funk gate $Role ($Ref)"; version = $Ref; commit = $Src.Sha; family = 'larp'; package = 'larp'
        exe = 'target\release\larp.exe'; runExe = 'funkgate.exe'; launcher = 'auto'; prefixes = @('LARP'); ready = $true }
    $infoDir = Join-Path $BuildsDir 'build-info'
    New-Item -ItemType Directory -Force $infoDir | Out-Null
    ConvertTo-Json -InputObject $info | Set-Content -LiteralPath (Join-Path $infoDir "$name.json") -Encoding UTF8
    return $run
}

function Invoke-Profile([string]$Role, [string[]]$RunScenes, [int]$RunWarm, [int]$RunMeasure, [string]$Out) {
    $a = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $KitDir 'profile\Run-Profile.ps1'),
        '-Build', "funkgate-$Role", '-Scenes', ($RunScenes -join ','), '-Warm', "$RunWarm", '-Measure', "$RunMeasure",
        '-NoCards', '-Out', $Out, '-WorldTimeout', "$StartupHardLimitSec")
    if (-not $Elevate) { $a += '-NoElevate' }
    $old = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    try { & powershell.exe @a | ForEach-Object { Write-Host $_ }; $code = $LASTEXITCODE } finally { $ErrorActionPreference = $old }
    if ($code -ne 0) { throw "Run-Profile.ps1 ($Role) exited $code; see $Out" }
}

# ================================================================ main
if ($Mode -eq 'SelfTest') { exit (Invoke-SelfTest) }

$State = New-GateState
$Preflight = New-Object Collections.Generic.List[object]
if (-not $OutDir) { $OutDir = Join-Path $RepoRoot ("target\funk-gate\" + (Get-Date -Format 'yyyyMMdd_HHmmss')) }
$OutDir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
New-Item -ItemType Directory -Force $OutDir | Out-Null
# A report from an earlier run must never be read as this one's.
Remove-Item -LiteralPath (Join-Path $OutDir 'gate-report.json'), (Join-Path $OutDir 'gate-report.md') -Force -ErrorAction SilentlyContinue

$thresholds = [ordered]@{ startupPct = $MaxStartupRegressionPct; startupHardLimitSec = $StartupHardLimitSec; avgFpsPct = $MaxAvgFpsRegressionPct
    low1FpsPct = $MaxLow1RegressionPct; p99Pct = $MaxP99RegressionPct; vramMiB = $MaxVramIncreaseMiB }
$shaderCheck = [ordered]@{ status = 'SKIPPED' }
$sceneReports = @()
$base = [ordered]@{ ref = $Baseline; sha = ''; results = @(); coldResults = '' }
$cand = [ordered]@{ ref = $Candidate; sha = ''; results = @(); coldResults = '' }
$gateError = $null

try {
    $BaselineResults = @($BaselineResults | ForEach-Object { $_ -split ';' } | Where-Object { $_ })
    $CandidateResults = @($CandidateResults | ForEach-Object { $_ -split ';' } | Where-Object { $_ })
    $evaluateOnly = $BaselineResults.Count -or $CandidateResults.Count

    if ($evaluateOnly) {
        if ($BuiltShaderDir -and $StagedShaderDir) { $shaderCheck = Test-GateShaderFreshness $State $BuiltShaderDir $StagedShaderDir }
        elseif ($BuiltShaderDir -or $StagedShaderDir) { throw 'Give both -BuiltShaderDir and -StagedShaderDir, or neither' }
        else { Add-GateWarning $State 'shader_not_checked' '' 'Results-only evaluation without shader folders: deployment freshness was not checked' }
        $base.results = $BaselineResults; $cand.results = $CandidateResults
        $base.coldResults = $BaselineColdResults; $cand.coldResults = $CandidateColdResults
    } else {
        if (-not $Candidate -or (-not $Baseline -and -not $PreflightOnly)) { throw '-Baseline and -Candidate are required' }
        # Run-Profile and cargo must not inherit a redirected target folder: the exe and shader-replace are read from target\.
        Remove-Item env:CARGO_TARGET_DIR -ErrorAction SilentlyContinue

        $candSrc = Get-GateSource $Candidate 'candidate'; $cand.sha = $candSrc.Sha
        if (Invoke-Build $candSrc 'candidate') {
            Invoke-RequiredTest 'pipeline_sources' @('test', '--release', '-p', 'larp-gpu', '--test', 'pipeline_sources') 'every_pipeline_module_is_in_the_build_fingerprint' $candSrc
            Invoke-RequiredTest 'pr376_blob_scoping' @('test', '--release', '-p', 'larp-gpu', '--lib', 'pipeline::blobs::tests', '--', '--test-threads=1')'legacy_windows_blobs_are_ignored_and_incomplete_identity_reuses_only_memory' $candSrc
            if (-not $BuiltShaderDir) { $BuiltShaderDir = Join-Path $candSrc.Dir 'target\shader-replace' }
            if ($StagedShaderDir) { $shaderCheck = Test-GateShaderFreshness $State $BuiltShaderDir $StagedShaderDir }
        }

        if ($PreflightOnly) {
            if (-not $StagedShaderDir) { Add-GateWarning $State 'shader_not_checked' '' 'No -StagedShaderDir: no deployed folder to compare with' }
        } elseif (-not $State.Failures.Count) {
            if (-not $Scenes.Count) {
                if ($Mode -eq 'Full') { $Scenes = @('ss-prologue', 'ss-openworld', 'sx-prologue', 'sx-openworld') }
                else { $Scenes = @('ss-prologue', 'sx-openworld') }
            }
            $Scenes = @($Scenes | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
            if (-not $Pairs) { if ($Mode -eq 'Full') { $Pairs = 3 } else { $Pairs = 2 } }
            if (-not (Test-Path -LiteralPath (Join-Path $KitDir 'profile\Run-Profile.ps1'))) { throw "Benchmark kit not found: $KitDir" }
            $buildsDir = Get-KitBuildsDir
            if (-not $RuntimeTemplate) {
                $RuntimeTemplate = @(Get-ChildItem -LiteralPath $buildsDir -Directory -Filter '*-run' |
                    Where-Object { $_.Name -notlike 'funkgate-*' -and (Test-Path -LiteralPath (Join-Path $_.FullName 'dxil.dll')) } |
                    Sort-Object LastWriteTime -Descending | ForEach-Object { $_.FullName })[0]
            }
            if (-not $RuntimeTemplate -or -not (Test-Path -LiteralPath $RuntimeTemplate)) { throw 'No runtime template folder; pass -RuntimeTemplate' }

            $baseSrc = Get-GateSource $Baseline 'baseline'; $base.sha = $baseSrc.Sha
            if (Invoke-Build $baseSrc 'baseline') {
                Publish-KitBuild $baseSrc 'baseline' $Baseline $buildsDir | Out-Null
                $candRun = Publish-KitBuild $candSrc 'candidate' $Candidate $buildsDir
                if (-not $StagedShaderDir) { $shaderCheck = Test-GateShaderFreshness $State $BuiltShaderDir (Join-Path $candRun 'shader-replace') }
            }
            if (-not $State.Failures.Count) {
                # Cold start: empty cache, one launch each. It also fills the cache for the measured runs.
                foreach ($role in 'baseline', 'candidate') {
                    $cache = Join-Path $buildsDir "cache\funkgate-$role"
                    if (Test-Path -LiteralPath $cache) { Remove-Item -LiteralPath $cache -Recurse -Force }
                }
                $base.coldResults = Join-Path $OutDir 'baseline-cold'; $cand.coldResults = Join-Path $OutDir 'candidate-cold'
                Invoke-Profile 'baseline' @($Scenes[0]) 5 20 $base.coldResults
                Invoke-Profile 'candidate' @($Scenes[0]) 5 20 $cand.coldResults
                # Alternating order (AB, BA, AB...) so heat and clock drift hit both sides alike.
                for ($i = 1; $i -le $Pairs; $i++) {
                    $order = @('baseline', 'candidate'); if ($i % 2 -eq 0) { $order = @('candidate', 'baseline') }
                    foreach ($role in $order) {
                        $dir = Join-Path $OutDir "$role-run$i"
                        Invoke-Profile $role $Scenes $Warm $Measure $dir
                        if ($role -eq 'baseline') { $base.results += $dir } else { $cand.results += $dir }
                    }
                }
            }
        }
    }

    if ($base.results.Count -or $cand.results.Count) {
        $baseRuns = @($base.results | ForEach-Object { Read-GateResults $_ })
        $candRuns = @($cand.results | ForEach-Object { Read-GateResults $_ })
        $baseCold = $null; if ($base.coldResults) { $baseCold = Read-GateResults $base.coldResults }
        $candCold = $null; if ($cand.coldResults) { $candCold = Read-GateResults $cand.coldResults }
        $Scenes = @($Scenes | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
        $sceneReports = @(Compare-GateResults $State $baseRuns $candRuns $baseCold $candCold $Scenes $thresholds)
    }
} catch {
    $gateError = "$($_.Exception.Message) ($($_.InvocationInfo.ScriptName):$($_.InvocationInfo.ScriptLineNumber))"
}

$verdict = 'PASS'; $exitCode = 0
if ($State.Failures.Count) { $verdict = 'FAIL'; $exitCode = 1 }
if ($gateError) { $verdict = 'ERROR'; $exitCode = 2; Add-GateFailure $State 'gate_error' '' $gateError }
# A pre-flight-only pass says nothing about performance.
$scope = 'benchmarked'; if (-not @($sceneReports).Count) { $scope = 'preflight-only' }

$report = [ordered]@{
    schemaVersion = 1; tool = 'funk-gate'; generatedUtc = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    mode = $Mode; scope = $scope; verdict = $verdict; exitCode = $exitCode
    baseline = $base; candidate = $cand; thresholds = $thresholds
    preflight = $Preflight.ToArray(); shaderCheck = $shaderCheck; scenes = @($sceneReports)
    failures = $State.Failures.ToArray(); warnings = $State.Warnings.ToArray()
}
Write-GateReport $report $OutDir

Write-Host ''
Write-Host "FUNK GATE: $verdict ($scope)"
foreach ($f in $State.Failures) { Write-Host "  FAIL $($f.code) $($f.scene): $($f.message)" }
foreach ($w in $State.Warnings) { Write-Host "  WARN $($w.code) $($w.scene): $($w.message)" }
Write-Host "Report: $(Join-Path $OutDir 'gate-report.md') and gate-report.json"
exit $exitCode
