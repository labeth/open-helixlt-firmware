// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A clock with every pulse up to 1 ms late, as a computer sends it.
use super::*;
use alloc::vec::Vec;

/// A clock on the wire, and what the unit makes of it.
struct Clock {
    unit: ClockIn,
    /// The true time of the next pulse, in µs.
    at: f64,
    random: u32,
    /// The latest that a pulse comes, in µs.
    late: u32,
}

impl Clock {
    // TRLC-LINKS: REQ-FW-314
    fn new(late: u32) -> Self {
        Clock {
            unit: ClockIn::default(),
            at: 1e6,
            random: 0x2545_F491,
            late,
        }
    }

    /// One pulse, and the time to the next at `bpm`.
    // TRLC-LINKS: REQ-FW-314
    fn pulse(&mut self, bpm: f64) -> Option<f32> {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 17;
        self.random ^= self.random << 5;
        let late = self.random % (self.late + 1);
        let told = self.unit.pulse(self.at as u64 + late as u64);
        self.at += 60e6 / (bpm * PPQN as f64);
        told
    }

    /// The tempos told in `n` pulses, each with the number of its pulse.
    // TRLC-LINKS: REQ-FW-314
    fn run(&mut self, n: u32, bpm: f64) -> Vec<(u32, f32)> {
        let told = (0..n).map(|k| (k, self.pulse(bpm)));
        told.filter_map(|(k, b)| Some((k, b?))).collect()
    }
}

/// How far `b` is from `bpm`, as a part of it.
// TRLC-LINKS: REQ-FW-314
fn off(b: f32, bpm: f64) -> f64 {
    (b as f64 / bpm - 1.0).abs()
}

