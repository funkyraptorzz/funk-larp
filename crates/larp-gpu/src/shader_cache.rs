//! Translated shaders kept on disk (decision 0003): under the configured
//! cache folder, keyed by the container's content, by the translator
//! that translated it (the BLAKE3 of its sources and settings, [`build`]),
//! and by the rules by hash that apply to the container's program
//! (`larp_shader::emit::rules_for`), so a changed translator never serves
//! an old translation, one that did not change keeps its translations
//! through a rebuild, and a rule by hash edited, added or removed translates
//! again only the programs it applies to. Entries go through
//! `larp-pipeline`'s content-addressed cache, which writes them
//! atomically; an entry that does not read back is translated again.
//!
//! The entry is our own encoding of [`HostShader`]: a field added to it
//! must be added to `encode` and `decode` too (entries of older builds
//! are ignored anyway).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use larp_pipeline::{Cache, CacheKey, Converter};
use larp_shader::emit::{DirectConstant, HostShader, StaticSampler, UserData};
use larp_shader::resource::RootIndexedView;
use larp_shader::{Container, HwStage, NativeProgram, RootType};

static CACHE: OnceLock<Cache> = OnceLock::new();
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

/// Keeps translated shaders in `dir` from now on.
pub fn use_shader_cache(dir: PathBuf) {
    match Cache::open(dir) {
        Ok(cache) => {
            let _ = CACHE.set(cache);
        }
        Err(e) => tracing::warn!(error = %e, "shader cache: cannot be opened, every shader is translated afresh"),
    }
}

/// Shaders found in the cache and translated since the start.
pub(crate) fn counts() -> (u64, u64) {
    (HITS.load(Ordering::Relaxed), MISSES.load(Ordering::Relaxed))
}

/// What identifies this translator: the BLAKE3 of its sources
/// (`larp_shader::sources`: the rules by hash are not among them, each
/// program's key takes its own, [`cached`]), of this file (the entries' encoding), of
/// and of the translation settings it runs with (the loop limit, the view heap's null slot and the
/// end of the title's slots there, the clean-up passes, and every
/// `LARP_` switch a translation reads, `larp_shader::SWITCHES`).
fn build() -> &'static [u8; 32] {
    static BUILD: OnceLock<[u8; 32]> = OnceLock::new();
    BUILD.get_or_init(|| {
        let limit = larp_shader::emit::loop_limit();
        if limit != larp_shader::emit::DEFAULT_LOOP_LIMIT {
            tracing::info!(
                limit,
                "LARP_SHADER_LOOP_LIMIT: translated loops are capped"
            );
        }
        let mut hash = blake3::Hasher::new();
        for source in larp_shader::sources().iter().copied().chain([include_str!("shader_cache.rs")]) {
            hash.update(&(source.len() as u64).to_le_bytes());
            hash.update(source.as_bytes());
        }
        hash.update(&limit.to_le_bytes());
        // So are the view heap's null slot (it differs by host GPU) and the
        // null slot that ends the title's slots there (it follows from the
        // host's own regions, `descriptor/host.rs`): a translation cached
        // with another clamp must not be served.
        crate::descriptor::host::probe_view_limit();
        hash.update(&larp_shader::emit::view_heap_limit().to_le_bytes());
        hash.update(&larp_shader::emit::view_title_limit().to_le_bytes());
        // And whether the host runs waves of 32 (wave64 programs are made
        // for them then): known once the host is made, as it is now.
        hash.update(&[u8::from(larp_shader::emit::host_uses_wave32())]);
        // And whether the host is NVIDIA's, whose graphics stages read user
        // data at rows the driver cannot know (`larp_shader::emit::USER_ZERO`).
        hash.update(&[u8::from(larp_shader::emit::host_nvidia())]);
        // So are the switches a translation reads: without them here a
        // run with a translator switch set is served the translations an
        // earlier run of the same executable cached with the switch unset.
        for name in larp_shader::SWITCHES {
            hash.update(name.as_bytes());
            hash.update(b"=");
            if let Some(value) = std::env::var_os(name) {
                hash.update(value.as_encoded_bytes());
            }
            hash.update(&[0]);
        }
        // And which clean-up passes ran over the translated code.
        hash.update(&larp_shader::emit::shader_opt().to_le_bytes());
        // And, with `LARP_DXC_DIR` set, the DLLs in it (size and time): its value alone
        // (a switch above) would serve what a DLL since replaced in place optimised.
        if let Some(dlls) = larp_shader::emit::dxc_opt::dxc_dir_fingerprint() {
            hash.update(b"LARP_DXC_DIR dlls");
            hash.update(&dlls);
        }
        *hash.finalize().as_bytes()
    })
}

