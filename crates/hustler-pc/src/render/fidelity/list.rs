//! The programs that are Fidelity's here, and what each does another way (`docs/FIDELITY.md`, "Programs").
//!
//! Not in the list: what Fidelity changed and Hustler has as well, or has better. The water's programs and the clouds' are the pack's: nobody who saw
//! both wants ours.
use super::super::desc::Stage::{self, Compute, Pixel, Vertex};
use super::{evennoise, night, words};
use super::written::Written;

/// Those Fidelity's translator makes another way, by its rules for single programs (`larp-shader`, `emit/by_hash`).
const TRANSLATED: &[(u64, Stage)] = &[
    // Lamps far away and in mist: the shape of their light is a cube of an array, and was read as a layer of it.
    (0x55e5_2a40_b5d7_9b20, Pixel),
    (0xa885_ba5d_98ce_46bf, Pixel),
    (0x5d43_8990_2b7a_1230, Pixel),
    (0x84d6_9062_8d0f_4d29, Pixel),
    (0x3418_d12b_aef0_2f3c, Pixel),
    (0x9ef4_880c_6edb_2123, Pixel),
    // GI Ultra, a probe on every 8 x 8 pixels: the places and depths of the probes come from their own block (CS_ScreenProbes_ActivateProbes, and
    // the one that hands out their rays).
    (0xb538_852f_58c9_9307, Compute),
    (0x39f0_e9ae_b156_a61c, Compute),
    // The sun's shadow: every tile with rays is of the fullest class, so that it comes to the programs below, which trace each pixel (CS_CalcRT-
    // ClassificationListCounts, and the one that sorts the tiles into the classes' lists).
    (0x6735_3810_417f_6c19, Compute),
    (0x4e9b_58cc_637d_9272, Compute),
    // The shadows of lamps where rays along the screen are enough: the light itself in the byte, as the others of its group below have it.
    (0xeb9a_057a_81d1_8c42, Compute),
    // Which lamps a tile of 16 x 16 pixels traces, and with how many rays: also those past the sixteenth, which the game left out, and which were dark there
    // (CS_RTConstantCostShadowsTileClassificationNormalCones; r3d's, pull request 10 to Fidelity). What it hands on is as the game's own has it.
    (0x2620_6188_6907_2a85, Compute),
    // The masks of the lamps' shadows: how much of each lamp gets to a tile of 8 x 8 pixels, and which of them need their pixels looked at
    // (CS_GenerateShadowMasks and ..._HairOnly). In the pack's form the halves of a tile do not tell each other the tile's lamps: where the picture ends
    // one to four rows into a tile, one half stops and the other goes on with old ones. (CS_GenerateShadowMasks_Raytraced, 12b0005a30bc18a9, has them do
    // it, and stays the pack's.) What they hand on is as the pack's have it, so each may be Fidelity's alone.
    (0xbc76_c37f_9fa3_672b, Compute),
    (0x0a5e_cfee_6b79_e13b, Compute),
    // Which pixels are to have reflections: both halves of a tile agree.
    (0xf0c9_1b4d_2578_f5bf, Compute),
    // The light the reflections and the probes find where their rays end (CS_IrradianceCache_Shade and ..._ShadeSecondary). The pack's hand their halves'
    // values over in two banks in turn, with every second wait left out: with that on, Vodka's players on NVIDIA saw a grid of dots and trails in reflections.
    (0xa53a_7977_fe76_2268, Compute),
    (0xbe14_e72d_8636_2031, Compute),
    // NPC cloth simulation / deformation compute pair: the pack's translation explodes nearby LOD0 simulated clothing into T-pose / spiky geometry.
    // Translating both via Fidelity's larp-shader fixes NPC clothing cleanly.
    (0x5124_16d9_75ac_e48b, Compute),
    (0x570f_1473_f464_1b30, Compute),
];

