//! The guard of the outputs and the check of each sound's level, against [guard] of limits.toml.

use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::{sig, snd};
use soundpack::limits;

const IN: u32 = BUF_HW_IN;
const OUT: u32 = BUF_HW_OUT;
const WAY: [u32; 4] = [IN, IN + 1, OUT, OUT + 1];
const T_GUARD: u32 = 10;
/// Blocks of a second.
const SECOND: usize = 1500;
const CEILING: f32 = limits::CEILING_PERCENT as f32 / 100.0;
/// COMMAND of the guard.
const OPEN: u32 = 1;

/// The guard alone in a graph, faded in, with silence at the input and no report left.
// TRLC-LINKS: REQ-FW-235
fn start(e: &mut dyn Engine) {
    e.run(WAY, &[0.0; BLOCK], &[0.0; BLOCK]);
    let guard = node([1, T_GUARD, 0, 0], &WAY[..2], &WAY[2..]);
    graph(e, &[guard]);
}

// TRLC-LINKS: REQ-FW-235, REQ-FW-238
fn graph(e: &mut dyn Engine, nodes: &[Vec<u32>]) {
    e.send(&[graph_begin()]);
    e.send(nodes);
    e.send(&[graph_end()]);
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    e.take();
}

/// Reports of one kind, without their id and length.
// TRLC-LINKS: REQ-FW-237
fn reports(e: &mut dyn Engine, id: u32) -> Vec<Vec<u32>> {
    let all = e.take().into_iter().filter(|m| m[0] == id);
    all.map(|m| m[2..].to_vec()).collect()
}

/// The states that the guard reported.
// TRLC-LINKS: REQ-FW-237
fn states(e: &mut dyn Engine) -> Vec<u32> {
    reports(e, MSG_GUARD).iter().map(|m| m[0]).collect()
}

/// Peak of a sine whose mean square is `db` over full scale.
fn over(db: f32) -> f32 {
    2f32.sqrt() * 10f32.powf(db / 20.0)
}

/// A signal whose every sample is as far from 0 as the others, and which has no constant part: that would be taken
/// away (steady.rs).
fn level_with_signs(level: f32, n: usize) -> Vec<f32> {
    [level, -level].into_iter().cycle().take(n).collect()
}

/// Every sample is a number and at most the ceiling.
// TRLC-LINKS: REQ-FW-235
fn check_ceiling(y: &[f32]) {
    let bad = y.iter().find(|v| !v.is_finite() || v.abs() > CEILING);
    assert_eq!(bad, None);
}

/// Not by the command that opens it either.
// TRLC-LINKS: REQ-FW-235
#[test]
fn a_mix_below_the_ceiling_is_not_touched() {
    let mut e = Sim::new();
    start(&mut e);
    e.send(&[command(1, OPEN, &[])]);
    let l = sig::sine(440.0, CEILING - 0.001, BLOCK * 100);
    let r = sig::noise(0.9, BLOCK * 100, 7);
    assert_eq!(e.run(WAY, &l, &r), (l, r));
    assert_eq!(states(&mut e), [0u32; 0]);
}

/// Whichever side is the louder one, it stays below the ceiling, in the first block too, and both keep their
/// relation.
// TRLC-LINKS: REQ-FW-235
#[test]
fn both_sides_are_turned_down_together() {
    let loud = sig::sine(440.0, over(12.0), BLOCK * 300);
    let soft: Vec<f32> = loud.iter().map(|v| v * -0.25).collect();
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        start(e);
        let (a, b) = e.run(WAY, &loud, &soft);
        check_turned_down(&a, &b);
        assert_eq!(states(e), [GUARD_HOLDS]);
        start(e);
        let (b, a) = e.run(WAY, &soft, &loud);
        check_turned_down(&a, &b);
        assert_eq!(states(e), [GUARD_HOLDS]);
    }
}

// TRLC-LINKS: REQ-FW-235
fn check_turned_down(loud: &[f32], soft: &[f32]) {
    check_ceiling(loud);
    assert!(sig::peak(loud) > CEILING - 0.01);
    for (a, b) in loud.iter().zip(soft) {
        assert!((a * -0.25 - b).abs() < 1e-6, "{a} {b}");
    }
}

