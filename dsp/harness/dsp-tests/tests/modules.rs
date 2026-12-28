//! Sound modules on the DSP: images built by soundc from `modules/`, checked, loaded and run by
//! the engine on the simulated SHARC. The host build runs the check too, but no module's code.

use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::host::{proto_check_step, proto_rx};
use dsp_tests::proto::*;
use dsp_tests::{sig, snd};
use soundc::sim::Runner;
use soundpack::dspx::{Image, HEADER_WORDS, MAX_CODE, MAX_DATA, MAX_STATE_INT, MAX_WORDS};
use soundpack::limits;

const IN: u32 = BUF_HW_IN;
const OUT: u32 = BUF_HW_OUT;
const G: u32 = BUF_GENERAL;
/// Blocks after GRAPH_END until the graph has faded in.
const FADE: usize = 8;
/// Blocks in a second.
const SECOND: usize = 1500;

/// Sends an image word by word as resource 1: the status of RES_END.
// TRLC-LINKS: REQ-FW-201
fn verdict(e: &mut dyn Engine, words: &[u32]) -> u32 {
    let mut messages = resource(1, RES_MODULE, words);
    messages.pop();
    e.send(&messages);
    e.ask([OP_RES_END, NONE], &[1])
}

/// The same with `piece` words in a message.
// TRLC-LINKS: REQ-FW-201
fn in_pieces(e: &mut dyn Engine, words: &[u32], piece: usize) -> u32 {
    e.send(&[msg(
        OP_RES_BEGIN,
        NONE,
        &[1, RES_MODULE, words.len() as u32],
    )]);
    for (k, part) in words.chunks(piece).enumerate() {
        let data = [&[1, (k * piece) as u32], part].concat();
        e.send(&[msg(OP_RES_DATA, NONE, &data)]);
    }
    e.ask([OP_RES_END, NONE], &[1])
}

/// The graph with these nodes, faded in.
// TRLC-LINKS: REQ-FW-202
fn graph(e: &mut Sim, nodes: &[Vec<u32>]) {
    e.send(&[graph_begin()]);
    e.send(nodes);
    e.send(&[graph_end()]);
    e.run([0; 4], &[0.0; BLOCK * FADE], &[]);
}

// ---- the check ----

/// Where the parts of an image are.
struct Parts {
    relocs: usize,
    imports: usize,
    class: usize,
}

// TRLC-LINKS: REQ-FW-201
fn parts(w: &[u32]) -> Parts {
    let data = HEADER_WORDS + (3 * w[4] as usize).div_ceil(2);
    let relocs = data + w[5] as usize;
    Parts {
        relocs,
        imports: relocs + 2 * w[7] as usize,
        class: data + w[9] as usize,
    }
}

/// Every image is refused, on both builds, and leaves no resource behind.
// TRLC-LINKS: REQ-FW-201
fn refused(cases: &[(String, Vec<u32>)]) {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for (name, words) in cases {
            assert_eq!(verdict(e, words), ST_BAD_MODULE, "{name}");
        }
        e.send(&[graph_begin()]);
        let add = [T_MODULE + 1, 0, 0, 1, 1, IN, OUT];
        assert_eq!(e.ask([OP_NODE_ADD, 1], &add), ST_BAD_TYPE);
    }
}

/// A change to a good image, which gets a right checksum again.
type Change<'a> = (&'static str, &'a dyn Fn(&mut Vec<u32>, &Parts));

// TRLC-LINKS: REQ-FW-201
fn changed(changes: &[Change<'_>]) -> Vec<(String, Vec<u32>)> {
    let good = snd::words(&snd::image("shape"));
    let at = parts(&good);
    let case = |(name, change): &Change<'_>| {
        let mut w = good.clone();
        change(&mut w, &at);
        if w.len() > HEADER_WORDS {
            snd::seal(&mut w);
        }
        (name.to_string(), w)
    };
    changes.iter().map(case).collect()
}

// TRLC-LINKS: REQ-FW-201
#[test]
fn a_good_image_is_taken() {
    let good = snd::words(&snd::image("shape"));
    assert_eq!(verdict(&mut Sim::new(), &good), ST_OK);
    assert_eq!(verdict(&mut Host::new(), &good), ST_OK);
}

/// Each header word past its limit, and sizes that do not add up to the image.
// TRLC-LINKS: REQ-FW-201
#[test]
fn bad_headers_are_refused() {
    let good = snd::words(&snd::image("shape"));
    let set = |k: usize, v: u32| {
        let mut w = good.clone();
        w[k] = v;
        (format!("header word {k} = {v:#x}"), w)
    };
    let past = [
        (0, good[0] + 1),
        (0, good[0] - 1),
        (1, 0),
        (1, 2),
        (2, good[2] + 1),
        (3, !good[3]),
        (4, 0),
        (4, MAX_CODE + 1),
        (5, MAX_DATA + 1),
        (6, MAX_DATA + 1),
        (7, MAX_WORDS as u32),
        (8, 257),
        (9, good[5]),
        (10, MAX_STATE_INT + 1),
        (11, 0x10_0001),
        (12, 5),
        (13, 5),
        (14, 41),
    ];
    let mut cases: Vec<_> = past.iter().map(|&(k, v)| set(k, v)).collect();
    cases.extend((4..15).map(|k| set(k, u32::MAX)));
    cases.extend([4, 5, 7, 8].map(|k| set(k, good[k] + 1)));
    refused(&cases);
}

/// A good image in which one size has the value `v` and everything else agrees with it.
// TRLC-LINKS: REQ-FW-201
fn sized(size: usize, v: u32) -> Vec<u32> {
    let mut w = snd::words(&snd::image("shape"));
    let at = parts(&w);
    let data = at.relocs - w[5] as usize;
    let grow = |w: &mut Vec<u32>, end: usize, n: usize| {
        w.splice(end..end, std::iter::repeat_n(0, n));
    };
    match size {
        4 => grow(
            &mut w,
            data,
            HEADER_WORDS + (3 * v as usize).div_ceil(2) - data,
        ),
        5 => {
            let more = (v - w[5]) as usize;
            grow(&mut w, at.relocs, more);
            w[6] = 0;
        }
        10 => w[at.class + 5] = v,
        _ => {}
    }
    w[size] = v;
    w[2] = w.len() as u32;
    snd::seal(&mut w);
    w
}

/// Every size may reach its limit, and no size may pass it.
// TRLC-LINKS: REQ-FW-201
#[test]
fn sizes_end_at_their_limits() {
    let bss = MAX_DATA - snd::words(&snd::image("shape"))[5];
    let limits = [
        (4, MAX_CODE),
        (5, MAX_DATA),
        (6, bss),
        (10, MAX_STATE_INT),
        (11, 0x10_0000),
    ];
    for (size, max) in limits {
        for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
            assert_eq!(verdict(e, &sized(size, max)), ST_OK, "word {size}");
        }
    }
    refused(&limits.map(|(size, max)| (format!("word {size}"), sized(size, max + 1))));
}

