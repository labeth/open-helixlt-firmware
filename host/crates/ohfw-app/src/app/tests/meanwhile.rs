// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the player does while the data of the next preset is on its way: it is for the preset that
//! plays, and nothing of it comes late.
use super::loading::store;
use super::*;
use crate::midi::{Msg, Port};

const PIANO: At = (KEYS, 0);

/// A preset with a piano plays; preset 5, which has the piano too, waits for data on both DSPs or
/// one. Nothing has been sent since it was chosen.
// TRLC-LINKS: REQ-FW-401
fn waiting() -> Unit {
    let mut u = Unit::new();
    store(&mut u, 5, &[&samples::REVERB]);
    u.add(KEYS, &samples::PIANO);
    u.app.save_preset(5);
    // the resources are forgotten, so that the next load has data to send
    store(&mut u, 0, &[]);
    u.add(KEYS, &samples::PIANO);
    u.start_dsps();
    u.wait(20);
    choose(&mut u, 5);
    assert!((0..2).any(|d| u.app.engine.ports[d].has_transfers()));
    u
}

/// The player chooses preset `n`; its sounds are opened, and nothing is sent.
// TRLC-LINKS: REQ-FW-401
fn choose(u: &mut Unit, n: u16) {
    u.app.load_preset(n);
    u.until_loaded();
}

// TRLC-LINKS: REQ-FW-401
fn key(note: u8, down: bool) -> Msg {
    let (ch, vel) = (0, 100);
    match down {
        true => Msg::NoteOn { ch, note, vel },
        false => Msg::NoteOff { ch, note, vel },
    }
}

/// What a DSP was sent before its new graph, and after the end of it, of these operations.
// TRLC-LINKS: REQ-FW-401
fn around(m: &[DspMsg], ops: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let place = |o: u8| m.iter().position(|m| m.op == o).unwrap();
    let kept = |m: &[DspMsg]| {
        let of = m.iter().map(|m| m.op).filter(|o| ops.contains(o));
        of.collect()
    };
    let (begin, end) = (place(op::GRAPH_BEGIN), place(op::GRAPH_END));
    (kept(&m[..begin]), kept(&m[end..]))
}

/// The DSP with the piano of the preset that plays.
// TRLC-LINKS: REQ-FW-401
fn piano_of(u: &Unit) -> usize {
    let route = &u.app.engine.now.route;
    (0..2).find(|d| route.has_part(*d, KEYS)).unwrap()
}

#[test]
// TRLC-LINKS: REQ-FW-401
fn notes_go_before_the_data_and_never_into_the_next_preset() {
    let mut u = waiting();
    let d = piano_of(&u);
    u.app.midi_in(Port::Din, key(60, true));
    u.app.midi_in(Port::Din, key(60, false));
    let sent = u.wait(100);
    let notes = [op::NOTE_ON, op::NOTE_OFF, op::ALL_NOTES_OFF];
    let first: Vec<u8> = sent[d]
        .iter()
        .map(|m| m.op)
        .filter(|o| *o != op::TRANSPORT)
        .take(3)
        .collect();
    assert_eq!(first, [op::ALL_NOTES_OFF, op::NOTE_ON, op::NOTE_OFF]);
    assert_eq!(around(&sent[d], &notes).1, [], "nothing sounds late");
}

#[test]
// TRLC-LINKS: REQ-FW-401
fn a_key_that_is_down_ends_when_the_next_preset_is_chosen() {
    let mut u = Unit::new();
    u.add(KEYS, &samples::PIANO);
    u.wait(20);
    let d = piano_of(&u);
    u.app.midi_in(Port::Din, key(60, true));
    choose(&mut u, 9);
    let sent = u.wait(100);
    let (before, after) = around(&sent[d], &[op::NOTE_ON, op::ALL_NOTES_OFF]);
    assert_eq!(
        (&before[..], &after[..]),
        (&[op::NOTE_ON, op::ALL_NOTES_OFF][..], &[][..])
    );
}

