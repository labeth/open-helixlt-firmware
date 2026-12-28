//! The reports that the host subscribes to, word by word as docs/dsp-protocol.md lists them: levels and
//! load come once per period, tell of that period only, and count since the start what they say they do.
use dsp_tests::eng::{Engine, Sim, BLOCK};
use dsp_tests::proto::*;
use soundpack::limits;

/// A report period, as the host sends it and in blocks.
const TWO_MS: u32 = 2f32.to_bits();
const PERIOD: usize = 3;

/// Asks for reports every `args[0]` milliseconds, a number as its bits.
fn subscribe(e: &mut Sim, op: u32, args: &[u32]) {
    e.send(&[msg(op, NONE, args)]);
    e.take();
}

/// The LOAD reports, without their two leading words, while blocks take these percentages of their time.
fn loads(e: &mut Sim, percent: &[u32]) -> Vec<Vec<u32>> {
    let block = limits::BLOCK;
    for p in percent {
        e.call("_engine_load", &[block / 100 * p, block]);
    }
    let reports = e.take().into_iter().filter(|m| m[0] == MSG_LOAD);
    reports.map(|m| m[2..].to_vec()).collect()
}

fn percentages(report: &[u32]) -> [f32; 2] {
    [0, 1].map(|i| f32::from_bits(report[i]))
}

/// Average and peak are those of the blocks of one period; there is no report before its end and none
/// without a subscription.
// TRLC-LINKS: REQ-FW-121
#[test]
fn a_load_report_comes_once_per_period() {
    let mut e = Sim::new();
    assert!(loads(&mut e, &[50; 2 * PERIOD]).is_empty());
    subscribe(&mut e, OP_LOAD_SUB, &[TWO_MS]);
    assert!(loads(&mut e, &[20, 90]).is_empty());
    let got = loads(&mut e, &[40, 30, 10, 20, 60]);
    let got: Vec<_> = got.iter().map(|m| percentages(m)).collect();
    assert_eq!(got, [[50.0, 90.0], [20.0, 30.0]]);
    assert!(loads(&mut e, &[90]).is_empty());
    subscribe(&mut e, OP_LOAD_SUB, &[TWO_MS]); // in the middle of a period: a new one begins
    let got = loads(&mut e, &[10; PERIOD]);
    assert_eq!(percentages(&got[0]), [10.0, 10.0]);
    subscribe(&mut e, OP_LOAD_SUB, &[0]);
    assert!(loads(&mut e, &[50; 2 * PERIOD]).is_empty());
}

/// Every word stands at its place. A longest time is that of its period and starts anew after the report;
/// a count goes on since the start.
// TRLC-LINKS: REQ-FW-121
#[test]
fn a_load_report_has_every_word_in_its_place() {
    let mut e = Sim::new();
    subscribe(&mut e, OP_LOAD_SUB, &[TWO_MS]);
    loads(&mut e, &[10; PERIOD]); // the first report
    e.call("_shim_load_words", &[100]);
    let got = loads(&mut e, &[10, 101, 10, 10, 10, 10]);
    let first: Vec<u32> = (102..119).collect(); // overruns, blocks, ... as the protocol lists them
    assert_eq!(got[0][2..], [&[103], &first[1..]].concat());
    let since_start = [&[103, 103, 0], &first[3..12], &[0; 4], &first[16..]].concat();
    assert_eq!(got[1][2..], since_start);
    e.call("_shim_load_words", &[100]);
    subscribe(&mut e, OP_LOAD_SUB, &[TWO_MS]); // the longest times before it are not of this period
    let got = loads(&mut e, &[10; PERIOD]);
    assert_eq!(
        got[0][2..],
        [&[102, 103, 0], &first[3..12], &[0; 4], &first[16..]].concat()
    );
}

/// A report that finds no room, an answer among them, is counted, and the count is told when there is room again.
// TRLC-LINKS: REQ-FW-424
#[test]
fn lost_reports_are_counted() {
    let mut e = Sim::new();
    subscribe(&mut e, OP_LOAD_SUB, &[TWO_MS]);
    e.take();
    // a report of 256 words each time: seven fit into the ring of 2048, with an answer of 5 words to each
    let long = msg_tag([OP_ECHO, NONE, TAG_ACK | 1], &[0; 254]);
    e.send(&vec![long; 10]);
    assert_eq!(e.take().len(), 7 + 10, "seven, and the answers to all");
    let got = loads(&mut e, &[10; PERIOD]);
    assert_eq!(got[0][18], 3);
}

/// Peak and level of each buffer, once per period and of that period only.
// TRLC-LINKS: REQ-FW-121
#[test]
fn a_meter_report_tells_of_its_own_period() {
    let mut e = Sim::new();
    let other = BUF_HW_IN + 1;
    subscribe(&mut e, OP_METER_SUB, &[TWO_MS, 2, BUF_HW_IN, other]);
    let level = |of: [f32; 2]| of.map(|v| vec![v; PERIOD * BLOCK]).concat();
    let (a, b) = (level([0.5, 0.25]), level([0.125, 0.75]));
    e.run([BUF_HW_IN, other, 0, 0], &a, &b);
    let reports = e.take().into_iter().filter(|m| m[0] == MSG_METERS);
    let got: Vec<_> = reports.map(|m| m[2..].to_vec()).collect();
    assert_eq!(got.len(), 2);
    for (m, [x, y]) in got.iter().zip([[0.5, 0.125], [0.25, 0.75f32]]) {
        assert_eq!([m[0], m[1], m[4]], [2, BUF_HW_IN, other]);
        assert_eq!([m[2], m[5]], [x, y].map(f32::to_bits));
        for (level, want) in [(m[3], x), (m[6], y)] {
            assert!((f32::from_bits(level) - want).abs() < 1e-4, "{level:x}");
        }
    }
}