/// `LARP_INTERP_HIGH_HALF` (`report` or `1`, GIMZZY's larp fork v3.0.0): the translation
/// tally (`larp_shader::emit::interp_high_half_summary`) every 20 s while it changes. Started
/// at the first translation asked for, once; off: nothing (an unknown value said once).
fn interp_report_start() {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if STARTED.load(Ordering::Relaxed) || STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let (mode, unknown) = larp_shader::emit::interp_high_half_setting();
    if let Some(v) = unknown {
        tracing::warn!(value = v, "LARP_INTERP_HIGH_HALF: not report, 1 or 0; off");
    }
    if mode == larp_shader::emit::InterpHigh::Off {
        return;
    }
    tracing::info!(
        "interp high half (LARP_INTERP_HIGH_HALF={}): f16 pixel interpolations counted at translation{}; a line every 20 s while it changes",
        mode.name(),
        if mode == larp_shader::emit::InterpHigh::Live { " and written into the half op_sel[3] names" } else { "" }
    );
    let spawned = std::thread::Builder::new().name("larp-interp-report".into()).spawn(|| {
        let mut last = None;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(20));
            let line = larp_shader::emit::interp_high_half_summary();
            if line.is_some() && line != last {
                tracing::info!("{}", line.as_deref().unwrap_or_default());
            }
            last = line;
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "interp high half: the report thread was not started");
    }
}
/// The translation of a console shader container (`larp_shader::emit::translate`), or with
/// `quad_masked` its quad mask variant (`larp_shader::emit::translate_quad_masked`, an
/// entry of its own beside the program's), from the cache when there is one, of a container
/// its caller parsed already: `c` is `container` parsed and `programs` the programs of its
/// `DXIL` part (empty without one). Neither the cache's key (its rules and diagnostics
/// mark) nor a translation on a miss parses it again; both read what they would have read
/// from the container, so the key and the translation are the same, byte for byte, as
/// parsing it for each (`emit::rules_for`, `emit::translate`).
/// Also the entry the translation is kept in (None without a cache, or when the entry did
/// not read back), from which its DXIL can be read again ([`reload_dxil`]).
pub(crate) fn host_shader_parsed(
    container: &[u8],
    c: &Container<'_>,
    programs: &[NativeProgram],
    quad_masked: bool,
    lists: bool,
) -> Result<(HostShader, Option<CacheKey>), String> {
    interp_report_start();
    host_shader_parsed_in(CACHE.get().map(|cache| (cache, build())), container, c, programs, quad_masked, lists)
}

/// [`host_shader_parsed`] with `cache` and its translator's [`build`] digest, or none.
fn host_shader_parsed_in(
    cache: Option<(&Cache, &[u8; 32])>,
    container: &[u8],
    c: &Container<'_>,
    programs: &[NativeProgram],
    quad_masked: bool,
    lists: bool,
) -> Result<(HostShader, Option<CacheKey>), String> {
    use larp_shader::emit;
    let native = emit::translated_in(c, programs);
    let translate = |_: &[u8]| -> Result<HostShader, String> {
        let native = native.as_ref().map_err(|e| e.to_string())?;
        if quad_masked {
            emit::translate_quad_masked_native(c, native)
        } else if lists {
            emit::translate_with_lists_native(c, native)
        } else {
            emit::translate_native(c, native)
        }
        .map_err(|e| e.to_string())
    };
    let id = if quad_masked {
        "shader-quad-mask.dxil"
    } else if lists {
        "shader-lists.dxil"
    } else {
        "shader.dxil"
    };
    match cache {
        Some((cache, build)) => cached(
            cache,
            id,
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics_parsed(c),
            &emit::rules_for_parsed(c, native.as_ref().ok().copied()),
            container,
            translate,
        ),
        None => translate(container).map(|shader| (shader, None)),
    }
}

