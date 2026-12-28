use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::sig;
use std::f64::consts::PI;

fn tuner_reports(e: &mut dyn Engine, hz: f32) -> Vec<(f32, f32, u32, f32)> {
    e.send(&[
        graph_begin(),
        node([1, 7, 0, 0], &[BUF_HW_IN], &[]),
        graph_end(),
        command(1, 1, &[1, 40]),
    ]);
    e.take();
    // a guitar-like tone: fundamental plus harmonics
    let n = BLOCK * 600;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / 48_000.0;
            let w = 2.0 * std::f32::consts::PI * hz * t;
            0.3 * w.sin() + 0.2 * (2.0 * w).sin() + 0.1 * (3.0 * w).sin()
        })
        .collect();
    e.run([BUF_HW_IN, 0, 0, 0], &x, &[]);
    e.take()
        .into_iter()
        .filter(|m| m[0] == MSG_TUNER)
        .map(|m| {
            (
                f32::from_bits(m[2]),
                f32::from_bits(m[3]),
                m[4],
                f32::from_bits(m[5]),
            )
        })
        .collect()
}

// TRLC-LINKS: REQ-FW-070
#[test]
fn tuner_finds_guitar_and_bass_pitches() {
    let mut e = Sim::new();
    for (hz, note) in [
        (82.407, 40u32),
        (110.0, 45),
        (146.83, 50),
        (329.63, 64),
        (41.2, 28),
    ] {
        let r = tuner_reports(&mut e, hz);
        assert!(r.len() >= 5, "{hz}: {} reports", r.len());
        let last = r[r.len() - 2];
        assert_eq!(last.2, note, "{hz} Hz: {:?}", last);
        let cents = 1200.0 * (last.0 / hz).log2();
        assert!(
            cents.abs() < 2.0,
            "{hz} Hz: measured {} ({cents} cents)",
            last.0
        );
        assert!(last.3 > 0.8, "confidence {}", last.3);
    }
    // 20 cents sharp A2
    let r = tuner_reports(&mut e, 110.0 * 2f32.powf(20.0 / 1200.0));
    let c = r[r.len() - 2].1;
    assert!((c - 20.0).abs() < 2.0, "cents {c}");
    let mut h = Host::new();
    let rh = tuner_reports(&mut h, 110.0);
    assert!((rh[rh.len() - 2].0 - 110.0).abs() < 0.2);
}

/// Steady tones from the 5-string bass low B (B0) to 1.4 kHz (F6), each 13 cents sharp: every report
/// after the first three is within 1 cent (fundamental plus harmonics, as a string).
fn tuner_accuracy(e: &mut dyn Engine, freqs: &[f32], blocks: usize) {
    for &f0 in freqs {
        let hz = f0 * 2f32.powf(13.0 / 1200.0);
        e.send(&[
            graph_begin(),
            node([1, 7, 0, 0], &[BUF_HW_IN], &[]),
            graph_end(),
            command(1, 1, &[1, 50]),
        ]);
        // a stroke, before which a note near the hum of the mains would not be named
        e.run([BUF_HW_IN, 0, 0, 0], &vec![0.0; BLOCK * 200], &[]);
        e.take();
        let n = BLOCK * blocks;
        let x: Vec<f32> = (0..n)
            .map(|i| {
                let w = 2.0 * PI * hz as f64 * i as f64 / 48_000.0;
                (0.3 * w.sin() + 0.15 * (2.0 * w + 0.4).sin() + 0.08 * (3.0 * w + 1.1).sin()) as f32
            })
            .collect();
        e.run([BUF_HW_IN, 0, 0, 0], &x, &[]);
        let r: Vec<(f32, f32)> = e
            .take()
            .into_iter()
            .filter(|m| m[0] == MSG_TUNER)
            .map(|m| (f32::from_bits(m[2]), f32::from_bits(m[3])))
            .collect();
        assert!(r.len() >= 5, "{f0}: {} reports", r.len());
        for &(got, cents) in &r[3..] {
            let err = 1200.0 * (got as f64 / hz as f64).log2();
            assert!(
                err.abs() < 1.0,
                "{f0} Hz +13 c: measured {got} Hz, {err:.2} cents off"
            );
            assert!(
                (cents - 13.0).abs() < 1.0,
                "{f0} Hz: reported {cents} cents"
            );
        }
        eprintln!(
            "tuner {f0:7.2} Hz: {} reports, worst {:.3} cents",
            r.len(),
            r[3..]
                .iter()
                .map(|&(g, _)| (1200.0 * (g as f64 / hz as f64).log2()).abs())
                .fold(0.0, f64::max) // each was compared above
        );
    }
}

const TUNER_FREQS: [f32; 12] = [
    30.87, 41.2, 55.0, 82.41, 110.0, 146.83, 246.94, 329.63, 440.0, 880.0, 1174.66, 1396.91,
];

// TRLC-LINKS: REQ-FW-070
#[test]
fn tuner_range_and_cent_accuracy() {
    tuner_accuracy(&mut Host::new(), &TUNER_FREQS, 400);
    let sim: &[f32] = if dsp_tests::quick() {
        &[110.0]
    } else {
        &[30.87, 110.0, 440.0, 1396.91]
    };
    tuner_accuracy(&mut Sim::new(), sim, 400);
}

/// The levels of the first six overtones: a plain tone, two common mixtures, and strings that are plucked where
/// the fundamental or the second overtone is weak.
const SHAPES: [[f64; 6]; 5] = [
    [1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [1.0, 0.5, 0.33, 0.25, 0.2, 0.17],
    [1.0, 1.4, 0.33, 0.25, 0.2, 0.17],
    [0.3, 0.15, 0.08, 0.0, 0.0, 0.0],
    [0.3, 0.2, 1.0, 0.3, 0.2, 0.1],
];

/// Second `t` of a note, without what is above the range of the converters.
// TRLC-LINKS: REQ-FW-070
fn overtones(hz: f64, shape: &[f64; 6], t: f64) -> f64 {
    let part = |(k, level): (f64, &f64)| level * (2.0 * PI * hz * k * t + 1.3 * k).sin();
    let heard = |(k, _): &(f64, &f64)| hz * k < 20_000.0;
    (1..=6)
        .map(f64::from)
        .zip(shape)
        .filter(heard)
        .map(part)
        .sum()
}

/// What the tuner, opened anew, reports of a signal: when in seconds, the frequency, the confidence.
// TRLC-LINKS: REQ-FW-070
fn heard(e: &mut dyn Engine, secs: f64, signal: &dyn Fn(f64) -> f64) -> Vec<(f64, f64, f32)> {
    e.send(&[
        graph_begin(),
        node([1, 7, 0, 0], &[BUF_HW_IN], &[]),
        graph_end(),
        command(1, 1, &[1, 50]),
    ]);
    e.take();
    listen(e, secs, signal)
}

/// What the tuner reports of a signal, as it is.
// TRLC-LINKS: REQ-FW-070
fn listen(e: &mut dyn Engine, secs: f64, signal: &dyn Fn(f64) -> f64) -> Vec<(f64, f64, f32)> {
    let mut all = Vec::new();
    let part = 30 * BLOCK;
    for k in 0..(secs * 48_000.0) as usize / part {
        let x: Vec<f32> = (k * part..(k + 1) * part)
            .map(|i| signal(i as f64 / 48_000.0) as f32)
            .collect();
        e.run([BUF_HW_IN, 0, 0, 0], &x, &[]);
        let at = (k * part) as f64 / 48_000.0;
        let hz = |w: u32| f64::from(f32::from_bits(w));
        let tuner = e.take().into_iter().filter(|m| m[0] == MSG_TUNER);
        all.extend(tuner.map(|m| (at, hz(m[2]), f32::from_bits(m[5]))));
    }
    all
}

// TRLC-LINKS: REQ-FW-070
fn note_hz(note: u32) -> f64 {
    440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0)
}

