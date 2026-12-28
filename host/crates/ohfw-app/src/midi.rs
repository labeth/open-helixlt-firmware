// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! MIDI 1.0 messages, a byte-stream parser (running status, real-time bytes inside other
//! messages, SysEx), the router between DIN and USB, and velocity curves.
//!
//! Both inputs (UART1 DIN, spec 10 §2, and USB MIDI from the M0) go through the same parser
//! and router.
use alloc::vec::Vec;

/// A complete MIDI message. Channels are 0–15.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    NoteOff {
        ch: u8,
        note: u8,
        vel: u8,
    },
    NoteOn {
        ch: u8,
        note: u8,
        vel: u8,
    },
    PolyAftertouch {
        ch: u8,
        note: u8,
        value: u8,
    },
    Control {
        ch: u8,
        cc: u8,
        value: u8,
    },
    Program {
        ch: u8,
        program: u8,
    },
    ChannelAftertouch {
        ch: u8,
        value: u8,
    },
    /// 14-bit value, centre 8192.
    PitchBend {
        ch: u8,
        value: u16,
    },
    SysEx(Vec<u8>),
    TimeCode(u8),
    SongPosition(u16),
    SongSelect(u8),
    TuneRequest,
    Clock,
    Start,
    Continue,
    Stop,
    ActiveSensing,
    Reset,
}

impl Msg {
    // TRLC-LINKS: REQ-FW-002, REQ-FW-009, REQ-FW-079
    pub fn channel(&self) -> Option<u8> {
        use Msg::*;
        match *self {
            NoteOff { ch, .. }
            | NoteOn { ch, .. }
            | PolyAftertouch { ch, .. }
            | Control { ch, .. }
            | Program { ch, .. }
            | ChannelAftertouch { ch, .. }
            | PitchBend { ch, .. } => Some(ch),
            _ => None,
        }
    }

    pub fn is_realtime(&self) -> bool {
        matches!(
            self,
            Msg::Clock | Msg::Start | Msg::Continue | Msg::Stop | Msg::ActiveSensing | Msg::Reset
        )
    }

    /// Wire bytes (full status, no running status).
    // TRLC-LINKS: REQ-FW-078, REQ-FW-077
    // ENGMODEL-LINKS: DO-FW-MIDI-MESSAGE
    pub fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Msg::SysEx(d) => {
                out.push(0xF0);
                out.extend_from_slice(d);
                out.push(0xF7);
            }
            _ => {
                let (b, n) = self.short_bytes();
                out.extend_from_slice(&b[..n]);
            }
        }
    }

    /// The bytes of any message but SysEx, and how many of them are used.
    // TRLC-LINKS: REQ-FW-078, REQ-FW-077
    fn short_bytes(&self) -> ([u8; 3], usize) {
        self.voice_bytes()
            .or_else(|| self.voice2_bytes())
            .unwrap_or_else(|| self.system_bytes())
    }

    /// Three-byte channel voice messages.
    // TRLC-LINKS: REQ-FW-078
    fn voice_bytes(&self) -> Option<([u8; 3], usize)> {
        use Msg::*;
        Some(match *self {
            NoteOff { ch, note, vel } => ([0x80 | ch, note, vel], 3),
            NoteOn { ch, note, vel } => ([0x90 | ch, note, vel], 3),
            PolyAftertouch { ch, note, value } => ([0xA0 | ch, note, value], 3),
            Control { ch, cc, value } => ([0xB0 | ch, cc, value], 3),
            _ => return None,
        })
    }

    /// Program change, channel aftertouch and pitch bend.
    // TRLC-LINKS: REQ-FW-078
    fn voice2_bytes(&self) -> Option<([u8; 3], usize)> {
        use Msg::*;
        Some(match *self {
            Program { ch, program } => ([0xC0 | ch, program, 0], 2),
            ChannelAftertouch { ch, value } => ([0xD0 | ch, value, 0], 2),
            PitchBend { ch, value } => (
                [0xE0 | ch, (value & 0x7F) as u8, (value >> 7) as u8 & 0x7F],
                3,
            ),
            _ => return None,
        })
    }

    /// System common and real-time messages.
    // TRLC-LINKS: REQ-FW-078, REQ-FW-077
    fn system_bytes(&self) -> ([u8; 3], usize) {
        use Msg::*;
        match *self {
            TimeCode(v) => ([0xF1, v, 0], 2),
            SongPosition(v) => ([0xF2, (v & 0x7F) as u8, (v >> 7) as u8 & 0x7F], 3),
            SongSelect(v) => ([0xF3, v, 0], 2),
            TuneRequest => ([0xF6, 0, 0], 1),
            _ => ([self.realtime_byte(), 0, 0], 1),
        }
    }

    /// The status byte of a real-time message (0xFF, Reset, for any other).
    // TRLC-LINKS: REQ-FW-077, REQ-FW-078
    fn realtime_byte(&self) -> u8 {
        use Msg::*;
        match self {
            Clock => 0xF8,
            Start => 0xFA,
            Continue => 0xFB,
            Stop => 0xFC,
            ActiveSensing => 0xFE,
            _ => 0xFF,
        }
    }
}

