use dsp_tests::eng::{Engine, Host, Sim, BLOCK};
use dsp_tests::proto::*;
use dsp_tests::sig;

const G0: u32 = BUF_GENERAL;
/// How many buffers there are.
const BUFFERS: u32 = 192;

fn both(f: impl Fn(&mut dyn Engine) -> Vec<f32>) -> (Vec<f32>, Vec<f32>) {
    let s = f(&mut Sim::new());
    let h = f(&mut Host::new());
    (s, h)
}

// TRLC-LINKS: REQ-FW-010
#[test]
fn hello_and_ack() {
    let mut e = Sim::new();
    e.send(&[hello(2, None)]);
    let m = e.take();
    assert_eq!(m[0][0], MSG_HELLO);
    assert_eq!(&m[0][2..6], &[1, 2, 32, 48000]);
    // word 5: boot self-test results (none in the test image, which has no link), word 6:
    // DDR2 MiB found at boot (0: the test image does not probe)
    // word 7: the call into a sound in which the DSP stopped before
    // word 8: the outputs are held low, for nobody asked for the full level
    assert_eq!(m[0][1], 9);
    assert_eq!(m[0][7..], [0, 0, 0, 1]);
    e.send(&[msg_tag([OP_ECHO, NONE, TAG_ACK | 7], &[0xABCD])]);
    let m = e.take();
    assert_eq!(m[0], vec![0x7E, 1, 0xABCD]);
    assert_eq!(m[1], vec![MSG_ACK, 3, 7, OP_ECHO, 0]);
    // unknown type is refused even without an ack request
    e.send(&[graph_begin(), node([1, 999, 0, 0], &[BUF_HW_IN], &[G0])]);
    let m = e.take();
    assert_eq!(m[0][..5], [MSG_ACK, 3, 0, OP_NODE_ADD, 3]);
}

/// A HELLO with no number, or with that of no DSP, is refused: nobody is DSP 2, whose program drives pins, by
/// mistake. The right one after it is taken.
// TRLC-LINKS: REQ-FW-420
#[test]
fn hello_takes_the_numbers_of_the_two_dsps_only() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for operands in [&[][..], &[0], &[3], &[0x100_0002], &[u32::MAX, 3]] {
            e.send(&[msg(OP_HELLO, NONE, operands)]);
            let answer = [MSG_ACK, 3, 0, OP_HELLO, ST_BAD_ARG];
            assert_eq!(e.take(), [answer], "{operands:?}");
        }
        e.send(&[hello(1, None)]);
        assert_eq!(e.take()[0][..4], [MSG_HELLO, 9, 1, 1]);
    }
}

/// Whatever keeps nodes from running, what goes out of the DSP is then silent, and never the block before again.
/// Here the last node, which stands for the guard, or all of them no longer run.
// TRLC-LINKS: REQ-FW-422
#[test]
fn outputs_that_no_node_wrote_are_silent() {
    let x = sig::sine(1000.0, 0.9, BLOCK * 30);
    for out in [
        BUF_HW_OUT,
        BUF_HW_OUT + 15,
        BUF_LINK_OUT,
        BUF_LINK_OUT + 15,
        BUF_USB_OUT + 7,
    ] {
        for left in [1, 0] {
            let mut e = Sim::new();
            let first = node([1, 1, 0, 0], &[BUF_HW_IN], &[G0]);
            let last = node([2, 1, 0, 0], &[G0], &[out]);
            e.send(&[graph_begin(), first, last, graph_end()]);
            let played = e.run([BUF_HW_IN, 0, out, 0], &x, &[]).0;
            assert!(sig::peak(&played) > 0.8, "nothing played");
            e.call("_shim_lose_nodes", &[left]);
            let after = e.run([BUF_HW_IN, 0, out, 0], &x, &[]).0;
            assert_eq!(after, vec![0.0; x.len()], "buffer {out}, {left} left");
        }
    }
}

/// A sound whose set-up does not end is bypassed and named, and only that one; the graph plays with the others.
// TRLC-LINKS: REQ-FW-423
#[test]
fn a_set_up_that_does_not_end_is_given_up() {
    let mut e = Sim::new();
    let louder = |slot: u32, from: u32, to: u32| node([slot, 1, 0, 0], &[from], &[to]);
    e.send(&[
        graph_begin(),
        louder(7, BUF_HW_IN, G0),
        louder(9, G0, BUF_HW_OUT),
        param(7, 0, -6.0),
        param(9, 0, -12.0),
    ]);
    e.take();
    e.call("_shim_give_up", &[0b10]);
    assert_eq!(e.take(), [[MSG_NODE_FAULT, 4, 9, FAULT_SET_UP, 0, 0]]);
    e.send(&[graph_end()]);
    let y = e
        .run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &[0.5; BLOCK * 20], &[])
        .0;
    let heard = y[BLOCK * 19];
    assert!((heard - 0.5 * 0.501187).abs() < 1e-3, "{heard}");
}

/// A loud preset plays, and the next graph does not get the node that should feed its last one: silence, and not
/// the last block of the old preset over and over. It is the same in every buffer that a node can write.
// TRLC-LINKS: REQ-FW-369
#[test]
fn a_refused_node_leaves_silence_behind() {
    let x = sig::sine(1000.0, 0.9, BLOCK * 30);
    for shared in [G0, BUF_LINK_OUT, BUF_USB_OUT, BUF_HW_OUT + 9, 191] {
        let (s, h) = both(|e| {
            let feed = |ty: u32| node([1, ty, 0, 0], &[BUF_HW_IN], &[shared]);
            let last = || node([2, 1, 0, 0], &[shared], &[BUF_HW_OUT]);
            e.send(&[graph_begin(), feed(1), last(), graph_end()]);
            let old = e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]).0;
            assert!(sig::peak(&old) > 0.8, "nothing played");
            e.send(&[graph_begin()]); // (the fade-out begins)
            e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]);
            e.take();
            e.send(&[graph_begin(), feed(999), last(), graph_end()]);
            let answers = e.take();
            assert!(answers.contains(&vec![MSG_ACK, 3, 0, OP_NODE_ADD, ST_BAD_TYPE]));
            e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]).0
        });
        for new in [s, h] {
            assert_eq!(new, vec![0.0; x.len()], "buffer {shared}");
        }
    }
}

