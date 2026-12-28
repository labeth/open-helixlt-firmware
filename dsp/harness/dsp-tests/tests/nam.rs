//! The neural amp service (WaveNets, run-time weights) in a module: against open-helixlt-sounds' reference model
//! (sound_ref::nam::WaveNet::process with the DSP's arithmetic), pass-through without a model,
//! refusal of a wrong-sized resource, and its load.

use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::{sig, snd};
use sound_ref::nam::{Arch, Model, Preset, WaveNet};
use soundpack::limits;
use std::collections::{HashMap, HashSet};

/// The model as the host sends it: an .ohm item (open-helixlt-sounds docs/formats.md §4),
/// made by soundconv from the .nam JSON.
fn ohm(net: &WaveNet) -> Vec<u32> {
    let m = Model {
        version: "0.5.4".into(),
        sample_rate: Some(48000.0),
        arch: Arch::WaveNet(net.clone()),
    };
    let prov = soundpack::licence::Provenance {
        spdx: "CC0-1.0".into(),
        redistributable: true,
        ..Default::default()
    };
    let imp = soundconv::nam::import(&m.to_json(), prov).expect("import");
    let b = imp.model.to_bytes().expect("ohm");
    b.chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], *c.get(3).unwrap_or(&0)]))
        .collect()
}

const IN: u32 = BUF_HW_IN;
const OUT: u32 = BUF_HW_OUT;
/// The resource ids of the module and of its model.
const MODULE: u32 = 1;
const MODEL: u32 = 2;
/// mod_nam_load: the model is accepted, its set-up goes on (block.h).
const NAM_MORE: u32 = 2;

/// The module (modules/amp.c) with the item `w` as its model.
fn amp(w: &[u32]) -> Sim {
    amp_with(&resource(MODEL, RES_MODEL, w), 0.0)
}

/// The module with an item that `messages` send.
fn amp_with(messages: &[Vec<u32>], hasty: f32) -> Sim {
    let mut e = Sim::new();
    e.send(&snd::load(MODULE, "amp"));
    e.send(messages);
    e.send(&[
        graph_begin(),
        node([1, T_MODULE + MODULE, 0, 0], &[IN], &[OUT]),
        param(1, 1, hasty),
        param(1, 0, MODEL as f32),
        graph_end(),
    ]);
    e
}

/// A trained model of open-helixlt-sounds (crates/sound-bench/models), as the factory content
/// ships it.
fn file_model(file: &str) -> WaveNet {
    let p = dsp_tests::run::dsp_dir()
        .join("../../open-helixlt-sounds/crates/sound-bench/models")
        .join(file);
    match Model::from_json(&std::fs::read_to_string(&p).expect("model file"))
        .expect("model")
        .arch
    {
        Arch::WaveNet(n) => n,
        _ => panic!("{file}: not a WaveNet"),
    }
}

fn model_of(arch: &str) -> WaveNet {
    // the clean amp's 4x7-2x3 has no preset: its trained model (docs/nam-models.md)
    if arch == "n4x7_2x3" {
        return file_model("clean-amp-4x7-2x3.nam");
    }
    let cfg = Preset::ALL
        .iter()
        .find(|p| p.name() == arch)
        .unwrap()
        .config();
    WaveNet::random(cfg, 4242)
}

fn model() -> WaveNet {
    model_of("nano")
}

/// The model on the SHARC against the reference from its state after silence (NAM's own zero
/// padding of one receptive field; a cold start is off by up to 10x the RMS,
/// open-helixlt-sounds tests/nam_ref.rs). It is ready when the graph goes live, so it is heard from
/// the first block on, which fades in.
fn check_model(arch: &str, seed: u32) {
    let net = model_of(arch);
    let nb = 64;
    let x = sig::noise(0.3, BLOCK * nb, seed);
    let mut e = amp(&ohm(&net));
    let (y, _) = e.run([IN, 0, OUT, 0], &x, &[]);
    let c = e.cycles() as f64 / nb as f64;
    let b0 = (0..nb)
        .find(|&b| y[b * BLOCK..(b + 1) * BLOCK].iter().any(|v| *v != 0.0))
        .expect("never audible");
    assert!(b0 <= 1, "{arch}: audible after {b0} blocks");
    let mut st = net.warm_state(true);
    let want = net.process(&mut st, &x[b0 * BLOCK..], true);
    let k = 16 * BLOCK; // after the fades of the model and the graph
    let err = sig::rel_err(&y[b0 * BLOCK + k..], &want[k..]);
    eprintln!(
        "BUDGET nam {arch}: {c:.0} cycles/block = {:.1}% of a DSP; audible from block {b0}; error {err:e}",
        100.0 * c / limits::BLOCK as f64
    );
    assert!(err < 1e-4, "{arch} vs reference {err}");
    assert!(sig::rms(&y[b0 * BLOCK + k..]) > 1e-3, "silent");
}