/// The tuner has to name a steady tone of these overtones within 3 cents. (It begins after a silence, for before the
/// first stroke a note near the hum of the mains is not named.)
fn check_named(e: &mut dyn Engine, hz: f64, shape: &[f64; 6]) {
    const START: f64 = 0.15;
    let all = heard(e, START + 0.35, &|t| match t {
        _ if t < START => 0.0,
        _ => 0.2 * overtones(hz, shape, t - START),
    });
    let sounding: Vec<_> = all.iter().filter(|r| r.0 > START + 0.1).collect();
    assert!(sounding.len() >= 4, "{hz} Hz: {all:?}");
    for (_, got, _) in sounding {
        let off = 1200.0 * (got / hz).log2();
        assert!(off.abs() < 3.0, "{hz} Hz, {shape:?}: {got} Hz");
    }
}

/// Every half tone from the low B of a five-string bass over the seven-string guitar's up to the 24th fret and
/// beyond: none is named an octave or a twelfth beside it, also when its period falls between two lags of the
/// coarse search. Above the range there is no pitch, rather than a wrong one.
// TRLC-LINKS: REQ-FW-070
#[test]
fn the_tuner_names_every_half_tone_in_its_octave() {
    let mut host = Host::new();
    for shape in &SHAPES {
        for note in 23..=94 {
            check_named(&mut host, note_hz(note), shape);
        }
    }
    for note in 96..=99 {
        let all = heard(&mut host, 0.35, &|t| {
            0.2 * overtones(note_hz(note), &SHAPES[1], t)
        });
        assert!(all[2..].iter().all(|r| r.1 == 0.0), "note {note}");
    }
    drop(host);
    let mut dsp = Sim::new();
    for note in 23..=88 {
        check_named(&mut dsp, note_hz(note), &SHAPES[1 + note as usize % 4]);
    }
}

/// A string with hardly any fundamental, in steps of 20 cents up to the C sharp above middle C: its octave is as
/// strong as a string of its own. Only the depth between the lags of the coarse search shows which one it is.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_string_with_hardly_any_fundamental_is_not_named_an_octave_high() {
    let mut host = Host::new();
    for step in 0..=192 {
        let hz = note_hz(23) * 2f64.powf(f64::from(step) / 60.0);
        check_named(&mut host, hz, &[0.05, 1.0, 0.2, 0.8, 0.1, 0.5]);
    }
}

/// A stroke at 0.5 s and one at 8.5 s that fade into the hum of the mains. While the string is there it is named;
/// when it has faded nothing is, neither the hum nor a note that hum and string have in common; and the next
/// stroke is named again. What counts is what the page shows: two sure readings in a row that agree.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_string_that_has_faded_into_the_hum_is_not_named_any_more() {
    let check = |e: &mut dyn Engine, hz: f64, mains: f64| {
        let string = |t: f64| 0.05 * 0.5f64.powf(t / 0.9) * overtones(hz, &SHAPES[1], t);
        let hum = |t: f64| 0.0004 * overtones(mains, &SHAPES[1], t);
        let all = heard(e, 11.0, &|t| {
            let since = if t < 8.5 { t - 0.5 } else { t - 8.5 };
            hum(t) + if since < 0.0 { 0.0 } else { string(since) }
        });
        let same = |a: f64, b: f64| (1200.0 * (a / b).log2()).abs() < 50.0;
        let sure = |r: &(f64, f64, f32)| r.1 > 0.0 && r.2 >= 0.93;
        let shown = |w: &&[(f64, f64, f32)]| w.iter().all(sure) && same(w[0].1, w[1].1);
        let after = |w: &&[(f64, f64, f32)]| w[0].0 > 0.7;
        let named: Vec<(f64, f64)> = all
            .windows(2)
            .filter(after)
            .filter(shown)
            .map(|w| (w[1].0, w[1].1))
            .collect();
        for &(at, got) in &named {
            assert!(same(got, hz), "{hz} Hz over {mains}: {got} Hz at {at} s");
        }
        let count = |from: f64| {
            let near = |n: &&(f64, f64)| n.0 > from && n.0 < from + 1.5;
            named.iter().filter(near).count()
        };
        assert!(count(0.7) > 20, "{hz} Hz over {mains}: the first stroke");
        assert!(count(8.7) > 20, "{hz} Hz over {mains}: the second");
        assert_eq!(count(7.0), 0, "{hz} Hz over {mains}: has faded");
    };
    let mut host = Host::new();
    for hz in [41.2, 61.74, 82.41, 110.0, 146.83, 196.0, 246.94, 329.63] {
        for mains in [50.0, 60.0, 100.0, 120.0] {
            check(&mut host, hz, mains);
        }
    }
    drop(host);
    check(&mut Sim::new(), 110.0, 50.0);
}

/// Second `t` of the hum of the mains: strong odd overtones, up to the seventh.
// TRLC-LINKS: REQ-FW-070
fn hum_of(mains: f64, t: f64) -> f64 {
    let turn = 2.0 * PI * mains * t;
    [
        (1.0, 1.0),
        (2.0, 0.4),
        (3.0, 0.5),
        (4.0, 0.2),
        (5.0, 0.3),
        (7.0, 0.2),
    ]
    .iter()
    .zip(0..)
    .map(|((k, level), phase)| level * (turn * k + f64::from(phase)).sin())
    .sum()
}

