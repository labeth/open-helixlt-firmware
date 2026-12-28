// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the unit does while the guard holds the output down: the mark LIMIT.
use super::guard::{answer, guard, playing, sent, FIRST, HOLDS, SECOND};
use super::*;
use crate::engine::wire::{buf, msg};

/// The sum of all parts has this peak.
// TRLC-LINKS: REQ-FW-335
fn peak(u: &mut Unit, peak: f32) {
    let [p, rms] = [peak, 0.1].map(f32::to_bits);
    u.app.report(
        1,
        (msg::METERS, &[2, buf::BUS[0], 0, 0, buf::BUS[1], p, rms]),
    );
}

#[test]
// TRLC-LINKS: REQ-FW-335
fn an_output_that_is_limited_is_marked() {
    let mut u = playing();
    let marks = |u: &Unit| {
        let words = words::words(&u.app).join("\n");
        words.matches("LIMIT").count()
    };
    peak(&mut u, 100.0);
    assert_eq!(marks(&u), 0, "the guard does not hold");
    guard(&mut u, HOLDS);
    u.wait(10);
    answer(&mut u, &[(FIRST, 1.0, 1.0), (SECOND, 9.0, 9.0)]);
    u.wait(10);
    peak(&mut u, 1.89);
    assert_eq!(marks(&u), 0, "less than 6 dB");
    peak(&mut u, 1.91);
    assert_eq!((marks(&u), u.app.limits()), (2, Some(SECOND)));
    u.wait(990);
    assert_eq!(marks(&u), 2);
    u.app.take_out();
    u.wait(10);
    assert!(u.app.take_out().redraw);
    assert_eq!((marks(&u), u.app.limits()), (0, None));
}

#[test]
// TRLC-LINKS: REQ-FW-335
fn the_mark_is_drawn_when_it_changes_and_not_with_every_peak() {
    let mut u = playing();
    guard(&mut u, HOLDS);
    let mut drawn = |act: &dyn Fn(&mut Unit)| {
        u.app.take_out();
        act(&mut u);
        u.app.take_out().redraw
    };
    let loudest = |at: At| {
        move |u: &mut Unit| {
            peak(u, 9.0);
            u.wait(510);
            answer(u, &[(at, 9.0, 9.0)]);
            u.wait(10);
        }
    };
    let seen = [
        drawn(&|u| peak(u, 9.0)),
        drawn(&|u| peak(u, 9.0)),
        drawn(&loudest(SECOND)),
        drawn(&loudest(SECOND)),
        drawn(&loudest(FIRST)),
        drawn(&|u| drop(u.wait(470))),
        drawn(&|u| drop(u.wait(20))),
    ];
    assert_eq!(seen, [true, false, true, false, true, false, true]);
}

/// The level of the guitar, 1 = full scale.
// TRLC-LINKS: REQ-FW-499
fn guitar(u: &mut Unit, rms: f32) {
    let words = [1, buf::GUITAR, 0.9f32.to_bits(), rms.to_bits()];
    u.app.report(0, (msg::METERS, &words));
}

/// Whether the unit bypasses the second sound, and only this one, within 20 s in which it becomes louder by
/// 1 dB a second. `also` happens before each of the readings, which come twice a second.
// TRLC-LINKS: REQ-FW-499
fn is_bypassed(u: &mut Unit, mut also: impl FnMut(&mut Unit, i32)) -> bool {
    guard(u, HOLDS);
    u.wait(10);
    for n in 0..40 {
        also(u, n);
        let level = |db: f32| 10f32.powf(db / 20.0);
        let grown = level(30.0 + n as f32 / 2.0);
        answer(u, &[(FIRST, 5.0, 5.0), (SECOND, grown, grown)]);
        u.wait(500);
    }
    let on = [FIRST, SECOND].map(|at| u.app.is_heard(at));
    assert!(on[0], "the sound before it plays on");
    !on[1]
}

#[test]
// TRLC-LINKS: REQ-FW-499
fn a_sound_that_grows_by_itself_is_bypassed() {
    assert!(is_bypassed(&mut playing(), |_, _| {}));
}

#[test]
// TRLC-LINKS: REQ-FW-330, REQ-FW-499
fn the_rest_is_back_at_once_after_a_sound_that_grew() {
    let mut u = playing();
    guard(&mut u, HOLDS);
    u.wait(10);
    for n in 0..60 {
        let level = 10f32.powf(1.5 + n as f32 / 40.0);
        answer(&mut u, &[(SECOND, level, level)]);
        let opened = sent(&mut u, 100).0;
        assert_eq!(opened == 1, !u.app.is_heard(SECOND), "reading {n}");
        if opened == 1 {
            return;
        }
        u.wait(400);
    }
    panic!("the sound was not bypassed");
}

