// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The looper against its rules (docs/dsp-protocol.md section 6): `looper_model.py` reckons from
//! the commands and the input what has to come out, sample by sample, and knows nothing of the
//! program's buffers, windows and folds.

use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::sig;
use std::process::Command;

const IDS: [u32; 4] = [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1];
/// Samples of a fade.
const FADE: usize = 192;
/// The test image (blocks/looper.c, DSP_TEST): frames of one channel, frames an undo clears in a block.
const CAPACITY: usize = 4096;
const SWEEP: usize = 256;

const RECORD: u32 = 1;
const OVERDUB: u32 = 2;
const PLAY: u32 = 3;
const STOP: u32 = 4;
const UNDO: u32 = 5;
const CLEAR: u32 = 6;
const REVERSE: u32 = 7;
const HALF: u32 = 8;
const ONCE: u32 = 9;
/// Not a command: parameter 2, the channels.
const CHANNELS: u32 = 10;

/// Commands with their operands, then the blocks that run after them.
type Step = (Vec<(u32, u32)>, usize);

struct Case {
    name: String,
    steps: Vec<Step>,
    dry: u32,
    level_db: f32,
}

/// A case with single commands, the input passing through, at 0 dB.
fn case(name: &str, steps: &[(u32, u32, usize)]) -> Case {
    Case {
        name: name.to_string(),
        steps: steps.iter().map(|s| (vec![(s.0, s.1)], s.2)).collect(),
        dry: 1,
        level_db: 0.0,
    }
}

fn bytes(x: &[&[f32]]) -> Vec<u8> {
    x.iter()
        .flat_map(|c| c.iter().flat_map(|v| v.to_le_bytes()))
        .collect()
}

/// What the rules say, for both channels.
fn expected(c: &Case, x: [&[f32]; 2]) -> [Vec<f32>; 2] {
    let steps: Vec<String> = c
        .steps
        .iter()
        .map(|(commands, blocks)| {
            let one = |(c, a): &(u32, u32)| format!("[{c}, {a}]");
            let all: Vec<String> = commands.iter().map(one).collect();
            format!("[[{}], {blocks}]", all.join(", "))
        })
        .collect();
    let script = format!(
        "{{\"capacity\": {CAPACITY}, \"sweep\": {SWEEP}, \"block\": {BLOCK}, \"fade\": {FADE}, \"count\": {}, \"dry\": {}, \"level\": {}, \"steps\": [{}]}}",
        c.name.starts_with("quick"),
        c.dry,
        10f64.powf(f64::from(c.level_db) / 20.0),
        steps.join(", ")
    );
    let dir = std::env::temp_dir().join(format!("looper-{}-{}", std::process::id(), c.name));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |n: &str| dir.join(n);
    std::fs::write(file("script.json"), script).unwrap();
    std::fs::write(file("in.f32"), bytes(&x)).unwrap();
    let model = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/looper_model.py");
    let done = Command::new("python3")
        .args(["-I", model])
        .args([file("script.json"), file("in.f32"), file("out.f32")])
        .status()
        .expect("python3");
    assert!(done.success(), "{}: no answer from the rules", c.name);
    let out: Vec<f32> = std::fs::read(file("out.f32"))
        .unwrap()
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    let (l, r) = out.split_at(out.len() / 2);
    [l.to_vec(), r.to_vec()]
}

fn looper(e: &mut dyn Engine, dry: u32, level_db: f32) {
    e.send(&[
        graph_begin(),
        node([1, 8, 0, 0], &IDS[..2], &IDS[2..]),
        param(1, 0, level_db),
        param(1, 1, dry as f32),
        graph_end(),
    ]);
    let z = [0.0f32; BLOCK * 20];
    e.run(IDS, &z, &z);
    e.take();
}

