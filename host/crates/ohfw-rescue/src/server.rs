// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The service between the shared block and the card: update service and diagnostics on one
//! message pipe, USB generations, and the end of a session (docs/rescue-image.md §3, §5, §7).
use crate::diag::{Op, Status};
use crate::exit::LAST_REPLY_MS;
use crate::link::{Link, TRANSFER_MAX};
use crate::policy::RULES;
use crate::port::DiagPort;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use ohfw_update::pipe::{Device, IN_QUEUE};
use ohfw_update::{PartStore, Service};

/// The M4 program's heap: local SRAM bank 2 behind the loader's hand-over area, up to the part
/// that a reset keeps. tests/heap.rs shows that it is enough.
pub const HEAP_AT: core::ops::Range<usize> = 0x1008_0280..0x1009_0000;

/// The unit around the service.
pub trait Unit {
    type Store: PartStore;
    /// A turn begins: the time that failures of the card may take starts again.
    // TRLC-LINKS: REQ-FW-041
    fn begin(&mut self) {}
    fn store(&mut self) -> &mut Self::Store;
    /// Copy the start of the receive buffer.
    fn take(&mut self, to: &mut [u8]);
    /// Fill the send buffer.
    fn put(&mut self, transfer: &[u8]);
    /// Do a diagnostics request; `out` takes the payload, a whole number of words.
    fn answer(&mut self, op: Op, service: &mut Service, out: &mut Vec<u8>) -> Status;
}

#[derive(Debug)]
pub struct Server {
    pub dev: Device,
    diag: DiagPort,
    /// Transfers for the computer, in order.
    out: VecDeque<Vec<u8>>,
    generation: u32,
    accepted: bool,
    transfers: u32,
    /// When command 10 was accepted.
    ended_at: Option<u32>,
}

impl Server {
    // TRLC-LINKS: REQ-FW-041, REQ-FW-043, REQ-FW-044
    pub fn new() -> Self {
        let mut dev = Device::new();
        dev.service = Service::with_policy(RULES);
        Self {
            dev,
            diag: DiagPort::default(),
            out: VecDeque::new(),
            generation: 0,
            accepted: false,
            transfers: 0,
            ended_at: None,
        }
    }

    /// Whether a stream was ever accepted, on either port.
    // TRLC-LINKS: REQ-FW-040
    pub fn accepted(&self) -> bool {
        self.accepted
    }

    /// Transfers so far, both ways.
    // TRLC-LINKS: REQ-FW-040
    pub fn transfers(&self) -> u32 {
        self.transfers
    }

