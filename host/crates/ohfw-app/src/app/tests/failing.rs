// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A preset that never gets to play, and DSPs that play nothing at all.
use super::loading::{plays, store};
use super::*;
use crate::library::Use;
use alloc::{format, vec};

const FAILS: &str = "'Loud' keeps failing and plays without effects";

/// DSP 1 stops with the graph it has, and runs again.
// TRLC-LINKS: REQ-FW-338
fn fail(u: &mut Unit) {
    u.app.stopped(0);
    u.start_dsps();
    u.wait(10);
}

/// Preset 0 "Loud" with a drive and preset 1 with a gate are stored; 0 is in use.
// TRLC-LINKS: REQ-FW-338
fn two_presets() -> Unit {
    let mut u = Unit::new();
    store(&mut u, 1, &[&samples::GATE]);
    store(&mut u, 0, &[&samples::DRIVE]);
    u.app.preset.name = "Loud".into();
    u.app.save_preset(0);
    u.app.nav.added = None;
    u.wait(10);
    u
}

/// "Loud" has failed three times.
// TRLC-LINKS: REQ-FW-338
fn failed() -> Unit {
    let mut u = two_presets();
    for left in [2, 1, 0] {
        assert_eq!(plays(&u), [true], "{left} more");
        fail(&mut u);
    }
    u
}