/// The DXIL of the translation kept in the cache's entry `key` ([`host_shader_parsed`]),
/// read again without translating or parsing anything: for DXIL let go after warm-up
/// (`pipeline::shed_dxil`). None without a cache, or when the entry is gone or does not read.
pub(crate) fn reload_dxil(key: &CacheKey) -> Option<Vec<u8>> {
    reload_dxil_from(CACHE.get()?, key)
}

fn reload_dxil_from(cache: &Cache, key: &CacheKey) -> Option<Vec<u8>> {
    let path = cache.path_for(key);
    let read = {
        let _zone = larp_tracy::zone!("shader cache: read");
        std::fs::read(&path).ok().and_then(|b| decode(&b))
    };
    let shader = read?;
    // (a hit, as the whole translation read again for it was counted)
    HITS.fetch_add(1, Ordering::Relaxed);
    tracing::trace!(path = %path.display(), "shader cache: DXIL read again");
    Some(shader.dxil)
}

/// The cache entry's converter: the build, host wave mode, diagnostics mark,
/// rules and container in ([`KEYED`] bytes before the container), the encoded
/// translation out. `ran` tells a miss from a hit.
struct Translate<F> {
    /// The converter's name: the translation or its quad mask variant.
    id: &'static str,
    translate: F,
    ran: AtomicBool,
}

impl<F: Fn(&[u8]) -> Result<HostShader, String> + Send + Sync> Converter for Translate<F> {
    fn id(&self) -> &'static str {
        self.id
    }
    fn version(&self) -> u32 {
        // Version 1 did not distinguish translations made for 32-lane hosts.
        2
    }
    fn convert(&self, input: &[u8]) -> anyhow::Result<Vec<u8>> {
        self.ran.store(true, Ordering::Relaxed);
        let shader = (self.translate)(&input[KEYED..]).map_err(anyhow::Error::msg)?;
        let _zone = larp_tracy::zone!("shader cache: encode");
        Ok(encode(&shader))
    }
}

/// The key's bytes before the container: the build, the host wave mode, the
/// diagnostics mark and the rules.
const KEYED: usize = 32 + 1 + 1 + 32;

/// `diagnostics`: whether this build's translation of the container is one a
/// build without the diagnostics feature does not make
/// (`larp_shader::emit::differs_by_diagnostics`). Only those entries are
/// kept apart: every other translation is the same in both builds, which
/// share them. `rules`: the digest of the rules by hash that apply to the
/// container's program (`larp_shader::emit::rules_for`).
///
/// A translation made here (a miss) is decoded from the bytes just published, not read
/// back from the file they were written to: the same bytes, so the same translation as a
/// later hit's. With it, the entry's key (None when no entry read back).
#[allow(clippy::too_many_arguments)]
fn cached(
    cache: &Cache,
    id: &'static str,
    build: &[u8; 32],
    wave32: bool,
    diagnostics: bool,
    rules: &[u8; 32],
    container: &[u8],
    translate: impl Fn(&[u8]) -> Result<HostShader, String> + Send + Sync,
) -> Result<(HostShader, Option<CacheKey>), String> {
    let input = [&build[..], &[u8::from(wave32)], &[u8::from(diagnostics)], &rules[..], container].concat();
    debug_assert_eq!(input.len(), KEYED + container.len());
    let converter = Translate {
        id,
        translate,
        ran: AtomicBool::new(false),
    };
    for _ in 0..2 {
        let fetched = cache
            .get_or_convert_output(&converter, &input)
            .map_err(|e| format!("{e:#}"))?;
        let path = fetched.path;
        let read = match fetched.converted {
            Some(published) => {
                let _zone = larp_tracy::zone!("shader cache: decode published");
                decode(&published)
            }
            None => {
                let _zone = larp_tracy::zone!("shader cache: read");
                std::fs::read(&path).ok().and_then(|b| decode(&b))
            }
        };
        if let Some(shader) = read {
            let (counter, what) = if converter.ran.load(Ordering::Relaxed) {
                (&MISSES, "translated and cached")
            } else {
                (&HITS, "from the cache")
            };
            counter.fetch_add(1, Ordering::Relaxed);
            tracing::trace!(path = %path.display(), "shader cache: {what}");
            return Ok((shader, Some(fetched.key)));
        }
        tracing::debug!(path = %path.display(), "shader cache: entry unreadable, translated again");
        let _ = std::fs::remove_file(&path);
    }
    MISSES.fetch_add(1, Ordering::Relaxed);
    (converter.translate)(container).map(|shader| (shader, None))
}

