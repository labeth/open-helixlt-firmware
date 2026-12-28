// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the tuner shows of silence, noise, hum and strings. The readings are those of
//! `dsp/blocks/tuner.c` for calculated signals, none from a guitar.
use super::*;
use ohfw_screen::ui::exp2;
use ohfw_screen::List;

/// The open strings from the highest to the lowest, by their MIDI note: 50 ms before the stroke and
/// 250 ms after it.
const STROKES: [(usize, [(f32, f32); 6]); 6] = [
    (
        64,
        [
            (0.0, 0.00),
            (44.1, 0.19),
            (330.5, 0.89),
            (330.1, 1.00),
            (329.9, 0.99),
            (329.8, 0.99),
        ],
    ),
    (
        59,
        [
            (0.0, 0.00),
            (51.7, 0.16),
            (247.6, 0.85),
            (247.3, 0.99),
            (247.2, 0.99),
            (247.1, 0.99),
        ],
    ),
    (
        55,
        [
            (0.0, 0.00),
            (34.3, 0.18),
            (196.6, 0.80),
            (196.3, 0.97),
            (196.2, 0.98),
            (196.1, 0.98),
        ],
    ),
    (
        50,
        [
            (0.0, 0.00),
            (78.9, 0.22),
            (148.0, 0.76),
            (147.5, 0.98),
            (147.5, 0.99),
            (147.3, 0.99),
        ],
    ),
    (
        45,
        [
            (0.0, 0.00),
            (50.7, 0.17),
            (111.1, 0.65),
            (110.7, 0.99),
            (110.5, 0.99),
            (110.4, 0.99),
        ],
    ),
    (
        40,
        [
            (0.0, 0.00),
            (55.1, 0.20),
            (83.3, 0.59),
            (83.0, 0.98),
            (82.9, 0.99),
            (82.8, 0.99),
        ],
    ),
];
/// The third string from 4.3 s after its stroke on, without hum.
const FADES: &[(f32, f32)] = &[
    (195.1, 0.98),
    (197.5, 0.98),
    (196.6, 0.98),
    (197.7, 0.97),
    (195.1, 0.97),
    (195.2, 0.96),
    (197.4, 0.97),
    (194.7, 0.96),
    (196.7, 0.95),
    (194.9, 0.94),
    (194.6, 0.94),
    (198.5, 0.94),
    (195.6, 0.93),
    (195.8, 0.93),
    (197.0, 0.91),
    (197.3, 0.88),
    (194.1, 0.89),
    (199.2, 0.86),
    (49.1, 0.85),
    (48.9, 0.85),
    (95.8, 0.83),
    (32.7, 0.80),
    (65.0, 0.79),
    (32.6, 0.75),
    (48.9, 0.73),
    (49.5, 0.73),
];
/// Noise at -40 dB.
const NOISE: &[(f32, f32)] = &[
    (30.7, 0.23),
    (139.1, 0.25),
    (46.8, 0.20),
    (37.3, 0.30),
    (87.0, 0.19),
    (252.2, 0.15),
    (266.7, 0.17),
    (28.7, 0.17),
    (40.2, 0.17),
    (29.8, 0.21),
    (50.0, 0.24),
    (362.7, 0.24),
    (100.0, 0.15),
    (40.6, 0.20),
    (210.9, 0.15),
    (99.2, 0.17),
    (161.8, 0.19),
    (84.7, 0.19),
    (61.3, 0.23),
    (57.6, 0.18),
];

// TRLC-LINKS: REQ-FW-070
fn tuner() -> Unit {
    let mut u = Unit::new();
    u.app.open(Page::Tuner);
    u
}

/// Which words of the tuner the page shows.
// TRLC-LINKS: REQ-FW-353, REQ-FW-354
fn words(u: &Unit) -> Vec<&'static str> {
    let mut l = List::default();
    crate::ui::draw(&mut l, &u.app);
    let all = ["Play a string", "Too low", "In tune", "Too high"];
    all.into_iter().filter(|w| l.shows(w)).collect()
}

