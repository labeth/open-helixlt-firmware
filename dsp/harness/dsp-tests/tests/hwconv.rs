//! The hardware layer's TDM conversions (engine/hw_tdm.s) and the runtime's buffer loops
//! (asm/eng_kern.s: the link copies, mix adds and fades): bit-exact against their rules, and
//! their cycles.
use dsp_tests::one::Held;
use dsp_tests::proto::OUTPUT_FULL;
use dsp_tests::run;
use sound_bench::sim::{Bank, Dsp};
use soundpack::limits;

const BLK: usize = 32;
const SLOTS: usize = 8;
const N: usize = BLK * SLOTS;

/// The powers of two of the two levels (engine/hw_line.c).
const FULL: u32 = 31;
const LOW: u32 = 24;

/// FLOAT R BY -31: the word as a two's complement integer over 2^31. FLOAT rounds at 40 bits
/// (PGR 11-35), which holds every 32-bit word exactly; the 32-bit store then drops the low 8
/// bits of the 40-bit result, so the magnitude is truncated to 24 bits.
fn tdm_in_ref(w: u32) -> f32 {
    let v = w as i32 as f64 / 2147483648.0; // exact
    f64::from_bits(v.to_bits() & !((1u64 << 29) - 1)) as f32 // 52 - 23 bits dropped: exact
}