// TRLC-LINKS: REQ-FW-201
#[test]
fn bad_relocations_are_refused() {
    let first_of_data = |w: &[u32], at: &Parts| {
        let of_data = |k: &usize| w[*k] >> 16 & 1 == 1;
        (at.relocs..at.imports).step_by(2).find(of_data).unwrap()
    };
    refused(&changed(&[
        ("target", &|w, at| w[at.relocs] |= 3 << 20),
        ("section", &|w, at| w[at.relocs] |= 2 << 16),
        ("type", &|w, at| w[at.relocs] ^= 1 << 24),
        ("offset in the code", &|w, at| w[at.relocs + 1] = w[4]),
        ("offset in the data", &|w, at| w[at.imports - 1] = w[5]),
        ("offset 2^32-1", &|w, at| w[at.imports - 1] = u32::MAX),
        ("one field twice", &|w, at| {
            w[at.relocs + 3] = w[at.relocs + 1]
        }),
        ("out of order", &|w, at| {
            w.swap(at.relocs, at.relocs + 2);
            w.swap(at.relocs + 1, at.relocs + 3);
        }),
        ("code after data", &|w, at| {
            let k = first_of_data(w, at);
            w.swap(k - 2, k);
            w.swap(k - 1, k + 1);
        }),
        ("import of the image", &|w, at| {
            w[at.relocs] = 4 << 24 | 2 << 20 | w[8]
        }),
        ("import of the engine", &|w, at| w[at.imports] = 60_000),
    ]));
}

// TRLC-LINKS: REQ-FW-201
#[test]
fn bad_classes_are_refused() {
    refused(&changed(&[
        ("inputs", &|w, at| w[at.class + 1] += 1),
        ("outputs", &|w, at| w[at.class + 2] += 1),
        ("parameters", &|w, at| w[at.class + 3] += 1),
        ("state", &|w, at| w[at.class + 5] += 1),
        ("parameter table", &|w, at| w[at.class + 4] = w[5] - 7),
        ("parameter table 2^32-1", &|w, at| {
            w[at.class + 4] = u32::MAX
        }),
        ("a function outside the code", &|w, at| {
            w[at.class + 8] = w[4]
        }),
        ("a function that is a number", &|w, at| w[at.class + 9] = 1),
    ]));
}

/// The values of the parameter table reach the sound without another check: each has to be a number, and the
/// default within the range.
// TRLC-LINKS: REQ-FW-201
#[test]
fn a_parameter_table_with_a_wrong_value_is_refused() {
    let good = snd::words(&snd::image("shape"));
    let at = parts(&good);
    let table = at.relocs - good[5] as usize + good[at.class + 4] as usize;
    let [min, max] = [0, 1].map(|k| f32::from_bits(good[table + k]));
    let bad = [
        (0, f32::NAN),
        (0, f32::NEG_INFINITY),
        (0, -3e38),
        (1, f32::NAN),
        (1, f32::INFINITY),
        (1, 3e38),
        (1, min - 1.0),
        (2, f32::NAN),
        (2, f32::INFINITY),
        (2, max + 1.0),
        (2, min - 1.0),
    ];
    let case = |(place, value): (usize, f32)| {
        let mut w = good.clone();
        w[table + place] = value.to_bits();
        snd::seal(&mut w);
        (format!("word {place} is {value}"), w)
    };
    refused(&bad.map(case));
}

/// A good image with one more relocation, which stands where the order of the offsets wants it: of a word
/// of the data or of an instruction.
// TRLC-LINKS: REQ-FW-201
fn with_relocation(of_data: bool, offset: u32) -> Vec<u32> {
    let mut w = snd::words(&snd::image("shape"));
    let at = parts(&w);
    let after =
        |k: &usize| *k == at.imports || (w[*k] >> 16 & 1 == 1, w[k + 1]) > (of_data, offset);
    let k = (at.relocs..=at.imports).step_by(2).find(after).unwrap();
    let kind = if of_data { 1 << 24 | 1 << 16 } else { 4 << 24 };
    w.splice(k..k, [kind | 1 << 20, offset]);
    w[7] += 1;
    w[2] += 2;
    snd::seal(&mut w);
    w
}

/// A relocation of a number of the class (type, channels, parameters, state) would add an address to
/// it after it was checked.
// TRLC-LINKS: REQ-FW-201
#[test]
fn a_class_number_takes_no_relocation() {
    let class = snd::words(&snd::image("shape"))[9];
    let relocated = |n: u32| (format!("class word {n}"), with_relocation(true, class + n));
    refused(&[0, 1, 2, 3, 5].map(relocated));
}

/// One more relocation just behind the code or the data; of the last instruction it is a good one.
// TRLC-LINKS: REQ-FW-201
#[test]
fn a_relocation_past_the_end_is_refused() {
    let good = snd::words(&snd::image("shape"));
    let last = with_relocation(false, good[4] - 1);
    assert_eq!(verdict(&mut Sim::new(), &last), ST_OK);
    assert_eq!(verdict(&mut Host::new(), &last), ST_OK);
    refused(&[
        ("behind the code".into(), with_relocation(false, good[4])),
        ("behind the data".into(), with_relocation(true, good[5])),
    ]);
}

/// An image that ends early, whether RES_BEGIN says so or not.
// TRLC-LINKS: REQ-FW-201
#[test]
fn short_images_are_refused() {
    let good = snd::words(&snd::image("shape"));
    let lengths = [
        1,
        HEADER_WORDS,
        HEADER_WORDS + 1,
        good.len() / 2,
        good.len() - 1,
    ];
    refused(&lengths.map(|n| (format!("{n} words"), good[..n].to_vec())));
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for n in lengths {
            let mut messages = resource(1, RES_MODULE, &good[..n]);
            messages.pop();
            messages[0] = msg(OP_RES_BEGIN, NONE, &[1, RES_MODULE, good.len() as u32]);
            e.send(&messages);
            assert_eq!(e.ask([OP_RES_END, NONE], &[1]), ST_BAD_MODULE, "{n} words");
        }
    }
}

/// Every length with every case.
// TRLC-LINKS: REQ-FW-201
fn pairs_of<'a, T>(sizes: &'a [usize], cases: &'a [T]) -> impl Iterator<Item = (usize, &'a T)> {
    sizes.iter().flat_map(|n| cases.iter().map(|c| (*n, c)))
}