/// A bright string over the hum of the mains, which is `under` dB under the string's first 0.2 s, struck at 1 s and
/// at 7 s, stopped 5 s later: the shares of the reports in the first two seconds after a stroke and in the next
/// three that have a frequency. That of the string within 10 cents: another may come once, but not twice in a row.
// TRLC-LINKS: REQ-FW-070
fn named_over_hum(note: u32, mains: f64, under: f64) -> (f64, f64) {
    let level = |x: &[f64]| (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt();
    let hz = note_hz(note);
    let string = bright_string(hz, 5.0);
    let hum: Vec<f64> = (0..48_000)
        .map(|i| hum_of(mains, f64::from(i) / 48_000.0))
        .collect();
    let gain = level(&string[..9600]) / level(&hum) * 10f64.powf(-under / 20.0);
    let all = heard(&mut Host::new(), 12.0, &|t| {
        let i = (t * 48_000.0).round() as usize;
        let since = i.checked_sub(if t < 6.5 { 48_000 } else { 7 * 48_000 });
        let sound = since.and_then(|k| string.get(k));
        gain * hum[i % 48_000] + sound.unwrap_or(&0.0)
    });
    let share = |from: f64, to: f64| {
        let within = |t: f64| t > from && t < to;
        let of: Vec<_> = all
            .iter()
            .filter(|r| within(r.0) || within(r.0 - 6.0))
            .collect();
        let off = |hz_read: f64| (1200.0 * (hz_read / hz).log2()).abs() > 10.0;
        let named = |r: &(f64, f64, f32)| r.1 > 0.0;
        for two in of.windows(2) {
            let wrong = two.iter().all(|r| named(r) && off(r.1));
            assert!(!wrong, "note {note}, {mains} Hz, {under} dB: {two:?}");
        }
        of.iter().filter(|r| named(r)).count() as f64 / of.len() as f64
    };
    (share(1.1, 3.0), share(3.0, 6.0))
}

/// The hum of a single-coil pickup does not take a string's reading away while it sounds above the hum. The thin
/// high E fades by 22 dB in two seconds, the low strings by 10.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_string_is_named_until_it_fades_into_the_hum() {
    for mains in [50.0, 60.0] {
        for (note, under, first, then) in [
            (40, 40.0, 1.0, 1.0),
            (40, 30.0, 1.0, 0.95),
            (40, 25.0, 1.0, 0.65),
            (45, 40.0, 1.0, 0.9),
            (45, 35.0, 1.0, 0.4),
            (45, 30.0, 0.9, 0.0),
            (45, 25.0, 0.3, 0.0),
            (55, 40.0, 1.0, 0.3),
            (55, 35.0, 0.95, 0.0),
            (64, 40.0, 1.0, 0.3),
            (64, 30.0, 0.95, 0.0),
            (64, 25.0, 0.7, 0.0),
        ] {
            let (early, late) = named_over_hum(note, mains, under);
            assert!(early >= first, "note {note}, {under} dB: {early} of 2 s");
            assert!(late >= then, "note {note}, {under} dB: {late} after them");
        }
    }
}

/// The low E is tuned up by 80 cents while it fades into the hum, 30 dB under it at first: the reading follows.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_string_is_followed_while_its_peg_is_turned_near_the_hum() {
    let cents = |t: f64| 80.0 * ((t - 1.0) / 3.0).clamp(0.0, 1.0);
    let hz = |t: f64| 82.41 * 2f64.powf(cents(t) / 1200.0);
    let mut turns = vec![0.0; 48_000 * 4];
    for i in 1..turns.len() {
        turns[i] = turns[i - 1] + hz(i as f64 / 48_000.0) / 48_000.0;
    }
    let all = heard(&mut Host::new(), 4.0, &|t| {
        let since = t - 0.5;
        let hum = 0.0063 * overtones(50.0, &SHAPES[1], t);
        if since < 0.0 {
            return hum;
        }
        let at = turns[(since * 48_000.0).round() as usize];
        hum + 0.2 * 10f64.powf(-8.0 * since / 20.0) * overtones(1.0, &SHAPES[1], at)
    });
    let near = all.iter().filter(|r| r.0 > 1.8 && r.0 < 2.8);
    for (at, got, _) in near {
        let off = 1200.0 * (got / hz(at - 0.5)).log2();
        assert!(off.abs() < 30.0, "{got} Hz at {at} s");
    }
}

/// The hum that is left is never named: neither when a low G has faded into that of 50 Hz, which has its octave
/// 35 cents beside it, nor when a string was only 20 dB above it from the start.
// TRLC-LINKS: REQ-FW-070
#[test]
fn what_is_left_of_a_string_is_not_taken_for_a_new_one() {
    let mut host = Host::new();
    let cases = [
        (98.0, 0.1, 0.001),
        (110.0, 0.004, 0.0004),
        (196.0, 0.004, 0.0004),
    ];
    for (hz, level, hum) in cases {
        let all = heard(&mut host, 6.0, &|t| {
            let string = match t - 0.5 {
                since if since < 0.0 => 0.0,
                since => 10f64.powf(-8.0 * since / 20.0) * overtones(hz, &SHAPES[1], since),
            };
            level * string + hum * overtones(50.0, &SHAPES[1], t)
        });
        for (at, got, _) in all.iter().filter(|r| r.0 > 0.7 && r.1 > 0.0) {
            let off = 1200.0 * (got / hz).log2();
            assert!(off.abs() < 25.0, "{hz} Hz: {got} Hz at {at} s");
        }
    }
}

/// A string that is only 14 dB above the hum and noise of a pickup has no reading: the hum's own note least of all.
/// The level is on a narrow edge: at 12 dB the tuner itself names a wrong note, and at 15 dB the test no longer sees a
/// mean level that follows three times as fast.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_string_just_above_the_hum_is_not_named_like_the_hum() {
    let noise = sig::noise(0.0003, 3 * 48_000, 9);
    for (hz, mains) in [
        (82.41, 120.0),
        (110.0, 50.0),
        (146.83, 50.0),
        (329.63, 120.0),
    ] {
        let all = heard(&mut Host::new(), 3.0, &|t| {
            let hum = 0.001 * overtones(mains, &[1.0, 0.4, 0.4, 0.0, 0.2, 0.0], t);
            let since = t - 0.2;
            let string = match since {
                _ if since < 0.0 => 0.0,
                _ => 0.005 * 0.5f64.powf(since / 0.6) * overtones(hz, &SHAPES[1], since),
            };
            hum + string + f64::from(noise[(t * 48_000.0).round() as usize])
        });
        for (at, got, _) in all.iter().filter(|r| r.0 > 0.35) {
            assert_eq!(*got, 0.0, "{hz} over {mains} Hz: {got} Hz at {at} s");
        }
    }
}

/// Without hum a string is named until it is 50 dB under its peak, 5 s for this one, and no longer.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_string_is_named_down_to_50_db_under_its_peak() {
    let all = heard(&mut Host::new(), 6.5, &|t| match t - 0.5 {
        since if since < 0.0 => 0.0,
        since => 0.3 * 10f64.powf(-since / 2.0) * overtones(196.0, &SHAPES[1], since),
    });
    let named = |from: f64, to: f64| {
        let then = all.iter().filter(move |r| r.0 >= from && r.0 < to);
        then.map(|r| (r.1 - 196.0).abs() < 0.3).collect::<Vec<_>>()
    };
    assert!(named(0.7, 5.2).iter().all(|&right| right));
    assert!(all.iter().filter(|r| r.0 > 5.7).all(|r| r.1 == 0.0));
}