/// A sample exactly at the ceiling passes as it is, and the next number above it is held, on either side and with
/// either sign.
// TRLC-LINKS: REQ-FW-235
#[test]
fn the_ceiling_is_held_to_the_last_bit() {
    let mut e = Sim::new();
    let above = f32::from_bits(CEILING.to_bits() + 1);
    for (level, side) in [1.0, -1.0].into_iter().flat_map(|s| [(s, 0), (s, 1)]) {
        let mut heard = |top: f32| {
            start(&mut e);
            let mut x = [vec![0.1; BLOCK], vec![0.1; BLOCK]];
            x[side][BLOCK - 1] = level * top;
            let (l, r) = e.run(WAY, &x[0], &x[1]);
            let y = [l, r];
            (y == x, y[side][BLOCK - 1].abs(), states(&mut e))
        };
        assert_eq!(heard(CEILING), (true, CEILING, vec![]));
        let (is_same, top, told) = heard(above);
        assert!(!is_same && top < CEILING && top > CEILING - 0.001, "{top}");
        assert_eq!(told, [GUARD_HOLDS]);
    }
}

/// Between the ceiling and full scale, where the limit has the least to do.
// TRLC-LINKS: REQ-FW-235
#[test]
fn a_mix_just_over_the_ceiling_is_held() {
    let mut e = Sim::new();
    start(&mut e);
    let x = sig::sine(440.0, (CEILING + 1.0) / 2.0, BLOCK * 100);
    let (y, _) = e.run(WAY, &x, &x);
    check_ceiling(&y);
    assert!(sig::peak(&y) > CEILING - 0.01);
    assert_eq!(states(&mut e), [GUARD_HOLDS]);
}

/// One sample of +40 dB after silence, at each place of the block.
// TRLC-LINKS: REQ-FW-235
#[test]
fn a_single_peak_does_not_pass() {
    let mut e = Sim::new();
    start(&mut e);
    for at in 0..BLOCK {
        let mut x = vec![0.0; BLOCK * 200];
        x[at] = if at % 2 == 0 { 100.0 } else { -100.0 };
        let (yl, yr) = e.run(WAY, &x, &vec![0.0; x.len()]);
        check_ceiling(&yl);
        assert!(yl[at].abs() > CEILING - 0.01, "{}", yl[at]);
        assert_eq!(yr, vec![0.0; x.len()]);
    }
    assert!(!states(&mut e).contains(&GUARD_SHUT));
}

/// After a peak the gain comes back with the time constant of limits.toml, as 1 / (1 + exp(-t)), and the
/// host hears that the guard holds no more.
// TRLC-LINKS: REQ-FW-235, REQ-FW-237
#[test]
fn the_limit_lets_go_again() {
    let mut e = Sim::new();
    start(&mut e);
    let mut x = level_with_signs(0.1, BLOCK * SECOND);
    x[0] = 1.9;
    let y: Vec<f32> = e.run(WAY, &x, &x).0.iter().map(|v| v.abs()).collect();
    let tau = (limits::RELEASE_MS * 48) as usize;
    for (n, share) in [(tau, 0.731), (3 * tau, 0.953)] {
        let gain = y[n] / 0.1;
        assert!((gain - share).abs() < 0.01, "{n}: {gain}");
    }
    assert_eq!(y[x.len() - 1], 0.1);
    // no step is heard, the last one to the full level included
    let steps = y[1..].windows(2).map(|w| w[1] - w[0]);
    assert!(sig::most(steps) < 0.1 * 0.0011);
    assert_eq!(states(&mut e), [GUARD_HOLDS, GUARD_QUIET]);
}

/// It counts as holding until 250 ms have passed without a peak.
// TRLC-LINKS: REQ-FW-237
#[test]
fn it_holds_for_a_quarter_of_a_second_after_a_peak() {
    let mut e = Sim::new();
    start(&mut e);
    let mut x = vec![0.1; BLOCK * SECOND / 4];
    x[0] = 1.9;
    let (before, after) = x.split_at(BLOCK * (SECOND / 4 - 1));
    for _ in 0..2 {
        e.run(WAY, before, before);
        assert_eq!(states(&mut e), [GUARD_HOLDS]);
        // (another peak in time and it goes on without a report)
        e.run(WAY, before, before);
        assert_eq!(states(&mut e), [0u32; 0]);
        e.run(WAY, after, after);
        assert_eq!(states(&mut e), [0u32; 0]);
        e.run(WAY, after, after);
        assert_eq!(states(&mut e), [GUARD_QUIET]);
    }
}

