// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Storage that fails and MIDI that makes no sense.
use super::*;
use crate::app::Persist;
use crate::midi::{Msg, Parser, Port};
use alloc::rc::Rc;
use core::cell::RefCell;
use ohfw_store::slots::{Store, SECTORS};
use ohfw_store::RamDev;

/// The slot store of the unit over a device in memory. The test keeps a handle to it.
type Shared = Rc<RefCell<Store<RamDev>>>;
#[derive(Debug)]
struct Slots(Shared);

impl Persist for Slots {
    // TRLC-LINKS: REQ-FW-080
    fn load(&mut self, slot: u16) -> Option<Vec<u8>> {
        self.0.borrow_mut().read(slot).ok().flatten()
    }
    // TRLC-LINKS: REQ-FW-080
    fn save(&mut self, slot: u16, data: &[u8]) -> bool {
        self.0.borrow_mut().write(slot, data).is_ok()
    }
}

// TRLC-LINKS: REQ-FW-080
fn on(store: &Shared) -> App {
    App::new(Box::new(Slots(store.clone())), 0)
}

#[test]
// TRLC-LINKS: REQ-FW-080, REQ-FW-094
fn a_power_cut_during_a_save_leaves_a_whole_preset() {
    let store = Store::format(RamDev::new(SECTORS, 0)).unwrap();
    let store: Shared = Rc::new(RefCell::new(store));
    let mut a = on(&store);
    a.preset.name = "Edited".into();
    let next = store.borrow().dev.writes + 1;
    store.borrow_mut().dev.tear_at = Some(next);
    a.save_preset(0);
    assert_eq!(a.message.as_ref().unwrap().0, "Save failed");
    let dev = store.borrow().dev.clone();
    let after = Store::open(dev).unwrap();
    let mut b = on(&Rc::new(RefCell::new(after)));
    let whole = [Preset::empty("First Preset"), a.preset];
    assert!(whole.contains(&b.preset_at(0).unwrap()));
}

/// Storage that takes nothing.
#[derive(Debug)]
struct Broken;
impl Persist for Broken {
    // TRLC-LINKS: REQ-FW-094
    fn load(&mut self, _: u16) -> Option<Vec<u8>> {
        None
    }
    // TRLC-LINKS: REQ-FW-094
    fn save(&mut self, _: u16, _: &[u8]) -> bool {
        false
    }
}

#[test]
// TRLC-LINKS: REQ-FW-094, REQ-FW-090
// ENGMODEL-LINKS: TR-PRESET-SAVE-FAILED
fn a_save_that_fails_keeps_the_preset_edited() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.app.persist = Box::new(Broken);
    let edited = u.app.preset.clone();
    u.app.save_preset(3);
    assert_eq!(u.app.message.as_ref().unwrap().0, "Save failed");
    assert!(u.app.dirty);
    assert_eq!(u.app.preset, edited);
}

#[test]
// TRLC-LINKS: REQ-FW-095
fn random_bytes_do_not_stop_the_midi_input() {
    let mut p = Parser::new();
    let mut seed = 0x9E37_79B9u32;
    for _ in 0..200_000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let _ = p.push(seed as u8);
    }
    let note = [0xF7, 0x90, 60, 100].into_iter().filter_map(|b| p.push(b));
    let (ch, note_60, vel) = (0, 60, 100);
    let want = Msg::NoteOn {
        ch,
        note: note_60,
        vel,
    };
    assert!(note.eq([want]));
}

#[test]
// TRLC-LINKS: REQ-FW-095
fn a_message_without_end_is_cut() {
    let mut p = Parser::new();
    p.push(0xF0);
    (0..100_000).for_each(|_| {
        p.push(0x11);
    });
    assert!(p.errors > 0);
}

#[test]
// TRLC-LINKS: REQ-FW-095
fn a_flood_of_midi_leaves_the_unit_in_order() {
    let mut u = Unit::new();
    u.add(KEYS, &samples::PIANO);
    let ch = 0;
    for k in 0..20_000u32 {
        let note = (k % 128) as u8;
        let flood = [
            Msg::NoteOn { ch, note, vel: 100 },
            Msg::Control {
                ch,
                cc: 1,
                value: note,
            },
            Msg::NoteOff { ch, note, vel: 0 },
            Msg::Clock,
        ];
        flood.into_iter().for_each(|m| u.app.midi_in(Port::Din, m));
        if k % 64 == 0 {
            assert!(u.app.take_out().midi.len() <= 64 * 4);
            u.wait(10);
        }
    }
    u.wait(20);
    assert!(u.wait(20).iter().all(Vec::is_empty), "nothing is left over");
}
