// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! What the core waits for the FIR accelerator is no more than the limits reckon with (`ir_wait`): two cycles
//! for each word that a channel moves.

use dsp_tests::eng::Sim;
use soundpack::limits;

const READS: u32 = 8;
/// The words of the shim's channel in a block: its control block with the write back, its coefficients, the
/// window of its input, its outputs.
const WORDS: u64 = 13 + 992 + (992 + 31) + 34;
/// Those of the longest channel, 1856 taps in two passes; the second reads the window and the sums again.
const LONGEST: u32 = 13 + 1856 + (1856 + 31) + 34 + (32 + 31 + 32);

/// The cycles of reading the channel's coefficients `READS` times, and the last output of the channel.
// TRLC-LINKS: REQ-FW-221
fn read(e: &mut Sim, job: u32) -> (u64, f32) {
    let (out, cycles) = e.call("_shim_acc_read", &[job, READS]);
    (cycles, f32::from_bits(out))
}

#[test]
// TRLC-LINKS: REQ-FW-221
fn the_wait_for_the_accelerator_is_within_the_reckoned_one() {
    let mut e = Sim::new();
    let job = e.call("_shim_acc_new", &[]).0;
    assert_ne!(job, 0, "no memory");
    let (calm, before) = read(&mut e, job);
    assert_eq!(before, 0.0, "it has not run");
    e.call("_shim_acc_start", &[job]);
    let mut waited = 0;
    let ended = (0..60).any(|_| {
        let (cycles, out) = read(&mut e, job);
        waited += cycles - calm;
        out == 992.0
    });
    assert!(ended, "the channel ends, with the sum of its ones");
    println!("{waited} cycles for {WORDS} words, {calm} for the reads without the channel");
    // a read in nearly every cycle: most of the words meet one
    assert!((WORDS..=2 * WORDS).contains(&waited), "{waited}");
}

#[test]
// TRLC-LINKS: REQ-FW-221
fn the_limits_reckon_with_the_longest_channel() {
    let line = limits::TEXT
        .lines()
        .find_map(|l| l.strip_prefix("ir_wait = "));
    let reckoned: u32 = line.expect("ir_wait").parse().expect("a number");
    assert!(reckoned >= 2 * LONGEST, "{reckoned} for {LONGEST} words");
}