/// FIX F BY 31 with ALUSAT: x * 2^31 rounded to nearest even, saturated to 32 bits.
fn fix_ref(x: f32) -> i32 {
    if x.is_nan() {
        return -1; // all ones (PGR 11-32)
    }
    let v = (x as f64 * 2147483648.0).round_ties_even();
    v.clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

/// What the converters get: never above the ceiling of the outputs, whatever the engine's buffer holds.
fn tdm_out_ref(x: f32) -> u32 {
    let ceiling = (limits::CEILING_PERCENT as f32 / 100.0) as f64 * 2147483648.0;
    fix_ref(x).clamp(-ceiling as i32, ceiling as i32) as u32
}

/// usb_out's rule (spec 05 §3.3 alignment marker): bit 0 of slot 0 set, of the other slots clear.
fn usb_ref(x: f32, slot: usize) -> u32 {
    let w = fix_ref(x) as u32;
    if slot == 0 {
        w | 1
    } else {
        w & !1
    }
}

/// Engine-side samples with the edge cases of FIX: saturation at and above +-1.0, ties of the
/// rounding (odd multiples of 2^-32), signed zeros, tiny values, and pseudo-random values.
fn samples() -> Vec<f32> {
    let mut v = vec![
        1.0,
        -1.0,
        1.5,
        -1.5,
        0.999_999_94,
        -0.999_999_94,
        0.0,
        -0.0,
        1e-30,
        -1e-30,
        2.5 / 2147483648.0,
        -2.5 / 2147483648.0,
        3.5 / 2147483648.0,
        -3.5 / 2147483648.0,
        0.5 / 2147483648.0,
        1.5 / 2147483648.0,
        1e9,
        -1e9,
    ];
    let mut s = 0x1234_5678u32;
    while v.len() < N {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let m = ((s >> 9) as f32) / 8_388_608.0; // [0, 1)
        let e = [1.0, 0.25, 1.0 / 64.0, 1.0 / 4096.0, 1.0 / 1_048_576.0][(s & 7) as usize % 5];
        v.push(if s & 0x100 != 0 { m * e } else { -m * e } * 1.1);
    }
    v
}

/// The engine buffer words `f` of `_hw_tdm_in` against the rule, from the TDM words.
fn check_in_slots(f: &[f32], words: &[u32]) {
    for c in 0..SLOTS {
        for k in 0..BLK {
            let want = tdm_in_ref(words[k * SLOTS + c]);
            assert_eq!(
                f[c * BLK + k].to_bits(),
                want.to_bits(),
                "in c{c} k{k}: {} vs {want}",
                f[c * BLK + k]
            );
        }
    }
}

/// The TDM words `w` of an output conversion against `want(slot, k)`: (word, sample).
fn check_out_slots(what: &str, w: &[u32], want: impl Fn(usize, usize) -> (u32, f32)) {
    for c in 0..SLOTS {
        for k in 0..BLK {
            let (word, x) = want(c, k);
            assert_eq!(w[k * SLOTS + c], word, "{what} c{c} k{k}: {x}");
        }
    }
}

/// Every place of the block is held to the ceiling, the first, the last and both of the loop.
// TRLC-LINKS: REQ-FW-361
#[test]
fn every_word_is_clipped() {
    let mut d = run::dsp();
    let (buf, back) = (d.alloc(Bank::B2, N), d.alloc(Bank::B1, N));
    for loud in [f32::MAX, -f32::MAX] {
        d.write_f32(buf, &[loud; N]);
        d.call("_hw_tdm_out", &[buf, back, FULL]).unwrap();
        let w = d.read_u32(back, N);
        check_out_slots("loud", &w, |_, _| (tdm_out_ref(loud), loud));
        d.call("_hw_tdm_out", &[buf, back, LOW]).unwrap();
        let low = tdm_out_ref(loud) as i32 >> (FULL - LOW);
        let w = d.read_u32(back, N);
        check_out_slots("low", &w, |_, _| (low as u32, loud));
    }
}

/// The low 8 bits of each word repeat the sign of the next one; the rest stays, and the word behind the block.
// TRLC-LINKS: REQ-FW-368
#[test]
fn every_word_ends_with_the_sign_of_the_next() {
    let mut d = run::dsp();
    let at = d.alloc(Bank::B1, N + 2);
    // every pair of signs at both places of the loop, with all, some and none of the low bits set
    let words: Vec<u32> = (0..N as u32 + 2)
        .map(|i| i.wrapping_mul(0x9E37_79B9) ^ (i >> 3) << 31)
        .collect();
    for flip in [0, u32::MAX] {
        let words: Vec<u32> = words.iter().map(|w| w ^ flip).collect();
        d.write_u32(at, &words);
        let cycles = d.call("_hw_tdm_signs", &[at]).unwrap();
        let sign = |w: u32| (w as i32 >> 31) as u32 & 0xFF;
        let pairs = words.windows(2).take(N);
        let mut want: Vec<u32> = pairs.map(|p| p[0] & !0xFF | sign(p[1])).collect();
        want.extend(&words[N..]); // nothing past the block
        assert_eq!(d.read_u32(at, N + 2), want);
        eprintln!("hw_tdm_signs: {cycles} cycles");
        assert!(cycles < 900, "{cycles} cycles");
    }
}

/// A line to the converters as its words go out, block after block, from the two buffers of the board in turn.
struct Line {
    d: Held<'static, Dsp>,
    src: u32,
    scale: u32,
    blocks: [u32; 2],
    count: usize,
    words: Vec<u32>,
}

impl Line {
    /// With the level that the word of HELLO asks for.
    fn new(word: u32) -> Self {
        let mut d = run::dsp();
        let scale = scale_of(&mut d, word);
        let src = d.alloc(Bank::B2, N);
        let blocks = [0; 2].map(|_| d.alloc(Bank::B1, N + SLOTS));
        for b in blocks {
            d.write_u32(b, &[0; N + SLOTS]);
        }
        let (count, words) = (0, vec![]);
        Line {
            d,
            src,
            scale,
            blocks,
            count,
            words,
        }
    }

    /// Sends a block; `x` gives the sample of a slot in a frame.
    fn send(&mut self, x: impl Fn(usize, usize) -> f32) {
        let samples: Vec<f32> = (0..N).map(|e| x(e / BLK, e % BLK)).collect();
        self.d.write_f32(self.src, &samples);
        let to = self.blocks[self.count % 2];
        let before = self.blocks[(self.count + 1) % 2];
        let of = [to, before, self.src, self.scale];
        self.d.call("_line_out", &of).unwrap();
        self.words.extend(self.d.read_u32(to, N));
        self.count += 1;
    }

    /// What a converter of 24 bits hears for which every word comes `late` bits late, or too early if below 0.
    fn heard(&self, late: i32) -> Vec<f64> {
        let line = [&self.words[..], &[0]].concat();
        line.windows(3)
            .map(|w| {
                // the word before, the one that is expected, and the next
                let at = |k: usize| (w[k] as u64) << 32 | w[k + 1] as u64;
                let word = if late < 0 {
                    at(1) << -late >> 32
                } else {
                    at(0) >> late
                };
                (word as u32 as i32 >> 8) as f64 / 8_388_608.0
            })
            .collect()
    }
}

/// Small samples of both signs in every slot, in every order, over four blocks: a converter for which the words come
/// up to 8 bits late hears each with its own sign and quieter, the first and the last word of a block as well.
// TRLC-LINKS: REQ-FW-368
#[test]
fn a_line_that_comes_late_is_quieter_and_never_loud() {
    let quiet = |block: usize, slot: usize, k: usize| {
        let negative = !(block * 5 + k * 3 + slot * slot + k * slot).is_multiple_of(3);
        let size = 1e-4 + (slot + k) as f32 * 1e-5;
        if negative {
            -size
        } else {
            size
        }
    };
    let mut line = Line::new(OUTPUT_FULL);
    (0..4).for_each(|b| line.send(|slot, k| quiet(b, slot, k)));
    // the sound comes a frame later: the first word of the first sample is word 8
    let sent = |i: usize| {
        let at = i - SLOTS;
        quiet(at / N, at % SLOTS, at % N / SLOTS) as f64
    };
    for late in 0..=8 {
        let heard = line.heard(late);
        assert_eq!(heard.len(), 4 * N - 1);
        assert_eq!(heard[..SLOTS - 1], [0.0; SLOTS - 1]);
        for (i, v) in heard.iter().enumerate().skip(SLOTS - 1) {
            let want = sent(i + 1) / f64::from(1 << late);
            assert!(
                (v - want).abs() < 3e-7,
                "{late} late, word {}: {v} for {want}",
                i + 1
            );
        }
    }
}

/// The frame delay with which the board's program sends (engine/board_dsp.h).
fn sent_delay() -> i32 {
    let header = std::fs::read_to_string(run::dsp_dir().join("engine/board_dsp.h")).unwrap();
    let mut lines = header.lines();
    let value = lines.find_map(|l| l.strip_prefix("#define AUDIO_MFD_TX "));
    let digits = value.expect("AUDIO_MFD_TX").trim().trim_end_matches('u');
    digits.parse().expect("a number")
}

/// Nobody has measured whether the converters expect the first bit with the frame sync (0) or one clock after it
/// (1). With the delay that we send, each of them hears every sample with its sign and not above its level: the
/// right one, or half of it. Sent with a delay of 0, a converter that expects 1 would hear them doubled, and a loud
/// one with the wrong sign.
// TRLC-LINKS: REQ-FW-425
#[test]
fn both_formats_of_a_converter_are_harmless() {
    let sample = |slot: usize, k: usize| {
        let size = [2e-4, 0.03, 0.6, 0.9][(slot + k) % 4];
        if (slot * 3 + k) % 5 < 3 {
            -size
        } else {
            size
        }
    };
    let mut line = Line::new(OUTPUT_FULL);
    (0..3).for_each(|_| line.send(sample));
    let sent = line.heard(0);
    let harmless = |delay: i32, expected: i32| {
        let heard = line.heard(delay - expected);
        let sound = sent.iter().zip(&heard).skip(SLOTS);
        let bad = sound.filter(|(s, h)| *s * *h <= 0.0 || h.abs() > s.abs() + 3e-7);
        bad.count() == 0
    };
    let ours = sent_delay();
    assert_eq!([0, 1].map(|expected| harmless(ours, expected)), [true; 2]);
    assert!(!harmless(0, 1), "the test does not hear a doubled sample");
}

/// The level that a word of HELLO gives, as a power of two.
fn scale_of(d: &mut Dsp, word: u32) -> u32 {
    d.call_ret("_line_scale", &[word]).unwrap().1
}

/// Only the one word gives the full level. With any other the loudest sample is 42 dB down, and also a converter for
/// which it comes a bit too early, and so doubled, hears it with its sign and more than 36 dB below full scale.
// TRLC-LINKS: REQ-FW-428
#[test]
fn until_the_format_is_known_the_outputs_are_low() {
    let words = [0, 1, OUTPUT_FULL ^ 1, OUTPUT_FULL << 8, u32::MAX];
    let mut d = run::dsp();
    assert_eq!(scale_of(&mut d, OUTPUT_FULL), FULL);
    assert_eq!(words.map(|w| scale_of(&mut d, w)), [LOW; 5]);
    drop(d);
    let mut line = Line::new(0);
    let sign = |slot: usize, k: usize| if (slot * 3 + k) % 5 < 3 { -1.0 } else { 1.0 };
    (0..3).for_each(|_| line.send(|slot, k| sign(slot, k) * f32::MAX));
    for late in -1..=8 {
        let heard = line.heard(late);
        let most = heard.iter().fold(0.0, |m: f64, v| m.max(v.abs()));
        assert!(most < 10f64.powf(-36.0 / 20.0), "{late}: {most}");
        // (the first is word 1)
        let sound = (1..).zip(&heard).skip(SLOTS);
        // (the sound comes a frame later)
        let sent = |i: usize| f64::from(sign(i % SLOTS, (i / SLOTS + BLK - 1) % BLK));
        let bad = sound.filter(|(i, v)| **v * sent(*i) <= 0.0);
        assert_eq!(bad.count(), 0, "{late}");
    }
}

/// Silence stays silence to the last bit, and all channels low go out low: no bit of the filling is heard.
// TRLC-LINKS: REQ-FW-368
#[test]
fn a_silent_line_is_all_zeros() {
    let mut line = Line::new(OUTPUT_FULL);
    line.send(|_, _| 0.0);
    line.send(|_, _| 0.0);
    assert_eq!(line.words, vec![0; 2 * N]);
    line.send(|_, _| -0.5);
    let to = line.blocks[0];
    line.d.call("_line_silence", &[to]).unwrap();
    assert_eq!(line.d.read_u32(to, N + SLOTS), vec![0; N + SLOTS]);
}

/// The link copies: LINK_CH x DSP_BLOCK = 512 words (block 2 -> block 1), and short ones
/// (from the TDM words at `tdm` into `back`); the cycles of the long one.
fn link_copies(d: &mut Dsp, words: &[u32], (tdm, back): (u32, u32)) -> u64 {
    let src = d.alloc(Bank::B2, 512);
    let dst = d.alloc(Bank::B1, 513);
    let long: Vec<u32> = (0..512u32).map(|i| i.wrapping_mul(0x9E37_79B9)).collect();
    d.write_u32(src, &long);
    d.write_u32(dst + 512, &[0xDEAD_BEEF]);
    let cyc_cp = d.call("_eng_copy", &[dst, src, 512]).unwrap();
    let got = d.read_u32(dst, 513);
    assert_eq!(got[..512], long[..]);
    assert_eq!(got[512], 0xDEAD_BEEF, "copy: wrote past n");
    for n in [4u32, 8, 100] {
        d.write_u32(back, &vec![0; N + 1]);
        d.call("_eng_copy", &[back, tdm, n]).unwrap();
        let got = d.read_u32(back, n as usize + 1);
        assert_eq!(got[..n as usize], words[..n as usize], "copy n {n}");
        assert_eq!(got[n as usize], 0, "copy n {n}: wrote past n");
    }
    cyc_cp
}

/// The sum of any number of words from an even or an odd address on, modulo 2^32; the words before and behind them do
/// not count. It runs twice in each block of a neural model, so it takes half a cycle a word.
// TRLC-LINKS: REQ-FW-207, REQ-FW-055
#[test]
fn a_sum_counts_each_word_once() {
    const MOST: usize = 272;
    let mut d = run::dsp();
    let at = d.alloc(Bank::B2, MOST + 2);
    let words: Vec<u32> = (1..=MOST as u32 + 2)
        .map(|k| k.wrapping_mul(0x9E37_79B9))
        .collect();
    d.write_u32(at, &words);
    for from in 0..2 {
        for n in (0..=12).chain([125, 271, MOST]) {
            let (cycles, got) = d
                .call_ret("_mem_sum", &[at + from as u32, n as u32])
                .unwrap();
            let sum = |s: u32, w: &u32| s.wrapping_add(*w);
            assert_eq!(got, words[from..from + n].iter().fold(0, sum), "{n} words");
            assert!(cycles < n as u64 / 2 + 70, "{n} words: {cycles} cycles");
        }
    }
}

// TRLC-LINKS: REQ-FW-006, REQ-FW-123
#[test]
fn tdm_in_out_and_copy() {
    let mut d = run::dsp();
    // as on the board: TDM buffers in block 1, engine buffers in block 2
    let tdm = d.alloc(Bank::B1, N + 1);
    let buf = d.alloc(Bank::B2, N + 1);
    let back = d.alloc(Bank::B1, N + 1);
    let mut words: Vec<u32> = (0..N as u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 8) << 8)
        .collect();
    // full-scale and low-bit words: the rounding of FLOAT (24-bit mantissa)
    words[0] = 0x8000_0000;
    words[1] = 0x7FFF_FFFF;
    words[2] = 0xFFFF_FFFF;
    words[3] = 0x0000_0001;
    words[255] = 0x0123_4567;
    d.write_u32(tdm, &words);
    d.write_u32(buf + N as u32, &[0xDEAD_BEEF]);
    let cyc_in = d.call("_hw_tdm_in", &[tdm, buf]).unwrap();
    let f = d.read_f32(buf, N + 1);
    check_in_slots(&f, &words);
    assert_eq!(f[N].to_bits(), 0xDEAD_BEEF, "in: wrote past the buffer");

    let mut x = samples();
    // about the ceiling, and what no output should ever be
    let odd = [0.95, 0.950_000_05, f32::NAN, f32::INFINITY, f32::MAX];
    for (at, v) in odd.into_iter().chain(odd.map(|v| -v)).enumerate() {
        x[N - 1 - 7 * at] = v; // (the last word is stored on a way of its own)
    }
    d.write_f32(buf, &x);
    d.write_u32(back + N as u32, &[0xDEAD_BEEF]);
    let cyc_out = d.call("_hw_tdm_out", &[buf, back, FULL]).unwrap();
    let w = d.read_u32(back, N + 1);
    check_out_slots("out", &w, |c, k| {
        (tdm_out_ref(x[c * BLK + k]), x[c * BLK + k])
    });
    assert_eq!(w[N], 0xDEAD_BEEF, "out: wrote past the buffer");

    let cyc_usb = d.call("_hw_tdm_out_usb", &[buf, back]).unwrap();
    let w = d.read_u32(back, N + 1);
    check_out_slots("usb", &w, |c, k| {
        (usb_ref(x[c * BLK + k], c), x[c * BLK + k])
    });
    assert_eq!(w[N], 0xDEAD_BEEF, "usb: wrote past the buffer");

    let cyc_cp = link_copies(&mut d, &words, (tdm, back));
    eprintln!(
        "cycles: hw_tdm_in {cyc_in}, hw_tdm_out {cyc_out}, hw_tdm_out_usb {cyc_usb}, eng_copy(512) {cyc_cp}"
    );
    // one word an instruction in, two instructions a word out, plus entry and exit (before the
    // pipelined kernels: 884, 896, 896 + ~2.9K for the marker loop in C, 1044)
    assert!(cyc_in < 320, "hw_tdm_in {cyc_in} cycles");
    assert!(cyc_out < 600, "hw_tdm_out {cyc_out} cycles");
    assert!(cyc_usb < 600, "hw_tdm_out_usb {cyc_usb} cycles");
    assert!(cyc_cp < 570, "eng_copy(512) {cyc_cp} cycles");
}

