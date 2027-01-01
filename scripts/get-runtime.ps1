# Downloads official, Authenticode & SHA-256-verified runtime DLLs for FUNK 3 (bin\FUNK.exe).
#
#   bin\D3D12\D3D12Core.dll, d3d12SDKLayers.dll    -- Microsoft Agility SDK 1.620.2 (REQUIRED version; newer versions break!)
#   bin\fsr\amd_fidelityfx_*_dx12.dll              -- AMD FidelityFX SDK 2.4.0 (signed + SHA-256 pinned)
#   bin\dlss\nvngx_dlss{,d,g}.dll                  -- NVIDIA DLSS SDK 310.9.16 (signed + SHA-256 pinned)
#   bin\streamline\sl.*.dll + nvngx_dlss{,g}.dll   -- NVIDIA Streamline SDK 2.14.16 (signed by NVIDIA)
param(
    [string]$Target = '',
    [string]$AgilityVersion = '1.620.2',
    [string]$StreamlineVersion = '2.14.16',
    [string]$Cache = (Join-Path $(if ($env:LARP_CACHE_DIR) { $env:LARP_CACHE_DIR } else { Join-Path $env:LOCALAPPDATA 'Hustler\cache' }) 'downloads'),
    [switch]$Force,
    [switch]$NoFsr,
    [switch]$NoDlss,
    [switch]$NoStreamline
)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

if (-not $Target) {
    $Target = $PSScriptRoot
}
if (Get-Process FUNK -ErrorAction SilentlyContinue) {
    throw 'FUNK.exe is running: close the game first (its DLLs are in use)'
}
New-Item -ItemType Directory -Force $Cache | Out-Null
New-Item -ItemType Directory -Force $Target | Out-Null

function Get-Download([string]$Url, [string]$Name) {
    $file = Join-Path $Cache $Name
    if ($Force -or -not (Test-Path $file)) {
        Write-Host "download  $Url"
        $part = "$file.part"
        New-Item -ItemType Directory -Force (Split-Path $file -Parent) | Out-Null
        Invoke-WebRequest -Uri $Url -OutFile $part -UseBasicParsing
        Move-Item -Force $part $file
    } else {
        Write-Host "cached    $file"
    }
    $file
}

function Expand-Entry([string]$Zip, [string]$Entry, [string]$Dest) {
    $archive = [IO.Compression.ZipFile]::OpenRead($Zip)
    try {
        $e = $archive.Entries | Where-Object { $_.FullName -eq $Entry } | Select-Object -First 1
        if (-not $e) { throw "$Zip has no $Entry" }
        New-Item -ItemType Directory -Force (Split-Path $Dest -Parent) | Out-Null
        [IO.Compression.ZipFileExtensions]::ExtractToFile($e, $Dest, $true)
    } finally { $archive.Dispose() }
}

# --- DirectX 12 Agility SDK 1.620.2 (strictly pinned) -----------------------
$d3d12 = Join-Path $Target 'D3D12'
$core = Join-Path $d3d12 'D3D12Core.dll'
$have = if (Test-Path $core) { (Get-Item $core).VersionInfo.FileVersion } else { '' }
if ($Force -or -not $have.StartsWith('1.620.2')) {
    $pkg = Get-Download "https://www.nuget.org/api/v2/package/Microsoft.Direct3D.D3D12/$AgilityVersion" "Microsoft.Direct3D.D3D12.$AgilityVersion.nupkg"
    foreach ($f in 'D3D12Core.dll', 'd3d12SDKLayers.dll') {
        Expand-Entry $pkg "build/native/bin/x64/$f" (Join-Path $d3d12 $f)
    }
} else {
    Write-Host "present   $core ($have)"
}
foreach ($f in 'D3D12Core.dll', 'd3d12SDKLayers.dll') {
    $p = Join-Path $d3d12 $f
    $v = (Get-Item $p).VersionInfo.FileVersion
    if (-not $v.StartsWith('1.620.2')) { throw "$p is $v, expected 1.620.2.x (newer Agility SDK versions break FUNK 3)" }
    $sig = Get-AuthenticodeSignature $p
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
        throw "$p is not signed by Microsoft ($($sig.Status))"
    }
}
Write-Host "D3D12     $d3d12 (Agility SDK $((Get-Item $core).VersionInfo.FileVersion), signed by Microsoft)"

# --- FSR & DLSS (SHA-256 pinned + Authenticode verified) --------------------
function Install-Pinned([string]$Label, [string]$BaseUrl, [string]$CacheName, [hashtable]$Files, [string]$Dest, [string]$Signer) {
    New-Item -ItemType Directory -Force $Dest | Out-Null
    foreach ($f in $Files.Keys | Sort-Object) {
        $p = Join-Path $Dest $f
        if (-not $Force -and (Test-Path $p) -and (Get-FileHash $p -Algorithm SHA256).Hash -eq $Files[$f]) {
            Write-Host "present   $p"
            continue
        }
        $cached = Get-Download "$BaseUrl/$f" "$CacheName\$f"
        if ((Get-FileHash $cached -Algorithm SHA256).Hash -ne $Files[$f]) {
            Remove-Item $cached
            throw "$BaseUrl/$f SHA-256 mismatch: removed from cache"
        }
        Copy-Item -Force $cached $p
    }
    foreach ($f in $Files.Keys) {
        $p = Join-Path $Dest $f
        if ((Get-FileHash $p -Algorithm SHA256).Hash -ne $Files[$f]) { throw "$p SHA-256 mismatch" }
        $sig = Get-AuthenticodeSignature $p
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch $Signer) { throw "$p is not signed by $Signer ($($sig.Status))" }
    }
    Write-Host ("{0,-9} {1} (SHA-256 pinned, signed by {2})" -f $Label, $Dest, $Signer)
}
New-Item -ItemType Directory -Force (Join-Path $Cache 'fsr-2.4.0'), (Join-Path $Cache 'dlss-310.9.16') | Out-Null