/// From quiet to 60 dB over full scale, and to just below the limit of the mix, in the middle of a block:
/// nothing passes the ceiling, and a low tone keeps its shape.
// TRLC-LINKS: REQ-FW-235
#[test]
fn a_jump_far_over_full_scale_is_held() {
    let mut e = Sim::new();
    for db in [60.0, limits::MIX_FAR_DB as f32 - 0.5] {
        start(&mut e);
        let mut x = sig::sine(75.0, 0.01, BLOCK * 10 + 13);
        x.extend(sig::sine(75.0, over(db), BLOCK * SECOND - 13));
        let (y, _) = e.run(WAY, &x, &x);
        check_ceiling(&y);
        let end = &y[y.len() - 9600..];
        let tone = sig::tone(end, 75.0);
        assert!(tone > 0.9 * CEILING, "{tone}");
        let rest = sig::rms(end).powi(2) - tone * tone / 2.0;
        assert!(rest < 1e-3, "{db}: {rest}");
        assert_eq!(states(&mut e), [GUARD_HOLDS]);
    }
}

/// A little below the limit it holds for as long as it lasts.
// TRLC-LINKS: REQ-FW-235, REQ-FW-236
#[test]
fn a_mix_too_loud_is_held_and_not_cut() {
    let mut e = Sim::new();
    start(&mut e);
    let x = sig::sine(
        1500.0,
        over(limits::MIX_FAR_DB as f32 - 0.5),
        BLOCK * 2 * SECOND,
    );
    let (y, _) = e.run(WAY, &x, &x);
    assert!(sig::rms(&y[y.len() - BLOCK..]) > 0.5);
    assert_eq!(states(&mut e), [GUARD_HOLDS]);
}

/// A little above it the guard shuts, in time, and names the level; one side is enough.
// TRLC-LINKS: REQ-FW-236, REQ-FW-237
#[test]
fn far_over_full_scale_it_shuts() {
    let mut e = Sim::new();
    let x = sig::sine(
        1500.0,
        over(limits::MIX_FAR_DB as f32 + 0.5),
        BLOCK * SECOND,
    );
    let none = vec![0.0; x.len()];
    start(&mut e);
    let (y, _) = e.run(WAY, &x, &none);
    check_shut_in_time(&mut e, &y);
    start(&mut e);
    let (_, y) = e.run(WAY, &none, &x);
    check_shut_in_time(&mut e, &y);
}

/// What a chain of the library can reach, and what is just not cut, for a tenth of a second, from the middle of
/// a block of normal playing on: no sample passes the ceiling, the meters stay numbers, and the playing is back
/// after the time that the limit takes to let go.
// TRLC-LINKS: REQ-FW-235
#[test]
fn normal_playing_comes_back_after_a_jump_to_any_level() {
    let mut e = Sim::new();
    for db in [130.0, 186.0, limits::MIX_FAR_DB as f32 - 1.0] {
        start(&mut e);
        e.send(&[meter_sub(100.0, &[IN, OUT])]);
        let mut x = sig::sine(440.0, 0.5, BLOCK * SECOND * 4);
        let loud = sig::sine(1500.0, over(db), BLOCK * 150);
        x[BLOCK * 10 + 13..][..loud.len()].copy_from_slice(&loud);
        let (yl, yr) = e.run(WAY, &x, &x);
        check_ceiling(&yl);
        assert_eq!(yl, yr);
        assert_eq!(yl[..BLOCK * 10], x[..BLOCK * 10]);
        check_way_back(&yl[BLOCK * 10 + 13 + loud.len()..], db);
        check_meters(&e.take(), db);
    }
}

/// Within 1 dB of its level, a gain of 0.891, when 1 / (1 + exp(-t / tau)) says so.
// TRLC-LINKS: REQ-FW-235
fn check_way_back(y: &[f32], db: f32) {
    let time = (over(db) / CEILING).ln() + (0.891f32 / 0.109).ln();
    let back = (time * (limits::RELEASE_MS * 48) as f32) as usize;
    println!("{db} dB: within 1 dB after {:.2} s", back as f32 / 48000.0);
    let gain = |at: usize| sig::peak(&y[at..at + BLOCK * 7]) / 0.5;
    let (early, late) = (gain(back - BLOCK * 150), gain(back + BLOCK * 20));
    assert!(early < 0.88 && late > 0.89, "{db}: {early} {late}");
}

