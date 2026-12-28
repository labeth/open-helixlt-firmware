//! A constant level behind the guard of the outputs: it does not stay, and nothing that is music is harmed by the
//! correction.
use dsp_tests::eng::{Engine, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::sig;
use soundpack::limits;

const WAY: [u32; 4] = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
const T_GUARD: u32 = 10;
const SECOND: usize = 48_000;
const CEILING: f32 = limits::CEILING_PERCENT as f32 / 100.0;
/// The level that may stay.
const STEADY: f32 = 0.03;

/// What the guard makes of `l` and `r`, whole blocks of them.
fn guarded(l: &[f32], r: &[f32]) -> [Vec<f32>; 2] {
    let mut e = Sim::new();
    let guard = node([1, T_GUARD, 0, 0], &WAY[..2], &WAY[2..]);
    e.send(&[graph_begin(), guard, graph_end()]);
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    let (l, r) = e.run(WAY, l, r);
    [l, r]
}

fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len() as f32
}

/// Notes one after the other, each `len` samples of `sound(note, sample)`.
fn notes(hz: &[f32], len: usize, sound: impl Fn(f32, f32) -> f32) -> Vec<f32> {
    let at = |k: usize| k as f32 / SECOND as f32;
    let note = |&f: &f32| (0..len).map(|k| sound(f, at(k))).collect::<Vec<_>>();
    hz.iter().flat_map(note).collect()
}

/// A sound that is stuck at a level, on either side, with either sign, and also far over full scale, where the
/// limiter alone would hold it at 95 %. Nothing passes the ceiling, and there is no step when it ends.
// TRLC-LINKS: REQ-FW-427, REQ-FW-235
#[test]
fn a_constant_level_does_not_stay() {
    for (stuck, side) in [(0.95, 0), (-0.95, 1), (0.3, 1), (-1e6, 0)] {
        let mut x = [vec![0.0; 3 * SECOND], vec![0.0; 3 * SECOND]];
        x[side][..SECOND * 3 / 2].fill(stuck);
        let y = guarded(&x[0], &x[1]);
        let most = |x: &[f32]| sig::peak(x);
        assert!(
            most(&y[side]) <= CEILING && most(&y[side]) > 0.29,
            "{stuck}"
        );
        let late = most(&y[side][SECOND..SECOND * 3 / 2]);
        assert!(late < STEADY + 0.01, "{stuck}: {late} stays");
        assert_eq!(most(&y[1 - side]), 0.0);
        assert!(most(&y[side][5 * SECOND / 2..]) < 0.01, "{stuck}: a tail");
    }
}

/// Every tone from 64 Hz up passes bit for bit, from its first sample on, and a deeper one once it has begun.
// TRLC-LINKS: REQ-FW-427, REQ-FW-235
#[test]
fn tones_pass_bit_for_bit() {
    for (hz, from) in [(64.0, 0), (110.0, 0), (35.0, SECOND)] {
        let x = sig::sine(hz, CEILING - 0.001, 2 * SECOND);
        let y = guarded(&x, &x);
        for side in y {
            assert!(side[from..] == x[from..], "{hz} Hz is changed");
        }
    }
}

/// The tone of a tuner at 30 Hz keeps its level within 0.1 dB, its pitch, and its shape to 1 %.
// TRLC-LINKS: REQ-FW-427
#[test]
fn a_deep_tone_keeps_its_level() {
    let x = sig::sine(30.0, CEILING - 0.001, 3 * SECOND);
    let [y, _] = guarded(&x, &x);
    let (x, y) = (&x[SECOND..], &y[SECOND..]);
    let change = sig::db(sig::rms(y) / sig::rms(x));
    assert!(change.abs() < 0.1, "{change} dB");
    assert!(sig::rel_err(y, x) < 0.01);
}

/// Kick drums, each a tone that falls from 160 to 50 Hz and dies away: their loudest part and their energy stay.
// TRLC-LINKS: REQ-FW-427
#[test]
fn kick_drums_keep_their_punch() {
    let kick = |_: f32, t: f32| {
        let turns = 50.0 * t + 110.0 / 30.0 * (1.0 - (-30.0 * t).exp());
        0.94 * (std::f32::consts::TAU * turns).sin() * (-9.0 * t).exp()
    };
    let x = notes(&[0.0; 8], SECOND / 2, kick);
    let [y, _] = guarded(&x, &x);
    let louder = [sig::rms, sig::peak].map(|of| sig::db(of(&y) / of(&x)));
    assert!(louder.iter().all(|v| v.abs() < 0.2), "{louder:?} dB");
}

/// A high, soft tone over a loud bass line does not go up and down with the bass: its level stays within 0.2 dB in
/// every tenth of a second.
// TRLC-LINKS: REQ-FW-427
#[test]
fn the_correction_does_not_breathe_with_a_bass_line() {
    let bass = |hz: f32, t: f32| 0.8 * (std::f32::consts::TAU * hz * t).sin() * (1.0 - t);
    let low = notes(&[41.2, 55.0, 49.0, 41.2, 61.7, 36.7], SECOND / 2, bass);
    let soft = sig::sine(2000.0, 0.1, low.len());
    let x: Vec<f32> = low.iter().zip(&soft).map(|(a, b)| a + b).collect();
    let [y, _] = guarded(&x, &x);
    let part = SECOND / 10;
    let change = |(a, b): (&[f32], &[f32])| sig::db(sig::tone(b, 2000.0) / sig::tone(a, 2000.0));
    let changes: Vec<f32> = x.chunks(part).zip(y.chunks(part)).map(change).collect();
    let most = changes.iter().fold(0.0, |m: f32, v| m.max(v.abs()));
    assert!(most < 0.2, "{most} dB: {changes:?}");
}

/// A lopsided distorted wave, up for a quarter of its time, loses its constant part and what this needs below the
/// ceiling: 1.7 dB of its height at full level. Its shape stays.
// TRLC-LINKS: REQ-FW-427
#[test]
fn a_lopsided_wave_loses_its_constant_part() {
    let x = notes(&[200.0], 3 * SECOND, |hz, t| {
        if (hz * t).fract() < 0.25 {
            0.94
        } else {
            0.0
        }
    });
    let [y, _] = guarded(&x, &x);
    let (x, y) = (&x[2 * SECOND..], &y[2 * SECOND..]);
    assert!((mean(x) - 0.235).abs() < 1e-3);
    assert!(mean(y).abs() < STEADY + 0.005, "{}", mean(y));
    let height = |x: &[f32]| {
        let top = x.iter().fold(f32::MIN, |m, v| m.max(*v));
        top - x.iter().fold(f32::MAX, |m, v| m.min(*v))
    };
    let lost = sig::db(height(y) / height(x));
    assert!((-1.9..-1.5).contains(&lost), "{lost} dB");
}
