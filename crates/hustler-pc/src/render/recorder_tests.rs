//! The recorder with a context a test makes up: the engine's memory by its offsets, stand-ins for its functions, small programs of the
//! finished programs' kind, and the card to say what came of it.
use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use super::super::bindings::tests::{COMPUTE, Data, PIXEL, TABLE, VERTEX};
use super::super::decode::{BufferView, Form};
use super::super::files::Files;
use super::super::pack::{Pack, tests::pack};
use super::super::pipelines::Pipelines;
use super::super::pipelines::tests::compiled;
use super::super::records::Says;
use super::super::resources::tests as api;
use super::super::testgpu::Gpu;
use super::super::textures::{DEPTH, TARGET, UNORDERED};
use super::*;

const CONTEXT: usize = 0x4_8000;
/// Where the tests' buffers lie in the title's space.
const HIGH: u64 = 0x5_0000_0000;
const RESULTS: u64 = 0x6_0000_0000;
const ARENA: u64 = 0x2ff3_0000;
/// The root parameters of the made-up signatures: two tables, the constants, root views.
const TABLE_A: u8 = 0;
const TABLE_B: u8 = 1;
const CONSTANTS: u8 = 2;
const ROOT_SRV: u8 = 3;
const ROOT_UAV: u8 = 4;
/// Sources of words, as the binding data numbers them.
const FROM_CONSTANTS: u32 = 0;
const MASK: u32 = 6 + 0x109;
const SHIFTS: u32 = 6 + 0x10b;

/// Runs each list as soon as it is sent, and waits for it.
#[derive(Default)]
struct Ran {
    /// The engine's list each ran in front of.
    tokens: Vec<usize>,
    wasted: usize,
}

struct AtOnce {
    gpu: Arc<Gpu>,
    ran: Arc<Mutex<Ran>>,
    open: Mutex<HashMap<usize, (ID3D12CommandAllocator, Instant)>>,
    next: AtomicUsize,
}

impl Lists for AtOnce {
    fn open(&self, compute: bool) -> Result<Open, String> {
        let kind = if compute { D3D12_COMMAND_LIST_TYPE_COMPUTE } else { D3D12_COMMAND_LIST_TYPE_DIRECT };
        // SAFETY: plain creations.
        unsafe {
            let a: ID3D12CommandAllocator = self.gpu.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList = self.gpu.device.CreateCommandList(0, kind, &a, None).unwrap();
            let number = self.next.fetch_add(1, Relaxed);
            self.open.lock().unwrap().insert(number, (a, Instant::now()));
            Ok(Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), crumbs: Vec::new() })
        }
    }
    fn send(&self, open: Open, token: usize) {
        listing::ran(open.name, 0);
        self.gpu.execute(&open.list);
        // (Until then it is one the card is not through with.)
        self.open.lock().unwrap().remove(&open.number);
        self.ran.lock().unwrap().tokens.push(token);
    }
    fn waste(&self, open: Open) {
        self.open.lock().unwrap().remove(&open.number);
        self.ran.lock().unwrap().wasted += 1;
    }
    fn still(&self, f: &mut dyn FnMut()) -> Result<(), [usize; 2]> {
        let open = self.open.lock().unwrap();
        if open.is_empty() { Ok(f()) } else { Err([open.len(), 0]) }
    }
    fn through(&self, when: Instant) -> bool {
        self.open.lock().unwrap().values().all(|(_, since)| *since > when)
    }
}

// The engine's functions.

static TOKENS: AtomicUsize = AtomicUsize::new(0x1000);

extern "system" fn take(b: usize) {
    // SAFETY: the block of a context of these tests.
    unsafe {
        assert_eq!(get::<usize>(b + block::LIST), 0, "a list is open already");
        ((b + block::LIST) as *mut usize).write(TOKENS.fetch_add(0x10, Relaxed));
        ((b - engine::GRAPHICS_BLOCK + at::PENDING) as *mut u64).write(0xff_ffff_ffff);
    }
}
/// What a slot says of its bytes until the engine has brought them to the card.
const LATE_BYTES: u16 = 48;
extern "system" fn resolve(_: usize, _: usize, object: usize, bytes: usize) -> usize {
    assert_eq!(bytes, LATE_BYTES as usize, "the size the slot had");
    object
}
/// The pipeline's record is what the layout says (its last field here).
extern "system" fn look_up(key: *const u8, _: u8) -> usize {
    // SAFETY: the key begins with the layout, one of these tests'.
    unsafe { get::<usize>(key.cast::<usize>().read() + 0x80) }
}
/// Rows of 256 bytes, the levels 4096 bytes apart.
extern "system" fn location(out: *mut [u64; 6], _: *const [u16; 3], mip: u32, _: u32, _: u32, object: usize) {
    // SAFETY: a texture object of these tests, and room for the answer.
    unsafe {
        let (width, height) = (u32::from(get::<u16>(object + 0x38)) >> mip, u32::from(get::<u16>(object + 0x3a)) >> mip);
        out.write([1, 1, 4096 * u64::from(mip), 28 | u64::from(width) << 32, u64::from(height) | 1 << 32, 256]);
    }
}
extern "system" fn address_of(object: usize) -> u64 {
    // SAFETY: a buffer object of these tests.
    unsafe { get::<u64>(object + 0x38) }
}
/// The three queries of the test lie the other way round.
extern "system" fn query(_: usize, i: u32, _: usize) -> u32 {
    2 - i
}
extern "system" fn query_ended(_: usize, room: usize, i: u32) {
    // SAFETY: the room of the arena segment in a test's context.
    unsafe { ((room) as *mut u32).write(i + 100) };
}

/// Memory of the engine's that a test puts things into, and that lives as long as the test.
struct Memory(Vec<Box<[u64]>>);

impl Memory {
    fn take(&mut self, bytes: usize) -> usize {
        self.0.push(vec![0; bytes.div_ceil(8)].into());
        self.0.last().unwrap().as_ptr() as usize
    }
    fn of<T: Copy>(&mut self, value: T) -> usize {
        let at = self.take(size_of::<T>());
        put(at, value);
        at
    }
}

fn put<T>(at: usize, value: T) {
    // SAFETY: places in memory the tests made for it.
    unsafe { (at as *mut T).write_unaligned(value) }
}

/// Everything a test needs.
struct Desk {
    gpu: Arc<Gpu>,
    r: Arc<Renderer>,
    ran: Arc<Mutex<Ran>>,
    m: Memory,
    ctx: usize,
    /// The arena's memory for the processor.
    arena: usize,
    /// The engine's persistent records.
    records: usize,
    rec: Recorder,
}

/// An API object of the engine's: the programs and the parts of its description.
#[derive(Clone)]
struct Object {
    programs: Vec<(u8, u64)>,
    parts: Vec<(i32, Vec<u8>)>,
}

fn description(o: &Object) -> Arc<[u8]> {
    let mut d = vec![o.programs.len() as u8];
    for (stage, hash) in &o.programs {
        d.push(*stage);
        d.extend(hash.to_le_bytes());
    }
    d.push(1);
    for (kind, bytes) in &o.parts {
        d.extend(kind.to_le_bytes());
        d.extend((bytes.len() as u32).to_le_bytes());
        d.extend(bytes);
    }
    d.into()
}

fn words(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|w| w.to_le_bytes()).collect()
}

impl Desk {
    fn new(name: &str, programs: &[(u64, u8, u8, Vec<u8>, Vec<u8>)], objects: &[Object]) -> Option<Desk> {
        Self::with(|_| pack(name, programs), objects)
    }

    fn with(pack: impl FnOnce(&Gpu) -> Pack, objects: &[Object]) -> Option<Desk> {
        let gpu = Arc::new(Gpu::get()?);
        let pack = pack(&gpu);
        let mut m = Memory(Vec::new());
        // (As large as the engine's: what lies in it is told from what is made for a draw by its address.)
        let records = m.take(32 * TITLE as usize);
        let nulls = m.take(8 * 8);
        // (A state with depth bounds is the second of two.)
        let states = [m.take(0x48), m.take(0x48)];
        put(states[1] + 0x44, 1u32);
        let states = m.of(states);
        let engine = Engine {
            take,
            take_async: take,
            resolve: [resolve; 4],
            pipeline: look_up,
            views: m.of(records as u64),
            views_delta: m.of(0x7000_0000_0000u64),
            nulls: [nulls, nulls + 24, nulls + 56],
            depth_states: states,
            quad_indices: m.of(0usize),
            fan_indices: 0,
            trackers: m.of(0usize),
            location,
            address_of,
            query_begins: query,
            query_ends: query,
            query_ended,
            time_ended: query_ended,
        };
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let arena = space.arena(ARENA, (1 << 20) + (64 << 10), 1 << 20, 1 << 20).expect("the arena");
        for address in [HIGH, RESULTS] {
            space.hold(address, 1 << 16).expect("memory");
        }
        let textures = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let tables = Arc::new(space.near(WORDS + 16 * PIECE).expect("the tables' buffer"));
        let files = Files::new(&gpu.device).expect("the books");
        let views = Views::new(&gpu.device, space.clone(), textures.clone(), tables, files).expect("views");
        let descriptions: Vec<Arc<[u8]>> = objects.iter().map(description).collect();
        let programs = Programs::new(
            Pipelines::new(&gpu.device, Arc::new(pack), 2).expect("pipelines"),
            // (The objects are numbers from one.)
            Box::new(move |o| descriptions.get(o.checked_sub(1)?).cloned()),
            Duration::from_secs(20),
        );
        let ran = Arc::new(Mutex::new(Ran::default()));
        let lists = AtOnce { gpu: gpu.clone(), ran: ran.clone(), open: Mutex::default(), next: AtomicUsize::new(0) };
        let r = Arc::new(Renderer::new(&gpu.device, engine, space, textures, views, programs, Arc::new(lists)).expect("the renderer"));
        let ctx = m.take(CONTEXT);
        put(ctx + at::STATUS, m.take(4));
        put(ctx + at::QUAD_MASK, u64::MAX);
        let rec = Recorder::new(r.clone(), ctx, false, Arc::default()).expect("the recorder");
        Some(Desk { gpu, r, ran, m, ctx, arena, records, rec })
    }

    fn set<T>(&self, at: usize, value: T) {
        put(self.ctx + at, value);
    }
    /// The engine's setters say what changed.
    fn raise(&self, bits: u64) {
        // SAFETY: a place in the context.
        put(self.ctx + at::PENDING, unsafe { get::<u64>(self.ctx + at::PENDING) } | bits);
    }

    /// A table's layout: (slot of the context, entry) of shader views, of unordered ones, of constants.
    fn layout(&mut self, size: u16, shader: &[(u32, u32)], unordered: &[(u32, u32)], constants: &[(u32, u32)]) -> usize {
        let l = self.m.take(0x18 + 4 * 32);
        put(l + 8, size);
        put(l + 0xb, shader.len() as u8);
        put(l + 0xd, unordered.len() as u8);
        put(l + 0xf, constants.len() as u8);
        for (i, (slot, entry)) in shader.iter().chain(unordered).chain(constants).enumerate() {
            put(l + 0x18 + 4 * i, slot | entry << 16);
        }
        l
    }

    /// Binds the record of a persistent view, or of constants, to a slot of the context.
    fn bind(&mut self, kind: usize, slot: usize, record: usize) {
        let (place, field) = [(at::SHADER, engine::VIEW_RECORD), (at::UNORDERED, engine::VIEW_RECORD), (at::CONSTANT, engine::CONSTANT_RECORD)][kind];
        let object = self.m.take(0x40);
        put(object + field, record);
        self.set(place + 8 * slot, object);
        // (Every other one is bytes that still have to go to the card.)
        if let Some(sizes) = [Some(at::SHADER_LAZY), None, Some(at::CONSTANT_LAZY)][kind].filter(|_| slot % 2 == 1) {
            self.set(sizes + 2 * slot, LATE_BYTES);
        }
    }

    fn record(&self, slot: u32) -> usize {
        self.records + 32 * slot as usize
    }

    /// Constants of one draw: a record as the device writes it for the engine.
    fn constants(&mut self, slot: usize, address: u64, size: u32) {
        let record = self.m.of(constant_record(address, size));
        // SAFETY: just made.
        assert_eq!(unsafe { Views::constants_at(record as u64) }, Some((address, size)));
        self.bind(2, slot, record);
    }

    fn arena_words(&self, at: usize, w: &[u32]) {
        w.iter().enumerate().for_each(|(i, w)| put(self.arena + at + 4 * i, *w));
    }

    fn write(&self, address: u64, w: &[u32]) {
        // SAFETY: the tests' own words.
        unsafe { self.r.space.write(address, w.as_ptr().cast(), 4 * w.len() as u64) }.expect("written");
    }