/// The kernels: function, the copy of its context, the words of it, the architecture.
const KERNELS: [(&str, &str, usize, &str); 3] = [
    ("_wn_run", "wn_cur", 29, "nano"),
    ("_wnf_run", "wnf_cur", 29, "feather"),
    ("_wnc_run", "wnc_cur", 19, "n4x7_2x3"),
];

/// Each kernel once more with the context of its last block.
// TRLC-LINKS: REQ-FW-001, REQ-FW-207
#[test]
fn a_kernel_gives_the_registers_of_its_caller_back() {
    for (kernel, context, words, arch) in KERNELS {
        let mut e = amp(&ohm(&model_of(arch)));
        e.run([IN, 0, OUT, 0], &sig::noise(0.3, BLOCK * 4, 11), &[]);
        let last = e.global(context, words).1;
        assert_eq!(last[words - 1] as usize, BLOCK, "{arch} did not run");
        let (context, x, y) = e.room_for_a_kernel(&last);
        assert_eq!(e.changed(kernel, &[context, x, y]), [""; 0], "{kernel}");
    }
}

// TRLC-LINKS: REQ-FW-207
#[test]
fn nam_nano_matches_reference() {
    check_model("nano", 11);
}

// TRLC-LINKS: REQ-FW-207
#[test]
fn nam_without_a_good_model_passes_through() {
    let x = sig::noise(0.3, BLOCK * 32, 12);
    let good = ohm(&model());
    let k = BLOCK * 16;
    for w in [&good[..good.len() / 2], &[0; 4]] {
        let (y, _) = amp(w).run([IN, 0, OUT, 0], &x, &[]);
        assert!(sig::rel_err(&y[k..], &x[k..]) < 1e-5);
    }
}

/// Another model under the number of one that is still being set up is the one that plays.
// TRLC-LINKS: REQ-FW-207, REQ-FW-209
#[test]
fn a_model_that_comes_again_replaces_the_one_being_set_up() {
    let chosen = |file| {
        let item = resource(MODEL, RES_MODEL, &ohm(&file_model(file)));
        [item, vec![param(1, 0, MODEL as f32)]].concat()
    };
    let [first, second] = ["clean-amp-nano.nam", "high-gain-amp-nano.nam"].map(chosen);
    let x = sig::noise(0.3, BLOCK * 24, 13);
    let play = |messages: &[Vec<u32>]| {
        let mut e = Sim::new();
        e.send(&snd::load(MODULE, "amp"));
        e.send(&[
            graph_begin(),
            node([1, T_MODULE + MODULE, 0, 0], &[IN], &[OUT]),
        ]);
        for m in messages {
            e.msg_cycles(m); // one step of the set-up after each
        }
        e.send(&[graph_end()]);
        e.run([IN, 0, OUT, 0], &x, &[]).0
    };
    let alone = play(&second);
    assert!(sig::rms(&alone[16 * BLOCK..]) > 1e-3, "silent");
    let replaced = play(&[first, second].concat());
    assert!(sig::rel_err(&replaced, &alone) < 1e-6);
}