/// Byte-stream parser.
#[derive(Debug, Default)]
// ENGMODEL-LINKS: IF-FW-MIDI, FLOW-FW-MIDI
pub struct Parser {
    status: u8,
    data: [u8; 2],
    n: usize,
    sysex: Option<Vec<u8>>,
    /// SysEx longer than this is dropped (the bytes are discarded until F7).
    pub sysex_limit: usize,
    pub errors: u32,
}

// TRLC-LINKS: REQ-FW-078, REQ-FW-002, REQ-FW-079
fn data_len(status: u8) -> usize {
    match status & 0xF0 {
        0xC0 | 0xD0 => 1,
        0xF0 => match status {
            0xF1 | 0xF3 => 1,
            0xF2 => 2,
            _ => 0,
        },
        _ => 2,
    }
}

impl Parser {
    // TRLC-LINKS: REQ-FW-078, REQ-FW-002, REQ-FW-079
    pub fn new() -> Self {
        Parser {
            sysex_limit: 4096,
            ..Default::default()
        }
    }

    /// Feed one byte; returns a message when one completes.
    // TRLC-LINKS: REQ-FW-078, REQ-FW-002, REQ-FW-079, REQ-FW-076
    pub fn push(&mut self, b: u8) -> Option<Msg> {
        if b >= 0xF8 {
            // real-time: may appear anywhere, does not disturb running status
            return realtime(b);
        }
        if let Some(r) = self.sysex_byte(b) {
            return r;
        }
        if b & 0x80 != 0 {
            return self.status_byte(b);
        }
        self.data_byte(b)
    }

    /// SysEx start, end and data; `None` when `b` is for the other states.
    // TRLC-LINKS: REQ-FW-078
    fn sysex_byte(&mut self, b: u8) -> Option<Option<Msg>> {
        match b {
            0xF0 => {
                self.sysex = Some(Vec::new());
                self.status = 0;
                Some(None)
            }
            0xF7 => {
                self.status = 0;
                Some(self.sysex.take().map(Msg::SysEx))
            }
            _ => self.sysex_data(b),
        }
    }

    /// A byte within a SysEx: kept when data; a status byte ends an unterminated SysEx (an
    /// error) and is then handled as itself (`None`).
    // TRLC-LINKS: REQ-FW-078
    fn sysex_data(&mut self, b: u8) -> Option<Option<Msg>> {
        let sx = self.sysex.as_mut()?;
        if b & 0x80 != 0 {
            self.errors += 1;
            self.sysex = None;
            return None;
        }
        if sx.len() < self.sysex_limit {
            sx.push(b);
        } else {
            self.errors += 1;
            self.sysex = None;
        }
        Some(None)
    }

    // TRLC-LINKS: REQ-FW-078, REQ-FW-002, REQ-FW-079
    fn status_byte(&mut self, b: u8) -> Option<Msg> {
        self.n = 0;
        if b == 0xF6 {
            self.status = 0;
            return Some(Msg::TuneRequest);
        }
        self.status = b;
        None
    }

    // TRLC-LINKS: REQ-FW-078, REQ-FW-002, REQ-FW-079
    fn data_byte(&mut self, b: u8) -> Option<Msg> {
        if self.status == 0 {
            self.errors += 1;
            return None;
        }
        self.data[self.n] = b;
        self.n += 1;
        if self.n < data_len(self.status) {
            return None;
        }
        self.n = 0;
        let s = self.status;
        if s >= 0xF0 {
            // system common: no running status
            self.status = 0;
        }
        decode(s, self.data)
    }
}

