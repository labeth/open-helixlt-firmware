// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Words of the host↔DSP protocol (`docs/dsp-protocol.md`, `dsp/include/proto.h`): message
//! ids, the messages themselves, and what a DSP's messages mean.
use alloc::vec::Vec;

pub const NONE: u32 = 0xFFFF_FFFF;

pub mod op {
    pub const HELLO: u8 = 0x01;
    pub const GRAPH_BEGIN: u8 = 0x02;
    pub const GRAPH_END: u8 = 0x03;
    pub const NODE_ADD: u8 = 0x04;
    pub const PARAM_SET: u8 = 0x06;
    pub const BYPASS: u8 = 0x08;
    pub const VOLUME: u8 = 0x0A;
    pub const NOTE_ON: u8 = 0x10;
    pub const NOTE_OFF: u8 = 0x11;
    pub const PITCHBEND: u8 = 0x12;
    pub const CONTROL: u8 = 0x13;
    pub const ALL_NOTES_OFF: u8 = 0x14;
    pub const MIDI_ROUTE: u8 = 0x15;
    pub const TRANSPORT: u8 = 0x18;
    pub const PATTERN_SET: u8 = 0x19;
    pub const CHAIN_SET: u8 = 0x1A;
    pub const COMMAND: u8 = 0x1B;
    pub const SEQ_NOTES: u8 = 0x1C;
    pub const RES_BEGIN: u8 = 0x20;
    pub const RES_DATA: u8 = 0x21;
    pub const RES_END: u8 = 0x22;
    pub const RES_FREE: u8 = 0x23;
    pub const METER_SUB: u8 = 0x28;
    pub const LOAD_SUB: u8 = 0x29;
    pub const LEVELS: u8 = 0x2A;
}

pub mod msg {
    pub const HELLO: u32 = 0x01;
    pub const ACK: u32 = 0x02;
    pub const METERS: u32 = 0x03;
    pub const LOAD: u32 = 0x04;
    pub const TUNER: u32 = 0x05;
    pub const STEP: u32 = 0x06;
    pub const LOOPER: u32 = 0x07;
    pub const GRAPH_LIVE: u32 = 0x09;
    pub const NODE_METERS: u32 = 0x0A;
    pub const NODE_EVENT: u32 = 0x0B;
    pub const NODE_FAULT: u32 = 0x0C;
    pub const GUARD: u32 = 0x0D;
    pub const NODE_LEVELS: u32 = 0x0E;
}

/// Why the engine bypassed a node, in a NODE_FAULT.
pub mod fault {
    pub const NO_NUMBER: u32 = 2;
    pub const LOUD: u32 = 3;
    /// Its set-up did not come to an end.
    pub const SET_UP: u32 = 4;
    /// Not a node: something wrote over the volume, and the outputs are silent.
    pub const VOLUME: u32 = 5;
    /// Not a node: the port to the converters lost its place; the value says how often before.
    pub const PORT: u32 = 6;
}

/// What a MIDI source plays, in a NODE_EVENT.
pub mod played {
    pub const NOTE_ON: u32 = 1;
    pub const NOTE_OFF: u32 = 2;
    pub const BEND: u32 = 3;
    pub const CONTROL: u32 = 4;
    /// Every note of the source ends.
    pub const ALL_OFF: u32 = 5;
}

/// Node types of the engine itself; a module node's type is [`ty::MODULE`] + resource id.
pub mod ty {
    pub const GAIN: u32 = 1;
    pub const GAIN2: u32 = 2;
    pub const STRIP: u32 = 4;
    pub const MONO: u32 = 5;
    pub const TUNER: u32 = 7;
    pub const LOOPER: u32 = 8;
    pub const METRONOME: u32 = 9;
    pub const GUARD: u32 = 10;
    pub const MODULE: u32 = 0x4000;
}

/// Resource kinds.
pub mod res {
    pub const IR: u32 = 1;
    pub const MODEL: u32 = 2;
    pub const MODULE: u32 = 4;
}

/// Audio buffer ids.
pub mod buf {
    const HW_IN: u32 = 2;
    const HW_OUT: u32 = 18;
    pub const LINK_IN: u32 = 50;
    pub const LINK_OUT: u32 = 66;
    pub const GENERAL: u32 = 82;
    /// Guitar input: converter input 7, guitar high gain.
    pub const GUITAR: u32 = HW_IN + 7;
    /// Output pairs fed from the main bus: 1/4" main, XLR, phones.
    pub const OUT_PAIRS: [u32; 3] = [HW_OUT + 6, HW_OUT + 4, HW_OUT + 8];
    /// USB audio playback and record channels.
    pub const USB_IN: u32 = 34;
    pub const USB_OUT: u32 = 42;
    /// The main bus on DSP 2.
    pub const BUS: [u32; 2] = [GENERAL + 100, GENERAL + 101];
}

