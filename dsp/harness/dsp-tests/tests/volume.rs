// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The volume of the converter outputs: a value of the engine behind the graph and its guard.
use dsp_tests::eng::{Engine, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::sig;

/// A wire from the converter input to `out`.
// TRLC-LINKS: REQ-FW-432
fn wire(out: u32) -> [Vec<u32>; 3] {
    [
        graph_begin(),
        node([1, 1, 0, 0], &[BUF_HW_IN], &[out]),
        graph_end(),
    ]
}

/// An engine as it is after the start of a DSP, with a wire to `out` that plays.
// TRLC-LINKS: REQ-FW-432
fn started(out: u32) -> Sim {
    let mut e = Sim::new();
    e.call("_volume_start", &[0]);
    e.send(&wire(out));
    play(&mut e, out, 8);
    e.take();
    e
}

/// What comes out of `blocks` blocks of a constant 0.5.
// TRLC-LINKS: REQ-FW-432
fn play(e: &mut Sim, out: u32, blocks: usize) -> Vec<f32> {
    e.run([BUF_HW_IN, 0, out, 0], &vec![0.5; BLOCK * blocks], &[])
        .0
}

/// The largest step from one sample to the next.
// TRLC-LINKS: REQ-FW-432
fn step(y: &[f32]) -> f32 {
    y.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// Silence until the host has said how loud, then a ramp; a new one begins where the last one is.
// TRLC-LINKS: REQ-FW-432
#[test]
fn the_volume_is_nothing_until_it_is_set_and_moves_without_a_step() {
    let mut e = started(BUF_HW_OUT);
    assert_eq!(sig::peak(&play(&mut e, BUF_HW_OUT, 20)), 0.0);
    e.send(&[volume(1.0, 100.0)]);
    let up = play(&mut e, BUF_HW_OUT, 75);
    let half = up[up.len() - 1];
    assert!((0.24..0.26).contains(&half), "half way: {half}");
    e.send(&[volume(0.1, 20.0)]);
    let down = play(&mut e, BUF_HW_OUT, 40);
    assert!((down[0] - half).abs() < 0.001, "it begins elsewhere");
    assert!((down[down.len() - 1] - 0.05).abs() < 1e-6);
    e.send(&[volume(1.0, 0.0)]);
    let full = play(&mut e, BUF_HW_OUT, 2);
    assert!(step(&full) < 0.02, "a click");
    assert_eq!(full[BLOCK..], [0.5; BLOCK]);
}

/// A graph, one that is built and one that never ends its build leave the volume alone.
// TRLC-LINKS: REQ-FW-432
#[test]
fn no_graph_changes_the_volume() {
    let mut e = started(BUF_HW_OUT);
    e.send(&[volume(0.25, 0.0)]);
    play(&mut e, BUF_HW_OUT, 2);
    for change in [None, Some(volume(0.5, 0.0))] {
        let level = if change.is_some() { 0.25 } else { 0.125 };
        e.send(&[graph_begin()]);
        play(&mut e, BUF_HW_OUT, 10);
        e.send(&Vec::from_iter(change));
        assert_eq!(sig::peak(&play(&mut e, BUF_HW_OUT, 10)), 0.0);
        e.send(&wire(BUF_HW_OUT));
        let y = play(&mut e, BUF_HW_OUT, 20);
        assert_eq!(y[y.len() - 1], level);
        assert!(sig::peak(&y) <= level);
    }
}

/// Only 0 to 1 is a volume; anything else is refused, and the old one stays.
// TRLC-LINKS: REQ-FW-432
#[test]
fn a_volume_above_one_is_refused() {
    let mut e = started(BUF_HW_OUT);
    assert_eq!(e.ask([OP_VOLUME, NONE], &[0.5f32.to_bits(), 0]), 0);
    let bad = [1.000_000_1, -0.1, -0.0, f32::INFINITY, f32::NAN, -f32::NAN];
    let odd_ramps = [f32::NAN, f32::INFINITY].map(|ms| [0.9f32.to_bits(), ms.to_bits()]);
    for words in bad.map(|v| [v.to_bits(), 0]).iter().chain(&odd_ramps) {
        assert_eq!(e.ask([OP_VOLUME, NONE], words), ST_BAD_ARG, "{words:x?}");
    }
    assert_eq!(e.ask([OP_VOLUME, NONE], &[]), ST_BAD_ARG);
    assert_eq!(play(&mut e, BUF_HW_OUT, 2)[BLOCK..], [0.25; BLOCK]);
}

/// The way to the other DSP and to USB has no volume; every converter output has.
// TRLC-LINKS: REQ-FW-432
#[test]
fn the_volume_is_of_the_converter_outputs() {
    for (out, level) in [
        (BUF_HW_OUT, 0.0),
        (BUF_HW_OUT + 15, 0.0),
        (BUF_USB_OUT, 0.5),
        (BUF_LINK_OUT, 0.5),
    ] {
        let mut e = started(out);
        assert_eq!(sig::peak(&play(&mut e, out, 2)), level, "buffer {out}");
    }
}

/// Something writes over a word of the volume, or of its second copy: silence in the same block, one report, and
/// the next message of the host brings the sound back.
// TRLC-LINKS: REQ-FW-433
#[test]
fn an_overwritten_volume_is_silence() {
    for word in 0..8 {
        let mut e = started(BUF_HW_OUT);
        e.send(&[volume(0.125, 0.0)]);
        play(&mut e, BUF_HW_OUT, 2);
        e.take();
        e.call("_shim_volume_over", &[word, 0.75f32.to_bits()]);
        assert_eq!(sig::peak(&play(&mut e, BUF_HW_OUT, 10)), 0.0, "word {word}");
        let told = e.take();
        assert_eq!(told.len(), 1, "word {word}: {told:x?}");
        assert_eq!(told[0][..4], [MSG_NODE_FAULT, 4, NONE, FAULT_VOLUME]);
        e.send(&[volume(0.125, 0.0)]);
        assert_eq!(play(&mut e, BUF_HW_OUT, 2)[BLOCK..], [0.0625; BLOCK]);
    }
}

/// After the outputs were silent the volume comes in again from 0, and a slow ramp stays a slow one.
// TRLC-LINKS: REQ-FW-435
#[test]
fn the_volume_comes_in_again_after_a_silence() {
    let mut e = started(BUF_HW_OUT);
    e.send(&[volume(1.0, 0.0)]);
    play(&mut e, BUF_HW_OUT, 2);
    e.call("_volume_again", &[]);
    let again = play(&mut e, BUF_HW_OUT, 40);
    assert!(
        again[0].abs() < 1e-6 && step(&again) < 0.001,
        "from {}",
        again[0]
    );
    let half = again[15 * BLOCK];
    assert!((0.2..0.3).contains(&half), "after 10 ms: {half}");
    assert_eq!(again[39 * BLOCK], 0.5);
    e.send(&[volume(0.0, 0.0)]);
    play(&mut e, BUF_HW_OUT, 2);
    e.send(&[volume(1.0, 1000.0)]);
    play(&mut e, BUF_HW_OUT, 100);
    e.call("_volume_again", &[]);
    let slow = play(&mut e, BUF_HW_OUT, 100);
    assert!(slow[0].abs() < 1e-6 && step(&slow) < 0.001);
    let far = slow[slow.len() - 1];
    assert!((0.03..0.04).contains(&far), "after 67 of 933 ms: {far}");
}