/// A real-time message's status byte.
// TRLC-LINKS: REQ-FW-076, REQ-FW-078
fn realtime(b: u8) -> Option<Msg> {
    match b {
        0xF8 => Some(Msg::Clock),
        0xFA => Some(Msg::Start),
        0xFB => Some(Msg::Continue),
        0xFC => Some(Msg::Stop),
        0xFE => Some(Msg::ActiveSensing),
        0xFF => Some(Msg::Reset),
        _ => None,
    }
}

/// The message of status `s` with its data bytes `d`.
// TRLC-LINKS: REQ-FW-078, REQ-FW-002, REQ-FW-079
// ENGMODEL-LINKS: DO-FW-MIDI-MESSAGE
fn decode(s: u8, d: [u8; 2]) -> Option<Msg> {
    let ch = s & 0x0F;
    Some(match s & 0xF0 {
        0x80..=0xB0 => decode3(s, d),
        0xC0 => Msg::Program { ch, program: d[0] },
        0xD0 => Msg::ChannelAftertouch { ch, value: d[0] },
        0xE0 => Msg::PitchBend {
            ch,
            value: d[0] as u16 | (d[1] as u16) << 7,
        },
        _ => return decode_system(s, d),
    })
}

/// Note off, note on, polyphonic aftertouch and control change.
// TRLC-LINKS: REQ-FW-002, REQ-FW-079
fn decode3(s: u8, [d0, d1]: [u8; 2]) -> Msg {
    let ch = s & 0x0F;
    match s & 0xF0 {
        0x80 => Msg::NoteOff {
            ch,
            note: d0,
            vel: d1,
        },
        0x90 if d1 == 0 => Msg::NoteOff {
            ch,
            note: d0,
            vel: 64,
        },
        0x90 => Msg::NoteOn {
            ch,
            note: d0,
            vel: d1,
        },
        0xA0 => Msg::PolyAftertouch {
            ch,
            note: d0,
            value: d1,
        },
        _ => Msg::Control {
            ch,
            cc: d0,
            value: d1,
        },
    }
}

/// System common messages with data.
// TRLC-LINKS: REQ-FW-078
fn decode_system(s: u8, [d0, d1]: [u8; 2]) -> Option<Msg> {
    match s {
        0xF1 => Some(Msg::TimeCode(d0)),
        0xF2 => Some(Msg::SongPosition(d0 as u16 | (d1 as u16) << 7)),
        0xF3 => Some(Msg::SongSelect(d0)),
        _ => None,
    }
}

/// Where a message came from or goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    Din,
    Usb,
}

/// Channel filter: omni or one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelSel {
    Omni,
    Ch(u8),
}

impl ChannelSel {
    // TRLC-LINKS: REQ-FW-002, REQ-FW-009, REQ-FW-079
    pub fn accepts(&self, ch: u8) -> bool {
        match self {
            ChannelSel::Omni => true,
            ChannelSel::Ch(c) => *c == ch,
        }
    }
}

/// MIDI routing settings (global, stored with the settings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Routing {
    /// Software thru: DIN in → DIN out (spec 10 §2.1).
    pub din_thru: bool,
    /// DIN in → USB out.
    pub din_to_usb: bool,
    /// USB in → DIN out.
    pub usb_to_din: bool,
    /// Channel for control messages (PC/CC of spec 10 §2.2 and our footswitch commands).
    pub control_channel: ChannelSel,
    /// Channel the keys part listens to.
    pub keys_channel: ChannelSel,
    /// Channel the drum part's pads listen to (note numbers per the kit map).
    pub drum_channel: ChannelSel,
    /// Receive program changes.
    pub pc_receive: bool,
    /// Follow incoming MIDI clock.
    pub clock_receive: bool,
    /// Send MIDI clock (and start/stop) on DIN and USB.
    pub clock_send: bool,
}

impl Default for Routing {
    // TRLC-LINKS: REQ-FW-078
    fn default() -> Self {
        Routing {
            din_thru: false,
            din_to_usb: true,
            usb_to_din: true,
            // channel 16: keyboards default to channel 1, which then reaches the synth with
            // CC 64 as sustain instead of the control map's tap tempo
            control_channel: ChannelSel::Ch(15),
            keys_channel: ChannelSel::Omni,
            drum_channel: ChannelSel::Ch(9),
            pc_receive: true,
            clock_receive: false,
            clock_send: true,
        }
    }
}