/// A string at 196 Hz that is just above the hum 0.5 s after its stroke, and `cents` higher from 2 s on: what the
/// tuner reports, and the frequency then.
// TRLC-LINKS: REQ-FW-070
fn moved_near_the_hum(cents: f64) -> (Vec<(f64, f64, f32)>, f64) {
    let after = 196.0 * 2f64.powf(cents / 1200.0);
    let level = |t: f64| match t {
        _ if t < 0.5 => 0.0,
        _ if t < 1.0 => 0.1,
        _ => 0.002,
    };
    let all = heard(&mut Host::new(), 3.0, &|t| {
        let hz = if t < 2.0 { 196.0 } else { after };
        0.0005 * overtones(50.0, &SHAPES[0], t) + level(t) * overtones(hz, &SHAPES[1], t)
    });
    (all, after)
}

/// Near the hum a reading may move by 20 cents from one report to the next and no more: 10 are followed, 45 are not.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_reading_near_the_hum_moves_in_small_steps_only() {
    let near = |r: &(f64, f64, f32), hz: f64| (r.1 - hz).abs() < 2.0;
    let (followed, after) = moved_near_the_hum(10.0);
    let (refused, _) = moved_near_the_hum(45.0);
    for all in [&followed, &refused] {
        let before: Vec<_> = all.iter().filter(|r| r.0 > 1.4 && r.0 < 1.9).collect();
        assert!(before.len() > 5 && before.iter().all(|r| near(r, 196.0)));
    }
    let late = |r: &&(f64, f64, f32)| r.0 > 2.3;
    assert!(followed.iter().filter(late).all(|r| near(r, after)));
    assert!(refused.iter().filter(late).all(|r| r.1 == 0.0));
}

/// A tuner that is opened knows nothing of the strings before: what rings then is named, however quiet. Told once
/// more that it is open, it goes on as before.
// TRLC-LINKS: REQ-FW-070
#[test]
fn an_opened_tuner_names_what_rings() {
    let mut e = Host::new();
    let quiet = |t: f64| 0.0005 * overtones(110.0, &SHAPES[1], t);
    let struck = |t: f64| if t > 0.5 && t < 1.0 { 1.0 } else { 0.0 };
    let all = heard(&mut e, 2.0, &|t| {
        quiet(t) + 0.3 * struck(t) * overtones(196.0, &SHAPES[1], t)
    });
    assert_eq!(all.last().map(|r| r.1), Some(0.0), "the string is over");
    let named = |all: &[(f64, f64, f32)]| {
        all[3..]
            .iter()
            .filter(|r| (r.1 - 110.0).abs() < 0.3)
            .count()
    };
    e.send(&[command(1, 1, &[1, 50])]);
    assert_eq!(named(&listen(&mut e, 1.0, &quiet)), 0, "it was open");
    e.send(&[command(1, 1, &[0]), command(1, 1, &[1, 50])]);
    let opened = listen(&mut e, 1.0, &quiet);
    assert_eq!(named(&opened), opened.len() - 3, "opened anew");
}

/// The hum before the first stroke is no string, whichever of its tones is the strongest and wherever the mains
/// are within their limits; the open strings of guitar and bass are told from it, also when they rang before.
// TRLC-LINKS: REQ-FW-070
#[test]
fn hum_is_not_named_before_the_first_stroke() {
    let mut e = Host::new();
    heard(&mut e, 0.1, &|_| 0.0);
    let mut opened = |sound: &dyn Fn(f64) -> f64| {
        e.send(&[command(1, 1, &[0]), command(1, 1, &[1, 50])]);
        listen(&mut e, 1.0, sound).split_off(3)
    };
    for mains in [49.8, 50.0, 50.2, 59.8, 60.0, 60.2] {
        for tone in 1..=5 {
            let hz = mains * f64::from(tone);
            let hum = |t: f64| 0.004 * overtones(hz, &SHAPES[1], t);
            assert!(opened(&hum).iter().all(|r| r.1 == 0.0), "{hz} Hz");
        }
        let hum = |t: f64| 0.004 * hum_of(mains, t);
        assert!(opened(&hum).iter().all(|r| r.1 == 0.0), "{mains} Hz");
    }
    for note in [23, 28, 33, 38, 40, 43, 45, 50, 55, 59, 64] {
        let hz = note_hz(note);
        let all = opened(&|t| 0.004 * overtones(hz, &SHAPES[1], t));
        let named = |r: &(f64, f64, f32)| (1200.0 * (r.1 / hz).log2()).abs() < 10.0;
        assert!(all.iter().all(named), "note {note}: {all:?}");
    }
}

/// A loud string is stopped, and 0.3 s later one is struck that is 45 dB softer: it is a string of its own, and is
/// named until it has faded by itself.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_soft_string_after_a_loud_one_is_named() {
    let all = heard(&mut Host::new(), 2.6, &|t| match t {
        _ if t < 0.5 => 0.0,
        _ if t < 1.2 => 0.5 * overtones(110.0, &SHAPES[1], t),
        _ if t < 1.5 => 0.0,
        _ => 0.0028 * 10f64.powf((1.5 - t) / 2.0) * overtones(196.0, &SHAPES[1], t),
    });
    let soft: Vec<_> = all.iter().filter(|r| r.0 > 1.7).collect();
    assert!(soft.len() > 10);
    for (at, got, _) in soft {
        assert!((got - 196.0).abs() < 0.5, "{got} Hz at {at} s");
    }
}

/// Short notes that are stopped at once and struck again: each is named, however many came before.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_string_that_is_stopped_and_struck_again_is_named_every_time() {
    let hum = |t: f64| 0.0004 * overtones(50.0, &SHAPES[1], t);
    let note = |t: f64| 0.1 * overtones(110.0, &SHAPES[1], t);
    let sounds = |t: f64| t % 0.6 > 0.2;
    let all = heard(&mut Host::new(), 12.0, &|t| {
        hum(t) + if sounds(t) { note(t) } else { 0.0 }
    });
    for k in 0..20 {
        let from = 0.6 * f64::from(k) + 0.35;
        let during = all.iter().filter(|r| r.0 > from && r.0 < from + 0.24);
        let right = during.filter(|r| (r.1 - 110.0).abs() < 0.5 && r.2 >= 0.93);
        assert!(right.count() >= 2, "note {k}");
    }
}

/// Second `t` after its stroke of a string with eight partials that fade by 8 dB a second and more.
// TRLC-LINKS: REQ-FW-070
fn fading_string(hz: f64, t: f64) -> f64 {
    if t < 0.0 {
        return 0.0;
    }
    (1..=8)
        .map(|n| {
            let n = f64::from(n);
            let level = if n == 2.0 { 0.6 } else { 1.0 / n };
            level * 10f64.powf(-0.4 * t * n.sqrt()) * (2.0 * PI * n * hz * t + n).sin()
        })
        .sum()
}