/// A module gets an item of the kind it asks for only: a model sent as an impulse response is none.
// TRLC-LINKS: REQ-FW-207
#[test]
fn an_item_of_another_kind_is_not_given_to_a_module() {
    let mut e = amp_with(&resource(MODEL, RES_IR, &ohm(&model())), 0.0);
    let x = sig::noise(0.3, BLOCK * 24, 9);
    let (y, _) = e.run([IN, 0, OUT, 0], &x, &[]);
    let k = 16 * BLOCK; // after the fade of the graph
    assert!(sig::rel_err(&y[k..], &x[k..]) < 1e-5);
}

/// Another model chosen while the first one settles is the one that plays.
// TRLC-LINKS: REQ-FW-207, REQ-FW-224
#[test]
fn another_model_replaces_one_that_settles() {
    let x = sig::noise(0.3, BLOCK * 32, 14);
    let [first, second] = ["clean-amp-nano.nam", "high-gain-amp-nano.nam"].map(file_model);
    let mut e = Sim::new();
    e.send(&snd::load(MODULE, "amp"));
    e.send(&resource(MODEL, RES_MODEL, &ohm(&first)));
    e.send(&resource(MODEL + 1, RES_MODEL, &ohm(&second)));
    e.send(&[
        graph_begin(),
        node([1, T_MODULE + MODULE, 0, 0], &[IN], &[OUT]),
        param(1, 1, 1.0), // its set-up stops halfway
        param(1, 0, MODEL as f32),
        param(1, 1, 0.0),
        param(1, 0, (MODEL + 1) as f32),
        graph_end(),
    ]);
    let (y, _) = e.run([IN, 0, OUT, 0], &x, &[]);
    drop(e); // one DSP at a time
    let (alone, _) = amp(&ohm(&second)).run([IN, 0, OUT, 0], &x, &[]);
    assert!(sig::rms(&alone) > 1e-3);
    assert!(sig::rel_err(&y, &alone) < 1e-6);
}

/// A model whose layers have not settled gives silence, neither its input nor its own start.
// TRLC-LINKS: REQ-FW-207, REQ-FW-224
#[test]
fn a_model_that_is_not_ready_is_silent() {
    let x = sig::noise(0.3, BLOCK * 32, 13);
    let item = resource(MODEL, RES_MODEL, &ohm(&model()));
    let heard = |hasty| {
        let (y, _) = amp_with(&item, hasty).run([IN, 0, OUT, 0], &x, &[]);
        sig::rms(&y)
    };
    assert_eq!(heard(1.0), 0.0);
    assert!(heard(0.0) > 1e-3);
}

// TRLC-LINKS: REQ-FW-207
#[test]
fn nam_feather_matches_reference() {
    check_model("feather", 13);
}

/// The clean amp's 4x7-2x3 WaveNet: its trained model (clean-amp-4x7-2x3.nam) on the SHARC
/// against the reference model.
// TRLC-LINKS: REQ-FW-207
#[test]
fn nam_n4x7_2x3_matches_reference() {
    check_model("n4x7_2x3", 17);
}

/// A model takes the words of internal memory that the limits count for it, up to 5 % less, and it
/// takes them inside the chip: outside, the kernels would take several times as long.
// TRLC-LINKS: REQ-FW-207, REQ-FW-217
#[test]
fn a_model_gets_the_memory_of_the_limits() {
    let left = |item: &[u32]| {
        let mut e = amp(item);
        e.run([IN, 0, OUT, 0], &[0.1; BLOCK * 8], &[]);
        e.call("_mem_region_words", &[0]).0
    };
    let empty = left(&[0; 4]);
    for arch in ["n4x7_2x3", "nano", "feather"] {
        let item = ohm(&model_of(arch));
        let bytes: Vec<u8> = item.iter().flat_map(|w| w.to_le_bytes()).collect();
        let shape = soundpack::model::Model::from_bytes(&bytes).unwrap().arch;
        let words = limits::model_words(&shape).expect("a shape with a figure");
        let taken = empty - left(&item);
        eprintln!("BUDGET nam {arch}: {taken} words of internal memory, limit {words}");
        assert!(
            (words * 95 / 100..=words).contains(&taken),
            "{arch}: {taken} for {words}"
        );
    }
}