/// Programs that hand something on to each other another way than the pack's do: all of a group are Fidelity's, or none.
const TOGETHER: &[&[(u64, Stage)]] = &[
    // The sun's tiles: one counts them by class, the other writes the lists of the classes one behind the other by those counts.
    &[(0x6735_3810_417f_6c19, Compute), (0x4e9b_58cc_637d_9272, Compute)],
    // The shadows of lamps: a byte of their atlas holds how much light comes through, where the pack's hold the square root of that (and what lights the
    // picture reads the byte as it is). Six write it from rays, two smooth it.
    &[
        (0x96cc_b14e_f981_fd85, Compute),
        (0x0e64_f14f_ae06_0d04, Compute),
        (0x002e_93a6_cc2a_a355, Compute),
        (0x07c9_3bfb_77fe_cebb, Compute),
        (0xdbdb_f362_9872_7135, Compute),
        (0xeb9a_057a_81d1_8c42, Compute),
        (0xb1eb_5db3_61c1_0621, Compute),
        (0xc078_2359_1d4c_66c0, Compute),
    ],
];

/// Those that do another thing than the pack's only while Ray Reconstruction takes the frames ([`super::words`]): what they hand on is then the rays'
/// own, not cleaned of noise before it is cleaned. Until somebody hands it frames the pack's serve ([`super::words::expect`]).
const FOR_RAY_RECONSTRUCTION: &[(u64, Stage)] = &[
    (0x03e3_e267_83a5_799b, Compute), // CS_RayBudgeting_Cull_RayBinning
    (0x7168_dd78_1ca7_efb9, Compute), // CS_RayPrePass_Opaque_SSR
    (0xfd83_93c7_f4e0_e3da, Compute), // the opaque ray pre-pass
    (0x6338_1c32_50b2_87fa, Compute), // SpatialFilter_Std
    (0xff6f_df23_ce0b_9048, Compute), // SpatialFilter
    (0x7188_3e40_620a_567a, Compute), // CS_TemporalResolve2_Opaque_FrameStatistics
    (0x4031_c6c0_5fa7_ec48, Compute), // CS_TemporalResolveOpaque_FrameStatistics
    (0xdce0_85c0_7b94_14b6, Compute), // BilateralBlur
    (0x1069_ceb5_74bc_92ca, Compute), // CS_TemporalResolveAlpha (glass)
    // The water's reflections: their resolve, and the two that place their rays. (None of them draws the water itself.)
    (0x441c_0b39_40dd_fa2d, Compute),
    (0x0494_59e0_c78e_0d50, Compute),
    (0x1127_6d0c_8bbe_180a, Compute),
];

/// The lit windows of buildings, only with the option for them ([`super::night`]): without it the pack's serve. The rules stand in the translator
/// (`larp-shader`, `emit/window_rooms.rs`), which goes by the same hashes.
const FOR_NIGHT_LIGHTS: &[(u64, Stage)] = &[
    // Near buildings (PS_DeferredTextured...).
    (0x2dee_c721_a63f_e8a5, Pixel),
    (0x7bde_fdfd_e461_f6e3, Pixel),
    (0xee41_ebc3_eb3f_bbdc, Pixel),
    // Far ones, whose colour is worked out for each corner (the pixel programs behind these stay the pack's), and which of those are drawn
    // (CS_DistanceWindowEmissivesCulling).
    (0x8174_9e9d_e9a4_8b7b, Vertex),
    (0x5661_fc67_ffee_fd94, Vertex),
    (night::CULL, Compute),
];

macro_rules! written {
    ($($hash:literal $(stage $stage:ident $ext:literal)? $(views $views:literal)? $(interface $interface:literal)?;)*) => {
        &[$(written!(@item $hash; $($stage $ext)?; $($views)?; $($interface)?;)),*]
    };
    (@item $hash:literal; ; $($views:literal)?; $($interface:literal)?;) => {
        written!(@build $hash, Compute, "compute", $($views)?, $($interface)?)
    };
    (@item $hash:literal; $stage:ident $ext:literal; $($views:literal)?; $($interface:literal)?;) => {
        written!(@build $hash, Stage::$stage, $ext, $($views)?, $($interface)?)
    };
    (@build $hash:literal, $stage:expr, $ext:literal, $($views:literal)?, $($interface:literal)?) => {
        (
            parsed($hash),
            $stage,
            Written {
                code: include_bytes!(concat!("../../../shaders/fidelity/", $hash, ".", $ext, ".dxil")),
                views: concat!("", $(include_str!(concat!("../../../shaders/fidelity/", $hash, ".", $ext, ".", $views)))?),
                interface: concat!("", $(include_str!(concat!("../../../shaders/fidelity/", $hash, ".", $ext, ".", $interface)))?),
            },
        )
    };
}

