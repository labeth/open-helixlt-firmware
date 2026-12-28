// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::loading::{plays, store};
use super::*;
use crate::app::reports::What;
use crate::engine::wire;
use crate::library::Use;

#[test]
// TRLC-LINKS: REQ-FW-301, REQ-FW-338
fn a_preset_that_stops_a_dsp_again_and_again_plays_without_its_sounds() {
    let stops = |pause_ms: u64| {
        let mut u = Unit::new();
        store(&mut u, 0, &[&samples::DRIVE]);
        u.app.nav.added = None;
        let seen = [0, 1, 0].map(|dsp| {
            u.wait(pause_ms);
            u.app.stopped(dsp);
            u.start_dsps();
            u.wait(10);
            u.app.use_at((GUITAR, 0)) == Use::Failing
        });
        // (the other DSP has run the sound too and is started again)
        u.wait(1_000);
        (seen, plays(&u))
    };
    assert_eq!(stops(29_000), ([false, false, true], alloc::vec![false]));
    assert_eq!(stops(31_000), ([false; 3], alloc::vec![true]));
}

#[test]
// TRLC-LINKS: REQ-FW-301
fn both_dsps_stopping_together_count_once() {
    let stops = |apart_ms: u64| {
        let mut u = Unit::new();
        store(&mut u, 0, &[&samples::DRIVE]);
        u.app.nav.added = None;
        [0, 1].map(|_| {
            u.wait(5_000);
            u.app.stopped(0);
            u.wait(apart_ms);
            u.app.stopped(1);
            u.start_dsps();
            u.app.use_at((GUITAR, 0)) == Use::Failing
        })
    };
    assert_eq!(stops(900), [false; 2]);
    assert_eq!(stops(1_100), [false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-301, REQ-FW-266
fn a_stop_with_a_suspect_does_not_count() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    stop(&mut u);
    assert!(u.message().contains("held back"), "{}", u.message());
    for _ in 0..2 {
        u.app.stopped(0);
    }
    assert!(!u.app.library.safe_start);
}

/// Stop the DSP that plays the first sound; both run again after it.
// TRLC-LINKS: REQ-FW-301
fn stop(u: &mut Unit) {
    let nodes = u.app.engine.now.route.nodes((GUITAR, 0));
    let dsp = nodes.map(|n| n.slots[0].0);
    u.app.stopped(dsp.unwrap());
    u.start_dsps();
    u.wait(10);
}

/// Three stops of a DSP, the first with another preset; the one with these sounds is in use.
// TRLC-LINKS: REQ-FW-301, REQ-FW-304
fn stopped_three_times(sounds: &[&Sample]) -> Unit {
    let mut u = Unit::new();
    store(&mut u, 1, &[sounds, &[&samples::GATE]].concat());
    store(&mut u, 0, sounds);
    u.app.nav.added = None;
    for n in [1, 0, 0] {
        u.app.load_preset(n);
        u.wait(2_000);
        stop(&mut u);
    }
    u
}

#[test]
// TRLC-LINKS: REQ-FW-304, REQ-FW-301
fn a_footswitch_turns_the_sounds_on_without_the_suspects() {
    let mut u = stopped_three_times(&[&samples::DRIVE]);
    assert!(u.message().contains("Footswitch 1"), "{}", u.message());
    assert_eq!(u.app.feet()[0].label, "Sounds on");
    u.press(Control::Fs(0));
    u.wait(500);
    assert_eq!(u.message(), "The sounds are on, without: Green Drive");
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::Held);
    u.add(GUITAR, &samples::GATE);
    assert_eq!(plays(&u), [false, true], "other sounds play");
    assert_ne!(u.app.feet()[0].label, "Sounds on");
}

#[test]
// TRLC-LINKS: REQ-FW-304
fn only_sounds_that_played_at_every_stop_are_suspects() {
    let mut u = Unit::new();
    store(&mut u, 1, &[&samples::DRIVE, &samples::GATE]);
    store(&mut u, 0, &[&samples::DRIVE]);
    u.app.nav.added = None;
    for n in [0, 1, 0] {
        u.app.load_preset(n);
        u.wait(2_000);
        stop(&mut u);
    }
    u.app.load_preset(1);
    u.wait(10);
    u.app.open(Page::Menu);
    u.choose("Turn the sounds on");
    u.wait(500);
    let held = u.app.library.items().iter();
    let held = held.filter(|i| u.app.settings.is_held(&i.id));
    let held: Vec<&str> = held.map(|i| i.title.as_str()).collect();
    assert_eq!(held, [samples::DRIVE.name]);
    u.app.open(Page::Menu);
    assert!(u.app.rows().iter().all(|r| r.title != "Turn the sounds on"));
}

#[test]
// TRLC-LINKS: REQ-FW-266
fn a_sound_that_was_allowed_again_is_the_suspect_again() {
    let mut u = stopped_three_times(&[&samples::DRIVE]);
    u.press(Control::Fs(0));
    let id = u.app.preset.parts[0][0].module.id;
    assert!(u.app.permit(&[id]));
    u.wait(500);
    assert_eq!(plays(&u), [true]);
    stop(&mut u);
    assert_eq!(u.message(), "Green Drive stopped the engine: held back");
}

#[test]
// TRLC-LINKS: REQ-FW-304, REQ-FW-265
fn the_switch_held_at_power_on_does_not_turn_the_sounds_on() {
    let after = |first: &[SwEv]| {
        let mut u = Unit::new();
        u.app.start_safely();
        first.iter().for_each(|e| u.app.footswitch(0, *e));
        assert!(u.app.library.safe_start, "{first:?}");
        u.press(Control::Fs(0));
        u.app.library.safe_start
    };
    assert!(!after(&[SwEv::Press, SwEv::Release, SwEv::Tap]));
    assert!(!after(&[SwEv::Press, SwEv::Hold, SwEv::Release]));
}

/// Function numbers of the engine for word 7 of HELLO.
const INIT: u32 = 1;
const PROCESS: u32 = 3;

/// The DSP of a sound stops and names that sound's node in function `f` when it runs again;
/// the DSP.
// TRLC-LINKS: REQ-FW-311
fn stop_in(u: &mut Unit, at: At, f: u32) -> usize {
    let (dsp, slot) = u.app.engine.now.route.nodes(at).unwrap().slots[0];
    u.app.stopped(dsp);
    u.app
        .report(dsp, (msg::HELLO, &[0, 0, 0, 0, 0, 0, 0, f << 8 | slot]));
    dsp
}

/// A stored preset with two sounds, of which none was added last; it plays when `ms` is enough.
// TRLC-LINKS: REQ-FW-311
fn two_sounds(ms: u64) -> Unit {
    let mut u = Unit::new();
    store(&mut u, 0, &[&samples::DRIVE, &samples::GATE]);
    u.app.nav.added = None;
    u.wait(ms);
    u
}

#[test]
// TRLC-LINKS: REQ-FW-311, REQ-FW-257
fn the_sound_that_a_dsp_names_is_held_back_at_once() {
    let mut u = two_sounds(500);
    stop_in(&mut u, (GUITAR, 1), PROCESS);
    assert_eq!(u.message(), "Noise Gate stopped the engine: held back");
    let t = &u.app.readings.trouble[0];
    assert_eq!((t.what, t.at), (What::Stopped, (GUITAR, 1)));
    u.wait(500);
    assert_eq!(plays(&u), [true, false]);
    // it does not count towards three stops
    for _ in 0..2 {
        stop(&mut u);
    }
    assert!(!u.app.library.safe_start);
}

#[test]
// TRLC-LINKS: REQ-FW-311, REQ-FW-266
fn a_named_sound_goes_before_the_one_added_last() {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.add(GUITAR, &samples::GATE);
    u.wait(500);
    stop_in(&mut u, (GUITAR, 0), PROCESS);
    u.wait(500);
    assert_eq!(plays(&u), [false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-311
fn a_node_that_is_no_sound_of_the_preset_is_not_named() {
    let mut u = two_sounds(500);
    u.app.stopped(0);
    let hello = [0, 0, 0, 0, 0, 0, 0, PROCESS << 8 | 63];
    u.app.report(0, (msg::HELLO, &hello));
    let told = u.app.readings.trouble.iter().map(|t| t.text.as_str());
    let told: Vec<_> = told.collect();
    assert_eq!(
        told,
        ["A processor stopped and starts again"],
        "to the editor"
    );
    u.wait(500);
    assert_eq!(plays(&u), [true, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-311, REQ-FW-309
fn a_dsp_that_did_not_stop_by_itself_names_nothing() {
    let mut u = two_sounds(500);
    let hello = [0, 0, 0, 0, 0, 0, 0, PROCESS << 8];
    u.app.report(0, (msg::HELLO, &hello));
    u.wait(500);
    assert_eq!(plays(&u), [true, true]);
}

/// While the new graph is on its way the DSP still plays the one before, whose nodes have the
/// same numbers; only the new ones are set up.
#[test]
// TRLC-LINKS: REQ-FW-311
fn before_its_graph_is_there_only_a_sound_being_set_up_is_named() {
    let named = |f: u32| {
        let mut u = two_sounds(500);
        u.app.load_preset(0);
        u.until_loaded();
        let (dsp, _) = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0];
        assert!(u.app.engine.ports[dsp].has_graph());
        stop_in(&mut u, (GUITAR, 0), f);
        u.message().contains("held back")
    };
    assert_eq!([INIT, PROCESS].map(named), [true, false]);
}

/// The unit has sent DSP `dsp` the graph of a new sound, and the DSP does not say that it plays.
// TRLC-LINKS: REQ-FW-336
fn never_live(u: &mut Unit) -> usize {
    u.add(GUITAR, &samples::DRIVE);
    let dsp = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0].0;
    u.app.reload();
    u.until_loaded();
    let mut ended = false;
    for d in [0, 1].repeat(1000) {
        let Some(m) = u.app.engine.next(d, &mut u.files).cloned() else {
            continue;
        };
        ended |= (d, m.op) == (dsp, op::GRAPH_END);
        match ended && d == dsp {
            true => u.app.engine.sent(d),
            false => crate::bench::take(&mut u.app.engine, d, &m),
        }
    }
    assert!(u.app.engine.ports[dsp].is_settling());
    dsp
}

/// Time passes; the DSPs report their load as ever.
// TRLC-LINKS: REQ-FW-336
fn pass(u: &mut Unit, ms: u64) {
    for _ in 0..ms / 100 {
        u.app.tick(u.app.now + 100_000);
        u.app.service(&mut u.files);
        for dsp in [0, 1] {
            u.app.report(dsp, (msg::LOAD, &[0, 0]));
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-336
fn a_graph_that_never_plays_stops_its_dsp() {
    let mut u = Unit::new();
    let dsp = never_live(&mut u);
    let failed = |u: &Unit| [0, 1].map(|d| u.app.has_failed(d));
    pass(&mut u, 2_900);
    assert_eq!(failed(&u), [false; 2]);
    pass(&mut u, 100);
    assert_eq!(failed(&u), [dsp == 0, dsp == 1]);
    u.app.stopped(dsp);
    u.start_dsps();
    u.wait(10);
    assert!(u.message().contains("held back"), "{}", u.message());
    assert_eq!(failed(&u), [false; 2]);
}

#[test]
// TRLC-LINKS: REQ-FW-336
fn a_pause_of_the_main_loop_is_no_graph_that_never_plays() {
    let mut u = Unit::new();
    never_live(&mut u);
    u.pass(u.app.now + 3_900_000);
    assert_eq!([0, 1].map(|d| u.app.has_failed(d)), [false; 2]);
}

#[test]
// TRLC-LINKS: REQ-FW-336
fn a_graph_that_plays_late_is_no_stop() {
    let mut u = Unit::new();
    let dsp = never_live(&mut u);
    pass(&mut u, 2_900);
    u.app.report(dsp, (msg::GRAPH_LIVE, &[0; 4]));
    pass(&mut u, 3_000);
    assert_eq!([0, 1].map(|d| u.app.has_failed(d)), [false; 2]);
}

#[test]
// TRLC-LINKS: REQ-FW-336, REQ-FW-284
fn a_preset_behind_a_graph_that_never_plays_waits_for_the_restart() {
    let mut u = Unit::new();
    store(&mut u, 5, &[&samples::GATE]);
    let dsp = never_live(&mut u);
    u.app.message = None;
    u.app.load_preset(5);
    pass(&mut u, 3_000);
    assert_eq!(u.message(), "", "nothing plays that could go on");
    u.app.stopped(dsp);
    u.start_dsps();
    u.until_loaded();
    assert_eq!((u.app.preset_index, plays(&u)), (5, alloc::vec![true]));
}

#[test]
// TRLC-LINKS: REQ-FW-257, REQ-FW-336
fn a_sound_that_does_not_get_ready_is_named_before_its_graph_plays() {
    let mut u = Unit::new();
    let dsp = never_live(&mut u);
    let slot = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0].1;
    u.fault((dsp, slot), 4);
    u.app.report(dsp, (msg::GRAPH_LIVE, &[0; 4]));
    assert_eq!(u.message(), "Green Drive did not get ready: bypassed");
    assert_eq!(u.app.readings.faults, [(GUITAR, 0)]);
}

#[test]
// TRLC-LINKS: REQ-FW-257, REQ-FW-302
fn a_sound_of_the_graph_before_is_not_mistaken_for_one_of_the_next() {
    let mut u = Unit::new();
    store(&mut u, 5, &[&samples::GATE]);
    let dsp = never_live(&mut u);
    let slot = u.app.engine.now.route.nodes((GUITAR, 0)).unwrap().slots[0].1;
    u.app.message = None;
    u.app.load_preset(5);
    u.until_loaded();
    u.fault((dsp, slot), 4);
    assert_eq!((u.message(), u.app.readings.faults.len()), ("".into(), 0));
}

/// DSP `dsp` takes a message, but refuses the end of a graph, which is told. Behind the refusal
/// it says that the graph plays, as some engines do.
// TRLC-LINKS: REQ-FW-337
fn refuse_end(u: &mut Unit, dsp: usize, m: &wire::Msg) -> usize {
    if m.op != op::GRAPH_END {
        crate::bench::take(&mut u.app.engine, dsp, m);
        return 0;
    }
    u.app.engine.sent(dsp);
    u.app.report(dsp, (msg::ACK, &[0, op::GRAPH_END as u32, 1]));
    u.app.report(dsp, (msg::GRAPH_LIVE, &[0; 4]));
    1
}

/// Time passes in which DSP `dsp` refuses the end of each graph; how many graphs it got.
// TRLC-LINKS: REQ-FW-337
fn refuse(u: &mut Unit, dsp: usize) -> usize {
    refuse_most(u, dsp, usize::MAX)
}

/// The same until it got `most` graphs.
// TRLC-LINKS: REQ-FW-337
fn refuse_most(u: &mut Unit, dsp: usize, most: usize) -> usize {
    let mut graphs = 0;
    for _ in 0..2000 {
        u.app.tick(u.app.now + 100);
        u.app.service(&mut u.files);
        if let Some(m) = u.app.engine.next(dsp, &mut u.files).cloned() {
            graphs += refuse_end(u, dsp, &m);
        }
        if let Some(m) = u.app.engine.next(1 - dsp, &mut u.files).cloned() {
            crate::bench::take(&mut u.app.engine, 1 - dsp, &m);
        }
        if graphs == most {
            break;
        }
    }
    graphs
}

/// A preset with a drive plays, and DSP `dsp` has just refused its graph.
// TRLC-LINKS: REQ-FW-337
fn refused_once(dsp: usize) -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(10);
    u.app.message = None;
    u.app.report(dsp, (msg::ACK, &[0, op::GRAPH_END as u32, 1]));
    u
}

#[test]
// TRLC-LINKS: REQ-FW-337
fn a_graph_refused_once_is_sent_again() {
    for dsp in [0, 1] {
        let mut u = refused_once(dsp);
        assert!(!u.app.engine.has_changed(dsp), "nothing plays there");
        let msgs = u.wait(100);
        let ends = msgs.map(|m| m.iter().filter(|m| m.op == op::GRAPH_END).count());
        assert_eq!((ends, u.app.has_failed(dsp)), ([1; 2], false));
        // it plays: a refusal much later is the first again
        u.app.report(dsp, (msg::ACK, &[0, op::GRAPH_END as u32, 1]));
        assert_eq!((u.app.has_failed(dsp), u.message()), (false, "".into()));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-337, REQ-FW-301
fn a_dsp_that_always_refuses_is_started_again() {
    for dsp in [0, 1] {
        let mut u = refused_once(dsp);
        assert_eq!(refuse(&mut u, dsp), 1, "one more try");
        assert_eq!(
            [u.app.has_failed(dsp), u.app.has_failed(1 - dsp)],
            [true, false]
        );
        u.app.stopped(dsp);
        assert!(!u.app.has_failed(dsp));
        u.start_dsps();
        u.wait(10);
        assert_eq!(u.message(), "A processor stopped and starts again");
        assert_eq!(plays(&u), [true], "no sound is held back");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-337
fn one_refusal_for_each_of_two_presets_is_no_second_one() {
    let mut u = refused_once(0);
    u.app.load_preset(5);
    assert_eq!(refuse_most(&mut u, 0, 1), 1);
    assert!(!u.app.has_failed(0));
    assert_eq!(refuse_most(&mut u, 0, 1), 1);
    assert!(u.app.has_failed(0));
}

#[test]
// TRLC-LINKS: REQ-FW-337
fn after_a_start_a_refused_graph_is_sent_once_more_again() {
    let mut u = refused_once(0);
    assert_eq!(refuse(&mut u, 0), 1);
    u.app.stopped(0);
    u.start_dsps();
    assert_eq!(refuse(&mut u, 0), 2);
}
