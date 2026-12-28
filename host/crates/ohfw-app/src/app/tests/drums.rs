// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the drums play: the messages that the DSPs have, by the rule of their sequencer
//! (dsp/engine/seq.c).
use super::loading::store;
use super::*;

/// The last of the messages `sent` with operation `o` for which `f` holds.
// TRLC-LINKS: REQ-FW-452
fn last(sent: &[DspMsg], o: u8, f: impl Fn(&[u32]) -> bool) -> Option<&[u32]> {
    let all = sent.iter().rev().filter(|m| m.op == o);
    all.map(|m| &m.operands[1..]).find(|w| f(w))
}

/// The pattern that a DSP plays after it was sent `sent`; none while it is stopped or without an order.
// TRLC-LINKS: REQ-FW-452
fn plays(sent: &[DspMsg]) -> Option<u32> {
    let runs = last(sent, op::TRANSPORT, |_| true)?[0] & 1 == 1;
    let order = last(sent, op::CHAIN_SET, |_| true)?;
    (runs && order[0] > 0).then(|| order[1])
}

/// The notes that a DSP plays at the first step after it was sent `sent`.
// TRLC-LINKS: REQ-FW-452
fn first_notes(sent: &[DspMsg]) -> Vec<u32> {
    let Some(n) = plays(sent) else {
        return Vec::new();
    };
    let pattern = last(sent, op::PATTERN_SET, |w| w[0] == n).unwrap();
    let notes = last(sent, op::SEQ_NOTES, |_| true).unwrap();
    let hit = |lane: &usize| pattern[3 + lane / 4] >> (8 * (lane % 4)) & 127 > 0;
    let lanes = 0..pattern[2] as usize;
    lanes.filter(hit).map(|l| notes[l]).collect()
}

/// The unit with a drum kit in presets 4 and 5, preset 5 just chosen, and what the DSPs were sent.
// TRLC-LINKS: REQ-FW-452
fn chosen() -> (Unit, Vec<DspMsg>) {
    let mut u = Unit::new();
    for n in [4, 5] {
        store(&mut u, n, &[]);
        u.add(DRUMS, &samples::DRUMS);
        u.app.save_preset(n);
    }
    u.app.load_preset(4);
    u.wait(20);
    u.app.load_preset(5);
    let sent = u.wait(20)[1].clone();
    (u, sent)
}

/// The player starts or stops the drums with the footswitch of the sequencer mode.
// TRLC-LINKS: REQ-FW-452
fn start(u: &mut Unit) {
    u.app.set_fs_mode(FsMode::Sequencer);
    u.press(Control::Fs(10));
}

#[test]
// TRLC-LINKS: REQ-FW-452
fn the_drums_of_a_preset_without_an_order_are_heard() {
    let (mut u, mut sent) = chosen();
    assert!(u.app.preset.drums.chain.is_empty());
    start(&mut u);
    sent.extend(u.wait(20)[1].clone());
    let lanes = u.app.preset.drums.notes;
    assert_eq!(first_notes(&sent), [lanes[0], lanes[2]].map(u32::from));
}

#[test]
// TRLC-LINKS: REQ-FW-452
fn the_shown_pattern_plays_on_after_a_change_of_a_note_and_of_a_sound() {
    let (mut u, mut sent) = chosen();
    u.app.show_pattern(1);
    start(&mut u);
    u.app.set_lane_note(40);
    sent.extend(u.wait(20)[1].clone());
    assert_eq!(plays(&sent), Some(1));
    u.add(GUITAR, &samples::DRIVE);
    sent.extend(u.wait(20)[1].clone());
    assert_eq!((plays(&sent), first_notes(&sent)[0]), (Some(1), 40));
}

#[test]
// TRLC-LINKS: REQ-FW-452
fn when_the_order_is_forgotten_the_pattern_plays_that_is_shown() {
    let (mut u, _) = chosen();
    u.app.order_pattern(true);
    u.app.show_pattern(1);
    u.app.order_pattern(true);
    u.app.show_pattern(0);
    let with = u.app.engine.now.route.nodes((DRUMS, 0)).unwrap().slots[0].0;
    u.app.report(with, (msg::STEP, &[0, 1]));
    start(&mut u);
    u.app.order_pattern(false);
    let sent = u.wait(20)[1].clone();
    assert_eq!((plays(&sent), u.app.seq.pattern), (Some(1), 1));
}

#[test]
// TRLC-LINKS: REQ-FW-452
fn the_next_preset_begins_with_its_first_pattern() {
    let (mut u, _) = chosen();
    u.app.show_pattern(1);
    start(&mut u);
    u.wait(20);
    u.app.load_preset(4);
    let mut sent = u.wait(20)[1].clone();
    u.app.set_playing(false);
    start(&mut u);
    sent.extend(u.wait(20)[1].clone());
    assert_eq!(plays(&sent), Some(0));
}