/// The guard did not shut, and the input's level is measured right.
// TRLC-LINKS: REQ-FW-235
fn check_meters(all: &[Vec<u32>], db: f32) {
    assert!(!all.iter().any(|m| m[0] == MSG_GUARD && m[2] == GUARD_SHUT));
    let of_input = |m: &&Vec<u32>| m[0] == MSG_METERS && m[3] == IN;
    let rms = |m: &Vec<u32>| f32::from_bits(m[5]);
    let met: Vec<f32> = all.iter().filter(of_input).map(rms).collect();
    assert!(met.len() > 30 && met.iter().all(|v| v.is_finite()));
    let most = 20.0 * sig::peak(&met).log10();
    assert!((most - db).abs() < 3.1, "{most}");
}

// TRLC-LINKS: REQ-FW-236, REQ-FW-237
fn check_shut_in_time(e: &mut Sim, y: &[f32]) {
    let far = limits::MIX_FAR_DB as f32;
    check_ceiling(y);
    // the mean passes the limit after ln(1 / (1 - 10^-0.05)) = 2.2 of its time constants
    let shuts = (limits::MEAN_MS as f32 * 2.2 * 48.0) as usize;
    let sounds = y.iter().rposition(|v| *v != 0.0).unwrap();
    assert!(sounds > shuts * 8 / 10, "{sounds}");
    assert!(sounds < shuts * 12 / 10 + (limits::FADE_MS * 48) as usize);
    let m = reports(e, MSG_GUARD);
    let states: Vec<u32> = m.iter().map(|m| m[0]).collect();
    assert_eq!(states, [GUARD_HOLDS, GUARD_SHUT]);
    let db = 10.0 * f32::from_bits(m[1][1]).log10();
    assert!((far..far + 0.5).contains(&db), "{db}");
}

/// What is no number, or has a square that is none, on either side: only numbers go out, at most the
/// ceiling, and silence after the fade, for as long as the host says nothing.
// TRLC-LINKS: REQ-FW-236
#[test]
fn what_is_no_number_shuts_it_until_it_is_opened() {
    let mut e = Sim::new();
    // (1100 Hz: the sample before the bad block is not near zero, so that a fade is needed)
    let quiet = sig::sine(1100.0, 0.5, BLOCK * SECOND);
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e25] {
        for side in 0..2 {
            start(&mut e);
            check_shutting(&mut e, &quiet, (bad, side));
            check_opening(&mut e, &quiet);
        }
    }
}

/// Up to the block with the bad sample nothing changes; then each side fades from its own last good sample.
// TRLC-LINKS: REQ-FW-236
fn check_shutting(e: &mut Sim, quiet: &[f32], (bad, side): (f32, usize)) {
    let at = BLOCK * 10;
    let end = at + (limits::FADE_MS * 48) as usize;
    let other: Vec<f32> = quiet.iter().map(|v| v * -0.5).collect();
    let mut x = [quiet.to_vec(), other];
    x[side][at + 5] = bad;
    let (yl, yr) = e.run(WAY, &x[0], &x[1]);
    check_ceiling(&yl);
    check_ceiling(&yr);
    assert!(yl.iter().zip(&yr).all(|(l, r)| *r == l * -0.5));
    assert_eq!(yl[..at], quiet[..at]);
    assert_eq!(yl[end..], vec![0.0; yl.len() - end]);
    let steps = yl[at - 1..].windows(2).map(|w| (w[1] - w[0]).abs());
    assert!(sig::most(steps) < 0.01);
    assert_eq!(states(e), [GUARD_SHUT], "{bad} {side}");
}

/// Another command leaves it shut; the right one fades in.
// TRLC-LINKS: REQ-FW-236
fn check_opening(e: &mut Sim, x: &[f32]) {
    e.send(&[command(1, OPEN + 1, &[])]);
    let (y, _) = e.run(WAY, &x[..BLOCK * 4], &x[..BLOCK * 4]);
    assert_eq!(sig::peak(&y), 0.0);
    e.send(&[command(1, OPEN, &[])]);
    let (y, right) = e.run(WAY, x, x);
    assert_eq!(y, right);
    assert!(sig::peak(&y[..BLOCK]) < 0.02);
    assert!(sig::peak(&y[y.len() - BLOCK..]) > 0.49);
    assert_eq!(states(e), [0u32; 0]);
}

