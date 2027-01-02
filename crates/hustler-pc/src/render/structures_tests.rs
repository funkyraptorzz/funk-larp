//! Structures from the engine's records to what rays hit in them: built, brought up to date, made smaller, traced, and the corners of what was
//! hit looked up.
use super::super::super::rays::{ALLOW_COMPACTION, ALLOW_UPDATE, Inputs, TOP};
use super::super::super::records;
use super::*;

const TRACES: u64 = 0x7ace;
/// A ray for each of eight places along x, two apart. For each: how far away it hit and what (a hundred numbers of instances, geometries and
/// triangles), and the hit triangle's corners as they are kept in the pool.
const RAYS: &str = "
    RaytracingAccelerationStructure scene : register(t248, space1);
    RWByteAddressBuffer places : register(u248, space1);
    RWByteAddressBuffer pool : register(u254, space1);
    RWByteAddressBuffer o : register(u4, space1);
    [numthreads(8, 1, 1)] void main(uint n : SV_DispatchThreadID) {
        RayDesc ray;
        ray.Origin = float3(2 * n + 0.25, 0.25, -10);
        ray.Direction = float3(0, 0, 1);
        ray.TMin = 0;
        ray.TMax = 1000;
        RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
        q.TraceRayInline(scene, 0, 0xff, ray);
        q.Proceed();
        uint2 hit = 0;
        float3 corner[3] = { float3(0, 0, 0), float3(0, 0, 0), float3(0, 0, 0) };
        uint all = 0;
        if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) {
            uint g = q.CommittedGeometryIndex(), t = q.CommittedPrimitiveIndex();
            hit = uint2(asuint(q.CommittedRayT()), q.CommittedInstanceID() * 10000 + g * 100 + t);
            uint at = places.Load(4 * q.CommittedInstanceIndex());
            if (at == 0xffffffff) all = 0xffffffff;
            else {
                uint count = pool.Load(at), first = pool.Load(at + 4 + 4 * g);
                all = pool.Load(at + 4 + 4 * count);
                for (uint c = 0; c < 3; ++c) corner[c] = asfloat(pool.Load3(at + 4 * (count + 2) + 36 * (first + t) + 12 * c));
            }
        }
        o.Store2(48 * n, hit);
        o.Store(48 * n + 8, all);
        for (uint c = 0; c < 3; ++c) o.Store3(48 * n + 12 + 12 * c, asuint(corner[c]));
    }";

/// The persistent view a light of the game's data names.
const NAMED: u32 = 77;
/// The first of those rays, through the structure in the slot whose number a light has in the game's memory, as the game's programs do it: what the list of
/// shifts says of the slot, how far away the ray hit, and what.
const LAMP: &str = "
    ByteAddressBuffer t_shifts : register(t253, space1);
    RaytracingAccelerationStructure scene : register(t248, space1);
    RWByteAddressBuffer lamp : register(u4, space1);
    [numthreads(1, 1, 1)] void main() {
        uint slot = lamp.Load(0) & 0xffffff;
        uint says = t_shifts.Load(4 * slot);
        uint2 hit = 0;
        RayDesc ray;
        ray.Origin = float3(0.25, 0.25, -10);
        ray.Direction = float3(0, 0, 1);
        ray.TMin = 0;
        ray.TMax = 1000;
        RayQuery<RAY_FLAG_FORCE_OPAQUE> q;
        if (slot == 0) q.TraceRayInline(scene, 0, 0xff, ray);
        else {
            if (says != 128) {
                lamp.Store3(4, uint3(says, 0, 0));
                return;
            }
            RaytracingAccelerationStructure own = ResourceDescriptorHeap[slot];
            q.TraceRayInline(own, 0, 0xff, ray);
        }
        q.Proceed();
        if (q.CommittedStatus() == COMMITTED_TRIANGLE_HIT) hit = uint2(asuint(q.CommittedRayT()), q.CommittedInstanceID());
        lamp.Store3(4, uint3(says, hit));
    }";