const MAGIC: &[u8; 4] = b"VSH1";
const STAGES: [HwStage; 8] = [
    HwStage::Ls,
    HwStage::Hs,
    HwStage::Es,
    HwStage::Gs,
    HwStage::Vs,
    HwStage::Ps,
    HwStage::Ms,
    HwStage::Cs,
];

fn root_code(r: RootType) -> u32 {
    match r {
        RootType::Constants => 0,
        RootType::Descriptor => 1,
        RootType::Table => 2,
        RootType::ImmediateSampler => 3,
        RootType::ResourceHeap => 4,
        RootType::SamplerHeap => 5,
        RootType::Other(x) => 6 + x,
    }
}

fn root_type(code: u32) -> RootType {
    match code {
        0 => RootType::Constants,
        1 => RootType::Descriptor,
        2 => RootType::Table,
        3 => RootType::ImmediateSampler,
        4 => RootType::ResourceHeap,
        5 => RootType::SamplerHeap,
        x => RootType::Other(x - 6),
    }
}

/// Little-endian words and length-prefixed lists.
fn encode(s: &HostShader) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let word = |out: &mut Vec<u8>, v: u32| out.extend(v.to_le_bytes());
    let stage = STAGES.iter().position(|&x| x == s.stage).unwrap_or(0) as u32;
    word(&mut out, stage);
    word(&mut out, s.dxil.len() as u32);
    out.extend(&s.dxil);
    word(&mut out, s.user_data.len() as u32);
    for u in &s.user_data {
        for v in [u.index, u32::from(u.slot), root_code(u.root), u.dword] {
            word(&mut out, v);
        }
    }
    word(&mut out, s.samplers.len() as u32);
    for sampler in &s.samplers {
        for &v in sampler {
            word(&mut out, v);
        }
    }
    word(&mut out, s.static_samplers.len() as u32);
    for t in &s.static_samplers {
        let [u, v, w] = t.address;
        let words = [
            t.filter,
            u,
            v,
            w,
            t.mip_lod_bias.to_bits(),
            t.max_anisotropy,
            t.comparison,
            t.border,
            t.min_lod.to_bits(),
            t.max_lod.to_bits(),
        ];
        for v in words {
            word(&mut out, v);
        }
    }
    for slots in [&s.root_cbvs, &s.root_srvs, &s.root_uavs] {
        word(&mut out, slots.len() as u32);
        out.extend(slots);
    }
    word(&mut out, s.root_indexed_views.len() as u32);
    for view in &s.root_indexed_views {
        for value in [
            u32::from(view.table_slot),
            u32::from(view.constant_slot),
            view.constant_dword,
            view.byte_offset,
            u32::from(view.shift),
        ] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.half_views.len() as u32);
    for &(slot, dword) in &s.half_views {
        word(&mut out, u32::from(slot));
        word(&mut out, dword);
    }
    word(&mut out, s.half_accesses);
    for n in s.lds_meetings {
        word(&mut out, n);
    }
    word(&mut out, s.constant_reads.len() as u32);
    for &(slot, dword, end, computed) in &s.constant_reads {
        for value in [u32::from(slot), dword, end, computed] {
            word(&mut out, value);
        }
    }
    word(&mut out, s.slot_views.len() as u32);
    for &(slot, entry) in &s.slot_views {
        word(&mut out, u32::from(slot));
        word(&mut out, entry);
    }
    word(&mut out, s.direct_constants.len() as u32);
    for d in &s.direct_constants {
        for value in [u32::from(d.root_slot), u32::from(d.table_param), d.entry, d.end] {
            word(&mut out, value);
        }
    }
    out
}

