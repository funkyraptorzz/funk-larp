//! Instruction lowering checks using the image-load fixture's root constants and UAV sink.

use super::int_image_load_tests::{
    dxil_names, dxil_records, emit_image_load_cs, emit_program, image_program, s_mov_b32, vop1,
    vop2, vop3,
};
use crate::emit::validator::Validator;
use crate::ir;
use crate::native::{HwStage, StageIo};

// Evaluate the short, straight-line expressions emitted by the two helpers
// below. LLVM operand IDs count back from the next value. Keep raw bits so
// sign, NaN payload and the two zeros are observable without a GPU.
fn scalar_bits(build: impl FnOnce(&mut super::Shader, usize) -> super::V) -> u32 {
    let mut shader = super::Shader::new(false);
    let c = shader.entry;
    let result = build(&mut shader, c);
    shader.m.terminate(c, super::Term::Ret);
    let mut values = Vec::<u32>::new();
    let mut constants = 0;
    dxil_records(&shader.m.write(), |block, code, ops| {
        let read = |i: usize| values[values.len() - ops[i] as usize];
        let f = |i| f32::from_bits(read(i));
        let bits = match (block, code) {
            (Some(11), 4) => {
                let n = (ops[0] >> 1) as u32;
                if ops[0] & 1 == 0 { n } else { n.wrapping_neg() }
            }
            (Some(11), 6) => ops[0] as u32,
            (Some(12), 1) => {
                constants = values.len();
                return;
            }
            (Some(12), 2) if ops[2] == super::Bin::Sub as u64 => (f(0) - f(1)).to_bits(),
            (Some(12), 2) if ops[2] == super::Bin::Add as u64 => (f(0) + f(1)).to_bits(),
            (Some(12), 3) if ops[2] == super::Cast::Bitcast as u64 => read(0),
            (Some(12), 28) if ops[2] == u64::from(super::pred::OLE) => u32::from(f(0) <= f(1)),
            (Some(12), 28) if ops[2] == u64::from(super::pred::OGE) => u32::from(f(0) >= f(1)),
            (Some(12), 29) => read(usize::from(read(2) == 0)),
            (Some(12), 34) if read(4) == 27 => f(5).floor().to_bits(),
            (Some(12), 10) => return,
            (Some(12), _) => panic!("unexpected scalar instruction {code}: {ops:?}"),
            _ => return,
        };
        values.push(bits);
    });
    match result {
        super::V::Inst(i) => values[constants + i as usize],
        super::V::Const(i) => values[i as usize],
        _ => unreachable!(),
    }
}

#[test]
fn ray_start_clamps_before_validation_and_preserves_nan_bits() {
    for x in [
        f32::NEG_INFINITY,
        -3.0,
        -0.0,
        0.0,
        0.25,
        f32::INFINITY,
        f32::from_bits(0xff80_0123),
        f32::from_bits(0x7fc0_1234),
    ] {
        let bits = scalar_bits(|s, c| {
            let input = s.m.i32(x.to_bits());
            super::rayquery::clamp_tmin(s, c, input)
        });
        assert_eq!(bits, if x <= 0.0 { 0 } else { x.to_bits() });
        let start = f32::from_bits(bits);
        assert!(start.is_nan() || start > -1.0);
        assert_eq!(start <= 0.0, x <= 0.0);
    }
}

#[test]
fn round_rpi_handles_both_sides_of_ties_and_large_odd_integers() {
    for x in [
        -8_388_609.0f32,
        -1.5,
        -0.5,
        0.5,
        1.5,
        8_388_609.0,
        16_777_215.0,
    ] {
        for a in [x.next_down(), x, x.next_up()] {
            let bits = scalar_bits(|s, c| {
                let input = s.m.f32(a.to_bits());
                super::round_rpi(s, c, input)
            });
            assert_eq!(
                f32::from_bits(bits) as i32,
                (f64::from(a) + 0.5).floor() as i32,
                "{a}"
            );
        }
    }
}

#[test]
fn move_and_select_modifiers_match_integer_masks() {
    // v_mov_b32 v0, -abs(v1) must clear the sign before flipping it.
    let [lo, hi] = vop3(0x181, 0, 257, 0, 0);
    let mov = emit_image_load_cs(&[lo | 1 << 8, hi | 1 << 29]);
    let [a0, a1] = vop3(0x11b, 6, 257, 255, 0);
    let [x0, x1] = vop3(0x11d, 0, 262, 255, 0);
    let masks = emit_image_load_cs(&[a0, a1, 0x7fff_ffff, x0, x1, 0x8000_0000]);
    assert!(mov == masks, "modified move differs from AND then XOR");

    // v_cndmask_b32 v0, -v1, abs(v2), vcc. The mask is a separate operand.
    let cmp = 0x7c00_0000 | 0xc2 << 17 | 3 << 9 | 128;
    let [lo, hi] = vop3(0x101, 0, 257, 258, 106);
    let selected = emit_image_load_cs(&[cmp, lo | 2 << 8, hi | 1 << 29]);
    let [x0, x1] = vop3(0x11d, 6, 257, 255, 0);
    let [a0, a1] = vop3(0x11b, 7, 258, 255, 0);
    let masks = emit_image_load_cs(&[
        cmp,
        x0,
        x1,
        0x8000_0000,
        a0,
        a1,
        0x7fff_ffff,
        vop2(1, 0, 7, 262),
    ]);
    assert!(
        selected == masks,
        "select modified the wrong arm or used float arithmetic"
    );
}