#[derive(Debug, PartialEq, Clone, Copy)]
struct Hit {
    far: f32,
    what: u32,
    all: u32,
    corners: [[f32; 3]; 3],
}
const MISS: Hit = Hit { far: 0.0, what: 0, all: 0, corners: [[0.0; 3]; 3] };

/// Where the test has its things, behind [`HIGH`].
const INSTANCES: u64 = HIGH + 0x4000;
const SIZES: u64 = RESULTS + 0x4000;

struct Scene {
    d: Desk,
    program: usize,
}

impl Scene {
    fn new() -> Option<Scene> {
        Self::of("rays", RAYS, [vec![], vec![248], vec![ROOT_UAV, 248, 254]])
    }

    fn of(name: &str, program: &str, roots: [Vec<u8>; 3]) -> Option<Scene> {
        let code = compiled("cs_6_6", program)?;
        let places = u32::from(roots[2].contains(&248));
        let data = Data { stage: COMPUTE, roots, raw_srvs: vec![[248, u32::from(TABLE_A), 1, places]], ..Data::default() };
        let object = Object { programs: vec![(5, TRACES)], parts: vec![] };
        let mut d = Desk::new(name, &[(TRACES, 3, 0, data.written(), code)], &[object])?;
        let table = d.layout(2, &[(3, 1)], &[], &[]);
        let program = d.m.take(0x130);
        put(program + 0x108, [0xffu8, 0xff, TABLE_A, 0xff]);
        put(program + 0xe8 + 16, table);
        put(program + 0x10e, [CONSTANTS, 1]);
        put(program + 0x112, [ROOT_UAV, 1]);
        put(program + 0x120, 1usize);
        d.set(at::PROGRAM, program);
        let (_, _, _, unordered) = Pipe::Compute.values();
        d.set(unordered, RESULTS);
        Some(Scene { d, program })
    }

    /// A geometry of triangles in the engine's own words.
    fn geometry(&self, formats: [u32; 2], counts: [u32; 2], transform: u64, numbers_at: u64, corners_at: u64, stride: u64) -> [u64; 7] {
        let both = |a: [u32; 2]| u64::from(a[0]) | u64::from(a[1]) << 32;
        [1 << 32, transform, both(formats), both(counts), numbers_at, corners_at, stride]
    }

    /// A geometry in the console's own form: small corners behind their head (z, y, x in steps), triangles packed in two blocks.
    fn packed(&self, transform: u64) -> [u64; 7] {
        let small = HIGH + 0x800;
        let head = [1.0f32.to_bits(), 0, (-1f32).to_bits(), 0, 0.5f32.to_bits(), 0.25f32.to_bits(), 1f32.to_bits(), 0];
        let one = |[x, y, z]: [f32; 3]| {
            let n = [((z - 1.0) / 0.5) as u32, (y / 0.25) as u32, (x + 1.0) as u32];
            [n[0] << 8 | n[1] & 0xff, n[2] << 16 | n[1] >> 8]
        };
        self.d.write(small, &head);
        let own: Vec<u32> = [corners(0.0, 3.0), corners(1.0, 4.0)].concat().into_iter().flat_map(one).collect();
        self.d.write(small + 32, &own);
        let packed = HIGH + 0xc04;
        // Two blocks: the numbers of the first begin at 1, those of the second at 4. Triangle 0 from the second, 1 from the first.
        let blocks = [2, 2, 9, 0, 1, 0, 0, 0, 4, 0, 0, 1 << 21 | 1 << 7 | 2 << 14, 1 << 7 | 2 << 14];
        self.d.write(packed, &blocks);
        self.d.write(packed + 52, &[7, 1 | 2 << 16, 3 | 4 << 16, 5]);
        self.geometry([53, 16], [6, 6], transform, packed, small + 32, 8)
    }

