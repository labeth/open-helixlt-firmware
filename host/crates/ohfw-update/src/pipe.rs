// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Device side of the message pipe on USB interface 0 (spec 08 §6): the transfer layer, the
//! stream layer and the service selection, carrying the update service (§7). Ported from the
//! SDK's hxupdate reference (pipe.rs, simdev.rs) so the two behave alike; the oracle tests run
//! hxupdate's client against this.
use crate::service::Service;
use crate::store::PartStore;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

/// High-speed bulk transfer size on interface 0.
pub const BULK_HS: usize = 512;
pub const HDR: usize = 8;
/// `ver` the device sends.
pub const VER: u32 = 2;
pub const T_SEGMENT: u8 = 1;
pub const T_OPEN: u8 = 2;
pub const F_OPEN: u8 = 0x01;
pub const F_CLOSE: u8 = 0x02;
pub const F_DATA: u8 = 0x04;
pub const F_ACK: u8 = 0x08;
/// Device port of the update service stream (spec 08 §7.2): port 0xEF on the unit's host
/// controller node 0x03. The nodes stand in the high byte of a port id
/// (spec 08 §6.1; seen on one unit).
pub const SERVICE_PORT: u16 = 0x03EF;
/// The unit's host controller node.
pub const DEVICE_NODE: u16 = 0x03;
/// The USB host's node: an open from another node is not from the computer on USB and is not
/// answered over USB (origin as for [`SERVICE_PORT`]).
pub const HOST_NODE: u16 = 0x10;

/// An open this device answers: towards [`SERVICE_PORT`] from a port on [`HOST_NODE`].
// TRLC-LINKS: REQ-FW-041
pub fn is_service_open(m: &Message) -> bool {
    m.mtype == T_OPEN && m.dst == SERVICE_PORT && m.src >> 8 == HOST_NODE
}

/// Window the service stream advertises (spec 08 §7.7).
pub const SERVICE_WINDOW: u16 = 0x100;
/// Update service number (§6.3).
pub const SERVICE_UPDATE: u8 = 3;
const ACK_BASE: u32 = 0x100;
/// Most data bytes per segment (a transfer stays below one full packet).
const MAX_SEGMENT: usize = BULK_IN - HDR - 8;
/// Largest bulk IN transfer: below one high-speed packet, so that it always ends with a short
/// packet and the computer sees where it ends.
pub const BULK_IN: usize = BULK_HS - 4;
/// Streams open at one time.
pub const MAX_STREAMS: usize = 4;
/// On-demand ports of the device (spec 08 §6.1), lowest free first; 0xED is a fixed port.
const PORTS: core::ops::RangeInclusive<u8> = 0x80..=0xEE;
const FIXED_PORT: u8 = 0xED;
/// Largest body of a selection-layer frame on the update service (spec 08 §6.3).
const MAX_FRAME_BODY: usize = 0x40;
/// Reply bytes held for a host that does not take them; more ends the stream.
const MAX_HELD: usize = 4096;
/// An update stream without traffic for this long gives way to a new one. The computer that opened
/// it is gone: a working client never waits that long between two requests.
pub const TAKE_OVER_MS: u32 = 4000;

#[derive(Clone, Debug, PartialEq, Eq)]
// ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL
pub struct Message {
    pub mtype: u8,
    pub ver: u8,
    pub src: u16,
    pub dst: u16,
    pub body: Vec<u8>,
}

