//! EngineHook 3.2 `list/rt-gather`: pipelined multi-threaded RT scene gather
//! for retail Xbox Series build 1.0.2.1 (`game_scarlett_master.exe`, GPL-3.0-or-later).
//!
//! Replaces the title's single-threaded entity-to-RT-instance walk at `0x16efab6`
//! (`target = 0x3261fd0`) with `enginehook-rt-gather`. A helper thread looks at
//! upcoming 64-record blocks (read-only) while the walk thread commits each block
//! in exact original order through the title's own callbacks.
//! Set `LARP_NO_RT_GATHER=1` to keep the title's single-threaded walk.

mod hand;
mod helpers;
mod ours;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use enginehook_rt_gather::compare::ARMS;
use enginehook_rt_gather::fade::{Fades, fade};
use enginehook_rt_gather::head::Tangent;
use enginehook_rt_gather::mem::{Memory, Process};
use enginehook_rt_gather::title::Title;
use enginehook_rt_gather::world::World;

const BLOCK: u32 = 64;

const WALK_CALL_RVA: usize = 0x16e_fab6;
const WALK_CALL_BYTES: [u8; 5] = [0xe8, 0x15, 0x25, 0xb7, 0x01];

static GEOMETRY: AtomicUsize = AtomicUsize::new(0);
static INSTANCE: AtomicUsize = AtomicUsize::new(0);
static GIVEN: [AtomicUsize; ARMS.len()] = [const { AtomicUsize::new(0) }; ARMS.len()];
static NEAR: AtomicUsize = AtomicUsize::new(0);
static TAIL: AtomicUsize = AtomicUsize::new(0);
static TAGGED: AtomicUsize = AtomicUsize::new(0);
static PLACES: OnceLock<Places> = OnceLock::new();

type GeometryFn = extern "system" fn(
    usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize,
    usize, usize, usize, usize, usize, usize, usize, usize, usize, usize,
) -> usize;
type InstanceFn =
    extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize) -> usize;
type GivenFn = extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> usize;
type NearFn = extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> usize;
type TailFn = extern "system" fn(usize) -> usize;
type TaggedFn = extern "system" fn(usize, usize, usize) -> usize;

unsafe fn title<F: Copy>(at: usize) -> F {
    debug_assert_eq!(size_of::<F>(), size_of::<usize>());
    // SAFETY: by contract.
    unsafe { std::mem::transmute_copy(&at) }
}