/// What the tuner names in the 1.8 s after a string was struck beside one that rings: the reports, those of the new
/// string, and how often two in a row agree on a note that neither has.
// TRLC-LINKS: REQ-FW-473
fn beside_another(e: &mut dyn Engine, [rings, struck]: [f64; 2], level: f64) -> [usize; 3] {
    let all = heard(e, 3.2, &|t| {
        0.1 * fading_string(rings, t - 0.3) + level * fading_string(struck, t - 1.3)
    });
    let after: Vec<f64> = all.iter().filter(|r| r.0 > 1.4).map(|r| r.1).collect();
    let near = |a: f64, b: f64, cents: f64| a > 0.0 && (1200.0 * (a / b).log2()).abs() < cents;
    let foreign = |hz: f64| hz > 0.0 && !near(hz, rings, 50.0) && !near(hz, struck, 50.0);
    let agree = |w: &&[f64]| foreign(w[0]) && foreign(w[1]) && near(w[0], w[1], 25.0);
    [
        after.len(),
        after.iter().filter(|&&hz| near(hz, struck, 50.0)).count(),
        after.windows(2).filter(agree).count(),
    ]
}

/// Two strings that ring together repeat with a period that they have in common, a tone below both that nobody
/// plays. The tuner stays silent then. Seven strings from the low B of a bass on, each beside its neighbours and
/// theirs, struck louder than the one that rings, as loud and softer.
// TRLC-LINKS: REQ-FW-473
#[test]
fn a_note_that_nobody_plays_is_not_named_while_two_strings_ring() {
    let strings = [35, 40, 45, 50, 55, 59, 64].map(note_hz);
    let mut e = Host::new();
    let mut sum = [0; 3];
    let pairs = (0..49usize).map(|n| [n / 7, n % 7]);
    let near = pairs.filter(|[i, k]| i != k && i.abs_diff(*k) <= 2);
    let cases = near.flat_map(|pair| [0.2, 0.1, 0.05].map(|level| (pair, level)));
    for (pair, level) in cases {
        let [rings, struck] = pair.map(|i| strings[i]);
        let got = beside_another(&mut e, [rings, struck], level);
        assert!(
            got[2] <= 8,
            "{struck} Hz beside {rings} Hz, {level}: {got:?}"
        );
        sum.iter_mut().zip(got).for_each(|(a, n)| *a += n);
    }
    let [all, right, wrong] = sum;
    assert!(right * 3 > all, "the new string: {right} of {all}");
    assert!(
        wrong * 100 < all * 4,
        "a note that nobody plays: {wrong} of {all}"
    );
    drop(e);
    let [_, right, wrong] = beside_another(&mut Sim::new(), [strings[4], strings[2]], 0.05);
    assert!(wrong == 0, "{right}, {wrong}");
}

/// A single low string is named although its fundamental is hardly there, a hundredth of the power.
// TRLC-LINKS: REQ-FW-473
#[test]
fn a_low_string_with_a_weak_fundamental_is_named() {
    let shape = [0.1, 0.6, 0.6, 0.4, 0.3, 0.2];
    let mut e = Host::new();
    for note in [28, 33, 35, 40, 45] {
        let hz = note_hz(note);
        let all = heard(&mut e, 1.5, &|t| 0.1 * overtones(hz, &shape, t));
        let sounding: Vec<_> = all.iter().filter(|r| r.0 > 0.3).collect();
        let near = |r: &&(f64, f64, f32)| (1200.0 * (r.1 / hz).log2()).abs() < 10.0;
        assert!(
            sounding.len() > 15 && sounding.iter().all(near),
            "note {note}: {all:?}"
        );
    }
}

/// A bright string: noise that goes round in a delay line and loses a little of its height each time, through
/// the low-pass of pickup and cable. All its partials are strong at first.
// TRLC-LINKS: REQ-FW-070
fn bright_string(hz: f64, secs: f64) -> Vec<f64> {
    let period = 48_000.0 / hz - 0.2; // (the loss below delays by 0.2)
    let (len, part) = (period as usize, period.fract());
    let mut line: Vec<f64> = sig::noise(1.0, len, 5).iter().map(|&v| v.into()).collect();
    let all_pass = (1.0 - part) / (1.0 + part);
    let low_pass = 1.0 - (-2.0 * PI * 5000.0 / 48_000.0).exp();
    let (mut before, mut sent, mut came, mut out) = (0.0, 0.0, 0.0, 0.0);
    (0..(secs * 48_000.0) as usize)
        .map(|i| {
            let now = line[i % len];
            let lost = 0.997 * (0.8 * now + 0.2 * before);
            before = now;
            came = all_pass * (lost - came) + sent;
            sent = lost;
            line[i % len] = came;
            out += low_pass * (came - out);
            0.2 * out
        })
        .collect()
}

/// The open strings of bass and guitar, struck brightly: the octave is right from the first reading on, also when
/// the period falls between two lags of the coarse search and twice the period on one of them, too long for the
/// full rate.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_bright_string_is_not_named_an_octave_low() {
    let check = |e: &mut dyn Engine, note: u32, secs: f64| {
        let hz = note_hz(note);
        let string = bright_string(hz, secs);
        let start = 0.2;
        let all = heard(e, start + secs, &|t| {
            let i = ((t - start) * 48_000.0).round();
            if i < 0.0 {
                0.0
            } else {
                string[(i as usize).min(string.len() - 1)]
            }
        });
        let named: Vec<_> = all
            .iter()
            .filter(|r| r.0 > start + 0.1 && r.1 > 0.0)
            .collect();
        assert!(named.len() >= 4, "note {note}: {} readings", named.len());
        for (at, got, _) in named {
            let off = 1200.0 * (got / hz).log2();
            assert!(off.abs() < 10.0, "note {note} at {at:.2} s: {got} Hz");
        }
    };
    for note in [23, 28, 33, 38, 40, 43, 45, 50, 55, 59, 64] {
        check(&mut Host::new(), note, 2.0);
    }
    for note in [45, 59] {
        check(&mut Sim::new(), note, 0.5);
    }
}

/// A plucked string: a 10 ms noise burst, then harmonics 1..12 with a weak fundamental
/// (0.15 of the 2nd harmonic) and decay times falling with the partial number (the
/// fundamental decays over ~1.5 s, the 12th over ~0.15 s).
fn pluck(hz: f64, secs: f64, seed: u32) -> Vec<f32> {
    pluck_b(&Pluck {
        hz,
        bcoef: 0.0,
        secs,
        seed,
    })
}

/// A pluck: fundamental, stiffness coefficient B, length and noise seed.
struct Pluck {
    hz: f64,
    bcoef: f64,
    secs: f64,
    seed: u32,
}

