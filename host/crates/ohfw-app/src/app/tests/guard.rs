// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The unit and the guard on its outputs: which sound is at fault, and when the guard is opened.
use super::*;
use crate::app::reports::What;
use crate::engine::wire::{fault, msg, op, Msg};
use alloc::vec;

pub const HOLDS: u32 = 1;
const SHUT: u32 = 2;
/// A level before of a node that has not run for a second.
const NEW: f32 = -1.0;
pub const FIRST: At = (GUITAR, 0);
pub const SECOND: At = (GUITAR, 1);

/// A unit with two drives and drums; none of its sounds is loud yet.
// TRLC-LINKS: REQ-FW-319
pub fn playing() -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(GUITAR, &samples::DRIVE);
    u.add(DRUMS, &samples::DRUMS);
    u.wait(500);
    u.app.message = None;
    u
}

// TRLC-LINKS: REQ-FW-319
pub fn guard(u: &mut Unit, state: u32) {
    u.app.report(1, (msg::GUARD, &[state, 0]));
}

/// The mean square of a level, as the DSPs report it; [`NEW`] stays negative.
// TRLC-LINKS: REQ-FW-319
fn square(level: f32) -> u32 {
    (level * level.abs()).to_bits()
}

/// The DSPs answer with the levels of these blocks, now and before; all others are silent.
// TRLC-LINKS: REQ-FW-319
pub fn answer(u: &mut Unit, levels: &[(At, f32, f32)]) {
    for dsp in [0, 1] {
        let mut words = vec![0];
        for (at, now, before) in levels {
            let nodes = u.app.engine.now.route.nodes(*at).unwrap();
            let mine = nodes.slots.iter().filter(|s| s.0 == dsp);
            words.extend(mine.flat_map(|s| [s.1, square(*now), square(*before)]));
        }
        words[0] = words.len() as u32 / 3;
        u.app.report(dsp, (msg::NODE_LEVELS, &words));
    }
}

/// How often the guard was opened, and how often each DSP was asked for its levels.
// TRLC-LINKS: REQ-FW-330
pub fn sent(u: &mut Unit, ms: u64) -> (usize, [usize; 2]) {
    let slot = u.app.engine.now.route.guard;
    let msgs = u.wait(ms);
    let asked = [0, 1].map(|d| msgs[d].iter().filter(|m| m.op == op::LEVELS).count());
    let is_open = |m: &&Msg| (m.op, m.target, &m.operands[1..]) == (op::COMMAND, slot, &[1][..]);
    (msgs[1].iter().filter(is_open).count(), asked)
}

/// The guard shuts with these levels; how often it was opened then.
// TRLC-LINKS: REQ-FW-330
fn trouble(u: &mut Unit, levels: &[(At, f32, f32)]) -> usize {
    guard(u, SHUT);
    assert_eq!(sent(u, 5), (0, [1, 1]));
    answer(u, levels);
    assert_eq!(sent(u, 40).0, 0, "the sound is still fading");
    sent(u, 10).0
}

#[test]
// TRLC-LINKS: REQ-FW-334
fn a_guard_that_holds_is_opened_when_a_dsp_has_bypassed_a_loud_sound() {
    let opened = |reason: u32| {
        let mut u = playing();
        guard(&mut u, HOLDS);
        u.wait(1);
        let (dsp, slot) = u.app.engine.now.route.nodes(FIRST).unwrap().slots[0];
        u.fault((dsp, slot), reason);
        assert!(!u.app.is_heard(FIRST));
        [30, 20, 3_000].map(|ms| sent(&mut u, ms).0)
    };
    assert_eq!(opened(fault::LOUD), [0, 1, 0]);
    assert_eq!(opened(fault::NO_NUMBER), [0; 3], "the mix is not louder");
}

/// Blocks with their levels now and before.
type Levels = &'static [(At, f32, f32)];