fn give(e: &mut dyn Engine, (c, a): (u32, u32)) {
    match c {
        CHANNELS => e.send(&[param(1, 2, a as f32)]),
        REVERSE | HALF => e.send(&[command(1, c, &[a])]),
        _ => e.send(&[command(1, c, &[])]),
    }
}

fn played(e: &mut dyn Engine, c: &Case, x: [&[f32]; 2]) -> [Vec<f32>; 2] {
    looper(e, c.dry, c.level_db);
    let (mut l, mut r, mut at) = (vec![], vec![], 0);
    for (commands, blocks) in &c.steps {
        for &one in commands {
            give(e, one);
        }
        let to = at + blocks * BLOCK;
        let (a, b) = e.run(IDS, &x[0][at..to], &x[1][at..to]);
        l.extend(a);
        r.extend(b);
        at = to;
        e.take();
    }
    [l, r]
}

/// Plays the case on noise, on the simulated DSP and in the host build, and compares both with
/// what the rules say.
fn check(c: &Case) {
    let n = c.steps.iter().map(|s| s.1).sum::<usize>() * BLOCK;
    let (x0, x1) = (sig::noise(0.5, n, 11), sig::noise(0.5, n, 12));
    let want = expected(c, [&x0, &x1]);
    // (overdubs on overdubs get loud, and a float less exact)
    let off = 2e-5 * sig::peak(&want[0]).max(1.0);
    for (k, e) in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()]
        .into_iter()
        .enumerate()
    {
        let got = played(e, c, [&x0, &x1]);
        for side in 0..2 {
            assert_eq!(got[side].len(), want[side].len());
            let bad = (0..n).find(|&i| (got[side][i] - want[side][i]).abs() > off);
            assert!(
                bad.is_none(),
                "{} on the {}, side {side}: sample {bad:?} is {}, not {}",
                c.name,
                ["simulated DSP", "host"][k],
                got[side][bad.unwrap()],
                want[side][bad.unwrap()]
            );
        }
    }
}

/// Backwards at half speed, a place between two frames is the middle of the two.
// TRLC-LINKS: REQ-FW-442
#[test]
fn between_two_frames_both_ways() {
    check(&case(
        "between",
        &[
            (RECORD, 0, 16),
            (PLAY, 0, 8),
            (HALF, 1, 10),
            (REVERSE, 1, 70),
        ],
    ));
}

/// "Play once" ends with an overdub: the loop goes on past its end.
// TRLC-LINKS: REQ-FW-444
#[test]
fn an_overdub_ends_play_once() {
    check(&case(
        "once",
        &[
            (RECORD, 0, 16),
            (PLAY, 0, 20),
            (ONCE, 0, 7),
            (OVERDUB, 0, 40),
            (PLAY, 0, 20),
        ],
    ));
}

/// "Play once" backwards at half speed ends between two frames; at full speed an overdub writes
/// every frame all the same.
// TRLC-LINKS: REQ-FW-447
#[test]
fn an_overdub_writes_after_half_speed() {
    let mut c = case(
        "whole-frames",
        &[
            (RECORD, 0, 16),
            (PLAY, 0, 20),
            (REVERSE, 1, 7),
            (ONCE, 0, 40),
            (HALF, 0, 7),
            (OVERDUB, 0, 20),
            (PLAY, 0, 20),
        ],
    );
    c.steps[2].0.push((HALF, 1));
    check(&c);
}

/// At half speed an overdub hears the loop as it was: its own input comes the next time round.
// TRLC-LINKS: REQ-FW-445
#[test]
fn an_overdub_does_not_hear_itself() {
    for way in [0, 1] {
        let mut c = case(
            "itself",
            &[
                (RECORD, 0, 16),
                (PLAY, 0, 8),
                (HALF, 1, 10),
                (OVERDUB, 0, 50),
                (PLAY, 0, 40),
            ],
        );
        c.steps[2].0.push((REVERSE, way));
        c.steps[4].0.push((HALF, 0));
        check(&c);
    }
}

