//! The device pipe (spec 08 §6) driven by the SDK's hxupdate client over bulk transfers: the
//! same session the maker's update program runs, end to end, must leave the package's bytes stored.
mod common;
use common::pkg;
use hxupdate::client::{self, Access, HostRecords, Log, Options, Session, SessionOpts};
use hxupdate::transport::{Target, Transport, TransportError};
use ohfw_update::pipe::{self, Device};
use ohfw_update::store::{Partition, RamStore, SECTOR};
use std::collections::VecDeque;

fn parts() -> Vec<Partition> {
    (0..16)
        .map(|r| {
            let p = hxpkg::partition::for_record(r).unwrap();
            Partition {
                record: r,
                header_lba: p.header_lba,
                capacity: p.capacity,
            }
        })
        .collect()
}

fn install(s: &mut RamStore, p: &hxpkg::Package) {
    for r in p.archive.records.iter() {
        let part = hxpkg::partition::for_record(r.index).unwrap();
        s.poke(part.header_lba * SECTOR, &r.partition_bytes());
    }
}

struct Wire {
    dev: Device,
    store: RamStore,
    inbox: VecDeque<Vec<u8>>,
    max_in: usize,
}

impl Transport for Wire {
    fn target(&self) -> Target {
        Target::Model
    }
    fn send(&mut self, t: &[u8]) -> Result<(), TransportError> {
        if self.dev.power_cut {
            return Err(TransportError::Disconnected);
        }
        assert!(t.len() <= pipe::BULK_HS);
        self.dev.receive(&mut self.store, t);
        Ok(())
    }
    fn recv(&mut self) -> Result<Option<Vec<u8>>, TransportError> {
        if self.inbox.is_empty() {
            self.inbox.extend(self.dev.transmit());
        }
        let r = self.inbox.pop_front();
        if let Some(t) = &r {
            self.max_in = self.max_in.max(t.len());
        }
        Ok(r)
    }
}

#[test]
// TRLC-LINKS: REQ-FW-041
fn reference_client_updates_through_the_pipe() {
    update_through_the_pipe(hxupdate::proto::Guesses {
        service_port: pipe::SERVICE_PORT,
        ..hxupdate::proto::Guesses::default()
    });
}

/// The same session with a fixed host port 0x1001, type 1 selection frames, open flags 0x21 and
/// acknowledgement base 0x1000 (spec 08 §6.2, §7.2).
#[test]
// TRLC-LINKS: REQ-FW-041
fn node_qualified_service_port_updates_through_the_pipe() {
    let mut g = hxupdate::proto::Guesses {
        service_port: 0x03EF,
        client_port: Some(0x1001),
        select_type: 1,
        handler_body: vec![0, 0],
        ..hxupdate::proto::Guesses::default()
    };
    g.stream.open_flags = 0x21;
    g.stream.ack_base = 0x1000;
    update_through_the_pipe(g);
}

#[test]
// TRLC-LINKS: REQ-FW-041
fn opens_towards_other_nodes_or_ports_or_from_other_nodes_are_not_answered() {
    use pipe::{Message, T_OPEN};
    for (src, dst) in [
        (0x1001, 0x00EF),
        (0x1001, 0x01EF),
        (0x1001, 0x10EF),
        (0x1001, 0x03F0),
        (0x1001, 0x03ED),
        (0x0180, 0x03EF),
        (0x0001, 0x03EF),
    ] {
        let mut store = RamStore::new(parts());
        let mut d = Device::new();
        let mut body = (0x200u32 << 16).to_le_bytes().to_vec();
        body.extend_from_slice(&((1u32 << 24) | (1 << 8)).to_le_bytes());
        body.extend_from_slice(&0x100u32.to_le_bytes());
        let mut t = Vec::new();
        Message::new(T_OPEN, (src, dst), body).encode(&mut t);
        d.receive(&mut store, &t);
        assert!(
            d.transmit().is_empty(),
            "open {src:#06x} -> {dst:#06x} answered"
        );
    }
}