/// A graph that plays takes no node, whatever it is, and plays on as if nothing had come; the next graph takes it.
// TRLC-LINKS: REQ-FW-054, REQ-FW-367
#[test]
fn a_graph_that_plays_takes_no_node() {
    let loud = [node([1, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]), graph_end()];
    let second = || node([2, 1, 0, 1], &[BUF_HW_IN], &[BUF_HW_OUT]);
    let x = sig::sine(1000.0, 0.25, BLOCK * 40);
    let answers = |e: &mut dyn Engine| -> Vec<u32> {
        let acks = e.take().into_iter().filter(|m| m[0] == MSG_ACK);
        acks.map(|m| m[4]).collect()
    };
    let play = |late: &[Vec<u32>], want: &[u32]| {
        both(|e| {
            e.send(&[graph_begin()]);
            e.send(&loud);
            e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]);
            e.take();
            e.send(late);
            assert_eq!(answers(e), want);
            e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]).0
        })
    };
    let unknown = node([3, 999, 0, 0], &[BUF_HW_IN], &[G0]);
    // (a node that was refused is none: its parameter has no slot)
    let refused = play(
        &[second(), unknown, param(2, 0, 0.0)],
        &[ST_LIVE, ST_LIVE, 2],
    );
    assert_eq!(refused, play(&[], &[]));
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        e.send(&[graph_begin(), second(), graph_end(), second()]);
        assert_eq!(
            answers(e),
            [ST_LIVE],
            "between the two it is taken, behind them not"
        );
    }
}

// TRLC-LINKS: REQ-FW-010
#[test]
fn gain_chain_matches_host_and_level() {
    let x = sig::sine(1000.0, 0.5, BLOCK * 40);
    let (s, h) = both(|e| {
        e.send(&[
            graph_begin(),
            node([1, 1, 0, 0], &[BUF_HW_IN], &[G0]),
            node([2, 1, 0, 0], &[G0], &[BUF_HW_OUT]),
            param(1, 0, -6.0),
            graph_end(),
        ]);
        e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]).0
    });
    assert!(
        sig::rel_err(&s, &h) < 1e-5,
        "sim vs host {}",
        sig::rel_err(&s, &h)
    );
    // after the fade in: -6 dB of 0.5
    let tail = &s[BLOCK * 20..];
    assert!(
        (sig::peak(tail) - 0.5 * 0.501187).abs() < 2e-3,
        "{}",
        sig::peak(tail)
    );
}

/// The meter reports of `m`: several, the last one of output 0 at the mix's peak.
fn check_out_meter(m: &[Vec<u32>]) {
    let met: Vec<_> = m.iter().filter(|m| m[0] == MSG_METERS).collect();
    assert!(met.len() >= 3, "{} meter messages", met.len());
    let last = met.last().unwrap();
    assert_eq!(last[3], BUF_HW_OUT);
    let pk = f32::from_bits(last[4]);
    assert!(pk > 0.2 && pk < 0.26, "peak {pk}");
}

// TRLC-LINKS: REQ-FW-010, REQ-FW-121
#[test]
fn mixer_bus_bypass_and_meters() {
    let a = sig::sine(750.0, 0.25, BLOCK * 60);
    let b = sig::sine(1500.0, 0.25, BLOCK * 60);
    let mut e = Sim::new();
    e.send(&[
        graph_begin(),
        // two strips adding onto the bus G0/G0+1
        node([1, 4, 0, NF_ADD], &[BUF_HW_IN, BUF_HW_IN], &[G0, G0 + 1]),
        node(
            [2, 4, 0, NF_ADD],
            &[BUF_HW_IN + 1, BUF_HW_IN + 1],
            &[G0, G0 + 1],
        ),
        node([3, 2, 0, 0], &[G0, G0 + 1], &[BUF_HW_OUT, BUF_HW_OUT + 1]),
        param(3, 0, -6.0),
        graph_end(),
        meter_sub(10.0, &[BUF_HW_OUT]),
    ]);
    let (l, _) = e.run(
        [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1],
        &a,
        &b,
    );
    let t = &l[BLOCK * 30..];
    assert!(
        (sig::tone(t, 750.0) - 0.125).abs() < 3e-3,
        "440 {} 660 {}",
        sig::tone(t, 750.0),
        sig::tone(t, 1500.0)
    );
    assert!((sig::tone(t, 1500.0) - 0.125).abs() < 3e-3);
    check_out_meter(&e.take());
    // bypass the master gain: back to unity after the crossfade
    e.send(&[bypass(3, BYP_BYPASS)]);
    let (l, _) = e.run(
        [BUF_HW_IN, BUF_HW_IN + 1, BUF_HW_OUT, BUF_HW_OUT + 1],
        &a,
        &b,
    );
    let t = &l[BLOCK * 30..];
    assert!(
        (sig::tone(t, 750.0) - 0.25).abs() < 3e-3,
        "bypassed {}",
        sig::tone(t, 750.0)
    );
}

// TRLC-LINKS: REQ-FW-010, REQ-FW-120
#[test]
fn param_ramp_is_smooth() {
    let x = vec![1.0f32; BLOCK * 80];
    let (s, h) = both(|e| {
        e.send(&[
            graph_begin(),
            node([1, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]),
            graph_end(),
        ]);
        e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x[..BLOCK * 10], &[]);
        e.send(&[param_ramp(1, 0, [-20.0, 20.0])]);
        e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &x, &[]).0
    });
    assert!(sig::rel_err(&s, &h) < 1e-5);
    let max_step = sig::most(s.windows(2).map(|w| (w[1] - w[0]).abs()));
    assert!(max_step < 0.01, "step {max_step}");
    assert!((s.last().unwrap() - 0.1).abs() < 1e-3);
}