/// It comes back in a straight line over the time of limits.toml, and what it held before the silence does
/// not count: a steady input is back at its level after it, at the ceiling if it is above.
// TRLC-LINKS: REQ-FW-235, REQ-FW-236
#[test]
fn opened_it_is_back_in_time() {
    let mut e = Sim::new();
    for level in [0.5, 3.0] {
        start(&mut e);
        // (it holds first, so that the limit is far down when it shuts)
        let loud = sig::sine(1500.0, over(limits::MIX_FAR_DB as f32 + 1.0), BLOCK * 200);
        e.run(WAY, &loud, &loud);
        assert_eq!(states(&mut e), [GUARD_HOLDS, GUARD_SHUT]);
        e.send(&[command(1, OPEN, &[])]);
        let x = level_with_signs(level, BLOCK * 60);
        let (y, right) = e.run(WAY, &x, &x);
        assert_eq!(y, right);
        check_ceiling(&y);
        check_rise(&y, level.min(CEILING));
    }
}

/// The host has bypassed a loud sound that the guard only held: COMMAND 1 brings the rest back in the same
/// time; a quiet guard does not take it.
// TRLC-LINKS: REQ-FW-235, REQ-FW-237
#[test]
fn a_guard_that_holds_can_be_opened_too() {
    let mut e = Sim::new();
    start(&mut e);
    let loud = sig::sine(1500.0, over(45.0), BLOCK * 20);
    e.run(WAY, &loud, &loud);
    assert_eq!(states(&mut e), [GUARD_HOLDS]);
    let x = level_with_signs(0.5, BLOCK * 60);
    e.send(&[command(1, OPEN, &[])]);
    check_rise(&e.run(WAY, &x, &x).0, 0.5);
    e.send(&[command(1, OPEN, &[])]);
    assert_eq!(e.run(WAY, &x, &x).0, x);
    assert_eq!(states(&mut e), [0u32; 0]);
}

/// From silence to `end` in a straight line, and there it stays.
// TRLC-LINKS: REQ-FW-236
fn check_rise(y: &[f32], end: f32) {
    let open = (limits::OPEN_MS * 48) as usize;
    for (n, v) in y.iter().enumerate() {
        let line = end * (n as f32 / open as f32).min(1.0);
        assert!((v.abs() - line).abs() < 0.002 * end, "{n}: {v}, not {line}");
    }
}

/// Opened while the mix is still too loud it shuts again, with a report and without a sound; a new graph
/// opens it.
// TRLC-LINKS: REQ-FW-236, REQ-FW-237
#[test]
fn opened_too_early_it_shuts_again() {
    let mut e = Sim::new();
    start(&mut e);
    let x = sig::sine(1500.0, over(limits::MIX_FAR_DB as f32 + 20.0), BLOCK * 20);
    e.run(WAY, &x, &x);
    assert_eq!(states(&mut e), [GUARD_SHUT]);
    e.send(&[command(1, OPEN, &[])]);
    let (y, _) = e.run(WAY, &x, &x);
    assert_eq!(sig::peak(&y), 0.0);
    assert_eq!(states(&mut e), [GUARD_SHUT]);
    start(&mut e);
    let x = sig::sine(1500.0, 0.5, BLOCK * 20);
    assert_eq!(e.run(WAY, &x, &x).0, x);
}

/// A report that found no room comes as soon as there is some.
// TRLC-LINKS: REQ-FW-237
#[test]
fn a_full_queue_delays_the_report() {
    let mut e = Sim::new();
    start(&mut e);
    for n in [250; 8].into_iter().chain([28]) {
        e.send(&[msg(OP_ECHO, NONE, &vec![0; n])]);
    }
    let x = [f32::NAN; BLOCK * 2];
    e.run(WAY, &x, &x);
    assert_eq!(states(&mut e), [0u32; 0]);
    e.run(WAY, &x, &x);
    assert_eq!(states(&mut e), [GUARD_SHUT]);
}

// ---- each sound ----

/// Two sounds that give out what comes in, one after the other.
// TRLC-LINKS: REQ-FW-238
fn two_wires(e: &mut Sim) {
    wires_and(e, &[]);
}