fn update_through_the_pipe(g: hxupdate::proto::Guesses) {
    let (old, new) = (pkg(0x0001_0000), pkg(0x0002_0000));
    let mut store = RamStore::new(parts());
    install(&mut store, &old);
    let mut w = Wire {
        dev: Device::new(),
        store,
        inbox: VecDeque::new(),
        max_in: 0,
    };
    let res = (|| {
        let mut s = Session::connect(
            &mut w,
            g,
            SessionOpts {
                access: Access::ReadWrite,
                log: Log::default(),
            },
        )?;
        client::update(
            &mut s,
            &new,
            &Options {
                end: true,
                host: HostRecords::Write,
                ..Options::default()
            },
        )
    })();
    res.expect("update through the pipe");
    assert!(w.dev.reset, "cmd 10 asks for the chip reset");
    assert!(w.max_in < pipe::BULK_HS);
    for r in new.archive.records.iter() {
        let p = hxpkg::partition::for_record(r.index).unwrap();
        let b = r.partition_bytes();
        assert_eq!(
            w.store.peek(p.header_lba * SECTOR, b.len()),
            &b[..],
            "record {} stored",
            r.index
        );
    }
}

#[test]
// TRLC-LINKS: REQ-FW-041
fn another_service_is_refused_and_the_stream_closed() {
    use pipe::{Message, T_OPEN, T_SEGMENT};
    let mut store = RamStore::new(parts());
    let mut d = Device::new();
    // open: W = window 0x200, S = flags open, seq 1, ack 0x100
    let mut body = (0x200u32 << 16).to_le_bytes().to_vec();
    body.extend_from_slice(&((1u32 << 24) | (1 << 8)).to_le_bytes());
    body.extend_from_slice(&0x100u32.to_le_bytes());
    let mut t = Vec::new();
    Message::new(T_OPEN, (0x1080, pipe::SERVICE_PORT), body).encode(&mut t);
    d.receive(&mut store, &t);
    let (m, bad) = pipe::split(&d.transmit().concat());
    assert!(!bad);
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].mtype, m[0].dst), (T_OPEN, 0x1080));
    let port = m[0].src;
    // select service 2 (not served here)
    let mut seg = ((0x0Cu32 << 24) | (2 << 8)).to_le_bytes().to_vec();
    seg.extend_from_slice(&0x100u32.to_le_bytes());
    seg.extend_from_slice(&[0, 0, 0, 0, 1, 0, 0, 0, 2]);
    let mut t = Vec::new();
    Message::new(T_SEGMENT, (0x1080, port), seg).encode(&mut t);
    d.receive(&mut store, &t);
    let (m, _) = pipe::split(&d.transmit().concat());
    let data: Vec<u8> = m.iter().flat_map(|x| x.body[8..].to_vec()).collect();
    assert_eq!(
        &data[..],
        &[3, 0, 0, 0, 1, 0, 0, 0, 0xFF],
        "type 3 frame with FF"
    );
}

/// The host side of [`a_host_that_stops_reading_sees_no_gap`]: the device, its store and IN
/// queue, and the host's stream state.
struct SlowHost {
    d: Device,
    store: RamStore,
    ob: pipe::Outbox,
    port: u16,
    seq: u8,
}

const SLOW_HOST: u16 = 0x1081;

fn le_word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

/// A selection-layer frame of type `ty`.
fn select_frame(ty: u16, body: &[u8]) -> Vec<u8> {
    let mut o = ty.to_le_bytes().to_vec();
    o.extend_from_slice(&0u16.to_le_bytes());
    o.extend_from_slice(&(body.len() as u32).to_le_bytes());
    o.extend_from_slice(body);
    o
}

impl SlowHost {
    /// Open the service stream (window 0x200); the host and the device's first sequence number.
    fn open(store: RamStore) -> (Self, u8) {
        use pipe::{Message, F_OPEN, T_OPEN};
        let mut d = Device::new();
        let mut store = store;
        let mut ob = pipe::Outbox::default();
        let mut body = (0x200u32 << 16).to_le_bytes().to_vec();
        body.extend_from_slice(&(((F_OPEN as u32) << 24) | (1 << 8)).to_le_bytes());
        body.extend_from_slice(&0x100u32.to_le_bytes());
        let mut t = Vec::new();
        Message::new(T_OPEN, (SLOW_HOST, pipe::SERVICE_PORT), body).encode(&mut t);
        d.receive(&mut store, &t);
        ob.collect(&mut d);
        let first = ob.pop().unwrap();
        let (m, _) = pipe::split(&first);
        let h = SlowHost {
            d,
            store,
            ob,
            port: m[0].src,
            seq: 2,
        };
        (h, m[0].body[5])
    }