#[test]
// TRLC-LINKS: REQ-FW-499
fn a_sound_that_holds_its_level_is_not_watched() {
    let hold = |u: &mut Unit, held| {
        let n = u.app.engine.now.route.nodes_mut(SECOND);
        n.unwrap().held = held;
    };
    assert!(!is_bypassed(&mut playing(), |u, _| hold(u, 2)));
    // the switch was on for a moment: what was before it does not count
    let once = |u: &mut Unit, n| hold(u, (n == 20).into());
    assert!(!is_bypassed(&mut playing(), once));
}

/// Two sounds that grow alike, one behind the other, with the levels that were measured: the one that is
/// bypassed first, when the switch of the first one is set to `held`.
// TRLC-LINKS: REQ-FW-499
fn first_bypassed(held: u64) -> Option<At> {
    let mut u = playing();
    guard(&mut u, HOLDS);
    u.wait(10);
    let lines = include_str!("growth-chain.txt").lines();
    for line in lines.filter(|l| !l.starts_with('#')) {
        let level = |db: &str| 10f32.powf(db.trim().parse::<f32>().unwrap() / 20.0);
        let [into, first, second] = line.split(',').map(level).collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        u.app.engine.now.route.nodes_mut(FIRST).unwrap().held = held;
        guitar(&mut u, into);
        answer(&mut u, &[(FIRST, first, first), (SECOND, second, second)]);
        u.wait(500);
        if let Some(at) = [FIRST, SECOND].into_iter().find(|at| !u.app.is_heard(*at)) {
            return Some(at);
        }
    }
    None
}

#[test]
// TRLC-LINKS: REQ-FW-499
fn of_two_sounds_that_grow_alike_the_one_that_is_held_stays() {
    assert_eq!([0, 2].map(first_bypassed), [Some(FIRST), Some(SECOND)]);
}

#[test]
// TRLC-LINKS: REQ-FW-499
fn growth_counts_only_while_the_guard_holds() {
    let mut opens = |u: &mut Unit, n| {
        if n == 20 {
            guard(u, 0);
            guard(u, HOLDS);
            u.wait(10);
        }
    };
    assert!(!is_bypassed(&mut playing(), &mut opens));
}

#[test]
// TRLC-LINKS: REQ-FW-499
fn a_guitar_that_becomes_louder_is_no_growth() {
    let first_grows = |rises: bool| {
        let mut u = playing();
        guard(&mut u, HOLDS);
        u.wait(10);
        for n in 0..40 {
            let level = 10f32.powf(n as f32 / 40.0);
            guitar(&mut u, if rises { 0.01 * level } else { 0.01 });
            answer(&mut u, &[(FIRST, 30.0 * level, 30.0 * level)]);
            u.wait(500);
        }
        !u.app.is_heard(FIRST)
    };
    assert_eq!([true, false].map(first_grows), [false, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-499
fn a_switch_that_holds_a_level_is_known() {
    let file = fixture::file(&fixture::module(&samples::DELAY));
    // the second entry of 20 bytes becomes a switch with the flag: least, most, first value, step, flags
    let flags = f32::from_bits(ohfw_screen::ui::F_INT | ohfw_screen::ui::F_HOLD);
    let words = [0.0, 1.0, 0.0, 1.0, flags].map(f32::to_le_bytes);
    let file = fixture::changed(&file, b"PARM", |b| {
        b[20..40].copy_from_slice(words.as_flattened())
    });
    let mut files = MemFiles::default();
    files.add(crate::files::Kind::Module, &file);
    let mut u = Unit::with(files);
    u.add(GUITAR, &samples::DELAY);
    let held = |u: &Unit| u.app.engine.now.route.nodes(FIRST).unwrap().held;
    for (param, value, want) in [
        (1, 0.0, 0),
        (0, 1.0, 0),
        (1, 1.0, 2),
        (0, 1.0, 2),
        (1, 0.0, 0),
    ] {
        u.app.engine.move_param(FIRST, (param, value));
        assert_eq!(held(&u), want, "{param} {value}");
    }
    // a preset in which it is on already
    let max = u.app.open_at(FIRST).unwrap().params[1].max;
    u.app.set_param(FIRST, 1, max);
    u.app.reload();
    u.wait(500);
    assert_eq!(held(&u), 2);
}