/// fv-bounds: hostile .ohm items (offsets and counts from the file at the edges of u32, a
/// tensor past its chunk, non-finite weights or gains) are refused, on the SHARC and by the same
/// parser on the host (with DSP_TESTS_SANITIZE=1 under ASan, which checks every read).
// TRLC-LINKS: REQ-FW-207
#[test]
fn nam_refuses_hostile_items() {
    let good = ohm(&model());
    let tag = |t: &[u8; 4]| u32::from_le_bytes(*t);
    // the directory: {tag, byte offset, byte size, crc} from word 8
    let chunk = |w: &[u32], t: &[u8; 4]| -> usize {
        (0..w[2] as usize)
            .map(|k| 8 + 4 * k)
            .find(|&e| w[e] == tag(t))
            .unwrap()
    };
    let tens = good[chunk(&good, b"TENS") + 1] as usize / 4;
    let data = good[chunk(&good, b"DATA") + 1] as usize / 4;
    let mdhd = good[chunk(&good, b"MDHD") + 1] as usize / 4;
    let mut cases: Vec<(&str, Vec<u32>)> = vec![];
    let mut put = |name: &'static str, f: &dyn Fn(&mut Vec<u32>)| {
        let mut w = good.clone();
        f(&mut w);
        cases.push((name, w));
    };
    put("directory count 2^32-1", &|w| w[2] = u32::MAX);
    put("chunk offset 2^32-4", &|w| {
        let e = chunk(w, b"DATA");
        w[e + 1] = 0xFFFF_FFFC
    });
    put("chunk size 2^32-4", &|w| {
        let e = chunk(w, b"TENS");
        w[e + 2] = 0xFFFF_FFFC
    });
    put("tensor count 2^32-1", &|w| w[tens] = u32::MAX);
    put("tensor count 0x1999999a (10 n wraps)", &|w| {
        w[tens] = 0x1999_999A
    });
    put("tensor offset 2^32-4", &|w| w[tens + 1 + 7] = 0xFFFF_FFFC);
    put("tensor size 2^32-4", &|w| w[tens + 1 + 8] = 0xFFFF_FFFC);
    put("NaN weight", &|w| w[data] = f32::NAN.to_bits());
    put("infinite weight", &|w| {
        w[data + 3] = f32::INFINITY.to_bits()
    });
    put("NaN input gain", &|w| w[mdhd + 8] = f32::NAN.to_bits());
    put("file of 3 words", &|w| w.truncate(3));
    let taken = |w: &[u32]| {
        let mut s = Sim::new();
        s.send(&resource(MODEL, RES_MODEL, w));
        let mut h = Host::new();
        h.send(&resource(MODEL, RES_MODEL, w));
        // SAFETY: `h` holds the host engine, with its resource in place.
        [s.call("_shim_nam", &[MODEL]).0, unsafe {
            dsp_tests::host::shim_nam(MODEL)
        }]
    };
    assert_eq!(taken(&good), [NAM_MORE, NAM_MORE]);
    for (name, w) in &cases {
        assert_eq!(taken(w), [0, 0], "{name}");
    }
}

/// The engine keeps the neural amp in its own memory. It takes no other address for it, nor the right one
/// from a sound of the graph before, for which it plays no model any more.
// TRLC-LINKS: REQ-FW-207, REQ-FW-055
#[test]
fn another_address_is_no_neural_amp() {
    let mut e = Sim::new();
    e.send(&resource(MODEL, RES_MODEL, &ohm(&model())));
    for old in [0, 1] {
        assert_eq!(e.call("_shim_nam_elsewhere", &[MODEL, old]).0, 0);
    }
    assert_eq!(e.call("_shim_nam", &[MODEL]).0, NAM_MORE);
    let played_then_passed_on = 3;
    assert_eq!(e.call("_shim_nam_gone", &[MODEL]).0, played_then_passed_on);
}

/// The memory of the DSP: address and word.
type Words = HashMap<u32, u32>;

/// A layer of a model: where its descriptor is and how many words its history takes per sample. The descriptor
/// (nam.c: layer) starts with the address and the length of the history and the place to write on.
struct Layer {
    at: u32,
    sample: u32,
}

