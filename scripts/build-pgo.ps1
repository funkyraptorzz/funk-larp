<#
.SYNOPSIS
    PGO build pipeline for larp.exe — instrument / merge / build.

    Requires Rust 1.88+ and LLVM tools (llvm-profdata) on PATH or at
    C:\Program Files\LLVM\bin\llvm-profdata.exe.

.PARAMETER Mode
    instrument  — build larp.exe with -Cprofile-generate, run workload to produce .profraw
    merge       — merge collected .profraw into merged.profdata via llvm-profdata
    build       — build larp.exe with -Cprofile-use=merged.profdata + -Ctarget-cpu=x86-64-v3

.PARAMETER Arch
    CPU microarchitecture for -Ctarget-cpu (default: x86-64-v3).
    Example: -Arch znver5 for AMD Zen 5.

.EXAMPLE
    .\scripts\build-pgo.ps1 -Mode instrument
    .\scripts\build-pgo.ps1 -Mode merge
    .\scripts\build-pgo.ps1 -Mode build
    .\scripts\build-pgo.ps1 -Mode build -Arch znver5
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet("instrument", "merge", "build")]
    [string]$Mode,

    [string]$Arch = "x86-64-v3"
)

$ErrorActionPreference = 'Stop'

Set-StrictMode -Version Latest

$RepoRoot = Split-Path -Parent $PSScriptRoot
$CargoBin = Join-Path $RepoRoot "target\release-pgo\larp.exe"
$PgoDataDir = "C:\Users\finn\.gemini\antigravity\scratch\pgo-data"
$MergedProfdata = Join-Path $PgoDataDir "merged.profdata"

# --- helpers ---

function Find-Profdata {
    $candidates = @(
        "llvm-profdata",
        "C:\Program Files\LLVM\bin\llvm-profdata.exe",
        "C:\Program Files (x86)\LLVM\bin\llvm-profdata.exe",
        (Join-Path $env:ProgramFiles "LLVM\bin\llvm-profdata.exe")
    )
    foreach ($c in $candidates) {
        if ($c -notmatch '\\') {
            $found = Get-Command $c -ErrorAction SilentlyContinue
            if ($found) { return $found.Source }
        } else {
            if (Test-Path $c) { return $c }
        }
    }
    return $null
}

# --- mode: instrument ---

if ($Mode -eq "instrument") {
    Write-Host "[PGO] Mode: instrument — building larp.exe with -Cprofile-generate" -ForegroundColor Cyan

    if (-not (Test-Path $PgoDataDir)) {
        New-Item -ItemType Directory -Path $PgoDataDir -Force | Out-Null
    }

    Push-Location $RepoRoot

    # Strip inherited RUSTFLAGS so they don't conflict with our explicit
    # instrument flags (launch-funk.ps1 clears LARP_* env; RUSTFLAGS may
    # still come from shell/profile).
    $env:RUSTFLAGS = ""

    $instrumentFlags = @(
        "-C", "profile-generate",
        "-C", "target-cpu=$Arch",
        "-C", "target-feature=+crt-static",
        "-C", "lto=fat",
        "-C", "codegen-units=1"
    )

    try {
        & cargo build --profile release-pgo -p larp `
            --features tracy `
            --no-default-features `
            RUSTFLAGS:($instrumentFlags -join ' ')

        if ($LASTEXITCODE -ne 0) {
            Write-Error "cargo build -Cprofile-generate failed (exit $LASTEXITCODE)"
        }
    }
    finally {
        Pop-Location
    }

    $exePath = Join-Path $RepoRoot $CargoBin
    if (-not (Test-Path $exePath)) {
        Write-Error "Expected binary not found: $exePath"
    }

    Write-Host ""
    Write-Host "[PGO] Instrumented binary ready: $exePath" -ForegroundColor Green
    Write-Host "[PGO] Run your workload now; .profraw files land in: $PgoDataDir" -ForegroundColor Yellow
    Write-Host "[PGO] Then run: .\scripts\build-pgo.ps1 -Mode merge" -ForegroundColor Yellow
    exit 0
}

# --- mode: merge ---

if ($Mode -eq "merge") {
    Write-Host "[PGO] Mode: merge — merging .profraw into merged.profdata" -ForegroundColor Cyan

    $profrawFiles = Get-ChildItem -Path $PgoDataDir -Filter "*.profraw" -ErrorAction SilentlyContinue
    if (-not $profrawFiles -or $profrawFiles.Count -eq 0) {
        Write-Error "No .profraw files found in $PgoDataDir. Run -Mode instrument + workload first."
    }

    Write-Host "[PGO] Found $($profrawFiles.Count) .profraw file(s)" -ForegroundColor DarkGray

    $profdata = Find-Profdata
    if (-not $profdata) {
        Write-Error @"
llvm-profdata not found. Install LLVM tools, then retry:

  winget install LLVM.LLVM          # winget (adds C:\Program Files\LLVM\bin to PATH)
  # OR
  choco install llvm                # Chocolatey

After install, restart the shell and re-run:
  .\scripts\build-pgo.ps1 -Mode merge
"@
    }

    Write-Host "[PGO] Using llvm-profdata: $profdata" -ForegroundColor DarkGray

    Push-Location $RepoRoot
    try {
        & $profdata merge `
            --output $MergedProfdata `
            --compress-all-sections `
            (Get-ChildItem $PgoDataDir -Filter "*.profraw" | ForEach-Object { $_.FullName })

        if ($LASTEXITCODE -ne 0) {
            Write-Error "llvm-profdata merge failed (exit $LASTEXITCODE)"
        }
    }
    finally {
        Pop-Location
    }

    if (-not (Test-Path $MergedProfdata)) {
        Write-Error "Merged profile not created: $MergedProfdata"
    }

    $size = (Get-Item $MergedProfdata).Length
    Write-Host "[PGO] Merged profile written: $MergedProfdata ($([math]::Round($size / 1MB, 2)) MB)" -ForegroundColor Green
    Write-Host "[PGO] Next: .\scripts\build-pgo.ps1 -Mode build [-Arch $Arch]" -ForegroundColor Yellow
    exit 0
}

