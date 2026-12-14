# Build It Yourself (Step-by-Step Tutorial)

Everything in FUNK is open source (GPL-3.0-or-later). If you prefer not to run prebuilt executables from the Releases page, you can inspect the code and build everything yourself on Windows in about 5 to 10 minutes.

## 1. Install Prerequisites (One-Time Setup)

1. **Git for Windows:** https://git-scm.com/download/win
2. **Visual Studio Build Tools (C++):** Download the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/), open the installer, and check **Desktop development with C++** (make sure the Windows 10/11 SDK and MSVC v143 C++ build tools are selected).
3. **Rust toolchain (`rustup`):** https://rustup.rs/ — run the installer with defaults. This repo pins the exact Rust version in `rust-toolchain.toml`, so `cargo` will automatically download the matching toolchain on your first build.
4. *(Only needed when building the upcoming Funk Launcher UI)* **Node.js LTS** (https://nodejs.org/) and **Microsoft Edge WebView2** (already pre-installed on Windows 11 and updated Windows 10).

Restart PowerShell after installing these so `git`, `cargo`, and MSVC tools are on your `PATH`.

---

## 2. Clone the Repository

Open PowerShell and run:

```powershell
git clone https://github.com/funkyraptorzz/funk-larp.git
cd funk-larp
```

To build a specific release tag (for example `v1.5.5`):

```powershell
git checkout v1.5.5
```

---

## 3. Build `larp.exe`

Choose either a **portable** build (works on any modern AVX2 Intel/AMD CPU — this is what official releases use) or a **native** build (tuned specifically for your own CPU):

```powershell
# Portable x86-64-v3 build (matches official releases):
$env:RUSTFLAGS = '-C target-cpu=x86-64-v3'
cargo build --release --bin larp

# OR native build tuned for your exact CPU:
$env:RUSTFLAGS = '-C target-cpu=native'
cargo build --release --bin larp
```

When it finishes, your freshly compiled binary is at:

```text
target\release\larp.exe
```

*(Optional)* Run the test suite to verify your build:

```powershell
cargo test -p larp-gpu --lib -- --test-threads=1
cargo test -p larp-gpu --test pipeline_sources
```

---

## 4. Assemble Your Playable Folder & Fetch Official Runtime DLLs

1. Create a folder anywhere you like (e.g. `C:\Games\funk-larp\`) with a `bin\` subfolder.
2. Copy your freshly built `target\release\larp.exe` into `C:\Games\funk-larp\bin\larp.exe`.
3. Copy the launcher scripts and config from `scripts\` (`launch-funk.ps1`, `options.funk.ini` renamed to `options.ini`, and the `play-*.cmd` / `setup-runtime.cmd` scripts) into your folder.
4. Copy the compiled shader replacements (`target\shader-replace\*.dxil`, plus `.views` / `.interface` metadata) into `C:\Games\funk-larp\bin\shader-replace\`.
5. Double-click **`setup-runtime.cmd`** to download the official, vendor-signed runtime DLLs directly from Microsoft, AMD, NVIDIA, and GitHub (D3D12 Agility SDK, SDL3, FSR, DLSS — all SHA-256 verified).

---

## 5. Building the Funk Launcher (Coming in Funk 2)

Once the native **Funk Launcher** (Tauri v2 + Rust) lands in the repository under `launcher/`, you will be able to build it from source with:

```powershell
cd launcher
npm install
npm run tauri build
```

This will compile both the Rust backend and the lightweight WebView2 frontend locally with no bundled Chromium and output the standalone executable under `launcher\src-tauri\target\release\`.

---

## 6. Verifying Official Releases

If you download a prebuilt zip from the Releases page instead, you can verify its SHA-256 hash against the published `SHA256SUMS.txt`:

```powershell
Get-FileHash .\funk-larp-v1.5.5-win64.zip -Algorithm SHA256
```