/// The same with `more` nodes behind them.
// TRLC-LINKS: REQ-FW-238
fn wires_and(e: &mut Sim, more: &[Vec<u32>]) {
    e.send(&snd::load(1, "wire"));
    let first = node([3, T_MODULE + 1, 0, 0], &[IN], &[BUF_GENERAL]);
    let second = node([4, T_MODULE + 1, 0, 0], &[BUF_GENERAL], &[OUT]);
    graph(e, &[&[first, second], more].concat());
}

/// A little below the limit no sound is stopped; a little above it each one once.
// TRLC-LINKS: REQ-FW-238
#[test]
fn a_sound_far_too_loud_is_bypassed() {
    let far = limits::SOUND_FAR_DB as f32;
    let mut e = Sim::new();
    two_wires(&mut e);
    let loud = sig::sine(1500.0, over(far - 0.5), BLOCK * 300);
    e.run(WAY, &loud, &loud);
    assert_eq!(reports(&mut e, MSG_NODE_FAULT), Vec::<Vec<u32>>::new());
    let silence = vec![0.0; BLOCK * 300];
    e.run(WAY, &silence, &silence);
    let mut louder = sig::sine(1500.0, over(far + 0.5), BLOCK * 80);
    louder.resize(BLOCK * 90, 0.0);
    let (y, _) = e.run(WAY, &louder, &louder);
    let f = reports(&mut e, MSG_NODE_FAULT);
    assert_eq!(f[0][..2], [3, FAULT_LOUD]);
    let db = 10.0 * f32::from_bits(f[0][2]).log10();
    assert!((far..far + 0.5).contains(&db), "{db}");
    // after 2.2 time constants of the mean
    let silent = y.chunks(BLOCK).position(|b| sig::peak(b) == 0.0).unwrap();
    assert!((60..75).contains(&silent), "{silent}");
    // the second got the same from the first and is bypassed too; what they pass on is not their own
    let slots: Vec<u32> = f.iter().map(|m| m[0]).collect();
    assert_eq!(slots, [3, 4]);
    let louder = sig::sine(1500.0, over(far + 0.5), BLOCK * 300);
    let (y, _) = e.run(WAY, &louder, &louder);
    assert!(y == louder);
    assert_eq!(reports(&mut e, MSG_NODE_FAULT), Vec::<Vec<u32>>::new());
}

/// A finite sample whose square is none is loud, not "no number".
// TRLC-LINKS: REQ-FW-238, REQ-FW-215
#[test]
fn a_sample_too_large_to_square_is_loud() {
    let mut e = Sim::new();
    two_wires(&mut e);
    let mut x = [0.5; BLOCK * 2];
    x[7] = 1e25;
    let (y, _) = e.run(WAY, &x, &x);
    assert_eq!(y[..BLOCK], [0.0; BLOCK]);
    assert_eq!(y[BLOCK..], [0.5; BLOCK]);
    let f = reports(&mut e, MSG_NODE_FAULT);
    assert_eq!(f, [[3, FAULT_LOUD, f32::INFINITY.to_bits(), 0]]);
    // the host puts it back, and it plays: no fault is left of it
    e.send(&[bypass(3, BYP_ACTIVE), param(3, 0, 0.5)]);
    let (y, _) = e.run(WAY, &[0.5; BLOCK * 100], &[]);
    assert_eq!(y[BLOCK * 99..], [0.25; BLOCK]);
    assert_eq!(reports(&mut e, MSG_NODE_FAULT), Vec::<Vec<u32>>::new());
}

/// The level of `slot` in dB, now and before; none before: None.
// TRLC-LINKS: REQ-FW-237
fn level(e: &mut Sim, slot: u32) -> (f32, Option<f32>) {
    e.send(&[msg(OP_LEVELS, NONE, &[])]);
    let m = reports(e, MSG_NODE_LEVELS).remove(0);
    // the engine's own nodes are not in it
    assert_eq!((m[0], m.len()), (2, 7));
    let w = m[1..].chunks(3).find(|w| w[0] == slot).unwrap();
    let [now, before] = [w[1], w[2]].map(f32::from_bits);
    let db = |x: f32| 10.0 * x.log10();
    (db(now), (before >= 0.0).then(|| db(before)))
}