fn decode(bytes: &[u8]) -> Option<HostShader> {
    struct Reader<'a>(&'a [u8]);
    impl<'a> Reader<'a> {
        fn take(&mut self, n: usize) -> Option<&'a [u8]> {
            let (head, rest) = self.0.split_at_checked(n)?;
            self.0 = rest;
            Some(head)
        }
        fn word(&mut self) -> Option<u32> {
            Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
        }
        fn list(&mut self) -> Option<Vec<u8>> {
            let n = self.word()? as usize;
            Some(self.take(n)?.to_vec())
        }
    }
    let mut r = Reader(bytes);
    if r.take(4)? != MAGIC {
        return None;
    }
    let stage = *STAGES.get(r.word()? as usize)?;
    let dxil = r.list()?;
    let n = r.word()? as usize;
    let mut user_data = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        user_data.push(UserData {
            index: r.word()?,
            slot: u8::try_from(r.word()?).ok()?,
            root: root_type(r.word()?),
            dword: r.word()?,
        });
    }
    let n = r.word()? as usize;
    let mut samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        samplers.push([r.word()?, r.word()?, r.word()?, r.word()?]);
    }
    let n = r.word()? as usize;
    let mut static_samplers = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        static_samplers.push(StaticSampler {
            filter: r.word()?,
            address: [r.word()?, r.word()?, r.word()?],
            mip_lod_bias: f32::from_bits(r.word()?),
            max_anisotropy: r.word()?,
            comparison: r.word()?,
            border: r.word()?,
            min_lod: f32::from_bits(r.word()?),
            max_lod: f32::from_bits(r.word()?),
        });
    }
    let root_cbvs = r.list()?;
    let root_srvs = r.list()?;
    let root_uavs = r.list()?;
    let n = r.word()? as usize;
    let mut root_indexed_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        root_indexed_views.push(RootIndexedView {
            table_slot: u8::try_from(r.word()?).ok()?,
            constant_slot: u8::try_from(r.word()?).ok()?,
            constant_dword: r.word()?,
            byte_offset: r.word()?,
            shift: u8::try_from(r.word()?).ok().filter(|&s| s < 32)?,
        });
    }
    let n = r.word()? as usize;
    let mut half_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        half_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let half_accesses = r.word()?;
    let lds_meetings = [r.word()?, r.word()?];
    let n = r.word()? as usize;
    let mut constant_reads = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        constant_reads.push((u8::try_from(r.word()?).ok()?, r.word()?, r.word()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut slot_views = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        slot_views.push((u8::try_from(r.word()?).ok()?, r.word()?));
    }
    let n = r.word()? as usize;
    let mut direct_constants = Vec::with_capacity(n.min(256));
    for _ in 0..n {
        direct_constants.push(DirectConstant {
            root_slot: u8::try_from(r.word()?).ok()?,
            table_param: u8::try_from(r.word()?).ok()?,
            entry: r.word()?,
            end: r.word()?,
        });
    }
    r.0.is_empty().then_some(HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        direct_constants,
    })
}

#[cfg(test)]
#[path = "../../larp-shader/tests/page_boundaries/dispatch.rs"]
mod page_boundary;

#[cfg(test)]
#[test]
#[ignore = "requires D3D12 with shader model 6.6"]
fn page_boundary_shader_cache_replays_dispatch() {
    use larp_shader::emit::{self, host::Host};

    let host = Host::new().expect("D3D12 host");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-shader-boundary-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("create empty shader cache");
    let lookup = |cache: &Cache, container: &[u8], translate: fn(&[u8]) -> Result<HostShader, String>| {
        let build = build();
        cached(
            cache,
            "shader.dxil",
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics(container),
            &emit::rules_for(container),
            container,
            translate,
        )
        .expect("load shader translation")
        .0
    };

    let before = counts();
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |bytes| emit::translate(bytes).map_err(|e| e.to_string()))
    });
    assert_eq!(counts(), (before.0, before.1 + 1), "cold dispatch must translate");

    let cache = Cache::open(&dir).expect("reopen populated shader cache");
    page_boundary::resident_boundary_load(&host, |container| {
        lookup(&cache, container, |_| panic!("disk cache did not serve the translation"))
    });
    assert_eq!(counts(), (before.0 + 1, before.1 + 1), "warm dispatch must load from disk");
    std::fs::remove_dir_all(dir).expect("remove test shader cache");
}

