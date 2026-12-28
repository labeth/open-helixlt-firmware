// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the unit makes of the reports of its DSPs.
use super::*;
use crate::app::reports::What;
use crate::engine::wire::{self, msg, op};
use crate::engine::{LooperState, TAG_ACK};
use crate::library::Use;
use alloc::format;

const DRIVE: At = (GUITAR, 0);

// TRLC-LINKS: REQ-FW-010
fn f(x: f32) -> u32 {
    x.to_bits()
}

/// A unit with a drive and drums.
// TRLC-LINKS: REQ-FW-010
fn playing() -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(DRUMS, &samples::DRUMS);
    u.wait(20);
    u.app.message = None;
    u.app.take_out();
    u
}

/// The DSP and the slot of the drive.
// TRLC-LINKS: REQ-FW-010
fn drive(u: &Unit) -> (usize, u32) {
    u.app.engine.now.route.nodes(DRIVE).unwrap().slots[0]
}

#[test]
// TRLC-LINKS: REQ-FW-051, REQ-FW-001
fn a_failed_self_test_names_the_processor() {
    for dsp in [0, 1] {
        let mut u = playing();
        u.app.report(dsp, (msg::HELLO, &[0, 0, 0, 0, 0, 4]));
        let text = alloc::format!("Processor {} failed its self-test", dsp + 1);
        assert_eq!(u.message(), text);
        u.app.message = None;
        u.app.report(dsp, (msg::HELLO, &[0; 6]));
        assert_eq!(u.message(), "");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-003
fn only_the_processor_with_the_drums_tells_the_step() {
    let mut u = playing();
    let with = u.app.engine.now.route.nodes((DRUMS, 0)).unwrap().slots[0].0;
    u.app.report(1 - with, (msg::STEP, &[3, 0]));
    assert_eq!(u.app.readings.step, None);
    u.app.report(with, (msg::STEP, &[3, 1]));
    assert_eq!((u.app.readings.step, u.app.seq.pattern), (Some(3), 0));
    assert!(!u.app.take_out().redraw);
    u.app.set_fs_mode(FsMode::Sequencer);
    u.app.take_out();
    u.app.report(with, (msg::STEP, &[3, 1]));
    assert!(u.app.take_out().redraw, "a footswitch is lit");
    u.app.preset.drums.chain = [0, 1].into();
    u.app.report(with, (msg::STEP, &[0, 1]));
    assert_eq!(u.app.seq.pattern, 1, "the page follows the order");
}

/// The page shows the last pattern then, also when the order is removed.
#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-064
fn a_pattern_number_that_no_pattern_has_is_the_last_one() {
    let mut u = playing();
    let with = u.app.engine.now.route.nodes((DRUMS, 0)).unwrap().slots[0].0;
    u.app.preset.drums.chain = [0].into();
    u.app.report(with, (msg::STEP, &[0, 255]));
    let last = u.app.preset.drums.patterns.len();
    assert_eq!(u.app.seq.pattern as usize + 1, last);
    u.app.preset.drums.chain = Default::default();
    u.app.open(Page::Sequencer);
    let mut page = ohfw_screen::List::default();
    crate::ui::draw(&mut page, &u.app);
    assert!(page.shows(&format!("Pattern {last} repeats")));
}

#[test]
// TRLC-LINKS: REQ-FW-064, REQ-FW-259
fn a_step_is_drawn_on_the_page_that_shows_it() {
    let mut u = playing();
    let with = u.app.engine.now.route.nodes((DRUMS, 0)).unwrap().slots[0].0;
    let drawn = [Page::Sequencer, Page::Home].map(|page| {
        u.app.open(page);
        u.app.take_out();
        u.app.report(with, (msg::STEP, &[3, 0]));
        u.app.take_out().redraw
    });
    assert_eq!(drawn, [true, false]);
}

#[test]
// TRLC-LINKS: REQ-FW-258
fn meters_are_drawn_where_they_are_seen() {
    let mut u = playing();
    let (dsp, slot) = drive(&u);
    let redraws = |u: &mut Unit| {
        u.app.take_out();
        u.app.report(dsp, (msg::NODE_METERS, &[slot, 1, f(-6.0)]));
        u.app.take_out().redraw
    };
    for page in [Page::Home, Page::Edit] {
        u.app.open(page);
        u.app.select(DRIVE);
        assert!(redraws(&mut u), "{page:?}");
    }
    assert_eq!(u.app.readings.meters_of(DRIVE)[0], -6.0);
    u.app.select((DRUMS, 0));
    assert!(!redraws(&mut u));
    u.app.select(DRIVE);
    u.app.open(Page::Menu);
    assert!(!redraws(&mut u));
    assert_eq!(u.app.readings.meters_of((DRUMS, 0))[0], f32::NEG_INFINITY);
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-262, REQ-FW-074
fn numbers_of_the_reports_are_kept() {
    let mut u = playing();
    u.app.report(0, (msg::LOAD, &[f(41.0), f(47.0)]));
    u.app.report(1, (msg::LOAD, &[f(12.0), f(13.0)]));
    assert_eq!(u.app.readings.load, [(410, 470), (120, 130)]);
    u.app.report(1, (msg::LOOPER, &[4, f(1.5), f(3.0)]));
    assert_eq!(u.app.readings.looper, (1.5, 3.0));
    assert_eq!(u.app.loop_state(), LooperState::Stopped);
}

#[test]
// TRLC-LINKS: REQ-FW-263, REQ-FW-257
fn a_refused_node_names_its_sound() {
    let mut u = playing();
    let (dsp, slot) = drive(&u);
    let refuse = |u: &mut Unit, tag: u32| {
        u.app.message = None;
        u.app.report(dsp, (msg::ACK, &[tag, 5, 3]));
        u.message()
    };
    assert_eq!(refuse(&mut u, TAG_ACK), "", "an operation of no node");
    let text = "The preset could not be loaded";
    let tag = |u: &Unit, slot| u.app.engine.now.route.tag(slot);
    let (none, mine) = (tag(&u, 98), tag(&u, slot));
    assert_eq!(refuse(&mut u, none), text);
    assert!(u.app.readings.trouble.is_empty());
    let text = "Green Drive could not be loaded";
    assert_eq!(refuse(&mut u, mine), text);
    let t = &u.app.readings.trouble[0];
    assert_eq!(
        (t.what, t.at, t.text.as_str()),
        (What::Refused, DRIVE, text)
    );
}

/// The nodes of modules in the graphs that go out within 0.1 s.
// TRLC-LINKS: REQ-FW-376
fn sounds_sent(u: &mut Unit) -> usize {
    let is_sound = |m: &&wire::Msg| m.op == op::NODE_ADD && m.operands[1] & 0xF000 == 0x4000;
    let msgs = u.wait(100);
    msgs.iter().flatten().filter(is_sound).count()
}

#[test]
// TRLC-LINKS: REQ-FW-376
fn a_graph_goes_out_without_the_refused_sounds() {
    let mut u = playing();
    let refuse = |u: &mut Unit, at: At| {
        let (dsp, slot) = u.app.engine.now.route.nodes(at).unwrap().slots[0];
        u.app
            .report(dsp, (msg::ACK, &[u.app.engine.now.route.tag(slot), 4, 3]));
    };
    refuse(&mut u, DRIVE);
    assert_eq!(sounds_sent(&mut u), 1, "the drums alone");
    assert_eq!(u.app.use_at(DRIVE), Use::Refused);
    assert_eq!(u.app.preset.parts[GUITAR as usize].len(), 1, "it stays");
    refuse(&mut u, (DRUMS, 0));
    assert_eq!(sounds_sent(&mut u), 0, "nor the second one");
}

#[test]
// TRLC-LINKS: REQ-FW-376
fn a_refused_sound_is_tried_again_when_the_player_wants_it() {
    let ways: [fn(&mut Unit); 2] = [
        |u| {
            u.app.select(DRIVE);
            u.app.open(Page::Actions);
            u.choose("Try this sound again");
        },
        |u| {
            let p = u.app.preset.clone();
            u.app.use_preset(p);
        },
    ];
    for way in ways {
        let mut u = playing();
        let (dsp, slot) = drive(&u);
        u.app
            .report(dsp, (msg::ACK, &[u.app.engine.now.route.tag(slot), 4, 3]));
        u.wait(100);
        assert_eq!(u.app.use_at(DRIVE), Use::Refused);
        way(&mut u);
        assert_eq!(sounds_sent(&mut u), 2);
        assert_eq!(u.app.use_at(DRIVE), Use::Ready);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-379
fn a_dsp_that_fails_its_self_test_gets_no_graph() {
    let hello = |u: &mut Unit, dsp: usize, bits: u32| {
        u.app.report(dsp, (msg::HELLO, &[0, 0, 0, 0, 0, bits]));
    };
    for (bits, sounds) in [(0, 2), (1, 0), (2, 2), (4, 2), (8, 0), (15, 0)] {
        for dsp in [0, 1] {
            let mut u = playing();
            u.app.nav.added = None;
            u.app.stopped(dsp);
            hello(&mut u, dsp, bits);
            assert_eq!(sounds_sent(&mut u), sounds, "bits {bits}");
            // nor for another preset, and one that is right after a start gets it
            u.app.load_preset(2);
            u.wait(5_000);
            let is_said = words::words(&u.app)
                .concat()
                .contains("failed its self-test");
            assert_eq!([u.app.is_unfit(), is_said], [sounds == 0; 2]);
            hello(&mut u, dsp, 0);
            assert!(u.app.ceased().is_none() && u.app.engine.is_up());
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-379
fn both_dsps_have_to_pass_the_self_test() {
    let hello = |u: &mut Unit, dsp: usize, bits: u32| {
        u.app.report(dsp, (msg::HELLO, &[0, 0, 0, 0, 0, bits]));
        sounds_sent(u)
    };
    for first in [0, 1] {
        let mut u = playing();
        u.app.nav.added = None;
        (0..2).for_each(|dsp| u.app.stopped(dsp));
        assert_eq!([0, 1].map(|dsp| hello(&mut u, dsp, 8)), [0, 0]);
        assert_eq!(hello(&mut u, first, 0), 0, "the other one is still unfit");
        let was_unfit = u.app.is_unfit();
        assert_eq!(hello(&mut u, 1 - first, 0), 2);
        assert_eq!([was_unfit, u.app.is_unfit()], [true, false]);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-397
fn a_late_refusal_says_nothing_about_the_next_graph() {
    let mut u = playing();
    let (dsp, slot) = drive(&u);
    let late = u.app.engine.now.route.tag(slot);
    u.app.reload();
    u.wait(100);
    let now = drive(&u);
    assert_eq!(now, (dsp, slot), "another sound of the same place");
    u.app
        .report(dsp, (msg::ACK, &[late, op::NODE_ADD as u32, 3]));
    assert_eq!(u.app.use_at(DRIVE), Use::Ready);
    assert_eq!((u.message(), u.app.readings.trouble.len()), ("".into(), 0));
}

#[test]
// TRLC-LINKS: REQ-FW-376
fn a_preset_whose_sounds_are_all_refused_ends_without_them() {
    let mut u = Unit::new();
    let all = [&samples::DRIVE, &samples::GATE, &samples::REVERB];
    all.into_iter().for_each(|s| u.add(GUITAR, s));
    u.add(KEYS, &samples::PIANO);
    u.add(KEYS, &samples::DELAY);
    u.add(DRUMS, &samples::DRUMS);
    u.wait(500);
    let mut graphs = 0;
    while sounds_sent(&mut u) > 0 || graphs == 0 {
        graphs += 1;
        assert!(graphs <= 6, "each graph has one sound less");
        let left = u.app.preset.blocks().map(|(at, _)| at);
        let left: Vec<At> = left.filter(|at| u.app.use_at(*at) == Use::Ready).collect();
        let node = &u.app.engine.now.route.nodes(left[0]).unwrap().slots[0];
        let refusal = [u.app.engine.now.route.tag(node.1), 4, 3];
        let dsp = node.0;
        // the same is said twice: it is one sound, and one new graph
        u.app.report(dsp, (msg::ACK, &refusal));
        u.app.report(dsp, (msg::ACK, &refusal));
    }
    assert_eq!(graphs, 6);
    assert_eq!(u.app.refused_sounds().len(), 6);
}

#[test]
// TRLC-LINKS: REQ-FW-257
fn trouble_is_kept_up_to_a_limit_and_forgotten_with_a_new_graph() {
    let mut u = playing();
    let (dsp, slot) = drive(&u);
    for _ in 0..20 {
        u.fault((dsp, slot), 1);
    }
    assert_eq!(u.app.readings.trouble.len(), 8);
    assert_eq!(u.app.readings.faults, [DRIVE], "once");
    u.app.report(dsp, (msg::NODE_METERS, &[slot, 1, f(-6.0)]));
    assert!(!u.app.readings.meters.is_empty());
    // before any answer of the DSPs: one that stays down gives none
    u.app.load_preset(2);
    u.app.service(&mut u.files);
    assert!(u.app.readings.faults.is_empty());
    assert!(u.app.readings.meters.is_empty());
}

#[test]
// TRLC-LINKS: REQ-FW-052, REQ-FW-003
fn a_processor_that_stops_plays_no_step() {
    let mut u = playing();
    let with = u.app.engine.now.route.nodes((DRUMS, 0)).unwrap().slots[0].0;
    u.app.report(with, (msg::STEP, &[3, 0]));
    u.app.stopped(with);
    assert_eq!(u.app.readings.step, None);
    u.start_dsps();
    assert_eq!(u.app.readings.trouble[0].what, What::Stopped);
}

#[test]
// TRLC-LINKS: REQ-FW-295
fn an_engine_that_reports_nothing_has_stopped() {
    let mut u = playing();
    let load = [40f32.to_bits(), 50f32.to_bits()];
    for _ in 0..12 {
        u.wait(250);
        (0..2).for_each(|dsp| {
            u.app.report(dsp, (msg::LOAD, &load));
        });
    }
    let silent = |u: &Unit| [0, 1].map(|dsp| u.app.has_failed(dsp));
    u.wait(500);
    assert_eq!(silent(&u), [false; 2]);
    u.app.report(1, (msg::STEP, &[0, 0]));
    u.wait(100);
    assert_eq!(silent(&u), [true, false]);
    // one that is being started has nothing to say yet
    u.app.stopped(0);
    u.wait(5000);
    assert_eq!(silent(&u), [false, true]);
    u.app.report(0, (msg::HELLO, &[0; 6]));
    assert_eq!(silent(&u), [false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-295
fn a_pause_of_the_main_loop_is_no_silence_of_the_dsps() {
    let mut u = playing();
    for pause in [104, 240, 1_000, 3_900] {
        u.pass(u.app.now + 1_000 * pause);
        assert_eq!([0, 1].map(|dsp| u.app.has_failed(dsp)), [false; 2]);
        (0..2).for_each(|dsp| {
            u.app.report(dsp, (msg::STEP, &[0, 0]));
        });
    }
}

#[test]
// TRLC-LINKS: REQ-FW-295
fn a_dead_dsp_is_found_also_when_every_pass_is_slow() {
    let passes = |ms: u64| {
        let mut u = playing();
        let mut has_failed = || {
            u.pass(u.app.now + 1_000 * ms);
            u.app.has_failed(0)
        };
        (1..100).find(|_| has_failed())
    };
    // after 0.6 s with passes up to 100 ms, with slower ones after six of them
    assert_eq!([50, 100, 700].map(passes), [Some(12), Some(6), Some(6)]);
}

#[test]
// TRLC-LINKS: REQ-FW-257, REQ-FW-397
fn a_late_fault_of_the_graph_before_does_not_hit_a_sound() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(100);
    let (dsp, slot) = u.app.engine.now.route.nodes(DRIVE).unwrap().slots[0];
    let late = u.app.engine.now.route.graph_tag();
    u.app.load_preset(u.app.preset_index);
    u.add(GUITAR, &samples::DRIVE);
    u.wait(100);
    u.app.report(dsp, (msg::NODE_FAULT, &[slot, 1, 0, late]));
    assert!(u.app.readings.faults.is_empty());
    u.fault((dsp, slot), 1);
    assert_eq!(u.app.readings.faults, [DRIVE]);
}