/// The level of each sound now, and one to two seconds ago, once it has run for that long.
// TRLC-LINKS: REQ-FW-237
#[test]
fn the_levels_tell_which_sound_grew() {
    let mut e = Sim::new();
    wires_and(&mut e, &[node([9, 1, 0, 0], &[IN], &[BUF_NULL])]);
    // (a level is kept each second, at a moment that depends on what was loaded before: no run ends close to one)
    let quarters = |db, n| sig::sine(1500.0, over(db), BLOCK * SECOND / 4 * n);
    e.run(WAY, &quarters(-20.0, 2), &[]);
    let (now, before) = level(&mut e, 4);
    assert!((now + 20.0).abs() < 0.1, "{now}");
    assert_eq!(before, None);
    e.run(WAY, &quarters(-20.0, 4), &[]);
    e.run(WAY, &quarters(10.0, 3), &[]);
    for slot in [3, 4] {
        let (now, before) = level(&mut e, slot);
        assert!((now - 10.0).abs() < 0.1, "{now}");
        assert!((before.unwrap() + 20.0).abs() < 0.1, "{before:?}");
    }
}

/// A sound that is bypassed is checked as long as it runs, the last block of its fade too: what is
/// no number is silence there and does not stay in its level. After the fade it passes on what is
/// not its own, and the next sound stops that.
// TRLC-LINKS: REQ-FW-450, REQ-FW-215
#[test]
fn a_sound_is_checked_to_the_end_of_its_fade() {
    const FADE_BLOCKS: usize = 15;
    let mut e = Sim::new();
    for k in 0..=FADE_BLOCKS {
        two_wires(&mut e);
        e.take();
        e.send(&[bypass(3, BYP_BYPASS)]);
        e.run(WAY, &vec![0.5; k * BLOCK], &[]);
        let mut x = [0.5; BLOCK * 2];
        x[7] = f32::NAN;
        let (y, _) = e.run(WAY, &x, &[]);
        assert_eq!(y[..BLOCK], [0.0; BLOCK], "block {k}");
        assert_eq!(y[BLOCK..], [0.5; BLOCK], "block {k}");
        let stopped = if k < FADE_BLOCKS { 3 } else { 4 };
        let f = reports(&mut e, MSG_NODE_FAULT);
        assert_eq!(f, [[stopped, FAULT_NOT_FINITE, 0, 0]], "block {k}");
        for slot in [3, 4] {
            assert!(!level(&mut e, slot).0.is_nan(), "sound {slot}, block {k}");
        }
    }
}

/// A graph with the most sounds there can be names every one, and the report holds them all.
// TRLC-LINKS: REQ-FW-237
#[test]
fn the_levels_name_the_most_sounds_a_graph_can_have() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "wire"));
    let slots = 0..32;
    let wires: Vec<_> = slots
        .clone()
        .map(|slot| node([slot, T_MODULE + 1, 0, 0], &[IN], &[BUF_GENERAL]))
        .collect();
    graph(&mut e, &wires);
    e.run(WAY, &sig::sine(1500.0, over(-20.0), BLOCK * 100), &[]);
    e.take();
    e.send(&[msg(OP_LEVELS, NONE, &[])]);
    let all = reports(&mut e, MSG_NODE_LEVELS);
    assert_eq!(all[0][0], 32);
    let named: Vec<u32> = all[0][1..].chunks(3).map(|sound| sound[0]).collect();
    assert_eq!(named, slots.collect::<Vec<_>>());
    for sound in all[0][1..].chunks(3) {
        let now = 10.0 * f32::from_bits(sound[1]).log10();
        assert!((now + 20.0).abs() < 0.2, "slot {}: {now}", sound[0]);
    }
}

/// The highest sample at the end of half a second (five time constants of the way back) after a word of the
/// guard's state held `value` before each of 41 blocks, 20 of them loud and one more soft (a loud one sets some of
/// the words anew), and the state that it reported last. Nothing passes the ceiling.
// TRLC-LINKS: REQ-FW-361
fn after_nonsense(word: u32, value: u32) -> (f32, u32) {
    let mut e = Sim::new();
    start(&mut e);
    let [soft, loud] = [0.5, 4.0].map(|amp| sig::sine(1500.0, amp, BLOCK));
    for x in [&soft, &loud, &soft]
        .iter()
        .zip([20, 20, 1])
        .flat_map(|(x, n)| std::iter::repeat_n(*x, n))
    {
        e.call("_shim_spoil_guard", &[word, value]);
        let (l, r) = e.run(WAY, x, x);
        check_ceiling(&l);
        check_ceiling(&r);
    }
    let mut told = states(&mut e);
    let x = sig::sine(1500.0, 0.5, BLOCK * SECOND / 2);
    let (y, _) = e.run(WAY, &x, &x);
    check_ceiling(&y);
    told.extend(states(&mut e));
    let last = told.last().copied().unwrap_or(GUARD_QUIET);
    (sig::peak(&y[y.len() - 10 * BLOCK..]), last)
}