unsafe fn kept<F: Copy>(slot: &AtomicUsize) -> F {
    // SAFETY: slots filled by `install` before call site is retargeted.
    unsafe { title(slot.load(Ordering::Acquire)) }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Places {
    pub tan: usize,
    pub handle_flag: usize,
    pub level_for: usize,
    pub model_test_a: usize,
    pub model_test_b: usize,
    pub kind9_pool: usize,
    pub kind9_second: usize,
    pub kind9_key_at: usize,
    pub kind9_flags_at: usize,
    pub body_picture: usize,
    pub body_frame: usize,
    pub strand_room: usize,
    pub slot_matrix: usize,
    pub slot_bounds: usize,
    pub slot_centre: usize,
    pub slot_shape_switch: usize,
    pub slot_shape: usize,
    pub slot_shape_other: usize,
    pub slot_fade: usize,
    pub slot_fade_first: usize,
    pub fade_shared: usize,
    pub fade_shared_first: usize,
    pub fade_own: usize,
    pub fade_own_first: usize,
    pub fade_copies: usize,
    pub fade_step: usize,
    pub fade_pick: usize,
    pub thread_kind_at: usize,
    pub frame: usize,
    pub camera: usize,
    pub camera_cell: usize,
    pub fade: usize,
    pub switches: usize,
    pub scales: usize,
    pub cell: usize,
    pub one: usize,
    pub cell_weights: usize,
    pub cell_back: usize,
    pub row1: usize,
    pub row2: usize,
    pub height_step: usize,
    pub piece_switch: usize,
    pub heights: usize,
    pub heights_count: usize,
    pub body_axis: usize,
    pub strand_count: usize,
    pub marked_count: usize,
    pub marked_on: usize,
    pub entity_records: usize,
    pub scene_geometry: usize,
    pub build_word: usize,
    pub body_geometry: usize,
    pub marked_list: usize,
    pub marked_rows: usize,
    pub mark_scale: usize,
    pub build_record: usize,
    pub entity_record: usize,
    pub tag_row: usize,
    pub touch: usize,
    pub touch_second: usize,
    pub height_place: usize,
    pub kind_record: usize,
    pub pool_room: usize,
    pub body_geometry_own_fn: usize,
    pub body_geometry_fn: usize,
    pub curve: usize,
    pub mark: usize,
    pub grow_marked_rows: usize,
    pub part_near: usize,
    pub part_far: usize,
    pub slot_part_drawn: usize,
    pub slot_part_type: usize,
    pub head_owner: usize,
    pub head_words: usize,
    pub head_list: usize,
    pub head_base: usize,
    pub build_records: usize,
    pub cleared_word: usize,
    pub kept_heap: usize,
    pub kept_heap_begin_at: usize,
    pub heights_halves: usize,
    pub geometry_tables: usize,
    pub geometry_current: usize,
}

impl Places {
    const fn retail_1021(base: usize) -> Self {
        Self {
            tan: base + 0x5f4_0840,
            handle_flag: base + 0x4e3_e340,
            level_for: base + 0x52e_c9d0,
            model_test_a: base + 0x4ec_8070,
            model_test_b: base + 0x4ec_aff0,
            kind9_pool: base + 0x4e9_29d0,
            kind9_second: base + 0x4e4_c850,
            kind9_key_at: 0x58,
            kind9_flags_at: 0x84,
            body_picture: base + 0x173_6b20,
            body_frame: base + 0x261_df20,
            strand_room: base + 0x554_f7c0,
            slot_matrix: 0xa0,
            slot_bounds: 0xb0,
            slot_centre: 0xc0,
            slot_shape_switch: 0xe0,
            slot_shape: 0xf8,
            slot_shape_other: 0x100,
            slot_fade: 0x178,
            slot_fade_first: 0x180,
            fade_shared: base + 0x4e6_5350,
            fade_shared_first: base + 0x4e6_56e0,
            fade_own: base + 0x557_9b90,
            fade_own_first: base + 0x4ed_f480,
            fade_copies: base + 0xa15_e080,
            fade_step: base + 0x615_9ce0,
            fade_pick: base + 0x617_2270,
            thread_kind_at: 0x12d8,
            frame: base + 0x77a_e494,
            camera: base + 0x840_d8d0,
            camera_cell: base + 0x840_d8c0,
            fade: base + 0x6ad_b3c4,
            switches: base + 0x840_d8e1,
            scales: base + 0xab4_a400,
            cell: base + 0x615_a290,
            one: base + 0x5fc_6ed8,
            cell_weights: base + 0x615_9c90,
            cell_back: base + 0x615_ad78,
            row1: base + 0x615_9bc0,
            row2: base + 0x615_afb0,
            height_step: base + 0x615_9c28,
            piece_switch: base + 0x840_dc58,
            heights: base + 0x840_6468,
            heights_count: base + 0x840_647a,
            body_axis: base + 0x8fd_bdb0,
            strand_count: base + 0x840_647c,
            marked_count: base + 0x840_647e,
            marked_on: base + 0x840_d8e3,
            entity_records: base + 0x840_6440,
            scene_geometry: base + 0x840_db40,
            build_word: base + 0x840_d918,
            body_geometry: base + 0x840_dbc0,
            marked_list: base + 0x840_63e8,
            marked_rows: base + 0x840_d890,
            mark_scale: base + 0x615_b98c,
            build_record: base + 0x4ee_0570,
            entity_record: base + 0x509_4fa0,
            tag_row: base + 0x531_0dd0,
            touch: base + 0x4e8_9f90,
            touch_second: base + 0x4e2_f880,
            height_place: base + 0x4e9_4180,
            kind_record: base + 0x06a_87c0,
            pool_room: base + 0x4ee_01b0,
            body_geometry_own_fn: base + 0x326_b1e0,
            body_geometry_fn: base + 0x552_d4c0,
            curve: base + 0x4da_cf70,
            mark: base + 0x261_ee30,
            grow_marked_rows: base + 0x5d4_2850,
            part_near: base + 0x4e5_1ee0,
            part_far: base + 0x4e5_1ed0,
            slot_part_drawn: 0x60,
            slot_part_type: 0x68,
            head_owner: base + 0x856_26b0,
            head_words: base + 0x616_de60,
            head_list: base + 0x840_6390,
            head_base: base + 0xa94_3aa0,
            build_records: base + 0x840_63d8,
            cleared_word: base + 0x840_db58,
            kept_heap: base + 0x840_63e0,
            kept_heap_begin_at: 0x20,
            heights_halves: base + 0x840_6460,
            geometry_tables: base + 0x840_d850,
            geometry_current: base + 0x840_d8a8,
        }
    }

    fn fades(&self) -> Fades {
        let at = |a: usize| a as u64;
        Fades {
            slot: at(self.slot_fade),
            slot_first: at(self.slot_fade_first),
            shared: at(self.fade_shared),
            shared_first: at(self.fade_shared_first),
            own: at(self.fade_own),
            own_first: at(self.fade_own_first),
            copies: at(self.fade_copies),
            one: at(self.one),
            step: at(self.fade_step),
            pick: at(self.fade_pick),
        }
    }

    fn thread_kind(&self) -> Option<u32> {
        match crate::engine::thread_block() {
            0 => None,
            // SAFETY: live TLS block of the title for this thread.
            block => Some(unsafe { ((block + self.thread_kind_at) as *const u32).read() }),
        }
    }

    fn world<M: Memory>(&self, m: &M) -> World {
        let at = |a: usize| a as u64;
        World {
            frame: m.u32(at(self.frame)),
            camera: m.v4(at(self.camera)),
            camera_cell: m.bytes(at(self.camera_cell)),
            fade: m.v4(at(self.fade)),
            switches: m.bytes(at(self.switches)),
            scales: at(self.scales),
            cell: m.f32(at(self.cell)),
            one: m.f32(at(self.one)),
            cell_weights: m.v4(at(self.cell_weights)),
            cell_back: m.f32(at(self.cell_back)),
            height_step: m.f32(at(self.height_step)),
            piece_switch: m.u8(at(self.piece_switch)),
            heights: at(self.heights),
            heights_count: at(self.heights_count),
            body_axis: m.v4(at(self.body_axis)),
            strand_count: at(self.strand_count),
            marked_count: at(self.marked_count),
            marked_on: at(self.marked_on),
            entity_records: at(self.entity_records),
            scene_geometry: at(self.scene_geometry),
            build_word: at(self.build_word),
            body_geometry: at(self.body_geometry),
            marked_list: at(self.marked_list),
            marked_rows: at(self.marked_rows),
            mark_scale: m.f32(at(self.mark_scale)),
            head_owner: at(self.head_owner),
            head_words: at(self.head_words),
            head_list: at(self.head_list),
            head_base: at(self.head_base),
            build_records: at(self.build_records),
            cleared_word: at(self.cleared_word),
            kept_records: match m.u64(at(self.kept_heap)) {
                0 => 0,
                heap => m.u64(heap + at(self.kept_heap_begin_at)),
            },
            heights_halves: at(self.heights_halves),
            geometry_tables: at(self.geometry_tables),
            geometry_current: at(self.geometry_current),
            row1: [m.f32(at(self.row1)), m.f32(at(self.row1) + 4)],
            row2: [m.i32(at(self.row2)), m.i32(at(self.row2) + 4)],
        }
    }
}

#[repr(C, align(16))]
struct Rows([[f32; 4]; 4]);

pub(super) struct Asked(&'static Places);

impl Asked {
    unsafe fn slot(entity: u64, slot: usize) -> usize {
        // SAFETY: live entity vtable lookup.
        unsafe { (((entity as *const usize).read() + slot) as *const usize).read() }
    }

    fn rows(&self, entity: u64, slot: usize) -> Rows {
        let mut out = Rows([[0.0; 4]; 4]);
        // SAFETY: pure title getter writing aligned 4x4 into `out`.
        unsafe {
            let f: unsafe extern "system" fn(u64, *mut Rows) = std::mem::transmute(Self::slot(entity, slot));
            f(entity, &mut out);
        }
        out
    }

    fn word(&self, entity: u64, slot: usize) -> u64 {
        // SAFETY: pure title getter.
        unsafe {
            let f: unsafe extern "system" fn(u64) -> u64 = std::mem::transmute(Self::slot(entity, slot));
            f(entity)
        }
    }
}

impl Tangent for Asked {
    fn tan(&self, radians: f32) -> f32 {
        // SAFETY: title's tanf.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(f32) -> f32>(self.0.tan)(radians) }
    }
}

impl Title for Asked {
    fn centre(&self, entity: u64) -> [f32; 4] {
        self.rows(entity, self.0.slot_centre).0[0]
    }
    fn matrix(&self, entity: u64) -> [[f32; 4]; 4] {
        self.rows(entity, self.0.slot_matrix).0
    }
    fn bounds(&self, entity: u64) -> [[f32; 4]; 4] {
        self.rows(entity, self.0.slot_bounds).0
    }
    fn body_picture(&self, id: u32) -> u64 {
        let mut out = [0u64; 3];
        // SAFETY: read-only table lookup.
        unsafe {
            let f = std::mem::transmute::<usize, unsafe extern "system" fn(*mut [u64; 3], u32) -> usize>(self.0.body_picture);
            f(&mut out, id);
        }
        out[0]
    }
    fn body_frame(&self, rows: &[[f32; 4]; 4], axis: [f32; 4], place: [f32; 4], n: [f32; 5], turn: u32, number: u32) -> [[f32; 4]; 4] {
        type Frame = unsafe extern "system" fn(*mut Rows, *const Rows, *const Rows, *const Rows, f32, f32, f32, u32, u32, f32, f32);
        let one = |v: [f32; 4]| Rows([v, [0.0; 4], [0.0; 4], [0.0; 4]]);
        let (mut out, rows, axis, place) = (Rows([[0.0; 4]; 4]), Rows(*rows), one(axis), one(place));
        // SAFETY: pure math function on aligned buffers.
        unsafe { std::mem::transmute::<usize, Frame>(self.0.body_frame)(&mut out, &rows, &axis, &place, n[0], n[1], n[2], turn, number, n[3], n[4]) };
        out.0
    }
    fn strand_room(&self) -> u32 {
        // SAFETY: pure getter.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn() -> u32>(self.0.strand_room)() }
    }
    fn fade(&self, entity: u64) -> [f32; 4] {
        self.rows(entity, self.0.slot_fade).0[0]
    }
    fn fade_of(&self, entity: u64, kind: u32) -> Option<[f32; 4]> {
        // SAFETY: reads title memory of live entity.
        let m = unsafe { Process::new() };
        fade(&m, &self.0.fades(), kind, entity)
    }
    fn shape_switch(&self, entity: u64) -> bool {
        self.word(entity, self.0.slot_shape_switch) as u8 != 0
    }
    fn shape_other(&self, entity: u64) -> u64 {
        self.word(entity, self.0.slot_shape_other)
    }
    fn shape(&self, entity: u64) -> u64 {
        self.word(entity, self.0.slot_shape)
    }
    fn kind9_record(&self, id: u32) -> u64 {
        // SAFETY: pure lookups.
        unsafe {
            let record = std::mem::transmute::<usize, unsafe extern "system" fn(u32) -> usize>(self.0.kind9_pool)(id);
            if record == 0 {
                return 0;
            }
            let key = ((record + self.0.kind9_key_at) as *const u32).read_unaligned();
            let flags = ((record + self.0.kind9_flags_at) as *const u8).read();
            std::mem::transmute::<usize, unsafe extern "system" fn(u32, u8) -> u64>(self.0.kind9_second)(key, flags)
        }
    }
    fn model_test_a(&self, model: u64, flag: u8) -> bool {
        // SAFETY: pure lookup.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u64, u8) -> u8>(self.0.model_test_a)(model, flag) != 0 }
    }
    fn model_test_b(&self, model: u64, flag: u8) -> u8 {
        // SAFETY: pure lookup.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u64, u8) -> u8>(self.0.model_test_b)(model, flag) }
    }
    fn handle_flag(&self, handle: u32) -> u32 {
        // SAFETY: pure lookup.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u32) -> u32>(self.0.handle_flag)(handle) }
    }
    fn part_drawn(&self, part: u64) -> bool {
        self.word(part, self.0.slot_part_drawn) as u8 != 0
    }
    fn part_type(&self, part: u64) -> u32 {
        self.word(part, self.0.slot_part_type) as u32
    }
    fn part_model(&self, part: u64, far: bool) -> u64 {
        let at = if far { self.0.part_far } else { self.0.part_near };
        // SAFETY: pure lookup.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u64) -> u64>(at)(part) }
    }
    fn level_for(&self, mask: u32, levels: u64) -> u32 {
        // SAFETY: pure lookup.
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(u32, u64) -> u32>(self.0.level_for)(mask, levels) }
    }
}

/// Installs EngineHook's pipelined multi-threaded RT scene gather hook.
///
/// # Safety
/// The retail 1.0.2.1 image is mapped at `base` and no title thread runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    if std::env::var("LARP_NO_RT_GATHER")
        .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
    {
        tracing::info!("rt-gather: disabled by LARP_NO_RT_GATHER");
        return Ok(());
    }
    // Verify a couple of internal call sites inside the walk to be certain we're on 1.0.2.1.
    const CHECKS: [(usize, [u8; 5]); 3] = [
        (0x326_af31, [0xe8, 0xca, 0x6a, 0x02, 0xfd]), // geometry_call -> 0x291a00
        (0x326_b1bc, [0xe8, 0x0f, 0x8a, 0xc2, 0x01]), // instance_call -> 0x4e93bd0
        (0x326_5fe5, [0xe8, 0x76, 0x5e, 0x00, 0x00]), // tail_call -> 0x326be60
    ];
    for &(rva, expected) in &CHECKS {
        // SAFETY: mapped title code at `base + rva`.
        let actual = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) };
        if actual != expected {
            return Err(format!("rt-gather: site at +{rva:#x} did not match 1.0.2.1"));
        }
    }

    GEOMETRY.store(base + 0x029_1a00, Ordering::Release);
    INSTANCE.store(base + 0x4e9_3bd0, Ordering::Release);
    GIVEN[0].store(base + 0x326_6d10, Ordering::Release); // Kind0Or21
    GIVEN[1].store(base + 0x06a_8870, Ordering::Release); // Composite
    GIVEN[2].store(base + 0x515_f6e0, Ordering::Release); // Kind25
    GIVEN[3].store(base + 0x326_8480, Ordering::Release); // Kind8
    GIVEN[4].store(base + 0x536_d5f0, Ordering::Release); // SimpleModel
    GIVEN[5].store(base + 0x326_8d30, Ordering::Release); // Kind2
    GIVEN[6].store(base + 0x326_94e0, Ordering::Release); // Kind23
    NEAR.store(base + 0x326_9cd0, Ordering::Release);
    TAIL.store(base + 0x326_be60, Ordering::Release);
    TAGGED.store(base + 0x06a_8720, Ordering::Release);

    let _ = PLACES.set(Places::retail_1021(base));
    let cpus = std::thread::available_parallelism().map(usize::from).unwrap_or(1);
    let use_helper = cpus >= helpers::PROCESSORS;
    helpers::take(use_helper);

    // SAFETY: verified 5-byte call site at WALK_CALL_RVA before title runs.
    unsafe {
        larp_loader::call_site(base + WALK_CALL_RVA, &WALK_CALL_BYTES, ours::walk as *const () as usize)
            .map_err(|e| format!("rt-gather: walk call hook failed: {e}"))?;
    }
    tracing::info!(cpus, helper = use_helper, "rt-gather: EngineHook pipelined RT scene gather installed");
    Ok(())
}
