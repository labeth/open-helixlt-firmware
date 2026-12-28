// ENGMODEL-OWNER-UNIT: FU-FW-PROTOCOLS
//! Message builders and constants of our host <-> DSP protocol (docs/dsp-protocol.md,
//! dsp/include/proto.h), shared by the simulator tests and the render tool.

pub const NONE: u32 = 0xFFFF_FFFF;
pub const TAG_ACK: u32 = 0x1_0000;

pub const OP_HELLO: u32 = 0x01;
pub const OP_GRAPH_BEGIN: u32 = 0x02;
pub const OP_GRAPH_END: u32 = 0x03;
pub const OP_NODE_ADD: u32 = 0x04;
pub const OP_PARAM_SET: u32 = 0x06;
pub const OP_PARAM_SET_MANY: u32 = 0x07;
pub const OP_BYPASS: u32 = 0x08;
pub const OP_NODE_RESET: u32 = 0x09;
pub const OP_VOLUME: u32 = 0x0A;
pub const OP_NOTE_ON: u32 = 0x10;
pub const OP_NOTE_OFF: u32 = 0x11;
pub const OP_PITCHBEND: u32 = 0x12;
pub const OP_CONTROL: u32 = 0x13;
pub const OP_ALL_NOTES_OFF: u32 = 0x14;
pub const OP_MIDI_ROUTE: u32 = 0x15;
pub const OP_TRANSPORT: u32 = 0x18;
pub const OP_PATTERN_SET: u32 = 0x19;
pub const OP_CHAIN_SET: u32 = 0x1A;
pub const OP_COMMAND: u32 = 0x1B;
pub const OP_SEQ_NOTES: u32 = 0x1C;
pub const OP_RES_BEGIN: u32 = 0x20;
pub const OP_RES_DATA: u32 = 0x21;
pub const OP_RES_END: u32 = 0x22;
pub const OP_RES_FREE: u32 = 0x23;
pub const OP_METER_SUB: u32 = 0x28;
pub const OP_LOAD_SUB: u32 = 0x29;
pub const OP_LEVELS: u32 = 0x2A;
pub const OP_ECHO: u32 = 0x7E;

pub const MSG_HELLO: u32 = 0x01;
pub const MSG_ACK: u32 = 0x02;
/// Status codes of an acknowledgement (include/proto.h ST_*).
pub const ST_OK: u32 = 0;
pub const ST_BAD_SLOT: u32 = 2;
pub const ST_BAD_TYPE: u32 = 3;
pub const ST_NO_MEMORY: u32 = 4;
pub const ST_BAD_ARG: u32 = 5;
pub const ST_BAD_PARAM: u32 = 6;
pub const ST_BAD_MODULE: u32 = 7;
pub const ST_PLAYING: u32 = 8;
pub const ST_LIVE: u32 = 9;
pub const MSG_METERS: u32 = 0x03;
pub const MSG_LOAD: u32 = 0x04;
pub const MSG_TUNER: u32 = 0x05;
pub const MSG_STEP: u32 = 0x06;
pub const MSG_LOOPER: u32 = 0x07;
/// Graph live: {block, late} (include/proto.h MSG_GRAPH_LIVE).
pub const MSG_GRAPH_LIVE: u32 = 0x09;
/// A node's meters {slot, n, n x f32}, an event it sent {slot, kind, number, value f32}, and its
/// bypass by the engine {slot, reason, value}.
pub const MSG_NODE_METERS: u32 = 0x0A;
pub const MSG_NODE_EVENT: u32 = 0x0B;
pub const MSG_NODE_FAULT: u32 = 0x0C;
/// Reasons of a node fault.
pub const FAULT_OVERRUN: u32 = 1;
pub const FAULT_NOT_FINITE: u32 = 2;
pub const FAULT_LOUD: u32 = 3;
pub const FAULT_SET_UP: u32 = 4;
pub const FAULT_VOLUME: u32 = 5;
pub const FAULT_PORT: u32 = 6;
/// The guard of the outputs {state, mean square}, and the sounds' levels {n, n x {slot, mean square now,
/// 1 to 2 s ago}}.
pub const MSG_GUARD: u32 = 0x0D;
pub const MSG_NODE_LEVELS: u32 = 0x0E;
pub const GUARD_QUIET: u32 = 0;
pub const GUARD_HOLDS: u32 = 1;
pub const GUARD_SHUT: u32 = 2;

/// Resource kinds.
pub const RES_IR: u32 = 1;
pub const RES_MODEL: u32 = 2;
pub const RES_MODULE: u32 = 4;
/// Node type of a module: this plus its resource id.
pub const T_MODULE: u32 = 0x4000;

pub const NF_ADD: u32 = 1;
pub const BYP_ACTIVE: u32 = 0;
pub const BYP_BYPASS: u32 = 1;
pub const BYP_TRAILS: u32 = 2;