/// A parameter that has arrived costs nothing any more: the node searches for those that move only while one does.
// TRLC-LINKS: REQ-FW-120, REQ-FW-217
#[test]
fn a_ramp_that_has_ended_costs_nothing() {
    let way = [BUF_HW_IN, 0, BUF_HW_OUT, 0];
    let x = [0.1f32; BLOCK];
    let mut e = Sim::new();
    e.send(&[
        graph_begin(),
        node([1, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]),
        graph_end(),
    ]);
    // (a report or a meter is due in some of these blocks)
    let least = |e: &mut Sim| {
        let mut block = |_| {
            e.run(way, &x, &[]);
            e.cycles()
        };
        (0..60).map(&mut block).last();
        (0..8).map(&mut block).min()
    };
    let before = least(&mut e);
    for db in [-20.0, -3.0] {
        e.send(&[param_ramp(1, 0, [db, 20.0])]);
        assert_eq!(least(&mut e), before);
    }
}

/// A parameter arrives exactly at its goal, not at the sum of its steps.
// TRLC-LINKS: REQ-FW-120
#[test]
fn a_ramp_ends_at_its_goal() {
    let way = [BUF_HW_IN, 0, BUF_HW_OUT, 0];
    let ends = |ms: f32| {
        both(|e| {
            e.send(&[
                graph_begin(),
                node([1, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]),
                graph_end(),
            ]);
            let end = |db| {
                e.send(&[param_ramp(1, 0, [db, ms])]);
                e.run(way, &[1.0; BLOCK * 40], &[]).0[BLOCK * 40 - 1]
            };
            [-17.3, -0.7, 5.9, -31.1, 11.7].map(end).to_vec()
        })
    };
    assert_eq!(ends(20.0), ends(0.0));
}

/// Counts from the host must not make a length check wrap (fv-bounds): PARAM_SET_MANY with
/// 3 x count wrapping to the message length, NODE_ADD with input and output counts summing
/// past 2^32, RES_DATA with an offset plus length wrapping. Each is refused at once.
// TRLC-LINKS: REQ-FW-010
#[test]
fn wrapping_counts_are_refused() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        // count 0x55555556: 1 + 3 x count = 3 (mod 2^32), and the message has 3 operands
        e.send(&[msg_tag(
            [OP_PARAM_SET_MANY, NONE, TAG_ACK | 1],
            &[0x5555_5556, 0, 0],
        )]);
        let m = e.take();
        assert_eq!(
            m[0][..5],
            [MSG_ACK, 3, 1, OP_PARAM_SET_MANY, ST_BAD_ARG],
            "{m:?}"
        );
        // fv-bounds' exact message: 6 words, N = 4, no ack asked; it returns at once, refused
        // (a refusal is reported even without an ack request)
        e.send(&[vec![(OP_PARAM_SET_MANY << 24) | 4, 0, 0, 0x5555_5556, 0, 0]]);
        let m: Vec<_> = e.take().into_iter().filter(|m| m[0] == MSG_ACK).collect();
        assert!(
            !m.is_empty() && m.iter().all(|m| m[4] == ST_BAD_ARG),
            "{m:?}"
        );
        // inputs 0xFFFFFFFF, outputs 6: 5 + n_in + n_out = 10 (mod 2^32)
        let wraps = [1, 0, 0, 0xFFFF_FFFF, 6, 0, 0, 0, 0, 0];
        let add = msg_tag([OP_NODE_ADD, 1, TAG_ACK | 2], &wraps);
        e.send(&[graph_begin(), add]);
        let m = e.take();
        assert_eq!(m[0][..5], [MSG_ACK, 3, 2, OP_NODE_ADD, ST_BAD_ARG], "{m:?}");
        // a 16-word resource; data at offset 0xFFFFFFF0 with 0x20 words would wrap to 0x10
        e.send(&resource(5, 1, &[0; 16]));
        e.take();
        e.send(&[msg_tag(
            [OP_RES_DATA, NONE, TAG_ACK | 3],
            &[5, 0xFFFF_FFF0, 1, 2],
        )]);
        let m = e.take();
        assert_eq!(m[0][..5], [MSG_ACK, 3, 3, OP_RES_DATA, ST_BAD_ARG], "{m:?}");
    }
}

/// A node that names more buffers than its message brings is refused: the words behind the message are
/// those of an older one, here of a whole one just like it.
// TRLC-LINKS: REQ-FW-054, REQ-FW-010
#[test]
fn a_node_without_all_its_buffers_is_refused() {
    let whole = [1, 0, 0, 1, 1, BUF_HW_IN, BUF_HW_OUT];
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        e.send(&[graph_begin()]);
        for (tag, words, status) in [(1, 7, ST_OK), (2, 6, ST_BAD_ARG), (3, 5, ST_BAD_ARG)] {
            e.send(&[msg_tag([OP_NODE_ADD, tag, TAG_ACK | tag], &whole[..words])]);
            let m = e.take();
            assert_eq!(m[0][..5], [MSG_ACK, 3, tag, OP_NODE_ADD, status], "{m:?}");
        }
    }
}

/// A node on a buffer that is not there is refused: the number would be a place behind the buffers.
// TRLC-LINKS: REQ-FW-054, REQ-FW-010
#[test]
fn a_buffer_that_is_not_there_is_refused() {
    const LAST: u32 = 191;
    let cases = [
        (BUF_HW_IN, LAST, ST_OK),
        (LAST, BUF_HW_OUT, ST_OK),
        (BUF_HW_IN, LAST + 1, ST_BAD_ARG),
        (LAST + 1, BUF_HW_OUT, ST_BAD_ARG),
        (BUF_HW_IN, u32::MAX, ST_BAD_ARG),
    ];
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        e.send(&[graph_begin()]);
        for (slot, (from, to, status)) in (1..).zip(cases) {
            let given = e.ask([OP_NODE_ADD, slot], &[1, 0, 0, 1, 1, from, to]);
            assert_eq!(given, status, "{from:#x} to {to:#x}");
        }
    }
}

/// The engine measures 24 buffers at most: a longer list is refused, and so is one that names more buffers
/// than its message brings.
// TRLC-LINKS: REQ-FW-121, REQ-FW-010
#[test]
fn too_many_meters_are_refused() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for (count, sent, status) in [(24, 24, ST_OK), (25, 25, ST_BAD_ARG), (24, 23, ST_BAD_ARG)] {
            let mut a = vec![0, count];
            a.resize(2 + sent, BUF_HW_OUT);
            assert_eq!(e.ask([OP_METER_SUB, NONE], &a), status, "{count} of {sent}");
        }
    }
}