#[test]
fn modifiers_follow_sdwa_and_dpp_and_keep_output_clamp() {
    // v_mov_b32 v0, -v1 with either SDWA (high word) or DPP (quad permutation).
    // The same selection followed by a separate XOR must give the same DXIL.
    for (src, ext) in [
        (0xf9, 5 << 16 | 6 << 8 | 1),
        (0xfa, 0xff00_0000 | 0xb1 << 8 | 1),
    ] {
        let mov = emit_image_load_cs(&[vop1(1, 0, src), ext | 1 << 20]);
        let [x0, x1] = vop3(0x11d, 0, 262, 255, 0);
        let masks = emit_image_load_cs(&[vop1(1, 6, src), ext, x0, x1, 0x8000_0000]);
        assert!(mov == masks, "wrong modifier order on src0 {src:#x}");
    }

    let cmp = 0x7c00_0000 | 0xc2 << 17 | 3 << 9 | 128;
    let [lo, hi] = vop3(0x101, 0, 257, 258, 106);
    let clamped = emit_image_load_cs(&[cmp, lo | 1 << 15, hi | 1 << 29]);
    assert!(dxil_names(&clamped).iter().any(|n| n == "dx.op.unary.f32"));
}

#[test]
fn array_lod_reads_only_spatial_vgprs() {
    use crate::gfx10::{Fields, Operand};

    let mut validator = Validator::default_path().map(|path| Validator::load(Some(&path)).unwrap());
    for (dim, a16, count) in [(4, false, 1), (5, false, 2), (4, true, 1), (5, true, 1)] {
        // End exactly at v255. A phantom array slice would make IR
        // construction reject the query before the emitter can see it.
        let first = (256_u16 - u16::from(count)) as u8;
        let mut body: Vec<_> = (12..16).map(|s| s_mov_b32(s, 128)).collect();
        for i in 0..count {
            body.push(vop1(0x001, first + i, u16::from(i)));
        }
        body.extend([
            0x3c << 26 | 0x60 << 18 | 1 << 8 | dim << 3,
            u32::from(a16) << 30 | 3 << 21 | 4 << 16 | u32::from(first),
        ]);
        let mut native = image_program(&body);
        native.vgprs = 256;
        native.stage = HwStage::Ps;
        native.io = StageIo::Ps {
            inputs: vec![],
            input_addr: 0,
            db_shader_control: 0,
            cb_shader_mask: 0,
            patches: vec![],
        };
        let p = ir::build(&native.code, false, native.vgprs).unwrap();
        let lod = p.blocks[0]
            .insts
            .iter()
            .find(|i| i.name() == "image_get_lod")
            .unwrap();
        let Fields::Image { addr, .. } = &lod.fields else {
            unreachable!()
        };
        assert!(matches!(addr.as_slice(), [Operand::Vector { reg, dwords }]
            if *reg == first && *dwords == count));
        let mut dxil = emit_program(&native, &p);
        assert!(
            dxil_names(&dxil)
                .iter()
                .any(|n| n == "dx.op.calculateLOD.f32")
        );
        if let Some(v) = &mut validator {
            v.validate(&mut dxil).expect("array LOD DXIL");
        }
    }
}