/// NODE_ADD flag: add the node's outputs into its output buffers.
pub const ADD: u32 = 1;

/// One message; operand 0 is the tag word.
// ENGMODEL-LINKS: DO-FW-LINK-MESSAGE
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub op: u8,
    pub target: u32,
    pub operands: Vec<u32>,
}

impl Msg {
    /// A message to node `target`, or to the engine with [`NONE`].
    // TRLC-LINKS: REQ-FW-010
    pub fn to(op: u8, target: u32, operands: &[u32]) -> Msg {
        let mut o = Vec::with_capacity(operands.len() + 1);
        o.push(0);
        o.extend_from_slice(operands);
        Msg {
            op,
            target,
            operands: o,
        }
    }
    // TRLC-LINKS: REQ-FW-010
    pub fn new(op: u8, operands: &[u32]) -> Msg {
        Msg::to(op, NONE, operands)
    }
    /// Set parameter `index` of a node, reaching the value after `ms`.
    // TRLC-LINKS: REQ-FW-010
    pub fn param(slot: u32, (index, value): (u32, f32), ms: f32) -> Msg {
        Msg::to(op::PARAM_SET, slot, &[index, value.to_bits(), ms.to_bits()])
    }
    /// Whether every value in it that is a 32-bit float is a finite number.
    // TRLC-LINKS: REQ-FW-476
    pub fn is_finite(&self) -> bool {
        // (operand 0 is the tag)
        let floats = match self.op {
            op::PARAM_SET => 2..4,
            op::NOTE_ON | op::CONTROL => 3..4,
            op::PITCHBEND => 2..3,
            op::TRANSPORT => 2..5,
            op::METER_SUB | op::LOAD_SUB => 1..2,
            _ => return true,
        };
        let words = self.operands.get(floats).unwrap_or_default();
        words.iter().all(|w| f32::from_bits(*w).is_finite())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LooperState {
    #[default]
    Empty,
    Recording,
    Playing,
    Overdubbing,
    Stopped,
}

/// The guard of the outputs against sounds that become louder and louder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd)]
pub enum GuardState {
    #[default]
    Open,
    /// It holds the output down.
    Holds,
    /// It has faded out and stays silent until it is opened.
    Shut,
}

/// The mean squares of what a node puts out, 1 = full scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub slot: u32,
    pub now: f32,
    /// One to two seconds earlier; None when the node has not run so long.
    pub before: Option<f32>,
}

/// The node in which a DSP stopped, as it tells after its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoppedIn {
    pub slot: u32,
    /// The node was being set up.
    pub is_init: bool,
}

/// What a DSP reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The DSP runs our protocol; its self-test result (0: passed).
    Ready {
        selftest: u32,
        /// None when it is not known, as at power-on.
        stopped_in: Option<StoppedIn>,
        /// The DSP holds its outputs low.
        is_held_low: bool,
    },
    Tuner {
        hz: f32,
        cents: f32,
        confidence: f32,
    },
    Step {
        pattern: u8,
        step: u8,
    },
    Looper {
        state: LooperState,
        position: f32,
        length: f32,
        reverse: bool,
        half: bool,
    },
    Load {
        permille: u16,
        peak: u16,
        /// Blocks in which a graph, a message or the sound came too late (0 while real time
        /// holds).
        late: u32,
        /// Blocks since the start of the DSP.
        blocks: u32,
        /// Blocks of DSP 1 that DSP 2 has missed since its start.
        missed: u32,
    },
    GraphLive {
        late: u32,
        /// Blocks between the end of its set-up and its first one.
        spare: u32,
    },
    /// An operation was refused.
    Refused {
        tag: u32,
        op: u8,
        status: u32,
    },
    Accepted {
        tag: u32,
    },
    Meters {
        slot: u32,
        values: [f32; 4],
        n: u8,
    },
    /// A MIDI source played: one of [`played`].
    Midi {
        kind: u32,
        a: u32,
        value: f32,
    },
    /// The engine bypassed a node: one of [`fault`], or it took too long.
    Fault {
        slot: u32,
        reason: u32,
        /// The tag of its graph.
        graph: u32,
    },
    /// The port to the converters lost its place and was started anew, as `before` times before.
    Port {
        before: u32,
    },
    /// What the guard of the outputs does.
    Guard(GuardState),
    Log {
        id: u32,
        a: u32,
        b: u32,
    },
}

