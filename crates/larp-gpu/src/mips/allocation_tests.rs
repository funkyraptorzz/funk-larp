use super::*;

const BASE: Name = Name {
    path: 3,
    index: 2,
    first: 2,
};

fn texture_2d() -> Record {
    // One RGBA8 slice, seven levels, SW_64KB_S.
    let key = [3, 0, 0, 0, 64, 0, 64, 0x70001, 28, 1, 0, 0x109, 0, 0];
    let shape = crate::texevents::handle_shape(&key, BASE.first).unwrap();
    Record {
        range: Range {
            kind: Kind::InPlace,
            texinfo: 0,
            class: 0,
            desc: key,
            first: BASE.first,
            size: shape.layout().size,
            cpu_read: false,
            shifted: false,
            content: Some(Content {
                path: BASE.path,
                index: BASE.index,
            }),
        },
        key,
        shown: None,
        shown_name: None,
        shown_whole: false,
        shown_hashes: None,
        target: BASE.first,
        changes: VecDeque::new(),
        next_change: 0,
        cpu_slices: BTreeMap::new(),
        cpu_image: None,
        loaded: None,
    }
}

fn texture_array() -> Record {
    let mut r = texture_2d();
    r.key[7] = 0x70002;
    r.range.desc = r.key;
    let shape = crate::texevents::handle_shape(&r.key, BASE.first).unwrap();
    assert_eq!(shape.layout().slices, 2);
    r.range.size = shape.layout().size;
    r
}

#[test]
fn full_read_repairs_incomplete_texture_only_after_every_slice_lands() {
    for mut r in [texture_2d(), texture_array()] {
        let shape = crate::texevents::handle_shape(&r.key, 1).unwrap();
        let layout = shape.layout();
        let bytes = layout.size as usize;
        let delta = (1, BASE.first);
        r.shown = Some((
            BASE.first,
            crate::texevents::handle_shape(&r.key, BASE.first).unwrap(),
            Hosted::for_compaction_test(0),
        ));
        let mut c = Change {
            id: 1,
            first: 1,
            new: delta,
            shape: Some(shape.clone()),
            hosted: None,
            open: 1,
            issued: false,
            done: BTreeSet::new(),
            name: None,
            found: false,
            found_hashes: None,
            hashes: Hashes::new(),
        };
        r.shown_whole = true;
        assert_eq!(read_levels(&r, &c, &shape, 0, bytes), delta);
        r.shown_whole = false;
        assert_eq!(read_levels(&r, &c, &shape, 0, bytes - 1), delta);
        assert_eq!(read_levels(&r, &c, &shape, 1, bytes), delta);
        let new = read_levels(&r, &c, &shape, 0, bytes);
        assert_eq!(new, (1, layout.desc.mips));
        let slices = layout.slices;
        let mut pieces: Vec<_> = (new.0..new.1)
            .flat_map(|level| (0..slices).map(move |slice| (level, slice)))
            .collect();
        let last = pieces.pop().unwrap();
        record_pieces(&mut c, new, slices, pieces);
        assert_eq!(c.new, delta);
        record_pieces(&mut c, new, slices, vec![last]);
        assert_eq!(c.new, new);
    }
}
