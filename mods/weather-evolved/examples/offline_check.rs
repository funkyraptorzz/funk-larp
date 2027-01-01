//! Offline check against a game executable on disk: lays its sections out as the loader would and
//! runs the mod's own binding and site checks on it (no game is started).
//!
//! `cargo run --release --example offline_check -- "G:\path\game_scarlett_master.exe"`

use std::collections::HashMap;

use WeatherEvolved::brain::{self, Kind};
use WeatherEvolved::clouds;
use WeatherEvolved::game::{self, Image};

fn u16_at(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn u32_at(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(d[o..o + 4].try_into().unwrap())
}

fn main() {
    let path = std::env::args().nth(1).expect("path to game_scarlett_master.exe");
    let file = std::fs::read(&path).expect("read the exe");
    let e = u32_at(&file, 0x3C) as usize;
    let size = u32_at(&file, e + 24 + 56) as usize;
    let headers = u32_at(&file, e + 24 + 60) as usize;
    let nsec = u16_at(&file, e + 6) as usize;
    let opt = u16_at(&file, e + 20) as usize;
    // 64 KB aligned like a mapped module, so pointer checks behave.
    let mut mem = vec![0u8; size + 0x10000];
    let off = (0x10000 - (mem.as_ptr() as usize & 0xFFFF)) & 0xFFFF;
    let base = mem.as_ptr() as usize + off;
    mem[off..off + headers].copy_from_slice(&file[..headers]);
    let mut text = (0, 0);
    for i in 0..nsec {
        let s = e + 24 + opt + i * 40;
        let va = u32_at(&file, s + 12) as usize;
        let vsize = u32_at(&file, s + 8) as usize;
        let raw = u32_at(&file, s + 20) as usize;
        let rsize = u32_at(&file, s + 16) as usize;
        let n = rsize.min(vsize.max(rsize)).min(file.len() - raw);
        mem[off + va..off + va + n].copy_from_slice(&file[raw..raw + n]);
        if &file[s..s + 6] == b".text\0" {
            text = (va as u32, (va + vsize) as u32);
        }
    }
    let build = u32_at(&file, e + 8);
    let img = Image { base, size: size as u32, name: "offline".into(), build, text };
    println!("build {build} ({})", if build == game::KNOWN_BUILD { "1.0.2.1" } else { "other" });

    let map: HashMap<u64, usize> = game::scan_natives(&img);
    println!("script commands bound: {}", map.len());
    let mut all = true;
    for (id, name) in game::id::ALL {
        match map.get(&id) {
            Some(h) => println!("  {name:32} rva {:#010x}", h - base),
            None => {
                all = false;
                println!("  {name:32} MISSING")
            }
        }
    }

    println!("sites:");
    for s in [
        &game::WEATHER_INDEX,
        &game::WEATHER_TYPES_READ,
        &game::WEATHER_RESET_FORCED,
        &game::WEATHER_SET_NOW_PERSIST,
        &game::WEATHER_CLEAR_PERSIST,
        &game::SCRIPT_THREADS_READ,
        &game::SEASON_TABLE_READ,
        &game::RAIN_WRITE,
        &game::WEATHER_START_TIMED,
        &clouds::EDGE_READ,
        &clouds::LAYERS_READ,
        &clouds::SCHEDULE_READ,
        &clouds::SCHEDULE_CHANGE,
        &clouds::SCHEDULE_NOW,
    ] {
        let ok = game::verify(&img, s);
        all &= ok;
        println!("  {:32} {}", s.name, if ok { "matches" } else { "DOES NOT MATCH" });
    }
    let eng = game::Engine::find(&img);
    let rel = |a: Option<usize>| a.map(|a| format!("{:#010x}", a - base)).unwrap_or("-".into());
    let (wc, wt) = eng.types.map_or((None, None), |(a, b)| (Some(a), Some(b)));
    let (tc, tt) = eng.threads.map_or((None, None), |(a, b)| (Some(a), Some(b)));
    println!("globals (VIper's values in brackets):");
    println!("  weather count   {} [0x0ab45e80]", rel(wc));
    println!("  weather types   {} [0x0ab45eb8]", rel(wt));
    println!("  weather persist {} [0x0ab461cc]", rel(eng.persist));
    println!("  thread count    {} [0x09df7860]", rel(tc));
    println!("  thread table    {} [0x09df7858]", rel(tt));
    let (sc, st) = eng.seasons.map_or((None, None), |(a, b)| (Some(a), Some(b)));
    println!("  season count    {} [0x0ab46540 from the code]", rel(sc));
    println!("  season table    {} [0x0ab46538 from the code]", rel(st));
    println!("  rain at camera  {} [0x0ab46204, LarpCity #5574]", rel(eng.rain));
    let expect = [(wc, 0x0AB4_5E80), (wt, 0x0AB4_5EB8), (eng.persist, 0x0AB4_61CC), (tc, 0x09DF_7860), (tt, 0x09DF_7858), (sc, 0x0AB4_6540), (st, 0x0AB4_6538), (eng.rain, 0x0AB4_6204)];
    for (got, want) in expect {
        all &= got.map(|a| a - base) == Some(want);
    }

    // The weather names: in the image's strings?
    println!("weather and season names in the image:");
    for k in Kind::ALL {
        let name = k.name().to_ascii_lowercase().replace(' ', "_");
        let found = file.windows(name.len() + 1).any(|w| &w[..name.len()] == name.as_bytes() && w[name.len()] == 0);
        println!("  {:14} {:#010x} {}", k.name(), k.hash(), if found { "name found" } else { "name not found as a string (data files may carry it)" });
    }
    let _ = brain::SEASONS;
    println!("{}", if all { "ALL CHECKS PASSED" } else { "SOME CHECKS FAILED" });
}