// TRLC-LINKS: REQ-FW-004
#[test]
fn engine_buffer_loops() {
    for at in [0, 1] {
        add_and_ramp(at);
    }
}

/// From buffers that begin `at` words after an even address.
// TRLC-LINKS: REQ-FW-004
fn add_and_ramp(at: u32) {
    let mut d = run::dsp();
    // g_buf rows and the runtime's scratch are both in block 2 on the board
    let [a, b] = [0; 2].map(|_| d.alloc(Bank::B2, 36) + at);
    let x: Vec<f32> = samples()[18..18 + BLK].iter().map(|v| v * 0.7).collect();
    let y: Vec<f32> = samples()[100..100 + BLK].to_vec();
    for n in [8usize, 16, 32] {
        d.write_f32(a, &x);
        d.write_f32(b, &y);
        d.write_u32(a + n as u32, &[0xDEAD_BEEF]);
        let cyc = d.call("_eng_add", &[a, b, n as u32]).unwrap();
        let got = d.read_f32(a, n + 1);
        for k in 0..n {
            assert_eq!(got[k].to_bits(), (x[k] + y[k]).to_bits(), "add n {n} k {k}");
        }
        assert_eq!(got[n].to_bits(), 0xDEAD_BEEF, "add n {n}: wrote past n");
        if n == BLK {
            eprintln!("eng_add(32): {cyc} cycles");
            assert!(cyc < 85, "eng_add(32) {cyc} cycles");
        }
        let (g0, dg) = (0.83f32, -0.83f32 / 32.0);
        d.write_f32(a, &x);
        d.write_u32(a + n as u32, &[0xDEAD_BEEF]);
        let cyc = d
            .call("_eng_ramp", &[a, n as u32, g0.to_bits(), dg.to_bits()])
            .unwrap();
        let got = d.read_f32(a, n + 1);
        let mut g = g0;
        for k in 0..n {
            assert_eq!(got[k].to_bits(), (x[k] * g).to_bits(), "ramp n {n} k {k}");
            g += dg;
        }
        assert_eq!(got[n].to_bits(), 0xDEAD_BEEF, "ramp n {n}: wrote past n");
        if n == BLK {
            eprintln!("eng_ramp(32): {cyc} cycles");
            assert!(cyc < 90, "eng_ramp(32) {cyc} cycles");
        }
    }
}

