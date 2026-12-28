//! The update pipe over both cores: hxupdate's client on a USB device whose M0 and M4 halves talk
//! over a mailbox that is often full, at high and full speed, with USB resets at any point.
mod common;
use common::*;
use hxupdate::client::{self, Access, HostRecords, Log, Options, Session, SessionOpts};
use hxupdate::proto::Guesses;
use hxupdate::transport::{Target, Transport, TransportError};
use ohfw_proto::mbox::shared::PIPE_MAX;
use ohfw_proto::pipelink::{Action, M0Pipe, Msg, PAYLOAD_MAX};
use ohfw_update::link::{Link, ToM0};
use ohfw_update::pipe::{self, Device};
use ohfw_update::store::{Header, RamStore};
use ohfw_update::{startup, PartStore};
use std::collections::VecDeque;

type Mail = VecDeque<(u16, Vec<u8>)>;

fn mail(m: &Msg) -> (u16, Vec<u8>) {
    (m.ty, m.payload(&mut [0; PAYLOAD_MAX]).to_vec())
}

/// The mailbox to the M0 and the shared IN buffer.
#[derive(Default)]
struct M4Side {
    mail: Mail,
    in_buf: Vec<u8>,
    tries: usize,
    /// The mailbox takes only every n-th message.
    takes_every: usize,
}

impl ToM0 for M4Side {
    fn send(&mut self, m: &Msg) -> bool {
        self.tries += 1;
        let ok = self.tries.is_multiple_of(self.takes_every);
        if ok {
            self.mail.push_back(mail(m));
        }
        ok
    }
    fn put_in(&mut self, t: &[u8]) {
        self.in_buf = t.to_vec();
    }
}

/// The unit: both cores, their mailbox and buffers, and the bulk endpoints' state.
struct Unit {
    m0: M0Pipe,
    link: Link,
    store: RamStore,
    to_m0: M4Side,
    to_m4: Mail,
    tries: usize,
    mps: usize,
    out_buf: Vec<u8>,
    out_armed: bool,
    in_ready: Option<Vec<u8>>,
    max_in: usize,
    /// Transfers left until the cable is pulled.
    left: usize,
    /// Passes in which the M4 does nothing: it works on the storage.
    busy: usize,
}

impl Unit {
    fn new(store: RamStore, mps: usize, takes_every: usize) -> Self {
        let mut u = Unit {
            m0: M0Pipe::default(),
            link: Link::new(Device::new()),
            store,
            to_m0: M4Side {
                takes_every,
                ..M4Side::default()
            },
            to_m4: Mail::new(),
            tries: 0,
            mps,
            out_buf: Vec::new(),
            out_armed: false,
            in_ready: None,
            max_in: 0,
            left: usize::MAX,
            busy: 0,
        };
        u.usb(false);
        u.usb(true);
        u
    }

    /// USB reset or SET_CONFIGURATION.
    fn usb(&mut self, configured: bool) {
        self.out_armed = false;
        self.in_ready = None;
        self.m0.usb_event(configured);
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::ArmOut => {
                assert!(!self.out_armed, "armed twice");
                self.out_armed = true;
            }
            Action::SendIn(n) => {
                assert!(self.in_ready.is_none(), "IN buffer in use");
                assert_eq!(n, self.to_m0.in_buf.len());
                self.in_ready = Some(self.to_m0.in_buf.clone());
            }
            Action::None => {}
        }
    }

    /// Both main loops for a while.
    fn turn(&mut self) {
        for _ in 0..40 {
            if let Some(m) = self.m0.next() {
                self.tries += 1;
                if self.tries.is_multiple_of(self.to_m0.takes_every) {
                    self.to_m4.push_back(mail(&m));
                    self.m0.sent();
                }
            }
            self.m4();
            while let Some((ty, p)) = self.to_m0.mail.pop_front() {
                let a = self.m0.on_message(ty, &p);
                self.act(a);
            }
        }
    }

    fn m4(&mut self) {
        if self.busy > 0 {
            self.busy -= 1;
            return;
        }
        while let Some((ty, p)) = self.to_m4.pop_front() {
            self.link.message(&mut self.store, (ty, &p), &self.out_buf);
        }
        self.link.pump(&mut self.to_m0);
    }

    /// The cable is plugged in: bus reset and configuration.
    fn connect(&mut self) {
        self.left = usize::MAX;
        self.usb(false);
        self.usb(true);
    }

    /// One transfer over the cable, if it is there and the unit has not reset.
    fn cable(&mut self) -> Result<(), TransportError> {
        if self.left == 0 || self.link.reset_ready() {
            return Err(TransportError::Disconnected);
        }
        self.left -= 1;
        Ok(())
    }

    /// A bulk OUT transfer; false: NAK for good.
    fn out(&mut self, t: &[u8]) -> bool {
        for p in t.chunks(self.mps) {
            for _ in 0..50 {
                if self.out_armed {
                    break;
                }
                self.turn();
            }
            if !self.out_armed {
                return false;
            }
            self.out_armed = false;
            self.out_buf = p.to_vec();
            self.out_buf.resize(PIPE_MAX, 0xEE);
            let more = p.len() == self.mps && self.mps < PIPE_MAX;
            let a = self.m0.out_done(true, p.len(), more);
            self.act(a);
            self.turn();
        }
        true
    }

    fn take_in(&mut self) -> Option<Vec<u8>> {
        self.turn();
        let t = self.in_ready.take();
        if let Some(t) = &t {
            self.max_in = self.max_in.max(t.len());
            self.m0.in_done();
        }
        t
    }
}

