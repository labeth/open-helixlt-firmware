//! What goes out of a DSP when nobody controls it, and the level it is told at its start.
use dsp_tests::eng::{Engine, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::sig;

/// Blocks without a new frame of the host after which the outputs fall silent (1 s), and those of the fade.
const PATIENCE: usize = 1500;
const FADE: usize = 8;

/// Blocks of a loud tone while the number of the host's last frame is `frame(block)`.
fn play(e: &mut Sim, out: u32, (blocks, frame): (usize, impl Fn(usize) -> u32)) -> Vec<f32> {
    let x = sig::sine(1500.0, 0.9, BLOCK);
    let one = |k| {
        e.call("_engine_host", &[frame(k)]);
        e.run([BUF_HW_IN, 0, out, 0], &x, &[]).0
    };
    (0..blocks).flat_map(one).collect()
}

/// The hardware of the host sends its last frame again and again when its program stands still. After a second the
/// outputs are silent, to the other DSP too, and with the next new frame the sound comes back, without a step.
// TRLC-LINKS: REQ-FW-426
#[test]
fn without_the_program_of_the_host_the_outputs_fall_silent() {
    for out in [BUF_HW_OUT, BUF_LINK_OUT + 15] {
        let mut e = Sim::new();
        let wire = node([1, 1, 0, 0], &[BUF_HW_IN], &[out]);
        e.send(&[graph_begin(), wire, graph_end()]);
        play(&mut e, out, (FADE, |k| k as u32));
        let y = play(&mut e, out, (PATIENCE + FADE + 10, |_| 99));
        let from = |block: usize| sig::peak(&y[block * BLOCK..][..BLOCK]);
        assert!(from(PATIENCE - 1) > 0.89, "silent too early");
        assert_eq!(sig::peak(&y[(PATIENCE + FADE + 1) * BLOCK..]), 0.0);
        let back = play(&mut e, out, (FADE + 2, |k| 100 + k as u32));
        assert!(sig::peak(&back[..BLOCK]) < 0.2, "a step");
        assert!(sig::peak(&back[FADE * BLOCK..]) > 0.89, "it stays silent");
    }
}

/// The number of a frame has 16 bits and begins anew; a pause just below a second changes nothing.
// TRLC-LINKS: REQ-FW-426
#[test]
fn a_host_that_is_slow_is_not_gone() {
    let mut e = Sim::new();
    let wire = node([1, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]);
    e.send(&[graph_begin(), wire, graph_end()]);
    play(&mut e, BUF_HW_OUT, (FADE, |_| 0xFFFF));
    let slow = |k: usize| (0xFFFF + k / (PATIENCE - 10)) as u32 & 0xFFFF;
    let y = play(&mut e, BUF_HW_OUT, (2 * PATIENCE, slow));
    let quiet = y.chunks(BLOCK).filter(|b| sig::peak(b) < 0.89).count();
    assert_eq!(quiet, 0);
}

/// The answer to HELLO says whether the outputs are held low: only the one word gives the full level.
// TRLC-LINKS: REQ-FW-428
#[test]
fn hello_tells_that_the_outputs_are_low() {
    let hello_with = |operands: &[u32]| {
        let mut e = Sim::new();
        e.send(&[msg(OP_HELLO, NONE, operands)]);
        let all = e.take();
        let answer = all.iter().find(|m| m[0] == MSG_HELLO).unwrap();
        (answer[1], answer[10])
    };
    assert_eq!(hello_with(&[2, 0, OUTPUT_FULL]), (9, 0));
    for low in [&[2][..], &[2, 0], &[2, OUTPUT_FULL], &[2, 0, 1], &[2, 0, 0]] {
        assert_eq!(hello_with(low), (9, 1), "{low:?}");
    }
}

/// What a DSP was told at its start holds until the next start: a HELLO with another number, other pins or another
/// level is refused and changes nothing. The same one again is answered again.
// TRLC-LINKS: REQ-FW-428, REQ-FW-420
#[test]
fn hello_changes_nothing_while_the_dsp_runs() {
    let mut e = Sim::new();
    let mut say = |operands: &[u32]| {
        e.send(&[msg(OP_HELLO, NONE, operands)]);
        e.take()
    };
    let first = say(&[2, 1]);
    assert_eq!(first[0][..4], [MSG_HELLO, 9, 1, 2]);
    for other in [&[2, 1, OUTPUT_FULL][..], &[1, 1], &[2, 3], &[2]] {
        let refused = [MSG_ACK, 3, 0, OP_HELLO, ST_BAD_ARG];
        assert_eq!(say(other), [refused], "{other:?}");
    }
    assert_eq!(say(&[2, 1]), first);
}