// TRLC-LINKS: REQ-FW-449
fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

/// A block times a gain, with the steps of the engine: those of the odd samples go their own way.
// TRLC-LINKS: REQ-FW-449
fn fade(x: &[f32], from: f32, step: f32) -> Vec<f32> {
    let mut gains = [from, from + step];
    let mut next = |k: usize| {
        let g = gains[k % 2];
        gains[k % 2] += 2.0 * step;
        x[k] * g
    };
    (0..x.len()).map(&mut next).collect()
}

/// The fade of a sound's inputs, bit for bit as the C code of the build host, also from odd addresses.
// TRLC-LINKS: REQ-FW-008, REQ-FW-449
#[test]
fn the_fade_of_the_inputs() {
    let mut d = run::dsp();
    let [y, x] = [4, 2].map(|n| d.alloc(Bank::B2, n * BLK + 4));
    let (way, list) = (d.alloc(Bank::B2, 2), d.alloc(Bank::B2, 4));
    let input = &samples()[18..18 + 2 * BLK];
    let step = 1.0f32 / 480.0;
    for (at, n, from, step) in [(0, 2, 0.83, -step), (1, 1, 0.0, step), (0, 4, 0.5, 0.0)] {
        // channel i has channel i % 2 of the input, and one word lies between the two
        let place = |i: usize| x + at + (i % 2 * (BLK + 1)) as u32;
        d.write_f32(place(0), &input[..BLK]);
        d.write_f32(place(1), &input[BLK..]);
        d.write_u32(y + at + (n * BLK) as u32, &[0xDEAD_BEEF]);
        d.write_f32(way, &[from, step]);
        d.write_u32(list, &[0, 1, 2, 3].map(place));
        let cyc = d.call("_eng_fade", &[y + at, list, way, n as u32]).unwrap();
        let got = d.read_f32(y + at, n * BLK + 1);
        for (i, faded) in got[..n * BLK].chunks(BLK).enumerate() {
            let want = fade(&input[i % 2 * BLK..][..BLK], from, step);
            assert_eq!(bits(faded), bits(&want), "from {at}, input {i}");
        }
        assert_eq!(got[n * BLK].to_bits(), 0xDEAD_BEEF, "wrote past the blocks");
        let points = (0..4).map(|i| {
            if i < n {
                y + at + (i * BLK) as u32
            } else {
                place(i)
            }
        });
        assert_eq!(
            d.read_u32(list, 4),
            points.collect::<Vec<_>>(),
            "where the inputs are"
        );
        eprintln!("eng_fade({n}): {cyc} cycles");
        assert!(cyc < 30 + 50 * n as u64, "eng_fade({n}) {cyc} cycles");
    }
}