    /// Take at most one packet, do at most one diagnostics request, send at most one transfer.
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: FLOW-FW-UPDATE
    pub fn turn<U: Unit>(&mut self, link: &Link, unit: &mut U, now: u32) {
        unit.begin();
        self.dev.set_time(now);
        let generation = link.generation();
        if generation != self.generation {
            self.generation = generation;
            self.dev.usb_reset();
            self.diag.usb_reset();
            self.out.clear();
        }
        if self.out.len() < IN_QUEUE {
            self.receive(link, unit);
        }
        self.diagnostics(unit);
        self.out.extend(self.dev.transmit());
        self.out.extend(self.diag.transmit());
        self.accepted |= self.dev.streams() > 0 || self.diag.accepted();
        if link.may_send() {
            if let Some(t) = self.out.pop_front() {
                unit.put(&t);
                link.send(t.len(), self.generation);
                self.transfers = self.transfers.wrapping_add(1);
            }
        }
        if self.dev.reset && self.ended_at.is_none() {
            self.ended_at = Some(now);
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn receive<U: Unit>(&mut self, link: &Link, unit: &mut U) {
        let Some(p) = link.received() else { return };
        if link.generation() != self.generation {
            return; // of a connection that `turn` has not seen yet: it stays for the next turn
        }
        let mut buf = [0; TRANSFER_MAX];
        let packet = buf.get_mut(..p.len).unwrap_or_default();
        unit.take(packet);
        link.release_received();
        self.transfers = self.transfers.wrapping_add(1);
        let rest = self.diag.receive(packet, p.more);
        if !rest.is_empty() {
            self.dev.receive(unit.store(), &rest);
        }
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    fn diagnostics<U: Unit>(&mut self, unit: &mut U) {
        let Some(r) = self.diag.request() else { return };
        let service = &mut self.dev.service;
        let mut out = Vec::new();
        let status = match r.check((service.st.opened, service.must_stay())) {
            Ok(Op::Unlock) => {
                service.unlock();
                Status::Ok
            }
            Ok(op) => unit.answer(op, service, &mut out),
            Err(s) => s,
        };
        self.diag.reply(&r, status, &out);
    }

    /// Command 10 was accepted, and its reply has left or did not leave in time.
    // TRLC-LINKS: REQ-FW-041
    pub fn ended(&self, link: &Link, now: u32) -> bool {
        let Some(at) = self.ended_at else {
            return false;
        };
        let sent = self.dev.drained() && self.out.is_empty() && link.may_send();
        sent || now.wrapping_sub(at) >= LAST_REPLY_MS
    }
}

impl Default for Server {
    // TRLC-LINKS: REQ-FW-041
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diag::{Request, PORT, REPLY_HEAD, UNLOCK_WORD};
    use crate::link::Packet;
    use crate::policy::testing::Hosts;
    use ohfw_update::pipe::{
        pack, split, Message, F_ACK, F_DATA, F_OPEN, SERVICE_PORT, SERVICE_UPDATE, T_OPEN,
        T_SEGMENT,
    };
    use ohfw_update::store::{Partition, RamStore};

    struct Pc {
        store: RamStore,
        rx: Vec<u8>,
        tx: Vec<u8>,
        ops: Vec<Op>,
    }

    impl Unit for Pc {
        type Store = RamStore;
        fn store(&mut self) -> &mut RamStore {
            &mut self.store
        }
        fn take(&mut self, to: &mut [u8]) {
            to.copy_from_slice(&self.rx[..to.len()]);
        }
        fn put(&mut self, t: &[u8]) {
            self.tx = t.to_vec();
        }
        fn answer(&mut self, op: Op, _: &mut Service, out: &mut Vec<u8>) -> Status {
            self.ops.push(op);
            out.extend_from_slice(&[7; 32]);
            Status::Ok
        }
    }

    /// The computer's end of one stream.
    struct Client {
        host: u16,
        unit: u16,
        seq: u8,
        got: u32,
    }

    struct Bench {
        link: Link,
        server: Server,
        pc: Pc,
        now: u32,
    }

    impl Bench {
        fn new() -> Self {
            let link = Link::default();
            link.reset(204_000_000);
            let parts = (0..16)
                .map(|record| Partition {
                    record,
                    header_lba: u64::from(record) * 16,
                    capacity: 8,
                })
                .collect();
            Bench {
                link,
                server: Server::new(),
                pc: Pc {
                    store: RamStore::new(parts),
                    rx: Vec::new(),
                    tx: Vec::new(),
                    ops: Vec::new(),
                },
                now: 0,
            }
        }

        fn deliver(&mut self, bytes: &[u8], more: bool) {
            assert!(self.link.may_receive());
            self.pc.rx = bytes.to_vec();
            self.link.deliver(Packet {
                len: bytes.len(),
                more,
            });
        }

        /// Messages that come back until nothing is left.
        fn collect(&mut self) -> Vec<Message> {
            let mut got = Vec::new();
            for _ in 0..20 {
                self.now += 1;
                self.server.turn(&self.link, &mut self.pc, self.now);
                if let Some(n) = self.link.to_send() {
                    assert_eq!(n, self.pc.tx.len());
                    got.extend(split(&self.pc.tx).0);
                    self.link.sent();
                }
            }
            got
        }

        fn send(&mut self, m: Message) -> Vec<Message> {
            for t in pack(&[m], 512) {
                self.deliver(&t, false);
            }
            self.collect()
        }

        fn open(&mut self, host: u16, port: u16) -> Client {
            let mut body = 0x0200_0000u32.to_le_bytes().to_vec();
            body.extend((u32::from(F_OPEN) << 24 | 1 << 8).to_le_bytes());
            body.extend([0; 4]);
            let got = self.send(Message::new(T_OPEN, (host, port), body));
            assert_eq!(got.len(), 1, "{got:?}");
            assert_eq!(got[0].dst, host);
            Client {
                host,
                unit: got[0].src,
                seq: 1,
                got: 0,
            }
        }

        /// Send stream bytes; the stream bytes that come back.
        fn ask(&mut self, c: &mut Client, data: &[u8]) -> Vec<u8> {
            c.seq += 1;
            let flags = u32::from(F_DATA | F_ACK) << 24 | u32::from(c.seq) << 8;
            let mut body = flags.to_le_bytes().to_vec();
            body.extend(c.got.to_le_bytes());
            body.extend(data);
            let got = self.send(Message::new(T_SEGMENT, (c.host, c.unit), body));
            let bytes: Vec<u8> = got
                .iter()
                .filter(|m| m.src == c.unit)
                .flat_map(|m| m.body[8..].to_vec())
                .collect();
            c.got += bytes.len() as u32;
            bytes
        }

        fn update(&mut self, host: u16) -> Client {
            let mut c = self.open(host, SERVICE_PORT);
            self.ask(&mut c, &[0, 0, 0, 0, 1, 0, 0, 0, SERVICE_UPDATE]);
            self.ask(&mut c, &[0, 0, 0, 0, 2, 0, 0, 0, 1, 1]);
            c
        }
    }

    /// Commands 1, 2 and 10 of spec 08 §7.4.
    const HELLO: [u8; 4] = [0xAA, 0, 0, 1];
    const BEGIN: [u8; 4] = [0xAA, 0, 0, 2];
    const END: [u8; 8] = [0xAA, 0, 0, 10, 0, 0, 0, 0];

    fn request(op: u32, a: u32) -> [u8; 20] {
        let r = Request {
            op,
            seq: 9,
            args: [a, 0, 0],
        };
        r.to_bytes()
    }

    fn status(reply: &[u8]) -> u32 {
        crate::word(reply, 8).unwrap()
    }

    // TRLC-LINKS: REQ-FW-040, REQ-FW-041
    #[test]
    fn diagnostics_beside_the_update_service() {
        let mut b = Bench::new();
        assert!(!b.server.accepted());
        let mut d = b.open(0x1021, PORT);
        assert_eq!(d.unit, PORT);
        assert!(b.server.accepted());
        let r = b.ask(&mut d, &request(1, 0));
        assert_eq!(r.len(), REPLY_HEAD + 32);
        assert_eq!((status(&r), &b.pc.ops[..]), (0, &[Op::Hello][..]));
        let mut u = b.update(0x1022);
        assert_ne!(u.unit, PORT);
        assert!(!b.ask(&mut u, &HELLO).is_empty(), "hello");
        let r = b.ask(&mut d, &request(77, 0));
        assert_eq!((r.len(), status(&r)), (REPLY_HEAD, 1));
        b.server.dev.service.st.opened = true;
        let r = b.ask(&mut d, &request(1, 0));
        assert_eq!(status(&r), Status::Busy as u32);
        assert_eq!(b.pc.ops.len(), 1);
    }

    /// Record 0 is closed again but known not to be good: nothing is read that might hang.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    #[test]
    fn no_read_outside_the_card_while_record_0_is_not_good() {
        use ohfw_update::store::CopyState::{Invalid, Unreadable, Valid};
        let mut b = Bench::new();
        let mut d = b.open(0x1021, PORT);
        for (state, loader) in [
            (None, Status::Ok),
            (Some(Valid), Status::Ok),
            (Some(Invalid), Status::Busy),
            (Some(Unreadable), Status::Busy),
        ] {
            b.server.dev.service.st.record0 = state;
            assert_eq!(status(&b.ask(&mut d, &request(8, 0))), loader as u32);
            for op in [1, 3, 6] {
                assert_eq!(status(&b.ask(&mut d, &request(op, 0))), 0);
            }
        }
    }

    /// Full speed: a request in 64-byte packets, beside whole transfers.
    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn messages_in_pieces() {
        let mut b = Bench::new();
        let mut body = 0x0200_0000u32.to_le_bytes().to_vec();
        body.extend((u32::from(F_OPEN) << 24 | 1 << 8).to_le_bytes());
        body.extend([0; 4]);
        body.extend(request(2, 0));
        body.extend(request(3, 0));
        body.extend(request(5, 0));
        let mut wire = Vec::new();
        Message::new(T_OPEN, (0x1021, PORT), body).encode(&mut wire);
        assert!(wire.len() > 64 && wire.len() < 128);
        b.deliver(&wire[..64], true);
        assert!(b.collect().is_empty());
        b.deliver(&wire[64..], false);
        assert!(!b.collect().is_empty());
        assert_eq!(b.pc.ops, [Op::Entry(0), Op::Headers, Op::Card]);
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    #[test]
    fn usb_reset_ends_streams_and_the_unlock() {
        use ohfw_update::service::refusal::{NONE, UNREADABLE};
        let mut hosts = Hosts::unreadable();
        let mut b = Bench::new();
        let mut d = b.open(0x1021, PORT);
        assert_eq!(status(&b.ask(&mut d, &request(9, UNLOCK_WORD))), 0);
        b.update(0x1022);
        assert_eq!(b.server.dev.service.refusal(&mut hosts, 0), NONE);
        // a reply that waits is for the old connection
        b.server.turn(&b.link, &mut b.pc, b.now);
        b.link.new_generation();
        assert!(b.collect().is_empty());
        assert_eq!(b.server.dev.streams(), 0);
        assert_eq!(b.server.dev.service.refusal(&mut hosts, 0), UNREADABLE);
        let mut old = Message::new(T_SEGMENT, (0x1021, PORT), vec![0; 8]);
        old.body.extend(request(1, 0));
        assert!(b.send(old).is_empty(), "the stream is gone");
        b.open(0x1021, PORT);
    }

    /// The client of an update stream is gone without a word; the user unlocks, and the next one
    /// takes the stream's place.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    #[test]
    fn the_unlock_outlives_a_silent_stream() {
        use ohfw_update::pipe::TAKE_OVER_MS;
        use ohfw_update::service::refusal::{NONE, UNREADABLE};
        let mut hosts = Hosts::unreadable();
        for port in [0x1022, 0x1023] {
            let mut b = Bench::new();
            b.update(0x1022);
            let mut d = b.open(0x1021, PORT);
            assert_eq!(status(&b.ask(&mut d, &request(9, UNLOCK_WORD))), 0);
            b.now += TAKE_OVER_MS;
            let mut u = b.update(port);
            assert!(!b.ask(&mut u, &HELLO).is_empty(), "it is the update stream");
            let service = &mut b.server.dev.service;
            assert_eq!(service.refusal(&mut hosts, 0), NONE);
            b.now += TAKE_OVER_MS;
            b.update(0x1024);
            let service = &mut b.server.dev.service;
            assert_eq!(service.refusal(&mut hosts, 0), UNREADABLE, "one session");
        }
    }

    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn end_of_a_session() {
        for host_reads in [true, false] {
            let mut b = Bench::new();
            let mut u = b.update(0x1022);
            assert_eq!(b.ask(&mut u, &BEGIN).len(), 4);
            assert!(!b.server.ended(&b.link, b.now));
            if host_reads {
                assert_eq!(b.ask(&mut u, &END).len(), 12);
                assert!(b.server.ended(&b.link, b.now));
                continue;
            }
            u.seq += 1;
            let flags = u32::from(F_DATA) << 24 | u32::from(u.seq) << 8;
            let mut body = flags.to_le_bytes().to_vec();
            body.extend([0; 4]);
            body.extend(END);
            let mut wire = Vec::new();
            Message::new(T_SEGMENT, (u.host, u.unit), body).encode(&mut wire);
            b.deliver(&wire, false);
            let at = b.now;
            b.server.turn(&b.link, &mut b.pc, at);
            assert!(!b.server.ended(&b.link, at + LAST_REPLY_MS - 1));
            assert!(b.server.ended(&b.link, at + LAST_REPLY_MS));
        }
    }
}