#[test]
// TRLC-LINKS: REQ-FW-401
fn the_next_preset_begins_with_the_last_state_of_pedals_and_knobs() {
    let mut u = waiting();
    let d = piano_of(&u);
    let pedal = |value| Msg::Control {
        ch: 0,
        cc: 11,
        value,
    };
    for value in 0..100 {
        u.app.midi_in(Port::Din, pedal(value));
        u.app.engine.move_param(PIANO, (0, value as f32));
    }
    let sent = u.wait(100);
    let (before, after) = around(&sent[d], &[op::CONTROL]);
    assert_eq!(
        (before.len(), after.len()),
        (100, 1),
        "at once, and one for the next"
    );
    let end = sent[d].iter().position(|m| m.op == op::GRAPH_END).unwrap();
    let last = |o: u8, k: usize| {
        let of: Vec<&DspMsg> = sent[d][end..].iter().filter(|m| m.op == o).collect();
        assert_eq!(of.len(), 1, "operation {o:#x}");
        f32::from_bits(of[0].operands[k])
    };
    assert_eq!(last(op::CONTROL, 3), 99.0 / 127.0);
    assert_eq!(last(op::PARAM_SET, 2), 99.0);
}

#[test]
// TRLC-LINKS: REQ-FW-401, REQ-FW-278
fn a_note_at_the_change_is_for_the_new_graphs_of_both() {
    let mut u = waiting();
    u.app.midi_in(Port::Din, key(64, true));
    let take = |u: &mut Unit, d: usize| {
        let e = &mut u.app.engine;
        let m = e.next(d, &mut u.files).cloned();
        m.map(|m| {
            crate::bench::take(e, d, &m);
            m.op
        })
    };
    // DSP 1 gives up its graph while DSP 2 still has it
    while take(&mut u, 1).is_some() {}
    assert!((0..5000).any(|_| take(&mut u, 0) == Some(op::GRAPH_BEGIN)));
    u.app.midi_in(Port::Din, key(65, true));
    let sent = u.wait(20);
    for d in (0..2).filter(|d| u.app.engine.now.route.has_part(*d, KEYS)) {
        let note = sent[d].iter().position(|m| m.op == op::NOTE_ON).unwrap();
        let end = sent[d].iter().position(|m| m.op == op::GRAPH_END).unwrap();
        assert!(note > end, "dsp {d}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-401
fn the_end_of_notes_is_never_dropped() {
    let mut u = Unit::new();
    u.add(KEYS, &samples::PIANO);
    u.wait(20);
    let d = piano_of(&u);
    for n in 0..5000u32 {
        u.app.midi_in(Port::Din, key((n % 100) as u8, true));
    }
    for _ in 0..50 {
        (0..100).for_each(|n| u.app.midi_in(Port::Din, key(n, false)));
        u.app.all_notes_off();
    }
    assert!(u.app.engine.ports[0].dropped > 0);
    let sent = &u.wait(10)[d];
    let ends = |o: u8| sent.iter().filter(|m| m.op == o).count();
    assert_eq!(
        (ends(op::NOTE_OFF), ends(op::ALL_NOTES_OFF)),
        (100, 1),
        "each once"
    );
    assert_eq!(sent.last().unwrap().op, op::ALL_NOTES_OFF);
}

/// DSP `d` takes all that waits and answers for its data only.
// TRLC-LINKS: REQ-FW-406
fn send_all(u: &mut Unit, d: usize) {
    while let Some(m) = u.app.engine.next(d, &mut u.files).cloned() {
        u.app.engine.sent(d);
        let tag = m.operands[0];
        if tag & crate::engine::TAG_RES != 0 {
            u.app.report(d, (msg::ACK, &[tag, m.op as u32, 0]));
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-406, REQ-FW-269
fn a_graph_from_before_does_not_pass_for_the_one_that_was_chosen() {
    let mut u = Unit::new();
    for n in [3, 4] {
        choose(&mut u, n);
        (0..2).for_each(|d| send_all(&mut u, d));
    }
    let live = |u: &mut Unit| {
        (0..2).for_each(|d| {
            u.app.report(d, (msg::GRAPH_LIVE, &[0; 3]));
        });
        [0, 1].map(|d| u.app.engine.has_changed(d))
    };
    assert_eq!(live(&mut u), [false; 2], "that was preset 3");
    assert_eq!(live(&mut u), [true; 2]);
}