/// The mean square of a block, bit for bit as the C code of the build host; NaN and infinity stay what they are.
// TRLC-LINKS: REQ-FW-236, REQ-FW-238
#[test]
fn the_power_of_a_block() {
    let mut d = run::dsp();
    let a = d.alloc(Bank::B2, BLK + 2);
    let clean = &samples()[40..40 + BLK];
    for (at, bad) in [
        (0, None),
        (1, None),
        (0, Some((31, f32::INFINITY))),
        (0, Some((6, f32::NAN))),
    ] {
        let mut x = clean.to_vec();
        if let Some((k, v)) = bad {
            x[k] = v;
        }
        // what lies beside the block does not count
        d.write_f32(a, &[1.0e9; BLK + 2]);
        d.write_f32(a + at, &x);
        let (cyc, r0) = d.call_ret("_eng_power", &[a + at]).unwrap();
        let got = f32::from_bits(r0);
        let sums = [0, 1].map(|odd| x.iter().skip(odd).step_by(2).fold(0.0f32, |s, v| s + v * v));
        let want = (sums[0] + sums[1]) / BLK as f32;
        assert!(
            got.to_bits() == want.to_bits() || got.is_nan() && want.is_nan(),
            "{got} {want}"
        );
        eprintln!("eng_power: {cyc} cycles");
        assert!(cyc < 70, "eng_power {cyc} cycles");
    }
}

