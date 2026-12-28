//! The transport and the step sequencer: steps on the grid of the tempo, a host phase reference
//! (TP_SYNC, from MIDI clock or tap tempo) that is followed without skipped or repeated steps,
//! patterns and chains, and their notes. 60 s on the host build, a few seconds in the simulator.
use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::snd;

const G: u32 = BUF_GENERAL;
/// 13648.9... samples a beat: nothing lines up with samples.
const BPM: f32 = 211.0;

/// A step the engine reported and the block it came in: its place in the pattern, the pattern,
/// and the step of the transport.
#[derive(Debug, PartialEq)]
struct Step {
    block: usize,
    at: u32,
    pattern: u32,
    step: u32,
}

/// Runs `blocks` blocks of silence with `each(block, engine)` before each: the steps reported.
fn steps(
    e: &mut dyn Engine,
    blocks: usize,
    mut each: impl FnMut(usize, &mut dyn Engine),
) -> Vec<Step> {
    let mut all = Vec::new();
    for block in 0..blocks {
        each(block, e);
        e.run([0; 4], &[0.0; BLOCK], &[]);
        let reports = e.take().into_iter().filter(|m| m[0] == MSG_STEP);
        all.extend(reports.map(|m| Step {
            block,
            at: m[2],
            pattern: m[3],
            step: m[4],
        }));
    }
    all
}

fn blocks_of(secs: f64) -> usize {
    (secs * 48_000.0 / BLOCK as f64) as usize
}

/// A pattern of `n` steps with lane 0 on every step.
fn beats(id: u32, n: usize) -> Vec<u32> {
    pattern(id, &vec![vec![100]; n])
}

fn start(e: &mut dyn Engine, bpm: f32) {
    e.send(&[
        graph_begin(),
        graph_end(),
        beats(0, 16),
        chain(&[0]),
        transport(true, [bpm, 0.0], Some(0.0)),
    ]);
    e.take();
}

/// Seconds of a long run: the whole minute, or a part of it for a quick check.
fn long() -> f64 {
    if dsp_tests::quick() {
        10.0
    } else {
        60.0
    }
}

/// Step k is reported in the block that holds sample k x samples per step: no drift.
fn steps_on_the_grid(e: &mut dyn Engine, secs: f64) {
    start(e, BPM);
    let per_step = 48_000.0 * 60.0 / BPM as f64 / 4.0;
    let all = steps(e, blocks_of(secs), |_, _| {});
    assert!(all.len() as f64 >= secs * 48_000.0 / per_step - 1.0);
    for (k, s) in all.iter().enumerate() {
        let due = k as f64 * per_step / BLOCK as f64;
        assert_eq!((s.step, s.at), (k as u32, k as u32 % 16));
        assert!(
            (s.block as f64 - due).abs() <= 1.0,
            "step {k} in block {}: {due}",
            s.block
        );
    }
}

// TRLC-LINKS: REQ-FW-003, REQ-FW-213
#[test]
fn steps_stay_on_the_grid() {
    steps_on_the_grid(&mut Host::new(), long());
    steps_on_the_grid(&mut Sim::new(), 3.0);
}

fn sync_msg(bpm: f32, pos: f32) -> Vec<u32> {
    // play | sync (bit 2): the host's position as a phase reference
    let operands = [1 | 4, bpm.to_bits(), 0f32.to_bits(), pos.to_bits()];
    msg(OP_TRANSPORT, NONE, &operands)
}

/// The host's clock runs 0.05 % fast (MIDI clock from another device) and the host sends its
/// position once a beat, a block late or early at random (frame and block timing): the steps
/// follow the host's to within 1 ms and a block at the end, every step played once, none skipped.
fn follows_host_clock(e: &mut dyn Engine, secs: f64) {
    start(e, BPM);
    let host_bpm = BPM as f64 * 1.0005;
    let beat = 48_000.0 * 60.0 / host_bpm; // samples per host beat
    let (mut rng, mut next) = (0x1234_5678u32, 1u32);
    let all = steps(e, blocks_of(secs), |k, e| {
        let t = (k * BLOCK) as f64;
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let late = (rng >> 31) as f64 * BLOCK as f64; // 0 or one block late
        if t >= next as f64 * beat + late {
            e.send(&[sync_msg(host_bpm as f32, (t / beat * 4.0) as f32)]);
            next += 1;
        }
    });
    let numbers: Vec<u32> = all.iter().map(|s| s.step).collect();
    let consecutive: Vec<u32> = (0..all.len() as u32).collect();
    assert_eq!(numbers, consecutive);
    let last = all.last().unwrap();
    let off_ms = (last.block * BLOCK) as f64 / 48.0 - last.step as f64 * beat / 4.0 / 48.0;
    // free running, the steps would be 0.05 % x secs behind by now
    eprintln!(
        "host clock +0.05 %: step {} is {off_ms:+.3} ms from the host's after {secs} s",
        last.step
    );
    assert!(off_ms.abs() < 1.0 + BLOCK as f64 / 48.0, "{off_ms} ms");
}

// TRLC-LINKS: REQ-FW-003
#[test]
fn steps_follow_the_host_clock() {
    follows_host_clock(&mut Host::new(), long());
    follows_host_clock(&mut Sim::new(), 4.0);
}

/// (step of the pattern, pattern) of the first `n` steps at 1000 blocks a minute.
fn places(e: &mut dyn Engine, n: usize) -> Vec<(u32, u32)> {
    let all = steps(e, blocks_of(n as f64 * 60.0 / 300.0 / 4.0), |_, _| {});
    all.iter().map(|s| (s.at, s.pattern)).collect()
}

