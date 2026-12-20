//! The runtime libraries a FUNK install needs beside `larp.exe`, downloaded
//! from their publishers, checked against pinned SHA-256 values, and placed
//! atomically. `bin\get-runtime.ps1` (and `setup-runtime.cmd`) stay as they
//! are and install the same versions; this is the same job with progress.
//!
//! Nothing is placed unless its hash matches, and a failed check leaves the
//! file that was there. `nvngx_latewarp.dll` is downloaded and pinned like the
//! rest; a copy the user already has (another version) can still be imported
//! after its Authenticode signature is checked.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use zip::ZipArchive;

const MAX_DOWNLOAD: u64 = 512 * 1024 * 1024;
const MAX_MEMBER: u64 = 192 * 1024 * 1024;

pub struct Member {
    /// The file's path under the package folder.
    pub name: &'static str,
    /// Its path inside the archive (unused for single-file downloads).
    pub in_archive: &'static str,
    pub sha256: &'static str,
}

const fn m(name: &'static str, in_archive: &'static str, sha256: &'static str) -> Member {
    Member {
        name,
        in_archive,
        sha256,
    }
}

pub enum Source {
    Archive { url: &'static str, pin: Option<&'static str> },
    Files { base: &'static str },
}

pub struct Package {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    /// The folder under `bin\`; empty for `bin\` itself.
    pub folder: &'static str,
    pub source: Source,
    pub members: &'static [Member],
    /// Needed to start the game at all.
    pub required: bool,
    /// Large or niche: only installed when asked for by id, never by "Download missing".
    pub on_demand: bool,
}

const DLSS_BASE: &str = "https://raw.githubusercontent.com/NVIDIA/DLSS/v310.9.16/lib/Windows_x86_64/rel";
const FSR_BASE: &str = "https://raw.githubusercontent.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/v2.4.0/Kits/FidelityFX/signedbin";
const NGX_DLSS: &str = "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e";
const NGX_DLSSG: &str = "8d59d49b36410dd6b62fef2503a5871d347415bd85d943fa0848563a95dd50c7";

pub const PACKAGES: &[Package] = &[
    Package {
        id: "agility",
        title: "Direct3D 12 Agility SDK 1.620.2",
        detail: "Microsoft's Direct3D 12 runtime (D3D12Core.dll).",
        folder: "D3D12",
        source: Source::Archive {
            url: "https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg",
            pin: None,
        },
        members: &[m(
            "D3D12Core.dll",
            "build/native/bin/x64/D3D12Core.dll",
            "70a6d47d335b4a15180544c01a35b84474522a369dc582d85fe057313a3aeaa0",
        )],
        required: true,
        on_demand: false,
    },
    Package {
        id: "sdl",
        title: "SDL3 3.4.22",
        detail: "Controller and window support (SDL3.dll).",
        folder: "",
        source: Source::Archive {
            url: "https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22-win32-x64.zip",
            pin: None,
        },
        members: &[m(
            "SDL3.dll",
            "SDL3.dll",
            "6cffcf8abea2d0368ac7685e1e9bdf02a4f8d02bc33f623801f5898de70c9aa1",
        )],
        required: true,
        on_demand: false,
    },
    Package {
        id: "dlss",
        title: "NVIDIA DLSS 310.9.16",
        detail: "DLSS upscaling for GeForce RTX (nvngx_dlss.dll).",
        folder: "dlss",
        source: Source::Files { base: DLSS_BASE },
        members: &[m("nvngx_dlss.dll", "", NGX_DLSS)],
        required: false,
        on_demand: false,
    },
    Package {
        id: "dlss-rr",
        title: "NVIDIA DLSS Ray Reconstruction 310.9.16",
        detail: "Cleaner ray-traced lighting on RTX cards (nvngx_dlssd.dll).",
        folder: "dlss",
        source: Source::Files { base: DLSS_BASE },
        members: &[m(
            "nvngx_dlssd.dll",
            "",
            "b49435ae346f227feafe7bbe937d88277ea0ee7323975ec06488f377fdb46cee",
        )],
        required: false,
        on_demand: false,
    },
    Package {
        id: "dlss-g",
        title: "NVIDIA DLSS Frame Generation 310.9.16",
        detail: "DLSS frame generation (nvngx_dlssg.dll).",
        folder: "dlss",
        source: Source::Files { base: DLSS_BASE },
        members: &[m("nvngx_dlssg.dll", "", NGX_DLSSG)],
        required: false,
        on_demand: false,
    },
    // The same pinned packages as VODKA v0.7.2's launcher.
    Package {
        id: "dlss-int8",
        title: "DLSS INT8 Accelerator 0.4.3-bugfix2",
        detail: "Speeds up DLSS on RTX 20 and 30 series cards (DLSS INT8 acceleration).",
        folder: "dlss-int8",
        source: Source::Archive {
            url: "https://github.com/sdli1995/dlssg_for_sm86/releases/download/0.4.3-bugfix2/dlssg-release-0.4.3-bugfix2-x64.zip",
            pin: Some("032735c063d372d52961ca4583d449fa2f800be74d5d6373da3ee9b574bc0860"),
        },
        members: &[
            // A private name, so Windows only loads it when the engine asks for it.
            m("dlssg_sm86.dll", "version.dll", "898190fe1521027cd6b3a2a881a2558a993be7dbf9c94ec90c6128e36f634a56"),
            m("dlssg_sm86/backend/sm86_backend.dll", "dlssg_sm86/backend/sm86_backend.dll", "2e73ff16db16cf75bd9aecfdbe918520c112db4595572602bab0be311e472fdb"),
            m("dlssg_sm86/kernels/fg_kernels.dll", "dlssg_sm86/kernels/fg_kernels.dll", "1b98a185873edefbfac0fbc2874b1da85289b84c963d340f87c7cc5e7eaff7b3"),
            m("dlssg_sm86/runtime/nvngx_dlssg.dll", "dlssg_sm86/runtime/nvngx_dlssg.dll", "cadee1aa6db3907babdc3285da2aebc4553d92b89c38ba3eae8abd8bba1bea72"),
            m("dlssg_sm86/sr/nvngx_dlss.dll", "dlssg_sm86/sr/nvngx_dlss.dll", "858ccff96360c3098db9264cd6f13d04a027e09b6ce7ad5bbc297570e824b4f2"),
            m("dlssg_sm86/sr/sr_kernels.dll", "dlssg_sm86/sr/sr_kernels.dll", "da77fb2ee39137145545511b68a179c85942b32615ddc615dcc4807a9c48801c"),
            m("dlssg_sm86/rr/nvngx_dlssd.dll", "dlssg_sm86/rr/nvngx_dlssd.dll", "8be37e0da7a04852a84e45315f7d231ca59a3c3c71f6b4ea9680e883966b3cbf"),
            m("dlssg_sm86/rr/rr_kernels.dll", "dlssg_sm86/rr/rr_kernels.dll", "66450c1e516c8341323adb95eb4b872b8165ee6bec0edc0c7919368c94d4cc7a"),
            m("THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt", "4963071aad4988b4b2323a35eb36ae0fbb23faba3d50be03cf0d85313f5206b9"),
        ],
        required: false,
        on_demand: true,
    },
    Package {
        id: "xess",
        title: "Intel XeSS 3.0.2",
        detail: "XeSS upscaling and frame generation (libxess.dll, libxess_fg.dll, libxell.dll).",
        folder: "xess",
        source: Source::Archive {
            url: "https://github.com/intel/xess/releases/download/v3.0.2/XeSS_SDK_3.0.2.zip",
            pin: Some("88b8a373f30e33f3558a77a93e634f11b8132fc3047ea1a8edeead32b8471990"),
        },
        members: &[
            m("libxess.dll", "bin/libxess.dll", "251659dd84a3e84de67c886a4186e01f3eca49b00641906fe38bb6b807e5d5b7"),
            m("libxess_fg.dll", "bin/libxess_fg.dll", "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27"),
            m("libxell.dll", "bin/libxell.dll", "d2030dcd694fda8f2ec7e044b13e6db8f0b56d4ba9113a5efad334e3f3ded8c7"),
            m("LICENSE.txt", "LICENSE.txt", "784be42c39a4a4d03cf85d88e15e59d75828fca773ce45b8dbfffbd7eaf208df"),
        ],
        required: false,
        on_demand: true,
    },
    Package {
        id: "fsr",
        title: "AMD FidelityFX 2.4.0",
        detail: "FSR upscaling and frame generation.",
        folder: "fsr",
        source: Source::Files { base: FSR_BASE },
        members: &[
            m(
                "amd_fidelityfx_loader_dx12.dll",
                "",
                "e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb",
            ),
            m(
                "amd_fidelityfx_upscaler_dx12.dll",
                "",
                "aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace",
            ),
            m(
                "amd_fidelityfx_framegeneration_dx12.dll",
                "",
                "e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6",
            ),
        ],
        required: false,
        on_demand: false,
    },
    Package {
        id: "streamline",
        title: "NVIDIA Streamline 2.14.16",
        detail: "Frame generation, Reflex and PCL through Streamline.",
        folder: "streamline",
        source: Source::Archive {
            url: "https://github.com/NVIDIA-RTX/Streamline/releases/download/v2.14.16/streamline-sdk-v2.14.16.zip",
            pin: Some("32041e51db0cab709a271b72a352281b690c2abbd669a827809401a5dd23956b"),
        },
        // Pins of the members come from the archive that the pin above checks.
        members: &[
            m("sl.interposer.dll", "bin/x64/sl.interposer.dll", "b1d7395aebd7b9722841d64dcf7433680020b6a8e421f851c16d5ba0c2182edf"),
            m("sl.common.dll", "bin/x64/sl.common.dll", "38eea3b4209afc455636ea372b5933d65fcc13becec6c84d101dcfc4d8648f75"),
            m("sl.dlss.dll", "bin/x64/sl.dlss.dll", "18871eea87c90345da97d8109faa81ea7d5840e8d99b51b55b0e46cfa177f84e"),
            m("sl.dlss_g.dll", "bin/x64/sl.dlss_g.dll", "3ed9538df724993bea8a050195a6a78b9c8c8a566d5b05ade477aab3c390e90f"),
            m("sl.reflex.dll", "bin/x64/sl.reflex.dll", "443577e869352436ff7ec8f4d9c90418d3e95368436ce219261e0f4f07a38122"),
            m("sl.pcl.dll", "bin/x64/sl.pcl.dll", "5698c38e722318681f215c9fe68e45b9bedd51378acc699d8eee26e961e57770"),
            m("nvngx_dlss.dll", "bin/x64/nvngx_dlss.dll", NGX_DLSS),
            m("nvngx_dlssg.dll", "bin/x64/nvngx_dlssg.dll", NGX_DLSSG),
        ],
        required: false,
        on_demand: false,
    },
    Package {
        id: "latewarp",
        title: "NVIDIA Reflex 2 Frame Warp 310.7",
        detail: "Needed by Reflex 2 Frame Warp (nvngx_latewarp.dll). NVIDIA only.",
        folder: "dlss",
        source: Source::Files {
            base: "https://github.com/skuza-oss/vodka-runtimes/releases/download/latewarp-310.7",
        },
        members: &[m(
            "nvngx_latewarp.dll",
            "",
            "4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2",
        )],
        required: false,
        on_demand: true,
    },
];

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Every file is there and matches its pin.
    Verified,
    /// Files are there but one differs from the pin (another version, or edited).
    Installed,
    Missing,
}