    /// A data segment acknowledging `received` bytes.
    fn seg(&mut self, data: &[u8], received: u32) -> Vec<u8> {
        use pipe::{Message, F_ACK, F_DATA, T_SEGMENT};
        let mut b = (((F_DATA | F_ACK) as u32) << 24 | (self.seq as u32) << 8)
            .to_le_bytes()
            .to_vec();
        b.extend_from_slice(&(0x100 + received).to_le_bytes());
        b.extend_from_slice(data);
        self.seq = self.seq.wrapping_add(1);
        let mut t = Vec::new();
        Message::new(T_SEGMENT, (SLOW_HOST, self.port), b).encode(&mut t);
        t
    }

    fn send(&mut self, data: &[u8], received: u32) {
        let t = self.seg(data, received);
        self.d.receive(&mut self.store, &t);
    }

    /// The host stops reading IN: 40 hello requests, sent only while the device takes OUT.
    /// (requests queued, OUT transfers stalled)
    fn stop_reading(&mut self) -> (usize, usize) {
        let hello = hxupdate::proto::Request::Hello.encode();
        let (mut queued, mut stalled) = (0, 0);
        for _ in 0..40 {
            self.ob.collect(&mut self.d);
            if self.ob.full() {
                stalled += 1; // NAK: the host's OUT transfer waits
                continue;
            }
            self.send(&hello, 0);
            queued += 1;
        }
        (queued, stalled)
    }

    /// The host reads again: every device message in sequence (after `last`); the data.
    fn read_all(&mut self, mut last: u8) -> Vec<u8> {
        let mut data = Vec::new();
        for _ in 0..10_000 {
            if let Some(t) = self.ob.pop() {
                take_in(&t, &mut last, &mut data);
                continue;
            }
            // acknowledge what we have, so the device sends the rest of its data
            self.send(&[], data.len() as u32);
            self.ob.collect(&mut self.d);
            if self.ob.is_empty() {
                break;
            }
        }
        data
    }
}

/// One IN transfer: no sequence gap after `last`; data appended to `data`.
fn take_in(t: &[u8], last: &mut u8, data: &mut Vec<u8>) {
    for x in pipe::split(t).0 {
        let s0 = le_word(&x.body, 0);
        let sq = (s0 >> 8) as u8;
        assert_eq!(sq, last.wrapping_add(1), "sequence gap after {last}");
        *last = sq;
        if s0 >> 24 & pipe::F_DATA as u32 != 0 {
            data.extend_from_slice(&x.body[8..]);
        }
    }
}

/// A host that stops reading bulk IN for a while: the device keeps every message (no
/// overwritten acknowledgement, no sequence gap), stalls OUT while its outbox is full, and
/// every reply arrives once the host reads again.
#[test]
// TRLC-LINKS: REQ-FW-041
fn a_host_that_stops_reading_sees_no_gap() {
    let mut store = RamStore::new(parts());
    install(&mut store, &pkg(0x0001_0000));
    let (mut h, last) = SlowHost::open(store);
    // select + handler frame (the device answers the handler frame)
    for f in [select_frame(0, &[3]), select_frame(0, &[0x48, 0x58, 0, 0])] {
        h.send(&f, 0);
    }
    let (queued, stalled) = h.stop_reading();
    h.ob.collect(&mut h.d);
    assert!(stalled > 0, "the outbox filled and OUT stalled");
    assert!(
        h.ob.len() <= pipe::IN_QUEUE + 2,
        "outbox stays bounded: {}",
        h.ob.len()
    );
    let data = h.read_all(last);
    // handler echo frame (8 + 2 bytes) then one hello reply per request the device took
    let hello_reply = data.len() - 10;
    assert!(
        queued > 0 && hello_reply > 0 && hello_reply % queued == 0,
        "{} bytes for {queued} hellos",
        hello_reply
    );
}

/// The raw pipe without the client: opens and segments by hand.
struct Raw {
    d: Device,
    store: RamStore,
}

/// A stream of [`Raw`]: its host port, device port and last sequence number.
#[derive(Clone, Copy)]
struct Line {
    host: u16,
    dev: u16,
    seq: u8,
}