    /// Ends the recorder's list (it runs at once) and reads what programs wrote.
    fn results(&mut self, count: usize) -> Vec<u32> {
        self.rec.end();
        let (buffer, at) = self.r.space.place(RESULTS).expect("the results' memory");
        let bytes = self.gpu.read_buffer(buffer, at, 4 * count as u64);
        bytes.chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    /// (What the recorder counted in a list that is still open is not in it before [`Recorder::tell`].)
    fn count(&self, of: impl Fn(&Counts) -> &AtomicU64) -> u64 {
        of(&self.r.counts).load(Relaxed)
    }

    fn quiet(&self) {
        let mut said = self.gpu.complaints();
        // (A remark on speed: the engine says what it clears a texture to when it does.)
        said.retain(|s| !s.contains("did not pass any clear value"));
        assert!(said.is_empty(), "{}", said.join(" | "));
        assert!(self.r.whys.lock().unwrap().is_empty(), "{}", self.r.line());
    }
}

/// As the engine's device writes it ([`super::super::records`]).
fn constant_record(address: u64, size: u32) -> [u32; 8] {
    super::super::records::constants(address, size, super::super::records::NOWHERE)
}

/// How the finished programs find what a word names (`native_compute.hlsli`).
const FINDS: &str = "
    ByteAddressBuffer t_tables : register(t252, space1);
    ByteAddressBuffer t_shifts : register(t253, space1);
    uint table_at(uint word) { return (word >> 5) << 2; }
    uint entry(uint word, uint n) { return t_tables.Load(table_at(word) + 4 * n); }
    uint plain_raw(uint word, uint at) {
        bool arena = int(word) < 0;
        ByteAddressBuffer b = ResourceDescriptorHeap[arena ? 606783 : word];
        return b.Load((arena ? word << 4 : t_shifts.Load(4 * word)) + at);
    }
    uint packed_raw(uint word, uint at) {
        bool arena = int(word) < 0;
        ByteAddressBuffer b = ResourceDescriptorHeap[arena ? 606783 : word & 0xfffffff];
        return b.Load((arena ? word << 4 : (word >> 28) * 4) + at);
    }
    struct Rows { uint4 row[16]; };
";

const READS: &str = "
    cbuffer W : register(b0) { uint4 w[2]; };
    ByteAddressBuffer taken : register(t128, space1);
    cbuffer Taken : register(b128, space1) { uint4 taken_rows[1]; };
    Buffer<float4> alone : register(t0, space2);
    Buffer<float4> first : register(t1, space2);
    Buffer<float4> second : register(t2, space2);
    ByteAddressBuffer raw_alone : register(t3, space2);
    Buffer<float4> third : register(t4, space2);
    ByteAddressBuffer raw_among : register(t5, space2);
    ByteAddressBuffer theirs : register(t3, space1);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(1, 1, 1)] void main() {
        o.Store(0, w[0].x);
        o.Store(4, raw(entry(w[0].y, 0), 4));
        o.Store(8, raw(entry(w[0].y, 1), 8));
        ConstantBuffer<Rows> c = ResourceDescriptorHeap[entry(w[0].y, 5)];
        o.Store(12, c.row[1].y);
        o.Store(16, raw(entry(w[0].z, 0), 0));
        o.Store(20, raw(entry(w[0].z, 1), 4));
        ConstantBuffer<Rows> d = ResourceDescriptorHeap[entry(w[0].z, 2)];
        o.Store(24, d.row[0].z);
        o.Store(28, taken.Load((w[1].x & 3) * 4));
        o.Store(32, taken_rows[0].w);
        o.Store(36, asuint(alone[1].x));
        o.Store(40, asuint(first[0].y));
        o.Store(44, asuint(second[0].z));
        o.Store(48, theirs.Load(4));
        o.Store(52, raw(entry(w[0].y, 6), 0));
        o.Store(56, w[1].y);
        // (Views in tables have their shifts from the top of the word down.)
        o.Store(60, raw_alone.Load((w[1].x >> 2 * (15 - 3) & 3) * 4 + 4));
        o.Store(64, raw_among.Load((w[1].x >> 2 * (15 - 5) & 3) * 4 + 4));
        o.Store(68, asuint(third[1].x));
    }";

/// Persistent views of the tests: bytes with their shift, numbers, constants.
fn persistent(d: &Desk) {
    let bytes = |address, shift| BufferView { unordered: false, form: Form::Raw, address, count: 64, shift, stride: 1 };
    let numbers = |address| BufferView { unordered: false, form: Form::Typed { format: 2, texel: 16 }, address, count: 8, shift: 0, stride: 0 };
    assert!(d.r.views.buffer(7, &bytes(HIGH + 0x100, 4)));
    assert!(d.r.views.buffer(8, &bytes(HIGH + 0x200, 8)));
    assert!(d.r.views.buffer(9, &numbers(HIGH + 0x300)));
    assert!(d.r.views.buffer(10, &numbers(HIGH + 0x400)));
    for (slot, at) in [(20, 0x1000), (22, 0x1100)] {
        d.r.views.describe(slot, &Says::Constant { address: HIGH + at, size: 256 });
        assert!(d.r.views.is_short(slot), "constants of the card's memory have a short address");
    }
    assert!(d.r.views.buffer(21, &bytes(HIGH + 0x500, 12)));
}

/// Every way a program gets at something, in a dispatch between draws; then what a change costs. Both kinds of programs: those that find
/// a raw view's shift in a list, and those that find it in the table's word.
#[test]
fn a_dispatch_reads_everything_the_engine_bound() {
    for (flags, raw) in [(0, "plain_raw"), (1, "packed_raw")] {
        let Some(code) = compiled("cs_6_6", &format!("#define raw {raw}\n{FINDS}{READS}")) else { return };
        if !reads(raw, flags, code) {
            return;
        }
    }
}

fn reads(name: &str, flags: u32, code: Vec<u8>) -> bool {
    let data = Data {
        stage: COMPUTE,
        // (Number, title's parameter, source, dword.)
        words: vec![
            [0, u32::from(CONSTANTS), FROM_CONSTANTS, 2],
            [1, u32::from(TABLE_A), TABLE, 0],
            [2, u32::from(TABLE_B), TABLE, 0],
            [4, 0, SHIFTS, 0],
            [5, u32::from(CONSTANTS), FROM_CONSTANTS, 0],
        ],
        roots: [vec![128], vec![ROOT_SRV, 252, 253, 128], vec![ROOT_UAV]],
        slot_views: vec![[u32::from(TABLE_A), 5], [u32::from(TABLE_B), 2]],
        cbvs: vec![[128, u32::from(TABLE_A), 4]],
        raw_srvs: vec![[128, u32::from(TABLE_A), 3, 0]],
        srvs: [(2, 10), (2, 10), (7, 10), (1, 11), (2, 10), (3, 11)].iter().zip(0..).map(|(&(entry, shape), n)| [n, u32::from(TABLE_A), entry, shape]).collect(),
        bundle: 2,
        flags,
        ..Data::default()
    };
    let object = Object { programs: vec![(5, 0xc0de)], parts: vec![] };
    let Some(mut d) = Desk::new(name, &[(0xc0de, 3, 0, data.written(), code)], &[object]) else { return false };
    persistent(&d);
    let floats = |f: [f32; 8]| f.map(f32::to_bits);
    d.write(HIGH + 0x100, &[0, 70, 71, 72, 73]);
    d.write(HIGH + 0x200, &[0, 0, 80, 81, 82]);
    d.write(HIGH + 0x300, &floats([0.0, 0.5, 0.0, 0.0, 9.25, 0.0, 0.0, 0.0]));
    d.write(HIGH + 0x400, &floats([0.0, 0.0, 10.5, 0.0, 0.0, 0.0, 0.0, 0.0]));
    d.write(HIGH + 0x500, &[0, 0, 0, 210, 211]);
    d.write(HIGH + 0x1000, &[200, 201]);
    d.write(HIGH + 0x1100, &[220, 221, 222]);
    // The first table is put together for the draw, the second is a run of persistent records from number 20 on.
    let a = d.layout(8, &[(3, 1), (4, 3), (5, 2), (6, 7)], &[], &[(1, 0), (2, 4), (9, 5), (11, 6)]);
    let b = d.layout(3, &[(3, 0), (3, 1), (3, 2)], &[], &[]);
    let program = d.m.take(0x130);
    [0xffu8, 0xff, TABLE_A, TABLE_B].iter().enumerate().for_each(|(i, s)| put(program + 0x108 + i, *s));
    put(program + 0xe8 + 16, a);
    put(program + 0xe8 + 24, b);
    put(program + 0x10e, [CONSTANTS, 4]);
    put(program + 0x110, [ROOT_SRV, 1]);
    put(program + 0x112, [ROOT_UAV, 1]);
    put(program + 0x120, 1usize);
    d.set(at::PROGRAM, program);
    [(3, 7), (4, 8), (5, 9), (6, 10)].iter().for_each(|&(slot, record)| d.bind(0, slot, d.record(record)));
    d.arena_words(0x40, &[11, 12, 13, 14]);
    d.arena_words(0x100, &[0, 0, 0, 42]);
    d.arena_words(0x200, &[0, 0, 0, 0, 0, 52]);
    d.constants(1, ARENA + 0x40, 16);
    // (The engine's own code names the arena by the processor's address in places.)
    d.constants(2, d.arena as u64 + 0x100, 16);
    d.constants(9, ARENA + 0x200, 64);
    let (ready, constants, shader, unordered) = Pipe::Compute.values();
    d.set(ready + 24, d.record(20) as u64 + 0x7000_0000_0000);
    d.set(constants, [1u32, 2, 1234, 4]);
    d.set(shader, HIGH + 0x204);
    d.set(unordered, RESULTS);

    // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    // (Nothing is bound to the slot of entry 6, and the engine has no null for it here: zero.)
    let mut want = [1234, 12, 72, 52, 200, 211, 222, 80, 42, 9.25f32.to_bits(), 0.5f32.to_bits(), 10.5f32.to_bits(), 80, 0, 1, 71, 81, 9.25f32.to_bits()];
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.ran.lock().unwrap().tokens.len(), d.count(|c| &c.lists), d.count(|c| &c.dispatches)), (1, 1, 1));

    // The same again: nothing is put together anew but what a new list has to have.
    unsafe {
        d.rec.dispatch([1, 1, 1], None);
        d.rec.tell();
        let before = [&d.r.counts.tables, &d.r.counts.table_words, &d.r.counts.runs].map(|c| c.load(Relaxed));
        d.rec.dispatch([1, 1, 1], None);
        d.rec.tell();
        assert_eq!([&d.r.counts.tables, &d.r.counts.table_words, &d.r.counts.runs].map(|c| c.load(Relaxed)), before);
        // Other constants for the next one: the table is another, and only it.
        d.arena_words(0x300, &[0, 99]);
        d.constants(1, ARENA + 0x300, 16);
        d.raise(engine::table_bits(2));
        d.set(constants + 8, 77u32);
        d.rec.dispatch([1, 1, 1], None);
        d.rec.tell();
        assert_eq!(d.count(|c| &c.tables), before[0] + 1);
    }
    (want[0], want[1]) = (77, 99);
    assert_eq!(d.results(want.len()), want);

    // A wait the engine puts into its list ends ours: what comes is another, of the same list of its.
    unsafe {
        d.rec.end();
        d.set(constants + 8, 78u32);
        d.rec.dispatch([1, 1, 1], None);
        want[0] = 78;
        assert_eq!(d.results(want.len()), want);
        let tokens = d.ran.lock().unwrap().tokens.clone();
        assert!(tokens.len() > 2 && tokens.iter().all(|t| *t == tokens[0]), "{tokens:x?}");
    }

    // The number of groups by an address of the card's: none is a dispatch of nothing.
    d.write(HIGH + 0x2000, &[0, 1, 1, 1, 1, 1]);
    let looks = crate::render::sheet::Programs::new(&d.gpu.device).unwrap();
    listing::begin(&d.gpu.device, &looks).unwrap();
    unsafe {
        d.set(constants + 8, 79u32);
        d.rec.dispatch([0; 3], Some((HIGH + 0x2000, 0)));
        assert_eq!(d.results(want.len()), want);
        d.rec.dispatch([0; 3], Some((HIGH + 0x200c, 0)));
        want[0] = 79;
        assert_eq!(d.results(want.len()), want);
    }
    // (And both are in the list of the frame, with the numbers the card used.)
    let list = listing::end().unwrap().text().unwrap();
    let mut lines: Vec<&str> = list.lines().collect();
    // (First the lists in the order they ran in: each dispatch had one to itself.)
    let ran = lines.remove(0).strip_prefix("RAN ").unwrap();
    assert_eq!(lines.len(), 2, "{list}");
    assert_eq!(ran, lines.iter().map(|l| l.split('.').next().unwrap()).collect::<Vec<_>>().join(" "));
    let bytes = d.r.bytes_at(HIGH + 0x2000, 24);
    assert!(bytes.starts_with("     0: 00000000 00000001 00000001 00000001 | 0.000000e0 1.4") && bytes.lines().count() == 2, "{bytes}");
    for (line, end) in lines.iter().zip([format!("dispatch at {:#x}", HIGH + 0x2000), format!("dispatch at {:#x}", HIGH + 0x200c)]) {
        assert!(line.contains(" cs=") && line.contains(&end), "{line}");
    }
    assert!(lines[0].ends_with(" ARGS [0, 1, 1]") && lines[1].ends_with(" ARGS [1, 1, 1]"), "{list}");
    println!("{list}");
    // Constants that begin between two multiples of 256, as in the game's files: read by their address, and from one copy both as a root
    // view and through a slot, for as long as nobody writes them.
    let between = HIGH + 0x1250;
    d.write(between, &[600, 601, 602, 603, 604, 605]);
    d.r.views.describe(23, &Says::Constant { address: between, size: 64 });
    put(d.record(23), constant_record(between, 64));
    [1, 2, 9].iter().for_each(|&slot| d.bind(2, slot, d.record(23)));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (601, 603, 605);
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.r.kept.numbers(), d.count(|c| &c.beside)), ((1, 0, 0), 0));
    // (`results` ran the list: the next one asks again.)
    for (n, first) in [600u32, 610].into_iter().enumerate() {
        d.write(between, &[first, first + 1, first + 2, first + 3, first + 4, first + 5]);
        d.raise(engine::table_bits(2));
        unsafe { d.rec.dispatch([1, 1, 1], None) };
        (want[1], want[8], want[3]) = (first + 1, first + 3, first + 5);
        assert_eq!(d.results(want.len()), want);
        assert_eq!((d.r.kept.numbers(), d.count(|c| &c.beside)), ((1, n as u64 + 1, 0), 0));
    }
    // Constants in the title's own memory, which has no short address: a draw's own (one copy for the list), and those a record keeps.
    let own = d.m.take(3 << 16).next_multiple_of(1 << 16);
    put(own + 0x50, [700u32, 701, 702, 703, 704, 705]);
    put(own + 0x150, [800u32, 801, 802, 803, 804, 805]);
    [1, 2, 9].iter().for_each(|&slot| d.constants(slot, own as u64 + 0x50, 64));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (701, 703, 705);
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.count(|c| &c.beside), d.count(|c| &c.beside_bytes)), (1, 64));
    put(d.record(24), constant_record(own as u64 + 0x150, 64));
    d.r.views.describe(24, &Says::Constant { address: own as u64 + 0x150, size: 64 });
    // (Copied with the record: what the engine does there afterwards belongs to another.)
    put(own + 0x150, [0u32; 6]);
    [1, 2, 9].iter().for_each(|&slot| d.bind(2, slot, d.record(24)));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (801, 803, 805);
    assert_eq!(d.results(want.len()), want);
    assert_eq!((d.count(|c| &c.beside), d.r.kept.numbers().0), (1, 1));
    // The engine's own record for no constants, copied into a slot: nought, and nothing is said about it.
    let none = [u32::from_le_bytes(*b"vVIE"), 0x17ae, 1, 0, 0, 0, 0, 0];
    let engines = d.m.of(none);
    put(d.r.engine.nulls[2], engines);
    put(d.record(25), none);
    unsafe { d.r.views.record(25, d.record(25) as u64) };
    [1, 2, 9].iter().for_each(|&slot| d.bind(2, slot, d.record(25)));
    d.raise(engine::table_bits(2));
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    (want[1], want[8], want[3]) = (0, 0, 0);
    assert_eq!(d.results(want.len()), want);
    d.rec.segment();
    d.r.frame();
    d.quiet();
    true
}