/// How many of the ten switches that make the scale are lit.
// TRLC-LINKS: REQ-FW-353, REQ-FW-354
fn lights(u: &Unit) -> usize {
    let feet = u.app.feet().into_iter().enumerate();
    let scale = feet.filter(|(n, _)| *n != 5 && *n != 11);
    scale.filter(|(_, f)| f.led != Led::OFF).count()
}

/// The page and the switches say that no string sounds, after each of `readings`.
// TRLC-LINKS: REQ-FW-353
fn shows_nothing(readings: &[(f32, f32)]) {
    let mut u = tuner();
    for r in readings {
        u.hears(&[*r]);
        assert_eq!(
            (words(&u), lights(&u)),
            (["Play a string"].into(), 0),
            "{r:?}"
        );
    }
}

#[test]
// TRLC-LINKS: REQ-FW-353
fn silence_and_noise_are_no_note() {
    shows_nothing(&[(0.0, 0.0); 5]);
    shows_nothing(&[(0.0, 1.0); 5]);
    shows_nothing(NOISE);
}

#[test]
// TRLC-LINKS: REQ-FW-355
fn hum_is_no_note() {
    for hz in [30.0, 50.0, 60.0, 100.0, 120.0, 150.0, 180.0] {
        for cents in [-19.0, 0.0, 19.0] {
            shows_nothing(&[(hz * exp2(cents / 1200.0), 1.0); 5]);
        }
    }
}

