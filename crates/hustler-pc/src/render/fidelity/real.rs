//! The engine's own programs through all of this. They are not ours to hand on: the test wants a folder of them (`HUSTLER_TEST_CONTAINERS`, files
//! `<hash>.compute.cdxil`), and runs only when it is asked for. What it makes of them it puts into the folder `HUSTLER_TEST_MADE`, if there is one.
use super::super::rootsig;
use super::*;

/// Tells the translator what a card like Fidelity's owner's says of itself.
fn a_card() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        emit::set_host_own_words(true);
        emit::set_view_heap_limit(super::super::views::SLOTS - 1);
        emit::set_view_title_limit(super::super::views::NULL);
        emit::set_host_max_wave(32);
        emit::set_host_nvidia(true);
        emit::set_host_native_fp16(true);
        emit::set_host_half_nearest(true);
        emit::set_host_half_toward_zero(true);
    });
}

#[test]
#[ignore = "wants the engine's own programs"]
fn the_engines_programs_are_made_bound_and_kept() {
    a_card();
    words::expect();
    let from = PathBuf::from(std::env::var_os("HUSTLER_TEST_CONTAINERS").expect("a folder of the engine's programs"));
    let to = std::env::temp_dir().join(format!("hustler-fidelity-real-{}", std::process::id()));
    let all = Fidelity::new(Some(to.clone()), Box::new(list::has));
    let card = super::super::testgpu::Gpu::get();
    let (mut listed, mut taken) = (0, 0);
    let mut files: Vec<_> = std::fs::read_dir(&from).unwrap().flatten().map(|f| f.path()).collect();
    files.sort();
    for file in files {
        let code = std::fs::read(&file).unwrap();
        let hash = created::hash(&code);
        let has = list::has(hash, Stage::Compute);
        let made = match made_of(hash, Stage::Compute, &code) {
            Ok((made, _)) => made,
            Err(why) => {
                println!("{hash:016x}: {why}");
                assert!(!has);
                continue;
            }
        };
        let b = &*made.bindings;
        let signature = rootsig::build(&[(Stage::Compute, b)], false).unwrap();
        rootsig::tests::assert_agrees(&signature, &[(Stage::Compute, b)]);
        let ours: Vec<_> = b.words.iter().filter(|w| matches!(w.1, super::super::plan::Source::Said(_))).collect();
        println!("{hash:016x}{}: {} bytes, {} words, {} of 64 in the signature, ours {ours:?}", if has { " (in the list)" } else { "" }, made.code.len(), b.word_count(), signature.plan.dwords);
        assert_eq!(ours.len(), words::of(hash).len());
        if let Some(to) = std::env::var_os("HUSTLER_TEST_MADE") {
            std::fs::write(PathBuf::from(to).join(format!("{hash:016x}.compute.dxil")), &made.code[..]).unwrap();
        }
        if let Some(card) = &card {
            match host::makes(&card.device, &made) {
                Ok(_) => taken += 1,
                Err(why) => println!("{hash:016x}: {why}"),
            }
        }
        if has {
            listed += 1;
            all.meet(hash, Stage::Compute, &code);
            all.work_on_one();
            let first = all.program(hash, Stage::Compute).expect("it is made");
            assert!(*first.code == *made.code && *first.bindings == *b);
        }
    }
    assert!(listed > 0);
    println!("the card made pipelines of {taken}");
    let again = Fidelity::new(Some(to.clone()), Box::new(list::has));
    let began = Instant::now();
    again.met_before();
    assert_eq!(lock(&again.books).queue.len(), listed);
    (0..listed).for_each(|_| again.work_on_one());
    println!("{listed} of them again: {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
    assert!(again.line().starts_with(&format!("{listed} programs are Fidelity's, 0 more")), "{}", again.line());
    let _ = std::fs::remove_dir_all(&to);
}