$fsrDir = Join-Path $Target 'fsr'
if (-not $NoFsr) {
    Install-Pinned 'FSR' 'https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/v2.4.0/Kits/FidelityFX/signedbin' 'fsr-2.4.0' @{
        'amd_fidelityfx_loader_dx12.dll'          = 'E2191D3C0828BE45EB8AFFD4E3EC0378F2293ADC345B772A7170EDCF3B021ECB'
        'amd_fidelityfx_upscaler_dx12.dll'        = 'AAD4FCCCCB29084A655F9A4F9F613BD22C8C03FB4A0F8840148CC6543B4CCACE'
        'amd_fidelityfx_framegeneration_dx12.dll' = 'E6843252F58B0341A0D80F6A20BC0D840643EE95BC48C22CAC08745344577BB6'
    } $fsrDir 'Advanced Micro Devices'
}

$dlssDir = Join-Path $Target 'dlss'
if (-not $NoDlss) {
    Install-Pinned 'DLSS' 'https://raw.githubusercontent.com/NVIDIA/DLSS/v310.9.16/lib/Windows_x86_64/rel' 'dlss-310.9.16' @{
        'nvngx_dlss.dll'  = 'D00B5B0AB29C3CA101B70C3A5ECB3A01B7EF33766A3383A28A18623083E6123E'
        'nvngx_dlssd.dll' = 'B49435AE346F227FEAFE7BBE937D88277EA0EE7323975EC06488F377FDB46CEE'
        'nvngx_dlssg.dll' = '8D59D49B36410DD6B62FEF2503A5871D347415BD85D943FA0848563A95DD50C7'
    } $dlssDir 'NVIDIA Corporation'
}

# --- NVIDIA Streamline SDK (for Streamline DLSS-G / Reflex / PCL) -----------
if (-not $NoDlss -and -not $NoStreamline) {
    $slDir = Join-Path $Target 'streamline'
    New-Item -ItemType Directory -Force $slDir | Out-Null
    $slDlls = @('sl.interposer.dll', 'sl.common.dll', 'sl.dlss.dll', 'sl.dlss_g.dll', 'sl.reflex.dll', 'sl.pcl.dll')
    $slNeed = $Force
    if (-not $slNeed) {
        foreach ($f in $slDlls) {
            if (-not (Test-Path (Join-Path $slDir $f))) { $slNeed = $true; break }
        }
    }
    if ($slNeed) {
        $slZip = Get-Download "https://github.com/NVIDIA-RTX/Streamline/releases/download/v$StreamlineVersion/streamline-sdk-v$StreamlineVersion.zip" "streamline-sdk-v$StreamlineVersion.zip"
        $archive = [IO.Compression.ZipFile]::OpenRead($slZip)
        try {
            foreach ($f in $slDlls) {
                $e = $archive.Entries | Where-Object {
                    ($_.FullName -eq "bin/x64/$f" -or $_.FullName -like "*/bin/x64/$f") -and $_.FullName -notlike '*development*'
                } | Select-Object -First 1
                if (-not $e) { throw "$slZip has no bin/x64/$f" }
                [IO.Compression.ZipFileExtensions]::ExtractToFile($e, (Join-Path $slDir $f), $true)
            }
            $lic = $archive.Entries | Where-Object { $_.FullName -eq 'license.txt' -or $_.FullName -like '*/license.txt' } | Select-Object -First 1
            if ($lic) { [IO.Compression.ZipFileExtensions]::ExtractToFile($lic, (Join-Path $slDir 'license.txt'), $true) }
        } finally { $archive.Dispose() }
    } else {
        Write-Host "present   $slDir (Streamline $StreamlineVersion)"
    }
    foreach ($f in 'nvngx_dlss.dll', 'nvngx_dlssg.dll') {
        $src = Join-Path $dlssDir $f
        $dst = Join-Path $slDir $f
        if ((Test-Path $src) -and ($Force -or -not (Test-Path $dst))) {
            Copy-Item -Force $src $dst
        }
    }
    foreach ($f in ($slDlls + @('nvngx_dlss.dll', 'nvngx_dlssg.dll'))) {
        $p = Join-Path $slDir $f
        if (-not (Test-Path $p)) { throw "Missing $p after Streamline setup" }
        $sig = Get-AuthenticodeSignature $p
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'NVIDIA Corporation') {
            throw "$p is not signed by NVIDIA Corporation ($($sig.Status))"
        }
    }
    Write-Host "Streamline $slDir (SDK $StreamlineVersion, signed by NVIDIA Corporation)"
}

Write-Host ''
Write-Host 'FUNK 3 runtime setup complete!' -ForegroundColor Green
Write-Host 'Next: run funk3-launcher.exe -> pick your game folder -> Build Native Shaders -> Play.' -ForegroundColor Cyan