/// A take that fills the memory plays from the next sample on, in time.
// TRLC-LINKS: REQ-FW-446
#[test]
fn a_take_that_fills_the_memory() {
    check(&case(
        "full",
        &[
            (RECORD, 0, 100),
            (PLAY, 0, 10),
            (CLEAR, 0, 7),
            (CHANNELS, 1, 7),
            (RECORD, 0, 140),
            (OVERDUB, 0, 140),
            (UNDO, 0, 20),
            (PLAY, 0, 10),
        ],
    ));
    check(&case(
        "full-at-half-speed",
        &[
            (HALF, 1, 7),
            (RECORD, 0, 100),
            (OVERDUB, 0, 20),
            (PLAY, 0, 9),
            (HALF, 0, 100),
        ],
    ));
}

/// The switches of the last report.
fn switches(e: &mut dyn Engine) -> u32 {
    let mut reports = e.take().into_iter().filter(|m| m[0] == MSG_LOOPER);
    reports.next_back().expect("a report")[6]
}

/// A report has the direction and the speed that hold: an overdub keeps its direction.
// TRLC-LINKS: REQ-FW-451
#[test]
fn reports_have_the_switches_that_hold() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        looper(e, 1, 0.0);
        let steps = [
            ((RECORD, 0), 0),
            ((OVERDUB, 0), 0),
            ((REVERSE, 1), 0), // an overdub keeps its direction
            ((HALF, 1), 2),
            ((PLAY, 0), 2),
            ((REVERSE, 1), 3),
            ((HALF, 0), 1),
        ];
        for (one, want) in steps {
            give(e, one);
            e.run(IDS, &[0.1; 10 * BLOCK], &[0.1; 10 * BLOCK]);
            assert_eq!(switches(e), want, "after {one:?}");
        }
    }
}

/// xorshift32
struct Rng(u32);

impl Rng {
    fn below(&mut self, m: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 % m
    }
}

/// Every command, the common ones more often.
const DRAW: [u32; 18] = [
    RECORD, RECORD, RECORD, OVERDUB, OVERDUB, PLAY, PLAY, PLAY, STOP, UNDO, UNDO, CLEAR, REVERSE,
    REVERSE, HALF, HALF, ONCE, CHANNELS,
];

/// A take, then `steps` moments with one or two commands each, at least a fade apart.
fn random_case(seed: u32, steps: usize) -> Case {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9) | 1);
    let mut c = case("random", &[(RECORD, 0, 20), (PLAY, 0, 30)]);
    c.name = format!("random-{seed}");
    c.dry = seed % 2;
    c.level_db = [0.0, -6.0][(seed / 2 % 2) as usize];
    for _ in 0..steps {
        let commands = (0..1 + rng.below(4) / 3)
            .map(|_| {
                let code = DRAW[rng.below(18) as usize];
                (code, rng.below(2) + u32::from(code == CHANNELS))
            })
            .collect();
        let long = rng.below(4) == 0;
        c.steps
            .push((commands, 7 + rng.below(if long { 90 } else { 14 }) as usize));
    }
    c
}

/// Random commands, at least a fade apart or at the same moment.
// TRLC-LINKS: REQ-FW-074, REQ-FW-075
#[test]
fn random_commands() {
    for seed in [1, 2, 3, 4, 5, 6] {
        check(&random_case(seed, 60));
    }
}

/// `steps` moments with one or two commands each, most of them within the fade of the one before,
/// on takes, loops and overdubs that are shorter than a fade as often as not.
fn quick_case(seed: u32, steps: usize) -> Case {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9) | 1);
    let mut c = case("quick", &[]);
    c.name = format!("quick-{seed}");
    c.dry = seed % 2;
    for _ in 0..steps {
        let commands = (0..1 + rng.below(4) / 2)
            .map(|_| {
                let code = DRAW[rng.below(18) as usize];
                (code, rng.below(2) + u32::from(code == CHANNELS))
            })
            .collect();
        let most = [3, 8, 8, 40][rng.below(4) as usize];
        c.steps.push((commands, 1 + rng.below(most) as usize));
    }
    c
}