#[cfg(test)]
#[test]
fn scoped_rules_invalidation_preserves_unaffected_cache_entries() {
    use std::sync::atomic::AtomicUsize;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("larp-shader-scoped-{}-{unique}", std::process::id()));
    let cache = Cache::open(&dir).expect("open scoped cache");

    let stub = |tag: u8| -> HostShader {
        HostShader {
            stage: HwStage::Cs,
            dxil: vec![0x44, 0x58, 0x42, 0x43, tag],
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0, 0],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            direct_constants: Vec::new(),
        }
    };

    let build_digest = [0xAAu8; 32];
    let containers: [&[u8]; 4] = [
        b"bucket-rayquery",
        b"bucket-alike",
        b"bucket-own-bits",
        b"bucket-plain",
    ];
    let base_rules: [[u8; 32]; 4] = [[1u8; 32], [2u8; 32], [3u8; 32], [0u8; 32]];

    let run_pass = |rules: &[[u8; 32]; 4]| -> usize {
        let misses = AtomicUsize::new(0);
        for (i, &c) in containers.iter().enumerate() {
            let tag = i as u8;
            let (got, _) = cached(&cache, "shader.dxil", &build_digest, true, false, &rules[i], c, |_| {
                misses.fetch_add(1, Ordering::Relaxed);
                Ok(stub(tag))
            })
            .expect("cached lookup");
            assert_eq!(got.dxil, vec![0x44, 0x58, 0x42, 0x43, tag]);
        }
        misses.load(Ordering::Relaxed)
    };

    // Cold pass: all 4 entries miss.
    assert_eq!(run_pass(&base_rules), 4);
    // Warm pass: all 4 hit on disk.
    assert_eq!(run_pass(&base_rules), 0);

    // Independent change in each scoped bucket invalidates only that 1 entry; 3 remain warm.
    for bucket in 0..3 {
        let mut mutated = base_rules;
        mutated[bucket][0] ^= 0xFF;
        assert_eq!(run_pass(&mutated), 1, "bucket {bucket} flip must miss exactly 1 entry");
        // Immediate replay with the mutated rules is 100% warm again.
        assert_eq!(run_pass(&mutated), 0);
    }

    // Aux-only edit leaves both `build_digest` and `rules` unchanged: 0 misses.
    assert_eq!(run_pass(&base_rules), 0);
    std::fs::remove_dir_all(dir).expect("remove test scoped cache");
}

#[cfg(test)]
mod parse_once_tests {
    use super::page_boundary::{Operation, boundary_shader};
    use super::*;

    fn temp_cache(tag: &str) -> (Cache, PathBuf) {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-shader-{tag}-{}-{unique}", std::process::id()));
        (Cache::open(&dir).expect("open test cache"), dir)
    }

    fn containers() -> Vec<Vec<u8>> {
        vec![
            boundary_shader(Operation::GlobalLoad, 2, true),
            boundary_shader(Operation::GlobalStore, 4, false),
            boundary_shader(Operation::ScalarLoad, 4, true),
        ]
    }

    fn parsed(container: &[u8]) -> (Container<'_>, Vec<NativeProgram>) {
        let c = Container::parse(container).expect("parses");
        let programs = larp_shader::native_programs(c.part(larp_shader::FourCC::DXIL).unwrap().data).unwrap();
        (c, programs)
    }

    /// The legacy lookup: it parses the container for the key and again to translate.
    fn legacy(cache: &Cache, build: &[u8; 32], container: &[u8], quad: bool) -> Result<HostShader, String> {
        use larp_shader::emit;
        cached(
            cache,
            if quad { "shader-quad-mask.dxil" } else { "shader.dxil" },
            build,
            emit::host_uses_wave32(),
            emit::differs_by_diagnostics(container),
            &emit::rules_for(container),
            container,
            |c: &[u8]| {
                if quad { emit::translate_quad_masked(c) } else { emit::translate(c) }.map_err(|e| e.to_string())
            },
        )
        .map(|(shader, _)| shader)
    }