/// The compiler's "next distinct value" waterfall over a wave minimum, as in the clustered
/// light walk of `4af5fbd951bb410a` (a release DRED hang, no page fault, once the loop limit
/// was gone): each lane has `v1` items; a lane with items left offers its next index (`v6`),
/// one that is done offers the identity; the whole-wave section takes the minimum over the
/// live lanes (`s[44:45]`, EXEC before whole-quad mode), the loop leaves once that is the
/// identity, and the lanes whose index it is advance. On the host a helper lane is left out
/// of the wave operation and has no defined result: alone in the loop it never matches and
/// never sees the identity. So in a pixel program a helper lane's result is its own operand
/// (a reduction over itself), with which it advances and leaves; in other stages the
/// reduction is left as it was.
/// (A console wave64 program, as `4af5fbd951bb410a` is.)
fn waterfall_min() -> Vec<u32> {
    let mut words = vec![
        0xBEAC_047E,          // s_mov_b64 s[44:45], exec  (the live lanes)
        0xBEFE_0A7E,          // s_wqm_b64 exec, exec      (helpers join)
        vop1(0x001, 6, 128),  // v_mov_b32 v6, 0           (this lane's next item)
        vop1(0x001, 10, 129), // v_mov_b32 v10, 1
    ];
    let head = words.len();
    words.extend([
        0x7C00_0000 | 0xC4 << 17 | 6 << 9 | 257, // v_cmp_gt_u32 vcc, v1, v6: items left
        vop2(0x01, 7, 6, 0xC1),                  // v_cndmask_b32 v7, -1, v6, vcc
        0xBE80_25C1,                             // s_or_saveexec_b64 s[0:1], -1
        0x8782_002C,                             // s_and_b64 s[2:3], s[44:45], s[0:1]
    ]);
    words.extend(vop3(0x101, 5, 0xC1, 256 + 7, 2)); // v_cndmask_b32 v5, -1, v7, s[2:3]
    // v_min_u32 v5, v5, v5 dpp8:[1,0,3,2,5,4,7,6] / [2,2,0,0,6,6,4,4] / [4,4,4,4,0,0,0,0]
    for sel in [
        [1, 0, 3, 2, 5, 4, 7, 6],
        [2, 2, 0, 0, 6, 6, 4, 4],
        [4, 4, 4, 4, 0, 0, 0, 0],
    ] {
        let sel = sel
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, &l)| a | l << (3 * i));
        words.extend([vop2(0x13, 5, 5, 0xE9), sel << 8 | 5]);
    }
    // v_min_u32 v5, v5, v5 row_mirror bound_ctrl:1
    words.extend([
        vop2(0x13, 5, 5, 0xFA),
        0xF << 28 | 0xF << 24 | 1 << 19 | 0x140 << 8 | 5,
    ]);
    words.extend(vop3(0x378, 8, 256 + 5, 128, 128)); // v_permlanex16_b32 v8, v5, 0, 0
    words.push(vop2(0x13, 5, 5, 256 + 8)); // v_min_u32 v5, v8, v5
    words.extend(vop3(0x360, 2, 256 + 5, 128 + 32, 0)); // v_readlane_b32 s2, v5, 32
    words.push(vop2(0x13, 5, 5, 2)); // v_min_u32 v5, s2, v5
    words.extend(vop3(0x360, 2, 256 + 5, 128, 0)); // v_readlane_b32 s2, v5, 0
    words.extend([
        0xBEFE_0400,                              // s_mov_b64 exec, s[0:1]
        0xBF00_0000 | 0x06 << 16 | 0xC1 << 8 | 2, // s_cmp_eq_u32 s2, -1
    ]);
    let exit_branch = words.len();
    words.extend([
        0xBF85_0000,                           // s_cbranch_scc1 out (patched below)
        0x7C00_0000 | 0xC2 << 17 | 7 << 9 | 2, // v_cmp_eq_u32 vcc, s2, v7: this lane's item
        vop2(0x01, 9, 10, 128),                // v_cndmask_b32 v9, 0, v10, vcc
        vop2(0x25, 6, 9, 256 + 6),             // v_add_nc_u32 v6, v6, v9
    ]);
    let back = head as i32 - (words.len() as i32 + 1);
    words.push(0xBF82_0000 | (back as u16) as u32); // s_branch head
    words[exit_branch] |= (words.len() - exit_branch - 1) as u32;
    words.push(vop1(0x001, 0, 256 + 6)); // v_mov_b32 v0, v6 (stored)
    words
}

fn waterfall_dxil(stage: HwStage) -> Vec<String> {
    let mut native = image_program(&waterfall_min());
    native.vgprs = 16;
    native.wave64 = true;
    native.stage = stage;
    if stage == HwStage::Ps {
        native.io = StageIo::Ps {
            inputs: vec![],
            input_addr: 0,
            db_shader_control: 0,
            cb_shader_mask: 0,
            patches: vec![],
        };
    }
    let p = ir::build(&native.code, true, native.vgprs).unwrap();
    for name in [
        "s_or_saveexec_b64",
        "v_permlanex16_b32",
        "v_readlane_b32",
        "s_branch",
    ] {
        assert!(
            p.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .any(|i| i.name() == name),
            "{name}"
        );
    }
    let mut dxil = emit_program(&native, &p);
    if let Some(path) = Validator::default_path() {
        Validator::load(Some(&path))
            .unwrap()
            .validate(&mut dxil)
            .expect("waterfall DXIL");
    }
    dxil_names(&dxil)
}

#[test]
fn a_pixel_helper_lane_leaves_a_wave_minimum_waterfall() {
    let names = waterfall_dxil(HwStage::Ps);
    assert!(
        names.iter().any(|n| n == "dx.op.waveActiveOp.i32"),
        "{names:?}"
    );
    assert!(
        names.iter().any(|n| n == "dx.op.isHelperLane.i1"),
        "a helper lane's minimum is its own operand: {names:?}"
    );
    // a compute program has no helper lanes: its reduction stays as it was
    let names = waterfall_dxil(HwStage::Cs);
    assert!(
        names.iter().any(|n| n == "dx.op.waveActiveOp.i32"),
        "{names:?}"
    );
    assert!(
        !names.iter().any(|n| n == "dx.op.isHelperLane.i1"),
        "{names:?}"
    );
}