const fn parsed(hash: &str) -> u64 {
    match u64::from_str_radix(hash, 16) {
        Ok(h) => h,
        Err(_) => panic!("a hash of sixteen digits"),
    }
}

/// Those written by hand (`shaders/fidelity/`, stage-aware for Compute/Vertex/Pixel/Mesh).
const WRITTEN: &[(u64, Stage, Written)] = written! {
    // The sun's shadow: four rays a pixel, leaves by their cut-out, and raw for Ray Reconstruction.
    "1250dc0656b3c091" views "views";
    "43ce3255529b200a" views "views";
    "534b3645dd344ab2" views "views";
    "813783478ebb80e6" views "views";
    "881646f629ed5b13" views "views";
    "a41f0b553a07e79d" views "views";
    "b1e1f8b58b12a8bb" views "views";
    "e9c39e7efe3c508d" views "views";
    "fb515ca95d694c18" views "views";
    "ffd9788ba9fec033" views "views";
    // The same where the game traces fewer rays than one for each pixel: four for each it traces, and leaves by their cut-out.
    "221925bf9ed4e06e" views "views";
    "22f3f0f74693bff9" views "views";
    "693d1d787d4a22eb" views "views";
    "7ec122fc9eedf367" views "views";
    "9701445db7a7e2f9" views "views";
    "9ad3577822ed8af2" views "views";
    "a96bb7e19625fc8d" views "views";
    "c2d3fdeffa839418" views "views";
    "d50c03da6d935d87" views "views";
    "f656e96a62bb116b" views "views";
    // The shadows of lamps: rays for an eighth, a quarter, a half and all of the pixels, and for as many as the tile wants.
    "96ccb14ef981fd85" views "views" interface "interface";
    "0e64f14fae060d04" views "views" interface "interface";
    "002e93a6cc2aa355" views "views" interface "interface";
    "07c93bfb77fecebb" views "views" interface "interface";
    "dbdbf36298727135" views "views" interface "interface";
    // What smooths them: the mean of nine texels and not their sum, and every column of a tile.
    "b1eb5db361c10621";
    "c07823591d4c66c0";
    // Lamps' shadows for each pixel of the screen: both halves of a tile agree on how far it reaches.
    "4e816e1ef600ddcf" views "views";
    // The same for one pixel of two, and the shadows of far lamps: a ray that begins nowhere or goes nowhere is no ray.
    "559d9f0184e15fe3" views "views";
    "b0f711280e298008" views "views";
    // The same of the sun's shadow far away, where it is not the one above.
    "17829ac71aab4e8d" views "views";
    "a1b20bc47e3c9597" views "views";
    "afeea48bbb9913ad" views "views";
    "e8c962358d862e3f" views "views";
    // What the screen's probes and the reflections hit: right at any size of the picture, and counted in one step.
    "08e50a381bf0a55d" views "views";
    "0fa0a1fcb90a8d21" views "views";
    "306e8053bb5c7b83" views "views";
    "381ef16494cc782d" views "views";
    "3adb6fc86da11a5b" views "views";
    "41d9434155880e8a" views "views";
    "6d7fe7745ab9c6d8" views "views";
    "8e5d070d8d4793ea" views "views";
    "9ac4b1d124bf5473" views "views";
    "f22a76fcb967ee59" views "views";
    // What decals leave on the ground (CS_ProjDecalResolve_Scalarized, ..._Vectorized): what a pixel outside one's box takes over from its neighbours is
    // its own place, and not nought or whatever stood there, which gave black squares where the picture's width is no multiple of 128.
    "c4183d3cbee28e8e";
    "e4a9f58e3acfcf7b";
    // Light from the probes over time: no trails behind what moves.
    "34fb51b8a0312e82";
};