/// Counts its groups, and has a table it finds its pictures in.
const COUNTS: &str = "
    cbuffer W : register(b0) { uint4 w[1]; };
    ByteAddressBuffer t_tables : register(t252, space1);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(1, 1, 1)] void main() { o.InterlockedAdd(t_tables.Load((w[0].x >> 5) << 2) == 0xffffffff ? 4 : 0, 1); }";

/// The water's reflections ([`super::super::water`]): where what is read is as large as what is written, the groups are those of the record before the
/// one the title names. For that program alone, and only inside the buffer.
#[test]
fn the_water_has_the_groups_for_the_whole_picture() {
    use super::super::records::{NOWHERE, of_object};
    use super::super::resources::Name;
    const OTHER: u64 = 0xc0de;
    let Some(code) = compiled("cs_6_6", COUNTS) else { return };
    let data = Data { stage: COMPUTE, words: vec![[0, u32::from(TABLE_B), TABLE, 0]], roots: [vec![], vec![252], vec![ROOT_UAV]], ..Data::default() };
    let programs = [OTHER, water::RESOLVE].map(|hash| (hash, 3, 0, data.written(), code.clone()));
    let objects = [OTHER, water::RESOLVE].map(|hash| Object { programs: vec![(5, hash)], parts: vec![] });
    let Some(mut d) = Desk::new("water", &programs, &objects) else { return };
    // A record for five groups, and 64 bytes behind it the one the title names, for three.
    d.write(HIGH + 0x2000, &[5, 1, 1]);
    d.write(HIGH + 0x2040, &[3, 1, 1]);
    let layout = d.layout(17, &[(3, water::TRACED)], &[(4, water::WRITTEN)], &[]);
    let program = d.m.take(0x130);
    [0xffu8, 0xff, 0xff, water::TABLE].iter().enumerate().for_each(|(i, s)| put(program + 0x108 + i, *s));
    put(program + 0xe8 + 24, layout);
    put(program + 0x112, [ROOT_UAV, 1]);
    d.set(at::PROGRAM, program);
    d.set(Pipe::Compute.values().3, RESULTS);
    let mut picture = |unordered: bool, width: u32, height: u32| {
        let api = api::plain([3, 0, 0, 0, width, 0, height, 1 | 1 << 16, 28, 1, 0, 0, 0, 0], HIGH + 0x8000);
        let mut desc = [28, 4, 0, 0, 0, 0, 0, 0, 0, 0];
        if !unordered {
            (desc[2], desc[5]) = (0x1688, 1);
        }
        d.m.of(of_object(unordered, Name::of(api), Some(&desc), NOWHERE).expect("a record"))
    };
    let (whole, half, written) = (picture(false, 64, 32), picture(false, 32, 16), picture(true, 64, 32));
    let mut before = 0;
    for (object, traced, room, want) in [(2, whole, 0x40, 5), (2, half, 0x40, 3), (2, whole, 0x20, 3), (1, whole, 0x40, 3), (2, whole, 0x2040, 5)] {
        put(program + 0x120, object as usize);
        d.bind(0, 3, traced);
        d.bind(1, 4, written);
        d.raise(engine::table_bits(2));
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { d.rec.dispatch([0; 3], Some((HIGH + 0x2040, room))) };
        let count = d.results(1)[0];
        assert_eq!(count - before, want, "program {object}, {room:#x} bytes before");
        before = count;
    }
    d.rec.segment();
    d.r.frame();
    d.quiet();
}

