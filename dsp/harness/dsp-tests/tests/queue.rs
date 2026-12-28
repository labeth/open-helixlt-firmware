// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The queue of host messages (engine/msgq.c), in the build for this computer: what may pass a
//! module that arrives, and what waits for it.
use dsp_tests::eng::Host;
use dsp_tests::host::{
    engine_report, proto_take, shim_dropped, shim_queue_init, shim_queue_next, shim_queue_poke,
    shim_queue_put, shim_report_count, shim_report_length,
};
use dsp_tests::proto::*;

/// Words of a lane in the shim, and of a message's head.
const LANE: u32 = 2048;
const HEAD: u32 = 5;
const LONGEST: u32 = 512;
/// The longest report with its head.
const REPORT_WORDS: u32 = 256;
/// The lanes.
const SOUNDS: u32 = 0;
const RESOURCES: u32 = 1;

/// The queue, held for one test. A message is known by its mark, from 2 on.
struct Queue {
    _engine: Host,
}

impl Queue {
    // TRLC-LINKS: REQ-FW-055
    fn new() -> Queue {
        let q = Queue {
            _engine: Host::new(),
        };
        unsafe { shim_queue_init() };
        q
    }

    // TRLC-LINKS: REQ-FW-055
    fn put(&mut self, op: u32, words: u32, mark: u32) -> bool {
        unsafe { shim_queue_put(op, words, mark) != 0 }
    }

    /// The marks in the order in which the messages may go, until none may; those for the sounds are asked
    /// first, as the engine does.
    // TRLC-LINKS: REQ-FW-055
    fn order(&mut self) -> Vec<u32> {
        self.order_from(SOUNDS)
    }

    // TRLC-LINKS: REQ-FW-055
    fn order_from(&mut self, lane: u32) -> Vec<u32> {
        let next = || Some(unsafe { shim_queue_next(lane) }).filter(|m| *m != 0);
        std::iter::from_fn(next).collect()
    }

    /// The positions of the operations of a new queue in the order in which they may go.
    // TRLC-LINKS: REQ-FW-219
    fn order_of(ops: &[u32]) -> Vec<usize> {
        Queue::order_of_from(SOUNDS, ops)
    }

    // TRLC-LINKS: REQ-FW-219
    fn order_of_from(lane: u32, ops: &[u32]) -> Vec<usize> {
        let mut q = Queue::new();
        for (k, op) in ops.iter().enumerate() {
            assert!(q.put(*op, 8, k as u32 + 2));
        }
        let order = q.order_from(lane);
        order.iter().map(|m| *m as usize - 2).collect()
    }
}

// TRLC-LINKS: REQ-FW-219
#[test]
fn what_plays_passes_a_module_that_arrives() {
    for op in [
        OP_NOTE_ON,
        OP_NOTE_OFF,
        OP_CONTROL,
        OP_PARAM_SET,
        OP_BYPASS,
        OP_TRANSPORT,
    ] {
        let ops = [OP_RES_BEGIN, OP_RES_DATA, op, OP_RES_DATA, OP_RES_END, op];
        assert_eq!(Queue::order_of(&ops), [2, 5, 0, 1, 3, 4], "{op:#x}");
    }
}

// TRLC-LINKS: REQ-FW-219
#[test]
fn a_graph_waits_for_the_modules_before_it() {
    for op in [OP_GRAPH_BEGIN, OP_NODE_ADD] {
        // what follows the graph is for the graph: it waits too
        let ops = [OP_RES_BEGIN, OP_RES_END, op, OP_NOTE_ON, OP_RES_BEGIN];
        assert_eq!(Queue::order_of(&ops), [0, 1, 2, 3, 4], "{op:#x}");
    }
}

// TRLC-LINKS: REQ-FW-055, REQ-FW-209
#[test]
fn a_resource_waits_for_what_came_before_it() {
    // a freed bank may still sound until the graph before it is live
    let ops = [OP_GRAPH_BEGIN, OP_GRAPH_END, OP_RES_FREE, OP_RES_BEGIN];
    assert_eq!(Queue::order_of(&ops), [0, 1, 2, 3]);
    // also behind messages that are not due yet, so that the engine asks for the resource
    let ops = [OP_NOTE_ON, OP_RES_FREE, OP_PARAM_SET, OP_RES_BEGIN];
    assert_eq!(Queue::order_of_from(RESOURCES, &ops), [0, 1, 2, 3]);
}

/// Messages of every length cross the end of the ring whole, and the order holds.
// TRLC-LINKS: REQ-FW-055
#[test]
fn messages_come_out_as_they_went_in() {
    let mut q = Queue::new();
    let mut mark = 2;
    for words in 1..=LONGEST {
        let op = [OP_NOTE_ON, OP_RES_DATA][words as usize % 2];
        assert!(q.put(op, words, mark) && q.put(op, 3, mark + 1));
        assert_eq!(q.order(), [mark, mark + 1], "{words} words");
        mark += 2;
    }
}

/// There is room as long as the longest message fits in either lane, and none is written over.
// TRLC-LINKS: REQ-FW-055
#[test]
fn a_full_queue_takes_no_more() {
    for op in [OP_NOTE_ON, OP_RES_DATA] {
        let mut q = Queue::new();
        let taken: Vec<u32> = (2..).take_while(|mark| q.put(op, 60, *mark)).collect();
        assert_eq!(
            taken.len() as u32,
            (LANE - HEAD - LONGEST) / (60 + HEAD) + 1
        );
        assert!(!q.put(OP_NOTE_ON, 3, 1) && !q.put(OP_RES_DATA, 3, 1));
        assert_eq!(q.order(), taken);
        assert!(q.put(op, 60, 2));
    }
}