/// The first number that is no parameter of the node is refused: the table of its limits ends there.
// TRLC-LINKS: REQ-FW-120, REQ-FW-010
#[test]
fn a_parameter_past_the_last_is_refused() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        let gain = node([1, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]);
        e.send(&[graph_begin(), gain, graph_end()]);
        e.take();
        for (idx, status) in [(0, ST_OK), (1, ST_BAD_PARAM)] {
            e.send(&[msg_tag([OP_PARAM_SET, 1, TAG_ACK | 1], &[idx, 0])]);
            let m = e.take();
            assert_eq!(m[0][..5], [MSG_ACK, 3, 1, OP_PARAM_SET, status], "{m:?}");
        }
    }
}

/// A graph that is being built, with as many nodes as the list has.
// TRLC-LINKS: REQ-FW-054
fn full_list() -> Vec<Vec<u32>> {
    let gain = |slot| node([slot, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]);
    let mut messages = vec![graph_begin()];
    messages.extend((0..32).map(gain));
    messages
}

/// A module can write over the count of nodes and what lies behind the list. A block does not run that as a
/// node.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
#[test]
fn what_lies_behind_the_list_is_no_node() {
    let mut e = Sim::new();
    e.send(&full_list());
    e.send(&[graph_end()]);
    let whole = e.call("_engine_block", &[]).1;
    eprintln!("BUDGET 32 nodes: {whole} cycles a block");
    // what is left of a full DSP's period belongs to the host and to idle work, not to the search for it
    let search = e.call("_graph_idle", &[]).1;
    assert!(
        search < 32 * 40,
        "32 nodes without idle work: {search} cycles"
    );
    e.call("_shim_extra_node", &[40, 5]);
    e.call("_engine_block", &[]);
    assert_eq!(e.call("_shim_extra_left", &[]).0, 5, "it ran");
}

/// With a count that a module has written over, nothing that goes through the nodes leaves the list: each
/// would take some 2^31 steps, and stop at a place that is no node.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
#[test]
fn no_way_through_the_nodes_trusts_the_count() {
    let ways: [(&str, &[u32], u32); 9] = [
        ("_engine_block", &[], 80), // the meters are due once in 75 blocks
        ("_graph_tempo", &[], 1),
        ("_graph_part_event", &[NONE, 6, 0, 0], 1),
        ("_graph_idle", &[], 40),
        ("_graph_prep_step", &[], 40),
        ("_graph_prep_dirty", &[], 1),
        ("_graph_zero_list", &[], 1),
        ("_route_set", &[1, 0], 1),
        ("_watch_overrun", &[], 40),
    ];
    for (way, args, times) in ways {
        let mut e = Sim::new();
        e.send(&full_list());
        if !way.starts_with("_graph_prep") {
            e.send(&[graph_end()]); // it plays
        }
        for _ in 0..times {
            e.call("_shim_count", &[0x7FFF_FFFF]);
            e.call(way, args);
        }
    }
}

/// A module can write over the list of the buffers that a block clears. With a length or a buffer that does
/// not exist the block ends in its time, clears nothing beside the buffers, and the next one plays on.
// TRLC-LINKS: REQ-FW-004, REQ-FW-055
#[test]
fn a_damaged_list_of_buffers_clears_nothing_else() {
    for (length, id) in [
        (0x7FFF_FFFF, 0),
        (1, BUFFERS),
        (BUFFERS, 0x0800_0000),
        (u32::MAX, u32::MAX),
    ] {
        let mut e = Sim::new();
        let (first, _) = e.global("_g_buf", 1);
        let beside = first + BUFFERS * 32;
        let old = e.words(beside, 32);
        let marks: Vec<u32> = (1..=32).collect();
        for (at, mark) in (beside..).zip(&marks) {
            e.poke(at, *mark);
        }
        e.call("_shim_zero_list", &[length, id]);
        let cycles = e.call("_engine_block", &[]).1;
        assert_eq!(
            e.words(beside, 32),
            marks,
            "length {length:#x}, buffer {id:#x}"
        );
        for (at, word) in (beside..).zip(old) {
            e.poke(at, word);
        }
        assert!(cycles < 32_000, "length {length:#x}: {cycles} cycles");
        e.send(&full_list());
        let status = e.ask([OP_PARAM_SET, 31], &[0, 0]);
        assert_eq!(status, ST_OK, "length {length:#x}, buffer {id:#x}");
    }
}

/// The words behind the buffers, which hold `mark` while `act` runs: whether they still do.
// TRLC-LINKS: REQ-FW-004, REQ-FW-055
fn beside_the_buffers(e: &mut Sim, mark: u32, act: impl FnOnce(&mut Sim)) -> bool {
    let (first, _) = e.global("_g_buf", 1);
    let beside = first + BUFFERS * BLOCK as u32;
    let old = e.words(beside, BLOCK);
    for at in beside..beside + BLOCK as u32 {
        e.poke(at, mark);
    }
    act(e);
    let left = e.words(beside, BLOCK) == [mark; BLOCK];
    for (at, word) in (beside..).zip(old) {
        e.poke(at, word);
    }
    left
}

/// A gain that adds into its buffer or not, `blocks` blocks after its bypass went to `mode`.
// TRLC-LINKS: REQ-FW-004, REQ-FW-008
fn gain_in(flags: u32, mode: u32, blocks: usize) -> Sim {
    let mut e = Sim::new();
    let gain = node([1, 1, 0, flags], &[G0], &[G0 + 1]);
    e.send(&[graph_begin(), gain, graph_end()]);
    e.run_v(80, &[], &[G0]);
    e.send(&[bypass(1, mode)]);
    e.run_v(blocks, &[], &[G0]);
    e
}