    #[test]
    fn parse_once_matches_legacy_without_a_cache() {
        for container in containers() {
            let (c, programs) = parsed(&container);
            for quad in [false, true] {
                let want = if quad {
                    larp_shader::emit::translate_quad_masked(&container)
                } else {
                    larp_shader::emit::translate(&container)
                }
                .map_err(|e| e.to_string());
                let got = host_shader_parsed_in(None, &container, &c, &programs, quad, false);
                assert_eq!(got.as_ref().map(|(s, _)| s), want.as_ref(), "quad {quad}");
                assert!(got.is_ok_and(|(_, entry)| entry.is_none()), "no cache, no entry");
            }
        }
    }

    #[test]
    fn miss_returns_the_published_translation_and_reload_reads_its_dxil() {
        let (cache, dir) = temp_cache("parse-once");
        let build = [0x5Au8; 32];
        for container in containers() {
            let (c, programs) = parsed(&container);
            for quad in [false, true] {
                // Cold: translated once, returned from memory, published to disk.
                let (cold, entry) =
                    host_shader_parsed_in(Some((&cache, &build)), &container, &c, &programs, quad, false).expect("translates");
                let entry = entry.expect("kept in an entry");
                let on_disk = std::fs::read(cache.path_for(&entry)).expect("published");
                assert_eq!(decode(&on_disk).as_ref(), Some(&cold), "returned == what a hit reads, quad {quad}");
                assert_eq!(on_disk, encode(&cold), "the entry holds exactly the translation");
                // The legacy lookup computes the same key: a hit, never translating.
                let hit = cached(
                    &cache,
                    if quad { "shader-quad-mask.dxil" } else { "shader.dxil" },
                    &build,
                    larp_shader::emit::host_uses_wave32(),
                    larp_shader::emit::differs_by_diagnostics(&container),
                    &larp_shader::emit::rules_for(&container),
                    &container,
                    |_| panic!("the parse-once key differs from the legacy key"),
                )
                .expect("hit");
                assert_eq!(hit, (cold.clone(), Some(entry)));
                // And a fresh legacy translation is the same, byte for byte.
                let (fresh, fresh_dir) = temp_cache("parse-once-legacy");
                assert_eq!(legacy(&fresh, &build, &container, quad).as_ref(), Ok(&cold));
                std::fs::remove_dir_all(fresh_dir).unwrap();
                // Warm through the parse-once path too.
                let warm = host_shader_parsed_in(Some((&cache, &build)), &container, &c, &programs, quad, false).unwrap();
                assert_eq!(warm, (cold.clone(), Some(entry)));
                // Reload of the DXIL alone, as for DXIL let go after warm-up.
                assert_eq!(reload_dxil_from(&cache, &entry).as_deref(), Some(&cold.dxil[..]));
            }
        }
        // A gone entry does not reload (the caller translates again).
        let first = containers().swap_remove(0);
        let (c0, p0) = parsed(&first);
        let (_, entry) = host_shader_parsed_in(Some((&cache, &build)), &first, &c0, &p0, false, false).unwrap();
        let entry = entry.unwrap();
        std::fs::remove_file(cache.path_for(&entry)).unwrap();
        assert!(reload_dxil_from(&cache, &entry).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unreadable_published_entry_is_translated_again_as_before() {
        let (cache, dir) = temp_cache("unreadable");
        let build = [0x11u8; 32];
        let calls = std::sync::atomic::AtomicUsize::new(0);
        // A translation whose encoding does not decode (a shift of 32): both tries miss,
        // the entry is removed, and the translation is returned without an entry.
        let mut bad = decode(&encode(&HostShader {
            stage: HwStage::Cs,
            dxil: vec![1, 2, 3],
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0, 0],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            direct_constants: Vec::new(),
        }))
        .unwrap();
        bad.root_indexed_views.push(RootIndexedView {
            table_slot: 0,
            constant_slot: 0,
            constant_dword: 0,
            byte_offset: 0,
            shift: 40,
        });
        let got = cached(&cache, "shader.dxil", &build, true, false, &[0; 32], b"unreadable", |_| {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(bad.clone())
        })
        .unwrap();
        assert_eq!(got, (bad, None));
        assert_eq!(calls.load(Ordering::Relaxed), 3, "two tries and the last translation, as before");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