# --- mode: build ---

if ($Mode -eq "build") {
    Write-Host "[PGO] Mode: build — building larp.exe with -Cprofile-use (CPU: $Arch)" -ForegroundColor Cyan

    if (-not (Test-Path $MergedProfdata)) {
        Write-Error @"
Merged profile not found: $MergedProfdata
Run .\scripts\build-pgo.ps1 -Mode merge first.
"@
    }

    Push-Location $RepoRoot

    $env:RUSTFLAGS = ""

    $pgoFlags = @(
        "-C", "profile-use=$MergedProfdata",
        "-C", "profile-ignore-not-used-functions",
        "-C", "target-cpu=$Arch",
        "-C", "target-feature=+crt-static",
        "-C", "lto=fat",
        "-C", "codegen-units=1"
    )

    try {
        & cargo build --profile release-pgo -p larp `
            --features tracy `
            --no-default-features `
            RUSTFLAGS:($pgoFlags -join ' ')

        if ($LASTEXITCODE -ne 0) {
            Write-Error "cargo build -Cprofile-use failed (exit $LASTEXITCODE)"
        }
    }
    finally {
        Pop-Location
    }

    $exePath = Join-Path $RepoRoot $CargoBin
    if (-not (Test-Path $exePath)) {
        Write-Error "Expected binary not found: $exePath"
    }

    Write-Host ""
    Write-Host "[PGO] Binary built: $exePath" -ForegroundColor Green

    # --- PE import check: zero dynamic CRT imports ---
    Write-Host "[PGO] Verifying zero dynamic CRT imports..." -ForegroundColor Cyan

    if (-not (Get-Command dumpbin -ErrorAction SilentlyContinue)) {
        Write-Warning @"
dumpbin not found on PATH (VS Developer Command Prompt). Skipping PE check.

Verify manually:
  dumpbin /IMPORT "$exePath" | findstr /I "VCRUNTIME MSVCP UCRTBASE msvcrt"
"@
    } else {
        $imports = & dumpbin /IMPORT $exePath 2>$null | Out-String
        $badImports = $imports | Select-String -Pattern "VCRUNTIME|MSVCP|UCRTBASE|msvcrt" -CaseSensitive:$false

        if ($badImports) {
            Write-Error @"
PE import check FAILED — dynamic CRT imports detected in larp.exe:

$($badImports.Line | Out-String)

Expected: zero VCRUNTIME/MSVCP/UCRTBASE/msvcrt imports (static CRT linked).
Check .cargo/config.toml [target.x86_64-pc-windows-msvc] rustflags and RUSTFLAGS.
"@
        } else {
            Write-Host "[PGO] PE import check PASSED — zero dynamic CRT imports" -ForegroundColor Green
        }
    }

    Write-Host ""
    Write-Host "[PGO] PGO build complete. Binary: $exePath" -ForegroundColor Green
    exit 0
}

# --- invalid mode ---

Write-Error "Invalid -Mode '$Mode'. Use: instrument, merge, or build."