/// The bits of what no word of the guard's state ever holds, or only at another moment.
// TRLC-LINKS: REQ-FW-361
fn nonsense() -> Vec<u32> {
    let numbers = [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1e30,
        -1.0,
        3.0,
        0.0,
    ];
    let counts = [31, 225, 376, 0x8000_0000, u32::MAX];
    numbers.iter().map(|v| v.to_bits()).chain(counts).collect()
}

/// Whatever a word of its state holds, nothing passes the ceiling, and what comes is a number. Afterwards
/// the guard is as good as new and says so, unless the word told it to shut.
// TRLC-LINKS: REQ-FW-361
#[test]
fn nonsense_in_its_state_lets_nothing_pass() {
    let values = nonsense();
    for word in 0..9 {
        let after = values.iter().map(|v| after_nonsense(word, *v));
        let open: Vec<_> = after.filter(|(peak, _)| *peak > 0.48).collect();
        // the power is far too high in two of them (an infinity, 1e30), and any other is put right; a state
        // may say shut
        let least = match word {
            1 => values.len() - 2,
            7 => 1,
            _ => values.len(),
        };
        assert!(open.len() >= least, "{word}: {}", open.len());
        assert!(open.iter().all(|o| o.1 == GUARD_QUIET), "{word}: {open:?}");
    }
}

/// The same while it fades out, where other words count: what went out last and the samples to silence.
// TRLC-LINKS: REQ-FW-361
#[test]
fn nonsense_while_it_shuts_lets_nothing_pass() {
    let far = [over(230.0); BLOCK];
    for (word, value) in (0..9).flat_map(|w| nonsense().into_iter().map(move |v| (w, v))) {
        let mut e = Sim::new();
        start(&mut e);
        e.run(WAY, &[0.5; BLOCK * 8], &[0.5; BLOCK * 8]);
        for _ in 0..12 {
            e.call("_shim_spoil_guard", &[word, value]);
            let (l, r) = e.run(WAY, &far, &far);
            check_ceiling(&l);
            check_ceiling(&r);
        }
    }
}

/// A second guard would share its state with the first.
// TRLC-LINKS: REQ-FW-361
#[test]
fn a_graph_has_one_guard() {
    let mut e = Sim::new();
    let guard = [T_GUARD, 0, 0, 2, 2, IN, IN + 1, OUT, OUT + 1];
    e.send(&[graph_begin()]);
    assert_eq!(e.ask([OP_NODE_ADD, 1], &guard), ST_OK);
    assert_eq!(e.ask([OP_NODE_ADD, 2], &guard), ST_NO_MEMORY);
}

/// Whatever the class of a sound says, the check of the levels touches never more than the four outputs that
/// a sound can have.
// TRLC-LINKS: REQ-FW-238, REQ-FW-055
#[test]
fn a_sound_that_claims_too_many_outputs_spoils_no_memory() {
    let mut e = Sim::new();
    two_wires(&mut e);
    assert_eq!(e.call("_shim_silenced", &[]).0, 4);
}

/// The level of a sound is the sum over its outputs.
// TRLC-LINKS: REQ-FW-237, REQ-FW-238
#[test]
fn the_level_counts_every_output() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "split"));
    let split = |slot, out| node([slot, T_MODULE + 1, 0, 0], &[IN], &[out, out + 1]);
    graph(&mut e, &[split(3, OUT), split(4, BUF_GENERAL)]);
    let x = sig::sine(1500.0, over(-20.0), BLOCK * SECOND / 4);
    e.run(WAY, &x, &x);
    let (now, _) = level(&mut e, 3);
    // the second output is twice as large: 10 log10(1 + 4)
    assert!((now + 20.0 - 6.99).abs() < 0.1, "{now}");
}
