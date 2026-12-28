// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! How loud the unit is, and why.
use super::*;
use crate::app::pedals::Input;
use crate::app::volume::Quiet;
use crate::engine::volume::factor;
use crate::engine::wire::{msg, op, Msg};
use alloc::vec;
use ohfw_store::kept::End;

/// The volume knob at the first input: 1000 is its quiet end.
const KNOB: Option<Input> = Some(Input {
    channel: 0,
    heel: 1_000,
    toe: 0,
});

/// A unit that has never been set; DSP 2 `is_low` at its outputs.
// TRLC-LINKS: REQ-FW-393
fn first_start(is_low: bool) -> Unit {
    let app = App::new(Box::new(RamPersist::default()), 0);
    let files = fixture::library();
    let mut u = Unit { app, files };
    hello(&mut u, is_low);
    u
}

/// A store that has just got the content of a backup.
#[derive(Debug)]
struct PutBack(RamPersist, Option<End>);

impl Persist for PutBack {
    // TRLC-LINKS: REQ-FW-394
    fn load(&mut self, slot: u16) -> Option<Vec<u8>> {
        self.0.load(slot)
    }
    // TRLC-LINKS: REQ-FW-394
    fn save(&mut self, slot: u16, data: &[u8]) -> bool {
        self.0.save(slot, data)
    }
    // TRLC-LINKS: REQ-FW-394
    fn ended(&mut self) -> Option<End> {
        self.1.take()
    }
}

/// The backup `from` is put back, to its end.
// TRLC-LINKS: REQ-FW-394
pub(super) fn put_back(app: &mut App, from: RamPersist) {
    app.persist = Box::new(PutBack(from, Some(End::Restored)));
    app.service_storage();
    while app.rereads.is_some() {
        app.service_storage();
    }
}

/// Both DSPs start.
// TRLC-LINKS: REQ-FW-050
fn hello(u: &mut Unit, is_low: bool) {
    for dsp in [0, 1] {
        u.app.engine.starting(dsp);
        let words = [0, 0, 0, 0, 0, 0, 0, 0, is_low.into()];
        u.app.report(dsp, (msg::HELLO, &words));
    }
}

