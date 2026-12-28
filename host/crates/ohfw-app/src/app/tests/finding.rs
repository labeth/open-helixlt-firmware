// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The player shows the unit which input is a pedal.
use super::*;
use crate::app::pedals::Input;

type Raw = [u16; 3];

/// The page of the pedals of a unit whose inputs stand at `raw`; the search for knob `knob` begins.
// TRLC-LINKS: REQ-FW-391
fn searching(knob: usize, raw: Raw) -> Unit {
    let mut u = Unit::new();
    u.app.open(Page::Pedals);
    u.app.read_inputs(raw);
    u.app.nav.list = knob;
    u.press(Control::JoyPush);
    u
}

/// `n` readings of the same.
// TRLC-LINKS: REQ-FW-391
fn hold(u: &mut Unit, raw: Raw, n: usize) {
    (0..n).for_each(|_| u.app.read_inputs(raw));
}

/// Input `c` goes from where it stands to `to` in 20 steps and stays there.
// TRLC-LINKS: REQ-FW-391
fn sweep(u: &mut Unit, mut raw: Raw, (c, to): (usize, u16)) -> Raw {
    let from = i32::from(raw[c]);
    for step in 1..=20 {
        raw[c] = (from + (i32::from(to) - from) * step / 20) as u16;
        u.app.read_inputs(raw);
    }
    hold(u, raw, 45);
    raw
}

// TRLC-LINKS: REQ-FW-391
fn input(channel: u8, heel: u16, toe: u16) -> Option<Input> {
    Some(Input { channel, heel, toe })
}