pub(super) fn has(hash: u64, stage: Stage) -> bool {
    TRANSLATED.contains(&(hash, stage))
        || (words::expected() && FOR_RAY_RECONSTRUCTION.contains(&(hash, stage)))
        || at_night(hash, stage)
        || evennoise::has(hash, stage)
        || WRITTEN.iter().any(|w| w.0 == hash && w.1 == stage)
}

/// Whether a program is to be made with the rules for the windows at night.
pub(super) fn at_night(hash: u64, stage: Stage) -> bool {
    FOR_NIGHT_LIGHTS.contains(&(hash, stage)) && night::on()
}

pub(super) fn written(hash: u64, stage: Stage) -> Option<&'static Written> {
    WRITTEN.iter().find(|w| w.0 == hash && w.1 == stage).map(|w| &w.2)
}

/// The group a program is in, and its number.
pub(super) fn together(hash: u64, stage: Stage) -> Option<(usize, &'static [(u64, Stage)])> {
    TOGETHER.iter().copied().enumerate().find(|(_, group)| group.contains(&(hash, stage)))
}

/// All that a program here comes of besides the translator.
pub(super) fn feed(to: &mut dyn FnMut(&[u8])) {
    TRANSLATED.iter().chain(FOR_RAY_RECONSTRUCTION).chain(FOR_NIGHT_LIGHTS).for_each(|(hash, _)| to(&hash.to_le_bytes()));
    evennoise::PROGRAMS.iter().for_each(|(hash, _)| to(&hash.to_le_bytes()));
    TOGETHER.iter().for_each(|group| to(&group.iter().flat_map(|(hash, _)| hash.to_le_bytes()).collect::<Vec<_>>()));
    for (hash, _, w) in WRITTEN {
        [&hash.to_le_bytes()[..], w.code, w.views.as_bytes(), w.interface.as_bytes()].into_iter().for_each(&mut *to);
    }
}

#[cfg(test)]
pub(super) fn all_written() -> impl Iterator<Item = (u64, &'static Written)> {
    WRITTEN.iter().map(|w| (w.0, &w.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_program_stands_in_the_list_once() {
        let mut all: Vec<(u64, Stage)> = TRANSLATED
            .iter()
            .chain(FOR_RAY_RECONSTRUCTION)
            .chain(FOR_NIGHT_LIGHTS)
            .copied()
            .chain(evennoise::PROGRAMS.iter().map(|&(h, _)| (h, Compute)))
            .chain(WRITTEN.iter().map(|w| (w.0, w.1)))
            .collect();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
        let without: Vec<_> = all.iter().filter(|&&(hash, stage)| !has(hash, stage)).collect();
        // (Nobody has the option for the windows on here; another test may expect Ray Reconstruction.)
        assert!(without.len() == FOR_NIGHT_LIGHTS.len() || without.len() == FOR_NIGHT_LIGHTS.len() + FOR_RAY_RECONSTRUCTION.len());
        assert!(FOR_NIGHT_LIGHTS.iter().all(|&(hash, stage)| !has(hash, stage) && !at_night(hash, stage)));
        assert!(!has(0, Compute) && !has(all[0].0, Stage::Quad));
    }

    #[test]
    fn a_program_is_in_one_group_at_the_most_and_none_of_a_group_is_missing() {
        let mut all: Vec<(u64, Stage)> = TOGETHER.concat();
        assert!(all.iter().all(|&(hash, stage)| has(hash, stage)));
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
        assert_eq!(together(0x4e9b_58cc_637d_9272, Compute).map(|(n, group)| (n, group.len())), Some((0, 2)));
        assert_eq!(together(0xc078_2359_1d4c_66c0, Compute).map(|(n, group)| (n, group.len())), Some((1, 8)));
        assert_eq!(together(0x34fb_51b8_a031_2e82, Compute), None);
    }
}