#[derive(Serialize)]
pub struct Status {
    pub id: &'static str,
    pub title: &'static str,
    pub detail: &'static str,
    pub folder: &'static str,
    pub state: State,
    pub missing: Vec<&'static str>,
    pub mismatched: Vec<&'static str>,
    pub required: bool,
    pub on_demand: bool,
}

#[derive(Clone, Serialize)]
pub struct Progress {
    pub id: &'static str,
    pub message: String,
    pub bytes: u64,
    pub total: Option<u64>,
}

type Report<'a> = &'a mut dyn FnMut(Progress);

fn sha_hex(source: &mut impl Read) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 128 * 1024];
    let mut total = 0u64;
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > MAX_DOWNLOAD {
            return Err(std::io::Error::other("File exceeds the size limit"));
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn verify(actual: &str, expected: &str, what: &str) -> Result<(), String> {
    if expected.len() == 64 && actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!("SHA-256 mismatch for {what}. Expected {expected}, received {actual}"))
    }
}

fn status_of(bin: &Path, p: &Package) -> Status {
    let dir = if p.folder.is_empty() {
        bin.to_path_buf()
    } else {
        bin.join(p.folder)
    };
    let (mut missing, mut mismatched) = (Vec::new(), Vec::new());
    for member in p.members {
        let file = dir.join(member.name);
        if !file.is_file() {
            missing.push(member.name);
        } else if !File::open(&file)
            .and_then(|mut f| sha_hex(&mut f))
            .is_ok_and(|h| h.eq_ignore_ascii_case(member.sha256))
        {
            mismatched.push(member.name);
        }
    }
    Status {
        id: p.id,
        title: p.title,
        detail: p.detail,
        folder: p.folder,
        state: if !missing.is_empty() {
            State::Missing
        } else if !mismatched.is_empty() {
            State::Installed
        } else {
            State::Verified
        },
        missing,
        mismatched,
        required: p.required,
        on_demand: p.on_demand,
    }
}