impl Routing {
    /// Whether channel `ch` reaches the keys part: its channel, or on omni any channel but the
    /// control and drum channels (docs/host-ui.md §5).
    // TRLC-LINKS: REQ-FW-098, REQ-FW-002
    pub fn keys_accepts(&self, ch: u8) -> bool {
        match self.keys_channel {
            ChannelSel::Omni => {
                self.control_channel != ChannelSel::Ch(ch)
                    && self.drum_channel != ChannelSel::Ch(ch)
            }
            ChannelSel::Ch(c) => c == ch,
        }
    }
}

/// Copies a received message must be forwarded to.
// TRLC-LINKS: REQ-FW-078
// ENGMODEL-LINKS: FLOW-FW-MIDI
pub fn forward(r: &Routing, from: Port, m: &Msg) -> (bool, bool) {
    // Clock is regenerated by our own clock (out) or consumed (in), never forwarded twice.
    let thruable = !matches!(m, Msg::Clock | Msg::ActiveSensing);
    match from {
        Port::Din => (r.din_thru && thruable, r.din_to_usb && thruable),
        Port::Usb => (r.usb_to_din && thruable, false),
    }
}

/// Velocity curve applied to note-on velocities before they reach a voice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VelocityCurve {
    Linear,
    /// Softer touch: more output for light playing.
    Soft,
    /// Harder touch: light playing stays quieter.
    Hard,
    /// Every note at this velocity.
    Fixed(u8),
}

impl VelocityCurve {
    pub const ALL: [VelocityCurve; 4] = [
        VelocityCurve::Linear,
        VelocityCurve::Soft,
        VelocityCurve::Hard,
        VelocityCurve::Fixed(100),
    ];

    /// Map 1–127 to 0.0–1.0 (velocity 0 is a note-off and never reaches here).
    // TRLC-LINKS: REQ-FW-002
    pub fn apply(&self, vel: u8) -> f32 {
        let x = vel.clamp(1, 127) as f32 / 127.0;
        match self {
            VelocityCurve::Linear => x,
            // square root and square: symmetric pair, both exact at 0 and 1
            VelocityCurve::Soft => sqrt(x),
            VelocityCurve::Hard => x * x,
            VelocityCurve::Fixed(v) => (*v).clamp(1, 127) as f32 / 127.0,
        }
    }

    // TRLC-LINKS: REQ-FW-259
    pub fn name(&self) -> &'static str {
        match self {
            VelocityCurve::Linear => "Linear",
            VelocityCurve::Soft => "Soft",
            VelocityCurve::Hard => "Hard",
            VelocityCurve::Fixed(_) => "Fixed",
        }
    }

    // TRLC-LINKS: REQ-FW-011, REQ-FW-093
    pub fn code(&self) -> u8 {
        match self {
            VelocityCurve::Linear => 0,
            VelocityCurve::Soft => 1,
            VelocityCurve::Hard => 2,
            VelocityCurve::Fixed(v) => 0x80 | v,
        }
    }

    // TRLC-LINKS: REQ-FW-011, REQ-FW-093
    pub fn from_code(c: u8) -> Self {
        match c {
            1 => VelocityCurve::Soft,
            2 => VelocityCurve::Hard,
            c if c & 0x80 != 0 => VelocityCurve::Fixed((c & 0x7F).max(1)),
            _ => VelocityCurve::Linear,
        }
    }
}

/// Square root by Newton iteration (no libm on the target).
// TRLC-LINKS: REQ-FW-002
pub fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = if x > 1.0 { x } else { 1.0 };
    for _ in 0..20 {
        g = 0.5 * (g + x / g);
    }
    g
}

/// USB-MIDI 1.0 event packets (4 bytes: cable/CIN, then up to 3 MIDI bytes).
pub mod usb {
    use super::*;

    /// Code index number for a status byte (USB MIDI 1.0 Table 4-1), cable 0.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-078, REQ-FW-077
    fn cin(status: u8, len: usize) -> u8 {
        match status & 0xF0 {
            0x80..=0xE0 => status >> 4,
            _ => match (status, len) {
                (0xF8..=0xFF, _) | (0xF6, _) => 0x5,
                (0xF1 | 0xF3, _) => 0x2,
                (0xF2, _) => 0x3,
                _ => 0xF,
            },
        }
    }