impl Transport for Unit {
    fn target(&self) -> Target {
        Target::Model
    }
    fn send(&mut self, t: &[u8]) -> Result<(), TransportError> {
        self.cable()?;
        assert!(self.out(t), "OUT is never armed again");
        Ok(())
    }
    fn recv(&mut self) -> Result<Option<Vec<u8>>, TransportError> {
        self.turn();
        if self.in_ready.is_some() {
            self.cable()?;
        }
        Ok(self.take_in())
    }
}

fn update(u: &mut Unit, p: &hxpkg::Package) {
    try_update(u, p).expect("update");
}

/// One session of the client: a whole update. Nothing of another connection may reach it.
fn try_update(u: &mut Unit, p: &hxpkg::Package) -> Result<client::Written, client::Error> {
    let g = Guesses {
        service_port: pipe::SERVICE_PORT,
        ..Guesses::default()
    };
    let opts = SessionOpts {
        access: Access::ReadWrite,
        log: Log::default(),
    };
    let o = Options {
        end: true,
        host: HostRecords::Write,
        ..Options::default()
    };
    let mut s = Session::connect(u, g, opts)?;
    let r = client::update(&mut s, p, &o);
    assert_eq!(s.foreign, 0, "a message of an earlier connection");
    r
}

/// A whole update at both speeds, with a mailbox that refuses most messages.
#[test]
// TRLC-LINKS: REQ-FW-041
fn an_update_over_both_cores() {
    let new = pkg(NEW);
    for (mps, every) in [(512, 1), (512, 3), (64, 1), (64, 2)] {
        let mut u = Unit::new(installed(&pkg(OLD)), mps, every);
        update(&mut u, &new);
        for r in new.archive.records.iter() {
            let b = r.partition_bytes();
            assert!(
                u.store.peek(at(r.index), b.len()) == b,
                "record {}",
                r.index
            );
        }
        assert!(u.max_in < pipe::BULK_HS, "every IN transfer ends short");
        for _ in 0..10 {
            u.take_in();
        }
        assert!(u.link.reset_ready());
    }
}

/// The reset waits for the reply of cmd 10: not before the host has taken the transfer.
#[test]
// TRLC-LINKS: REQ-FW-041
fn the_reset_waits_until_the_end_reply_is_out() {
    let mut u = Unit::new(installed(&pkg(OLD)), 512, 1);
    let mut h = RawHost::open(&mut u, 0x1001);
    h.request(&mut u, &hxupdate::proto::Request::Begin);
    let end = hxupdate::proto::Request::End { flag: 0, extra: 0 };
    let t = h.segment(&end.encode());
    // the host has not read the last transfer yet
    u.out(&t);
    u.turn();
    assert!(u.link.dev.reset && !u.link.reset_ready());
    let mut n = 0;
    while u.take_in().is_some() {
        n += 1;
    }
    assert!(n > 0 && u.link.reset_ready());
    // and a unit whose USB went away does not wait
    let mut u = Unit::new(installed(&pkg(OLD)), 512, 1);
    let mut h = RawHost::open(&mut u, 0x1001);
    h.request(&mut u, &hxupdate::proto::Request::Begin);
    let t = h.segment(&end.encode());
    u.out(&t);
    u.usb(false);
    u.turn();
    assert!(u.link.reset_ready());
}