/// What DSP 2 is told of the volume within `ms`: the factor in dB, and the time in which it gets there.
// TRLC-LINKS: REQ-FW-394
fn told(u: &mut Unit, ms: u64) -> Vec<(i8, f32)> {
    let sent = u.wait(ms);
    let f = |m: &Msg, i: usize| f32::from_bits(m.operands[i]);
    let db = |v: f32| (-60..=0).find(|db| factor(*db) == v).unwrap();
    let mine = sent[1].iter().filter(|m| m.op == op::VOLUME);
    mine.map(|m| (db(f(m, 1)), f(m, 2))).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-393, REQ-FW-398
fn a_unit_that_was_never_set_begins_silent_and_stays_quiet() {
    for (is_low, db) in [(true, 0), (false, -30)] {
        let mut u = first_start(is_low);
        let sent = u.pass(10_000);
        assert!(
            sent[1].iter().all(|m| m.op != op::VOLUME),
            "silent until a graph plays"
        );
        assert_eq!(told(&mut u, 100), [(db, 1_000.0)]);
        u.app.load_preset(1);
        assert_eq!(told(&mut u, 1_100), [], "no preset changes it");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-398
fn a_dsp_that_starts_again_comes_in_slowly_too() {
    let mut u = Unit::new();
    u.wait(100);
    u.app.stopped(0);
    u.start_dsps();
    assert_eq!(told(&mut u, 100), [(0, 20.0)], "DSP 2 has played on");
    u.app.stopped(1);
    u.start_dsps();
    assert_eq!(told(&mut u, 100), [(0, 1_000.0)]);
}

#[test]
// TRLC-LINKS: REQ-FW-394
fn the_player_turns_the_volume_in_the_menu() {
    let mut u = Unit::new();
    u.wait(100);
    u.app.open(Page::Menu);
    for (d, want) in [
        (-1, vec![(-1, 20.0)]),
        (-99, vec![(-60, 20.0)]),
        (-1, vec![]),
    ] {
        u.app.turn_volume((0, d));
        assert_eq!(told(&mut u, 20), want);
    }
    u.app.turn_volume((0, 99));
    assert_eq!((told(&mut u, 20), u.app.volume()), (vec![(0, 20.0)], 0));
    u.app.turn_volume((0, 1));
    assert_eq!(told(&mut u, 20), [], "never louder than 0 dB");
}

#[test]
// TRLC-LINKS: REQ-FW-394
fn the_volume_goes_ahead_of_a_preset_that_waits() {
    let mut u = Unit::new();
    u.app.load_preset(1);
    u.app.service(&mut u.files);
    u.until_loaded();
    assert!(u.app.engine.is_held(), "the one before plays");
    u.app.turn_volume((0, -40));
    let first = u.app.engine.next(1, &mut u.files).unwrap();
    assert_eq!(
        (first.op, first.operands[1]),
        (op::VOLUME, factor(-40).to_bits())
    );
}

#[test]
// TRLC-LINKS: REQ-FW-498
fn outputs_out_of_step_are_told() {
    let mut u = Unit::new();
    u.wait(100);
    let mut said = |before: u32| {
        u.app
            .report(1, (msg::NODE_FAULT, &[u32::MAX, 6, before, 0]));
        u.message()
    };
    let again = "The outputs were out of step: the sound comes in again";
    let last = "The outputs do not stay in step: switch the unit off and on";
    assert_eq!([0, 7, 8].map(&mut said), [again, again, last]);
    assert!(u.app.readings.faults.is_empty(), "no sound is to blame");
}

#[test]
// TRLC-LINKS: REQ-FW-495
fn a_volume_that_was_written_over_is_told_again() {
    let mut u = Unit::new();
    u.app.turn_volume((0, -12));
    u.wait(100);
    let words = [u32::MAX, 5, 0x7F80_0000, 0];
    u.app.report(1, (msg::NODE_FAULT, &words));
    assert_eq!(told(&mut u, 100), [(-12, 1_000.0)]);
    assert_eq!(
        u.message(),
        "A sound has damaged the volume: it comes in again"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-394
fn no_preset_and_no_controller_changes_the_volume() {
    let mut u = Unit::new();
    u.app.turn_volume((0, -12));
    u.wait(100);
    u.app.load_preset(3);
    for cc in 0..=127 {
        for ch in 0..16 {
            let m = crate::midi::Msg::Control { ch, cc, value: 127 };
            u.app.midi_in(crate::midi::Port::Usb, m);
        }
    }
    u.wait(100);
    assert_eq!((u.app.volume(), u.app.settings.volume), (-12, Some(-12)));
}

/// Which DSPs are to be started again.
// TRLC-LINKS: REQ-FW-396
fn failed(u: &Unit) -> [bool; 2] {
    [0, 1].map(|d| u.app.has_failed(d))
}

#[test]
// TRLC-LINKS: REQ-FW-396
fn full_level_begins_at_the_low_volume() {
    let mut u = first_start(true);
    u.app.engine.unlock_full_level();
    u.wait(20);
    u.pass(u.app.now + 1_000_000);
    u.app.open(Page::Settings);
    u.choose("Output level");
    assert_eq!(u.app.nav.page, Page::FullLevel);
    assert!(!u.app.settings.is_full, "a question first");
    u.app.nav.list = 1;
    u.press(Control::JoyPush);
    // the volume is told first, and the DSPs are started with full level after its ramp
    assert_eq!(told(&mut u, 90), [(-30, 20.0)]);
    assert_eq!(failed(&u), [false; 2]);
    u.wait(10);
    assert_eq!(failed(&u), [true; 2]);
    for dsp in [0, 1] {
        u.app.stopped(dsp);
        let hello = u.app.engine.next(dsp, &mut u.files).unwrap();
        assert_eq!(hello.operands[1..], [dsp as u32 + 1, 0, 0x4655_4C4C]);
    }
    hello(&mut u, false);
    assert_eq!(told(&mut u, 100), [(-30, 1_000.0)]);
    assert_eq!(failed(&u), [false; 2]);
    assert!(u.app.readings.trouble.is_empty(), "no stop is counted");
}

/// The word on the level in the message that starts DSP `dsp`.
// TRLC-LINKS: REQ-FW-496
fn level_word(u: &mut Unit, dsp: usize) -> u32 {
    u.app.stopped(dsp);
    u.app.engine.next(dsp, &mut u.files).unwrap().operands[3]
}

#[test]
// TRLC-LINKS: REQ-FW-496
fn full_level_is_refused_while_it_is_locked() {
    let mut u = first_start(true);
    u.wait(20);
    u.app.open(Page::Settings);
    u.choose("Output level");
    let why = "Full level is locked: a known fault can make a loud crackle";
    assert_eq!((u.app.nav.page, u.message()), (Page::Settings, why.into()));
    u.app.set_full(true);
    u.wait(200);
    assert_eq!((u.app.settings.is_full, failed(&u)), (false, [false; 2]));
}

#[test]
// TRLC-LINKS: REQ-FW-496
fn full_level_that_was_stored_is_locked_too() {
    let mut store = RamPersist::default();
    let is_loud = Settings {
        is_full: true,
        ..Default::default()
    };
    store.save(0, &crate::format::encode_settings(&is_loud));
    let app = App::new(Box::new(store), 0);
    let files = fixture::library();
    let mut u = Unit { app, files };
    assert!(u.app.engine.is_full);
    assert_eq!([0, 1].map(|dsp| level_word(&mut u, dsp)), [0, 0]);
    assert!(!u.app.has_failed(1), "it has the level it is to have");
}

#[test]
// TRLC-LINKS: REQ-FW-396
fn low_level_comes_back_without_a_question() {
    let mut u = Unit::new();
    u.wait(100);
    u.app.open(Page::Settings);
    u.choose("Output level");
    assert_eq!(
        (u.app.settings.is_full, u.app.nav.page),
        (false, Page::Settings)
    );
    assert_eq!(u.app.volume(), -30, "until the DSP says that it is low");
    u.wait(200);
    u.app.stopped(1);
    hello(&mut u, true);
    assert_eq!(u.app.volume(), 0);
}

#[test]
// TRLC-LINKS: REQ-FW-393, REQ-FW-396
fn a_reset_makes_the_unit_quiet_again() {
    let mut u = Unit::new();
    u.wait(100);
    u.app.factory_reset();
    assert_eq!((u.app.volume(), u.app.settings.is_full), (-30, false));
    u.wait(110);
    assert!(u.app.has_failed(1), "it starts with the low level");
}

#[test]
// TRLC-LINKS: REQ-FW-396
fn a_backup_does_not_make_the_unit_louder() {
    let mut loud = RamPersist::default();
    let settings = Settings {
        volume: Some(0),
        is_full: true,
        knobs: [None, None, KNOB],
        ..Default::default()
    };
    loud.save(0, &crate::format::encode_settings(&settings));
    let mut u = first_start(true);
    u.app.turn_volume((0, -40));
    put_back(&mut u.app, loud);
    assert_eq!((u.app.volume(), u.app.settings.is_full), (-40, false));
    // its volume knob stands far above, and moves a little
    [100, 96]
        .into_iter()
        .for_each(|raw| u.app.read_inputs([raw, 0, 0]));
    assert_eq!(u.app.volume(), -40);
}

#[test]
// TRLC-LINKS: REQ-FW-395
fn the_title_says_why_the_unit_is_quiet() {
    let says = |u: &Unit| {
        let all = words::words(&u.app).concat();
        [
            all.contains("Volume \u{2212}"),
            all.contains("Output held low"),
        ]
    };
    let mut u = first_start(true);
    u.wait(100);
    assert_eq!(
        (u.app.is_quiet(), says(&u)),
        (Some(Quiet::HeldLow), [false, true])
    );
    u.app.turn_volume((0, -21));
    assert_eq!(
        (u.app.is_quiet(), says(&u)),
        (Some(Quiet::Volume(-21)), [true, false])
    );
    let mut u = Unit::new();
    u.app.turn_volume((0, -20));
    assert_eq!((u.app.is_quiet(), says(&u)), (None, [false; 2]));
}

#[test]
// TRLC-LINKS: REQ-FW-396
fn the_scenario_of_the_first_start_finds_its_way_to_full_level() {
    let script = include_str!("../../../../../tests/sim/first-start.txt");
    let mut u = first_start(true);
    u.app.engine.unlock_full_level();
    let lines = script.lines().filter(|l| l.contains("midi bf 72 "));
    for n in lines.flat_map(|l| l.split("bf 72 ").skip(1)) {
        assert!(!u.app.settings.is_full, "the last push switches it on");
        let n = u32::from_str_radix(n.trim(), 16).unwrap();
        u.press(crate::controls::switch(n));
        u.wait(20);
    }
    assert!(u.app.settings.is_full);
}