pub const BUF_ZERO: u32 = 0;
pub const BUF_NULL: u32 = 1;
pub const BUF_HW_IN: u32 = 2;
pub const BUF_HW_OUT: u32 = 18;
pub const BUF_USB_IN: u32 = 34;
pub const BUF_USB_OUT: u32 = 42;
pub const BUF_LINK_IN: u32 = 50;
pub const BUF_LINK_OUT: u32 = 66;
pub const BUF_GENERAL: u32 = 82;
/// Channels of the DSP 1 -> DSP 2 link (dsp/include/dsp.h LINK_CH, docs/dsp-engine.md): link
/// port 1 to link port 0 carries all of them every block.
pub const LINK_CH: u32 = 16;

pub const PART_GUITAR: u32 = 0;
pub const PART_SYNTH: u32 = 1;
pub const PART_DRUMS: u32 = 2;

// TRLC-LINKS: REQ-FW-010
pub fn f(x: f32) -> u32 {
    x.to_bits()
}

/// A message `[op, target, tag]` with tag word `tag` (0 = no acknowledgement unless it fails).
// TRLC-LINKS: REQ-FW-010
// ENGMODEL-LINKS: IF-FW-DSP-LINK, DO-FW-LINK-MESSAGE
pub fn msg_tag([op, target, tag]: [u32; 3], operands: &[u32]) -> Vec<u32> {
    let mut v = vec![op << 24 | (operands.len() as u32 + 1), target, tag];
    v.extend_from_slice(operands);
    v
}

// TRLC-LINKS: REQ-FW-010
pub fn msg(op: u32, target: u32, operands: &[u32]) -> Vec<u32> {
    msg_tag([op, target, 0], operands)
}

/// `pins`: the pins of unknown use that the DSP may drive (engine.h `PINS_*`); without the word
/// it drives none of them.
// TRLC-LINKS: REQ-FW-051, REQ-FW-010, REQ-FW-343
// ENGMODEL-LINKS: EVT-DSP-HELLO
pub fn hello(dsp: u32, pins: Option<u32>) -> Vec<u32> {
    let operands: Vec<u32> = [dsp].into_iter().chain(pins).collect();
    msg(OP_HELLO, NONE, &operands)
}
pub const OUTPUT_FULL: u32 = 0x4655_4C4C;
/// HELLO for a unit whose converters are known: the full level at the outputs.
// TRLC-LINKS: REQ-FW-428
pub fn hello_full(dsp: u32, pins: u32) -> Vec<u32> {
    msg(OP_HELLO, NONE, &[dsp, pins, OUTPUT_FULL])
}
// TRLC-LINKS: REQ-FW-010
// ENGMODEL-LINKS: EVT-GRAPH-BEGIN
pub fn graph_begin() -> Vec<u32> {
    msg(OP_GRAPH_BEGIN, NONE, &[])
}
// TRLC-LINKS: REQ-FW-010
// ENGMODEL-LINKS: EVT-GRAPH-END
pub fn graph_end() -> Vec<u32> {
    msg(OP_GRAPH_END, NONE, &[])
}
/// Adds node `[slot, type, part, flags]` reading buffers `ins` and writing `outs`.
// TRLC-LINKS: REQ-FW-010
// ENGMODEL-LINKS: EVT-NODE-ADD
pub fn node([slot, ty, part, flags]: [u32; 4], ins: &[u32], outs: &[u32]) -> Vec<u32> {
    let mut o = vec![ty, part, flags, ins.len() as u32, outs.len() as u32];
    o.extend_from_slice(ins);
    o.extend_from_slice(outs);
    msg(OP_NODE_ADD, slot, &o)
}
// TRLC-LINKS: REQ-FW-010
pub fn param(slot: u32, idx: u32, v: f32) -> Vec<u32> {
    msg(OP_PARAM_SET, slot, &[idx, f(v), f(0.0)])
}
/// Sets parameter `idx` of `slot` to `v`, ramped over `ms` milliseconds (`[v, ms]`).
// TRLC-LINKS: REQ-FW-010
/// The volume of the converter outputs: a factor from 0 to 1, reached in `ms`.
// TRLC-LINKS: REQ-FW-432
pub fn volume(factor: f32, ms: f32) -> Vec<u32> {
    msg(OP_VOLUME, NONE, &[factor.to_bits(), ms.to_bits()])
}
// TRLC-LINKS: REQ-FW-010
pub fn param_ramp(slot: u32, idx: u32, [v, ms]: [f32; 2]) -> Vec<u32> {
    msg(OP_PARAM_SET, slot, &[idx, f(v), f(ms)])
}
// TRLC-LINKS: REQ-FW-010
pub fn bypass(slot: u32, mode: u32) -> Vec<u32> {
    msg(OP_BYPASS, slot, &[mode])
}
// TRLC-LINKS: REQ-FW-002, REQ-FW-010
pub fn note_on(part: u32, note: u32, vel: f32) -> Vec<u32> {
    msg(OP_NOTE_ON, NONE, &[part, note, f(vel)])
}
// TRLC-LINKS: REQ-FW-002, REQ-FW-010
pub fn note_off(part: u32, note: u32) -> Vec<u32> {
    msg(OP_NOTE_OFF, NONE, &[part, note])
}
// TRLC-LINKS: REQ-FW-002, REQ-FW-010
pub fn bend(part: u32, semis: f32) -> Vec<u32> {
    msg(OP_PITCHBEND, NONE, &[part, f(semis)])
}
// TRLC-LINKS: REQ-FW-010
pub fn control(part: u32, id: u32, v: f32) -> Vec<u32> {
    msg(OP_CONTROL, NONE, &[part, id, f(v)])
}
/// Transport: play or stop at `[bpm, swing]`, optionally from beat position `pos`.
// TRLC-LINKS: REQ-FW-003, REQ-FW-010
pub fn transport(play: bool, [bpm, swing]: [f32; 2], pos: Option<f32>) -> Vec<u32> {
    let fl = play as u32 | if pos.is_some() { 2 } else { 0 };
    msg(
        OP_TRANSPORT,
        NONE,
        &[fl, f(bpm), f(swing), f(pos.unwrap_or(0.0))],
    )
}
/// Pattern of the step sequencer: `vel[step][lane]` 0..127.
// TRLC-LINKS: REQ-FW-003, REQ-FW-010
pub fn pattern(id: u32, vel: &[Vec<u8>]) -> Vec<u32> {
    let steps = vel.len() as u32;
    let lanes = vel.first().map_or(0, |v| v.len()) as u32;
    let mut o = vec![id, steps, lanes];
    let flat: Vec<u8> = vel.iter().flat_map(|s| s.iter().copied()).collect();
    for c in flat.chunks(4) {
        let mut w = 0u32;
        for (i, b) in c.iter().enumerate() {
            w |= (*b as u32) << (8 * i);
        }
        o.push(w);
    }
    msg(OP_PATTERN_SET, NONE, &o)
}
// TRLC-LINKS: REQ-FW-010
pub fn chain(ids: &[u32]) -> Vec<u32> {
    let mut o = vec![ids.len() as u32];
    o.extend_from_slice(ids);
    msg(OP_CHAIN_SET, NONE, &o)
}
// TRLC-LINKS: REQ-FW-010
pub fn command(slot: u32, cmd: u32, args: &[u32]) -> Vec<u32> {
    let mut o = vec![cmd];
    o.extend_from_slice(args);
    msg(OP_COMMAND, slot, &o)
}
// TRLC-LINKS: REQ-FW-010
pub fn meter_sub(period_ms: f32, ids: &[u32]) -> Vec<u32> {
    let mut o = vec![f(period_ms), ids.len() as u32];
    o.extend_from_slice(ids);
    msg(OP_METER_SUB, NONE, &o)
}
/// A resource as BEGIN, DATA chunks of at most 240 words, END.
// TRLC-LINKS: REQ-FW-010
pub fn resource(id: u32, kind: u32, data: &[u32]) -> Vec<Vec<u32>> {
    let mut v = vec![msg(OP_RES_BEGIN, NONE, &[id, kind, data.len() as u32])];
    for (k, c) in data.chunks(240).enumerate() {
        let mut o = vec![id, (k * 240) as u32];
        o.extend_from_slice(c);
        v.push(msg(OP_RES_DATA, NONE, &o));
    }
    v.push(msg(OP_RES_END, NONE, &[id]));
    v
}

