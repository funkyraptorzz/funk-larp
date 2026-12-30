//! Pipelined RT scene walk entry point.

use std::cell::RefCell;

use enginehook_rt_gather::commit::Walk;
use enginehook_rt_gather::head::head;
use enginehook_rt_gather::mem::Process;
use enginehook_rt_gather::walk::{Looks, end, look, look_block, records};

use super::hand::Hand;
use super::{Asked, BLOCK, PLACES, Places, helpers};

thread_local! {
    static LOOKS: RefCell<Looks> = RefCell::new(Looks::default());
}

pub(super) extern "system" fn walk(scene: usize, _: usize, _: usize, _: usize) -> usize {
    if let Some(places) = PLACES.get() {
        run(places, scene, helpers::taken());
    }
    0
}

fn run(places: &'static Places, scene: usize, use_help: bool) {
    // SAFETY: running in place of the title's walk on the walk thread.
    let (m, mut hand) = unsafe { (Process::new(), Hand::new(places)) };
    let s = scene as u64;
    LOOKS.with_borrow_mut(|looks| {
        let (world, asked) = (places.world(&m), Asked(places));
        let seen = head(&m, &asked, &world, s);
        let again = |hand: &Hand, record: u64, fresh: &mut Looks| look(hand, &asked, &world, &seen, s, record, fresh);
        let size = records(&m, s);
        let last = if !use_help { size } else { end(&m, s, size) };
        let mut helper = helpers::open(places, s, world, seen, last, use_help);
        let mut walk = Walk::begin(&mut hand, &world, s);
        let mut from = 0;
        loop {
            let (k, to) = ((from / BLOCK) as usize, last.min(from + BLOCK));
            let (rows, on): (&Looks, bool) = match &mut helper {
                Some(helper) => {
                    let rows = helper.fetch(k, looks, |k, rows| {
                        rows.clear();
                        let from = k as u32 * BLOCK;
                        look_block(&m, &asked, &world, &seen, s, from, last.min(from + BLOCK), rows);
                    });
                    (rows, true)
                }
                None => {
                    looks.clear();
                    let on = look_block(&m, &asked, &world, &seen, s, from, to, looks);
                    (&*looks, on)
                }
            };
            walk.block(&mut hand, &asked, &world, s, rows, again);
            if !on || to >= last {
                break;
            }
            from = to;
        }
        if let Some(helper) = helper {
            helper.close();
        }
        Walk::end(&mut hand, &world, s);
    });
}