/// The check takes the words in steps of 32, its checksum too: wherever the pieces of the host end, a good image is taken
/// and one with a flipped bit is not, in the first and the last word of a step and of the image.
// TRLC-LINKS: REQ-FW-201
#[test]
fn a_flipped_bit_is_found_however_the_image_is_cut() {
    let good = snd::words(&snd::image("shape"));
    let last = good.len() - 1;
    let images = [16, 47, 48, 79, last - 1, last].map(|k| {
        let mut w = good.clone();
        w[k] ^= 1 << (k % 32);
        (format!("a bit of word {k}"), ST_BAD_MODULE, w)
    });
    let whole = [("the good image".to_string(), ST_OK, good)];
    let cases: Vec<_> = whole.iter().chain(&images).collect();
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for (piece, (name, status, w)) in pairs_of(&[1, 31, 32, 33, 240], &cases) {
            assert_eq!(
                in_pieces(e, w, piece),
                *status,
                "{name} in pieces of {piece}"
            );
        }
    }
}

/// The words of a module come once, in order.
// TRLC-LINKS: REQ-FW-201
#[test]
fn module_words_are_not_sent_twice() {
    let mut e = Sim::new();
    e.send(&[msg(OP_RES_BEGIN, NONE, &[1, RES_MODULE, 100])]);
    assert_eq!(e.ask([OP_RES_DATA, NONE], &[1, 0, 7, 8]), ST_OK);
    assert_eq!(e.ask([OP_RES_DATA, NONE], &[1, 1, 9]), ST_BAD_ARG);
    assert_eq!(e.ask([OP_RES_DATA, NONE], &[1, 3, 9]), ST_BAD_ARG);
}

/// A message straight to the engine: the shim would finish the check of a module before the next one.
/// False: the engine wants it again later.
// TRLC-LINKS: REQ-FW-201
fn take(_: &mut Host, m: &[u32]) -> bool {
    unsafe { proto_rx(m.as_ptr(), m.len() as u32) != 0 }
}

/// Sends every word of the module `id`, but not its end; no word is checked yet.
// TRLC-LINKS: REQ-FW-201
fn arrive(e: &mut Host, id: u32) {
    let mut messages = snd::load(id, "shape");
    messages.pop();
    assert!(messages.iter().all(|m| take(e, m)));
}

/// One module arrives at a time: a second one takes the check over, and the first is refused. The
/// second end waits for the first, and both are answered.
// TRLC-LINKS: REQ-FW-201, REQ-FW-209
#[test]
fn a_second_module_takes_the_check_over() {
    let mut e = Host::new();
    let end = |id: u32| msg_tag([OP_RES_END, NONE, TAG_ACK | id], &[id]);
    arrive(&mut e, 1);
    arrive(&mut e, 2);
    assert!(take(&mut e, &end(1)) && !take(&mut e, &end(2)));
    e.send(&[end(2)]); // with the idle time in which the check ends
    let answers: Vec<Vec<u32>> = e.take().into_iter().map(|m| m[2..].to_vec()).collect();
    let want = [[1, OP_RES_END, ST_BAD_MODULE], [2, OP_RES_END, ST_OK]];
    assert_eq!(answers, want);
}

/// The end of a module is answered before what frees it is done.
// TRLC-LINKS: REQ-FW-209, REQ-FW-201
#[test]
fn a_module_is_answered_before_it_is_freed() {
    for freed in [&[1][..], &[]] {
        let mut e = Host::new();
        arrive(&mut e, 1);
        let free = msg_tag([OP_RES_FREE, NONE, TAG_ACK | 2], freed);
        assert!(take(
            &mut e,
            &msg_tag([OP_RES_END, NONE, TAG_ACK | 1], &[1])
        ));
        assert!(!take(&mut e, &free));
        e.send(&[free]);
        let answers: Vec<Vec<u32>> = e.take().into_iter().map(|m| m[2..].to_vec()).collect();
        assert_eq!(answers, [[1, OP_RES_END, ST_OK], [2, OP_RES_FREE, ST_OK]]);
    }
}

/// A resource that has ended does not change any more.
// TRLC-LINKS: REQ-FW-209
#[test]
fn a_resource_takes_no_words_after_its_end() {
    let mut e = Sim::new();
    e.send(&resource(1, RES_IR, &[7, 8]));
    assert_eq!(e.ask([OP_RES_DATA, NONE], &[1, 0, 9]), ST_BAD_ARG);
    assert_eq!(e.ask([OP_RES_END, NONE], &[1]), ST_BAD_ARG);
}

/// The check stops when the module goes: its words may be another resource's by then.
// TRLC-LINKS: REQ-FW-201, REQ-FW-209
#[test]
fn a_module_that_is_gone_is_checked_no_more() {
    let lost = msg(OP_RES_BEGIN, NONE, &[1, RES_MODULE, 1000]);
    let words = msg(OP_RES_DATA, NONE, &[&[1, 0], &[0; 200][..]].concat());
    for gone in [
        msg(OP_RES_FREE, NONE, &[1]),
        msg(OP_RES_FREE, NONE, &[]),
        msg(OP_RES_END, NONE, &[1]),
    ] {
        let mut e = Host::new();
        assert!([&lost, &words, &gone].iter().all(|m| take(&mut e, m)));
        assert_eq!(unsafe { proto_check_step() }, 0, "{gone:?}");
    }
}

// ---- loading ----

/// The shaper as node 1 (IN to OUT) with resource `id`.
// TRLC-LINKS: REQ-FW-202
fn shaper(id: u32) -> Vec<u32> {
    node([1, T_MODULE + id, 0, 0], &[IN], &[OUT])
}

/// The shaper's output against its formula.
// TRLC-LINKS: REQ-FW-200
fn check_shaper(e: &mut Sim, formula: impl Fn(f32) -> f32) {
    let x = sig::sine(1000.0, 0.8, BLOCK * 20);
    let (y, _) = e.run([IN, 0, OUT, 0], &x, &[]);
    let want: Vec<f32> = x.iter().map(|v| formula(*v)).collect();
    let error = sig::rel_err(&y, &want);
    assert!(error < 2e-6, "{error}");
}

/// Calls, constants, a table of functions and zeroed data work at the place they are loaded to.
// TRLC-LINKS: REQ-FW-200, REQ-FW-202
#[test]
fn a_module_plays() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "shape"));
    graph(&mut e, &[shaper(1), param_ramp(1, 0, [3.0, 0.0])]);
    check_shaper(&mut e, |x| (3.0 * x).tanh());
    e.send(&[param(1, 1, 1.0)]);
    check_shaper(&mut e, |x| 2.0 * (3.0 * x).clamp(-0.5, 0.5));
}

/// A graph's modules go with it: the next one uses their memory, and a resource id can be a
/// different module then.
// TRLC-LINKS: REQ-FW-203
#[test]
fn a_module_goes_with_its_graph() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "shape"));
    e.send(&snd::load(2, "slow"));
    graph(&mut e, &[shaper(1)]);
    let used = e.call("_mod_code_used", &[]).0;
    graph(
        &mut e,
        &[
            node([1, T_MODULE + 2, 0, 0], &[IN], &[OUT]),
            node([2, T_MODULE + 1, 0, 0], &[IN], &[G]),
        ],
    );
    let (y, _) = e.run([IN, 0, OUT, G], &[0.25; BLOCK], &[]);
    assert_eq!(y, [1.25; BLOCK]);
    e.send(&snd::load(1, "slow"));
    graph(&mut e, &[shaper(1)]);
    let (y, _) = e.run([IN, 0, OUT, 0], &[0.5; BLOCK], &[]);
    assert_eq!(y, [1.5; BLOCK]);
    e.send(&snd::load(1, "shape"));
    graph(&mut e, &[shaper(1)]);
    assert_eq!(e.call("_mod_code_used", &[]).0, used);
}