/// The loudest value in buffer `id`.
// TRLC-LINKS: REQ-FW-004
fn loudest(e: &mut Sim, id: u32) -> f32 {
    let (first, _) = e.global("_g_buf", 1);
    let words = e.words(first + id * BLOCK as u32, BLOCK);
    words
        .iter()
        .fold(0.0, |m, &w| m.max(f32::from_bits(w).abs()))
}

/// One block of the node with every input at buffer `from` and every output at buffer `to`.
// TRLC-LINKS: REQ-FW-004, REQ-FW-055
fn block_with(e: &mut Sim, from: u32, to: u32) {
    e.call("_shim_wire", &[from, to]);
    e.call("_engine_block", &[]);
}

/// The node, `blocks` blocks after its bypass went to `mode`, with a buffer that does not exist as its input and
/// then as its output.
// TRLC-LINKS: REQ-FW-004, REQ-FW-008, REQ-FW-055
fn stays_inside_the_buffers(flags: u32, mode: u32, blocks: usize) {
    let what = format!("mode {mode}, {blocks} blocks, flags {flags}");
    let one = 1.0f32.to_bits();
    let mut e = gain_in(flags, mode, blocks);
    let (first, _) = e.global("_g_buf", 1);
    for at in 0..BLOCK as u32 {
        e.poke(first + (G0 + 2) * BLOCK as u32 + at, one);
    }
    // with buffers that exist: the node is one that reads and writes
    block_with(&mut e, G0 + 2, G0 + 3);
    assert!(loudest(&mut e, G0 + 3) > 0.1, "{what}: nothing was read");

    let kept = beside_the_buffers(&mut e, one, |e| block_with(e, BUFFERS, G0 + 4));
    assert!(kept, "{what}: the reader wrote");
    assert_eq!(loudest(&mut e, G0 + 4), 0.0, "{what}: read from beside");

    let kept = beside_the_buffers(&mut e, one, |e| block_with(e, G0 + 2, BUFFERS));
    assert!(kept, "{what}: written beside");
}

/// A module can write over the numbers of the buffers that a node reads and writes. With one that does not
/// exist, whatever the node does at that moment, it reads and writes nothing beside the buffers.
// TRLC-LINKS: REQ-FW-004, REQ-FW-008, REQ-FW-055
#[test]
fn a_node_with_wrong_buffers_stays_inside_them() {
    for flags in [0, NF_ADD] {
        stays_inside_the_buffers(flags, BYP_ACTIVE, 1);
        stays_inside_the_buffers(flags, BYP_TRAILS, 1); // it goes from one to the other
        stays_inside_the_buffers(flags, BYP_TRAILS, 1000); // it only rings on
        stays_inside_the_buffers(flags, BYP_BYPASS, 1000);
    }
}

/// A module can write over the numbers of meters and over the buffers they are for: a block ends in its time,
/// the reports hold no more than there can be, and nothing is read beside the buffers.
// TRLC-LINKS: REQ-FW-121, REQ-FW-212, REQ-FW-055
#[test]
fn damaged_meters_report_no_more_than_there_can_be() {
    let mut e = gain_in(0, BYP_ACTIVE, 1);
    e.take();
    let kept = beside_the_buffers(&mut e, 1.0f32.to_bits(), |e| {
        for _ in 0..80 {
            e.call("_shim_meters", &[0x7FFF_FFFF, BUFFERS]); // (a node reports once in some blocks)
            let cycles = e.call("_engine_block", &[]).1;
            assert!(cycles < 32_000, "{cycles} cycles");
        }
    });
    assert!(kept);
    let reports = e.take();
    let of = |kind| reports.iter().filter(move |m| m[0] == kind);
    let (levels, node) = (of(MSG_METERS).next(), of(MSG_NODE_METERS).next());
    assert_eq!(levels.map(|m| (m[2], m[4])), Some((24, 0)));
    assert_eq!(node.map(|m| (m[2], m[3])), Some((1, 4)));
}

/// fv-bounds: a host message longer than the engine's 512-word buffer arrives whole in the
/// link's inbound ring (messages span frames). ohl_recv copies only 512 words but reports the
/// whole length; link_recv must drop it (and count it) instead of handing proto_rx a length
/// past the buffer. The ECHO after it is still handled. Host build only (the receive path is
/// hw_main's on the target; link_check.sh runs the same case through the board simulator);
/// run with DSP_TESTS_SANITIZE=1 for ASan to check the reads.
// TRLC-LINKS: REQ-FW-010
#[test]
fn overlong_link_message_is_dropped() {
    let _h = Host::new(); // the host engine, freshly initialised, held for the test
    let len = 600u32;
    let mut ring = vec![(0x0100 << 16) | len, (OP_ECHO << 24) | (len - 2)];
    ring.extend(2..=len);
    let echo = [(OP_ECHO << 24) | 2, NONE, TAG_ACK | 7, 0xABCD];
    ring.push((0x0100 << 16) | echo.len() as u32);
    ring.extend(echo);
    let mut dropped = 0u32;
    let got = unsafe {
        dsp_tests::host::shim_link(
            ring.as_ptr(),
            ring.len() as u32,
            std::ptr::addr_of_mut!(dropped),
        )
    };
    assert_eq!((got, dropped), (1, 1));
    // the reports: only the short ECHO's reply (the long one never reached proto_rx)
    let mut out = [0u32; 256];
    let mut msgs = Vec::new();
    loop {
        let n = unsafe { dsp_tests::host::shim_take(out.as_mut_ptr(), 256) } as usize;
        if n == 0 {
            break;
        }
        msgs.push(out[..n].to_vec());
    }
    assert!(msgs.contains(&vec![OP_ECHO, 1, 0xABCD]), "{msgs:x?}");
    assert!(msgs.iter().all(|m| m.len() < 16), "{msgs:x?}");
}

const LOOP_IDS: [u32; 4] = [BUF_HW_IN, 0, BUF_HW_OUT, 0];