/// No tuning by half tones has a string that is right and does not appear.
#[test]
// TRLC-LINKS: REQ-FW-355, REQ-FW-070
fn every_half_tone_is_shown_also_ten_cents_off() {
    for n in 23..=95 {
        for cents in [-10.0, 0.0, 10.0] {
            let mut u = tuner();
            u.hears(&[(from_a((n - 69) as f32 * 100.0 + cents), 0.98); 2]);
            assert_eq!(u.app.string(), Some(n as usize), "{cents} cents");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-355
fn a_string_turned_through_hum_shows_all_the_time() {
    let mut u = tuner();
    let from_98 = |cents: i32| 98.0 * exp2(cents as f32 / 1200.0);
    u.hears(&[(from_98(0), 0.99)]);
    for cents in 1..70 {
        u.hears(&[(from_98(cents), 0.99)]);
        let Shown::Rings(hz) = u.app.readings.tuner.shown else {
            panic!("gone at {cents} cents");
        };
        assert!(hz <= from_98(cents) && hz > from_98(cents - 3), "{hz}");
    }
}

/// G1 and B1 are 35 and 48 cents from hum. In 6 s the string goes 20 cents towards the hum and back, and
/// is struck again on the way.
#[test]
// TRLC-LINKS: REQ-FW-355
fn a_string_tuned_slowly_beside_hum_shows_all_the_time() {
    for (note, towards) in [(31, 1.0), (35, -1.0)] {
        let mut u = tuner();
        let at = |cents: f32| from_a((note - 69) as f32 * 100.0 + towards * cents);
        u.hears(&[(at(0.0), 0.99); 2]);
        for k in 0..120 {
            let cents = 20.0 - (k as f32 - 60.0).abs() / 3.0;
            u.hears(&[(at(cents), 0.99)]);
            assert_eq!(u.app.string(), Some(note as usize), "{cents} cents");
        }
        for cents in [0.0, 5.0, 10.0] {
            u.hears(&[(0.0, 0.0), (at(cents), 0.99), (at(cents), 0.99)]);
            assert_eq!(u.app.string(), Some(note as usize), "struck at {cents}");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-070, REQ-FW-353
fn a_stroke_shows_its_string_with_the_second_good_reading() {
    for (string, readings) in STROKES {
        let mut u = tuner();
        let shown: Vec<_> = readings
            .iter()
            .map(|r| {
                u.hears(&[*r]);
                u.app.string()
            })
            .collect();
        assert_eq!(shown, [None, None, None, None, Some(string), Some(string)]);
        assert_eq!((words(&u).len(), lights(&u)), (1, 2));
    }
}

#[test]
// TRLC-LINKS: REQ-FW-353
fn two_readings_begin_a_note_only_when_they_agree() {
    let a = |cents: f32| (from_a(cents), 0.98);
    let below = |x: f32| (440.0, f32::from_bits(x.to_bits() - 1));
    let (no, sure) = ((0.0, 0.0), (440.0, 0.93));
    for (readings, shows) in [
        ([no, a(0.0), a(26.0)], None),
        ([no, a(0.0), a(24.0)], Some(69)),
        ([a(0.0), no, a(0.0)], None),
        ([no, sure, sure], Some(69)),
        ([no, sure, below(0.93)], None),
        ([sure, sure, (440.0, 0.85)], Some(69)),
        ([sure, sure, below(0.85)], None),
    ] {
        let mut u = tuner();
        u.hears(&readings);
        assert_eq!(u.app.string(), shows, "{readings:?}");
    }
}

/// After 0.9 s there are readings of 49 Hz, two octaves too low.
#[test]
// TRLC-LINKS: REQ-FW-353, REQ-FW-354
fn a_string_that_fades_never_becomes_another_note() {
    let mut u = tuner();
    let shown: Vec<_> = FADES
        .iter()
        .map(|r| {
            u.hears(&[*r]);
            u.app.string()
        })
        .collect();
    let rings = shown.iter().filter(|s| **s == Some(55)).count();
    assert_eq!(rings, 17);
    assert!(
        shown.iter().all(|s| [None, Some(55)].contains(s)),
        "{shown:?}"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-354
fn a_faded_note_stays_dimmed_for_a_second_and_is_not_in_tune() {
    let mut u = tuner();
    u.hears(&[(440.0, 0.98); 2]);
    assert_eq!((words(&u), lights(&u)), (["In tune"].into(), 2));
    u.hears(&[(0.0, 0.0); 19]);
    assert_eq!(u.app.readings.tuner.shown, Shown::Fades(440.0));
    assert_eq!((words(&u).len(), lights(&u)), (0, 0));
    u.wait(10);
    assert_eq!((words(&u), lights(&u)), (["Play a string"].into(), 0));
}

#[test]
// TRLC-LINKS: REQ-FW-354
fn without_reports_the_note_fades_too() {
    let mut u = tuner();
    u.hears(&[(440.0, 0.98); 2]);
    u.wait(150);
    assert_eq!(u.app.readings.tuner.shown, Shown::Rings(440.0));
    u.app.take_out();
    u.wait(10);
    assert_eq!(u.app.readings.tuner.shown, Shown::Fades(440.0));
    assert!(u.app.take_out().redraw);
}

#[test]
// TRLC-LINKS: REQ-FW-353
fn the_next_string_follows_and_what_is_shown_is_a_mean_of_four() {
    let mut u = tuner();
    u.hears(&[(110.0, 0.98), (110.0, 0.98), (146.8, 0.98)]);
    assert_eq!(u.app.readings.tuner.shown, Shown::Fades(110.0));
    let swings = [(146.0, 0.98), (148.0, 0.98), (146.0, 0.98), (148.0, 0.98)];
    u.hears(&swings);
    assert_eq!(u.app.readings.tuner.shown, Shown::Rings(147.0));
}

#[test]
// TRLC-LINKS: REQ-FW-353
fn a_page_without_news_is_not_drawn_again() {
    let mut u = tuner();
    u.wait(500);
    u.app.take_out();
    u.hears(&[(0.0, 0.0); 5]);
    assert!(!u.app.take_out().redraw);
    u.hears(&[(440.0, 0.98); 2]);
    assert!(u.app.take_out().redraw);
}

#[test]
// TRLC-LINKS: REQ-FW-070
fn readings_count_only_on_the_page_of_the_tuner() {
    let mut u = Unit::new();
    u.hears(&[(440.0, 0.98); 3]);
    assert_eq!(u.app.readings.tuner.shown, Shown::Nothing);
}