/// Two nodes of one module share its code and have a state each.
// TRLC-LINKS: REQ-FW-202
#[test]
fn nodes_of_a_module_share_its_code() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "shape"));
    graph(&mut e, &[shaper(1)]);
    let used = e.call("_mod_code_used", &[]).0;
    let second = node([2, T_MODULE + 1, 0, 0], &[IN], &[OUT + 1]);
    graph(&mut e, &[shaper(1), second, param_ramp(2, 0, [0.0, 0.0])]);
    assert_eq!(e.call("_mod_code_used", &[]).0, used);
    let (a, b) = e.run([IN, 0, OUT, OUT + 1], &[0.5; BLOCK], &[]);
    assert!((a[0] - 0.5f32.tanh()).abs() < 1e-6);
    assert_eq!(b, [0.0; BLOCK]);
}

/// The shaper with code after its own up to the most instructions a module may have, and data and
/// relocations up to the longest image.
// TRLC-LINKS: REQ-FW-200
fn largest() -> Image {
    let mut i = snd::image("shape");
    i.code.resize(MAX_CODE as usize, 0);
    let (used, state) = (i.data.len() as u32, i.state_int);
    i.data.resize((MAX_DATA - i.bss) as usize, 0);
    let words = HEADER_WORDS + i.code.len() * 3 / 2 + i.data.len() + i.imports.len();
    let free = (MAX_WORDS - words) / 2 - i.relocs.len();
    let filler = soundpack::dspx::Reloc {
        ty: 1,
        base: soundpack::dspx::Base::Data,
        in_code: false,
        offset: 0,
    };
    let room = i.data.len() as u32 - used;
    let more = (used..used + room.min(free as u32))
        .map(|offset| soundpack::dspx::Reloc { offset, ..filler });
    i.relocs.extend(more);
    assert_eq!(i.state_int, state);
    i
}

/// A module without room is refused and the engine goes on.
// TRLC-LINKS: REQ-FW-200
#[test]
fn a_full_code_memory_refuses_a_module() {
    let mut e = Sim::new();
    let big = {
        let mut i = snd::image("shape");
        i.code.resize(MAX_CODE as usize, 0);
        snd::words(&i)
    };
    e.send(&resource(1, RES_MODULE, &big));
    e.send(&resource(2, RES_MODULE, &big));
    e.send(&[graph_begin(), shaper(1)]);
    let second = [T_MODULE + 2, 0, 0, 1, 1, IN, G];
    assert_eq!(e.ask([OP_NODE_ADD, 2], &second), ST_NO_MEMORY);
    e.send(&[graph_end()]);
    e.run([0; 4], &[0.0; BLOCK * FADE], &[]);
    check_shaper(&mut e, f32::tanh);
}

// TRLC-LINKS: REQ-FW-202
#[test]
fn only_a_whole_module_is_a_node_type() {
    let mut e = Sim::new();
    e.send(&resource(1, RES_IR, &[0; 16]));
    e.send(&[
        msg(OP_RES_BEGIN, NONE, &[2, RES_MODULE, 100]),
        graph_begin(),
    ]);
    for id in [0, 1, 2, 3, 65, 0xFFFF_BFFF] {
        let add = [T_MODULE.wrapping_add(id), 0, 0, 1, 1, IN, OUT];
        assert_eq!(e.ask([OP_NODE_ADD, 1], &add), ST_BAD_TYPE, "resource {id}");
    }
}

/// The engine's own nodes in every graph of the unit, by DSP: (type, inputs, outputs). The mixer
/// as the host builds it, the guard of the outputs, then the tuner, the looper and the metronome.
const OWN: [&[[u32; 3]]; 2] = [
    &[
        [2, 2, 2],
        [2, 2, 2],
        [1, 1, 1],
        [7, 1, 0],
        [8, 2, 2],
        [9, 0, 2],
    ],
    &[
        [4, 2, 2],
        [4, 2, 2],
        [4, 2, 2],
        [2, 2, 2],
        [2, 2, 2],
        [2, 2, 2],
        [2, 2, 2],
        [10, 2, 2],
        [7, 1, 0],
        [8, 2, 2],
        [9, 0, 2],
    ],
];

/// The arguments of NODE_ADD for a node of this type.
// TRLC-LINKS: REQ-FW-217
fn args([ty, ins, outs]: [u32; 3]) -> Vec<u32> {
    let io = (0..ins).map(|k| IN + k).chain((0..outs).map(|k| G + 8 + k));
    [ty, 0, 0, ins, outs].into_iter().chain(io).collect()
}

/// Whether a module that takes this many words of internal memory fits beside them.
// TRLC-LINKS: REQ-FW-217
fn fits(own: &[[u32; 3]], words: u32) -> bool {
    let mut e = Sim::new();
    let mut i = snd::image("shape");
    let class = i.class_off as usize;
    i.state_int = words - i.data.len() as u32 - i.bss;
    i.data[class + 5] = i.state_int;
    e.send(&resource(1, RES_MODULE, &snd::words(&i)));
    e.send(&[graph_begin()]);
    for (slot, &n) in (2..).zip(own) {
        assert_eq!(e.ask([OP_NODE_ADD, slot], &args(n)), ST_OK, "{n:?}");
    }
    e.ask([OP_NODE_ADD, 1], &args([T_MODULE + 1, 1, 1])) == ST_OK
}

/// The internal memory that soundc, the host and the studio count on is there.
// TRLC-LINKS: REQ-FW-217
#[test]
fn a_module_gets_the_memory_of_the_limits() {
    for own in OWN {
        assert!(fits(own, limits::INTERNAL_WORDS));
        assert!(!fits(own, limits::INTERNAL_WORDS + 1000));
    }
}

/// So is the memory for code: a large module and one that fills the rest.
// TRLC-LINKS: REQ-FW-217
#[test]
fn modules_get_the_code_memory_of_the_limits() {
    let sized = |code: u32| {
        let mut i = snd::image("shape");
        i.code.resize(code as usize, 0);
        snd::words(&i)
    };
    let mut e = Sim::new();
    let rest = limits::CODE_WORDS - MAX_CODE;
    for (id, code) in [(1, MAX_CODE), (2, rest), (3, 200)] {
        e.send(&resource(id, RES_MODULE, &sized(code)));
    }
    e.send(&[graph_begin()]);
    let mut add = |id: u32| e.ask([OP_NODE_ADD, id], &args([T_MODULE + id, 1, 1]));
    assert_eq!([add(1), add(2), add(3)], [ST_OK, ST_OK, ST_NO_MEMORY]);
}