impl Message {
    /// A message of type `mtype` from `src` to `dst` (`(src, dst)`).
    // TRLC-LINKS: REQ-FW-041
    pub fn new(mtype: u8, (src, dst): (u16, u16), body: Vec<u8>) -> Self {
        Message {
            mtype,
            ver: VER as u8,
            src,
            dst,
            body,
        }
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn wire_size(len: usize) -> usize {
        (len + 11) & !3
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn encode(&self, out: &mut Vec<u8>) {
        let w0 = ((self.mtype as u32) << 28) | ((self.ver as u32) << 26) | self.body.len() as u32;
        let w1 = ((self.dst as u32) << 16) | self.src as u32;
        out.extend_from_slice(&w0.to_le_bytes());
        out.extend_from_slice(&w1.to_le_bytes());
        out.extend_from_slice(&self.body);
        let pad = Self::wire_size(self.body.len()) - HDR - self.body.len();
        out.resize(out.len() + pad, 0);
    }
}

/// Split one transfer into messages (stops when fewer than 8 bytes remain; a message running
/// past the transfer or with reserved bits set ends the split, and the second value is true).
// TRLC-LINKS: REQ-FW-041
pub fn split(buf: &[u8]) -> (Vec<Message>, bool) {
    let (m, used) = split_part(buf);
    (m, buf.len() - used >= HDR)
}

/// The complete messages at the front of `buf` and the bytes they take.
// TRLC-LINKS: REQ-FW-041
fn split_part(buf: &[u8]) -> (Vec<Message>, usize) {
    let mut out = Vec::new();
    let mut o = 0;
    while buf.len() - o >= HDR {
        let (w0, w1) = (le32(&buf[o..]), le32(&buf[o + 4..]));
        let len = (w0 & 0xFFFF) as usize;
        let n = Message::wire_size(len);
        if n > buf.len() - o || (w0 >> 16) & 0x3FF != 0 {
            break;
        }
        out.push(Message {
            mtype: (w0 >> 28) as u8,
            ver: ((w0 >> 26) & 3) as u8,
            src: w1 as u16,
            dst: (w1 >> 16) as u16,
            body: buf[o + HDR..o + HDR + len].to_vec(),
        });
        o += n;
    }
    (out, o)
}

/// Pack messages greedily into transfers of at most `limit` bytes.
// TRLC-LINKS: REQ-FW-041
pub fn pack(messages: &[Message], limit: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for m in messages {
        let mut one = Vec::new();
        m.encode(&mut one);
        if cur.len() + one.len() > limit {
            out.push(core::mem::take(&mut cur));
        }
        cur.extend_from_slice(&one);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Open,
    Closed,
    Aborted,
}

/// The device end of one stream (spec 08 §6.2).
#[derive(Debug)]
pub struct Stream {
    local: u16,
    remote: u16,
    state: State,
    peer_window: u16,
    peer_ack_base: Option<u32>,
    tx_seq: u8,
    rx_seq: Option<u8>,
    last_rx: Vec<u8>,
    sent: u32,
    peer_acked: u32,
    received: u32,
    acked_to_peer: u32,
    txbuf: Vec<u8>,
    rxbuf: Vec<u8>,
    want_close: bool,
    close_sent: bool,
    peer_closed: bool,
    out: Vec<Message>,
}

impl Stream {
    // TRLC-LINKS: REQ-FW-041
    pub fn accept(local: u16, open: &Message) -> Option<Self> {
        if open.mtype != T_OPEN || open.body.len() < 12 || open.body[7] & F_OPEN == 0 {
            return None;
        }
        let mut s = Stream {
            local,
            remote: open.src,
            state: State::Open,
            peer_window: 0,
            peer_ack_base: None,
            tx_seq: 1,
            rx_seq: None,
            last_rx: Vec::new(),
            sent: 0,
            peer_acked: 0,
            received: 0,
            acked_to_peer: 0,
            txbuf: Vec::new(),
            rxbuf: Vec::new(),
            want_close: false,
            close_sent: false,
            peer_closed: false,
            out: Vec::new(),
        };
        s.on_message(open);
        if s.state == State::Aborted {
            return None;
        }
        s.send(F_OPEN | F_ACK, &[], true);
        Some(s)
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn remote(&self) -> u16 {
        self.remote
    }

    /// Bytes from the host that were not consumed yet.
    // TRLC-LINKS: REQ-FW-041
    pub fn received(&self) -> &[u8] {
        &self.rxbuf
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn consume(&mut self, n: usize) {
        self.rxbuf.drain(..n.min(self.rxbuf.len()));
    }

    /// Bytes for the host, sent as its window allows.
    // TRLC-LINKS: REQ-FW-041
    pub fn write(&mut self, bytes: &[u8]) {
        self.txbuf.extend_from_slice(bytes);
    }

    /// Everything written was handed out by [`Self::pump`].
    // TRLC-LINKS: REQ-FW-041
    pub fn is_drained(&self) -> bool {
        self.txbuf.is_empty()
    }

    // TRLC-LINKS: REQ-FW-041
    fn send(&mut self, flags: u8, data: &[u8], open: bool) {
        let mut body = Vec::with_capacity(12 + data.len());
        if open {
            body.extend_from_slice(&((SERVICE_WINDOW as u32) << 16).to_le_bytes());
        }
        let s0 = ((flags as u32) << 24) | ((self.tx_seq as u32) << 8);
        body.extend_from_slice(&s0.to_le_bytes());
        body.extend_from_slice(&ACK_BASE.wrapping_add(self.received).to_le_bytes());
        body.extend_from_slice(data);
        self.tx_seq = self.tx_seq.wrapping_add(1);
        if flags & F_ACK != 0 || open {
            self.acked_to_peer = self.received;
        }
        self.out.push(Message::new(
            if open { T_OPEN } else { T_SEGMENT },
            (self.local, self.remote),
            body,
        ));
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn is_live(&self) -> bool {
        self.state == State::Open
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn pump(&mut self) -> Vec<Message> {
        if self.state == State::Open {
            self.pump_open();
        }
        core::mem::take(&mut self.out)
    }

    // TRLC-LINKS: REQ-FW-041
    fn pump_open(&mut self) {
        let sent_any = self.send_data();
        if !sent_any && self.received != self.acked_to_peer {
            self.send(F_ACK, &[], false);
        }
        self.close_when_done();
    }

    /// Close once everything is sent and acknowledged; closed when both sides closed.
    // TRLC-LINKS: REQ-FW-041
    fn close_when_done(&mut self) {
        if self.want_close && !self.close_sent && self.all_acked() {
            self.send(F_CLOSE | F_ACK, &[], false);
            self.close_sent = true;
        }
        if self.close_sent && self.peer_closed {
            self.state = State::Closed;
        }
    }

    /// Nothing left to send and everything sent acknowledged.
    // TRLC-LINKS: REQ-FW-041
    fn all_acked(&self) -> bool {
        self.txbuf.is_empty() && self.peer_acked == self.sent
    }

    /// Send buffered data as far as the peer's window allows; whether any was sent.
    // TRLC-LINKS: REQ-FW-041
    fn send_data(&mut self) -> bool {
        let mut sent_any = false;
        while !self.txbuf.is_empty() {
            let in_flight = self.sent - self.peer_acked;
            let room = (self.peer_window as u32).saturating_sub(in_flight) as usize;
            let n = self.txbuf.len().min(room).min(MAX_SEGMENT);
            if n == 0 {
                break;
            }
            let chunk: Vec<u8> = self.txbuf.drain(..n).collect();
            self.sent += n as u32;
            self.send(F_DATA | F_ACK, &chunk, false);
            sent_any = true;
        }
        sent_any
    }

    // TRLC-LINKS: REQ-FW-041
    fn abort(&mut self) {
        if self.is_live() {
            self.send(F_CLOSE, &[], false);
        }
        self.state = State::Aborted;
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn on_message(&mut self, m: &Message) {
        if !self.is_live() {
            return;
        }
        let Some((win, s, data)) = segment_parts(m) else {
            return self.abort();
        };
        let (s0, s1) = (le32(&s[0..4]), le32(&s[4..8]));
        let ack = self.ack_number(m, s1);
        let flags = (s0 >> 24) as u8;
        let seq = (s0 >> 8) as u8;
        match self.sequence(m, seq) {
            Some(true) => {}
            Some(false) => return, // an exact repeat of the last message is dropped
            None => return self.abort(),
        }
        if let Some(win) = win {
            self.peer_window = win;
            self.remote = m.src;
        }
        if self
            .take_ack(flags, ack)
            .and_then(|()| self.take_data(data))
            .is_none()
        {
            return self.abort();
        }
        if flags & F_CLOSE != 0 {
            self.peer_closed = true;
            self.want_close = true;
        }
    }

    /// The acknowledged byte count of stream word `s1` (an open sets the peer's base).
    // TRLC-LINKS: REQ-FW-041
    fn ack_number(&mut self, m: &Message, s1: u32) -> u32 {
        if m.mtype == T_OPEN && self.peer_ack_base.is_none() {
            self.peer_ack_base = Some(s1);
        }
        s1.wrapping_sub(self.peer_ack_base.unwrap_or(ACK_BASE))
    }

    /// Sequence check of a received message: `Some(true)` take it, `Some(false)` drop it (an
    /// exact repeat of the last one), `None` abort (a gap).
    // TRLC-LINKS: REQ-FW-041
    fn sequence(&mut self, m: &Message, seq: u8) -> Option<bool> {
        if self.rx_seq == Some(seq) && m.body == self.last_rx {
            return Some(false);
        }
        self.last_rx = m.body.clone();
        if let Some(prev) = self.rx_seq {
            if seq != prev.wrapping_add(1) {
                return None;
            }
        }
        self.rx_seq = Some(seq);
        Some(true)
    }

    /// The peer's acknowledgement (`None`: it acknowledges more than was sent).
    // TRLC-LINKS: REQ-FW-041
    fn take_ack(&mut self, flags: u8, ack: u32) -> Option<()> {
        if flags & F_ACK != 0 {
            if ack > self.sent {
                return None;
            }
            self.peer_acked = self.peer_acked.max(ack);
        }
        Some(())
    }

    /// Received data (`None`: the peer overran the advertised window).
    // TRLC-LINKS: REQ-FW-041
    fn take_data(&mut self, data: &[u8]) -> Option<()> {
        if !data.is_empty() {
            self.received += data.len() as u32;
            self.rxbuf.extend_from_slice(data);
            if self.received - self.acked_to_peer > SERVICE_WINDOW as u32 {
                return None;
            }
        }
        Some(())
    }
}

// TRLC-LINKS: REQ-FW-041
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// (advertised window of an open, the two stream words, data) of a stream message; `None`
/// for any other message or one too short.
// TRLC-LINKS: REQ-FW-041
fn segment_parts(m: &Message) -> Option<(Option<u16>, &[u8], &[u8])> {
    match m.mtype {
        T_OPEN if m.body.len() >= 12 => Some((
            Some((le32(&m.body[0..4]) >> 16) as u16),
            &m.body[4..12],
            &m.body[12..],
        )),
        T_SEGMENT if m.body.len() >= 8 => Some((None, &m.body[0..8], &m.body[8..])),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Select,
    Handler,
    Raw,
    Done,
}

#[derive(Debug)]
struct Conn {
    stream: Stream,
    phase: Phase,
    buf: Vec<u8>,
    /// Time of the last traffic; `touched`: there was some since [`Device::set_time`].
    last_ms: u32,
    touched: bool,
}

// TRLC-LINKS: REQ-FW-041
fn frame(ty: u16, svc: u16, body: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(8 + body.len());
    o.extend_from_slice(&ty.to_le_bytes());
    o.extend_from_slice(&svc.to_le_bytes());
    o.extend_from_slice(&(body.len() as u32).to_le_bytes());
    o.extend_from_slice(body);
    o
}

/// The front of a selection-layer byte stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    /// Not complete yet.
    None,
    /// Frame type and body length.
    Whole(u16, usize),
    /// A body longer than any the service takes.
    TooLong,
}

/// The selection frame at the front of `b`: its type and body length.
// TRLC-LINKS: REQ-FW-041
fn parse_frame(b: &[u8]) -> Frame {
    if b.len() < 8 {
        return Frame::None;
    }
    let n = le32(&b[4..8]) as usize;
    if n > MAX_FRAME_BODY {
        Frame::TooLong
    } else if b.len() - 8 < n {
        Frame::None
    } else {
        Frame::Whole(u16::from_le_bytes([b[0], b[1]]), n)
    }
}

/// The device's pipe with the update service behind it. Feed it OUT transfers, collect IN
/// transfers. `reset` is set by an accepted cmd 10: no request is taken any more, and the
/// firmware resets the chip once the reply is out ([`Device::drained`]).
#[derive(Debug, Default)]
// ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL, FLOW-FW-UPDATE
pub struct Device {
    pub service: Service,
    conns: BTreeMap<u16, Conn>,
    /// The stream that has the update service: one at a time.
    update: Option<u16>,
    now_ms: u32,
    /// Start of an OUT transfer whose rest is still to come (full speed).
    partial: Vec<u8>,
    out: Vec<Message>,
    pub reset: bool,
    pub power_cut: bool,
    /// A computer has chosen the update service, on this connection or an earlier one.
    pub has_session: bool,
}

impl Device {
    // TRLC-LINKS: REQ-FW-041
    pub fn new() -> Self {
        Self::default()
    }

    /// The current time. Traffic since the last call counts as just now: handling a request can
    /// take longer than [`TAKE_OVER_MS`].
    // TRLC-LINKS: REQ-FW-041
    pub fn set_time(&mut self, ms: u32) {
        self.now_ms = ms;
        for c in self.conns.values_mut() {
            if core::mem::take(&mut c.touched) {
                c.last_ms = ms;
            }
        }
    }

    /// USB was reset or configured again: every stream is gone, and the port numbers start again.
    /// The partition state and an accepted cmd 10 stay (spec 08 §7.3).
    // TRLC-LINKS: REQ-FW-041, REQ-FW-042, REQ-FW-380
    pub fn usb_reset(&mut self) {
        self.conns.clear();
        self.out.clear();
        self.partial.clear();
        self.update = None;
        self.service.usb_reset();
    }

    /// Every reply was handed to [`Device::transmit`]'s caller.
    // TRLC-LINKS: REQ-FW-041
    pub fn drained(&self) -> bool {
        self.out.is_empty() && self.conns.values().all(|c| c.stream.txbuf.is_empty())
    }

    /// Streams open now.
    // TRLC-LINKS: REQ-FW-041
    pub fn streams(&self) -> usize {
        self.conns.len()
    }

    /// One bulk OUT transfer.
    // TRLC-LINKS: REQ-FW-041
    pub fn receive<S: PartStore>(&mut self, store: &mut S, transfer: &[u8]) {
        self.receive_part(store, transfer, false);
    }

    /// Part of a bulk OUT transfer; `more`: it did not end with a short packet, so the rest of
    /// its last message may follow (full speed: 64-byte packets).
    // TRLC-LINKS: REQ-FW-041
    pub fn receive_part<S: PartStore>(&mut self, store: &mut S, part: &[u8], more: bool) {
        if self.power_cut {
            return;
        }
        self.partial.extend_from_slice(part);
        let (msgs, used) = split_part(&self.partial);
        self.partial.drain(..used);
        if !more || self.partial.len() >= BULK_HS {
            self.partial.clear();
        }
        for m in msgs {
            self.deliver(m);
        }
        self.run(store);
    }

    // TRLC-LINKS: REQ-FW-041
    fn deliver(&mut self, m: Message) {
        if let Some(c) = self.conns.get_mut(&m.dst) {
            // a port is used again after its stream: a late message of the old one is not for it
            if c.stream.remote == m.src {
                c.touched = true;
                c.stream.on_message(&m);
            }
            return;
        }
        if is_service_open(&m) {
            self.open(&m);
        }
    }

    /// Answer an open from the lowest free port of the unit's node.
    // TRLC-LINKS: REQ-FW-041
    fn open(&mut self, m: &Message) {
        // the host uses its port again: its earlier stream is gone
        let same = |c: &Conn| c.stream.remote == m.src;
        if let Some(p) = self.conns.iter().find(|(_, c)| same(c)).map(|(p, _)| *p) {
            self.drop_stream(p);
        }
        if self.conns.len() >= MAX_STREAMS {
            self.drop_oldest();
        }
        let port = PORTS
            .filter(|p| *p != FIXED_PORT)
            .map(|p| DEVICE_NODE << 8 | u16::from(p))
            .find(|p| !self.conns.contains_key(p));
        let Some(local) = port else {
            return;
        };
        if let Some(stream) = Stream::accept(local, m) {
            self.conns.insert(
                local,
                Conn {
                    stream,
                    phase: Phase::Select,
                    buf: Vec::new(),
                    last_ms: self.now_ms,
                    touched: true,
                },
            );
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn drop_stream(&mut self, port: u16) {
        self.conns.remove(&port);
        if self.update == Some(port) {
            self.update = None;
            self.service.end_session();
        }
    }

    /// Make room: the stream without traffic for longest goes, never the update stream.
    // TRLC-LINKS: REQ-FW-041
    fn drop_oldest(&mut self) {
        let age = |c: &Conn| self.now_ms.wrapping_sub(c.last_ms);
        let oldest = self
            .conns
            .iter()
            .filter(|(p, _)| self.update != Some(**p))
            .max_by_key(|(_, c)| (!c.touched, age(c)))
            .map(|(p, _)| *p);
        if let Some(p) = oldest {
            self.abort_stream(p);
        }
    }

    /// Close a stream from this side, with a message to the host.
    // TRLC-LINKS: REQ-FW-041
    fn abort_stream(&mut self, port: u16) {
        if let Some(c) = self.conns.get_mut(&port) {
            c.stream.abort();
            self.out.extend(c.stream.pump());
        }
        self.drop_stream(port);
    }

    // TRLC-LINKS: REQ-FW-041
    fn run<S: PartStore>(&mut self, store: &mut S) {
        let ports: Vec<u16> = self.conns.keys().copied().collect();
        for p in ports {
            // a stream before it may have ended this one
            let Some(mut c) = self.conns.remove(&p) else {
                continue;
            };
            let got = core::mem::take(&mut c.stream.rxbuf);
            c.buf.extend_from_slice(&got);
            self.serve(store, (p, &mut c));
            if c.stream.txbuf.len() > MAX_HELD {
                c.stream.abort();
            }
            let m = c.stream.pump();
            self.out.extend(m);
            let live = c.stream.is_live();
            self.conns.insert(p, c);
            if !live {
                self.drop_stream(p);
            }
            if self.power_cut {
                self.conns.clear();
                return;
            }
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn serve<S: PartStore>(&mut self, store: &mut S, (port, c): (u16, &mut Conn)) {
        loop {
            let more = match c.phase {
                _ if self.reset => {
                    c.buf.clear();
                    false
                }
                Phase::Select | Phase::Handler => self.serve_frame(port, c),
                Phase::Raw => self.serve_raw(store, c),
                Phase::Done => {
                    c.buf.clear();
                    false
                }
            };
            if !more {
                return;
            }
        }
    }

    /// One selection-layer frame (phases Select and Handler); false when none is complete.
    // TRLC-LINKS: REQ-FW-041
    fn serve_frame(&mut self, port: u16, c: &mut Conn) -> bool {
        let (ty, n) = match parse_frame(&c.buf) {
            Frame::Whole(ty, n) => (ty, n),
            Frame::None => return false,
            Frame::TooLong => {
                c.buf.clear();
                c.stream.abort();
                return false;
            }
        };
        let body: Vec<u8> = c.buf.drain(..8 + n).skip(8).collect();
        match (c.phase, ty) {
            (Phase::Select, _) => self.select(port, c, &body),
            (_, 2) => c.stream.txbuf.extend(frame(2, 3, &body)),
            (_, 3) => c.stream.txbuf.extend(frame(3, 3, &[0xFF])),
            _ => {
                let echo: Vec<u8> = body.iter().take(2).copied().collect();
                c.stream.txbuf.extend(frame(0, 3, &echo));
                c.phase = Phase::Raw;
            }
        }
        true
    }

    /// The first frame of a stream selects its service. The update service has one stream: a second
    /// one is refused while the first is in use, and else takes its place.
    // TRLC-LINKS: REQ-FW-041
    fn select(&mut self, port: u16, c: &mut Conn, body: &[u8]) {
        if body.first() != Some(&SERVICE_UPDATE) || self.update_in_use() {
            c.phase = Phase::Done;
            c.stream.txbuf.extend_from_slice(&frame(3, 0, &[0xFF]));
            c.stream.want_close = true;
            return;
        }
        if let Some(old) = self.update {
            self.abort_stream(old);
        }
        self.update = Some(port);
        self.has_session = true;
        c.phase = Phase::Handler;
        self.service.new_session();
    }

    /// The update stream had traffic in the last [`TAKE_OVER_MS`].
    // TRLC-LINKS: REQ-FW-041
    fn update_in_use(&self) -> bool {
        self.update
            .and_then(|p| self.conns.get(&p))
            .is_some_and(|c| c.touched || self.now_ms.wrapping_sub(c.last_ms) < TAKE_OVER_MS)
    }

    /// The raw update service stream: everything buffered goes to the service (returns false:
    /// the connection waits for more).
    // TRLC-LINKS: REQ-FW-041
    fn serve_raw<S: PartStore>(&mut self, store: &mut S, c: &mut Conn) -> bool {
        let bytes = core::mem::take(&mut c.buf);
        let (reply, o) = self.service.feed(store, &bytes);
        c.stream.txbuf.extend_from_slice(&reply);
        if o.reset {
            self.reset = true;
        }
        if o.power_cut {
            self.power_cut = true;
        }
        if o.end || o.power_cut {
            self.update = None;
            c.phase = Phase::Done;
            c.stream.want_close = true;
        }
        false
    }

    /// Transfers ready on bulk IN.
    // TRLC-LINKS: REQ-FW-041
    pub fn transmit(&mut self) -> Vec<Vec<u8>> {
        if self.power_cut {
            return Vec::new();
        }
        for c in self.conns.values_mut() {
            let m = c.stream.pump();
            self.out.extend(m);
        }
        let m = core::mem::take(&mut self.out);
        pack(&m, BULK_IN)
    }
}

/// IN transfers held for the host (bounded). The stream window (the host's, 0x200 bytes)
/// bounds unacknowledged data, so a full outbox only means the host is not reading.
pub const IN_QUEUE: usize = 8;

/// The device's bulk IN queue: every message the pipe produces is kept in order until the host
/// reads it; none is ever replaced or dropped (so that the
/// client sees no gap in the sequence numbers). While the outbox is
/// [`Outbox::full`], the firmware takes no further OUT transfer (the M4 holds `PIPE_RX_DONE`,
/// the M0 leaves bulk OUT unarmed and the host sees NAKs), so the queue cannot grow past
/// [`IN_QUEUE`] plus the output of one OUT transfer.
#[derive(Debug, Default)]
pub struct Outbox {
    q: VecDeque<Vec<u8>>,
}

impl Outbox {
    // TRLC-LINKS: REQ-FW-041
    pub fn clear(&mut self) {
        self.q.clear();
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn front(&self) -> Option<&[u8]> {
        self.q.front().map(Vec::as_slice)
    }
    /// Take everything the pipe has ready to send.
    // TRLC-LINKS: REQ-FW-041
    pub fn collect(&mut self, dev: &mut Device) {
        self.q.extend(dev.transmit());
    }
    /// The next IN transfer, once the host can take one.
    // TRLC-LINKS: REQ-FW-041
    pub fn pop(&mut self) -> Option<Vec<u8>> {
        self.q.pop_front()
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn full(&self) -> bool {
        self.q.len() >= IN_QUEUE
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn len(&self) -> usize {
        self.q.len()
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }
}