/// A host that speaks the pipe by hand.
struct RawHost {
    port: u16,
    dev: u16,
    seq: u8,
    got: u32,
}

impl RawHost {
    fn open(u: &mut Unit, port: u16) -> Self {
        use pipe::{Message, F_OPEN, T_OPEN};
        let mut body = (0x200u32 << 16).to_le_bytes().to_vec();
        body.extend(((u32::from(F_OPEN) << 24) | 1 << 8).to_le_bytes());
        body.extend(0x100u32.to_le_bytes());
        let mut t = Vec::new();
        Message::new(T_OPEN, (port, pipe::SERVICE_PORT), body).encode(&mut t);
        assert!(u.out(&t));
        let (m, _) = pipe::split(&u.take_in().expect("open answered"));
        let mut h = RawHost {
            port,
            dev: m[0].src,
            seq: 1,
            got: 0,
        };
        for f in [
            vec![0, 0, 0, 0, 1, 0, 0, 0, 3],
            vec![0, 0, 0, 0, 2, 0, 0, 0, 0, 0],
        ] {
            let t = h.segment(&f);
            assert!(u.out(&t));
        }
        assert_eq!(h.read(u).len(), 10, "handler reply");
        h
    }

    fn segment(&mut self, data: &[u8]) -> Vec<u8> {
        use pipe::{Message, F_ACK, F_DATA, T_SEGMENT};
        self.seq = self.seq.wrapping_add(1);
        let s0 = u32::from(F_DATA | F_ACK) << 24 | u32::from(self.seq) << 8;
        let mut b = s0.to_le_bytes().to_vec();
        b.extend((0x100 + self.got).to_le_bytes());
        b.extend(data);
        let mut t = Vec::new();
        Message::new(T_SEGMENT, (self.port, self.dev), b).encode(&mut t);
        t
    }

    fn read(&mut self, u: &mut Unit) -> Vec<u8> {
        let mut data = Vec::new();
        while let Some(t) = u.take_in() {
            for m in pipe::split(&t).0 {
                data.extend_from_slice(&m.body[8..]);
            }
        }
        self.got += data.len() as u32;
        data
    }

    fn request(&mut self, u: &mut Unit, q: &hxupdate::proto::Request) -> Vec<u8> {
        for part in q.encode().chunks(200) {
            let t = self.segment(part);
            assert!(u.out(&t));
        }
        self.read(u)
    }
}

/// USB is reset or replugged after every number of transfers of an update, with transfers and
/// messages under way: the next client finds a working pipe, the partition that was open is still
/// invalid, and its update succeeds.
#[test]
// TRLC-LINKS: REQ-FW-041, REQ-FW-042, REQ-FW-045
fn usb_reset_at_any_step() {
    use hxupdate::proto::Request as Q;
    let new = pkg(NEW);
    let mut qs = vec![Q::Hello, Q::Begin, select(&new, 0), Q::Open];
    qs.extend(hxupdate::proto::chunks(record(&new, 0), 256));
    qs.push(Q::Finish);
    for cut in 1..=qs.len() {
        for (read, replug) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut u = Unit::new(installed(&pkg(OLD)), 512, 2);
            let mut h = RawHost::open(&mut u, 0x1001);
            for q in &qs[..cut - 1] {
                h.request(&mut u, q);
            }
            for part in qs[cut - 1].encode().chunks(200) {
                let t = h.segment(part);
                u.out(&t);
            }
            if read {
                h.read(&mut u);
            }
            u.usb(false);
            if replug {
                u.turn();
                u.usb(false);
            }
            u.usb(true);
            u.turn();
            assert_eq!(u.link.dev.streams(), 0, "cut {cut}: streams gone");
            let p = u.store.partition(0).unwrap();
            let valid = Header::parse(&u.store.header(0).unwrap()).valid_for(&p);
            assert_eq!(valid, cut < 4 || cut == qs.len(), "cut {cut}: record 0");
            assert_eq!(u.link.dev.service.st.opened, (4..qs.len()).contains(&cut));
            update(&mut u, &new);
            assert_eq!(startup::mode(&mut u.store, false), startup::Mode::Normal);
        }
    }
}