// TRLC-LINKS: REQ-FW-440, REQ-FW-441, REQ-FW-443
#[test]
fn quick_commands_and_short_loops() {
    for seed in 1..=6 {
        check(&quick_case(seed, 150));
    }
}

/// A command that would let the loop jump or stop waits while the start of the loop is mixed, and the last one counts.
// TRLC-LINKS: REQ-FW-443
#[test]
fn jumps_wait_for_the_start_of_the_loop() {
    for (first, last) in [(ONCE, ONCE), (STOP, PLAY), (PLAY, STOP)] {
        let steps = [
            (RECORD, 0, 20),
            (OVERDUB, 0, 1),
            (first, 0, 2),
            (last, 0, 30),
        ];
        check(&case(&format!("wait-{first}-{last}"), &steps));
    }
}

/// A take, an overdub and a loop that are shorter than a fade: the take mixes its whole length with
/// what follows; an overdub ends from as loud as it has become; the end of one runs on over its own
/// start as often as it takes.
// TRLC-LINKS: REQ-FW-441, REQ-FW-443
#[test]
fn shorter_than_a_fade() {
    // a take of 96 frames, an overdub of 32 in it, one of two rounds, one round of a loop of 192
    let short = [
        (RECORD, 0, 3),
        (PLAY, 0, 30),
        (OVERDUB, 0, 1),
        (PLAY, 0, 20),
    ];
    let rounds = [(RECORD, 0, 3), (OVERDUB, 0, 6), (STOP, 0, 9), (PLAY, 0, 20)];
    let one = [
        (RECORD, 0, 6),
        (PLAY, 0, 12),
        (OVERDUB, 0, 6),
        (PLAY, 0, 20),
        (UNDO, 0, 20),
    ];
    check(&case("short", &short));
    check(&case("rounds", &rounds));
    check(&case("one-round", &one));
}

/// Commands of every kind that start and stop: with what fades out, what fades in, the seam and
/// both ends of an overdub. (The random commands have more of the same.)
// TRLC-LINKS: REQ-FW-440, REQ-FW-441, REQ-FW-443
#[test]
fn starts_and_stops_fade() {
    check(&case(
        "fades",
        &[
            (RECORD, 0, 30),
            (PLAY, 0, 40),
            (STOP, 0, 10),
            (PLAY, 0, 12),
            (ONCE, 0, 40),
            (PLAY, 0, 7),
            (OVERDUB, 0, 37),
            (PLAY, 0, 50),
            (UNDO, 0, 20),
            (OVERDUB, 0, 9),
            (STOP, 0, 20),
            (OVERDUB, 0, 20),
            (CLEAR, 0, 9),
        ],
    ));
}

/// A tone with a period of 96 samples, so that it runs through the ends of a loop of whole blocks
/// as if they were not there.
fn endless(n: usize) -> Vec<f32> {
    let turn = 2.0 * std::f64::consts::PI / 96.0;
    (0..n)
        .map(|i| (0.4 * ((i % 96) as f64 * turn + 0.7).sin()) as f32)
        .collect()
}

/// What the loop plays, without the input, for commands on that tone or on silence.
fn on_the_tone(e: &mut dyn Engine, steps: &[(u32, bool, usize)]) -> Vec<f32> {
    looper(e, 0, 0.0);
    let n = steps.iter().map(|s| s.2).sum::<usize>() * BLOCK;
    let (tone, silence) = (endless(n), vec![0.0; n]);
    let (mut out, mut at) = (vec![], 0);
    for &(code, sounds, blocks) in steps {
        give(e, (code, 0));
        let x = &(if sounds { &tone } else { &silence })[at..at + blocks * BLOCK];
        out.extend(e.run(IDS, x, x).0);
        at += blocks * BLOCK;
        e.take();
    }
    out
}