/// The small copy of the sun's shadow maps ([`super::sun_copy`]): the log says that it has not been made, and then what is in it, by map and level.
#[test]
fn the_log_says_what_is_in_the_small_copy_of_the_suns_shadow_maps() {
    use super::super::{sun_tiles, textures::UNORDERED};
    const MAKES: u64 = 0x07f4_51a1_4b13_fecb;
    const NOTHING: &str = "RWByteAddressBuffer o : register(u4, space1); [numthreads(1, 1, 1)] void main() { o.Store(0, 1); }";
    let Some(code) = compiled("cs_6_0", NOTHING) else { return };
    let data = |uavs| Data { stage: COMPUTE, uavs, roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::default() }.written();
    let sorts = sun_tiles::PROGRAMS[1];
    let programs = [(MAKES, 3, 0, data(vec![[0, 1, 0, 2]]), code.clone()), (sorts, 3, 0, data(vec![]), code)];
    let objects = [MAKES, sorts].map(|hash| Object { programs: vec![(5, hash)], parts: vec![] });
    let Some(mut d) = Desk::new("small-copy", &programs, &objects) else { return };
    d.set(Pipe::Compute.values().3, RESULTS);
    // Four maps of 64 by 64 below each other.
    let shape = [3, 0, 0, 0, 64, 0, 256, 1 | 7 << 16, 34, 1, 0, 0, UNORDERED, 0u32];
    let texture = api::plain(shape, 0);
    d.r.views.own(30, texture, &shape, None, false);
    d.r.views.own(31, texture, &shape, None, true);
    let mut desc = [34, 4, 0, 0, 0, 0, 0, 0, 0, 0];
    put(d.record(31), super::super::records::of_object(true, resources::Name::of(texture), Some(&desc), super::super::records::NOWHERE).unwrap());
    (desc[2], desc[5]) = (0x1688, 7);
    put(d.record(30), super::super::records::of_object(false, resources::Name::of(texture), Some(&desc), super::super::records::NOWHERE).unwrap());
    d.bind(0, 4, d.record(30));
    d.bind(1, 6, d.record(31));
    d.arena_words(0x100, &[4]);
    d.arena_words(0x400 + 18 * 16, &[0, 1]);
    d.constants(2, ARENA + 0x100, 64);
    d.constants(4, ARENA + 0x400, 512);
    let tables = [d.layout(1, &[], &[(6, 0)], &[]), d.layout(42, &[(4, 41)], &[], &[]), d.layout(16, &[], &[], &[(2, 14), (4, 15)])];
    let mut program = |slots: [u8; 4], layouts: &[usize], object: usize| {
        let program = d.m.take(0x130);
        layouts.iter().enumerate().for_each(|(i, l)| put(program + 0xe8 + 8 * i, *l));
        put(program + 0x108, slots);
        put(program + 0x112, [ROOT_UAV, 1]);
        put(program + 0x120, object);
        program
    };
    let [makes, sorts] = [program([1, 0xff, 0xff, 0xff], &tables[..1], 1), program([0, 1, 0xff, 0xff], &tables[1..], 2)];
    let run = |d: &mut Desk, program: usize| {
        d.set(at::PROGRAM, program);
        d.raise(engine::table_bits(2));
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { d.rec.dispatch([1, 1, 1], None) };
    };
    let said = || {
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(10) {
            if let Some(line) = sun_copy::line() {
                return line;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("nothing was said");
    };
    // Nobody has done anything with it: its views show nothing.
    sun_copy::afresh();
    run(&mut d, sorts);
    let line = said();
    assert!(line.contains("no texture, and it HAS NOT BEEN MADE; the engine goes by it;") && line.contains("ran never/never/never/never/never frames"), "{line}");
    run(&mut d, makes);
    sun_copy::afresh();
    run(&mut d, makes);
    run(&mut d, sorts);
    let line = said();
    assert!(line.contains("ran 0/never/never/never/never frames before, 1 of their views showed something else then (1 ever); nothing to look at"), "{line}");

    // The engine says that shaders write it. The third map has nothing in it, but for the last level, which has two rows for all four.
    d.rec.first_use(texture, [0xffff; 3], true);
    let tex = d.r.textures.get(texture).expect("it is there now");
    for level in 0..7 {
        let [width, height] = [64u32 >> level, 256 >> level];
        let rows = (0..height).flat_map(|y| (0..width).map(move |_| if height >= 8 && 4 * y / height == 2 { 0u32 } else { 0x3a00_3400 + y * 4 / height }));
        d.gpu.write_level((&tex.resource, level), 34, [width, height], &rows.flat_map(u32::to_le_bytes).collect::<Vec<u8>>());
    }
    sun_copy::afresh();
    run(&mut d, makes);
    run(&mut d, sorts);
    d.rec.end();
    let line = said();
    println!("{line}");
    assert!(line.contains(&format!("tex{}, 64x256 with 7 levels in format 34; the engine goes by it; the five programs that make it ran 0/never", tex.id)), "{line}");
    assert!(line.contains(" 0 of their views showed something else then (0 ever); map 1 from 0.2500 to 0.7500, nothing in 0/0/0/0/0/0/0% by level; map 2"), "{line}");
    assert!(line.contains("map 3 from 0.0000 to 0.0000, nothing in 100/100/100/100/100/100/0% by level; map 4 from 0.25"), "{line}");
    // It is looked at once, and not again at once.
    run(&mut d, sorts);
    assert_eq!(d.results(1), [1]);
    d.rec.segment();
    d.r.frame();
    d.quiet();
}

/// What a program writes where the engine has bound nothing is dropped: into one view alone, and into one beside another that is there.
#[test]
fn what_is_written_where_nothing_is_bound_is_dropped() {
    const ALONE: &str = "
        RWTexture2D<unorm float4> nothing : register(u0, space2);
        RWByteAddressBuffer o : register(u4, space1);
        [numthreads(1, 1, 1)] void main() { nothing[uint2(0, 0)] = 1; o.Store(0, 5); }";
    const BESIDE: &str = "
        RWByteAddressBuffer there : register(u0, space2);
        RWTexture3D<uint> nothing : register(u1, space2);
        RWByteAddressBuffer o : register(u4, space1);
        [numthreads(1, 1, 1)] void main() { there.Store(4, 7); nothing[uint3(0, 0, 0)] = 9; o.Store(4, 6 + nothing[uint3(0, 0, 0)]); }";
    let (Some(alone), Some(beside)) = (compiled("cs_6_0", ALONE), compiled("cs_6_0", BESIDE)) else { return };
    let a = u32::from(TABLE_A);
    let data = |uavs| Data { stage: COMPUTE, uavs, roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::default() }.written();
    let programs = [(0x61, 3, 0, data(vec![[0, a, 1, 2]]), alone), (0x62, 3, 0, data(vec![[0, a, 0, 11], [1, a, 1, 0x84]]), beside)];
    let objects = [0x61, 0x62].map(|hash| Object { programs: vec![(5, hash)], parts: vec![] });
    let Some(mut d) = Desk::new("nothing", &programs, &objects) else { return };
    let there = BufferView { unordered: true, form: Form::Raw, address: RESULTS + 0x10, count: 4, shift: 0, stride: 1 };
    assert!(d.r.views.buffer(7, &there));
    let layout = d.layout(2, &[], &[(2, 0), (3, 1)], &[]);
    d.bind(1, 2, d.record(7));
    d.set(Pipe::Compute.values().3, RESULTS);
    for object in [1usize, 2] {
        let program = d.m.take(0x130);
        put(program + 0xe8, layout);
        put(program + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
        put(program + 0x112, [ROOT_UAV, 1]);
        put(program + 0x120, object);
        d.set(at::PROGRAM, program);
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { d.rec.dispatch([1, 1, 1], None) };
    }
    assert_eq!(d.results(8), [5, 6, 0, 0, 0, 7, 0, 0]);
    d.rec.segment();
    d.r.frame();
    d.quiet();
}

/// What the player wants the textures under an upscaler to be like is so for the next program that reads one, with the samplers that are there. The
/// samplers the engine has for other things stay.
#[test]
fn textures_are_as_soft_as_the_player_wants_them() {
    use super::super::{samplers::tests::described, views::Writer};
    // Each sees 8 texels between two pixels, which is the fourth level, and says which one it gets.
    const READS: &str = "
        Texture2D<float4> levels : register(t0, space2);
        SamplerState upscalers : register(s0, space2);
        SamplerState other : register(s1, space2);
        RWByteAddressBuffer o : register(u4, space1);
        uint level(SamplerState s) { return uint(levels.SampleGrad(s, 0.5, float2(0.25, 0), float2(0, 0.25)).r * 255 + 0.5); }
        [numthreads(1, 1, 1)] void main() { o.Store2(0, uint2(level(upscalers), level(other))); }";
    let Some(code) = compiled("cs_6_0", READS) else { return };
    let (srvs, samplers) = (vec![[0, u32::from(TABLE_A), 0, 2]], vec![[0, 0xff, 3, 2]]);
    let data = Data { stage: COMPUTE, srvs, samplers, roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::default() };
    let Some(mut d) = Desk::new("softer", &[(0x71, 3, 0, data.written(), code)], &[Object { programs: vec![(5, 0x71)], parts: vec![] }]) else { return };
    let shape = [3, 0, 0, 0, 32, 0, 32, 1 | 6 << 16, 28, 1, 0, 0, 0, 0u32];
    let texture = api::plain(shape, 0);
    let tex = d.r.textures.of(texture, &shape).expect("the texture");
    for level in 0..6 {
        let size = 32 >> level;
        d.gpu.write_level((&tex.resource, level), 28, [size; 2], &level.to_le_bytes().repeat((size * size) as usize));
    }
    d.r.views.own(30, texture, &shape, None, false);
    let writer = Writer::new(d.r.views.clone(), 0);
    for (slot, added) in [(3, [0.0f32, -2.0]), (4, [-1.0, 0.0])] {
        let mut words = described([0, 0, 1], 0, 0);
        words[11..13].copy_from_slice(&added.map(f32::to_bits));
        let record = d.m.take(16) as u64;
        writer.sampler(record, &words);
        // SAFETY: a record of this test's, just written.
        unsafe { d.r.views.sampler_record(slot, record) };
    }
    let layout = d.layout(1, &[(4, 0)], &[], &[]);
    let program = d.m.take(0x130);
    put(program + 0xe8, layout);
    put(program + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
    put(program + 0x112, [ROOT_UAV, 1]);
    put(program + 0x120, 1usize);
    d.set(at::PROGRAM, program);
    d.set(Pipe::Compute.values().3, RESULTS);
    d.bind(0, 4, d.record(30));
    for (softer, level) in [(None, 1), (Some(1.0), 2), (Some(2.0), 3), (None, 1)] {
        match softer {
            Some(levels) => d.r.views.softens(levels),
            // (With each frame as F10 says, which is as the engine wants it.)
            None => d.r.frame(),
        }
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { d.rec.dispatch([1, 1, 1], None) };
        assert_eq!(d.results(2), [level, 2], "{softer:?} levels softer");
    }
    d.rec.segment();
    d.r.frame();
    d.quiet();
}

const PLACES: &str = "
    cbuffer W : register(b0) { uint4 w[1]; };
    struct I { float2 at : POSITION; float4 colour : COLOR; };
    struct O { float4 at : SV_Position; float4 colour : TEXCOORD0; };
    O main(I i) { O o; o.at = float4(i.at, asfloat(w[0].x), 1); o.colour = i.colour; return o; }";
const COLOURS: &str = "
    cbuffer W : register(b0) { uint4 w[1]; };
    float4 main(float4 at : SV_Position, float4 colour : TEXCOORD0) : SV_Target {
        #ifdef QUAD
        if ((w[0].y >> ((uint(at.x) & 1) | (uint(at.y) & 1) << 1) & 1) == 0) discard;
        #endif
        return colour + float4(asfloat(plain_raw(entry(w[0].x, 0), 0)), 0, 0, 0); }";
/// Shows the depth it is tested against.
const SHOWS_DEPTH: &str = "
    Texture2D<float> depth : register(t0, space2);
    float4 main(float4 at : SV_Position, float4 colour : TEXCOORD0) : SV_Target { return float4(depth[uint2(at.xy)].xxx, 1); }";
const READS_PICTURE: &str = "
    Texture2D<float4> picture : register(t0, space2);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) {
        uint4 c = uint4(picture[p] * 255 + 0.5);
        o.Store(4 * (p.y * 8 + p.x), c.x | c.y << 8 | c.z << 16 | c.w << 24); }";
const WRITES_PICTURE: &str = "
    RWTexture2D<unorm float4> picture : register(u0, space2);
    [numthreads(8, 8, 1)] void main(uint2 p : SV_DispatchThreadID) { picture[p] = float4(p.x / 255.0, p.y / 255.0, 0, 1); }";

const RED: u32 = 0xff00_00ff;
const GREEN: u32 = 0xff00_ff00;
const BLUE: u32 = 0xffff_0000;
const MAGENTA: u32 = 0xffff_00ff;

/// More groups than a PC promises run in parts ([`super::super::parts`]), each of which knows its first: together they are the groups that were asked for. What
/// comes behind them in the list has its own pipeline and arguments again.
#[test]
fn a_dispatch_of_more_groups_than_a_pc_promises_runs_in_parts() {
    // (One of those the engine has too many groups for. There are four parts for it with a picture of 3840x2160.)
    const GATHERS: u64 = 0x2dc3_64df_5d32_78b8;
    const OTHER: u64 = 0xc0de;
    const FIRST_GROUP_X: u32 = 6 + 0x104;
    const ADDS: &str = "
        cbuffer W : register(b0) { uint4 w[1]; };
        RWByteAddressBuffer o : register(u4, space1);
        [numthreads(1, 1, 1)] void main(uint3 group : SV_GroupID) {
            uint n = group.x + w[0].x;
            o.InterlockedAdd(0, n);
            o.InterlockedMax(4, n);
            o.InterlockedAdd(8 + 4 * (w[0].x / 65535), 1);
        }";
    let Some(code) = compiled("cs_6_6", ADDS) else { return };
    let data = Data { stage: COMPUTE, words: vec![[0, 0, FIRST_GROUP_X, 0]], roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::default() };
    let programs = [OTHER, GATHERS].map(|hash| (hash, 3, 0, data.written(), code.clone()));
    let objects = [OTHER, GATHERS].map(|hash| Object { programs: vec![(5, hash)], parts: vec![] });
    let Some(mut d) = Desk::new("parts", &programs, &objects) else { return };
    let [other, gathers] = [1usize, 2].map(|object| {
        let program = d.m.take(0x130);
        [0xffu8; 4].iter().enumerate().for_each(|(i, s)| put(program + 0x108 + i, *s));
        put(program + 0x112, [ROOT_UAV, 1]);
        put(program + 0x120, object);
        program
    });
    d.set(Pipe::Compute.values().3, RESULTS);
    // (On four bytes, not on sixteen.)
    d.write(HIGH + 0x2004, &[65_538, 1, 1, 5, 1, 1]);
    let sum = |groups: u32| (0..groups).fold(0u32, u32::wrapping_add);
    // SAFETY: the context is as the engine leaves it before each dispatch, and this is its thread.
    unsafe {
        d.set(at::PROGRAM, gathers);
        d.rec.dispatch([0; 3], Some((HIGH + 0x2004, 4)));
        assert_eq!(d.results(6), [sum(65_538), 65_537, 65_535, 3, 0, 0]);
        // Few groups, by the same program; then the numbers in the call; then few of another program's, without parts. All in one list.
        d.rec.dispatch([0; 3], Some((HIGH + 0x2010, 16)));
        d.set(at::PROGRAM, other);
        d.rec.dispatch([65_536, 1, 1], None);
        d.rec.dispatch([7, 1, 1], None);
        d.rec.dispatch([0; 3], Some((HIGH + 0x2010, 16)));
    }
    let all = sum(65_538).wrapping_add(sum(5)).wrapping_add(sum(65_536)).wrapping_add(sum(7)).wrapping_add(sum(5));
    assert_eq!(d.results(6), [all, 65_537, 2 * 65_535 + 5 + 7 + 5, 3 + 1, 0, 0]);
    assert_eq!((d.count(|c| &c.dispatches), d.count(|c| &c.left_out), d.count(|c| &c.indirect)), (5, 0, 4 + 4 + 1));
    d.rec.segment();
    d.r.frame();
    d.quiet();
}

/// A pipeline of the test: the console's topology, the pixel program, whether depth is written (else tested: at least as near as what is
/// there), whether it has bounds.
fn drawing(topology: u32, pixel: u64, writes: bool) -> Object {
    let mut inputs = words(&[2]);
    for (name, rest) in [(&b"POSITION\0"[..], [0, 16, 0, 0, 0, 0]), (b"COLOR\0", [0, 2, 1, 0, 0, 0])] {
        inputs.extend(words(&[name.len() as u32]));
        inputs.extend(name);
        inputs.extend(words(&rest));
    }
    Object {
        programs: vec![(0, 0x51), (1, pixel)],
        parts: vec![
            (10, words(&[3, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0])),
            (12, inputs),
            (14, words(&[topology])),
            (15, words(&[28, 0, 0, 0, 0, 0, 0, 0, 1])),
            (16, words(&[40])),
            (21, words(&[1, u32::from(writes), if writes { 8 } else { 7 }, 0, 0xffff, 1, 1, 1, 8, 1, 1, 1, 8, 1, 0])),
        ],
    }
}

/// Draws of every kind into one picture, read by a dispatch after a barrier of the engine's.
#[test]
fn draws_of_every_kind_make_the_picture_they_should() {
    let quad = format!("#define QUAD\n{FINDS}{COLOURS}");
    let sources = [("vs_6_0", PLACES), ("ps_6_6", &format!("{FINDS}{COLOURS}")), ("ps_6_6", &quad), ("ps_6_0", SHOWS_DEPTH), ("cs_6_0", READS_PICTURE), ("cs_6_0", WRITES_PICTURE)];
    let code: Vec<_> = sources.iter().map_while(|(profile, source)| compiled(profile, source)).collect();
    let Ok([places, colours, masked, shows, picture, writes]) = <[Vec<u8>; 6]>::try_from(code) else { return };
    let table = [0, u32::from(TABLE_A), TABLE, 0];
    let system = [vec![], vec![252, 253], vec![]];
    let a = u32::from(TABLE_A);
    let programs = [
        (0x51, 1, 0, Data { words: vec![[0, u32::from(CONSTANTS), FROM_CONSTANTS, 1]], ..Data::of(VERTEX) }.written(), places),
        (0x52, 2, 0, Data { words: vec![table], roots: system.clone(), ..Data::of(PIXEL) }.written(), colours),
        (0x52, 0, 0, Data { words: vec![table, [1, 0, MASK, 0]], roots: system, ..Data::of(PIXEL) }.written(), masked),
        (0x53, 2, 0, Data { srvs: vec![[0, a, 1, 2]], ..Data::of(PIXEL) }.written(), shows),
        (0x54, 3, 0, Data { srvs: vec![[0, a, 0, 2]], roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::of(COMPUTE) }.written(), picture),
        (0x55, 3, 0, Data { uavs: vec![[0, a, 1, 2]], ..Data::of(COMPUTE) }.written(), writes),
    ];
    let objects = [
        drawing(19, 0x52, true),
        drawing(32, 0x52, true),
        drawing(3, 0x52, true),
        drawing(3, 0x53, false),
        Object { programs: vec![(5, 0x54)], parts: vec![] },
        Object { programs: vec![(5, 0x55)], parts: vec![] },
    ];
    let Some(mut d) = Desk::new("draws", &programs, &objects) else { return };
    // The engine's records of pipelines: made (its sign), and the API's object.
    let pipelines: Vec<usize> = (1..=4usize)
        .map(|object| {
            let p = d.m.take(0x40);
            put(p + 0x1d, 0x80u8);
            put(p + 0x38, object);
            p
        })
        .collect();
    // Both kinds of programs have one table: constants, a texture or two.
    let of_draws = d.layout(2, &[(4, 1)], &[], &[(1, 0)]);
    let of_dispatches = d.layout(2, &[(6, 0)], &[(2, 1)], &[]);
    let layout = d.m.take(0x90);
    put(layout + 0x30, of_draws);
    put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
    put(layout + 0x56, [CONSTANTS, 2]);
    // (Looked up, the pipeline is the one for triangles.)
    put(layout + 0x80, pipelines[2]);
    d.set(at::LAYOUT, layout);
    let compute = [5usize, 6].map(|object| {
        let p = d.m.take(0x130);
        put(p + 0xe8, of_dispatches);
        put(p + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
        put(p + 0x112, [ROOT_UAV, 1]);
        put(p + 0x120, object);
        p
    });
    d.set(Pipe::Compute.values().3, RESULTS);

    // The pictures: what the draws go to, their depth, and one a dispatch writes.
    let shape = |format, flags| [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, format, 1, 0, 0, flags, 0u32];
    let [colour, depth, other] = [(28, TARGET), (40, DEPTH), (28, UNORDERED)].map(|(format, flags)| api::plain(shape(format, flags), 0));
    let onto = d.onto(0, colour, false, None);
    let deep = d.onto(0, depth, true, None);
    // Tested only: bit 0 of the third word.
    let tested = d.onto(0, depth, true, Some([40, 3, 1, 0, 0, 0]));
    d.r.views.own(30, colour, &shape(28, TARGET), None, false);
    d.r.views.own(31, depth, &shape(40, DEPTH), Some(&[41, 4, 0x1688, 0, 0, 1, 0, 0, 0, 0]), false);
    d.r.views.own(32, other, &shape(28, UNORDERED), Some(&[28, 4, 0, 0, 0, 0, 0, 0, 0, 0]), true);
    d.r.views.own(33, other, &shape(28, UNORDERED), None, false);
    d.set(at::TARGETS, onto);
    d.set(at::TARGET_COUNT, 1u32);
    d.set(at::DEPTH, deep);
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);

    // Vertices: three corners of all of it, four of its left half, a triangle over all of it.
    let places: [[f32; 2]; 10] =
        [[-1.0, 1.0], [-1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [0.0, 1.0], [0.0, -1.0], [-1.0, -1.0], [-1.0, 1.0], [3.0, 1.0], [-1.0, -3.0]];
    let colours = |n| [f32::from(n < 3), f32::from((3..7).contains(&n)), f32::from(n >= 7), 1.0];
    d.write(HIGH, &places.concat().iter().map(|f| f.to_bits()).collect::<Vec<_>>());
    d.write(HIGH + 0x100, &(0..10).flat_map(colours).map(f32::to_bits).collect::<Vec<_>>());
    d.write(HIGH + 0x400, &[1 << 16, 2, 2 | 3 << 16]);
    d.write(HIGH + 0x500, &[8 << 16 | 7, 9]);
    let buffer = |d: &mut Desk, address: u64, count: u32, stride: u16| {
        let o = d.m.take(0x40);
        put(o + 0x38, address);
        put(o + 8, count);
        // (Some engine buffers have more in the bits above.)
        put(o + 0xc, stride | 0x3000);
        o
    };
    let (of_places, of_colours) = (buffer(&mut d, HIGH, 10, 8), buffer(&mut d, HIGH + 0x80, 288, 1));
    // A place with nothing in it: the engine moves the rest up. The colours begin 128 bytes into their buffer.
    d.set(at::VERTEX, [of_places, 0, of_colours]);
    d.set(at::VERTEX_COUNT, 3u32);
    d.set(at::VERTEX_PLACE, [8u64, 0, 0x80 << 32 | 16]);
    let quads = buffer(&mut d, HIGH + 0x400, 6, 2);
    put(d.r.engine.quad_indices, quads);
    let own = buffer(&mut d, HIGH + 0x500, 3, 2);
    d.set(at::INDEX, own);
    d.arena_words(0x40, &[0f32.to_bits()]);
    d.arena_words(0x80, &[1f32.to_bits()]);
    d.constants(1, ARENA + 0x40, 16);
    d.bind(0, 4, d.record(31));
    let constants = Pipe::Graphics.values().1;
    let rows = |d: &Desk, from: i32, to: i32| d.set(at::SCISSOR, [0, from, 8, to - from]);

    // SAFETY: the context is as the engine leaves it before each draw, and this is its thread.
    unsafe {
        d.set(constants, [0u32, 0.6f32.to_bits()]);
        // All of it red, by three corners; wider than the viewport, as passes leave it that want no scissor.
        d.set(at::SCISSOR, [0i32, 0, 16384, 16384]);
        d.set(at::PIPELINE, pipelines[0]);
        d.set(at::TOPOLOGY, engine::RECTANGLES);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 });
        // The left half green, by four.
        d.set(at::PIPELINE, pipelines[1]);
        d.set(at::TOPOLOGY, engine::QUADS);
        d.rec.draw(Work::Vertices { count: 4, instances: 1, first: 3 });
        // Two rows blue, by indices, with the pipeline looked up.
        d.set(at::PIPELINE, 0usize);
        d.set(at::TOPOLOGY, 4u8);
        d.raise(engine::PIPELINE);
        rows(&d, 0, 2);
        d.rec.draw(Work::Indices { count: 3, instances: 1, first: 0, base: 0 });
        // Two rows with other constants, by arguments of the card's.
        d.write(HIGH + 0x600, &[3, 1, 7, 0]);
        d.constants(1, ARENA + 0x80, 16);
        d.raise(engine::table_bits(0));
        rows(&d, 6, 8);
        d.rec.draw(Work::Indirect { kind: 0, address: HIGH + 0x600 });
        // In two more only the second pixel of each four.
        d.set(at::QUAD_MASK, 0xffff_0000u64);
        rows(&d, 4, 6);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        // None of them: nothing to draw.
        d.set(at::QUAD_MASK, 0u64);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        assert_eq!(d.count(|c| &c.masked), 1);
        d.set(at::QUAD_MASK, u64::MAX);
        // The depth there is out of these bounds: nothing.
        d.set(at::DEPTH_STATE, 1u16);
        d.set(at::DEPTH_BOUNDS, [0.75f32, 1.0]);
        rows(&d, 0, 8);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        d.set(at::DEPTH_STATE, 0u16);
        // The depth on the picture where it is tested against: in the two last columns. (This one and the next are written down.)
        let looks = crate::render::sheet::Programs::new(&d.gpu.device).unwrap();
        listing::begin(&d.gpu.device, &looks).unwrap();
        d.set(at::DEPTH, tested);
        d.set(at::PIPELINE, pipelines[3]);
        d.raise(engine::PIPELINE | engine::TARGETS);
        d.set(at::SCISSOR, [6i32, 0, 2, 8]);
        d.set(constants, [0u32, 0.75f32.to_bits()]);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
        // Farther than what is there: nothing.
        d.set(at::SCISSOR, [0i32, 0, 8, 8]);
        d.set(constants, [0u32, 0.25f32.to_bits()]);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 7 });
    }
    d.rec.tell();
    assert_eq!((d.count(|c| &c.draws), d.count(|c| &c.left_out)), (8, 1), "{}", d.r.line());
    let mut want = [[0u32; 8]; 8];
    for (y, row) in want.iter_mut().enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
            *p = match (x, y) {
                // (0.6 of 255.)
                (6.., _) => 0xff99_9999,
                (_, 0..2) => BLUE,
                (_, 6..) => MAGENTA,
                (_, 4..6) if x & 1 == 1 && y & 1 == 0 => MAGENTA,
                (0..4, _) => GREEN,
                _ => RED,
            };
        }
    }

    // A dispatch reads the picture: the engine says so first, by a record among its barriers.
    let barrier = |d: &mut Desk, object: usize, from: u32, to: u32| {
        let record = d.m.take(64);
        put(record + 0x10, [from, to]);
        put(record + 0x18, object);
        put(record + 0x20, [u32::MAX, 0, 0, 0, 0, 0]);
        let b = engine::GRAPHICS_BLOCK;
        d.set(b + block::GROUPS, [1u32, 1]);
        d.set(b + block::GROUPS + 8, record);
        d.set(b + block::GROUP_COUNT, 1u32);
    };
    let picture = |d: &mut Desk, slot: u32| {
        d.set(at::PROGRAM, compute[0]);
        d.bind(0, 6, d.record(slot));
        d.raise(engine::table_bits(0));
        // SAFETY: as above.
        unsafe { d.rec.dispatch([1, 1, 1], None) };
        let all = d.results(64);
        <[[u32; 8]; 8]>::try_from(all.chunks(8).map(|r| r.try_into().unwrap()).collect::<Vec<_>>()).unwrap()
    };
    barrier(&mut d, colour, 2, 6);
    let got = picture(&mut d, 30);
    assert_eq!(got, want, "{got:08x?}");
    // The list's end is written down too: what became of the draws, and what is in the textures behind them.
    let listing = listing::end().unwrap();
    // SAFETY: as above.
    assert!(unsafe { d.rec.aside(&[], |list| listing.resolve(list, &d.gpu.device)) });
    assert_eq!(d.results(1).len(), 1);
    let line = d.r.textures.of(0xb000, &[2, 0, 0, 0, 64, 0, 1, 1 | 1 << 16, 10, 1, 0, 0, UNORDERED, 0]).expect("a texture of one dimension");
    let views: ID3D12DescriptorHeap = unsafe {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default() };
        d.gpu.device.CreateDescriptorHeap(&desc).unwrap()
    };
    let at = unsafe { views.GetCPUDescriptorHandleForHeapStart() };
    assert!(crate::render::sheet::look_at(&d.gpu.device, &line, at).is_none(), "no picture of it");
    let list = listing.text().unwrap();
    println!("{list}");
    let counts: Vec<&str> = list.lines().filter_map(|l| l.split(" COUNTS ").nth(1)).collect();
    assert_eq!(counts, ["vertices 3 groups 0 triangles 1 clipped 1 pixels 16", "vertices 3 groups 0 triangles 1 clipped 1 pixels 0"], "{list}");
    let left = |object: usize| {
        let name = format!(" LEFT tex{}: ", d.r.textures.get(object).unwrap().id);
        list.lines().find_map(|l| l.split(&name).nth(1)).unwrap_or_else(|| panic!("{name}: {list}"))
    };
    assert!(left(colour).starts_with("least [0.0, 0.0, 0.0] greatest [1.0, 1.0, 1.0] mean "), "{list}");
    // First stand the lists in the order they ran in, those of the frame alone: here it is one.
    let ran = list.lines().next().and_then(|l| l.strip_prefix("RAN ")).unwrap();
    assert!(list.lines().skip(1).all(|l| l.starts_with(&format!("{ran}.")) || l.starts_with(&format!("{ran} LEFT "))), "{list}");

    // Another list: the target is one again without a word of the engine's, and what a dispatch wrote is read by the next.
    unsafe {
        d.set(at::DEPTH, deep);
        d.set(at::PIPELINE, pipelines[0]);
        d.set(at::TOPOLOGY, engine::RECTANGLES);
        d.raise(engine::PIPELINE | engine::TARGETS);
        d.set(at::SCISSOR, [0i32, 0, 8, 1]);
        d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 });
        want[0] = [RED; 8];
        barrier(&mut d, colour, 2, 6);
        assert_eq!(picture(&mut d, 30), want);

        // Nothing was done with the other one so far: it takes no memory, and its views show nothing. A barrier for programs that read it
        // changes nothing of that; when some are to write it, it is there, and in the views that were written before.
        assert!(d.r.textures.get(other).is_none() && d.r.textures.get(colour).is_some());
        assert_eq!(picture(&mut d, 33), [[0; 8]; 8]);
        d.rec.first_use(other, [0xffff; 3], false);
        assert!(d.r.textures.get(other).is_none());
        println!("{}", d.r.views.line());
        d.rec.first_use(other, [0xffff; 3], true);
        assert!(d.r.textures.get(other).is_some_and(|t| t.bytes >= 4 * 64));
        println!("{}\n{}", d.r.views.line(), d.r.textures.line());
        d.set(at::PROGRAM, compute[1]);
        d.bind(1, 2, d.record(32));
        d.raise(engine::table_bits(0));
        d.rec.dispatch([1, 1, 1], None);
        barrier(&mut d, other, 3, 6);
        let got = picture(&mut d, 33);
        assert_eq!(got, std::array::from_fn(|y| std::array::from_fn(|x| 0xff00_0000 | (y as u32) << 8 | x as u32)));
    }
    d.rec.segment();
    d.r.frame();
    d.quiet();
}