/// A piece of a sound stays in the slow memory while a change of a parameter behind it goes: to fetch it takes
/// thousands of cycles, and the block that takes the change in would have to wait. A spoilt one shows whether it was read.
// TRLC-LINKS: REQ-FW-219
#[test]
fn a_change_of_a_parameter_leaves_the_pieces_of_a_sound_alone() {
    let mut q = Queue::new();
    let before = unsafe { shim_dropped() };
    q.put(OP_RES_DATA, 240, 2);
    q.put(OP_PARAM_SET, 6, 3);
    let spoilt = unsafe { shim_queue_poke(LANE, 1) } != 0;
    let first = unsafe { shim_queue_next(SOUNDS) };
    let read = unsafe { shim_dropped() } - before;
    assert_eq!((spoilt, first, read), (true, 3, 0));
    let rest = q.order().len() as u32;
    let read = unsafe { shim_dropped() } - before;
    assert_eq!((rest, read), (0, 1), "it was not spoilt");
}

/// Writes `value` over word `at` of the head of a message that waits between others, and checks that its lane is
/// emptied and counted, that the other lane keeps its message, and that both go on taking new ones.
// TRLC-LINKS: REQ-FW-055
fn check_damaged_head(at: u32, value: u32) {
    const WORDS: u32 = 8;
    let mut q = Queue::new();
    let before = unsafe { shim_dropped() };
    for mark in 2..5 {
        assert!(q.put(OP_NOTE_ON, WORDS, mark));
    }
    assert!(q.put(OP_RES_DATA, WORDS, 5));
    // the second message of the sounds
    if unsafe { shim_queue_poke(HEAD + WORDS + at, value) } == 0 {
        return; // it was there already
    }
    assert_eq!(q.order(), [2, 5], "word {at} = {value:#x}");
    assert_eq!(unsafe { shim_dropped() }, before + 1);
    for round in 0..LANE / WORDS {
        assert!(q.put(OP_NOTE_ON, WORDS, 6 + round), "round {round}");
        assert_eq!(q.order(), [6 + round]);
    }
}

/// The ring lies behind the memory of sounds: one of them may have written over the head of a message.
// TRLC-LINKS: REQ-FW-055
#[test]
fn a_damaged_head_empties_its_lane_only() {
    for at in 0..HEAD {
        for value in [0, 1, 7, 9, 100, 600, 0x3F80_0000, u32::MAX] {
            check_damaged_head(at, value);
        }
    }
}

/// A report of one word, `mark`; whether there was room.
// TRLC-LINKS: REQ-FW-010
fn report(mark: u32) -> bool {
    unsafe { engine_report(MSG_STEP, &raw const mark, 1) != 0 }
}

/// The reports that go out; not for ever, whatever the ring says.
// TRLC-LINKS: REQ-FW-010
fn reported() -> Vec<Vec<u32>> {
    let next = || {
        let mut m = [0u32; REPORT_WORDS as usize];
        let n = unsafe { proto_take(m.as_mut_ptr(), REPORT_WORDS) } as usize;
        (n > 0).then(|| m[..n].to_vec())
    };
    std::iter::from_fn(next).take(1024).collect()
}

/// After a sound has written over the ring of reports, what is reported next arrives. A length that no report
/// has, or a count larger than the ring, empties it, which is counted.
// TRLC-LINKS: REQ-FW-010, REQ-FW-055
#[test]
fn a_damaged_ring_of_reports_does_not_silence_the_dsp() {
    let check = |spoil: &dyn Fn() -> u32, empties: bool| {
        let _engine = Host::new();
        let before = unsafe { shim_dropped() };
        assert!((1..4).all(report));
        let wrote = spoil();
        let emptied = reported().is_empty() && unsafe { shim_dropped() } == before + 1;
        assert!(emptied || !empties, "{wrote:#x}");
        assert!(report(7), "{wrote:#x}");
        assert_eq!(reported(), [[MSG_STEP, 1, 7]], "{wrote:#x}");
    };
    for length in [0, 2, 254, 255, 4000, u32::MAX - 2, u32::MAX - 1, u32::MAX] {
        check(&|| unsafe { shim_report_length(length) }, length > 7);
    }
    for count in [2049, 4000, u32::MAX - 8, u32::MAX] {
        check(&|| unsafe { shim_report_count(count) }, true);
    }
}

/// A length that the longest report has is one, also if a sound wrote it; a word more is none.
// TRLC-LINKS: REQ-FW-010, REQ-FW-055
#[test]
fn a_report_has_256_words_at_most() {
    for (length, first) in [(254, Some(256)), (255, None), (257, None)] {
        let _engine = Host::new();
        assert!((0..100).all(report));
        let before = unsafe { shim_dropped() };
        unsafe { shim_report_length(length) };
        assert_eq!(reported().first().map(Vec::len), first, "length {length}");
        let emptied = unsafe { shim_dropped() } != before;
        assert!(
            emptied || first.is_some(),
            "length {length}: waits for ever"
        );
    }
}
