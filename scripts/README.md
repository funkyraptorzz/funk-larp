# FUNK 3 — Quick Start & Installation Guide

Welcome to **FUNK 3** (native PC D3D12 renderer for Grand Theft Auto VI).

## 1. First-Time Setup (3 Steps)

1. **Extract** the zip into a clean folder (e.g. `C:\Games\FUNK 3\`).
2. **Download required runtime DLLs:** Double-click **`SETUP-RUNTIME.cmd`**.
   - Automatically downloads & verifies:
     - **DirectX 12 Agility SDK `1.620.2.0`** into `bin\D3D12\D3D12Core.dll` *(this exact version is required — newer Agility SDK versions will not work)*
     - **AMD FidelityFX SDK 2.4.0** into `bin\fsr\`
     - **NVIDIA DLSS 310.9.16** (SR / RR / FG) into `bin\dlss\`
     - **NVIDIA Streamline SDK 2.14.16** into `bin\streamline\`
   - *(Tip: If you already have FUNK 2 installed, you can also copy its `D3D12`, `dlss`, `fsr`, and `streamline` folders into FUNK 3's `bin\` folder.)*
3. **Launch `funk3-launcher.exe`:**
   - Select your game folder (the folder containing `game_scarlett_master.exe`).
   - On the **Play** tab, click **Native shaders → Build** (runs `bin\shadermaker.exe` to build `bin\render.pack` once).
   - Click **Play**! *(First launch compiles GPU pipelines automatically — ~3–5 minutes once, then subsequent launches are instant.)*

> **Do I need to click "Pre-compile pipelines"?**
> **No** on a fresh install! Just click **Play**. FUNK 3 compiles and caches pipelines automatically as you play. "Pre-compile pipelines" (`COMPILE-ALL.cmd`) is only for re-warming an existing cache after a GPU driver update.

---

## 2. Mods
- Mods are **fully supported**. FUNK 3 automatically loads every `.dll` and `.asi` inside `mods\` (and `bin\mods\`).
- **Weather Evolved v1.2.0** is bundled in `mods\WeatherEvolved.dll` out of the box.
- Use the **Mods** tab in `funk3-launcher.exe` to open the `mods\` folder, toggle individual mods on/off, or toggle the global mod loader.

---

## 3. Optional: NVIDIA DLSS 5 Neural Rendering (NGX Feature 18)
- Place `nvngx_dlssnr.dll` into `bin\dlss\`.
- Enable **Neural Rendering** and choose **Neural Rendering Scale** (`100%` / `75%` / `50%`) in **Launcher → Upscaling** or live in-game via **F10 → Upscaling**.

---

## 4. In-Game Controls
- **`F9` (single press):** Compact FPS + FG FPS bar
- **`F9` (double press):** Full telemetry & frame-time graph
- **`F10`:** FUNK 3 live settings menu (Upscaling, Ray Tracing, Graphics, Enhancements, Controls, etc.)

---

## 5. When Something Goes Wrong
- **`0x887A0005` (GPU Device Removed) on NVIDIA:** Open the **This PC** tab in `funk3-launcher.exe` and click **Raise** on the NVIDIA shader heap warning (or run `FUNK.exe` as Administrator once).
- **Wrong `D3D12Core.dll` version:** Run `SETUP-RUNTIME.cmd -Force` to replace it with Agility SDK **`1.620.2.0`**.
- **Need help?** Click **Zip logs** on the **Play** tab and share the zip in Discord.