/// Where the recorder sent each draw of the tests, if not where the engine wants it.
pub(super) static WENT: Mutex<Vec<Option<wide::Elsewhere>>> = Mutex::new(Vec::new());

/// In an output wider than 16:9 the interface's picture is laid over all of it if the radar has a place of its own: what is drawn into it goes to the
/// middle, the radar to the edge. And the front end gets a viewport as large as the output it is laid out for. (In a process of its own, with the
/// player's settings.)
#[test]
fn draws_go_where_a_wide_output_wants_them() {
    const HERE: &str = "HUSTLER_TEST_WIDE";
    if std::env::var_os(HERE).is_none() {
        let name = "render::recorder::tests::draws_go_where_a_wide_output_wants_them";
        let run = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--test-threads=1", "--nocapture"]).env(HERE, "1").output().unwrap();
        assert!(run.status.success(), "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        return;
    }
    let settings = std::env::temp_dir().join(format!("hustler-wide-{}.ini", std::process::id()));
    std::fs::write(&settings, "resolution = 5120x1440\nhud_placement = screen edges\n").unwrap();
    crate::settings::load(settings.clone());
    let _ = std::fs::remove_file(settings);
    assert_eq!((wide::output(), wide::moved()), (Some([5120, 1440]), true));

    const PLAIN: &str = "float4 main(float4 at : SV_Position, float4 colour : TEXCOORD0) : SV_Target { return colour; }";
    let code: Vec<_> = [("vs_6_0", PLACES), ("ps_6_0", PLAIN)].iter().map_while(|(profile, source)| compiled(profile, source)).collect();
    let Ok([places, plain]) = <[Vec<u8>; 2]>::try_from(code) else { return };
    const MASK_IN: u64 = 0x2372_f66e_8b65_736f;
    const SHEET: [u64; 2] = [0x67e8_14f3_c3be_6dac, 0x4644_7d58_f495_4cd1];
    const FRONT: [u64; 2] = [0x0602_c238_4acb_b3b2, 0xa78d_088f_a55a_a495];
    let vertex = || Data { words: vec![[0, u32::from(CONSTANTS), FROM_CONSTANTS, 1]], ..Data::of(VERTEX) }.written();
    let mut programs: Vec<_> = [0x51, MASK_IN, SHEET[0], FRONT[0]].map(|hash| (hash, 1, 0, vertex(), places.clone())).into();
    programs.extend([0x52, SHEET[1], FRONT[1]].map(|hash| (hash, 2, 0, Data::of(PIXEL).written(), plain.clone())));
    // (No depth.)
    let object = |[vertex, pixel]: [u64; 2]| {
        let mut o = drawing(3, pixel, false);
        o.programs[0].1 = vertex;
        o.parts.iter_mut().filter(|(kind, _)| matches!(kind, 16 | 21)).for_each(|(_, bytes)| bytes.fill(0));
        o
    };
    let objects = [object([0x51, 0x52]), object([MASK_IN, 0x52]), object(SHEET), object(FRONT)];
    let Some(mut d) = Desk::new("wide", &programs, &objects) else { return };
    let [any, mask, sheet, front] = [1usize, 2, 3, 4].map(|object| {
        let p = d.m.take(0x40);
        put(p + 0x1d, 0x80u8);
        put(p + 0x38, object);
        p
    });
    // What programs read stands in the first table: constants for some, a texture for others.
    let (constants, textures) = (d.layout(3, &[], &[], &[(1, 0), (3, 2)]), d.layout(3, &[(4, 0)], &[], &[]));
    let [of_constants, of_textures] = [constants, textures].map(|table| {
        let layout = d.m.take(0x90);
        put(layout + 0x30, table);
        put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
        put(layout + 0x56, [CONSTANTS, 2]);
        layout
    });

    let shape = |w: u32, h: u32, format| [3, 0, 0, 0, w, 0, h, 1 | 1 << 16, format, 1, 0, 0, TARGET, 0u32];
    let shapes = [shape(3840, 2160, 28), shape(5120, 1440, 28), shape(994, 624, 87)];
    let [interface, output, radar] = shapes.map(|s| api::plain(s, 0));
    let [into, onto] = [interface, output].map(|t| d.onto(0, t, false, None));
    // The radar's own picture: drawn before, so the renderer knows it; its record is as the engine's device writes it.
    assert!(d.r.textures.of(radar, &shapes[2]).is_some());
    d.r.views.own(32, radar, &shapes[2], None, false);
    put(d.record(32), super::super::records::of_object(false, super::super::resources::Name { object: radar, turn: 0 }, None, 32).unwrap());
    let buffer = |d: &mut Desk, address: u64, count: u32| {
        let o = d.m.take(0x40);
        put(o + 0x38, address);
        put(o + 8, count);
        put(o + 0xc, 1u16);
        o
    };
    let buffers = [buffer(&mut d, HIGH, 256), buffer(&mut d, HIGH + 0x100, 256)];
    d.set(at::VERTEX, buffers);
    d.set(at::VERTEX_COUNT, 2u32);
    d.set(at::VERTEX_PLACE, [8u64, 16]);
    d.set(at::TARGET_COUNT, 1u32);
    d.set(at::TOPOLOGY, 4u8);
    d.set(Pipe::Graphics.values().1, [0u32, 0.5f32.to_bits()]);

    let number = f32::to_bits;
    d.arena_words(0x1000, &[number(0.322_916_7), 0, 0, number(-0.970_833_36)]);
    d.arena_words(0x2000, &[number(0.322_916_7), 0, 0, number(0.5)]);
    let mut way = [0u32; 16];
    for (i, v) in [(0, 2.0 / 3840.0), (5, -2.0 / 2160.0), (10, -1.0), (12, -1.0), (13, 1.0), (15, 1.0)] {
        way[i] = number(v);
    }
    d.arena_words(0x3040, &way);
    let whole = [0f32, 0.0, 3840.0, 2160.0, 0.0, 1.0];
    // Draws into some rows of the interface.
    let draw = |d: &mut Desk, pipeline: usize, rows: std::ops::Range<i32>| {
        d.set(at::PIPELINE, pipeline);
        d.set(at::SCISSOR, [0, 270 * rows.start, 3840, 270 * rows.len() as i32]);
        d.raise(engine::PIPELINE | engine::table_bits(0));
        // SAFETY: the context is as the engine leaves it before each draw, and this is its thread.
        unsafe { d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 }) };
    };
    let mask_says = |d: &mut Desk, at: u64| {
        d.set(at::LAYOUT, of_constants);
        d.constants(1, ARENA + at, 768);
        d.constants(3, ARENA + 0x3000, 480);
    };
    d.set(at::TARGETS, into);
    mask_says(&mut d, 0x1000);
    // (A viewport of its own is left alone.)
    d.set(at::VIEWPORT, [0f32, 0.0, 3840.0, 2161.0, 0.0, 1.0]);
    draw(&mut d, any, 0..8);
    d.set(at::VIEWPORT, whole);
    draw(&mut d, any, 0..8);
    draw(&mut d, mask, 0..2);
    draw(&mut d, any, 1..2);
    mask_says(&mut d, 0x2000);
    draw(&mut d, mask, 3..4);
    draw(&mut d, any, 4..5);
    d.set(at::LAYOUT, of_textures);
    d.bind(0, 4, d.record(32));
    draw(&mut d, sheet, 6..7);
    draw(&mut d, any, 7..8);
    // The front end, over the output.
    mask_says(&mut d, 0x1000);
    d.set(at::TARGETS, onto);
    d.raise(engine::TARGETS);
    d.set(at::VIEWPORT, [0f32, 0.0, 5120.0, 1440.0, 0.0, 1.0]);
    let over_all = |d: &mut Desk, pipeline: usize| {
        d.set(at::PIPELINE, pipeline);
        d.set(at::SCISSOR, [0i32, 0, 5120, 1440]);
        d.raise(engine::PIPELINE | engine::table_bits(0));
        // SAFETY: as above.
        unsafe { d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 }) };
    };
    over_all(&mut d, any);
    over_all(&mut d, front);
    d.rec.tell();
    assert_eq!((d.count(|c| &c.draws), d.count(|c| &c.left_out)), (10, 0), "{}", d.r.line());
    // The middle of the interface's picture, or its left end; each with the draw's own rows.
    let at = |x: i32, rows: std::ops::Range<i32>| Some(([x as f32, 0.0, 1920.0, 2160.0], [x, 270 * rows.start, x + 1920, 270 * rows.end]));
    let laid_out = Some(([0.0, 0.0, 3840.0, 2160.0], [0, 0, 5120, 1440]));
    let went = [None, at(960, 0..8), at(0, 0..2), at(0, 1..2), at(960, 3..4), at(960, 4..5), at(0, 6..7), at(0, 7..8), None, laid_out];
    assert_eq!(*WENT.lock().unwrap(), went);
    d.quiet();
}