#[test]
// TRLC-LINKS: REQ-FW-391
fn the_input_that_moves_is_the_pedal() {
    for (c, heel, toe) in [(0, 40, 980), (1, 900, 100), (2, 0, 1023)] {
        let mut raw = [500, 500, 500];
        raw[c] = heel;
        let mut u = searching(0, raw);
        hold(&mut u, raw, 50);
        sweep(&mut u, raw, (c, toe));
        let want = [input(c as u8, heel, toe), None, None];
        assert_eq!(u.app.settings.knobs, want, "{}", u.message());
        assert_eq!(u.message(), alloc::format!("Found at input {}", c + 1));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-391
fn the_page_says_what_to_do() {
    let mut u = searching(0, [10, 20, 30]);
    let says = |u: &Unit| u.app.rows()[0].detail.clone();
    assert_eq!(says(&u), "Do not touch it for a moment");
    hold(&mut u, [10, 20, 30], 49);
    assert_eq!(says(&u), "Do not touch it for a moment");
    hold(&mut u, [10, 20, 30], 1);
    assert_eq!(
        says(&u),
        "Now move it slowly from heel to toe, and leave it there"
    );
    assert_eq!(u.app.rows()[4].value, "10 / 20 / 30");
    let raw = sweep(&mut u, [10, 20, 30], (1, 800));
    assert_eq!((says(&u), raw[1]), ("The pedal of the unit".into(), 800));
    assert_eq!(u.app.rows()[0].value, "Input 2");
}

const REST: Raw = [500; 3];

/// What the inputs do in a search that finds nothing, and what is said.
type Try = (fn(&mut Unit), &'static str);
const TRIES: [Try; 6] = [
    (
        |u| hold(u, REST, 1_050),
        "Nothing moved: the pedal was not found",
    ),
    (
        // it jumps while the pedal is to be moved
        |u| {
            hold(u, REST, 50);
            hold(u, [500, 900, 500], 45);
        },
        "An input jumps without being touched: it is not used",
    ),
    (
        // it wanders while nothing is to be touched
        |u| {
            let raw = sweep(u, REST, (1, 560));
            sweep(u, raw, (1, 1_000));
        },
        "An input jumps without being touched: it is not used",
    ),
    (
        |u| {
            hold(u, REST, 50);
            for n in 1..=40 {
                u.app.read_inputs([500 + 10 * n, 500 - 10 * n, 500]);
            }
            hold(u, [900, 100, 500], 45);
        },
        "Two inputs moved: move only one pedal",
    ),
    (
        |u| {
            hold(u, REST, 50);
            (1..=40).for_each(|n| u.app.read_inputs([500 + 10 * n, 500, 500]));
            sweep(u, [900, 500, 500], (0, 600));
        },
        "Leave it at the other end: try again",
    ),
    (
        |u| {
            hold(u, REST, 50);
            sweep(u, REST, (0, 780));
            hold(u, REST, 1_000);
        },
        "Nothing moved: the pedal was not found",
    ),
];

#[test]
// TRLC-LINKS: REQ-FW-391, REQ-FW-392
fn what_is_no_pedal_is_refused_with_a_reason() {
    for (moves, why) in TRIES {
        let mut u = searching(0, REST);
        moves(&mut u);
        assert_eq!((u.message(), u.app.settings.knobs), (why.into(), [None; 3]));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-391, REQ-FW-392
fn a_restless_input_does_not_hide_the_pedal() {
    let mut u = searching(0, [500; 3]);
    let noise = |n: u16| if n.is_multiple_of(2) { 100 } else { 900 };
    (0..50).for_each(|n| u.app.read_inputs([500, noise(n), 500]));
    for n in 0..100 {
        u.app.read_inputs([500 + 10 * n.min(40), noise(n), 500]);
    }
    assert_eq!(u.app.settings.knobs[0], input(0, 500, 900));
}

#[test]
// TRLC-LINKS: REQ-FW-391
fn an_input_belongs_to_one_pedal_until_it_is_forgotten() {
    let mut u = searching(1, [0; 3]);
    u.app.settings.knobs[0] = input(1, 0, 1_000);
    hold(&mut u, [0; 3], 50);
    sweep(&mut u, [0; 3], (1, 1_000));
    assert!(u
        .message()
        .starts_with("This is the input of another pedal"));
    assert_eq!(u.app.settings.knobs, [input(1, 0, 1_000), None, None]);
    u.choose("Forget them");
    assert_eq!(u.app.settings.knobs, [None; 3]);
    assert_eq!(u.app.rows().len(), 5, "nothing is left to forget");
}

#[test]
// TRLC-LINKS: REQ-FW-391
fn a_search_ends_with_its_page() {
    let mut u = searching(0, [0; 3]);
    hold(&mut u, [0; 3], 50);
    u.press(Control::Home);
    sweep(&mut u, [0; 3], (0, 1_000));
    u.app.open(Page::Pedals);
    sweep(&mut u, [1_000, 0, 0], (0, 0));
    assert_eq!(u.app.settings.knobs, [None; 3]);
}

/// A unit whose first pedal is input 3, wired the other way round, and moves a level.
// TRLC-LINKS: REQ-FW-065
fn found(knob: usize) -> Unit {
    let mut u = Unit::new();
    u.add(GUITAR, &samples::DRIVE);
    u.wait(100);
    u.app.settings.knobs[knob] = input(2, 1_000, 0);
    u.app.preset.pedals[0].target = PedalTarget::KeysMod;
    u.app.preset.pedals[1].target = PedalTarget::KeysMod;
    u
}

#[test]
// TRLC-LINKS: REQ-FW-065, REQ-FW-391
fn a_pedal_that_was_found_moves_what_it_has() {
    let mut u = found(0);
    let mut at = |raw| {
        u.app.read_inputs(raw);
        (u.app.pedal[0].unwrap() * 100.0) as i32
    };
    let places = [1_000, 951, 500, 49, 0].map(|r| at([1_023, 0, r]));
    assert_eq!(places, [0, 0, 50, 100, 100]);
    // nothing that was not found moves anything
    let mut u = Unit::new();
    hold(&mut u, [1_023, 700, 300], 5);
    assert_eq!(u.app.pedal, [None; 2]);
}

#[test]
// TRLC-LINKS: REQ-FW-390
fn the_pedal_in_the_jack_rests_while_an_amplifier_is_there() {
    let mut u = found(1);
    u.app.settings.has_amp = true;
    hold(&mut u, [0; 3], 2);
    assert_eq!(u.app.pedal[1], None);
    u.app.open(Page::Pedals);
    u.choose("Find pedal 2");
    assert_eq!(u.message(), "The EXT AMP jack is set to an amplifier");
    u.choose("EXT AMP jack");
    hold(&mut u, [0; 3], 2);
    assert_eq!(u.app.pedal[1], Some(1.0));
}

/// The volume after each place of the knob: 0 is its loud end, 1000 its quiet one.
// TRLC-LINKS: REQ-FW-394
fn volumes<const N: usize>(u: &mut Unit, places: [u16; N]) -> [i8; N] {
    places.map(|raw| {
        u.app.read_inputs([0, 0, raw]);
        u.app.volume()
    })
}

#[test]
// TRLC-LINKS: REQ-FW-394, REQ-FW-396
fn a_volume_knob_takes_hold_when_it_comes_by_the_volume() {
    let mut u = found(2);
    u.app.set_volume(-30);
    // a start is as loud as the unit was, and full level begins at -30 dB, although the knob stands at 0 dB
    let ways = [[5, 100, 300, 510, 400], [990, 900, 700, 490, 600]];
    for (way, end) in ways.into_iter().zip([-23, -36]) {
        u.app.set_full(true);
        let [held @ .., _, last] = volumes(&mut u, way);
        assert_eq!((held, last), ([-30; 3], end), "{way:?}");
        u.app.set_volume(-30);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-394
fn a_volume_knob_below_the_volume_can_always_turn_it_down() {
    let mut u = found(2);
    u.app.set_volume(-5);
    // it stands at -30 dB; noise does nothing, nor does a turn up that stays below
    assert_eq!(volumes(&mut u, [500, 510, 497, 480]), [-5; 4]);
    assert_eq!(volumes(&mut u, [500, 560, 400]), [-5, -34, -23]);
}

#[test]
// TRLC-LINKS: REQ-FW-394
fn the_menu_takes_the_volume_from_the_knob() {
    let mut u = found(2);
    assert_eq!(volumes(&mut u, [0, 150, 120]), [0, -6, -4]);
    u.app.turn_volume((0, -46));
    assert_eq!(volumes(&mut u, [125, 117, 150, 100]), [-50; 4]);
}

#[test]
// TRLC-LINKS: REQ-FW-394
fn the_volume_of_the_knob_is_stored_when_it_is_still() {
    let mut u = found(2);
    let stored = |u: &mut Unit| {
        let b = u.app.persist.load(0).unwrap_or_default();
        crate::format::decode_settings(&b).unwrap().volume
    };
    u.app.save_settings();
    volumes(&mut u, [0, 700]);
    u.wait(500);
    volumes(&mut u, [600]);
    u.wait(990);
    assert_eq!(stored(&mut u), Some(0), "it may still move");
    u.wait(20);
    assert_eq!(stored(&mut u), Some(-36));
}

#[test]
// TRLC-LINKS: REQ-FW-391
fn a_foot_may_be_as_slow_as_it_likes() {
    for step in 1..=3 {
        let mut u = searching(0, [100, 500, 500]);
        hold(&mut u, [100, 500, 500], 50);
        let way = (100..=700).step_by(step);
        way.for_each(|at| u.app.read_inputs([at, 500, 500]));
        assert_eq!(u.app.settings.knobs[0], None, "{step} counts a reading");
        hold(&mut u, [700, 500, 500], 45);
        assert_eq!(u.app.settings.knobs[0], input(0, 100, 700), "{step}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-394, REQ-FW-396
fn a_volume_knob_that_is_found_again_does_not_turn_it_up() {
    for is_forgotten in [false, true] {
        let mut u = found(2);
        hold(&mut u, [0, 0, 1_000], 2);
        u.app.set_volume(-30);
        u.app.open(Page::Pedals);
        if is_forgotten {
            u.choose("Forget them");
        }
        u.choose("Find the volume knob");
        hold(&mut u, [0, 0, 1_000], 51);
        sweep(&mut u, [0, 0, 1_000], (2, 0));
        assert_eq!(u.app.settings.knobs[2], input(2, 1_000, 0));
        hold(&mut u, [0; 3], 5);
        hold(&mut u, [0, 0, 10], 5);
        assert_eq!(u.app.volume(), -30);
    }
}