/// The engine itself has the mixer, the tuner, the looper, the metronome and the guard of the outputs:
/// no sound.
// TRLC-LINKS: REQ-FW-130
#[test]
fn every_sound_is_a_module() {
    let mut e = Sim::new();
    e.send(&[graph_begin()]);
    let own = |t: &u32| e.ask([OP_NODE_ADD, 1], &[*t, 0, 0, 0, 0]) != ST_BAD_TYPE;
    let types: Vec<u32> = (0..256).filter(own).collect();
    assert_eq!(types, [1, 2, 3, 4, 5, 7, 8, 9, 10]);
}

/// What a module costs the main loop: its check, spread over the messages, and its loading in one
/// go. The largest one loads in well under the 20 ms a change of sounds may take.
// TRLC-LINKS: REQ-FW-200, REQ-FW-201
#[test]
fn loading_is_quick() {
    let mut e = Sim::new();
    let words = snd::words(&largest());
    let cycles: Vec<u64> = resource(1, RES_MODULE, &words)
        .iter()
        .map(|m| e.msg_cycles(m))
        .collect();
    e.send(&[graph_begin()]);
    let load = e.msg_cycles(&shaper(1));
    let ms = |cycles: u64| cycles as f64 / 450_000.0;
    let (check, longest) = (cycles.iter().sum::<u64>(), *cycles.iter().max().unwrap());
    eprintln!(
        "{} words: check {:.2} ms in {} messages (longest {longest} cycles), load {:.2} ms",
        words.len(),
        ms(check),
        cycles.len(),
        ms(load)
    );
    assert!(ms(load) < 20.0 && longest < limits::BLOCK as u64 / 2);
}

// ---- events ----

/// A tone generator of the synthesiser part on outputs `out`.. (number, velocity, bend, tempo).
// TRLC-LINKS: REQ-FW-210
fn tone(slot: u32, out: u32) -> Vec<u32> {
    let outs: Vec<u32> = (out..out + 4).collect();
    node([slot, T_MODULE + 2, PART_SYNTH, 0], &[], &outs)
}

/// The source on `IN`, its count on `G`.
// TRLC-LINKS: REQ-FW-210
fn source(slot: u32) -> Vec<u32> {
    node([slot, T_MODULE + 1, PART_GUITAR, 0], &[IN], &[G])
}

/// An engine with the source (1) and the tone generator (2) as resources, events routed.
// TRLC-LINKS: REQ-FW-210
fn with_events(report: u32) -> Sim {
    let mut e = Sim::new();
    e.send(&snd::load(1, "source"));
    e.send(&snd::load(2, "tone"));
    e.send(&[msg(OP_MIDI_ROUTE, NONE, &[PART_SYNTH, report])]);
    e
}

/// One block with the source's input at `x`: the first samples of `outs`.
// TRLC-LINKS: REQ-FW-210
fn step(e: &mut Sim, x: f32, outs: &[u32]) -> Vec<f32> {
    let y = e.run_v(1, &[(IN, &[x; BLOCK])], outs);
    y.iter().map(|c| c[0]).collect()
}

/// The nodes after the source get its events in the same block, those before it in the next.
// TRLC-LINKS: REQ-FW-210
#[test]
fn events_reach_the_nodes_of_the_part() {
    let mut e = with_events(0);
    graph(&mut e, &[tone(1, G + 4), source(2), tone(3, G + 8)]);
    let (silent, played, bent) = ([0.0; 3], [121.0, 1.0, 0.0], [121.0, 1.0, -2.0]);
    let steps = [
        (2.0, silent, played),
        (0.0, played, played),
        (-2.0, played, bent),
        (0.0, bent, bent),
    ];
    let outs = [4, 5, 6, 8, 9, 10].map(|k| G + k);
    for (block, (x, before, after)) in steps.into_iter().enumerate() {
        let y = step(&mut e, x, &outs);
        assert_eq!(y, [before, after].concat(), "block {block}");
    }
    assert!(e.take().iter().all(|m| m[0] != MSG_NODE_EVENT));
}

// TRLC-LINKS: REQ-FW-210
#[test]
fn a_block_takes_sixteen_events() {
    let mut e = with_events(0);
    graph(&mut e, &[source(1), tone(2, G + 4)]);
    assert_eq!(step(&mut e, 20.0, &[G]), [16.0]);
    assert_eq!(step(&mut e, 20.0, &[G, G + 5]), [32.0, 8.0]);
}

/// The host hears of the events too when it asks for them, with a note's velocity as a float.
// TRLC-LINKS: REQ-FW-211
#[test]
fn events_are_reported() {
    let mut e = with_events(1);
    graph(&mut e, &[source(7)]);
    e.take();
    step(&mut e, 1.0, &[]);
    step(&mut e, -3.0, &[]);
    let events: Vec<_> = e
        .take()
        .into_iter()
        .filter(|m| m[0] == MSG_NODE_EVENT)
        .collect();
    let note = vec![MSG_NODE_EVENT, 4, 7, 1, 60, 0.5f32.to_bits()];
    let bend = vec![MSG_NODE_EVENT, 4, 7, 3, 0, (-3.0f32).to_bits()];
    assert_eq!(events, [note, bend]);
}

/// The notes a source has started end when it is bypassed or the route changes.
// TRLC-LINKS: REQ-FW-214
#[test]
fn a_source_that_goes_leaves_no_note_on() {
    let ends = [bypass(1, BYP_BYPASS), msg(OP_MIDI_ROUTE, NONE, &[NONE, 0])];
    for end in ends {
        let mut e = with_events(0);
        graph(&mut e, &[source(1), tone(2, G + 4)]);
        assert_eq!(step(&mut e, 1.0, &[G + 4]), [60.0]);
        e.send(&[end]);
        e.run([0; 4], &[0.0; BLOCK * 20], &[]);
        assert_eq!(step(&mut e, 0.0, &[G + 4]), [0.0]);
    }
}

/// Notes from the host reach a module like any other node, and it follows the tempo.
// TRLC-LINKS: REQ-FW-208, REQ-FW-210
#[test]
fn a_module_gets_the_hosts_notes_and_tempo() {
    let mut e = with_events(0);
    e.send(&[transport(false, [90.0, 0.0], None)]);
    graph(&mut e, &[tone(1, G)]);
    assert_eq!(step(&mut e, 0.0, &[G + 3]), [90.0]);
    e.send(&[
        note_on(PART_SYNTH, 64, 0.25),
        transport(true, [133.0, 0.0], None),
    ]);
    assert_eq!(step(&mut e, 0.0, &[G, G + 1, G + 3]), [64.0, 0.25, 133.0]);
    e.send(&[note_off(PART_SYNTH, 64)]);
    assert_eq!(step(&mut e, 0.0, &[G]), [0.0]);
}