/// The engine's own node types by name (proto/blocks.toml).
pub const TYPES: &[(&str, u32)] = &[
    ("gain", 1),
    ("gain2", 2),
    ("pan", 3),
    ("strip", 4),
    ("mono", 5),
    ("tuner", 7),
    ("looper", 8),
    ("metronome", 9),
    ("guard", 10),
];

/// A node type: a name, a number, or `mN` for the module with resource id N.
// TRLC-LINKS: REQ-FW-010
pub fn type_id(name: &str) -> Option<u32> {
    TYPES
        .iter()
        .find(|t| t.0 == name)
        .map(|t| t.1)
        .or_else(|| Some(T_MODULE + name.strip_prefix('m')?.parse::<u32>().ok()?))
        .or_else(|| name.parse().ok())
}

/// Buffer id by name: `zero`, `null`, `in0`..`in15` (converter inputs), `out0`..`out15`,
/// `usbin0`.., `usbout0`.., `linkin0`.., `linkout0`.., `g0`.. (general), or a number.
// TRLC-LINKS: REQ-FW-010
pub fn buffer_id(name: &str) -> Option<u32> {
    let pre: &[(&str, u32, u32)] = &[
        ("usbin", BUF_USB_IN, 8),
        ("usbout", BUF_USB_OUT, 8),
        ("linkin", BUF_LINK_IN, LINK_CH),
        ("linkout", BUF_LINK_OUT, LINK_CH),
        ("in", BUF_HW_IN, 16),
        ("out", BUF_HW_OUT, 16),
        ("g", BUF_GENERAL, 192 - BUF_GENERAL),
    ];
    match name {
        "zero" => return Some(BUF_ZERO),
        "null" => return Some(BUF_NULL),
        _ => {}
    }
    for &(p, base, n) in pre {
        if let Some(k) = name.strip_prefix(p).and_then(|k| k.parse::<u32>().ok()) {
            return (k < n).then_some(base + k);
        }
    }
    name.parse().ok()
}