/// The crossfade of a bypass, bit for bit as the C code of the build host, also from odd addresses and where the
/// sound's output is the dry signal.
// TRLC-LINKS: REQ-FW-008, REQ-FW-449
#[test]
fn the_crossfade_of_a_block() {
    let mut d = run::dsp();
    let [a, b] = [0; 2].map(|_| d.alloc(Bank::B2, 34));
    let ways = d.alloc(Bank::B2, 4);
    let x: Vec<f32> = samples()[18..18 + BLK].iter().map(|v| v * 0.7).collect();
    let y = &samples()[100..100 + BLK];
    let step = 1.0f32 / 480.0;
    for (at, b, y, gains) in [
        (0, b, y, [0.83, -step, 0.17, step]),
        (1, b, y, [1.0, 0.0, 0.3, -step]),
        (0, a, &x[..], [0.4, step, 0.6, -step]),
    ] {
        d.write_f32(a + at, &x);
        d.write_f32(b + at, y);
        d.write_u32(a + at + BLK as u32, &[0xDEAD_BEEF]);
        d.write_f32(ways, &gains);
        let cyc = d.call("_eng_mix", &[a + at, b + at, ways]).unwrap();
        let got = d.read_f32(a + at, BLK + 1);
        let [g, dg, w, dw] = gains;
        let mut way = [[g, w], [g + dg, w + dw]];
        for k in 0..BLK {
            let [g, w] = way[k % 2];
            let want = x[k] * g + y[k] * w;
            assert_eq!(got[k].to_bits(), want.to_bits(), "from {at}, k {k}");
            way[k % 2] = [g + 2.0 * dg, w + 2.0 * dw];
        }
        assert_eq!(got[BLK].to_bits(), 0xDEAD_BEEF, "wrote past the block");
        eprintln!("eng_mix: {cyc} cycles");
        assert!(cyc < 120, "eng_mix {cyc} cycles");
    }
}