/// The same pluck with stiff-string partials f_n = n f1 sqrt(1 + B n^2).
fn pluck_b(p: &Pluck) -> Vec<f32> {
    let &Pluck {
        hz,
        bcoef,
        secs,
        seed,
    } = p;
    let n = (secs * 48_000.0) as usize;
    let mut r = seed;
    (0..n)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let mut y = 0.0;
            for h in 1..=12u32 {
                let a = match h {
                    1 => 0.15,
                    2 => 1.0,
                    _ => 0.7 / h as f64,
                };
                let tau = 1.5 / h as f64 + 0.03;
                let fh = hz * h as f64 * (1.0 + bcoef * (h * h) as f64).sqrt();
                y += a * (-t / tau).exp() * (2.0 * PI * fh * t + h as f64).sin();
            }
            if i < 480 {
                r = r.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                y += 0.5 * ((r >> 8) as f64 / 8_388_608.0 - 1.0) * (1.0 - i as f64 / 480.0);
            }
            (0.25 * y) as f32
        })
        .collect()
}

/// Plucks, octave errors: B0 (5-string low B), E1, A1, E2 and E4 as decaying, harmonic-rich
/// plucks with a weak fundamental. After the first 100 ms every report names the right note
/// (no octave or fifth errors from the strong 2nd harmonic) and is within 1 cent.
fn tuner_plucks(e: &mut dyn Engine, notes: &[(f64, u32)], secs: f64) {
    for (k, &(hz, note)) in notes.iter().enumerate() {
        tuner_start(e);
        let mut x = pluck(hz, secs, 7 + k as u32);
        x.resize(x.len().div_ceil(BLOCK) * BLOCK, 0.0);
        let reports = tuner_run(e, &x);
        let mut worst = 0.0f64;
        for r in &reports {
            let (t, got) = (r.t, r.got);
            assert_eq!(
                r.m[4], note,
                "{hz} Hz pluck at {t:.2} s: {got} Hz, note {}",
                r.m[4]
            );
            let err = 1200.0 * (got / hz).log2();
            assert!(
                err.abs() < 1.0,
                "{hz} Hz pluck at {t:.2} s: {got} Hz ({err:.2} cents)"
            );
            worst = worst.max(err.abs());
        }
        let seen = reports.len();
        assert!(
            seen as f64 >= (secs - 0.2) * 20.0 * 0.8,
            "{hz} Hz: only {seen} reports"
        );
        eprintln!("pluck {hz:7.2} Hz: {seen} reports after 100 ms, worst {worst:.3} cents");
    }
}

/// A tuner alone in a graph (HW_IN), switched on; the queued reports dropped.
fn tuner_start(e: &mut dyn Engine) {
    e.send(&[
        graph_begin(),
        node([1, 7, 0, 0], &[BUF_HW_IN], &[]),
        graph_end(),
        command(1, 1, &[1, 50]),
    ]);
    e.take();
}

/// A tuner report: its time (end of its block), its frequency and the message.
struct TunerReport {
    t: f64,
    got: f64,
    m: Vec<u32>,
}

/// Runs `x` through the tuner block by block: the reports with a pitch after the first 100 ms.
fn tuner_run(e: &mut dyn Engine, x: &[f32]) -> Vec<TunerReport> {
    let mut out = Vec::new();
    for (b, chunk) in x.chunks(BLOCK).enumerate() {
        e.run([BUF_HW_IN, 0, 0, 0], chunk, &[]);
        let t = (b + 1) as f64 * BLOCK as f64 / 48_000.0;
        out.extend(
            e.take()
                .into_iter()
                .filter(|m| m[0] == MSG_TUNER)
                .map(|m| TunerReport {
                    t,
                    got: f32::from_bits(m[2]) as f64,
                    m,
                })
                .filter(|r| !(r.t < 0.1 || r.got == 0.0)),
        );
    }
    out
}

const PLUCKS: [(f64, u32); 5] = [
    (30.868, 23),
    (41.203, 28),
    (55.0, 33),
    (82.407, 40),
    (329.628, 64),
];

// TRLC-LINKS: REQ-FW-070
#[test]
fn tuner_plucked_strings_no_octave_errors() {
    tuner_plucks(&mut Host::new(), &PLUCKS, 2.0);
    if !dsp_tests::quick() {
        tuner_plucks(&mut Sim::new(), &[PLUCKS[0], PLUCKS[3]], 1.0);
    }
}

/// Inharmonic (stiff) strings: the tuner follows the strong low partials, which are sharp of
/// f1 by ~ (1200 / ln 2) B n^2 / 2 cents, so it reads sharp, as hardware tuners do on real
/// strings. Reports the mean error against f1 after 100 ms and
/// requires the right note and a mean between in tune and the 4th partial's sharpness + 1 cent.
// TRLC-LINKS: REQ-FW-070
#[test]
fn tuner_inharmonic_strings_bias() {
    let mut e = Host::new();
    for &(hz, note) in &[(30.868f64, 23u32), (41.203, 28), (55.0, 33)] {
        for &b in &[1e-4f64, 3e-4, 1e-3] {
            inharmonic_string(&mut e, (hz, note), b);
        }
    }
}

/// Short periods of a string with a weak fundamental: the search for the exact period has to begin at the sample
/// that is nearest, or it ends in a dip beside the right one.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_high_string_with_a_weak_fundamental_is_named() {
    let mut host = Host::new();
    for hz in [1357.146, 1760.0] {
        check_named(&mut host, hz, &[0.15, 1.0, 0.5, 0.4, 0.3, 0.2]);
    }
    for hz in [954.12, 1832.621] {
        check_named(&mut host, hz, &SHAPES[4]);
    }
}

/// The smoothed frequency of a report is the middle one of the last five readings of the note.
fn check_smoothed(reports: &[TunerReport]) {
    assert!(reports.len() > 5, "too few reports");
    for five in reports.windows(5) {
        let mut hz: Vec<f32> = five.iter().map(|r| f32::from_bits(r.m[2])).collect();
        hz.sort_by(f32::total_cmp);
        assert_eq!(f32::from_bits(five[4].m[6]), hz[2], "at {:.2} s", five[4].t);
    }
}

/// The smoothed reading of a note has nothing of the note before it.
// TRLC-LINKS: REQ-FW-070
#[test]
fn a_new_note_is_smoothed_by_itself() {
    let mut e = Host::new();
    tuner_start(&mut e);
    let notes: Vec<f32> = (0..96_000)
        .map(|i| {
            let hz = if i < 48_000 { 196.0 } else { 220.0 };
            0.2 * overtones(hz, &SHAPES[1], f64::from(i) / 48_000.0) as f32
        })
        .collect();
    let reports = tuner_run(&mut e, &notes);
    let second: Vec<_> = reports
        .iter()
        .filter(|r| (r.got - 220.0).abs() < 0.3)
        .collect();
    assert!(second.len() > 15);
    for r in second {
        let smoothed = f32::from_bits(r.m[6]);
        assert!(
            (smoothed - 220.0).abs() < 3.0,
            "{smoothed} Hz at {:.2} s",
            r.t
        );
    }
}