/// A sound that rings for ever, whatever it gets: a looper that plays the constant `level` on top
/// of its input.
fn ringing(e: &mut dyn Engine, level: f32) {
    e.send(&[
        graph_begin(),
        node([1, 8, 0, 0], &[BUF_HW_IN; 2], &[BUF_HW_OUT, G0]),
        graph_end(),
    ]);
    e.run(LOOP_IDS, &[0.0; BLOCK * 20], &[]);
    // a take, what follows it (it runs into the start of the loop), then the loop alone
    for (code, x) in [(1, level), (3, level), (3, 0.0)] {
        e.send(&[command(1, code, &[])]);
        e.run(LOOP_IDS, &[x; BLOCK * 8], &[]);
    }
    e.take();
}

/// Trails keep the output of a sound while its input fades. So a sound that rings and passes its
/// input on sounds the same all the time, whenever the trails begin and end.
// TRLC-LINKS: REQ-FW-008, REQ-FW-449
#[test]
fn trails_go_on_when_the_sound_comes_back() {
    let x = sig::sine(300.0, 0.3, BLOCK * 120);
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        ringing(e, 0.5);
        let modes = [2, 0, 2, 0, 2, 0, 0, 2, 2, 0];
        let blocks = [20, 20, 7, 3, 14, 1, 16, 4, 16, 19];
        let mut at = 0;
        for (mode, n) in modes.into_iter().zip(blocks) {
            e.send(&[bypass(1, mode)]);
            let x = &x[at..at + n * BLOCK];
            let (y, _) = e.run(LOOP_IDS, x, &[]);
            let worst = (0..x.len()).fold(0f32, |m, i| m.max((y[i] - x[i] - 0.5).abs()));
            assert!(worst < 1e-5, "mode {mode} for {n} blocks: {worst}");
            at += n * BLOCK;
        }
    }
}

/// Changes the mode of a sound that rings and plays `n` blocks: from sample to sample the output moves by little,
/// and after 10 ms it is where the mode wants it. `last` is its last sample before, then after.
// TRLC-LINKS: REQ-FW-008, REQ-FW-449
fn glides(e: &mut dyn Engine, [mode, n]: [u32; 2], last: &mut f32) {
    e.send(&[bypass(1, mode)]);
    let (y, _) = e.run(LOOP_IDS, &vec![0.0; n as usize * BLOCK], &[]);
    for v in &y {
        assert!((v - *last).abs() < 0.0011, "mode {mode}: {last} to {v}");
        *last = *v;
    }
    let goal = if mode == 1 { 0.0 } else { 0.5 };
    assert!(n < 15 || (*last - goal).abs() < 2e-3, "mode {mode}: {last}");
}

/// Any change of mode at any moment: the output goes to where the mode wants it, in 10 ms and
/// without a step.
// TRLC-LINKS: REQ-FW-008, REQ-FW-449
#[test]
fn a_change_of_bypass_makes_no_step() {
    let next = |s: &u32| Some(s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    let random = std::iter::successors(Some(1), next).skip(1).take(60);
    let changes: Vec<[u32; 2]> = random
        .map(|r| [r >> 30, 1 + (r >> 20) % 24])
        .filter(|[mode, _]| *mode < 3)
        .collect();
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        ringing(e, 0.5);
        let mut last = 0.5;
        for change in &changes {
            glides(e, *change, &mut last);
        }
    }
}

/// fv-bounds: a float from the host that is NaN or infinite. A parameter value is refused
/// (ST_BAD_ARG: a NaN would pass the clamp and some blocks turn parameters into table
/// indices); a NaN or infinite ramp time, transport tempo, swing or position, report period
/// or note velocity is read as 0 or capped. The engine keeps running with finite output.
// TRLC-LINKS: REQ-FW-010
#[test]
fn nonfinite_host_floats_are_refused_or_neutral() {
    let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30];
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        e.send(&[
            graph_begin(),
            // a mixer strip and a metronome
            node([1, 4, 0, 0], &[BUF_HW_IN, BUF_HW_IN], &[G0, G0 + 1]),
            node([2, 9, 0, 0], &[], &[G0 + 2, G0 + 3]),
            node([3, 1, 0, 0], &[G0], &[BUF_HW_OUT]),
            graph_end(),
        ]);
        e.take();
        let mut tag = 0x100;
        for v in bad {
            nonfinite_value(e, v, &mut tag);
        }
    }
}

/// One non-finite or huge value `v` in every host float (parameters acknowledged with tags
/// after `tag`).
fn nonfinite_value(e: &mut dyn Engine, v: f32, tag: &mut u32) {
    for (slot, idx) in [(1u32, 0u32), (1, 1), (2, 0), (3, 0)] {
        *tag += 1;
        e.send(&[msg_tag(
            [OP_PARAM_SET, slot, TAG_ACK | *tag],
            &[idx, v.to_bits(), 0],
        )]);
        let acks: Vec<_> = e.take().into_iter().filter(|m| m[0] == MSG_ACK).collect();
        let want = if v.is_finite() { 0 } else { ST_BAD_ARG };
        assert_eq!(
            acks.last().map(|m| m[4]),
            Some(want),
            "param {slot}.{idx} = {v}"
        );
    }
    // a ramp time is not refused: non-finite or huge is at once or capped
    e.send(&[msg(OP_PARAM_SET, 1, &[0, 3f32.to_bits(), v.to_bits()])]);
    e.send(&[msg(
        OP_TRANSPORT,
        NONE,
        &[1 | 2 | 4, v.to_bits(), v.to_bits(), v.to_bits()],
    )]);
    e.send(&[msg(OP_METER_SUB, NONE, &[v.to_bits(), 1, BUF_HW_OUT])]);
    e.send(&[msg(OP_LOAD_SUB, NONE, &[v.to_bits()])]);
    e.send(&[msg(OP_NOTE_ON, NONE, &[PART_SYNTH, 60, v.to_bits()])]);
    let x = sig::noise(0.3, BLOCK * 8, 3);
    // the mixer's way out, and the metronome, which nothing leads there
    for ids in [
        [BUF_HW_IN, 0, BUF_HW_OUT, G0 + 1],
        [BUF_HW_IN, 0, G0 + 2, G0 + 3],
    ] {
        let (l, r) = e.run(ids, &x, &[]);
        assert!(
            l.iter().chain(&r).all(|s| s.is_finite()),
            "{ids:?} not finite after {v}"
        );
    }
    e.take();
}