pub fn list(bin: Option<&Path>) -> Vec<Status> {
    PACKAGES
        .iter()
        .map(|p| match bin {
            Some(bin) => status_of(bin, p),
            None => Status {
                id: p.id,
                title: p.title,
                detail: p.detail,
                folder: p.folder,
                state: State::Missing,
                missing: p.members.iter().map(|m| m.name).collect(),
                mismatched: Vec::new(),
                required: p.required,
                on_demand: p.on_demand,
            },
        })
        .collect()
}

/// A short reason for a failed transfer, without the address or its parameters.
pub(crate) fn net_problem(error: &ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(code) => format!("HTTP error {code}."),
        ureq::Error::Timeout(_) => "Connection timed out.".into(),
        ureq::Error::HostNotFound => "DNS lookup failed.".into(),
        ureq::Error::ConnectionFailed => "Connection failed.".into(),
        e => {
            let text = e.to_string().to_ascii_lowercase();
            if text.contains("certificate") || text.contains("unknownissuer") {
                "Certificate verification failed.".into()
            } else {
                "Network request failed.".into()
            }
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(900)))
        .user_agent("funk-launcher")
        .build()
        .into()
}

/// A temporary file in `dir` that removes itself unless it is renamed away.
struct Part(PathBuf);

impl Part {
    fn new(dir: &Path, tag: &str) -> std::io::Result<(Part, File)> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = dir.join(format!(".{tag}.{}.{n}.part", std::process::id()));
        let file = fs::OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        Ok((Part(path), file))
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn download(
    agent: &ureq::Agent,
    package: &Package,
    dir: &Path,
    url: &str,
    label: &str,
    report: Report,
) -> Result<(Part, File), String> {
    let fail = |e: &ureq::Error| format!("Could not download {}. {}", package.title, net_problem(e));
    let mut response = agent.get(url).call().map_err(|e| fail(&e))?;
    let total = response.body().content_length();
    if total.is_some_and(|t| t > MAX_DOWNLOAD) {
        return Err(format!("{label} exceeds the download size limit"));
    }
    let (part, mut file) = Part::new(dir, "dl").map_err(|e| e.to_string())?;
    let mut reader = response.body_mut().with_config().limit(MAX_DOWNLOAD + 1).reader();
    let mut buffer = vec![0u8; 128 * 1024];
    let (mut bytes, mut last) = (0u64, Instant::now());
    let send = |report: Report, bytes| {
        report(Progress {
            id: package.id,
            message: label.to_owned(),
            bytes,
            total,
        })
    };
    send(report, 0);
    loop {
        let n = reader
            .read(&mut buffer)
            .map_err(|_| format!("Could not download {}. Connection lost.", package.title))?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        if bytes > MAX_DOWNLOAD {
            return Err(format!("{label} exceeds the download size limit"));
        }
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        if last.elapsed() >= Duration::from_millis(100) {
            send(report, bytes);
            last = Instant::now();
        }
    }
    send(report, bytes);
    file.flush().map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    Ok((part, file))
}

/// Copies `source` into a temporary file beside the target and checks it.
fn stage(source: &mut impl Read, dir: &Path, member: &Member) -> Result<Part, String> {
    let (part, mut out) = Part::new(dir, "stage").map_err(|e| e.to_string())?;
    let bytes = std::io::copy(&mut source.take(MAX_MEMBER + 1), &mut out).map_err(|e| e.to_string())?;
    if bytes > MAX_MEMBER {
        return Err(format!("{} exceeds the file size limit", member.name));
    }
    out.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    verify(&sha_hex(&mut out).map_err(|e| e.to_string())?, member.sha256, member.name)?;
    out.sync_all().map_err(|e| e.to_string())?;
    Ok(part)
}

type Staged<'a> = Vec<(&'a Member, Part)>;