/// The payload words of a message; a missing word reads as 0.
#[derive(Clone, Copy)]
struct Words<'a>(&'a [u32]);

impl Words<'_> {
    // TRLC-LINKS: REQ-FW-010
    fn u(self, i: usize) -> u32 {
        self.0.get(i).copied().unwrap_or(0)
    }
    /// A finite number.
    // TRLC-LINKS: REQ-FW-010
    fn f(self, i: usize) -> f32 {
        let v = f32::from_bits(self.u(i));
        if v.is_finite() {
            v
        } else {
            0.0
        }
    }
}

// TRLC-LINKS: REQ-FW-074
// ENGMODEL-LINKS: STATE-LOOP-EMPTY, STATE-LOOP-RECORDING, STATE-LOOP-PLAYING, STATE-LOOP-OVERDUBBING, STATE-LOOP-STOPPED
fn looper_state(w: u32) -> LooperState {
    use LooperState::*;
    [Empty, Recording, Playing, Overdubbing, Stopped]
        .get(w as usize)
        .copied()
        .unwrap_or_default()
}

// TRLC-LINKS: REQ-FW-319
fn guard_state(w: u32) -> GuardState {
    match w {
        0 => GuardState::Open,
        1 => GuardState::Holds,
        _ => GuardState::Shut,
    }
}

/// The number and the payload of a message of `n` words in `buf`: number, length, payload. A
/// length beyond the words that came counts as those that came; of a message that was longer than
/// the buffer nothing is taken.
// TRLC-LINKS: REQ-FW-010
// ENGMODEL-LINKS: IF-FW-DSP-LINK
pub fn unframe(buf: &[u32], n: usize) -> Option<(u32, &[u32])> {
    let (head, payload) = buf.get(..n)?.split_at_checked(2)?;
    let n = payload.len().min(head[1] as usize);
    Some((head[0], &payload[..n]))
}

/// Word 7 of HELLO: the function of the node times 256, plus its slot.
// TRLC-LINKS: REQ-FW-311
fn stopped_in(w: u32) -> Option<StoppedIn> {
    const INIT: u32 = 1;
    let function = w >> 8;
    (function != 0).then_some(StoppedIn {
        slot: w & 0xFF,
        is_init: function == INIT,
    })
}

/// A level; a signal that is no number any more is as loud as can be.
// TRLC-LINKS: REQ-FW-319
fn level(w: u32) -> f32 {
    f32::from_bits(w).min(f32::MAX)
}

/// The levels in the payload of a NODE_LEVELS message: a count, then three words for each node.
// TRLC-LINKS: REQ-FW-319
pub fn levels(p: &[u32]) -> Vec<Levels> {
    let (n, words) = p.split_first().unwrap_or((&0, &[]));
    let node = |w: &[u32]| Levels {
        slot: w[0],
        now: level(w[1]),
        before: Some(level(w[2])).filter(|v| *v >= 0.0),
    };
    words.chunks_exact(3).take(*n as usize).map(node).collect()
}

/// The highest peak and the highest effective value in the payload of a METERS message, 1 = full scale: a
/// count, then the buffer and these two for each buffer.
// TRLC-LINKS: REQ-FW-335, REQ-FW-499
pub fn highest(p: &[u32]) -> [f32; 2] {
    let (n, words) = p.split_first().unwrap_or((&0, &[]));
    let all = words.chunks_exact(3).take(*n as usize);
    all.map(|w| [level(w[1]), level(w[2])])
        .fold([0.0; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])])
}