/// The patterns of a chain play in turn, each with its own length, and start over; a start begins
/// at the first one.
// TRLC-LINKS: REQ-FW-213
#[test]
fn a_chain_plays_its_patterns_in_turn() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        start(e, 300.0);
        e.send(&[beats(3, 2), beats(5, 3), chain(&[3, 5])]);
        let turn = [
            (0, 3),
            (1, 3),
            (0, 5),
            (1, 5),
            (2, 5),
            (0, 3),
            (1, 3),
            (0, 5),
        ];
        assert_eq!(places(e, 8), turn);
        e.send(&[
            transport(false, [300.0, 0.0], None),
            transport(true, [300.0, 0.0], Some(0.0)),
        ]);
        assert_eq!(places(e, 3), turn[..3]);
    }
}

/// The pattern that plays gets `to` steps before step `at` of its first round; what plays then:
/// 24 more steps.
fn after_a_change(e: &mut dyn Engine, [from, to, at]: [usize; 3], next: &[u32]) -> Vec<(u32, u32)> {
    start(e, 300.0);
    e.send(&[beats(0, from), beats(1, 4), chain(next)]);
    assert_eq!(places(e, at).len(), at);
    e.send(&[beats(0, to)]);
    places(e, 24)
}

/// A pattern that gets shorter or longer while it plays has its rounds where they would have been
/// with that length from the start, and the next pattern of the chain begins at the end of one.
// TRLC-LINKS: REQ-FW-448
#[test]
fn a_pattern_that_changes_its_length_stays_on_the_grid() {
    let check = |e: &mut dyn Engine, change: [usize; 3]| {
        let [_, to, at] = change;
        let alone: Vec<(u32, u32)> = (at..at + 24).map(|k| ((k % to) as u32, 0)).collect();
        assert_eq!(after_a_change(e, change, &[0]), alone, "{change:?}");
        // the round that holds the last step played goes to its end, then 4 steps of pattern 1
        let end = at.div_ceil(to) * to;
        let place = |k: usize| match k.checked_sub(end) {
            None => ((k % to) as u32, 0),
            Some(past) if past % (4 + to) < 4 => ((past % (4 + to)) as u32, 1),
            Some(past) => ((past % (4 + to) - 4) as u32, 0),
        };
        let chained: Vec<(u32, u32)> = (at..at + 24).map(place).collect();
        assert_eq!(after_a_change(e, change, &[0, 1]), chained, "{change:?}");
    };
    // (the simulator first, as in the other tests: each is locked while a test has it)
    let sim = &mut Sim::new();
    for change in [[16, 8, 11], [16, 8, 8], [16, 5, 16], [8, 16, 3]] {
        check(sim, change);
    }
    let host = &mut Host::new();
    for at in 1..=16 {
        for to in [1, 3, 8, 12, 16, 32] {
            check(host, [16, to, at]);
        }
    }
}

/// Without a chain there are no steps; without the transport either.
// TRLC-LINKS: REQ-FW-213
#[test]
fn an_empty_chain_is_silent() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        start(e, 300.0);
        e.send(&[chain(&[])]);
        assert_eq!(places(e, 4), []);
        e.send(&[chain(&[0]), transport(false, [300.0, 0.0], None)]);
        assert_eq!(places(e, 4), []);
    }
}

// TRLC-LINKS: REQ-FW-213
#[test]
fn bad_patterns_and_chains_are_refused() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        let patterns: [&[u32]; 7] = [
            &[16, 1, 1, 0],
            &[0, 0, 1, 0],
            &[0, 33, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[0, 1, 0, 0],
            &[0, 1, 9, 0, 0, 0],
            &[0, 16, 8, 0],
            &[0, u32::MAX, u32::MAX, 0],
        ];
        for a in patterns {
            assert_eq!(e.ask([OP_PATTERN_SET, NONE], a), ST_BAD_ARG, "{a:?}");
        }
        for a in [&[1u32][..], &[17], &[1, 16], &[u32::MAX, 0]] {
            assert_eq!(e.ask([OP_CHAIN_SET, NONE], a), ST_BAD_ARG, "{a:?}");
        }
        assert_eq!(e.ask([OP_SEQ_NOTES, NONE], &[36; 7]), ST_BAD_ARG);
    }
}

/// A step plays the notes of its lanes with their velocities on the nodes of the drum part.
// TRLC-LINKS: REQ-FW-213
#[test]
fn a_step_plays_its_lanes() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "tone"));
    e.send(&[
        graph_begin(),
        node(
            [1, T_MODULE + 1, PART_DRUMS, 0],
            &[],
            &[G, G + 1, G + 2, G + 3],
        ),
        node(
            [2, T_MODULE + 1, PART_SYNTH, 0],
            &[],
            &[G + 4, G + 5, G + 6, G + 7],
        ),
        graph_end(),
        pattern(0, &[vec![127, 0, 0], vec![0, 0, 127]]),
        chain(&[0]),
        msg(OP_SEQ_NOTES, NONE, &[36, 38, 50, 51, 52, 53, 54, 55]),
    ]);
    e.run([0; 4], &[0.0; BLOCK * 8], &[]);
    e.send(&[transport(true, [300.0, 0.0], Some(0.0))]);
    let first = |e: &mut Sim| {
        e.run_v(1, &[], &[G, G + 1, G + 4])
            .iter()
            .map(|c| c[0])
            .collect::<Vec<f32>>()
    };
    assert_eq!(first(&mut e), [36.0, 1.0, 0.0]);
    // a step is 2400 samples, 75 blocks (a drum gets no note off)
    e.run([0; 4], &[0.0; BLOCK * 75], &[]);
    assert_eq!(first(&mut e), [86.0, 2.0, 0.0]);
}