/// The resource store's two banks (docs/dsp-protocol.md): a host that alternates the banks
/// between presets, freeing a bank's ids before it refills it, never runs out (100 switches of
/// two 2048-tap IRs and a 4300-word model per preset); without the frees the bank fills up;
/// a freed bank takes a whole bank's words again; ids are 1 + slot + 32 x bank; RES_FREE of
/// none frees both banks.
// TRLC-LINKS: REQ-FW-010
#[test]
fn resource_banks_alternate_without_leak() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        res_banks_alternate(e);
        res_bank_refilled_runs_out(e);
        res_freed_bank_is_whole(e);
        res_ids(e);
        res_free_all(e);
    }
}

/// The status of a resource operation.
fn status(e: &mut dyn Engine, op: u32, a: &[u32]) -> u32 {
    e.ask([op, NONE], a)
}

/// A preset's resources in `bank`: (id, kind, words).
fn res_items(bank: u32) -> [(u32, u32, u32); 3] {
    [
        (1 + 32 * bank, 1u32, 2048u32),
        (2 + 32 * bank, 1, 2048),
        (13 + 32 * bank, 2, 4300),
    ]
}

/// 100 presets alternating the banks, each bank's ids freed before it is refilled.
fn res_banks_alternate(e: &mut dyn Engine) {
    for round in 0..100u32 {
        let bank = round & 1;
        if round >= 2 {
            res_free_bank(e, bank, round);
        }
        for (id, kind, words) in res_items(bank) {
            assert_eq!(
                status(e, OP_RES_BEGIN, &[id, kind, words]),
                ST_OK,
                "round {round}: begin {id}"
            );
        }
    }
}

fn res_free_bank(e: &mut dyn Engine, bank: u32, round: u32) {
    for (id, _, _) in res_items(bank) {
        assert_eq!(
            status(e, OP_RES_FREE, &[id]),
            ST_OK,
            "round {round}: free {id}"
        );
    }
}

/// The same bank refilled without freeing: its memory runs out (512 Ki words a bank).
fn res_bank_refilled_runs_out(e: &mut dyn Engine) {
    let begin = |e: &mut dyn Engine| status(e, OP_RES_BEGIN, &[1, 1, 0x20000]);
    let refused = (0..10).position(|_| begin(e) == ST_NO_MEMORY);
    assert_eq!(refused, Some(3), "bank 0 without frees");
}

/// Freeing every id of bank 0 gives the whole bank back; one word more does not fit. A
/// replaced id's words come back once its bank empties.
fn res_freed_bank_is_whole(e: &mut dyn Engine) {
    for (id, _, _) in res_items(0) {
        assert_eq!(status(e, OP_RES_FREE, &[id]), ST_OK);
    }
    assert_eq!(status(e, OP_RES_BEGIN, &[3, 1, 0x80001]), ST_NO_MEMORY);
    assert_eq!(status(e, OP_RES_BEGIN, &[3, 1, 0x80000]), ST_OK);
    assert_eq!(status(e, OP_RES_FREE, &[3]), ST_OK);
    for _ in 0..20 {
        assert_eq!(status(e, OP_RES_BEGIN, &[4, 1, 0x40000]), ST_OK);
    }
    assert_eq!(status(e, OP_RES_FREE, &[4]), ST_OK);
}

/// Every id from 1 to 64 holds a resource; no other does.
fn res_ids(e: &mut dyn Engine) {
    for id in 1..=64 {
        assert_eq!(status(e, OP_RES_BEGIN, &[id, 1, 16]), ST_OK, "id {id}");
    }
    for id in [0, 65, NONE] {
        assert_eq!(status(e, OP_RES_BEGIN, &[id, 1, 16]), ST_BAD_ARG, "id {id}");
    }
}

/// RES_FREE of none: both banks whole again.
fn res_free_all(e: &mut dyn Engine) {
    assert_eq!(status(e, OP_RES_FREE, &[NONE]), ST_OK);
    assert_eq!(status(e, OP_RES_BEGIN, &[1, 1, 0x80000]), ST_OK);
    assert_eq!(status(e, OP_RES_BEGIN, &[33, 1, 0x80000]), ST_OK);
    assert_eq!(status(e, OP_RES_FREE, &[NONE]), ST_OK);
}

/// The two-DSP path on every link channel (docs/dsp-engine.md: DSP 1 sends all LINK_CH
/// channels to DSP 2 each block): DSP 1 writes channel k at -k dB, DSP 2 reads each channel
/// into its own buffer at -k dB more. One engine at a time (each build's state is static), as
/// the factory patch check runs them; `run_v` carries LINK_CH channels a side.
fn link_every_channel(new: impl Fn() -> Box<dyn Engine>, x: &[f32]) -> Vec<Vec<f32>> {
    let nblk = x.len() / BLOCK;
    let (mut g1, mut g2) = (vec![graph_begin()], vec![graph_begin()]);
    for k in 0..LINK_CH {
        g1.push(node([k + 1, 1, 0, 0], &[BUF_HW_IN], &[BUF_LINK_OUT + k]));
        g1.push(param(k + 1, 0, -(k as f32)));
        g2.push(node([k + 1, 1, 0, 0], &[BUF_LINK_IN + k], &[G0 + k]));
        g2.push(param(k + 1, 0, -(k as f32)));
    }
    g1.push(graph_end());
    g2.push(graph_end());
    let link: Vec<u32> = (0..LINK_CH).map(|k| BUF_LINK_OUT + k).collect();
    let sent = {
        let mut e = new();
        e.send(&g1);
        e.run_v(nblk, &[(BUF_HW_IN, x)], &link)
    };
    let ins: Vec<(u32, &[f32])> = (BUF_LINK_IN..)
        .zip(sent.iter().map(Vec::as_slice))
        .collect();
    let outs: Vec<u32> = (0..LINK_CH).map(|k| G0 + k).collect();
    let mut e = new();
    e.send(&g2);
    e.run_v(nblk, &ins, &outs)
}