    /// Packets of a SysEx message's bytes.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-078
    fn sysex_packets(b: &[u8], out: &mut Vec<[u8; 4]>) {
        let mut i = 0;
        while i < b.len() {
            let rest = b.len() - i;
            if rest > 3 {
                out.push([0x04, b[i], b[i + 1], b[i + 2]]);
                i += 3;
            } else {
                let mut p = [0u8; 4];
                p[0] = [0, 0x5, 0x6, 0x7][rest];
                p[1..1 + rest].copy_from_slice(&b[i..]);
                out.push(p);
                i += rest;
            }
        }
    }

    /// Packets for one message.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-078, REQ-FW-077
    // ENGMODEL-LINKS: IF-FW-MIDI
    pub fn encode(m: &Msg, out: &mut Vec<[u8; 4]>) {
        let mut b = Vec::new();
        m.encode(&mut b);
        if let Msg::SysEx(_) = m {
            sysex_packets(&b, out);
            return;
        }
        let mut p = [0u8; 4];
        p[0] = cin(b[0], b.len());
        p[1..1 + b.len()].copy_from_slice(&b);
        out.push(p);
    }

    /// MIDI bytes carried by one packet (feed them to a [`Parser`]).
    // TRLC-LINKS: REQ-FW-006, REQ-FW-078
    // ENGMODEL-LINKS: IF-FW-MIDI
    pub fn bytes(p: &[u8; 4]) -> &[u8] {
        let n = match p[0] & 0x0F {
            0x5 | 0xF => 1,
            0x2 | 0x6 | 0xC | 0xD => 2,
            0x3 | 0x4 | 0x7 | 0x8 | 0x9 | 0xA | 0xB | 0xE => 3,
            _ => 0,
        };
        &p[1..1 + n]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn parse(bytes: &[u8]) -> Vec<Msg> {
        let mut p = Parser::new();
        bytes.iter().filter_map(|&b| p.push(b)).collect()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078
    fn a_sysex_that_is_too_long_is_dropped_whole() {
        let heard = |data: &[u8]| {
            let mut p = Parser::new();
            p.sysex_limit = 4;
            let bytes = [&[0xF0], data, &[0xF7, 0x90, 60, 1]].concat();
            let all: Vec<Msg> = bytes.into_iter().filter_map(|b| p.push(b)).collect();
            all
        };
        let (ch, note, vel) = (0, 60, 1);
        let on = Msg::NoteOn { ch, note, vel };
        let fits = Msg::SysEx(alloc::vec![1, 2, 3, 4]);
        assert_eq!(heard(&[1, 2, 3, 4]), [fits, on.clone()]);
        assert_eq!(heard(&[1, 2, 3, 4, 5]), [on]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078, REQ-FW-002
    fn running_status_realtime_and_sysex() {
        let m = parse(&[
            0x90, 60, 100, 62, 0xF8, 90, 64, 0, 0xF0, 1, 2, 0xF8, 3, 0xF7, 0xC1, 5,
        ]);
        assert_eq!(
            m,
            vec![
                Msg::NoteOn {
                    ch: 0,
                    note: 60,
                    vel: 100
                },
                Msg::Clock,
                Msg::NoteOn {
                    ch: 0,
                    note: 62,
                    vel: 90
                },
                Msg::NoteOff {
                    ch: 0,
                    note: 64,
                    vel: 64
                },
                Msg::Clock,
                Msg::SysEx(vec![1, 2, 3]),
                Msg::Program { ch: 1, program: 5 },
            ]
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078, REQ-FW-002
    fn stray_data_and_bend() {
        let m = parse(&[5, 6, 0xE2, 0x00, 0x40]);
        assert_eq!(m, vec![Msg::PitchBend { ch: 2, value: 8192 }]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078
    fn encode_roundtrip() {
        let msgs = [
            Msg::Control {
                ch: 3,
                cc: 7,
                value: 99,
            },
            Msg::PitchBend {
                ch: 0,
                value: 12345,
            },
            Msg::SongPosition(300),
            Msg::Start,
            Msg::SysEx(vec![0x7D, 1, 2, 3, 4]),
        ];
        let mut b = Vec::new();
        for m in &msgs {
            m.encode(&mut b);
        }
        assert_eq!(parse(&b), msgs.to_vec());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006, REQ-FW-078
    fn usb_packets_roundtrip() {
        let msgs = [
            Msg::NoteOn {
                ch: 1,
                note: 60,
                vel: 1,
            },
            Msg::Clock,
            Msg::SysEx(vec![1, 2, 3, 4, 5]),
            Msg::SysEx(vec![9]),
            Msg::SongSelect(4),
        ];
        let mut pk = Vec::new();
        for m in &msgs {
            usb::encode(m, &mut pk);
        }
        assert_eq!(pk[0], [0x09, 0x91, 60, 1]);
        assert_eq!(pk[1], [0x05, 0xF8, 0, 0]);
        let mut p = Parser::new();
        let back: Vec<Msg> = pk
            .iter()
            .flat_map(|k| usb::bytes(k).to_vec())
            .filter_map(|b| p.push(b))
            .collect();
        assert_eq!(back, msgs.to_vec());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-002
    fn velocity_curves() {
        for c in VelocityCurve::ALL {
            let lo = c.apply(1);
            let hi = c.apply(127);
            assert!(lo > 0.0 && hi <= 1.0);
            assert_eq!(VelocityCurve::from_code(c.code()), c);
        }
        assert!((VelocityCurve::Linear.apply(127) - 1.0).abs() < 1e-6);
        assert!(VelocityCurve::Soft.apply(32) > VelocityCurve::Linear.apply(32));
        assert!(VelocityCurve::Hard.apply(32) < VelocityCurve::Linear.apply(32));
        assert_eq!(
            VelocityCurve::Fixed(100).apply(5),
            VelocityCurve::Fixed(100).apply(120)
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078
    fn routing_never_forwards_clock() {
        let r = Routing {
            din_thru: true,
            ..Default::default()
        };
        for own in [Msg::Clock, Msg::ActiveSensing] {
            assert_eq!(forward(&r, Port::Din, &own), (false, false));
        }
        assert_eq!(forward(&r, Port::Din, &Msg::Start), (true, true));
        assert_eq!(
            forward(&r, Port::Usb, &Msg::Program { ch: 0, program: 1 }),
            (true, false)
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078
    fn every_message_has_its_bytes() {
        let (ch, note, value) = (4, 60, 100);
        for (m, bytes) in [
            (Msg::NoteOff { ch, note, vel: 3 }, &[0x84, 60, 3][..]),
            (Msg::PolyAftertouch { ch, note, value }, &[0xA4, 60, 100]),
            (Msg::Program { ch, program: 9 }, &[0xC4, 9]),
            (Msg::ChannelAftertouch { ch, value }, &[0xD4, 100]),
            (Msg::PitchBend { ch, value: 8193 }, &[0xE4, 1, 64]),
            (Msg::TimeCode(5), &[0xF1, 5]),
            (Msg::SongPosition(129), &[0xF2, 1, 1]),
            (Msg::SongSelect(6), &[0xF3, 6]),
            (Msg::TuneRequest, &[0xF6]),
            (Msg::Continue, &[0xFB]),
            (Msg::Stop, &[0xFC]),
            (Msg::ActiveSensing, &[0xFE]),
            (Msg::Reset, &[0xFF]),
        ] {
            let mut b = Vec::new();
            m.encode(&mut b);
            assert_eq!(b, bytes, "{m:?}");
            assert_eq!(parse(bytes), [m]);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078
    fn the_bridges_carry_what_their_setting_says() {
        let note = Msg::NoteOn {
            ch: 0,
            note: 60,
            vel: 1,
        };
        let sent = |r: Routing| [Port::Din, Port::Usb].map(|p| forward(&r, p, &note));
        let off = Routing {
            din_thru: false,
            din_to_usb: false,
            usb_to_din: false,
            ..Default::default()
        };
        assert_eq!(sent(off), [(false, false), (false, false)]);
        let thru = Routing {
            din_thru: true,
            ..off
        };
        assert_eq!(sent(thru), [(true, false), (false, false)]);
        let up = Routing {
            din_to_usb: true,
            ..off
        };
        assert_eq!(sent(up), [(false, true), (false, false)]);
        let down = Routing {
            usb_to_din: true,
            ..off
        };
        assert_eq!(sent(down), [(false, false), (true, false)]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078, REQ-FW-002
    fn a_system_message_ends_the_running_status() {
        for system in [&[0xF1, 5][..], &[0xF2, 1, 2], &[0xF3, 4], &[0xF6], &[0xF7]] {
            let note = [&[0x90, 60, 100][..], system, &[62, 90]].concat();
            let mut p = Parser::new();
            let got: Vec<Msg> = note.iter().filter_map(|&b| p.push(b)).collect();
            let notes = got.iter().filter(|m| m.channel().is_some()).count();
            assert_eq!((notes, p.errors), (1, 2), "{system:02x?}");
        }
        assert_eq!(parse(&[0x90, 60, 100, 0xF8, 62, 90]).len(), 3);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078
    fn an_unfinished_message_gives_way_to_the_next() {
        let control = Msg::Control {
            ch: 0,
            cc: 7,
            value: 1,
        };
        assert_eq!(
            parse(&[0x90, 60, 0xB0, 7, 1]),
            core::slice::from_ref(&control)
        );
        assert_eq!(parse(&[0xF0, 1, 2, 0xB0, 7, 1, 0xF7]), [control]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006, REQ-FW-078, REQ-FW-077
    fn every_message_has_its_usb_packet() {
        let (ch, note, value) = (4, 60, 100);
        for (m, packet) in [
            (Msg::NoteOff { ch, note, vel: 3 }, [0x08, 0x84, 60, 3]),
            (Msg::NoteOn { ch, note, vel: 3 }, [0x09, 0x94, 60, 3]),
            (
                Msg::PolyAftertouch { ch, note, value },
                [0x0A, 0xA4, 60, 100],
            ),
            (Msg::Control { ch, cc: 7, value }, [0x0B, 0xB4, 7, 100]),
            (Msg::Program { ch, program: 9 }, [0x0C, 0xC4, 9, 0]),
            (Msg::ChannelAftertouch { ch, value }, [0x0D, 0xD4, 100, 0]),
            (Msg::PitchBend { ch, value: 8193 }, [0x0E, 0xE4, 1, 64]),
            (Msg::TimeCode(5), [0x02, 0xF1, 5, 0]),
            (Msg::SongPosition(129), [0x03, 0xF2, 1, 1]),
            (Msg::SongSelect(6), [0x02, 0xF3, 6, 0]),
            (Msg::TuneRequest, [0x05, 0xF6, 0, 0]),
            (Msg::Start, [0x05, 0xFA, 0, 0]),
        ] {
            let mut out = Vec::new();
            usb::encode(&m, &mut out);
            assert_eq!(out, [packet], "{m:?}");
            assert_eq!(parse(usb::bytes(&packet)), [m]);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006, REQ-FW-078
    fn a_sysex_ends_in_a_packet_of_its_length() {
        for (n, ends) in [(0, 6), (1, 7), (2, 5), (3, 6)] {
            let mut out = Vec::new();
            usb::encode(&Msg::SysEx(vec![9; n]), &mut out);
            let last = out.pop().unwrap();
            assert_eq!(last[0], ends, "{n} bytes");
            assert!(out.iter().all(|p| p[0] == 4));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-098, REQ-FW-002
    fn on_all_channels_the_keys_leave_out_control_and_drums() {
        let mut r = Routing {
            control_channel: ChannelSel::Ch(3),
            drum_channel: ChannelSel::Ch(5),
            keys_channel: ChannelSel::Omni,
            ..Routing::default()
        };
        let out = |r: &Routing| (0..16).filter(|c| !r.keys_accepts(*c)).collect::<Vec<u8>>();
        assert_eq!(out(&r), [3, 5]);
        r.keys_channel = ChannelSel::Ch(3);
        assert!(r.keys_accepts(3) && !r.keys_accepts(4));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-002
    fn the_curves_have_their_shape() {
        let at = |c: VelocityCurve| c.apply(64);
        let x = 64.0 / 127.0;
        assert_eq!(at(VelocityCurve::Linear), x);
        assert_eq!(at(VelocityCurve::Hard), x * x);
        assert!((at(VelocityCurve::Soft).powi(2) - x).abs() < 1e-6);
        assert_eq!(at(VelocityCurve::Fixed(100)), 100.0 / 127.0);
    }
}