// ---- idle work ----

/// When the time for the set-up of a graph is over, the sound that is not ready is bypassed and named, and
/// the one that is ready plays.
// TRLC-LINKS: REQ-FW-239, REQ-FW-132
#[test]
fn a_sound_that_never_gets_ready_is_bypassed() {
    let mut e = Sim::new();
    e.send(&[snd::load(1, "never"), snd::load(2, "busy")].concat());
    e.send(&[
        graph_begin(),
        node([3, T_MODULE + 1, 0, 0], &[IN], &[OUT]),
        param(3, 0, 9.0), // no such model
        node([4, T_MODULE + 2, 0, 0], &[], &[G]),
    ]);
    assert_eq!(e.call("_graph_prep_step", &[]).0, 1, "one is not ready");
    e.call("_graph_prep_stop", &[]);
    let fault = [MSG_NODE_FAULT, 4, 3, FAULT_SET_UP, 0, 0];
    assert_eq!(faults(&mut e), [fault]);
    e.send(&[graph_end()]);
    let x = [0.5; BLOCK * FADE * 2];
    let (y, calls) = e.run([IN, 0, OUT, G], &x, &[]);
    assert_eq!(y[BLOCK * FADE..], x[BLOCK * FADE..]);
    assert!(calls[BLOCK * FADE] > 0.0);
}

/// Three sounds with idle work: after a block each has a call when there is time for all, and the turns go
/// on where they stopped when there is not.
// TRLC-LINKS: REQ-FW-227
#[test]
fn idle_work_takes_turns_in_the_time_that_is_left() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "busy"));
    let busy = |slot: u32| node([slot, T_MODULE + 1, PART_GUITAR, 0], &[], &[G + slot]);
    graph(&mut e, &[1, 2, 3].map(busy));
    let outs = [G + 1, G + 2, G + 3];
    let mut before = step(&mut e, 0.0, &outs);
    // the calls of each sound after a block with time for so many; a block of the test image itself has
    // time for all
    let mut turns = |time: usize| {
        e.call("_engine_block", &[]);
        let worked = (0..time)
            .filter(|_| e.call("_graph_idle", &[]).0 == 1)
            .count();
        let now = step(&mut e, 0.0, &outs);
        let new: Vec<f32> = now.iter().zip(&before).map(|(a, b)| a - b - 1.0).collect();
        before = now;
        (worked, new)
    };
    assert_eq!(turns(5), (3, vec![1.0; 3]));
    let mut all = [0.0; 3];
    for _ in 0..3 {
        let (worked, new) = turns(1);
        assert_eq!((worked, new.iter().sum()), (1, 1.0), "{new:?}");
        all.iter_mut().zip(new).for_each(|(a, x)| *a += x);
    }
    assert_eq!((turns(0), all), ((0, vec![0.0; 3]), [1.0; 3]));
}

// ---- items of the library ----

/// A new graph chooses the items of a sound. In the graph that plays the engine refuses another one, also none
/// in place of one, and does not give the module the one that it has.
// TRLC-LINKS: REQ-FW-228
#[test]
fn an_item_does_not_change_in_a_playing_graph() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "items"));
    let outs = [G + 1, G + 2, G + 3];
    let sound = node([1, T_MODULE + 1, PART_GUITAR, 0], &[], &outs);
    // the second item arrives after the node, before the node is given it
    let mut build = vec![sound.clone(), param(1, 0, 5.0)];
    build.extend(resource(6, RES_IR, &[0; 4]));
    build.push(param(1, 1, 6.0));
    graph(&mut e, &build);
    let playing = step(&mut e, 0.0, &outs);
    assert_eq!(playing[..2], [5.0, 6.0]);
    let sets = [
        (0, 7.0, ST_PLAYING),
        (1, 7.0, ST_PLAYING),
        (0, 0.0, ST_PLAYING),
        (0, 5.0, ST_OK),
        (1, 6.0, ST_OK),
    ];
    for (idx, item, status) in sets {
        let set = [idx, f32::to_bits(item), 0];
        assert_eq!(e.ask([OP_PARAM_SET, 1], &set), status, "{idx}: {item}");
    }
    // another item under the number of the first is another item
    e.send(&resource(5, RES_IR, &[0; 4]));
    for (idx, item, status) in [(0, 5.0, ST_PLAYING), (1, 6.0, ST_OK)] {
        let set = [idx, f32::to_bits(item), 0];
        assert_eq!(e.ask([OP_PARAM_SET, 1], &set), status, "{idx}: {item}");
    }
    assert_eq!(step(&mut e, 0.0, &outs), playing);
    // the item that a sound starts with is one that it was given too
    graph(&mut e, &[sound]);
    let set = [1, f32::to_bits(6.0), 0];
    assert_eq!(e.ask([OP_PARAM_SET, 1], &set), ST_OK);
}

/// While a graph is built, another item may come under the number of one that a sound was given already. When the
/// sound is given its next item, it gets the first again: else it would keep the old one, and the engine would take
/// it for the new one. Without another item it is not given twice.
// TRLC-LINKS: REQ-FW-228
#[test]
fn an_item_that_is_replaced_in_a_new_graph_is_given_again() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "items"));
    let outs = [G + 1, G + 2, G + 3];
    let mut times = [false, true].map(|again| {
        e.send(&resource(5, RES_IR, &[0; 4]));
        let mut build = vec![
            node([1, T_MODULE + 1, PART_GUITAR, 0], &[], &outs),
            param(1, 0, 5.0),
        ];
        if again {
            build.extend(resource(5, RES_IR, &[0; 4]));
        }
        build.push(param(1, 1, 6.0));
        graph(&mut e, &build);
        let y = step(&mut e, 0.0, &outs);
        assert_eq!(y[..2], [5.0, 6.0]);
        let set = [0, f32::to_bits(5.0), 0];
        assert_eq!(e.ask([OP_PARAM_SET, 1], &set), ST_OK);
        y[2]
    });
    times[1] -= times[0];
    assert_eq!(times, [4.0, 1.0], "two at the start, two chosen; one more");
}

// ---- the engine's services ----

const SERVICES: [&str; 7] = [
    "an item",
    "no item",
    "an event",
    "meters",
    "a report",
    "a long report",
    "the phase",
];
/// The calls in a block, and the item that the test module asks for.
const CALLS: u32 = 8;
const ITEM: u32 = 2;

/// What [`CALLS`] calls of a service add to a block on the engine, and in soundc's measurement.
// TRLC-LINKS: REQ-FW-234
fn calls_cost(e: &mut Sim, r: &mut Runner, service: usize) -> [u64; 2] {
    let silence = [[0.0; BLOCK]; 4];
    let [none, all] = [0, CALLS].map(|times| {
        for (k, v) in [service as f32, times as f32].into_iter().enumerate() {
            e.send(&[param(1, k as u32, v)]);
            r.param(k, v).unwrap();
        }
        e.take();
        r.take_cycles();
        assert_eq!(step(e, 0.0, &[G]), [times as f32], "{}", SERVICES[service]);
        let out = r.process(&silence).unwrap();
        assert_eq!(out[0][0], times as f32, "soundc: {}", SERVICES[service]);
        [e.cycles(), r.take_cycles()]
    });
    [all[0] - none[0], all[1] - none[1]]
}