// TRLC-LINKS: REQ-FW-004
#[test]
fn link_carries_every_channel() {
    let x = sig::sine(1000.0, 0.5, BLOCK * 40);
    let s = link_every_channel(|| Box::new(Sim::new()), &x);
    let h = link_every_channel(|| Box::new(Host::new()), &x);
    assert_eq!(s.len(), LINK_CH as usize);
    for (k, (a, b)) in s.iter().zip(&h).enumerate() {
        assert_eq!(a.len(), x.len(), "channel {k}");
        let e = sig::rel_err(a, b);
        assert!(e < 1e-5, "channel {k}: sim vs host {e}");
        // after the fades in: 0.5 at -2k dB
        let want = 0.5 * 10f32.powf(-2.0 * k as f32 / 20.0);
        let got = sig::peak(&a[BLOCK * 20..]);
        assert!(
            (got - want).abs() < 4e-3 * want.max(0.1),
            "channel {k}: {got} vs {want}"
        );
    }
}

/// The link takes reports of at most 256 words; a longer one is refused and holds up none after it.
// TRLC-LINKS: REQ-FW-223
#[test]
fn a_report_the_link_cannot_take_is_refused() {
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for (n, want) in [(254, ST_OK), (255, ST_BAD_ARG), (500, ST_BAD_ARG)] {
            assert_eq!(status(e, OP_ECHO, &vec![7; n]), want, "{n} words");
            e.send(&[msg(OP_ECHO, NONE, &vec![7; n])]);
            let lengths: Vec<usize> = e.take().iter().map(Vec::len).collect();
            let longest = lengths.iter().max();
            assert!(longest.is_some_and(|l| *l <= 256), "{n} words: {lengths:?}");
        }
    }
}

/// The answers to a resource of eight words whose second piece is lost: the first piece, the one after
/// the lost one, the end, and a piece after that.
// TRLC-LINKS: REQ-FW-220
fn with_a_lost_piece(e: &mut dyn Engine, kind: u32) -> [u32; 5] {
    [
        status(e, OP_RES_BEGIN, &[1, kind, 8]),
        status(e, OP_RES_DATA, &[1, 0, 1, 2, 3, 4]),
        status(e, OP_RES_DATA, &[1, 6, 7, 8]),
        status(e, OP_RES_END, &[1]),
        status(e, OP_RES_DATA, &[1, 4, 5, 6]),
    ]
}

/// A resource of which a part is missing is refused at its end, and its id is free again.
// TRLC-LINKS: REQ-FW-220
#[test]
fn a_resource_with_a_missing_part_is_refused() {
    let want = [ST_OK, ST_OK, ST_BAD_ARG, ST_BAD_ARG, ST_BAD_ARG];
    for e in [&mut Sim::new() as &mut dyn Engine, &mut Host::new()] {
        for kind in [1, 2] {
            assert_eq!(with_a_lost_piece(e, kind), want, "kind {kind}");
        }
        e.send(&resource(1, 1, &[0; 8]));
        assert_eq!(status(e, OP_RES_END, &[1]), ST_BAD_ARG); // (it has ended)
    }
}

/// Every level of the mixer is there from the first sample of a new graph: nothing of a muted or soft part is heard
/// louder, not even for a block.
// TRLC-LINKS: REQ-FW-430
#[test]
fn a_new_graph_begins_at_its_levels() {
    const GAIN: u32 = 1;
    const GAIN2: u32 = 2;
    const PAN: u32 = 3;
    const STRIP: u32 = 4;
    let input = [0.5; BLOCK * 12];
    for (kind, mute, most) in [
        (GAIN, false, 0.0006),
        (GAIN2, false, 0.0006),
        (PAN, true, 0.0),
        (STRIP, true, 0.0),
    ] {
        let two_in = [BUF_HW_IN, BUF_HW_IN];
        let two_out = [BUF_HW_OUT, G0];
        let ins = if kind == GAIN || kind == PAN {
            &two_in[..1]
        } else {
            &two_in
        };
        let outs = if kind == GAIN {
            &two_out[..1]
        } else {
            &two_out
        };
        let level = if mute {
            param(3, 2, 1.0)
        } else {
            param(3, 0, -60.0)
        };
        let mut e = Sim::new();
        e.send(&[
            graph_begin(),
            node([3, kind, 0, 0], ins, outs),
            level,
            graph_end(),
        ]);
        let heard = sig::peak(&e.run([BUF_HW_IN, 0, BUF_HW_OUT, 0], &input, &[]).0);
        assert!(heard <= most, "type {kind}: {heard}");
    }
}

/// A report of a bypassed sound carries the tag of its graph, for its slot may belong to another sound by then.
// TRLC-LINKS: REQ-FW-431
#[test]
fn a_fault_names_its_graph() {
    let mut e = Sim::new();
    for tag in [0x0300, 0x0400] {
        e.send(&[
            msg_tag([OP_GRAPH_BEGIN, NONE, tag], &[]),
            node([7, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]),
        ]);
        e.take();
        e.call("_shim_give_up", &[1]);
        assert_eq!(e.take(), [[MSG_NODE_FAULT, 4, 7, FAULT_SET_UP, 0, tag]]);
    }
}

/// A GRAPH_END that is refused, for its length, changes nothing: the graph that was built stays silent and plays with
/// the next one that is taken.
// TRLC-LINKS: REQ-FW-053, REQ-FW-010
#[test]
fn a_refused_end_leaves_the_graph_to_the_next_one() {
    let mut e = Sim::new();
    let gain = node([1, 1, 0, 0], &[BUF_HW_IN], &[BUF_HW_OUT]);
    e.send(&[graph_begin(), gain]);
    e.take();
    let mut bad = graph_end();
    bad.push(0);
    e.msg(&bad);
    let refused = |m: &Vec<u32>| m[0] == MSG_ACK && m[3..] == [OP_GRAPH_END, ST_BAD_ARG];
    assert!(e.take().iter().any(refused));
    let plays = |e: &mut Sim| {
        let y = e.run_v(20, &[(BUF_HW_IN, &[0.25; 20 * BLOCK])], &[BUF_HW_OUT]);
        y[0].iter().any(|&y| y != 0.0)
    };
    assert!(!plays(&mut e));
    e.send(&[graph_end()]);
    assert!(plays(&mut e));
}