/// The meaning of message `id` with payload `p`.
// TRLC-LINKS: REQ-FW-010
pub fn decode(id: u32, p: &[u32]) -> Event {
    let w = Words(p);
    match id {
        msg::HELLO => Event::Ready {
            selftest: w.u(5),
            stopped_in: stopped_in(w.u(7)),
            is_held_low: w.u(8) == 1,
        },
        msg::TUNER => Event::Tuner {
            hz: w.f(0),
            cents: w.f(1),
            confidence: w.f(3),
        },
        msg::STEP => Event::Step {
            pattern: w.u(1) as u8,
            step: w.u(0) as u8,
        },
        msg::LOOPER => Event::Looper {
            state: looper_state(w.u(0)),
            position: w.f(1),
            length: w.f(2),
            reverse: w.u(4) & 1 != 0,
            half: w.u(4) & 2 != 0,
        },
        msg::NODE_METERS => Event::Meters {
            slot: w.u(0),
            n: w.u(1).min(4) as u8,
            values: core::array::from_fn(|i| w.f(2 + i)),
        },
        msg::NODE_EVENT => Event::Midi {
            kind: w.u(1),
            a: w.u(2),
            value: w.f(3),
        },
        id => decode_status(id, w),
    }
}

/// A report of trouble: with a sound, or with the port to the converters.
// TRLC-LINKS: REQ-FW-132, REQ-FW-498
fn fault_event(w: Words) -> Event {
    if w.u(1) == fault::PORT {
        return Event::Port { before: w.u(2) };
    }
    Event::Fault {
        slot: w.u(0),
        reason: w.u(1),
        graph: w.u(3),
    }
}

/// Load, graph, acknowledgement, fault and log messages.
// TRLC-LINKS: REQ-FW-010, REQ-FW-055
// ENGMODEL-LINKS: EVT-GRAPH-DUE
fn decode_status(id: u32, w: Words) -> Event {
    match id {
        msg::LOAD => Event::Load {
            permille: (w.f(0) * 10.0) as u16,
            peak: (w.f(1) * 10.0) as u16,
            late: [9, 11, 12].iter().fold(0, |n, i| n.saturating_add(w.u(*i))),
            blocks: w.u(3),
            missed: w.u(6),
        },
        msg::GRAPH_LIVE => Event::GraphLive {
            late: w.u(1),
            spare: w.u(2),
        },
        msg::ACK if w.u(2) == 0 => Event::Accepted { tag: w.u(0) },
        msg::ACK => Event::Refused {
            tag: w.u(0),
            op: w.u(1) as u8,
            status: w.u(2),
        },
        msg::NODE_FAULT => fault_event(w),
        msg::GUARD => Event::Guard(guard_state(w.u(0))),
        id => Event::Log {
            id,
            a: w.u(0),
            b: w.u(1),
        },
    }
}