/// A place of the table of ramps: {cur, to, step, left}.
type Place = (f32, f32, f32, u32);
/// Blocks that are left to a place, by its number.
type Left = fn(usize) -> u32;

/// A step of the ramps as the C code of the build host makes it: the calls of the sound's `param`, and how many
/// places had their last step.
// TRLC-LINKS: REQ-FW-120
fn step_of(places: &mut [Place], moves: usize) -> (Vec<u32>, u32) {
    let moving = places.iter_mut().zip(0..).filter(|(p, _)| p.3 > 0);
    let (mut calls, mut landed) = (vec![], 0);
    for ((cur, to, step, left), i) in moving.take(moves) {
        *left -= 1;
        landed += u32::from(*left == 0);
        *cur = if *left == 0 { *to } else { *cur + *step };
        calls.extend([i, cur.to_bits()]);
    }
    (calls, landed)
}

/// Bit for bit: the table, the calls of `param` with their numbers and values, and the count that is returned.
// TRLC-LINKS: REQ-FW-120
#[test]
fn a_step_of_the_ramps() {
    const PLACES: usize = 40;
    let mut d = run::dsp();
    let table = d.alloc(Bank::B2, 4 * PLACES + 1);
    let note = d.alloc(Bank::B2, 2 * PLACES + 2);
    let to = d.alloc(Bank::B2, 2);
    let param = d.sym("_shim_note_param");
    d.write_u32(to, &[param, note]);
    // (blocks that are left to each place, how many places are to move)
    let cases: [(Left, usize); 7] = [
        (|_| 0, 1),
        (|i| (i % 3) as u32, 26),
        (|i| (i % 3) as u32, 5), // fewer than the places that move
        (|_| 9, PLACES),
        (|_| 1, PLACES),
        (|i| u32::from(i == PLACES - 1), 1),
        (|i| 2 * u32::from(i == 0), 2), // more than the places that move
    ];
    let x = samples();
    for (case, (left, moves)) in cases.into_iter().enumerate() {
        let place = |i: usize| (x[i], x[i + 50], x[i + 100] / 7.0, left(i));
        let mut places: Vec<Place> = (0..PLACES).map(place).collect();
        let words = |p: &[Place]| -> Vec<u32> {
            let of = |p: &Place| [p.0.to_bits(), p.1.to_bits(), p.2.to_bits(), p.3];
            p.iter().flat_map(of).chain([0xDEAD_BEEF]).collect()
        };
        d.write_u32(table, &words(&places));
        d.write_u32(note, &[0; 2 * PLACES + 2]);
        let (_, landed) = d
            .call_ret("_eng_ramps", &[table, to, moves as u32])
            .unwrap();
        let (calls, last) = step_of(&mut places, moves);
        assert_eq!(landed, last, "case {case}: places that had their last step");
        let noted = d.read_u32(note, 1 + calls.len());
        assert_eq!(noted[0] as usize, calls.len() / 2, "case {case}: calls");
        assert_eq!(noted[1..], calls[..], "case {case}: numbers and values");
        assert_eq!(
            d.read_u32(table, 4 * PLACES + 1),
            words(&places),
            "case {case}"
        );
    }
}