impl Raw {
    fn new() -> Self {
        let mut store = RamStore::new(parts());
        install(&mut store, &pkg(0x0001_0000));
        Raw {
            d: Device::new(),
            store,
        }
    }

    fn put(&mut self, m: pipe::Message) -> Vec<pipe::Message> {
        let mut t = Vec::new();
        m.encode(&mut t);
        self.d.receive(&mut self.store, &t);
        pipe::split(&self.d.transmit().concat()).0
    }

    fn open(&mut self, host: u16) -> Option<Line> {
        use pipe::{Message, F_OPEN, T_OPEN};
        let mut body = (0x200u32 << 16).to_le_bytes().to_vec();
        body.extend((((F_OPEN as u32) << 24) | (1 << 8)).to_le_bytes());
        body.extend(0x100u32.to_le_bytes());
        let out = self.put(Message::new(T_OPEN, (host, pipe::SERVICE_PORT), body));
        let m = out.iter().find(|m| m.mtype == T_OPEN)?;
        assert_eq!(m.dst, host);
        Some(Line {
            host,
            dev: m.src,
            seq: 1,
        })
    }

    /// Send `data` (no acknowledgement); the data that come back on this stream, and whether the
    /// device closed or aborted it.
    fn send(&mut self, l: &mut Line, flags: u8, data: &[u8]) -> (Vec<u8>, bool) {
        use pipe::{Message, F_CLOSE, T_SEGMENT};
        l.seq = l.seq.wrapping_add(1);
        let mut b = (((flags as u32) << 24) | (l.seq as u32) << 8)
            .to_le_bytes()
            .to_vec();
        b.extend(0x100u32.to_le_bytes());
        b.extend(data);
        let out = self.put(Message::new(T_SEGMENT, (l.host, l.dev), b));
        let mine = || out.iter().filter(|m| m.dst == l.host);
        let closed = mine().any(|m| m.body[3] & F_CLOSE != 0);
        (mine().flat_map(|m| m.body[8..].to_vec()).collect(), closed)
    }

    fn data(&mut self, l: &mut Line, data: &[u8]) -> (Vec<u8>, bool) {
        self.send(l, pipe::F_DATA, data)
    }

    /// Select the update service; false when it is refused.
    fn select(&mut self, l: &mut Line) -> bool {
        let refused = select_frame(3, &[0xFF]);
        let (r, _) = self.data(l, &select_frame(0, &[3]));
        if r == refused {
            return false;
        }
        let (r, _) = self.data(l, &select_frame(0, &[0, 0]));
        assert_eq!(r.len(), 10);
        true
    }

    fn ask(&mut self, l: &mut Line, q: hxupdate::proto::Request) -> (Vec<u8>, bool) {
        self.data(l, &q.encode())
    }
}

/// 200 streams one after the other, closed or just left: each gets a port, the lowest free one,
/// never a fixed one, and the device never has more than [`pipe::MAX_STREAMS`].
#[test]
// TRLC-LINKS: REQ-FW-041
fn ports_are_used_again_and_streams_are_capped() {
    let mut r = Raw::new();
    for i in 0..200u16 {
        let l = r.open(0x1001).expect("answered");
        assert_eq!(l.dev, 0x0380, "stream {i} from the same host port");
    }
    for i in 0..200u16 {
        let mut l = r.open(0x1002 + i).expect("answered");
        assert!((0x0380..=0x03EE).contains(&l.dev) && l.dev != 0x03ED);
        if i % 3 == 0 {
            r.send(&mut l, pipe::F_CLOSE, &[]);
        }
        assert!(r.d.streams() <= pipe::MAX_STREAMS);
        r.d.set_time(u32::from(i));
    }
}

/// Many idle streams do not push out the one that has the update service.
#[test]
// TRLC-LINKS: REQ-FW-041
fn the_update_stream_is_not_evicted() {
    use hxupdate::proto::Request as Q;
    let mut r = Raw::new();
    let mut l = r.open(0x1001).unwrap();
    assert!(r.select(&mut l));
    for i in 0..20u16 {
        r.d.set_time(1000 * u32::from(i));
        r.open(0x1010 + i).expect("answered");
    }
    assert_eq!(r.ask(&mut l, Q::Begin), (vec![0; 4], false));
}