    /// The engine's record of a structure, and memory for it as the engine takes it.
    fn record(&mut self, flags: u32, geometries: &[[u64; 7]], size_to: usize) -> (usize, u64) {
        let list = self.d.m.take(56 * geometries.len());
        geometries.iter().enumerate().for_each(|(i, g)| put(list + 56 * i, *g));
        self.record_of(Inputs::new(1, flags, geometries.len() as u32, list as u64), size_to)
    }

    fn record_of(&mut self, of: Inputs, size_to: usize) -> (usize, u64) {
        let record = self.d.m.take(0x40);
        put(record + 0x20, size_to);
        put(record + 0x28, of);
        // SAFETY: what was just written.
        let sizes = unsafe { self.d.r.rays.sizes_of(record + 0x28) };
        put(record, sizes);
        (record, self.d.r.rays.take(sizes[0]).expect("memory for a structure"))
    }

    /// A buffer of the engine's that takes a size.
    fn size_object(&mut self, at: u64) -> usize {
        let object = self.d.m.take(0x40);
        put(object + 0x38, at);
        object
    }

    /// Instances (an identity moved along x, its number, its structure) and a structure of them, bound to the program.
    fn top(&mut self, instances: &[(f32, u32, u64)]) -> u64 {
        for (i, &(x, number, of)) in instances.iter().enumerate() {
            let rows = [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0].map(f32::to_bits);
            let mut words = rows.to_vec();
            words.extend([number | 0xff << 24, 0, of as u32, (of >> 32) as u32]);
            self.d.write(INSTANCES + 64 * i as u64, &words);
        }
        let (record, to) = self.record_of(Inputs::new(TOP, 8, instances.len() as u32, INSTANCES), 0);
        // SAFETY: records of the test's.
        unsafe { self.d.rec.build(&[record], &[to], &[]) };
        self.show(to);
        to
    }

    /// The words of a view of a structure.
    fn view(at: u64) -> records::Words {
        let mut desc = [0u32; 10];
        (desc[1], desc[4], desc[5]) = (11, at as u32, (at >> 32) as u32);
        let words = records::of_object(false, Name::default(), Some(&desc), records::NOWHERE).expect("a view of a structure");
        assert_eq!(records::structure_of(&words), Some(at));
        words
    }

    /// The view of a structure, bound to the program.
    fn show(&mut self, at: u64) {
        let record = self.d.m.of(Self::view(at));
        self.d.bind(0, 3, record);
        self.d.raise(engine::DISPATCH_MASK);
    }

    fn hits(&mut self) -> Vec<Hit> {
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { self.d.rec.dispatch([1, 1, 1], None) };
        let float = |w: &u32| f32::from_bits(*w);
        let hit = |w: &[u32]| Hit { far: float(&w[0]), what: w[1], all: w[2], corners: std::array::from_fn(|c| std::array::from_fn(|i| float(&w[3 + 3 * c + i]))) };
        self.d.results(96).chunks(12).map(hit).collect()
    }
}

/// A triangle over the first ray's place, `x` to the right, `z` away, with its corners in this order.
fn corners(x: f32, z: f32) -> [[f32; 3]; 3] {
    [[x, 0.0, z], [x + 1.0, 0.0, z], [x, 1.0, z]]
}
fn hit(what: u32, z: f32, all: u32, x: f32) -> Hit {
    Hit { far: z + 10.0, what, all, corners: corners(x, z) }
}