impl Layer {
    /// What a block may write of the layer, when `before` it is as said; whether that goes up to the end of the
    /// history, and beyond, from its beginning on. The place to write on has to move with it.
    // TRLC-LINKS: REQ-FW-207, REQ-FW-055
    fn check(&self, before: &Words, after: &Words) -> (Vec<u32>, bool, bool) {
        let (history, words, next) = (self.at, self.at + 1, self.at + 2);
        let (history, words) = (before[&history], before[&words]);
        let from = before[&next] - history;
        assert!(from < words, "layer at {:#x}", self.at);
        let to = from + BLOCK as u32 * self.sample;
        assert_eq!(
            after[&next],
            history + to % words,
            "layer at {:#x}",
            self.at
        );
        let mut may: Vec<u32> = (from..to).map(|k| history + k % words).collect();
        may.push(next);
        (may, to >= words, to > words)
    }
}

/// Where nam_st (nam.c) says which words the kernel goes by: behind BEFORE_X words and the samples of a block.
const TABLES: u32 = BEFORE_X + BLOCK as u32;
const BEFORE_X: u32 = 14;

/// A model in the memory of the DSP: its banks (address, words), the context of its kernel, its layers, its tables
/// (address, words; nam.c: nam_st, nam_arch).
struct Placed {
    banks: Vec<(u32, u32)>,
    context: u32,
    layers: Vec<Layer>,
    tables: Vec<(u32, u32)>,
}

impl Placed {
    // TRLC-LINKS: REQ-FW-207, REQ-FW-055
    fn new(e: &mut Sim) -> Placed {
        let handle = e.call("_shim_nam_new", &[MODEL]).0;
        let amp = e.words(handle, 8);
        let arch = e.words(amp[0], 7);
        let context = amp[7];
        let descriptor = e.words(arch[0], arch[1] as usize);
        let (mut a, mut c, mut layers) = (2, context, vec![]);
        while a < descriptor.len() {
            let (channels, count) = (descriptor[a + 3], descriptor[a + 8]);
            let sample = channels.next_multiple_of(2);
            let of_array = e.words(c + 4, count as usize);
            layers.extend(of_array.into_iter().map(|at| Layer { at, sample }));
            a += 9 + count as usize;
            c += 4 + count;
        }
        let tables = e.words(handle + TABLES, 4);
        let tables = tables.chunks(2).map(|t| (t[0], t[1])).collect();
        let banks = (0..3).map(|k| (amp[3 + k], arch[4 + k]));
        Placed {
            banks: banks.filter(|b| b.1 > 0).collect(),
            context,
            layers,
            tables,
        }
    }

    /// The words that must not change between two blocks: of the first and the last layer the address and the length
    /// of the history, the place to write on; the address of a layer in the context; the first, the middle and the
    /// last word of each table.
    // TRLC-LINKS: REQ-FW-207, REQ-FW-055
    fn guarded(&self) -> Vec<u32> {
        let ends = [0, self.layers.len() - 1].map(|k| self.layers[k].at);
        let mut all: Vec<u32> = ends.iter().flat_map(|&at| at..at + 3).collect();
        all.push(self.context + 4);
        all.extend((self.tables.iter()).flat_map(|&(at, n)| [at, at + n / 2, at + n - 1]));
        all
    }

    /// The banks, and the words before and behind each.
    // TRLC-LINKS: REQ-FW-207, REQ-FW-055
    fn look(&self, e: &mut Sim) -> Words {
        const BESIDE: u32 = 64;
        let mut all = Words::new();
        for &(at, n) in &self.banks {
            let from = at - BESIDE;
            all.extend((from..).zip(e.words(from, (n + 2 * BESIDE) as usize)));
        }
        all
    }
}