/// A second update stream is refused while the first is in use and cannot disturb it; when the
/// first has been silent for some time, the second takes over.
#[test]
// TRLC-LINKS: REQ-FW-041, REQ-FW-042
fn one_update_stream_at_a_time() {
    use hxupdate::proto::{chunks, Request as Q};
    let p = pkg(0x0002_0000);
    let rec = p.archive.records.iter().find(|r| r.index == 2).unwrap();
    let mut r = Raw::new();
    let mut a = r.open(0x1001).unwrap();
    assert!(r.select(&mut a));
    r.ask(&mut a, Q::Begin);
    r.ask(
        &mut a,
        Q::Select(hxupdate::proto::Descriptor::from_record(rec)),
    );
    r.ask(&mut a, Q::Open);
    let cs: Vec<Vec<u8>> = chunks(rec, 4096).iter().map(Q::encode).collect();
    let bytes = cs.concat();
    let (first, rest) = bytes.split_at(100);
    r.data(&mut a, first);
    r.d.set_time(100);
    r.d.set_time(pipe::TAKE_OVER_MS + 99);
    let mut b = r.open(0x1002).unwrap();
    assert!(!r.select(&mut b), "the first is in use");
    let mut status = Vec::new();
    for part in rest.chunks(200) {
        status.extend(r.data(&mut a, part).0);
    }
    assert_eq!(status, [0; 8], "the first stream's chunk is whole");
    let now = 2 * pipe::TAKE_OVER_MS;
    r.d.set_time(now);
    // handling the last request may itself have taken long: that is no silence
    let mut b = r.open(0x1003).unwrap();
    assert!(!r.select(&mut b));
    r.d.set_time(now + pipe::TAKE_OVER_MS);
    let mut b = r.open(0x1004).unwrap();
    assert!(r.select(&mut b), "takes over");
    assert_eq!(r.data(&mut a, &[1]), (vec![], false), "the first is gone");
    assert_eq!(
        r.ask(&mut b, Q::Finish).0,
        [0; 4],
        "the partition state stays"
    );
}

/// A segment for a port that was used again does not reach the new stream.
#[test]
// TRLC-LINKS: REQ-FW-041
fn a_late_message_does_not_reach_the_next_stream() {
    let mut r = Raw::new();
    let mut a = r.open(0x1001).unwrap();
    r.send(&mut a, pipe::F_CLOSE, &[]);
    let mut b = r.open(0x1002).unwrap();
    assert_eq!(a.dev, b.dev);
    r.data(&mut a, &[9; 20]);
    assert!(r.select(&mut b));
}

/// A frame longer than the service takes ends the stream at once, before its body is collected.
#[test]
// TRLC-LINKS: REQ-FW-041
fn a_too_long_frame_ends_the_stream() {
    let mut r = Raw::new();
    let mut l = r.open(0x1001).unwrap();
    let mut long = vec![0, 0, 0, 0];
    long.extend(0x41u32.to_le_bytes());
    assert_eq!(r.data(&mut l, &long), (vec![], true));
    assert_eq!(r.d.streams(), 0);
    let mut l = r.open(0x1001).unwrap();
    let mut body = vec![0; 0x40];
    body[0] = 3;
    assert_eq!(r.data(&mut l, &select_frame(0, &body)), (vec![], false));
}

/// Echo frames come back as type 2 (spec 08 §6.3).
#[test]
// TRLC-LINKS: REQ-FW-041
fn an_echo_frame_is_returned_as_one() {
    let mut r = Raw::new();
    let mut l = r.open(0x1001).unwrap();
    r.data(&mut l, &select_frame(0, &[3]));
    let mut want = select_frame(2, b"abc");
    want[2] = 3; // the stream's service
    assert_eq!(r.data(&mut l, &select_frame(2, b"abc")).0, want);
}

/// A host that sends requests and never acknowledges the replies cannot fill the memory.
#[test]
// TRLC-LINKS: REQ-FW-041
fn unread_replies_are_bounded() {
    let mut r = Raw::new();
    let mut l = r.open(0x1001).unwrap();
    assert!(r.select(&mut l));
    let many = hxupdate::proto::Request::Info.encode().repeat(60);
    let ended = (0..10).any(|_| r.data(&mut l, &many).1);
    assert!(ended);
    assert_eq!(r.d.streams(), 0);
}