const DRUM: At = (DRUMS, 0);
/// Levels, and which sound is at fault.
const FAULTS: [(&str, Levels, Option<At>); 11] = [
    (
        "one rose",
        &[(FIRST, 9.0, 0.5), (SECOND, 9.0, 9.0)],
        Some(FIRST),
    ),
    (
        "the second rose",
        &[(FIRST, 0.9, 0.1), (SECOND, 9.0, 0.5)],
        Some(SECOND),
    ),
    (
        "both rose alike",
        &[(FIRST, 9.0, 1.0), (SECOND, 10.0, 1.0)],
        Some(FIRST),
    ),
    (
        "the second rose more",
        &[(FIRST, 3.0, 1.0), (SECOND, 30.0, 1.0)],
        Some(SECOND),
    ),
    (
        "loud for long",
        &[(FIRST, 0.5, 0.5), (SECOND, 9.0, 8.0)],
        Some(SECOND),
    ),
    (
        "no time before",
        &[(FIRST, 9.0, NEW), (SECOND, 9.0, NEW)],
        Some(FIRST),
    ),
    (
        "loud for long, and what follows adds little",
        &[(FIRST, 256.0, 256.0), (SECOND, 600.0, 600.0)],
        Some(FIRST),
    ),
    (
        "another part",
        &[(FIRST, 1.0, 1.0), (DRUM, 9.0, 0.0)],
        Some(DRUM),
    ),
    (
        "no number",
        &[(FIRST, 9.0, 1.0), (SECOND, f32::NAN, 1.0)],
        Some(SECOND),
    ),
    (
        "a note begins",
        &[(FIRST, 0.9, 0.0), (DRUM, 0.9, 0.0)],
        None,
    ),
    ("all a little", &[(FIRST, 1.5, 1.0), (DRUM, 1.5, 1.0)], None),
];