/// Messages of an older generation change nothing on either side.
#[test]
// TRLC-LINKS: REQ-FW-041
fn messages_of_an_old_generation_are_ignored() {
    let mut u = Unit::new(installed(&pkg(OLD)), 512, 1);
    u.turn();
    assert!(u.out_armed);
    let old_done = mail(&Msg::rx_done(2));
    let old_tx = mail(&Msg::tx(8, 2));
    u.usb(false); // generation 3
    assert_eq!(u.m0.on_message(old_done.0, &old_done.1), Action::None);
    u.usb(true); // generation 4, which the M4 has not seen yet
    for (ty, p) in [&old_done, &old_tx] {
        assert_eq!(u.m0.on_message(*ty, p), Action::None);
    }
    assert!(!u.out_armed);
    u.turn();
    assert!(u.out_armed);
    // the M4 with a late transfer and a late "sent"
    let junk = vec![0xFF; PIPE_MAX];
    for m in [Msg::rx(512, 2, 0), Msg::tx_done(3)] {
        let (ty, p) = mail(&m);
        u.link.message(&mut u.store, (ty, &p), &junk);
    }
    u.link.pump(&mut u.to_m0);
    assert!(u.to_m0.mail.is_empty(), "no buffer handed back twice");
}

/// A small package, for tests with many updates.
fn small(version: u32) -> hxpkg::Package {
    pkg_sized(version, 600)
}

/// Transfers of an undisturbed update.
fn transfers() -> usize {
    let mut u = Unit::new(installed(&small(OLD)), 512, 1);
    u.left = 1_000_000;
    update(&mut u, &small(NEW));
    u.turn();
    assert!(u.link.reset_ready());
    1_000_000 - u.left
}

/// Pull after `n` transfers; the M4 is then busy for `busy` passes, while the computer comes back.
fn pull_and_go_on(n: usize, busy: usize) {
    let new = small(NEW);
    let mut u = Unit::new(installed(&small(OLD)), 512, 1);
    u.left = n;
    let first = try_update(&mut u, &new);
    u.busy = busy;
    if u.link.reset_ready() {
        return;
    }
    u.connect();
    let second = try_update(&mut u, &new);
    u.turn();
    // after a pull in the middle of a partition the client leaves the reset to the user
    let is_left = second.as_ref().is_ok_and(|w| !w.ended);
    assert!(
        u.link.reset_ready() || is_left,
        "pulled after {n}, busy {busy}: {first:?}, then {second:?}"
    );
}

/// The cable pulled at every transfer of an update and plugged in again, with an M4 that is there
/// at once, one that takes a few passes, and one that comes back after the new connection is set up.
#[test]
// TRLC-LINKS: REQ-FW-380
fn an_update_goes_on_after_the_cable_was_pulled_anywhere() {
    let all = transfers();
    assert!(all > 200, "{all}");
    for n in 0..=all {
        for busy in [0, 1, 3, 50] {
            pull_and_go_on(n, busy);
        }
    }
}

/// Pulled again and again: the streams' ports do not run out.
#[test]
// TRLC-LINKS: REQ-FW-380
fn a_cable_with_a_bad_contact_does_not_use_up_the_unit() {
    let new = small(NEW);
    let mut u = Unit::new(installed(&small(OLD)), 512, 1);
    for n in 0..300 {
        u.left = 1 + n % 17;
        assert!(try_update(&mut u, &new).is_err());
        u.connect();
    }
    update(&mut u, &new);
    u.turn();
    assert!(u.link.reset_ready());
}

/// The answer to the last request is lost with the cable: the unit still resets.
#[test]
// TRLC-LINKS: REQ-FW-380
fn a_reset_that_was_asked_for_comes_without_the_computer() {
    let all = transfers();
    let new = small(NEW);
    let is_late = |n: usize| {
        let mut u = Unit::new(installed(&small(OLD)), 512, 1);
        u.left = n;
        let _ = try_update(&mut u, &new);
        u.turn();
        let is_waiting = !u.link.reset_ready();
        u.connect();
        u.turn();
        is_waiting && u.link.reset_ready()
    };
    assert!((all - 4..all).any(is_late));
}