#[test]
// TRLC-LINKS: REQ-FW-314, REQ-FW-076
fn a_trembling_clock_gives_one_tempo() {
    for bpm in [40.0, 97.13, 120.0, 240.0] {
        let told = Clock::new(1000).run(10_000, bpm);
        assert_eq!(told.len(), 1, "{bpm}: {told:?}");
        assert_eq!(told[0].0, PPQN, "after one beat");
        assert!(off(told[0].1, bpm) < 0.003, "{bpm}: {told:?}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-315
fn a_ramp_is_followed_whatever_its_speed() {
    // bpm in a bar of 96 pulses
    for speed in [1.0, -1.0, 0.1, -0.1] {
        let mut c = Clock::new(1000);
        let mut held = c.run(97, 120.0)[0].1;
        for k in 0..30 * 96 {
            let bpm = 120.0 + speed * k as f64 / 96.0;
            held = c.pulse(bpm).unwrap_or(held);
            // it takes two beats to see that a change lasts
            assert!(off(held, bpm) < 0.012, "{held} at {bpm}");
        }
        assert!(off(held, 120.0) > 0.02, "{speed}: {held}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-316
fn a_jump_arrives_whole_within_two_beats() {
    for (from, to) in [
        (120.0, 180.0),
        (120.0, 90.0),
        (120.0, 124.0),
        (240.0, 230.0),
    ] {
        let mut c = Clock::new(1000);
        c.run(200, from);
        let told = c.run(400, to);
        assert_eq!(told.len(), 1, "{to}: {told:?}");
        assert!(told[0].0 <= 2 * PPQN, "{to}: {told:?}");
        assert!(off(told[0].1, to) < 0.003, "{to}: {told:?}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-315
fn a_small_change_that_lasts_is_taken_once() {
    let mut c = Clock::new(1000);
    c.run(200, 120.0);
    let told = c.run(400, 121.2);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!((PPQN..=4 * PPQN).contains(&told[0].0), "{told:?}");
    assert!(off(told[0].1, 121.2) < 0.002, "{told:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-314, REQ-FW-316
fn a_pulse_that_is_lost_or_late_changes_nothing() {
    let mut c = Clock::new(0);
    c.run(200, 120.0);
    let beat = 60e6 / 120.0;
    c.at += beat / PPQN as f64;
    assert_eq!(c.run(200, 120.0), []);
    let last = c.at as u64;
    assert_eq!(c.unit.pulse(last + 15_000), None);
    c.at += beat / PPQN as f64;
    assert_eq!(c.run(200, 120.0), []);
}

#[test]
// TRLC-LINKS: REQ-FW-076
fn a_clock_that_was_gone_is_measured_afresh() {
    let mut c = Clock::new(0);
    assert_eq!(c.run(100, 120.0), [(24, 120.0)]);
    let last = c.unit.last.unwrap();
    assert!(c.unit.leads(last + ClockIn::TIMEOUT_US - 1));
    assert!(!c.unit.leads(last + ClockIn::TIMEOUT_US));
    c.at = (last + ClockIn::TIMEOUT_US) as f64;
    assert!(!c.unit.leads(c.at as u64));
    assert_eq!(c.run(24, 100.0), []);
    assert!(!c.unit.leads(c.at as u64), "not yet measured");
    assert_eq!(c.run(24, 100.0), [(0, 100.0)]);
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn the_place_is_closer_than_a_pulse() {
    for bpm in [40.0, 97.13, 240.0] {
        let mut c = Clock::new(1000);
        c.unit.start();
        let begin = c.at;
        c.run(2000, bpm);
        for _ in 0..2000 {
            c.pulse(bpm);
            // somewhere before the next pulse
            let now = c.unit.last.unwrap() + 2000;
            // (half a millisecond is the mean of what the pulses are late)
            let true_place = (now as f64 - begin - 500.0) * bpm / 15e6;
            let ms = (c.unit.place(now) - true_place) * 15e3 / bpm;
            assert!(ms.abs() < 0.6, "{bpm}: {ms} ms");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn the_place_is_as_close_after_a_day() {
    let mut c = Clock::new(0);
    c.unit.start();
    c.run(100, 120.0);
    let now = c.unit.last.unwrap() + 2000;
    let place = c.unit.place(now);
    let day = 24 * 60 * 120 * 24;
    c.unit.next += day;
    let more = c.unit.place(now) - place;
    let ms = (more - day as f64 / 6.0) * 125.0;
    assert!(ms.abs() < 0.01, "{ms} ms");
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn the_song_stands_still_while_the_clock_is_stopped() {
    let mut c = Clock::new(0);
    c.run(100, 120.0);
    c.unit.start();
    assert_eq!(c.unit.place(c.at as u64), 0.0);
    c.run(37, 120.0);
    c.unit.set_stopped(true);
    c.run(50, 120.0);
    assert!(!c.unit.is_on_beat());
    c.unit.set_stopped(false);
    let beats: Vec<u32> = (0..60)
        .filter(|_| {
            c.pulse(120.0);
            c.unit.is_on_beat()
        })
        .collect();
    assert_eq!(beats, [11, 35, 59], "pulses 48, 72 and 96");
    let last = c.unit.last.unwrap();
    assert!((c.unit.place(last) - 16.0).abs() < 0.01);
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn a_player_joins_the_song_of_the_clock_or_begins_one() {
    let mut c = Clock::new(0);
    c.run(100, 120.0);
    assert_eq!(
        c.unit.join(c.at as u64),
        0.0,
        "the clock has not said where"
    );
    c.pulse(120.0);
    assert!(c.unit.is_on_beat());
    c.unit.start();
    c.run(37, 120.0);
    let last = c.unit.last.unwrap();
    assert!((c.unit.join(last) - 6.0).abs() < 0.01);
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn a_clock_that_goes_on_or_stops_has_told_its_place() {
    // the unit was connected in the middle of the song
    for is_stopped in [false, true] {
        let mut c = Clock::new(0);
        c.run(49, 120.0);
        c.unit.set_stopped(is_stopped);
        let last = c.unit.last.unwrap();
        assert!((c.unit.join(last) - 8.0).abs() < 0.01, "{is_stopped}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-315, REQ-FW-316
fn a_change_lasts_when_every_interval_of_the_measure_is_after_it() {
    let mut away = Away::default();
    let measures = [true, true, false, true, true, true, true];
    let lasts = measures.map(|is_away| away.lasts(is_away, 3));
    assert_eq!(lasts, [false, false, false, false, false, true, true]);
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn a_song_goes_on_at_its_place_after_a_clock_without_pulses() {
    let mut c = Clock::new(0);
    c.unit.start();
    c.run(100, 120.0);
    c.unit.set_stopped(true);
    c.unit.set_stopped(false);
    // the next pulse is number 100, however long it takes
    for wait in [100_000, 10_000_000, 3_600_000_000] {
        let place = c.unit.place(c.at as u64 + wait);
        assert!((place - 100.0 / 6.0).abs() < 0.01, "{wait}: {place}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-317
fn pulses_that_come_all_at_once_give_a_place_in_the_song() {
    let mut unit = ClockIn::default();
    unit.start();
    (0..50).for_each(|_| _ = unit.pulse(7_000_000));
    for wait in [0, 1, 1_000, 400_000] {
        let place = unit.place(7_000_000 + wait);
        assert!(
            (46.0 / 6.0..=50.0 / 6.0).contains(&place),
            "{wait}: {place}"
        );
    }
}