fn extract<'a>(
    mut archive: File,
    dir: &Path,
    members: &'a [Member],
    pin: Option<&str>,
) -> Result<Staged<'a>, String> {
    if let Some(pin) = pin {
        verify(&sha_hex(&mut archive).map_err(|e| e.to_string())?, pin, "the runtime archive")?;
        archive.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    }
    let mut zip = ZipArchive::new(archive).map_err(|e| format!("Opening the runtime archive: {e}"))?;
    members
        .iter()
        .map(|member| {
            let mut entry = zip
                .by_name(member.in_archive)
                .map_err(|_| format!("{} is not in the runtime archive", member.in_archive))?;
            Ok((member, stage(&mut entry, dir, member)?))
        })
        .collect()
}

fn commit(dir: &Path, staged: Staged<'_>) -> Result<(), String> {
    for (member, part) in staged {
        let destination = dir.join(member.name);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::rename(&part.0, &destination).map_err(|e| {
            format!("Installing {}: {e}. Close the game and try again.", destination.display())
        })?;
    }
    Ok(())
}

fn dir_of(bin: &Path, p: &Package) -> PathBuf {
    if p.folder.is_empty() {
        bin.to_path_buf()
    } else {
        bin.join(p.folder)
    }
}

fn install_one(agent: &ureq::Agent, bin: &Path, p: &Package, now: &Status, report: Report) -> Result<(), String> {
    let dir = dir_of(bin, p);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let staged: Staged<'_> = match &p.source {
        Source::Archive { url, pin } => {
            let (part, file) = download(agent, p, &dir, url, "Downloading the official archive", report)?;
            report(Progress {
                id: p.id,
                message: "Verifying archive files".into(),
                bytes: 0,
                total: None,
            });
            let staged = extract(file, &dir, p.members, *pin)?;
            drop(part);
            staged
        }
        Source::Files { base } => {
            let mut staged = Vec::new();
            for member in p
                .members
                .iter()
                .filter(|m| now.missing.contains(&m.name) || now.mismatched.contains(&m.name))
            {
                let (part, mut file) = download(agent, p, &dir, &format!("{base}/{}", member.name), member.name, report)?;
                staged.push((member, stage(&mut file, &dir, member)?));
                drop(part);
            }
            staged
        }
    };
    report(Progress {
        id: p.id,
        message: "Installing verified files".into(),
        bytes: 0,
        total: None,
    });
    commit(&dir, staged)
}