#[test]
// TRLC-LINKS: REQ-FW-338, REQ-FW-349
fn a_preset_that_fails_three_times_plays_without_its_sounds() {
    let mut u = failed();
    assert_eq!(u.message(), format!("{FAILS}: footswitch 1 tries again"));
    assert_eq!((plays(&u), u.app.library.safe_start), (vec![false], false));
    u.app.load_preset(1);
    u.wait(100);
    assert_eq!(plays(&u), [true], "another preset has its sounds");
    u.app.load_preset(0);
    u.wait(100);
    assert_eq!(plays(&u), [false], "it is not forgotten");
    u.add(GUITAR, &samples::GATE);
    assert_eq!(
        plays(&u),
        [true, true],
        "with other sounds it is another one"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-338
fn the_footswitch_tries_a_failing_preset_once_more() {
    let mut u = failed();
    assert_eq!(u.app.feet()[0].label, "Try again");
    u.press(Control::Fs(0));
    u.wait(100);
    assert_eq!((plays(&u), u.app.preset_index), (vec![true], 0));
    fail(&mut u);
    assert_eq!((u.message(), plays(&u)), (FAILS.into(), vec![false]));
    assert_ne!(u.app.feet()[0].label, "Try again");
    u.press(Control::Fs(0));
    u.wait(10);
    assert_eq!(plays(&u), [false], "no third try");
}

#[test]
// TRLC-LINKS: REQ-FW-338
fn without_the_message_the_footswitch_does_its_usual_work() {
    let mut u = failed();
    u.wait(10_000);
    assert_eq!(u.message(), "");
    assert_ne!(u.app.feet()[0].label, "Try again");
    u.press(Control::Fs(0));
    u.wait(10);
    assert_eq!(plays(&u), [false]);
    u.app.load_preset(0);
    u.app.open(Page::Menu);
    u.choose("Try the effects again");
    u.wait(10);
    assert_eq!(plays(&u), [true], "the menu still offers it");
    u.app.open(Page::Menu);
    let rows = u.app.rows();
    assert!(rows.iter().all(|r| r.title != "Try the effects again"));
}

#[test]
// TRLC-LINKS: REQ-FW-338
fn another_message_takes_the_offer_of_the_footswitch_away() {
    let mut u = failed();
    u.app.toast("Saved");
    assert_ne!(u.app.feet()[0].label, "Try again");
}

#[test]
// TRLC-LINKS: REQ-FW-338, REQ-FW-093
fn after_a_new_start_a_failing_preset_is_tried_once() {
    let settings = failed().app.settings.clone();
    let mut u = two_presets();
    u.app.settings = settings;
    assert_eq!(plays(&u), [true]);
    fail(&mut u);
    assert_eq!(u.app.use_at((GUITAR, 0)), Use::Failing);
}

#[test]
// TRLC-LINKS: REQ-FW-338, REQ-FW-301
fn stops_of_several_presets_are_not_put_on_one_of_them() {
    let mut u = two_presets();
    store(&mut u, 2, &[&samples::DRIVE, &samples::GATE]);
    u.app.nav.added = None;
    // the stop comes when the next preset is chosen already and not in the DSPs yet
    for n in [0, 1, 2] {
        u.app.load_preset(n);
        u.wait(10);
        u.app.load_preset((n + 1) % 3);
        fail(&mut u);
    }
    assert!(u.app.settings.failing.is_empty());
    assert!(u.app.library.safe_start, "{}", u.message());
}

#[test]
// TRLC-LINKS: REQ-FW-338
fn a_stop_belongs_to_the_preset_that_the_dsps_have() {
    let mut u = two_presets();
    for _ in 0..3 {
        u.app.load_preset(0);
        u.wait(10);
        u.app.load_preset(1);
        fail(&mut u);
    }
    assert_eq!(u.message(), format!("{FAILS}: footswitch 1 tries again"));
    assert_eq!(plays(&u), [true], "the preset in use has its sounds");
    assert_ne!(u.app.feet()[0].label, "Try again", "it is not in use");
}

#[test]
// TRLC-LINKS: REQ-FW-339
fn dsps_that_play_nothing_at_all_are_not_started_for_ever() {
    let mut u = failed();
    fail(&mut u);
    let text =
        "Sound processor 1 does not answer, no sound is possible: switch the unit off and on";
    assert_eq!(u.message(), text);
    let graphs = |u: &mut Unit| {
        let msgs = u.wait(5_000);
        msgs[0].iter().filter(|m| m.op == op::GRAPH_END).count()
    };
    assert_eq!(graphs(&mut u), 0, "it gets no graph");
    u.app.load_preset(1);
    assert_eq!(graphs(&mut u), 1, "the player tries once more");
}

/// DSP `dsp` stops, and runs again if the unit starts it. Whether it does.
// TRLC-LINKS: REQ-FW-339
fn starts_again(u: &mut Unit, dsp: usize) -> bool {
    u.app.stopped(dsp);
    let may_start = u.app.may_start(dsp);
    if may_start {
        u.app.report(dsp, (msg::HELLO, &[0; 8]));
    }
    u.wait(2_000);
    may_start
}

#[test]
// TRLC-LINKS: REQ-FW-339
fn a_dsp_that_was_given_up_is_held_when_it_stops_again() {
    let mut u = Unit::new();
    u.app.load_preset(5);
    u.wait(10);
    let starts = |u: &mut Unit| (0..9).take_while(|_| starts_again(u, 0)).count();
    assert_eq!(starts(&mut u), 2);
    assert!(u.message().contains("1 does not answer"));
    u.wait(120_000);
    assert_eq!([0, 1].map(|d| u.app.may_start(d)), [false, true]);
    u.app.load_preset(6);
    assert!(u.app.may_start(0), "the player tries once more");
    u.start_dsps();
    assert_eq!(starts(&mut u), 1, "a stop before it plays is enough");
    assert!(!starts_again(&mut u, 1), "the other one is held as well");
}

#[test]
// TRLC-LINKS: REQ-FW-339
fn one_stop_without_sounds_is_no_reason_to_give_up() {
    let after = |pause_ms: u64| {
        let mut u = Unit::new();
        u.app.load_preset(5);
        u.wait(10);
        fail(&mut u);
        u.wait(pause_ms);
        fail(&mut u);
        u.message()
    };
    assert_eq!(after(61_000), "A processor stopped and starts again");
    assert!(after(50_000).contains("does not answer"));
}