#[test]
// TRLC-LINKS: REQ-FW-319
fn the_sound_that_is_too_loud_is_found() {
    for (name, levels, want) in FAULTS {
        let mut u = playing();
        assert_eq!(trouble(&mut u, levels), 1, "{name}");
        let want: Vec<At> = want.into_iter().collect();
        assert_eq!(u.app.readings.faults, want, "{name}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-319
fn a_guard_that_only_holds_the_output_down_cuts_nothing() {
    let mut u = playing();
    guard(&mut u, HOLDS);
    assert_eq!(
        sent(&mut u, 1000),
        (0, [2, 2]),
        "the levels are asked for twice a second"
    );
    assert_eq!(u.message(), "");
    assert!(u.app.readings.faults.is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-330, REQ-FW-257
fn a_guard_that_shut_is_opened_without_the_sound() {
    let mut u = playing();
    assert_eq!(trouble(&mut u, &[(FIRST, 9.0, 0.5)]), 1);
    let text = "Green Drive became too loud: bypassed";
    assert_eq!(u.message(), text);
    let t = &u.app.readings.trouble[0];
    assert_eq!((t.what, t.at, t.text.as_str()), (What::Loud, FIRST, text));
    let is_on = |at| u.app.engine.now.route.nodes(at).map(|n| n.on);
    assert_eq!([FIRST, SECOND].map(is_on), [Some(false), Some(true)]);
    // a sound that is off is not at fault again
    assert_eq!(trouble(&mut u, &[(FIRST, 9.0, 0.5)]), 1);
    assert_eq!(u.message(), "The output became too loud: turn a level down");
}

#[test]
// TRLC-LINKS: REQ-FW-332, REQ-FW-257, REQ-FW-064
fn the_player_turns_a_bypassed_sound_on_again() {
    let press: fn(&mut Unit) = |u| u.app.toggle_block(FIRST);
    let snapshot: fn(&mut Unit) = |u| {
        u.app.preset.snapshots[1].on[0] = 0b10;
        u.app.select_snapshot(1);
        u.app.select_snapshot(0);
    };
    for (name, way) in [("press", press), ("snapshot", snapshot)] {
        let mut u = playing();
        trouble(&mut u, &[(FIRST, 9.0, 0.5)]);
        assert!(!u.app.is_heard(FIRST), "{name}");
        way(&mut u);
        let (dsp, slot) = u.app.engine.now.route.nodes(FIRST).unwrap().slots[0];
        let msgs = u.wait(5);
        let mut mine = msgs[dsp].iter().filter(|m| m.target == slot);
        let last = mine.next_back().map(|m| (m.op, m.operands[1..].to_vec()));
        assert_eq!(last, Some((op::BYPASS, vec![0])), "{name}");
        assert!(
            u.app.is_heard(FIRST) && u.app.readings.faults.is_empty(),
            "{name}"
        );
    }
}

#[test]
// TRLC-LINKS: REQ-FW-330
fn a_delay_that_is_too_loud_does_not_ring_out() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DELAY);
    u.wait(20);
    guard(&mut u, SHUT);
    u.wait(5);
    answer(&mut u, &[(FIRST, 9.0, 0.5)]);
    let (dsp, slot) = u.app.engine.now.route.nodes(FIRST).unwrap().slots[0];
    let msgs = u.wait(5);
    let modes = msgs[dsp]
        .iter()
        .filter(|m| (m.op, m.target) == (op::BYPASS, slot));
    assert_eq!(modes.map(|m| m.operands[1]).collect::<Vec<_>>(), [1]);
}

#[test]
// TRLC-LINKS: REQ-FW-330
fn a_dsp_without_an_answer_does_not_keep_the_outputs_silent() {
    let mut u = playing();
    guard(&mut u, SHUT);
    assert_eq!(sent(&mut u, 190), (0, [1, 1]));
    assert_eq!(sent(&mut u, 60), (1, [0, 0]));
}

#[test]
// TRLC-LINKS: REQ-FW-331
fn a_guard_that_shuts_again_and_again_stays_shut() {
    let mut u = playing();
    let shut = |u: &mut Unit| trouble(u, &[]);
    assert_eq!([0; 3].map(|_| shut(&mut u)), [1; 3]);
    assert!(!u.app.is_silenced());
    assert_eq!(shut(&mut u), 0);
    u.wait(5000);
    assert!(u.app.is_silenced() && u.message().is_empty());
    let is_told = |s: String| s.contains("The outputs are silent");
    let says = |u: &Unit| words::words(&u.app).into_iter().any(is_told);
    assert!(says(&u), "for as long as it is so");
    // another graph has a guard that is open; the guard is on the second DSP
    u.app.report(0, (msg::GRAPH_LIVE, &[0; 4]));
    assert!(u.app.is_silenced());
    u.app.load_preset(2);
    u.wait(500);
    assert!(!u.app.is_silenced() && !says(&u));
}

#[test]
// TRLC-LINKS: REQ-FW-377
fn a_guard_that_was_given_up_is_not_opened_later() {
    let mut u = playing();
    for _ in 0..4 {
        trouble(&mut u, &[]);
    }
    // so long that the openings before would be forgotten
    u.wait(20_000);
    assert_eq!(trouble(&mut u, &[]), 0, "it reports again");
    let (dsp, slot) = u.app.engine.now.route.nodes(FIRST).unwrap().slots[0];
    u.fault((dsp, slot), fault::LOUD);
    assert_eq!(sent(&mut u, 3_000).0, 0, "a DSP has bypassed a sound");
    assert!(u.app.is_silenced());
}

#[test]
// TRLC-LINKS: REQ-FW-331
fn openings_that_lasted_do_not_count() {
    let mut u = playing();
    for _ in 0..8 {
        assert_eq!(trouble(&mut u, &[]), 1);
        u.wait(10_000);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-331
fn openings_that_almost_lasted_count() {
    let mut u = playing();
    let opened = [0; 4].map(|_| {
        let opened = trouble(&mut u, &[]);
        // (it was opened within the last 10 ms, and what follows takes 45 ms until the levels are there)
        u.wait(9_900);
        opened
    });
    assert_eq!(opened, [1, 1, 1, 0]);
}

#[test]
// TRLC-LINKS: REQ-FW-319
fn an_answer_counts_for_the_last_question() {
    let mut u = playing();
    guard(&mut u, HOLDS);
    assert_eq!(sent(&mut u, 5), (0, [1, 1]));
    guard(&mut u, SHUT);
    assert_eq!(sent(&mut u, 5), (0, [1, 1]), "asked again");
    assert_eq!(sent(&mut u, 190), (0, [0, 0]));
}

#[test]
// TRLC-LINKS: REQ-FW-319, REQ-FW-302
fn a_guard_of_the_graph_before_waits_for_the_graph() {
    let mut u = playing();
    u.app.load_preset(2);
    guard(&mut u, SHUT);
    u.app.tick(u.app.now + 10_000);
    let early = crate::bench::drain(&mut u.app.engine, &mut u.files).concat();
    assert!(
        early.iter().all(|m| m.op != op::LEVELS),
        "its sounds are not known"
    );
    // the guard of the new one is open
    assert_eq!(sent(&mut u, 1000), (0, [0, 0]));
    assert_eq!(u.message(), "");
}

#[test]
// TRLC-LINKS: REQ-FW-257
fn a_bypassed_sound_says_why() {
    let texts = [
        (1, What::Overrun, "Green Drive took too long: bypassed"),
        (
            2,
            What::Overrun,
            "Green Drive gave no usable signal: bypassed",
        ),
        (3, What::Loud, "Green Drive became too loud: bypassed"),
    ];
    for (reason, what, text) in texts {
        let mut u = playing();
        let (dsp, slot) = u.app.engine.now.route.nodes(FIRST).unwrap().slots[0];
        u.fault((dsp, slot), reason);
        assert_eq!(u.message(), text);
        assert_eq!(u.app.readings.trouble[0].what, what);
    }
}