/// Installs one package (`Some(id)`), or every downloadable one that has no
/// file yet (`None`). Returns what failed, one line each.
pub fn install(bin: &Path, id: Option<&str>, report: Report) -> Result<(), String> {
    if crate::process::game_running() {
        return Err("Close the game first: its runtime files are in use.".into());
    }
    let agent = agent();
    if let Some(id) = id {
        let p = PACKAGES.iter().find(|p| p.id == id).ok_or("Unknown runtime package")?;
        let now = status_of(bin, p);
        if now.state != State::Verified {
            install_one(&agent, bin, p, &now, report)?;
        }
        return Ok(());
    }
    let mut errors = Vec::new();
    for p in PACKAGES.iter().filter(|p| !p.on_demand) {
        let now = status_of(bin, p);
        if now.state == State::Missing
            && let Err(e) = install_one(&agent, bin, p, &now, report)
        {
            errors.push(format!("{}: {e}", p.title));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// Installs verified files from a file or archive the user already has.
pub fn import(bin: &Path, id: &str, files: &[PathBuf], report: Report) -> Result<(), String> {
    if crate::process::game_running() {
        return Err("Close the game first: its runtime files are in use.".into());
    }
    let p = PACKAGES.iter().find(|p| p.id == id).ok_or("Unknown runtime package")?;
    if files.is_empty() {
        return Err("Choose at least one runtime file".into());
    }
    let dir = dir_of(bin, p);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut staged: Staged<'_> = Vec::new();
    for file in files {
        let shown = file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        report(Progress {
            id: p.id,
            message: format!("Verifying {shown}"),
            bytes: 0,
            total: None,
        });
        let mut source = File::open(file).map_err(|e| format!("Opening {shown}: {e}"))?;
        let actual = sha_hex(&mut source).map_err(|e| e.to_string())?;
        source.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        if let Some(member) = p.members.iter().find(|m| actual.eq_ignore_ascii_case(m.sha256)) {
            staged.push((member, stage(&mut source, &dir, member)?));
        } else if let Source::Archive { pin, .. } = &p.source {
            staged.extend(
                extract(source, &dir, p.members, *pin)
                    .map_err(|e| format!("{shown} is not a verified file or archive for {}: {e}", p.title))?,
            );
        } else {
            return Err(format!("SHA-256 mismatch: {shown} does not match a file for {}", p.title));
        }
    }
    commit(&dir, staged)
}

/// Whether `file` carries a valid Authenticode signature from a subject that
/// contains `signer`. The signature is Windows' own check (WinVerifyTrust, no
/// PowerShell); the signer's subject is read from the embedded PKCS#7
/// certificate with the CryptoAPI.
#[cfg(windows)]
fn signed_by(file: &Path, signer: &str) -> Result<bool, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Security::Cryptography::{
        CertCloseStore, CertFindCertificateInStore, CertFreeCertificateContext,
        CertGetNameStringW, CryptMsgClose, CryptMsgGetParam, CryptQueryObject, CERT_FIND_SUBJECT_CERT,
        CERT_INFO, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
        CERT_QUERY_CONTENT_TYPE, CERT_QUERY_ENCODING_TYPE, CERT_QUERY_FORMAT_FLAG_BINARY,
        CERT_QUERY_FORMAT_TYPE, CERT_QUERY_OBJECT_FILE, CMSG_SIGNER_INFO, CMSG_SIGNER_INFO_PARAM,
        HCERTSTORE,
    };
    use windows::Win32::Security::WinTrust::{
        WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
        WINTRUST_FILE_INFO, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
        WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    };

    let wide: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();

    // 1. WinVerifyTrust: the signature itself must be valid.
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        ..WINTRUST_FILE_INFO::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file_info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..WINTRUST_DATA::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: `file_info` and `data` are the shapes WinVerifyTrust expects and
    // outlive the call; the null hwnd means "no UI".
    let status = unsafe {
        WinVerifyTrust(
            HWND(std::ptr::null_mut()),
            &mut action as *mut GUID,
            &mut data as *mut _ as *mut core::ffi::c_void,
        )
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: CLOSE releases what VERIFY allocated, with the same pointers.
    unsafe {
        let _ = WinVerifyTrust(
            HWND(std::ptr::null_mut()),
            &mut action as *mut GUID,
            &mut data as *mut _ as *mut core::ffi::c_void,
        );
    }
    if status != 0 {
        return Ok(false);
    }

    // 2. The signer's subject, from the embedded PKCS#7 certificate.
    let mut encoding = CERT_QUERY_ENCODING_TYPE(0);
    let mut content = CERT_QUERY_CONTENT_TYPE(0);
    let mut format = CERT_QUERY_FORMAT_TYPE(0);
    let mut store = HCERTSTORE(std::ptr::null_mut());
    let mut msg: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `wide` is NUL-terminated and every out-pointer is valid.
    let opened = unsafe {
        CryptQueryObject(
            CERT_QUERY_OBJECT_FILE,
            wide.as_ptr() as *const core::ffi::c_void,
            CERT_QUERY_CONTENT_FLAG_PKCS7_SIGNED_EMBED,
            CERT_QUERY_FORMAT_FLAG_BINARY,
            0,
            Some(&mut encoding),
            Some(&mut content),
            Some(&mut format),
            Some(&mut store),
            Some(&mut msg),
            None,
        )
    };
    let subject = if opened.is_ok() {
        let mut signer_info = CMSG_SIGNER_INFO::default();
        let mut size = std::mem::size_of::<CMSG_SIGNER_INFO>() as u32;
        let ok = unsafe {
            CryptMsgGetParam(
                msg,
                CMSG_SIGNER_INFO_PARAM,
                0,
                Some(&mut signer_info as *mut _ as *mut core::ffi::c_void),
                &mut size,
            )
        };
        let subject = if ok.is_ok() {
            let cert_info = CERT_INFO {
                Issuer: signer_info.Issuer,
                SerialNumber: signer_info.SerialNumber,
                ..CERT_INFO::default()
            };
            // SAFETY: `store` is an open store; `cert_info` matches the find type.
            let cert = unsafe {
                CertFindCertificateInStore(
                    store,
                    encoding,
                    0,
                    CERT_FIND_SUBJECT_CERT,
                    Some(&cert_info as *const _ as *const core::ffi::c_void),
                    None,
                )
            };
            let name = if cert.is_null() {
                None
            } else {
                // SAFETY: `cert` is a valid context; a None buffer asks for the length.
                let len = unsafe { CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, None) };
                let name = if len > 1 {
                    let mut buf = vec![0u16; len as usize];
                    // SAFETY: `buf` holds `len` u16s.
                    let written = unsafe {
                        CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf))
                    };
                    let n = written.saturating_sub(1) as usize;
                    Some(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
                } else {
                    None
                };
                // SAFETY: `cert` came from CertFindCertificateInStore and is ours to free.
                let _ = unsafe { CertFreeCertificateContext(Some(cert)) };
                name
            };
            name
        } else {
            None
        };
        subject
    } else {
        None
    };
    // SAFETY: `msg` and `store` were opened by CryptQueryObject and are ours.
    unsafe {
        if !msg.is_null() {
            let _ = CryptMsgClose(Some(msg as *const core::ffi::c_void));
        }
        if !store.0.is_null() {
            let _ = CertCloseStore(Some(store), 0);
        }
    }
    Ok(subject.is_some_and(|name| {
        name.to_ascii_lowercase().contains(&signer.to_ascii_lowercase())
    }))
}

#[cfg(not(windows))]
fn signed_by(_file: &Path, _signer: &str) -> Result<bool, String> {
    Ok(false)
}

/// Puts `nvngx_latewarp.dll` into `bin\dlss` from a file the user chose, after
/// checking that it is a Windows library signed by NVIDIA. Unlike the pinned
/// download, any NVIDIA-signed version is accepted (it then shows as present
/// but different). Returns its SHA-256.
pub fn import_latewarp(bin: &Path, file: &Path, report: Report) -> Result<String, String> {
    if crate::process::game_running() {
        return Err("Close the game first: its runtime files are in use.".into());
    }
    let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if !name.eq_ignore_ascii_case("nvngx_latewarp.dll") {
        return Err("Choose the file named nvngx_latewarp.dll".into());
    }
    let meta = fs::metadata(file).map_err(|e| format!("Cannot read the file: {e}"))?;
    if !meta.is_file() || meta.len() < 1024 || meta.len() > MAX_MEMBER {
        return Err("That file is not a usable library".into());
    }
    let mut source = File::open(file).map_err(|e| e.to_string())?;
    let mut head = [0u8; 2];
    source.read_exact(&mut head).map_err(|e| e.to_string())?;
    if &head != b"MZ" {
        return Err("That is not a Windows library".into());
    }
    report(Progress {
        id: "latewarp",
        message: "Checking the signature".into(),
        bytes: 0,
        total: None,
    });
    if !signed_by(file, "NVIDIA")? {
        return Err("The file is not signed by NVIDIA, or its signature is not valid. It was not installed.".into());
    }
    source.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let hash = sha_hex(&mut source).map_err(|e| e.to_string())?;
    source.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let dir = bin.join("dlss");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (part, mut out) = Part::new(&dir, "latewarp").map_err(|e| e.to_string())?;
    std::io::copy(&mut source, &mut out).map_err(|e| e.to_string())?;
    out.sync_all().map_err(|e| e.to_string())?;
    drop(out);
    fs::rename(&part.0, dir.join("nvngx_latewarp.dll"))
        .map_err(|e| format!("Installing nvngx_latewarp.dll: {e}. Close the game and try again."))?;
    Ok(hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn every_pin_is_a_sha256_and_ids_are_unique() {
        let mut ids: Vec<_> = PACKAGES.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PACKAGES.len());
        for p in PACKAGES {
            for member in p.members {
                assert!(
                    member.sha256.len() == 64 && member.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{} has no pin",
                    member.name
                );
                if !matches!(p.source, Source::Files { .. }) {
                    assert!(!member.in_archive.is_empty(), "{}", member.name);
                }
            }
            match &p.source {
                Source::Archive { url, .. } => assert!(url.starts_with("https://")),
                Source::Files { base } => assert!(base.starts_with("https://") && !base.ends_with('/')),
            }
        }
    }

    #[test]
    fn the_folders_match_what_the_preflight_and_the_script_look_for() {
        let by_id = |id| PACKAGES.iter().find(|p| p.id == id).unwrap();
        assert_eq!((by_id("agility").folder, by_id("agility").members[0].name), ("D3D12", "D3D12Core.dll"));
        assert_eq!((by_id("sdl").folder, by_id("sdl").members[0].name), ("", "SDL3.dll"));
        assert_eq!(by_id("streamline").folder, "streamline");
        assert!(by_id("streamline").members.iter().any(|m| m.name == "sl.interposer.dll"));
        assert_eq!((by_id("latewarp").folder, by_id("latewarp").members[0].name), ("dlss", "nvngx_latewarp.dll"));
        assert_eq!(by_id("fsr").folder, "fsr");
        // The settings callouts install these by id; "Download missing" leaves them.
        assert_eq!((by_id("xess").folder, by_id("xess").members[0].name), ("xess", "libxess.dll"));
        assert_eq!(by_id("dlss-int8").folder, "dlss-int8");
        assert_eq!(by_id("dlss-rr").members[0].name, "nvngx_dlssd.dll");
        let on_demand: Vec<_> = PACKAGES.iter().filter(|p| p.on_demand).map(|p| p.id).collect();
        assert_eq!(on_demand, ["dlss-int8", "xess", "latewarp"]);
    }

    #[test]
    fn a_staged_file_must_match_and_a_bad_one_leaves_the_old_file() {
        let tmp = TempDir::new("rt-stage");
        let old = tmp.path().join("sample.dll");
        fs::write(&old, "original").unwrap();
        let bad = m("sample.dll", "", NGX_DLSS);
        match stage(&mut "modified".as_bytes(), tmp.path(), &bad) {
            Err(e) => assert!(e.contains("mismatch")),
            Ok(_) => panic!("a wrong hash must be refused"),
        }
        assert_eq!(fs::read_to_string(&old).unwrap(), "original");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1, "the temporary file is removed");
        let good = m("sample.dll", "", ABC);
        let part = stage(&mut "abc".as_bytes(), tmp.path(), &good).unwrap();
        commit(tmp.path(), vec![(&good, part)]).unwrap();
        assert_eq!(fs::read_to_string(&old).unwrap(), "abc");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn commit_creates_nested_folders() {
        let tmp = TempDir::new("rt-nested");
        let member = m("a/b/c.dll", "", ABC);
        let part = stage(&mut "abc".as_bytes(), tmp.path(), &member).unwrap();
        commit(tmp.path(), vec![(&member, part)]).unwrap();
        assert_eq!(fs::read(tmp.path().join("a/b/c.dll")).unwrap(), b"abc");
    }

    #[test]
    fn status_tells_missing_from_changed_from_verified() {
        let tmp = TempDir::new("rt-status");
        let bin = tmp.path();
        let find = |list: &[Status], id: &str| list.iter().position(|s| s.id == id).unwrap();
        let none = list(Some(bin));
        assert!(none.iter().all(|s| s.state == State::Missing));
        fs::create_dir_all(bin.join("D3D12")).unwrap();
        fs::write(bin.join("D3D12/D3D12Core.dll"), "something else").unwrap();
        fs::write(bin.join("SDL3.dll"), "something else").unwrap();
        let changed = list(Some(bin));
        assert_eq!(changed[find(&changed, "agility")].state, State::Installed);
        assert_eq!(changed[find(&changed, "agility")].mismatched, ["D3D12Core.dll"]);
        // Frame Warp is pinned now: a different copy is present but not verified.
        fs::create_dir_all(bin.join("dlss")).unwrap();
        fs::write(bin.join("dlss/nvngx_latewarp.dll"), "x").unwrap();
        let other = list(Some(bin));
        let late = &other[find(&other, "latewarp")];
        assert_eq!(late.state, State::Installed);
        assert_eq!(late.mismatched, ["nvngx_latewarp.dll"]);
        assert!(list(None).iter().all(|s| s.state == State::Missing));
    }

    #[test]
    fn importing_accepts_only_files_that_match_a_pin() {
        let tmp = TempDir::new("rt-import");
        let src = tmp.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let wrong = src.join("nvngx_dlss.dll");
        fs::write(&wrong, "not the real library").unwrap();
        let bin = tmp.path().join("bin");
        let r = import(&bin, "dlss", &[wrong], &mut |_| {});
        assert!(r.unwrap_err().contains("mismatch"));
        assert!(!bin.join("dlss/nvngx_dlss.dll").exists());
        assert!(import(&bin, "nope", &[], &mut |_| {}).is_err());
        let late = src.join("nvngx_latewarp.dll");
        fs::write(&late, "not the pinned library").unwrap();
        assert!(import(&bin, "latewarp", &[late], &mut |_| {}).unwrap_err().contains("mismatch"));
        assert!(!bin.join("dlss/nvngx_latewarp.dll").exists());
    }

    #[test]
    fn the_late_warp_import_refuses_other_files_before_any_check() {
        let tmp = TempDir::new("rt-late");
        let other = tmp.path().join("other.dll");
        fs::write(&other, vec![b'M'; 4096]).unwrap();
        assert!(import_latewarp(tmp.path(), &other, &mut |_| {}).unwrap_err().contains("named"));
        let not_pe = tmp.path().join("nvngx_latewarp.dll");
        fs::write(&not_pe, vec![b'x'; 4096]).unwrap();
        assert!(import_latewarp(tmp.path(), &not_pe, &mut |_| {}).unwrap_err().contains("Windows library"));
        let tiny = tmp.path().join("t").join("nvngx_latewarp.dll");
        fs::create_dir_all(tiny.parent().unwrap()).unwrap();
        fs::write(&tiny, "MZ").unwrap();
        assert!(import_latewarp(tmp.path(), &tiny, &mut |_| {}).is_err());
        assert!(!tmp.path().join("dlss").exists());
    }

    #[test]
    fn network_failures_are_explained_without_an_address() {
        assert_eq!(net_problem(&ureq::Error::StatusCode(404)), "HTTP error 404.");
        assert_eq!(net_problem(&ureq::Error::HostNotFound), "DNS lookup failed.");
        assert_eq!(net_problem(&ureq::Error::ConnectionFailed), "Connection failed.");
    }

    #[test]
    fn a_pinned_archive_with_the_wrong_hash_is_refused() {
        use zip::write::SimpleFileOptions;
        let tmp = TempDir::new("rt-zip");
        let path = tmp.path().join("a.zip");
        {
            let mut z = zip::ZipWriter::new(File::create(&path).unwrap());
            z.start_file("x/SDL3.dll", SimpleFileOptions::default()).unwrap();
            z.write_all(b"abc").unwrap();
            z.finish().unwrap();
        }
        let member = [m("SDL3.dll", "x/SDL3.dll", ABC)];
        let ok = extract(File::open(&path).unwrap(), tmp.path(), &member, None).unwrap();
        assert_eq!(ok.len(), 1);
        drop(ok);
        let pinned = extract(File::open(&path).unwrap(), tmp.path(), &member, Some(NGX_DLSS));
        assert!(pinned.err().unwrap().contains("the runtime archive"));
        let missing = [m("SDL3.dll", "x/none.dll", ABC)];
        assert!(extract(File::open(&path).unwrap(), tmp.path(), &missing, None).is_err());
    }
}