/// Plays a block with a kernel, and checks that it writes the 32 words of its output and none beside them.
// TRLC-LINKS: REQ-FW-207, REQ-FW-055
fn check_output(e: &mut Sim, call: (&str, u32), x: &[f32]) {
    const FREE: u32 = 0x7FC0_1234;
    let mut io = vec![FREE; 4 * BLOCK];
    for (to, v) in io.iter_mut().zip(x) {
        *to = v.to_bits();
    }
    let at = e.lend(&io);
    e.call(call.0, &[call.1, at, at + 2 * BLOCK as u32]);
    let left = e.words(at, io.len());
    let (written, beside) = (2 * BLOCK..3 * BLOCK, 3 * BLOCK..4 * BLOCK);
    assert!(left[written].iter().all(|&w| w != FREE), "{}", call.0);
    assert_eq!(left[..2 * BLOCK], io[..2 * BLOCK], "{}", call.0);
    assert_eq!(left[beside.clone()], io[beside], "{}", call.0);
}

/// A block of a kernel writes its output, and 32 samples into the history of each layer, round its end where that
/// falls into the block, and moves the place to write on. Of the banks and the words before and behind them it
/// changes nothing else. So until every history has come round.
// TRLC-LINKS: REQ-FW-207, REQ-FW-055
fn check_writes(arch: &str, kernel: &str) {
    let mut e = Sim::new();
    e.send(&resource(MODEL, RES_MODEL, &ohm(&model_of(arch))));
    let model = Placed::new(&mut e);
    assert!(model.layers.len() > 4, "{arch}");
    let (mut round, mut split) = (HashSet::new(), false);
    for x in sig::noise(0.3, 80 * BLOCK, 21).chunks(BLOCK) {
        let before = model.look(&mut e);
        check_output(&mut e, (kernel, model.context), x);
        let after = model.look(&mut e);
        let mut may = HashSet::new();
        for layer in &model.layers {
            let (words, comes_round, is_split) = layer.check(&before, &after);
            may.extend(words);
            split |= is_split;
            round.extend(comes_round.then_some(layer.at));
        }
        let mut changed = before.iter().filter(|(at, w)| after[at] != **w);
        assert!(changed.all(|(at, _)| may.contains(at)), "{arch}");
    }
    assert_eq!(
        round.len(),
        model.layers.len(),
        "{arch}: not every history came round"
    );
    assert!(split, "{arch}: no block across an end");
}

// TRLC-LINKS: REQ-FW-207, REQ-FW-055
#[test]
fn a_kernel_writes_its_own_words_only() {
    check_writes("nano", "_wn_run");
    check_writes("feather", "_wnf_run");
    check_writes("n4x7_2x3", "_wnc_run");
}

/// The model plays, the guarded word `which` changes, and its input goes through from then on, counted once.
// TRLC-LINKS: REQ-FW-207, REQ-FW-055
fn changed_table(e: &mut Sim, arch: &str, which: usize) {
    let input = [0.25f32.to_bits(); BLOCK];
    let at = Placed::new(e).guarded()[which];
    let handle = e.call("_shim_nam_new", &[MODEL]).0;
    let plays = |e: &mut Sim| {
        let at = e.lend(&input);
        let y = at + 2 * BLOCK as u32;
        e.call("_mod_nam_run", &[handle, at, y]);
        e.words(y, BLOCK) != input
    };
    let lost = e.call("_shim_dropped", &[]).0;
    assert!(plays(e) && plays(e), "{arch}, word {which}");
    assert_eq!(e.call("_shim_dropped", &[]).0, lost, "{arch}, word {which}");
    let was = e.words(at, 1)[0];
    e.poke(at, was + 2);
    assert!(!plays(e) && !plays(e), "{arch}, word {which}");
    let now = e.call("_shim_dropped", &[]).0;
    assert_eq!(now, lost + 1, "{arch}, word {which}");
}

/// A neural amp whose tables a sound has written over does not run on them: the input goes through, it is counted,
/// and the model plays again when it is loaded again. Each word of a table counts: the address and the length of a
/// history, the place to write on, the address of a layer, and the first, the middle and the last word of all.
// TRLC-LINKS: REQ-FW-207, REQ-FW-055
#[test]
fn a_model_with_a_changed_table_does_not_run() {
    for arch in ["nano", "feather", "n4x7_2x3"] {
        let mut e = Sim::new();
        e.send(&resource(MODEL, RES_MODEL, &ohm(&model_of(arch))));
        let words = Placed::new(&mut e).guarded().len();
        for which in 0..words {
            changed_table(&mut e, arch, which);
        }
    }
}
