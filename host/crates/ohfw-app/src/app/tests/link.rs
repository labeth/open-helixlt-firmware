// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use super::*;
use crate::app::reports::What;

/// Blocks in a period of the load report.
const PERIOD: u32 = 375;

/// DSP 2 reports in `missed` how many blocks it has missed since its start, a report each;
/// whether it has to be started again after each of them.
// TRLC-LINKS: REQ-FW-309
fn reports(u: &mut Unit, missed: &[u32]) -> Vec<bool> {
    // both counts of a DSP go on from its start
    let mut blocks = u.app.readings.link.seen.1;
    let report = |m: &u32| {
        blocks += PERIOD;
        u.app.report(1, (msg::LOAD, &[0, 0, 0, blocks, 0, 0, *m]));
        assert!(!u.app.is_cut_off(0), "DSP 1 receives nothing over the link");
        u.app.is_cut_off(1)
    };
    missed.iter().map(report).collect()
}

/// A preset with a sound that was just added plays.
// TRLC-LINKS: REQ-FW-309
fn playing() -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(500);
    // DSP 1 did not play all through the first period
    assert_eq!(reports(&mut u, &[0]), [false]);
    u.app.message = None;
    u
}

#[test]
// TRLC-LINKS: REQ-FW-309
fn a_link_is_broken_when_most_blocks_are_missing_twice() {
    let cases: [(&str, &[u32], &[bool]); 5] = [
        ("all", &[375, 750], &[false, true]),
        ("more than half", &[188, 376], &[false, true]),
        ("half", &[187, 374, 561], &[false; 3]),
        ("not in a row", &[375, 375, 750, 750], &[false; 4]),
        ("long ago", &[9000, 9000, 9000], &[false; 3]),
    ];
    for (name, missed, broken) in cases {
        assert_eq!(reports(&mut playing(), missed), broken, "{name}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-309
fn blocks_missed_while_dsp_1_is_down_do_not_count() {
    let mut u = playing();
    u.app.stopped(0);
    assert_eq!(reports(&mut u, &[375, 750, 1125]), [false; 3]);
    u.start_dsps();
    assert_eq!(reports(&mut u, &[1500, 1875]), [false; 2], "no graph yet");
    u.wait(500);
    let missed = [2250, 2625, 3000];
    assert_eq!(reports(&mut u, &missed), [false, false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-309
fn starts_of_dsp_1_between_the_reports_do_not_count() {
    let mut u = playing();
    for n in 1..=4 {
        u.app.stopped(0);
        u.start_dsps();
        u.wait(200);
        assert_eq!(reports(&mut u, &[n * PERIOD]), [false]);
    }
}

/// DSP 1 starts once, and its graph plays `load` ms after its hello; the first report comes after `first`
/// ms. Whether the link is taken for broken.
// TRLC-LINKS: REQ-FW-309
fn one_start_breaks_the_link(load: u32, first: u32) -> bool {
    let mut u = playing();
    u.app.stopped(0);
    u.app.readings.link.seen.0 = 1000 - (250 - first) * 3 / 2;
    u.app.engine.started(0);
    let mut report = |now: u32| {
        u.app.link_sender(0, now >= load);
        reports(&mut u, &[1000 + now.min(load) * 3 / 2])[0]
    };
    (first..1500).step_by(250).any(&mut report)
}

#[test]
// TRLC-LINKS: REQ-FW-309
fn one_start_of_dsp_1_is_no_broken_link_at_any_moment_of_the_report() {
    let moments = |load| (0..250).step_by(25).map(move |first| (load, first));
    for (load, first) in [22, 187, 500].into_iter().flat_map(moments) {
        let broken = one_start_breaks_the_link(load, first);
        assert!(!broken, "plays after {load} ms, report after {first} ms");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-309, REQ-FW-339
fn a_link_without_a_dsp_1_that_plays_is_not_broken() {
    let mut u = playing();
    u.app.stopped(0);
    u.app.cease(0);
    let text = u.message();
    u.start_dsps();
    u.wait(500);
    assert_eq!(reports(&mut u, &[375, 750, 1125]), [false; 3]);
    assert_eq!(u.message(), text);
}

#[test]
// TRLC-LINKS: REQ-FW-309, REQ-FW-257
fn a_start_for_the_link_holds_no_sound_back() {
    let mut u = playing();
    for _ in 0..4 {
        reports(&mut u, &[375, 750]);
        u.app.stopped(1);
        assert_eq!(
            u.message(),
            "The sound processors lost each other: one starts again"
        );
        u.start_dsps();
        u.wait(500);
    }
    assert!(!u.app.library.safe_start);
    assert_eq!(loading::plays(&u), [true]);
    let whats: Vec<What> = u.app.readings.trouble.iter().map(|t| t.what).collect();
    assert_eq!(whats, [What::Stopped; 4]);
}

#[test]
// TRLC-LINKS: REQ-FW-309, REQ-FW-310
fn a_link_that_stays_broken_is_told_after_five_starts() {
    let mut u = playing();
    let start = |u: &mut Unit| {
        u.app.stopped(1);
        u.start_dsps();
        u.app.message = None;
    };
    for _ in 0..5 {
        assert_eq!(reports(&mut u, &[375, 750]), [false, true]);
        start(&mut u);
    }
    assert_eq!(reports(&mut u, &[375, 750]), [false; 2]);
    let text = "The sound processors do not reach each other: no guitar";
    assert_eq!(u.message(), text);
    u.app.message = None;
    assert_eq!(reports(&mut u, &[1125]), [false]);
    assert_eq!(u.message(), "", "told once");
    // blocks come: the next break is mended again
    let seen = reports(&mut u, &[1125, 1500, 1875]);
    assert_eq!(seen, [false, false, true]);
}