/// The draws that light the windows far away wait once for what picked them ([`far_windows`]): in front of the first behind it, whatever is between, and in
/// front of the first of a list, for it may have been picked in the one before. No other draw does.
#[test]
fn the_windows_far_away_are_lit_once_they_are_picked() {
    const OTHER: u64 = 0xc0de;
    let sources = [
        ("cs_6_0", "RWByteAddressBuffer o : register(u4, space1); [numthreads(1, 1, 1)] void main() { o.Store4(0, uint4(3, 1, 0, 0)); o.Store(16, 0); }"),
        ("vs_6_0", "float4 main(uint n : SV_VertexID) : SV_Position { return float4(n == 1 ? 3 : -1, n == 2 ? -3 : 1, 0.5, 1); }"),
        ("ps_6_0", "float4 main() : SV_Target { return float4(0, 1, 0, 1); }"),
    ];
    let code: Vec<_> = sources.iter().map_while(|(profile, source)| compiled(profile, source)).collect();
    let Ok([picks, corners, light]) = <[Vec<u8>; 3]>::try_from(code) else { return };
    let writes = Data { roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::of(COMPUTE) }.written();
    let programs = [
        (0x51, 1, 0, Data::of(VERTEX).written(), corners),
        (far_windows::LIGHTS, 2, 0, Data::of(PIXEL).written(), light.clone()),
        (OTHER, 2, 0, Data::of(PIXEL).written(), light),
        (far_windows::PICKS, 3, 0, writes.clone(), picks.clone()),
        (OTHER + 1, 3, 0, writes, picks),
    ];
    let mut objects = [far_windows::LIGHTS, OTHER].map(|pixel| drawing(3, pixel, false)).to_vec();
    // (No depth.)
    objects.iter_mut().flat_map(|o| &mut o.parts).filter(|(kind, _)| matches!(kind, 16 | 21)).for_each(|(_, bytes)| bytes.fill(0));
    objects.extend([far_windows::PICKS, OTHER + 1].map(|hash| Object { programs: vec![(5, hash)], parts: vec![] }));
    let Some(mut d) = Desk::new("windows", &programs, &objects) else { return };
    let [lights, other] = [1usize, 2].map(|object| {
        let p = d.m.take(0x40);
        put(p + 0x1d, 0x80u8);
        put(p + 0x38, object);
        p
    });
    let [picks, others] = [3usize, 4].map(|object| {
        let p = d.m.take(0x130);
        put(p + 0x108, [0xffu8; 4]);
        put(p + 0x112, [ROOT_UAV, 1]);
        put(p + 0x120, object);
        p
    });
    let layout = d.m.take(0x90);
    put(layout + 0x50, [0xffu8; 4]);
    put(layout + 0x56, [0xffu8, 0]);
    d.set(at::LAYOUT, layout);
    d.set(Pipe::Compute.values().3, RESULTS);
    let shape = [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, 28, 1, 0, 0, TARGET, 0u32];
    let target = api::plain(shape, 0);
    let onto = d.onto(0, target, false, None);
    d.set(at::TARGETS, onto);
    d.set(at::TARGET_COUNT, 1u32);
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);
    d.set(at::SCISSOR, [0i32, 0, 8, 8]);
    d.set(at::TOPOLOGY, 4u8);
    // Indices for the three corners.
    d.write(HIGH, &[1 << 16, 2]);
    let indices = d.m.take(0x40);
    put(indices + 0x38, HIGH);
    put(indices + 8, 3u32);
    put(indices + 0xc, 2u16);
    d.set(at::INDEX, indices);

    let picked = Work::Indirect { kind: 1, address: RESULTS };
    let dispatch = |d: &mut Desk, program: usize| {
        d.set(at::PROGRAM, program);
        // SAFETY: the context is as the engine leaves it before each dispatch, and this is its thread.
        unsafe { d.rec.dispatch([1; 3], None) };
    };
    let draw = |d: &mut Desk, pipeline: usize, work: Work| {
        d.set(at::PIPELINE, pipeline);
        d.raise(engine::PIPELINE);
        // SAFETY: as above.
        unsafe { d.rec.draw(work) };
    };
    let waits = |d: &mut Desk| {
        d.rec.tell();
        d.count(|c| &c.windows)
    };
    // Twice picked, then draws that are none of them: another program's, and one by numbers of the processor's.
    dispatch(&mut d, picks);
    dispatch(&mut d, picks);
    draw(&mut d, other, picked);
    draw(&mut d, lights, Work::Vertices { count: 3, instances: 1, first: 0 });
    assert_eq!(waits(&mut d), 0);
    draw(&mut d, lights, picked);
    draw(&mut d, lights, picked);
    assert_eq!(waits(&mut d), 1, "the first of them");
    dispatch(&mut d, others);
    draw(&mut d, lights, picked);
    assert_eq!(waits(&mut d), 1, "another program picks no windows");
    dispatch(&mut d, picks);
    draw(&mut d, lights, picked);
    assert_eq!(waits(&mut d), 2, "picked again");
    assert_eq!(d.results(5), [3, 1, 0, 0, 0]);
    draw(&mut d, lights, picked);
    assert_eq!(waits(&mut d), 3, "another list");
    d.rec.end();
    let all = d.gpu.read_texture(&d.r.textures.get(target).expect("drawn into").resource, 28, [8, 8], 4);
    assert!(all.chunks(4).all(|p| p == [0, 0xff, 0, 0xff]), "{all:02x?}");
    assert_eq!((d.count(|c| &c.draws), d.count(|c| &c.dispatches), d.count(|c| &c.left_out)), (7, 4, 0), "{}", d.r.line());
    d.quiet();
}