/// Requests after an accepted cmd 10 are not taken: the unit is about to reset.
#[test]
// TRLC-LINKS: REQ-FW-041, REQ-FW-042
fn nothing_is_taken_after_the_end() {
    use hxupdate::proto::Request as Q;
    let mut r = Raw::new();
    let mut l = r.open(0x1001).unwrap();
    assert!(r.select(&mut l));
    r.ask(&mut l, Q::Begin);
    assert_eq!(r.ask(&mut l, Q::End { flag: 0, extra: 0 }).0, [0; 12]);
    assert!(r.d.reset);
    let p = pkg(0x0002_0000);
    let rec = p.archive.records.iter().find(|r| r.index == 2).unwrap();
    let sel = Q::Select(hxupdate::proto::Descriptor::from_record(rec));
    let mut m = r.open(0x1002).unwrap();
    for l in [&mut l, &mut m] {
        for q in [Q::Begin, sel.clone(), Q::Open] {
            assert_eq!(r.ask(l, q).0, []);
        }
    }
    assert!(r.store.writes.is_empty());
}

/// Full speed: a transfer arrives in 64-byte packets, and one that fills its last packet has no
/// short packet after it.
#[test]
// TRLC-LINKS: REQ-FW-041
fn a_transfer_in_full_speed_packets() {
    let hello = hxupdate::proto::Request::Hello.encode();
    for n in 1..=64usize {
        let mut r = Raw::new();
        let mut l = r.open(0x1001).unwrap();
        assert!(r.select(&mut l));
        l.seq += 1;
        let mut b = (((pipe::F_DATA as u32) << 24) | (l.seq as u32) << 8)
            .to_le_bytes()
            .to_vec();
        b.extend(0x100u32.to_le_bytes());
        b.extend(hello.repeat(n));
        let mut t = Vec::new();
        pipe::Message::new(pipe::T_SEGMENT, (l.host, l.dev), b).encode(&mut t);
        for p in t.chunks(64) {
            r.d.receive_part(&mut r.store, p, p.len() == 64);
        }
        let got: usize = pipe::split(&r.d.transmit().concat())
            .0
            .iter()
            .map(|m| m.body.len() - 8)
            .sum();
        assert_eq!(got, 4 * n, "{n} requests in {} bytes", t.len());
    }
}

/// Small messages are packed into transfers that never fill the last packet: a full one would need
/// a zero-length packet for the computer to see its end.
#[test]
// TRLC-LINKS: REQ-FW-041
fn packed_transfers_end_short() {
    let ack = pipe::Message::new(pipe::T_SEGMENT, (1, 2), vec![0; 8]);
    let t = pipe::pack(&vec![ack; 100], pipe::BULK_IN);
    assert!(t.iter().all(|t| t.len() < pipe::BULK_HS));
    let mut r = Raw::new();
    let l = r.open(0x1001).unwrap();
    for i in 0..100u8 {
        let mut b = (((pipe::F_DATA as u32) << 24) | u32::from(l.seq + 1 + i) << 8)
            .to_le_bytes()
            .to_vec();
        b.extend(0x100u32.to_le_bytes());
        b.extend(
            [[0, 0, 0, 0, 1, 0, 0, 0, 2].as_slice(), &[0]].concat()[usize::from(i > 0) * 9..]
                .iter(),
        );
        let mut t = Vec::new();
        pipe::Message::new(pipe::T_SEGMENT, (l.host, l.dev), b).encode(&mut t);
        r.d.receive(&mut r.store, &t);
    }
    let t = r.d.transmit();
    assert!(t.len() > 1 && t.iter().all(|t| t.len() < pipe::BULK_HS));
}

/// Programs that open a stream and end without closing it, one after the other on one USB connection:
/// each is answered, from a port of the unit's range.
#[test]
// TRLC-LINKS: REQ-FW-041
fn the_ports_never_run_out() {
    let mut r = Raw::new();
    for n in 0..300u16 {
        let l = r.open(0x1001 + n % 200).expect("an answer");
        assert!(
            (0x80..=0xEE).contains(&(l.dev & 0xFF)),
            "open {n}: {:#x}",
            l.dev
        );
    }
}