/// One stiff string (fundamental `hz`, MIDI `note`, coefficient `b`) through the tuner.
fn inharmonic_string(e: &mut dyn Engine, (hz, note): (f64, u32), b: f64) {
    tuner_start(e);
    let mut x = pluck_b(&Pluck {
        hz,
        bcoef: b,
        secs: 2.0,
        seed: 3,
    });
    x.resize(x.len().div_ceil(BLOCK) * BLOCK, 0.0);
    let (mut sum, mut n, mut worst) = (0.0f64, 0, 0.0f64);
    let mut smoothed = Vec::new();
    let reports = tuner_run(e, &x);
    check_smoothed(&reports);
    for r in reports {
        let (t, got, m) = (r.t, r.got, r.m);
        assert_eq!(m[4], note, "{hz} Hz B={b}: {got} Hz at {t:.2} s");
        let c = 1200.0 * (got / hz).log2();
        smoothed.push((t, c, 1200.0 * (f32::from_bits(m[6]) as f64 / hz).log2()));
        sum += c;
        n += 1;
        worst = worst.max(c.abs());
    }
    let mean = sum / n as f64;
    // sustain (from 0.5 s; before that the reading falls from the attack, where the
    // sharp upper partials are strong): the smoothed value (median of 5) stays within
    // 3 cents of the mean raw reading over the sustain
    let sus: Vec<&(f64, f64, f64)> = smoothed.iter().filter(|r| r.0 >= 0.5).collect();
    let smean = sus.iter().map(|r| r.1).sum::<f64>() / sus.len() as f64;
    let sdev = sig::most(sus.iter().map(|r| (r.2 - smean).abs() as f32));
    eprintln!(
        "inharmonic {hz:6.2} Hz B={b:.0e}: mean {mean:+.2} cents vs f1, worst {worst:.2}, \
         sustain mean {smean:+.2}, smoothed within {sdev:.2} of it ({n} reports)"
    );
    assert!(
        sdev < 3.0,
        "{hz} Hz B={b}: smoothed {sdev:.2} cents from the sustain mean"
    );
    // mean bound: the 4th partial's sharpness (1731 B n^2 / 2 cents at n = 4) plus 1 cent;
    // single reports wander further as the partials decay at different rates
    let bound = 1.0 + 1731.0 * b * 16.0 / 2.0;
    assert!(
        mean > -0.5 && mean < bound,
        "{hz} Hz B={b}: mean {mean}, worst {worst} (bound {bound:.1})"
    );
}

// TRLC-LINKS: REQ-FW-070
#[test]
fn tuner_mutes_outputs() {
    let mut e = Sim::new();
    e.send(&[
        graph_begin(),
        node([1, 7, 0, 0], &[BUF_HW_IN], &[]),
        node([2, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]),
        graph_end(),
    ]);
    e.take();
    let x = sig::sine(220.0, 0.5, BLOCK * 20);
    let y = e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]);
    assert!(y.0[BLOCK * 19..].iter().any(|v| v.abs() > 0.3), "dry path");
    e.send(&[command(1, 1, &[1, 50, 1])]);
    let y = e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]);
    assert!(
        y.0[BLOCK * 9..].iter().all(|v| *v == 0.0),
        "muted after 8 blocks"
    );
    let ramp = &y.0[..BLOCK * 8];
    assert!(
        ramp.windows(2).all(|w| (w[1] - w[0]).abs() < 0.1),
        "fade, no click"
    );
    e.send(&[command(1, 1, &[0])]);
    let y = e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]);
    assert!(
        y.0[BLOCK * 9..].iter().any(|v| v.abs() > 0.3),
        "unmuted when the tuner stops"
    );
}

// TRLC-LINKS: REQ-FW-070
#[test]
fn tuner_cost_per_block() {
    let mut e = Sim::new();
    e.send(&[
        graph_begin(),
        node([1, 7, 0, 0], &[BUF_HW_IN], &[]),
        graph_end(),
        command(1, 1, &[1, 50]),
    ]);
    let x = sig::sine(1318.5, 0.3, BLOCK * 200);
    let (mut sum, mut peak) = (0u64, 0u64);
    for b in 0..200 {
        e.run([BUF_HW_IN, 0, 0, 0], &x[b * BLOCK..(b + 1) * BLOCK], &[]);
        sum += e.cycles();
        if b >= 10 {
            // (the first blocks after a graph build carry its set-up)
            peak = peak.max(e.cycles());
        }
    }
    let c = sum as f64 / 200.0;
    eprintln!(
        "tuner: {c:.0} cycles/block ({:.2} % of a DSP), peak block {peak} ({:.1} %)",
        c / 3000.0,
        peak as f64 / 3000.0
    );
    assert!(c < 30_000.0 && peak < 50_000);
}

fn loop_cmd(slot: u32, c: u32) -> Vec<u32> {
    command(slot, c, &[])
}

// TRLC-LINKS: REQ-FW-074
#[test]
fn looper_record_play_overdub_undo_reverse() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        e.send(&[
            graph_begin(),
            node(
                [1, 8, 0, 0],
                &[BUF_HW_IN, BUF_HW_IN + 1],
                &[BUF_HW_OUT, BUF_HW_OUT + 1],
            ),
            param(1, 1, 0.0), // no dry
            graph_end(),
        ]);
        let ids = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
        let z = vec![0.0f32; BLOCK * 10];
        e.run(ids, &z, &z); // fade in
                            // record a 1024-sample ramp (32 blocks)
        let ramp: Vec<f32> = (0..1024).map(|i| i as f32 / 1024.0).collect();
        e.send(&[loop_cmd(1, 1)]);
        e.run(ids, &ramp, &ramp);
        e.send(&[loop_cmd(1, 3)]); // play: length = 1024
        let (l, _) = e.run(ids, &vec![0.0; 2048], &vec![0.0; 2048]);
        assert!(
            l[0].abs() < 1e-6 && (l[LOOP_FADE] - fade_end(1024.0)).abs() < 1e-6,
            "{} {}",
            l[0],
            l[LOOP_FADE]
        );
        assert!((l[1024 + 300] - 300.0 / 1024.0).abs() < 1e-6);
        // overdub a constant 0.5 for one loop, then undo
        e.send(&[loop_cmd(1, 2)]);
        e.run(ids, &vec![0.5; 1024], &vec![0.5; 1024]);
        e.send(&[loop_cmd(1, 3)]);
        let (l, _) = e.run(ids, &vec![0.0; 1024], &vec![0.0; 1024]);
        assert!((l[300] - (300.0 / 1024.0 + 0.5)).abs() < 1e-6, "{}", l[300]);
        e.send(&[loop_cmd(1, 5)]);
        let (l, _) = e.run(ids, &vec![0.0; 1024], &vec![0.0; 1024]);
        assert!((l[300] - 300.0 / 1024.0).abs() < 1e-6, "undo {}", l[300]);
        // reverse: decreasing values
        e.send(&[command(1, 7, &[1])]);
        let (l, _) = e.run(ids, &vec![0.0; 256], &vec![0.0; 256]);
        assert!(l[100] < l[99], "reverse");
        // stop: silence; state messages arrived
        e.send(&[loop_cmd(1, 4)]);
        let (l, _) = e.run(ids, &vec![0.0; 256], &vec![0.0; 256]);
        assert!(sig::peak(&l[LOOP_FADE..]) < 1e-6);
        let m = e.take();
        assert!(m.iter().any(|m| m[0] == MSG_LOOPER && m[2] == 4));
    }
}