/// A pixel program that Fidelity's translator made here ([`super::super::fidelity`]), beside a vertex program of the pack's, in both of its forms: it finds
/// its texture by the words of its table alone, and a sample that only the left pixels of each four take is of the level that all four ask for. (In a
/// process of its own: the translator is told of the card once.)
#[test]
fn a_pixel_program_of_fidelitys_draws() {
    use super::super::{created, fidelity};
    const HERE: &str = "HUSTLER_TEST_FIDELITYS_PIXELS";
    if std::env::var_os(HERE).is_none() {
        let name = "render::recorder::tests::a_pixel_program_of_fidelitys_draws";
        let run = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--test-threads=1", "--nocapture"]).env(HERE, "1").output().unwrap();
        assert!(run.status.success(), "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        return;
    }
    // One triangle over all of the picture, and the texture once over that.
    const CORNERS: &str = "
        struct O { float4 at : SV_Position; float2 uv : TEXCOORD0; };
        O main(uint n : SV_VertexID) { O o; o.uv = float2(n == 1 ? 2 : 0, n == 2 ? 2 : 0); o.at = float4(o.uv * float2(2, -2) + float2(-1, 1), 0.5, 1); return o; }";
    let Some(corners) = compiled("vs_6_0", CORNERS) else { return };
    let code = fidelity::synthetic::left_pixels_of_each_four();
    let hash = created::hash(&code);
    // (No depth.)
    let mut object = drawing(3, hash, false);
    object.parts.iter_mut().filter(|(kind, _)| matches!(kind, 16 | 21)).for_each(|(_, bytes)| bytes.fill(0));
    let pack = |gpu: &Gpu| {
        fidelity::host::tell(&gpu.device, &gpu.queue);
        let pack = pack("fidelitys-pixels", &[(0x51, 1, 0, Data::of(VERTEX).written(), corners)]).with_fidelity(None);
        pack.fidelity().expect("its threads").meet(hash, crate::render::desc::Stage::Pixel, &code);
        pack
    };
    let Some(mut d) = Desk::with(pack, &[object]) else { return };
    let pipeline = d.m.take(0x40);
    put(pipeline + 0x1d, 0x80u8);
    put(pipeline + 0x38, 1usize);
    let table = d.layout(1, &[(4, 0)], &[], &[]);
    let layout = d.m.take(0x90);
    put(layout + 0x30, table);
    put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
    put(layout + 0x56, [0xffu8, 0]);
    d.set(at::LAYOUT, layout);

    // A texture of 32 by 32 points, each level of a colour of its own, over all of a picture of 8 by 8: 4 points a pixel, level 2.
    let shape = |size: u32, mips: u32, flags| [3, 0, 0, 0, size, 0, size, 1 | mips << 16, 28, 1, 0, 0, flags, 0u32];
    let (picture, levels) = (shape(8, 1, TARGET), shape(32, 6, 0));
    let [target, texture] = [picture, levels].map(|s| api::plain(s, 0));
    let tex = d.r.textures.of(texture, &levels).expect("the texture");
    let colour = |level: u32| 0xff00_0000 | 0x10_2030 * (level + 1);
    for level in 0..6 {
        let size = 32 >> level;
        d.gpu.write_level((&tex.resource, level), 28, [size; 2], &colour(level).to_le_bytes().repeat((size * size) as usize));
    }
    d.r.views.own(30, texture, &levels, None, false);
    d.bind(0, 4, d.record(30));
    let onto = d.onto(0, target, false, None);
    d.set(at::TARGETS, onto);
    d.set(at::TARGET_COUNT, 1u32);
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);
    d.set(at::SCISSOR, [0i32, 0, 8, 8]);

    d.set(at::PIPELINE, pipeline);
    d.set(at::TOPOLOGY, 4u8);
    let draw = |d: &mut Desk| {
        // SAFETY: the context is as the engine leaves it before each draw, and this is its thread.
        unsafe { d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 }) };
        d.rec.end();
        let bytes = d.gpu.read_texture(&d.r.textures.get(target).expect("drawn into").resource, 28, [8, 8], 4);
        <[[u32; 8]; 8]>::try_from(bytes.chunks(32).map(|row| std::array::from_fn(|x| u32::from_le_bytes(row[4 * x..4 * x + 4].try_into().unwrap()))).collect::<Vec<_>>()).unwrap()
    };
    let got = draw(&mut d);
    let mut want: [[u32; 8]; 8] = [std::array::from_fn(|x| if x % 2 == 0 { colour(2) } else { 0xff00_0000 }); 8];
    assert_eq!(got, want, "{got:08x?}");
    // Another texture's levels, in the lower left pixel of each four alone: the other three still say how far apart the points are.
    let other = api::plain(levels, 0);
    let tex = d.r.textures.of(other, &levels).expect("another texture");
    d.gpu.write_level((&tex.resource, 2), 28, [8; 2], &0xff12_3456u32.to_le_bytes().repeat(64));
    d.r.views.own(31, other, &levels, None, false);
    d.bind(0, 4, d.record(31));
    d.raise(engine::table_bits(0));
    d.set(at::QUAD_MASK, 0xffffu64 << 32);
    let got = draw(&mut d);
    want.iter_mut().skip(1).step_by(2).for_each(|row| row.iter_mut().step_by(2).for_each(|p| *p = 0xff12_3456));
    assert_eq!(got, want, "{got:08x?}");
    d.rec.tell();
    assert_eq!((d.count(|c| &c.draws), d.count(|c| &c.left_out)), (2, 0), "{}", d.r.line());
    d.quiet();
}