/// soundc runs a sound without the engine; what the engine's services take must be in its figure.
// TRLC-LINKS: REQ-FW-234
#[test]
fn soundc_counts_the_services_of_the_engine() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "services"));
    e.send(&resource(ITEM, RES_IR, &[0; 64]));
    graph(
        &mut e,
        &[node([1, T_MODULE + 1, PART_GUITAR, 0], &[], &[G])],
    );
    let mut r = Runner::new(&snd::module("services")).unwrap();
    r.load_response(64);
    let cost = std::array::from_fn::<_, 7, _>(|k| calls_cost(&mut e, &mut r, k));
    for (name, [engine, soundc]) in SERVICES.iter().zip(cost) {
        println!("{name}: {CALLS} calls take {engine} cycles, soundc counts {soundc}");
    }
    assert!(cost
        .iter()
        .all(|[engine, soundc]| *engine > 0 && engine <= soundc));
}

// ---- what a sound does to the DSP ----

/// What makes the engine call the function `function` of the sound in slot 3, or of a new one.
// TRLC-LINKS: REQ-FW-320
fn cause(function: u32) -> Result<Vec<u32>, &'static str> {
    match function {
        1 => Ok(deep(4)),
        2 => Ok(param(3, 0, 2.0)),
        3 => Err("_engine_block"),
        4 => Ok(note_on(PART_SYNTH, 60, 1.0)),
        5 => Ok(msg(OP_NODE_RESET, 3, &[])),
        _ => Err("_graph_idle"),
    }
}

// TRLC-LINKS: REQ-FW-320
fn deep(slot: u32) -> Vec<u32> {
    node([slot, T_MODULE + 1, PART_SYNTH, 0], &[], &[G])
}

/// Uses `words` of the stack in a function of the sound in slot 3; whether the DSP stops there.
// TRLC-LINKS: REQ-FW-320
fn dig(e: &mut Sim, function: u32, words: f32) -> bool {
    e.send(&snd::load(1, "deep"));
    e.send(&[graph_begin(), deep(3), param(3, 1, words)]);
    if function != 1 {
        e.send(&[graph_end()]); // (a new sound is taken before it only)
    }
    e.send(&[param(3, 0, function as f32)]);
    if function == 6 {
        e.call("_engine_block", &[]); // idle has its turn after a block
    }
    e.stops(cause(function).as_deref().map_err(|f| *f))
}

/// A sound that leaves its part of the stack stops the DSP, which names the sound and its function after the
/// next start, once. One within its limit does not, whichever function it is.
// TRLC-LINKS: REQ-FW-320
#[test]
fn a_sound_that_uses_too_much_stack_stops_the_dsp() {
    let reported = |e: &mut Sim| {
        e.send(&[hello(1, None)]);
        e.take()[0][9]
    };
    for function in 1..=6 {
        let mut e = Sim::new();
        assert!(
            !dig(&mut e, function, limits::STACK_WORDS as f32),
            "{function}"
        );
        e.init();
        assert_eq!(reported(&mut e), 0, "{function}");
        assert!(dig(&mut e, function, 1900.0), "{function}");
        e.init(); // as the start does: it clears the state of the engine
        let slot = if function == 1 { 4 } else { 3 };
        assert_eq!(reported(&mut e), function << 8 | slot);
        assert_eq!(reported(&mut e), 0);
        e.init();
        assert_eq!(reported(&mut e), 0);
    }
}

/// A node whose init failed is no node: none of its functions is called, whatever comes.
// TRLC-LINKS: REQ-FW-202, REQ-FW-054
#[test]
fn a_sound_whose_init_fails_is_not_called() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "fails"));
    let sound = |slot: u32| {
        [
            slot,
            T_MODULE + 1,
            PART_SYNTH,
            0,
            0,
            2,
            G + 2 * slot,
            G + 2 * slot + 1,
        ]
    };
    let add = |e: &mut Sim, slot: u32| e.ask([OP_NODE_ADD, slot], &sound(slot)[1..]);
    let everything = [
        msg(OP_NODE_RESET, 2, &[]),
        bypass(2, 1),
        bypass(2, 0),
        param(2, 0, 100.0),
        note_on(PART_SYNTH, 60, 1.0),
        note_off(PART_SYNTH, 60),
        transport(true, [97.0, 0.0], None),
    ];
    for graphs in 1..3 {
        // the second of three nodes fails, and does not come later either
        e.send(&[graph_begin()]);
        assert_eq!(
            [1, 2, 3].map(|slot| add(&mut e, slot)),
            [ST_OK, ST_NO_MEMORY, ST_OK]
        );
        e.send(&everything);
        e.send(&[graph_end()]);
        e.run([0; 4], &[0.0; BLOCK * FADE], &[]);
        assert_eq!(add(&mut e, 2), ST_LIVE);
        e.send(&everything);
        let outs = [G + 2, G + 3, G + 6, G + 7];
        let failures = step(&mut e, 0.0, &outs)[0];
        assert_eq!(step(&mut e, 0.0, &outs), [failures, 0.0, failures, 0.0]);
        assert_eq!(
            failures, 1.0,
            "graph {graphs}: one init failed (each graph starts the counts anew)"
        );
    }
}

// ---- meters and faults ----

/// Meters come every 50 ms: of each value the one furthest from 0.
// TRLC-LINKS: REQ-FW-212
#[test]
fn meters_report_their_peaks() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "shape"));
    graph(&mut e, &[shaper(1)]);
    let mut x = vec![0.0; BLOCK * 150];
    x[BLOCK * 80 + 5] = -0.5;
    e.take();
    e.run([IN, 0, OUT, 0], &x, &[]);
    let meters: Vec<_> = e
        .take()
        .into_iter()
        .filter(|m| m[0] == MSG_NODE_METERS)
        .collect();
    assert_eq!(meters.len(), 2);
    assert_eq!(
        meters[0],
        [MSG_NODE_METERS, 4, 1, 2, 0, (-1.0f32).to_bits()]
    );
    let peak = f32::from_bits(meters[1][4]);
    assert!((peak - 0.5f32.tanh()).abs() < 1e-6, "{peak}");
}

// TRLC-LINKS: REQ-FW-204, REQ-FW-215
fn faults(e: &mut Sim) -> Vec<Vec<u32>> {
    e.take()
        .into_iter()
        .filter(|m| m[0] == MSG_NODE_FAULT)
        .collect()
}