/// Linear 0..1 level to dB (-60 dB floor) for gain parameters.
// TRLC-LINKS: REQ-FW-073
pub fn lin_db(x: f32) -> f32 {
    if x <= 0.001 {
        return -60.0;
    }
    (20.0 * ohfw_screen::ui::log2(x) / core::f32::consts::LOG2_10).max(-60.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-010
    fn a_message_has_no_more_words_than_came() {
        let taken = |words: &[u32]| unframe(words, words.len()).map(|(id, p)| (id, p.to_vec()));
        assert_eq!(taken(&[6, 2, 1, 2, 3]), Some((6, alloc::vec![1, 2])));
        assert_eq!(taken(&[6, u32::MAX, 1]), Some((6, alloc::vec![1])));
        assert_eq!(taken(&[6, 0]), Some((6, alloc::vec![])));
        assert_eq!((taken(&[6]), taken(&[])), (None, None));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-010
    fn a_message_longer_than_the_buffer_is_dropped() {
        let mut buf = [0; 256];
        (buf[0], buf[1]) = (4, 298);
        let len = |n| unframe(&buf, n).map(|(_, p)| p.len());
        assert_eq!(
            [255, 256, 257, 300, 1023].map(len),
            [Some(253), Some(254), None, None, None]
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-010
    fn reports_are_read() {
        let f = f32::to_bits;
        let e = decode(5, &[f(110.0), f(-3.0), 45, f(0.9)]);
        let tuner = Event::Tuner {
            hz: 110.0,
            cents: -3.0,
            confidence: 0.9,
        };
        assert_eq!(e, tuner);
        let refused = Event::Refused {
            tag: 7,
            op: 4,
            status: 4,
        };
        assert_eq!(decode(2, &[7, 4, 4]), refused);
        assert_eq!(decode(2, &[7, 4, 0]), Event::Accepted { tag: 7 });
        let fault = Event::Fault {
            slot: 12,
            reason: 1,
            graph: 0x300,
        };
        assert_eq!(decode(0x0C, &[12, 1, 9, 0x300]), fault);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-010, REQ-FW-012
    fn the_state_of_a_dsp_is_read() {
        let f = f32::to_bits;
        let load: Vec<u32> = [f(41.5), f(50.25)].into_iter().chain(2..13).collect();
        let want = Event::Load {
            permille: 415,
            peak: 502,
            late: 9 + 11 + 12,
            blocks: 3,
            missed: 6,
        };
        assert_eq!(decode(4, &load), want);
        let ready = Event::Ready {
            selftest: 6,
            stopped_in: None,
            is_held_low: false,
        };
        assert_eq!(decode(1, &[9, 9, 9, 9, 9, 6]), ready);
        let stopped_in = |w: u32| match decode(1, &[0, 0, 0, 0, 0, 0, 0, w]) {
            Event::Ready { stopped_in, .. } => stopped_in.map(|n| (n.slot, n.is_init)),
            _ => None,
        };
        let words = [0, 0x105, 0x33F];
        let nodes = [None, Some((5, true)), Some((63, false))];
        assert_eq!(words.map(stopped_in), nodes);
        assert_eq!(
            decode(9, &[5, 1, 2]),
            Event::GraphLive { late: 1, spare: 2 }
        );
        let (id, a, b) = (0x55, 8, 9);
        assert_eq!(decode(id, &[a, b]), Event::Log { id, a, b });
    }

    #[test]
    // TRLC-LINKS: REQ-FW-319
    fn the_levels_of_the_nodes_are_read() {
        let f = f32::to_bits;
        let words = [
            3,
            5,
            f(2.0),
            f(0.5),
            6,
            f(f32::INFINITY),
            f(-1.0),
            7,
            f(f32::NAN),
            f(0.0),
            8,
        ];
        let of = |slot, now, before| Levels { slot, now, before };
        let want = [
            of(5, 2.0, Some(0.5)),
            of(6, f32::MAX, None),
            of(7, f32::MAX, Some(0.0)),
        ];
        assert_eq!(levels(&words), want);
        assert_eq!(levels(&words[..6]), want[..1], "a part of a node is none");
        assert_eq!(levels(&[1, 5, f(2.0), f(0.5), 6, 0, 0]), want[..1]);
        assert_eq!(levels(&[]), []);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-335
    fn the_highest_peak_of_the_buffers_is_read() {
        let f = f32::to_bits;
        let words = [2, 9, f(3.0), f(9.0), 182, f(4.0), f(0.0), 183, f(5.0), 0];
        assert_eq!(highest(&words)[0], 4.0);
        assert_eq!(highest(&words[..5])[0], 3.0);
        assert_eq!(highest(&[1, 182, f(f32::NAN), 0]), [f32::MAX, 0.0]);
        assert_eq!(highest(&[]), [0.0; 2]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-319
    fn the_state_of_the_guard_is_read() {
        let states = [0, 1, 2].map(|s| decode(0x0D, &[s, 0]));
        let want = [GuardState::Open, GuardState::Holds, GuardState::Shut];
        assert_eq!(states, want.map(Event::Guard));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-010, REQ-FW-074, REQ-FW-268, REQ-FW-451
    fn what_a_dsp_plays_is_read() {
        let f = f32::to_bits;
        let (pattern, step) = (2, 7);
        assert_eq!(decode(6, &[7, 2]), Event::Step { pattern, step });
        let looper = |reverse, half| Event::Looper {
            state: LooperState::Overdubbing,
            position: 1.0,
            length: 4.0,
            reverse,
            half,
        };
        let switches = [(0, false, false), (1, true, false), (2, false, true)];
        for (word, reverse, half) in switches {
            let report = [3, f(1.0), f(4.0), f(64.2), word];
            assert_eq!(decode(7, &report), looper(reverse, half));
        }
        let bend = Event::Midi {
            kind: 3,
            a: 0,
            value: -1.5,
        };
        assert_eq!(decode(0x0B, &[4, 3, 0, f(-1.5)]), bend);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-010
    fn short_and_wild_reports_are_harmless() {
        let e = decode(0x0A, &[3, 900, f32::NAN.to_bits()]);
        let meters = Event::Meters {
            slot: 3,
            n: 4,
            values: [0.0; 4],
        };
        assert_eq!(e, meters);
        for id in 0..16 {
            decode(id, &[]);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-073
    fn levels_in_db() {
        assert!((lin_db(0.5) + 6.02).abs() < 0.1);
        assert_eq!((lin_db(1.0), lin_db(0.0)), (0.0, -60.0));
    }
}