/// The engine's objects of textures and buffers.
impl Desk {
    fn texture(&mut self, format: u8, flags: u32, mips: u8, rows: bool, address: u64) -> (usize, usize, [u32; 14]) {
        let shape = [3, 0, 0, 0, 8, 0, 8, 1 | u32::from(mips) << 16, u32::from(format), 1, 0, 0, flags, 0u32];
        let api = if rows { api::buffer(address, 65536) } else { api::plain(shape, address) };
        let o = self.m.take(0x90);
        put(o + 0xe, if rows { 0x100u16 } else { 0 });
        put(o + 0x10, 0x980 | if rows { 1u16 << 3 } else { 0 });
        put(o + 0x12, 1u16);
        put(o + 0x20, api);
        put(o + 0x38, [8u16, 8, 1]);
        put(o + 0x3e, [1u8, format]);
        put(o + 0x42, mips);
        (o, api, shape)
    }
    /// A view of such an object to draw into it, as the engine's device writes it.
    fn onto(&mut self, texture: usize, object: usize, depth: bool, words: Option<[u32; 6]>) -> usize {
        let (record, v) = (self.m.take(128), self.m.take(0x28));
        // SAFETY: the room there is for one.
        unsafe { super::super::targets::write(record as u64, depth, object, words.as_ref()) };
        put(v + 8, texture);
        put(v + 0x20, record);
        v
    }
    fn bytes_object(&mut self, address: u64, count: u32, stride: u16) -> usize {
        let api = api::buffer(address, 65536);
        let o = self.m.take(0x40);
        // (Its bytes begin 16 behind the resource's.)
        put(o + 0x10, 0x40u16);
        put(o + 0x14, 16u32);
        put(o + 8, count);
        put(o + 0xc, stride);
        put(o + 0x20, api);
        put(o + 0x38, address + 16);
        o
    }
    /// One end of a copy: its object (or bytes of the processor's), the two words behind it, its box and subresource.
    fn end(&mut self, kind: i32, object: usize, words: [u64; 2], area: [u32; 6], part: u32) -> usize {
        let e = self.m.take(0x40);
        put(e, kind);
        put(e + 8, object);
        put(e + 0x10, words);
        put(e + 0x20, area);
        put(e + 0x38, part);
        e
    }
    fn copy(&mut self, to: usize, from: usize) {
        // SAFETY: ends as the engine describes them; the context's thread.
        unsafe { self.rec.copy(to, from) };
    }
    fn memory(&mut self, address: u64, count: usize) -> Vec<u32> {
        self.rec.end();
        let (buffer, at) = self.r.space.place(address).expect("memory");
        self.gpu.read_buffer(buffer, at, 4 * count as u64).chunks(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
    }
}

/// Clears, copies of every kind and queries.
#[test]
fn clears_copies_and_queries_do_what_the_engine_asks() {
    let sources = [("vs_6_0", PLACES.to_owned()), ("ps_6_6", format!("{FINDS}{COLOURS}")), ("cs_6_0", READS_PICTURE.to_owned())];
    let code: Vec<_> = sources.iter().map_while(|(profile, source)| compiled(profile, source)).collect();
    let Ok([places, colours, picture]) = <[Vec<u8>; 3]>::try_from(code) else { return };
    let a = u32::from(TABLE_A);
    let programs = [
        (0x51, 1, 0, Data { words: vec![[0, u32::from(CONSTANTS), FROM_CONSTANTS, 1]], ..Data::of(VERTEX) }.written(), places),
        (0x52, 2, 0, Data { words: vec![[0, a, TABLE, 0]], roots: [vec![], vec![252, 253], vec![]], ..Data::of(PIXEL) }.written(), colours),
        (0x54, 3, 0, Data { srvs: vec![[0, a, 0, 2]], roots: [vec![], vec![], vec![ROOT_UAV]], ..Data::of(COMPUTE) }.written(), picture),
    ];
    // (Tested against the depth, which has a stencil here.)
    let mut tested = drawing(19, 0x52, false);
    tested.parts.iter_mut().filter(|p| p.0 == 16).for_each(|p| p.1 = words(&[20]));
    let objects = [tested, Object { programs: vec![(5, 0x54)], parts: vec![] }];
    let Some(mut d) = Desk::new("copies", &programs, &objects) else { return };
    const FAR: u64 = 0x7_0000_0000;
    d.r.space.hold(FAR, 6 << 20).expect("memory");

    let (colour, colour_api, colour_shape) = d.texture(28, TARGET, 1, false, 0);
    let (depth, depth_api, _) = d.texture(20, DEPTH, 1, false, 0);
    let (other, other_api, other_shape) = d.texture(28, 0, 2, false, 0x9_0000_0000);
    let (rows, ..) = d.texture(28, 0, 2, true, FAR + 65536);
    // The values the engine keeps for clears: the third of its tracker.
    let tracker = d.m.take(0x200);
    put(tracker + 0x80, 2u16);
    put(tracker + 0x84 + 0xc0, [0.2f32, 0.4, 0.6, 1.0]);
    let of_depth = d.m.take(0x200);
    put(of_depth + 0x84, 0.5f32);
    put(of_depth + 0x88, 7u8);
    let trackers = d.m.of([tracker, of_depth]);
    put(d.r.engine.trackers, trackers);
    put(depth + 0x12, 2u16);
    let (onto, deep) = (d.onto(colour, colour_api, false, None), d.onto(depth, depth_api, true, None));
    // (A view through which both planes are only tested.)
    let kept = d.onto(depth, depth_api, true, Some([20, 3, 3, 0, 0, 0]));
    d.set(at::TARGETS, [onto, 0]);
    d.set(at::TARGET_COUNT, 2u32);
    d.set(at::DEPTH, deep);
    // SAFETY: the context's thread, as all below.
    unsafe { d.rec.clear(3, true, true) };
    assert_eq!(d.count(|c| &c.clears), 1);
    // Through that one nothing is cleared: neither the depth nor the stencil the draws below are tested against.
    put(of_depth + 0x84, 1f32);
    put(of_depth + 0x88, 1u8);
    d.set(at::DEPTH, kept);
    d.raise(engine::TARGETS);
    // SAFETY: as above.
    unsafe { d.rec.clear(0, true, true) };
    assert_eq!((d.count(|c| &c.clears), d.count(|c| &c.kept)), (2, 1));
    d.set(at::DEPTH, deep);
    d.raise(engine::TARGETS);

    // The answers of the draws in front of and behind that depth, by a query object of the engine's: its answers' buffer, its heap, its
    // count and kind (how many pixels), its places with three of them in use.
    let q = d.m.take(0x70);
    let answers = api::buffer(FAR, 65536);
    let used = d.m.take(0x38);
    put(used + 0x30, 3u32);
    put(q + 8, 16u32);
    put(q + 0x40, used);
    put(q + 0x58, 0x77usize);
    put(q + 0x60, answers);
    let made = d.m.take(0x40);
    put(made + 0x1d, 0x80u8);
    put(made + 0x38, 1usize);
    let of_draws = d.layout(1, &[], &[], &[(1, 0)]);
    let layout = d.m.take(0x90);
    put(layout + 0x30, of_draws);
    put(layout + 0x50, [TABLE_A, 0xff, 0xff, 0xff]);
    put(layout + 0x56, [CONSTANTS, 2]);
    d.set(at::LAYOUT, layout);
    d.set(at::PIPELINE, made);
    d.set(at::TOPOLOGY, engine::RECTANGLES);
    d.set(at::VIEWPORT, [0f32, 0.0, 8.0, 8.0, 0.0, 1.0]);
    d.set(at::TARGET_COUNT, 1u32);
    d.write(HIGH, &[-1f32, 1.0, -1.0, -1.0, 1.0, 1.0].map(f32::to_bits));
    let corners = d.m.take(0x40);
    put(corners + 0x38, HIGH);
    put(corners + 8, 48u32);
    put(corners + 0xc, 1u16);
    d.set(at::VERTEX, [corners, corners]);
    d.set(at::VERTEX_COUNT, 2u32);
    d.set(at::VERTEX_PLACE, [8u64, 0]);
    d.arena_words(0x40, &[0]);
    d.constants(1, ARENA + 0x40, 16);
    // SAFETY: as above.
    unsafe {
        for (i, z, rows) in [(0, 0.6f32, 8), (1, 0.4, 8), (2, 0.7, 3)] {
            d.set(Pipe::Graphics.values().1, [0u32, z.to_bits()]);
            d.set(at::SCISSOR, [0i32, 0, 8, rows]);
            d.rec.begin_query(q, i);
            d.rec.draw(Work::Vertices { count: 3, instances: 1, first: 0 });
            d.rec.end_query(q, i);
            assert_eq!(get::<u32>(d.ctx + at::SEGMENT_ROOM), i + 100);
        }
        d.rec.resolve_queries(q);
    }
    assert_eq!(d.memory(FAR, 6), [24, 0, 0, 0, 64, 0], "{}", d.r.line());

    // Rows of the processor's into the target, all of it and a part.
    let first: Vec<u32> = (0..64).map(|i| 0xff00_0000 | i).collect();
    let from = d.end(1, first.as_ptr() as usize, [0, 32], [0; 6], 0);
    let to = d.end(0, colour, [0; 2], [0, 0, 0, 8, 8, 1], 0);
    d.copy(to, from);
    let patch = [0xff00_0001u32, 0xff00_0002, 0xff00_0003, 0xff00_0004];
    let (to, from) = (d.end(0, colour, [0; 2], [6, 2, 0, 8, 4, 1], 0), d.end(1, patch.as_ptr() as usize, [0, 8], [0; 6], 0));
    d.copy(to, from);
    let mut want = first.clone();
    (want[22], want[23], want[30], want[31]) = (patch[0], patch[1], patch[2], patch[3]);

    // One level of it into a texture of the files' kind (ours from then on), and a part of that beside.
    let (to, from) = (d.end(0, other, [0; 2], [0; 6], 0), d.end(0, colour, [0; 2], [0; 6], 0));
    d.copy(to, from);
    let (to, from) = (d.end(0, other, [0; 2], [1, 5, 0, 0, 0, 0], 0), d.end(0, colour, [0; 2], [4, 1, 0, 8, 3, 1], 0));
    d.copy(to, from);
    let mut there = want.clone();
    (0..2).for_each(|y| (0..4).for_each(|x| there[(5 + y) * 8 + 1 + x] = want[(1 + y) * 8 + 4 + x]));
    // Its second level from rows, then all of its levels into rows.
    let small: Vec<u32> = (0..16).map(|i| 0xff77_0000 | i).collect();
    let (to, from) = (d.end(0, other, [0; 2], [0, 0, 0, 4, 4, 1], 1), d.end(1, small.as_ptr() as usize, [0, 16], [0; 6], 0));
    d.copy(to, from);
    let (to, from) = (d.end(0, rows, [0; 2], [0; 6], u32::MAX), d.end(0, other, [0; 2], [0; 6], u32::MAX));
    d.copy(to, from);
    let said = d.memory(FAR + 65536, 2048);
    let read = |from: usize, side: usize| -> Vec<u32> { (0..side).flat_map(|y| said[from + 64 * y..from + 64 * y + side].to_vec()).collect() };
    assert_eq!(read(0, 8), there);
    assert_eq!(read(1024, 4), small);
    // From rows into the target; a program reads it there and in the other one.
    let (to, from) = (d.end(0, colour, [0; 2], [0; 6], 0), d.end(0, rows, [0; 2], [0; 6], 0));
    d.copy(to, from);
    d.r.views.own(40, colour_api, &colour_shape, None, false);
    d.r.views.own(41, other_api, &other_shape, None, false);
    let of_dispatches = d.layout(1, &[(6, 0)], &[], &[]);
    let p = d.m.take(0x130);
    put(p + 0xe8, of_dispatches);
    put(p + 0x108, [TABLE_A, 0xff, 0xff, 0xff]);
    put(p + 0x112, [ROOT_UAV, 1]);
    put(p + 0x120, 2usize);
    d.set(at::PROGRAM, p);
    d.set(Pipe::Compute.values().3, RESULTS);
    for slot in [40, 41] {
        d.bind(0, 6, d.record(slot));
        d.raise(engine::table_bits(0));
        // SAFETY: as above.
        unsafe { d.rec.dispatch([1, 1, 1], None) };
        assert_eq!(d.results(64), there, "slot {slot}");
    }
    // Between two textures alike, whole.
    let (twin, twin_api, twin_shape) = d.texture(28, TARGET, 1, false, 0);
    let (to, from) = (d.end(0, twin, [0; 2], [0; 6], u32::MAX), d.end(0, colour, [0; 2], [0; 6], u32::MAX));
    d.copy(to, from);
    d.r.views.own(42, twin_api, &twin_shape, None, false);
    d.bind(0, 6, d.record(42));
    d.raise(engine::table_bits(0));
    // SAFETY: as above.
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    assert_eq!(d.results(64), there);

    // Bytes: of the processor's, few and many; between buffers, as many as said and as many as both have; one item of the engine's.
    let many: Vec<u32> = (0..5u32 << 18).map(|i| i.wrapping_mul(0x9e37_79b9)).collect();
    let (one, two) = (d.bytes_object(FAR + (1 << 17), 1 << 20, 4), d.bytes_object(HIGH + 0x1000, 8, 4));
    let (to, from) = (d.end(0, one, [0; 2], [0; 6], 0), d.end(1, many.as_ptr() as usize, [many.len() as u64 * 4, 0], [0; 6], 0));
    d.copy(to, from);
    let (to, from) = (d.end(0, one, [4, 0], [0; 6], 0), d.end(1, patch.as_ptr() as usize, [16, 0], [0; 6], 0));
    d.copy(to, from);
    let mut there = many.clone();
    there[1..5].copy_from_slice(&patch);
    assert!(d.memory(FAR + (1 << 17) + 16, many.len()) == there, "many bytes");
    for (words, bytes, count) in [([8u64, 0u64], [16u64, u64::MAX], 6), ([0, 0], [400, 8], 2)] {
        let (to, from) = (d.end(0, two, words, [0; 6], 0), d.end(0, one, bytes, [0; 6], 0));
        d.copy(to, from);
        let (to, from) = (HIGH + 0x1010 + words[0], (bytes[0] / 4) as usize);
        assert_eq!(d.memory(to, count), there[from..from + count]);
    }
    let item = d.m.take(0x58);
    put(item + 0x24, 12u32);
    put(item + 0x30, one);
    put(item + 0x50, RESULTS + 0x100);
    // SAFETY: as above.
    unsafe { d.rec.copy_item(item) };
    assert_eq!(d.memory(RESULTS + 0x100, 3), there[..3]);
    (0..=8).for_each(|_| d.r.frame());
    assert_eq!(d.count(|c| &c.copies), 13, "{}", d.r.line());
    d.rec.segment();
    d.quiet();
}

/// Frames of a loading screen go by while another thread fills a list: what that may read stays until the card is through with it.
#[test]
fn what_is_given_back_waits_for_lists_that_are_older() {
    let Some(d) = Desk::new("older", &[], &[]) else { return };
    const FAR: u64 = 0x7_0000_0000;
    const BYTES: u64 = 1 << 16;
    let r = &d.r;
    r.space.hold(FAR, BYTES).expect("memory");
    let open = r.lists.open(false).expect("a list");
    r.space.let_go(FAR, BYTES);
    let before = r.ends.all();
    (0..40).for_each(|_| r.frame());
    assert!(r.space.backed(FAR, BYTES), "memory went while there was a list that may read it");
    assert_eq!(r.ends.all(), before + 40);
    r.lists.waste(open);
    (0..8).for_each(|_| r.frame());
    assert!(!r.space.backed(FAR, BYTES), "it never goes");
    d.quiet();
}

/// The engine copies into a texture that came with a file: what it does not copy into stays. One it only copies out of stays the file's.
#[test]
fn a_texture_of_the_files_keeps_what_is_not_copied_over() {
    use super::super::handles::Loaded;
    let Some(mut d) = Desk::new("taken", &[], &[]) else { return };
    let files = d.r.views.files.clone();
    let port = files.clone();
    const FAR: u64 = 0x7_0000_0000;
    d.r.space.hold(FAR, 1 << 20).expect("memory");
    // (Row by row, as the title's own memory has it: 64 texels of four bytes and what fills a row of 256.)
    let shape = [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, 28, 1, 0, 1, 0, 0u32];
    let texels: Vec<u32> = (0..64 * 8).map(|i| if i % 64 < 8 { 0xff00_0000 | i } else { 0 }).collect();
    let handle = port.hand_out_loaded(&Loaded { desc: shape, memory: texels.as_ptr() as usize, size: 4 * texels.len() as u64, row_prefix_len: 64 });
    files.settle();
    // (The engine's object at that name does not say how it lies in memory.)
    let (object, api, _) = d.texture(28, 0, 1, false, handle);
    let mut desc = [0u32; 16];
    (desc[0], desc[1], desc[2], desc[5], desc[10], desc[11]) = (28, 4, 0x1688, 1, handle as u32, (handle >> 32) as u32);
    d.r.views.describe(60, &Says::Placed { unordered: false, resource: shape, desc });
    let before = d.r.views.shown(60).expect("the file's");

    let (rows, ..) = d.texture(28, 0, 1, true, FAR);
    let into_rows = |d: &mut Desk| {
        let (to, from) = (d.end(0, rows, [0; 2], [0; 6], 0), d.end(0, object, [0; 2], [0; 6], 0));
        d.copy(to, from);
        let said = d.memory(FAR, 512);
        (0..8).flat_map(|y| said[64 * y..64 * y + 8].to_vec()).collect::<Vec<u32>>()
    };
    let mut want: Vec<u32> = (0..8).flat_map(|y| texels[64 * y..64 * y + 8].to_vec()).collect();
    assert_eq!(into_rows(&mut d), want);
    assert!(d.r.textures.get(api).is_none() && d.r.views.shown(60) == Some(before));

    let patch = [1u32, 2, 3, 4];
    let (to, from) = (d.end(0, object, [0; 2], [2, 3, 0, 4, 5, 1], 0), d.end(1, patch.as_ptr() as usize, [0, 8], [0; 6], 0));
    d.copy(to, from);
    (want[26], want[27], want[34], want[35]) = (1, 2, 3, 4);
    assert_eq!(into_rows(&mut d), want);
    // (Views of the handle find it by that from now on.)
    assert_eq!((d.r.textures.get(api).is_some(), d.r.textures.copied_at(handle)), (true, Some(api)));
    d.rec.segment();
    d.quiet();
}

/// What the card writes into a texture that the title lays out in plain rows is in the title's memory when the list has run, where its processor
/// reads it; so is a level of any texture for an item of the engine's.
#[test]
fn the_titles_processor_finds_what_the_card_wrote() {
    use windows::Win32::System::Memory::*;
    let Some(mut d) = Desk::new("in place", &[], &[]) else { return };
    // SAFETY: memory of our own, given back below.
    let own = unsafe { VirtualAlloc(None, 4 << 20, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
    assert_ne!(own, 0);
    // Eight rows of eight texels, so many bytes apart.
    let rows = |at: u64, pitch: u64| -> Vec<u32> {
        // SAFETY: inside that memory.
        (0..64).map(|i| unsafe { ((at + i / 8 * pitch + i % 8 * 4) as *const u32).read_volatile() }).collect()
    };
    let place = own + (1 << 20);
    let (plain, _, mut shape) = d.texture(28, TARGET, 1, false, place);
    shape[11] = 0x100;
    let api = api::plain(shape, place);
    put(plain + 0x20, api);
    let (other, ..) = d.texture(28, TARGET, 2, false, 0x9_0000_0000);
    let copied = |d: &Desk| d.r.textures.counts.rows.load(Relaxed);
    // The frame's end, on the context's thread.
    let frame = |d: &mut Desk| {
        // SAFETY: as above.
        unsafe { d.rec.rows_in_place() };
        d.rec.end();
    };
    // A buffer of the card's lay there and is gone, but its memory is not yet.
    assert_eq!(d.r.space.hold(place, 64), Ok(false), "nothing was shown there before");
    d.r.space.let_go(place, 64);
    // Cleared.
    let tracker = d.m.take(0x200);
    put(tracker + 0x84, [0f32, 1.0, 0.0, 1.0]);
    let trackers = d.m.of([tracker]);
    put(d.r.engine.trackers, trackers);
    let onto = d.onto(plain, api, false, None);
    d.set(at::TARGETS, [onto, 0]);
    d.set(at::TARGET_COUNT, 1u32);
    // SAFETY: the context's thread, as all below.
    unsafe { d.rec.clear(1, false, false) };
    d.rec.end();
    assert_eq!(copied(&d), 0, "it goes there at the frame's end");
    frame(&mut d);
    assert_eq!(copied(&d), 0, "the card has memory of its own there");
    // (Nobody writes the texture again: it goes there as soon as it can.)
    for _ in 0..8 {
        d.r.space.frame();
        frame(&mut d);
    }
    assert_eq!((rows(place, 256), copied(&d)), (vec![0xff00_ff00; 64], 1), "{}", d.r.line());
    // Copied into.
    let first: Vec<u32> = (0..64).map(|i| 0xff00_0000 | i).collect();
    let (to, from) = (d.end(0, plain, [0; 2], [0, 0, 0, 8, 8, 1], 0), d.end(1, first.as_ptr() as usize, [0, 32], [0; 6], 0));
    // (Twice in two lists: once is enough for both.)
    d.copy(to, from);
    d.rec.end();
    d.copy(to, from);
    frame(&mut d);
    assert_eq!((rows(place, 256), copied(&d)), (first.clone(), 2));
    // Only read: nothing is carried.
    let (to, from) = (d.end(0, other, [0; 2], [0; 6], 0), d.end(0, plain, [0; 2], [0; 6], 0));
    d.copy(to, from);
    frame(&mut d);
    assert_eq!(copied(&d), 2);
    // An item over a texture in tiles: its second level, four by four, in rows of 512 bytes. (What it had before stays the title's.)
    let small: Vec<u32> = (0..16).map(|i| 0xff77_0000 | i).collect();
    let (to, from) = (d.end(0, other, [0; 2], [0, 0, 0, 4, 4, 1], 1), d.end(1, small.as_ptr() as usize, [0, 16], [0; 6], 0));
    d.copy(to, from);
    let (item, block) = (d.m.take(0x60), own + (2 << 20) + 16);
    put(item + 0x18, block.next_multiple_of(512));
    put(item + 0x24, 2048u32);
    put(item + 0x30, other);
    put(item + 0x40, [1u32, 0]);
    put(item + 0x50, block);
    put(item + 0x58, 512u32);
    // SAFETY: as above.
    unsafe { d.rec.copy_item(item) };
    d.rec.end();
    let read = rows(block.next_multiple_of(512), 512);
    assert_eq!((0..4).flat_map(|y| read[8 * y..8 * y + 4].to_vec()).collect::<Vec<_>>(), small);
    assert_eq!(copied(&d), 3);
    // One nothing was drawn into so far leaves what is there.
    let (never, ..) = d.texture(28, TARGET, 1, false, 0x9_1000_0000);
    put(item + 0x30, never);
    put(item + 0x40, [0u32, 0]);
    // SAFETY: as above.
    unsafe { d.rec.copy_item(item) };
    d.rec.end();
    assert_eq!((rows(block.next_multiple_of(512), 512), copied(&d)), (read, 3));
    // A buffer of the card's in the same 64 KiB as those rows lies in the title's memory, for as long as the engine has the texture.
    let beside = place + (12 << 10);
    assert_eq!(d.r.space.hold(beside, 64), Ok(false));
    d.r.space.let_go(beside, 64);
    d.r.textures.let_go(api, place);
    assert_eq!(d.r.space.hold(beside, 64), Ok(true));
    d.rec.segment();
    d.quiet();
    drop(d);
    // SAFETY: our own allocation, which nothing uses any more.
    unsafe { VirtualFree(own as *mut _, 0, MEM_RELEASE) }.expect("freed");
}

#[path = "device_tests.rs"]
mod device;

#[path = "hooks_tests.rs"]
mod hooks;

#[path = "sheet_tests.rs"]
mod sheet;

#[path = "structures_tests.rs"]
mod structures;

#[path = "rr/behind_tests.rs"]
mod behind;