/// Mono loop (test image: 4096 frames), overdub folding, undo by background sweep (no
/// gap, exact result), an overdub asked for during the sweep starts after it, half speed,
/// capacity report.
// TRLC-LINKS: REQ-FW-074, REQ-FW-075
#[test]
fn looper_mono_undo_sweep_half_speed() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        looper_mono_record(e);
        looper_overdub_and_undo(e);
        looper_overdub_during_sweep(e);
        looper_half_speed(e);
    }
}

/// Samples of a fade of the looper; the frames before that number are partly what was played after
/// the first take (tests/looper.rs has the fades themselves).
const LOOP_FADE: usize = 192;

/// The first frame after the fade, of a ramp of `n` frames.
fn fade_end(n: f32) -> f32 {
    LOOP_FADE as f32 / n
}

/// Frame `k` of the recorded 2048-frame ramp, mixed with the silence after it.
fn fr(k: usize) -> f32 {
    k as f32 / 2048.0 * (k as f32 / LOOP_FADE as f32).min(1.0)
}

/// Frame `k` of overdub A, 0.25 for a whole loop; what is played while it ends is 0.5.
fn overdub_a(k: usize) -> f32 {
    0.25 + 0.25 * (1.0 - k as f32 / LOOP_FADE as f32).max(0.0)
}

/// A mono looper, a ramp recorded on input 0 and played on both outputs; the capacity report.
fn looper_mono_record(e: &mut dyn Engine) {
    e.send(&[
        graph_begin(),
        node(
            [1, 8, 0, 0],
            &[BUF_HW_IN, BUF_HW_IN + 1],
            &[BUF_HW_OUT, BUF_HW_OUT + 1],
        ),
        param(1, 1, 0.0), // no dry
        param(1, 2, 1.0), // mono
        graph_end(),
    ]);
    let ids = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
    let z = vec![0.0f32; BLOCK * 10];
    e.run(ids, &z, &z);
    e.take();
    // record 2048 frames of a ramp on input 0 (input 1 ignored in mono)
    let ramp: Vec<f32> = (0..2048).map(|i| i as f32 / 2048.0).collect();
    let junk = vec![9.0f32; 2048];
    e.send(&[loop_cmd(1, 1)]);
    e.run(ids, &ramp, &junk);
    e.send(&[loop_cmd(1, 3)]);
    let (l, r) = e.run(ids, &vec![0.0; 2048], &vec![0.0; 2048]);
    assert!(
        (l[300] - 300.0 / 2048.0).abs() < 1e-6 && (r[300] - l[300]).abs() < 1e-9,
        "mono on both"
    );
    let m = e.take();
    let rep = m.iter().find(|m| m[0] == MSG_LOOPER).expect("report");
    assert_eq!(rep.len(), 7, "{rep:?}");
    let cap = f32::from_bits(rep[5]);
    assert!((cap - 4096.0 / 48_000.0).abs() < 1e-4, "capacity {cap}");
}

/// Overdub A for a full loop, then B for half a loop (folding A); undo B.
fn looper_overdub_and_undo(e: &mut dyn Engine) {
    let ids = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
    // overdub A = 0.25 for a full loop, then overdub B = 0.5 for half a loop (folds A)
    e.send(&[loop_cmd(1, 2)]);
    e.run(ids, &vec![0.25; 2048], &[]);
    e.send(&[loop_cmd(1, 3)]);
    e.send(&[loop_cmd(1, 2)]);
    e.run(ids, &vec![0.5; 1024], &vec![0.0; 1024]);
    e.send(&[loop_cmd(1, 3)]);
    let (l, _) = e.run(ids, &vec![0.0; 2048], &vec![0.0; 2048]);
    // play started at frame 1024 after both overdubs: l[i] is frame 1024 + i
    assert!(
        (l[300] - (fr(1324) + 0.25)).abs() < 1e-5,
        "frame 1324: A only {}",
        l[300]
    );
    // B began when the end of A was written, and is there in full a fade later
    assert!(
        (l[1524] - (fr(500) + 0.75)).abs() < 1e-5,
        "frame 500: A + B {}",
        l[1524]
    );
    // undo B: a fade later B is gone everywhere, though the sweep (256 frames a block in the
    // test image) begins only then and takes 5 blocks; A stays
    e.send(&[loop_cmd(1, 5)]);
    let (l, _) = e.run(ids, &vec![0.0; 2048], &vec![0.0; 2048]);
    for (i, v) in l.iter().enumerate().skip(LOOP_FADE) {
        let k = (1024 + 2048 + i) % 2048;
        assert!(
            (v - (fr(k) + overdub_a(k))).abs() < 1e-5,
            "after undo, frame {k}: {v}"
        );
    }
}

/// Overdub C, undo, overdub D at once: D waits for the sweep.
fn looper_overdub_during_sweep(e: &mut dyn Engine) {
    let ids = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
    // overdub right after another undo-able layer: record C, undo, overdub D at once:
    // D waits for the sweep, then records; nothing of C remains
    e.send(&[loop_cmd(1, 2)]);
    e.run(ids, &vec![0.125; 2048], &vec![0.0; 2048]);
    e.send(&[loop_cmd(1, 5), loop_cmd(1, 2)]);
    e.run(ids, &vec![0.0625; 2048], &vec![0.0; 2048]);
    e.send(&[loop_cmd(1, 3)]);
    let (l, _) = e.run(ids, &vec![0.0; 2048], &vec![0.0; 2048]);
    let extra: Vec<f32> = l
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let k = (1024 + 2048 * 4 + i) % 2048;
            v - fr(k) - overdub_a(k)
        })
        .collect();
    // D (less than one pass, it started late) or nothing; never C
    assert!(
        extra.iter().all(|d| (-1e-5..0.0625 + 1e-5).contains(d)),
        "C gone"
    );
    let nd = extra.iter().filter(|d| (*d - 0.0625).abs() < 1e-5).count();
    assert!(
        nd > 1400 && nd < 1600,
        "D on {nd} frames (it waits for the sweep)"
    );
}

/// Half speed: the ramp advances half as fast.
fn looper_half_speed(e: &mut dyn Engine) {
    let ids = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
    // half speed: the ramp advances half as fast (after the end of D)
    e.send(&[command(1, 8, &[1])]);
    let (l, _) = e.run(ids, &vec![0.0; 768], &vec![0.0; 768]);
    let slope = (l[700] - l[600]) / 100.0;
    assert!(
        (slope - 0.5 / 2048.0).abs() < 1e-6,
        "half speed slope {slope}"
    );
}