/// No dip and no bump: a tone that lasts over the seam, and one overdubbed for exactly one
/// round, come back as they were played, over the ends too. Nothing but the tone is needed to
/// know what is right.
// TRLC-LINKS: REQ-FW-441, REQ-FW-443
#[test]
fn a_tone_over_the_ends_comes_back_as_it_was() {
    let cases: [&[(u32, bool, usize)]; 3] = [
        &[(RECORD, true, 30), (PLAY, true, 30), (PLAY, false, 90)],
        &[(RECORD, true, 30), (STOP, true, 30), (PLAY, false, 120)],
        &[
            (RECORD, false, 30),
            (PLAY, false, 30),
            (OVERDUB, true, 30),
            (PLAY, true, 30),
            (PLAY, false, 90),
        ],
    ];
    for steps in cases {
        for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
            let out = on_the_tone(e, steps);
            let tone = endless(out.len());
            let from = out.len() - 80 * BLOCK;
            let worst = (from..out.len()).fold(0f32, |m, i| m.max((out[i] - tone[i]).abs()));
            assert!(worst < 4e-4, "{steps:?}: {worst} from the tone");
        }
    }
}

fn largest_step(x: &[f32]) -> f32 {
    x.windows(2).fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

/// What is asked for at block b: a loop with an overdub first, then something else in every block.
fn within_a_fade(b: usize, rng: &mut Rng) -> Option<(u32, u32)> {
    match b {
        0 => Some((RECORD, 0)),
        40 => Some((OVERDUB, 0)),
        85 => Some((PLAY, 0)),
        _ if b > 100 => {
            let code = [PLAY, STOP, ONCE, REVERSE, HALF, UNDO][rng.below(6) as usize];
            Some((code, rng.below(2)))
        }
        _ => None,
    }
}

/// What the looper plays of x with these commands.
fn played_within_a_fade(e: &mut dyn Engine, x: &[f32], seed: u32) -> Vec<f32> {
    let mut rng = Rng(seed);
    looper(e, 0, 0.0);
    let mut out = vec![];
    for (b, x) in x.chunks(BLOCK).enumerate() {
        if let Some(command) = within_a_fade(b, &mut rng) {
            give(e, command);
        }
        out.extend(e.run(IDS, x, x).0);
        e.take();
    }
    out
}

/// Commands in every block, so that fades meet fades: no step is above what the tones and the
/// fades of two sounds make together (without the fades a step has the height of the loop, 0.6).
// TRLC-LINKS: REQ-FW-440, REQ-FW-441, REQ-FW-443
#[test]
fn fades_within_a_fade() {
    // 0.3 at 210 Hz: 0.0083 a sample; the loop has it once more from an overdub
    let x = sig::sine(210.0, 0.3, 1500 * BLOCK);
    let limit = 2.0 * (0.0083 + 0.6 / FADE as f32) + 0.0083;
    for seed in 1..=4 {
        for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
            let step = largest_step(&played_within_a_fade(e, &x, seed));
            assert!(step < limit, "seed {seed}: a step of {step}, limit {limit}");
        }
    }
}

/// A new take right after CLEAR: what still fades is not taken from frames that are written over.
// TRLC-LINKS: REQ-FW-440
#[test]
fn a_new_take_while_the_old_one_fades() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        let steps = [
            (RECORD, true, 30),
            (PLAY, true, 41),
            (CLEAR, true, 0),
            (RECORD, true, 20),
        ];
        let out = on_the_tone(e, &steps);
        let step = largest_step(&out);
        assert!(step < 0.4 * 0.0655 + 0.4 / FADE as f32 + 1e-3, "{step}");
        assert!(sig::peak(&out[78 * BLOCK..]) == 0.0);
    }
}