/// Of two modules that take too long together the slower one is bypassed and named.
// TRLC-LINKS: REQ-FW-204, REQ-FW-205, REQ-FW-132
#[test]
fn a_module_that_overruns_is_bypassed() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "slow"));
    let quick = node([5, T_MODULE + 1, 0, 0], &[IN], &[G]);
    let slow = node([6, T_MODULE + 1, 0, 0], &[G], &[OUT]);
    graph(
        &mut e,
        &[quick, slow, param(5, 0, 20.0), param(6, 0, 350.0)],
    );
    e.run([IN, 0, OUT, 0], &[0.0; BLOCK * 30], &[]);
    let f = faults(&mut e);
    assert_eq!(f.len(), 1, "{f:?}");
    assert_eq!(f[0][..4], [MSG_NODE_FAULT, 4, 6, FAULT_OVERRUN]);
    assert!(f[0][4] as u64 > limits::BLOCK as u64);
    let (y, _) = e.run([IN, 0, OUT, 0], &[0.0; BLOCK], &[]);
    assert_eq!(y, [1.0; BLOCK]);
}

/// A few blocks that take too long, far apart, are no reason to stop a sound.
// TRLC-LINKS: REQ-FW-204
#[test]
fn a_rare_overrun_is_accepted() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "slow"));
    graph(&mut e, &[shaper(1)]);
    for blocks in [3, 1501, 5] {
        let k = if blocks > 1500 { 0.0 } else { 350.0 };
        e.send(&[param(1, 0, k)]);
        e.run([IN, 0, OUT, 0], &vec![0.0; BLOCK * blocks], &[]);
    }
    assert_eq!(faults(&mut e), Vec::<Vec<u32>>::new());
}

/// After how many late blocks of so many `cycles` a sound is bypassed. The first comes at once, and each other one
/// `gaps` blocks after the one before it.
// TRLC-LINKS: REQ-FW-204
fn bypassed_after(gaps: &[usize], cycles: u32) -> Option<usize> {
    let mut e = Sim::new();
    e.send(&snd::load(1, "slow"));
    graph(&mut e, &[shaper(1)]);
    e.take();
    [0].iter().chain(gaps).position(|blocks| {
        e.run([IN, 0, OUT, 0], &vec![0.0; BLOCK * blocks], &[]);
        e.call("_engine_load", &[cycles, limits::BLOCK]);
        !faults(&mut e).is_empty()
    })
}

/// Eight late blocks within one second stop a sound: the last may come a whole second after the first, and not one
/// block later. A block that takes just a period is not late, with one cycle more it is.
// TRLC-LINKS: REQ-FW-204
#[test]
fn eight_late_blocks_within_a_second_stop_a_sound() {
    let late = limits::BLOCK + 1;
    let spread = |last: usize| [1, 1, 1, 1, 1, 1, last - 6];
    assert_eq!(bypassed_after(&spread(SECOND), late), Some(7));
    assert_eq!(bypassed_after(&spread(SECOND + 1), late), None);
    assert_eq!(bypassed_after(&[1; 9], late), Some(7));
    assert_eq!(bypassed_after(&[1; 9], limits::BLOCK), None);
}

/// It is any one second, not one that begins with the first late block: here one comes alone, six just before its
/// second is over and more behind it. The eighth of those within a second stops the sound, the ninth in all.
// TRLC-LINKS: REQ-FW-204
#[test]
fn late_blocks_across_the_end_of_a_second_count_together() {
    let late = limits::BLOCK + 1;
    let across = [SECOND - 6, 1, 1, 1, 1, 1, 2, 1, 1, 1, 1, 1, 1, 1];
    assert_eq!(bypassed_after(&across, late), Some(8));
}

/// Seven late blocks in every second are accepted for as long as they come, spread evenly or all at once, and one
/// more is not.
// TRLC-LINKS: REQ-FW-204
#[test]
fn seven_late_blocks_in_every_second_are_accepted() {
    let late = limits::BLOCK + 1;
    let even = SECOND / 7 + 1;
    assert_eq!(bypassed_after(&[even; 40], late), None);
    assert_eq!(bypassed_after(&[even - 1; 40], late), Some(7));
    let at_once = |every: usize| [1, 1, 1, 1, 1, 1, every - 6].repeat(5);
    assert_eq!(bypassed_after(&at_once(SECOND + 1), late), None);
    assert_eq!(bypassed_after(&at_once(SECOND), late), Some(7));
}

/// After a bypass the count begins anew: the next sound goes with the eighth late block after it, not before.
// TRLC-LINKS: REQ-FW-204
#[test]
fn a_bypass_starts_the_count_of_late_blocks_anew() {
    let mut e = Sim::new();
    e.send(&snd::load(1, "slow"));
    let second = node([2, T_MODULE + 1, 0, 0], &[IN], &[OUT]);
    graph(&mut e, &[shaper(1), second]);
    e.take();
    let mut stops = || {
        e.run([IN, 0, OUT, 0], &[0.0; BLOCK], &[]);
        e.call("_engine_load", &[limits::BLOCK + 1, limits::BLOCK]);
        !faults(&mut e).is_empty()
    };
    let stopped: Vec<usize> = (1..=20).filter(|_| stops()).collect();
    assert_eq!(stopped, [8, 16]);
}

/// NaN and infinity stay in the module that made them: silence, a report, then its input.
// TRLC-LINKS: REQ-FW-215, REQ-FW-132
#[test]
fn a_module_without_a_number_is_bypassed() {
    for bad in [f32::NAN, f32::INFINITY] {
        let mut e = Sim::new();
        e.send(&snd::load(1, "slow"));
        graph(&mut e, &[shaper(1)]);
        let mut x = [0.5; BLOCK * 2];
        x[7] = bad;
        let (y, _) = e.run([IN, 0, OUT, 0], &x, &[]);
        assert_eq!(y[..BLOCK], [0.0; BLOCK]);
        assert_eq!(y[BLOCK..], [0.5; BLOCK]);
        assert_eq!(
            faults(&mut e),
            [[MSG_NODE_FAULT, 4, 1, FAULT_NOT_FINITE, 0, 0]]
        );
    }
}

/// A sound without inputs falls silent when it is bypassed, also when its tails are to be kept, and comes back.
// TRLC-LINKS: REQ-FW-008
#[test]
fn a_bypassed_sound_without_inputs_is_silent() {
    let mut e = with_events(0);
    e.send(&[transport(false, [90.0, 0.0], None)]);
    graph(&mut e, &[tone(1, G)]);
    for (mode, tempo) in [
        (BYP_BYPASS, 0.0),
        (BYP_ACTIVE, 90.0),
        (BYP_TRAILS, 0.0),
        (BYP_ACTIVE, 90.0),
    ] {
        e.send(&[bypass(1, mode)]);
        e.run([0; 4], &[0.0; BLOCK * 20], &[]);
        assert_eq!(step(&mut e, 0.0, &[G + 3]), [tempo], "mode {mode}");
    }
}