/// Geometries of the same corners and numbers in the console's form, in one structure and in the next of the same call: they are unpacked once.
#[test]
fn geometries_of_the_same_corners_share_them() {
    let Some(mut s) = Scene::new() else { return };
    let moved = s.d.m.of([1.0f32, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
    let (first, second) = (s.packed(0), s.packed(moved as u64));
    let ((a, a_at), (b, b_at)) = (s.record(4, &[first, second], 0), s.record(4, &[first], 0));
    // SAFETY: records of the test's.
    unsafe { s.d.rec.build(&[a, b], &[a_at, b_at], &[0, 0]) };
    s.top(&[(0.0, 1, a_at), (8.0, 2, b_at)]);
    let got = s.hits();
    let near = got[0];
    assert!(near.far == 13.0 && near.what / 100 == 100 && near.all == 4, "{near:?}");
    assert_eq!(got[2], Hit { far: 14.0, what: near.what + 100, corners: near.corners.map(|[x, y, z]| [x + 4.0, y, z + 1.0]), ..near });
    assert_eq!(got[4], Hit { what: near.what + 10000, all: 2, ..near });
    assert_eq!([1, 3, 5, 6, 7].map(|n| got[n]), [MISS; 5]);
    s.d.rec.tell();
    let line = s.d.r.rays.line();
    assert!(line.contains("2 buffers unpacked and 4 shared"), "{line}");
    s.d.rec.segment();
    s.d.quiet();
}

#[test]
fn rays_hit_what_the_engine_described() {
    let Some(mut s) = Scene::new() else { return };
    // Nothing is shown, and then something nobody built: rays hit nothing.
    assert_eq!(s.hits(), [MISS; 8]);
    let floats = |c: &[[f32; 3]]| c.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();

    // Plain: two triangles in one geometry, and one in another, moved by a transform of the record's (3 to the right and 1 away).
    let (plain, numbers) = (HIGH + 0x100, HIGH + 0x400);
    s.d.write(plain, &floats(&[corners(0.0, 5.0), corners(2.0, 6.0)].concat()));
    s.d.write(numbers, &[1 << 16, 2 | 3 << 16, 4 | 5 << 16]);
    let moved = s.d.m.of([1.0f32, 0.0, 0.0, 4.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0]);
    let first = s.geometry([57, 6], [6, 6], 0, numbers, plain, 12);
    let second = s.geometry([0, 6], [0, 3], moved as u64, 0, plain, 12);
    let flags = ALLOW_UPDATE | ALLOW_COMPACTION | 4;
    let size = s.size_object(SIZES);
    s.d.write(SIZES, &[77, 77]);
    let (a, a_at) = s.record(flags, &[first, second], size);
    let own = s.packed(0);
    let (b, b_at) = s.record(4, &[own], 0);
    // SAFETY: records of the test's.
    unsafe { s.d.rec.build(&[a, b], &[a_at, b_at], &[0, 0]) };
    s.top(&[(0.0, 1, a_at), (8.0, 2, b_at), (12.0, 3, 0)]);
    let want = [
        hit(10000, 5.0, 3, 0.0),
        hit(10001, 6.0, 3, 2.0),
        // (What is kept is where it lies in its structure: moved by the geometry's transform, not by the instance's.)
        hit(10100, 6.0, 3, 4.0),
        MISS,
        Hit { corners: corners(0.0, 3.0), ..hit(20001, 3.0, 2, 0.0) },
        MISS,
        MISS,
        MISS,
    ];
    // Numbers of the packed ones: block 0 from 1 on: 1, 2, 3 (of 0-based corners 1, 2, 3); block 1 from 4 on.
    let got = s.hits();
    assert_eq!(got[..4], want[..4]);
    assert!(got[4].what / 10000 == 2 && got[4].all == 2, "{:?}", got[4]);
    assert_eq!(got[5..], want[5..]);
    // SAFETY: a program of the test's.
    assert_eq!(unsafe { get::<usize>(s.program + 0x120) }, 1);

    // Its smaller size is where the engine reads it, for the one that can be.
    let size = s.d.memory(SIZES, 2);
    // SAFETY: the record of the test's.
    let whole = unsafe { get::<u64>(a) };
    assert!(size[1] == 0 && size[0] > 0x40 && u64::from(size[0]) <= whole, "{size:?} of {whole}");

    // Moved corners: brought up to date.
    s.d.write(plain, &floats(&corners(0.0, 7.5)));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[a_at], &[1]) };
    s.top(&[(0.0, 1, a_at)]);
    let got = s.hits();
    assert_eq!((got[0], got[1], got[2]), (hit(10000, 7.5, 3, 0.0), want[1], hit(10100, 8.5, 3, 4.0)));

    // Made smaller; the first one goes. It can still be brought up to date.
    let small = s.d.r.rays.take(size[0].into()).unwrap();
    // SAFETY: as above.
    unsafe { s.d.rec.make_small(&[a_at], &[small]) };
    s.top(&[(0.0, 4, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (hit(40000, 7.5, 3, 0.0), Hit { what: 40001, ..want[1] }));
    assert!(s.d.r.rays.given_back(a_at, ""));
    (0..8).for_each(|_| s.d.r.frame());
    s.d.write(plain, &floats(&corners(0.0, 2.0)));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[a], &[small], &[1]) };
    s.top(&[(2.0, 5, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (MISS, hit(50000, 2.0, 3, 0.0)));
    s.d.rec.tell();
    let line = s.d.r.rays.line();
    assert!(line.contains("2 built (0 failed, 0 of the game's files, 0 in place of an update), 2 brought up to date, 4 of instances (6 instances, 1 null, 0 freed/unbuilt, 0 non-finite), 1 made smaller; 2 buffers unpacked"), "{line}");

    // Instances the card's builder must not see (it may never come back from them): of a structure that was given back, of memory nothing was
    // built in, of an address that is not ours or in the middle of ours, and one that lies nowhere. The good one behind them is hit.
    let unbuilt = s.d.r.rays.take(0x1000).unwrap();
    s.top(&[(0.0, 1, a_at), (0.0, 2, unbuilt), (0.0, 3, HIGH), (0.0, 4, small + 8), (f32::NAN, 5, small), (2.0, 6, small)]);
    let got = s.hits();
    assert_eq!((got[0], got[1]), (MISS, hit(60000, 2.0, 3, 0.0)));
    assert_eq!(s.d.r.rays.filtered_counts(), [1, 4, 1], "1 earlier null, 4 bad-address instances, 1 NaN instance");
    s.d.rec.segment();
    s.d.quiet();
}

/// A table that names an address where one of triangles lies by now, and one of more instances than its memory has room for: rays hit nothing, and the card
/// comes back.
#[test]
fn rays_go_through_nothing_but_structures_of_instances() {
    let Some(mut s) = Scene::new() else { return };
    let own = s.packed(0);
    let (a, a_at) = s.record(4, &[own], 0);
    // SAFETY: records of the test's.
    unsafe { s.d.rec.build(&[a], &[a_at], &[0]) };
    s.top(&[(0.0, 1, a_at)]);
    assert_eq!(s.hits()[0].what / 10000, 1);
    s.show(a_at);
    assert_eq!(s.hits(), [MISS; 8]);
    let (record, to) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    put(record + 0x28, Inputs::new(TOP, 8, 5000, INSTANCES));
    // SAFETY: as above.
    unsafe { s.d.rec.build(&[record], &[to], &[]) };
    s.show(to);
    assert_eq!(s.hits(), [MISS; 8]);
    assert_eq!(s.d.r.rays.traced(to), Err("a structure for rays that was not built"), "failed build must not be overwritten with an empty structure");
    assert_eq!(s.d.r.rays.counts.failed_builds.load(Relaxed), 1, "failed build must be counted separately");
    s.d.rec.segment();
    let mut whys: Vec<_> = s.d.r.whys.lock().unwrap().drain().map(|(why, _)| why).collect();
    whys.sort();
    assert_eq!(whys, ["a structure for rays that was not built", "a structure for rays where one of triangles has come to lie", "a structure that takes more than its memory"]);
    s.d.quiet();
}

/// What a light finds: what the list of shifts says of the slot, how far away, and what.
type Found = (u32, f32, u32);

impl Scene {
    fn lamps(name: &str) -> Option<Scene> {
        Self::of(name, LAMP, [vec![], vec![248, 253], vec![ROOT_UAV]])
    }

    /// Records a ray of a light with that slot in its data, the `n`th of the list.
    fn looks(&mut self, n: u64, slot: u32) {
        let (_, _, _, unordered) = Pipe::Compute.values();
        self.d.set(unordered, RESULTS + 0x100 * n);
        self.d.raise(engine::DISPATCH_MASK);
        self.d.write(RESULTS + 0x100 * n, &[slot, 9, 9, 9]);
        // SAFETY: the context is as the engine leaves it before a dispatch, and this is its thread.
        unsafe { self.d.rec.dispatch([1, 1, 1], None) };
    }

    /// Runs the list: what those rays found.
    fn found<const N: usize>(&mut self) -> [Found; N] {
        let all = self.d.results(0x40 * N);
        std::array::from_fn(|n| (all[0x40 * n + 1], f32::from_bits(all[0x40 * n + 2]), all[0x40 * n + 3]))
    }

    fn look(&mut self, slot: u32) -> Found {
        self.looks(0, slot);
        let [found] = self.found();
        found
    }

    /// The view a light names shows the structure at an address from now on.
    fn named(&self, at: u64) {
        let record = self.d.record(NAMED);
        put(record, Self::view(at));
        // SAFETY: a record of the test's.
        unsafe { self.d.r.views.record(NAMED, record as u64) };
    }

    /// The record of a structure of one triangle, so far away, and memory for it.
    fn one(&mut self, z: f32) -> (usize, u64) {
        let at = HIGH + 0x100 + (z as u64) * 0x40;
        self.d.write(at, &corners(0.0, z).iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>());
        let own = self.geometry([0, 6], [0, 3], 0, 0, at, 12);
        self.record(4, &[own], 0)
    }

    /// Such a structure, built.
    fn away(&mut self, z: f32) -> u64 {
        let (record, to) = self.one(z);
        // SAFETY: a record of the test's.
        unsafe { self.d.rec.build(&[record], &[to], &[0]) };
        to
    }

    /// A structure of instances of a light's own is built, of one instance with that number.
    fn own(&mut self, record: usize, at: u64, number: u32, of: u64) {
        self.d.write(INSTANCES + 48, &[number | 0xff << 24, 0, of as u32, (of >> 32) as u32]);
        // SAFETY: a record of the test's.
        unsafe { self.d.rec.build(&[record], &[at], &[]) };
    }
}

/// The card may never come back from memory where nothing is built yet, or from what was built of others that have gone since. So a light's own structure is
/// traced behind its build and not before, whatever the processor has recorded meanwhile, and no longer than it is kept up while others go.
#[test]
fn a_light_waits_for_its_structure() {
    let Some(mut s) = Scene::lamps("waiting lamps") else { return };
    let (near, far) = (s.away(2.0), s.away(5.0));
    s.top(&[(0.0, 3, far)]);
    let (record, at) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    s.named(at);
    const NOT: Found = (0, 0.0, 0);
    // All of it is recorded before any of it runs.
    s.looks(0, NAMED);
    s.own(record, at, 4, near);
    s.looks(1, NAMED);
    assert_eq!(s.found(), [NOT, (128, 12.0, 4)]);
    // As long as nothing goes it stays as it is.
    (0..20).for_each(|_| s.d.r.frame());
    assert_eq!(s.look(NAMED), (128, 12.0, 4));
    // A structure goes, and some frames later its memory may be another's.
    s.d.rec.end();
    assert!(s.d.r.rays.given_back(near, ""));
    s.d.r.frame();
    assert_eq!(s.look(NAMED), NOT);
    // It is built again, of others.
    s.looks(0, NAMED);
    s.own(record, at, 5, far);
    s.looks(1, NAMED);
    assert_eq!(s.found(), [NOT, (128, 15.0, 5)]);
    // Kept up in every third frame, it is there for every ray.
    for n in 0..12 {
        s.d.rec.end();
        let other = s.away(2.0);
        s.d.rec.end();
        assert!(s.d.r.rays.given_back(other, ""));
        s.d.r.frame();
        if n % 3 == 0 {
            s.own(record, at, 5, far);
        }
        assert_eq!(s.look(NAMED), (128, 15.0, 5), "{n}");
    }
    s.d.rec.segment();
    s.d.quiet();
}

/// Nor may one of instances be built with one the card has yet to build, though the processor has recorded that already: it is left out until then.
#[test]
fn what_is_not_built_yet_is_no_instance() {
    let Some(mut s) = Scene::lamps("early lamps") else { return };
    let (far, gone) = (s.away(5.0), s.away(2.0));
    s.top(&[(0.0, 3, far)]);
    let (record, at) = s.record_of(Inputs::new(TOP, 8, 1, INSTANCES), 0);
    s.named(at);
    // Its memory still has in it what was there before.
    s.d.rec.end();
    assert!(s.d.r.rays.given_back(gone, ""));
    (0..=super::super::super::field::FRAMES).for_each(|_| s.d.r.frame());
    let (late, late_at) = s.one(7.0);
    assert_eq!(late_at, gone);
    // (The scene's own is built again, as the engine does it in every frame.)
    s.top(&[(0.0, 3, far)]);
    s.d.rec.end();
    s.own(record, at, 4, late_at);
    s.looks(0, NAMED);
    // SAFETY: a record of the test's.
    unsafe { s.d.rec.build(&[late], &[late_at], &[0]) };
    s.looks(1, NAMED);
    s.own(record, at, 4, late_at);
    s.looks(2, NAMED);
    assert_eq!(s.found(), [(128, 0.0, 0), (128, 0.0, 0), (128, 17.0, 4)]);
    s.d.rec.segment();
    s.d.quiet();
}

/// A light can name a structure of its own by the number of its view: programs trace it while it is there, and nothing in its place else.
#[test]
fn a_light_names_a_structure_by_the_number_of_its_view() {
    let Some(mut s) = Scene::lamps("lamps") else { return };
    let (near, far) = (s.away(2.0), s.away(5.0));
    // The scene's structure, which a light without one of its own goes by.
    let scene = s.top(&[(0.0, 3, far)]);
    assert_eq!(s.look(0).1, 15.0);
    // Its own has memory and a view, and nobody has built it.
    let own = Inputs::new(TOP, 8, 1, INSTANCES);
    let (record, at) = s.record_of(own, 0);
    s.named(at);
    assert_eq!(s.look(NAMED), (0, 0.0, 0));
    // Now somebody does; and again, as in every frame.
    for (n, z, of) in [(4, 2.0, near), (5, 5.0, far)] {
        s.own(record, at, n, of);
        assert_eq!(s.look(NAMED), (128, z + 10.0, n));
    }
    // The slot shows another that is there already, something else, and the first one again. (Their builds may be on their way to the card for all the
    // processor knows. So it is the next one that marks the slot, or time.)
    s.named(scene);
    assert_eq!(s.look(NAMED).0, 0);
    s.d.rec.end();
    (0..4).for_each(|_| s.d.r.frame());
    assert_eq!(s.look(NAMED).0, 128);
    // SAFETY: a record of nothing.
    unsafe {
        put(s.d.record(NAMED), constant_record(HIGH, 256));
        s.d.r.views.record(NAMED, s.d.record(NAMED) as u64);
    }
    assert_eq!(s.look(NAMED), (0, 0.0, 0));
    s.named(at);
    assert_eq!(s.look(NAMED), (128, 15.0, 5));
    // (A word of a table names the slot, and nothing else.)
    assert_eq!((s.d.r.views.word(NAMED, true), s.d.r.views.shift(NAMED)), (NAMED, 0));
    // It is given back, and its memory goes to one of triangles: nothing of it is traced.
    s.d.rec.end();
    assert!(s.d.r.rays.given_back(at, ""));
    assert_eq!(s.look(NAMED), (0, 0.0, 0));
    s.d.rec.segment();
    s.d.quiet();
}
