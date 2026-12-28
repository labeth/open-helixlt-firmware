// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The update service state machine (spec 08 §7.3–7.6), command by command as hxupdate's
//! reference unit model does it (the oracle in the tests).
use crate::fletcher::Fletcher;
use crate::proto::*;
use crate::store::{
    may_open_host, CopyState, DataCheck, Header, PartStore, Partition, StoreError, HEADER_REST,
    READ_PIECE, SECTOR,
};
use alloc::vec::Vec;

/// Why a partition is not opened now (word 5 of the cmd 4 reply; 0 = it may be).
pub mod refusal {
    pub const NONE: u32 = 0;
    /// Twin rule: the partition may be good and the other host copy is not valid.
    pub const TWIN: u32 = 1;
    /// [`super::Policy::keep_twin`]: record 1 is valid and record 0 keeps it.
    pub const KEPT: u32 = 2;
    /// Neither host copy can be read; record 0 may be unlocked ([`super::Policy::unlock`]).
    pub const UNREADABLE: u32 = 3;
    /// [`super::Policy::prove_addressing`]: the partitions were not found.
    pub const ADDRESSING: u32 = 4;
}

/// Rules on top of spec 08 §7, for an image that must not lose the way back to another firmware
/// (docs/rescue-image.md §4). All off in the normal firmware.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// Refuse record 1 while it is valid and record 0 is a firmware that keeps it
    /// ([`PartStore::keeps_twin`]).
    pub keep_twin: bool,
    /// Refuse every partition until [`PartStore::addressing_proven`].
    pub prove_addressing: bool,
    /// Take [`Service::unlock`].
    pub unlock: bool,
    /// Cmd 10 ends the session without a reply and without a reset while record 0 is known not
    /// to be valid ([`Service::must_stay`]).
    pub stay: bool,
}

/// Volatile service state. It belongs to the unit, not to a session (spec 08 §7.3): a new
/// session can find the unit already active. A power cut resets it.
#[derive(Clone, Debug, Default)]
// ENGMODEL-LINKS: STATE-UPD-IDLE, STATE-UPD-ACTIVE, STATE-UPD-OPEN
pub struct State {
    pub active: bool,
    /// Descriptor of the last accepted select since start-up.
    pub selected: Option<[u32; 7]>,
    /// The last request was an accepted select: an open is taken only then (spec 08 §7.8).
    pub armed: bool,
    pub opened: bool,
    pub next_chunk: u32,
    /// The partition's storage header (the first 4 words), written only at a finish (I1).
    pub held: [u8; 16],
    /// Bytes of the partition content received so far (the 16 held ones included).
    pub pos: u64,
    /// Record 0 as this service last saw or left it.
    pub record0: Option<CopyState>,
}

/// Result of one request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub reply: Option<Vec<u8>>,
    /// The session ends (no reply on this request unless `reply` is set).
    pub end: bool,
    /// Cmd 10: reset the chip after sending the reply.
    pub reset: bool,
    /// The storage lost power: nothing more happens until the next start.
    pub power_cut: bool,
}

impl Outcome {
    // TRLC-LINKS: REQ-FW-041
    fn ok(b: Vec<u8>) -> Self {
        Outcome {
            reply: Some(b),
            ..Default::default()
        }
    }
    // TRLC-LINKS: REQ-FW-041
    fn end() -> Self {
        Outcome {
            end: true,
            ..Default::default()
        }
    }
    // TRLC-LINKS: REQ-FW-041
    fn none() -> Self {
        Outcome::default()
    }
    /// The service stops taking requests after this one.
    // TRLC-LINKS: REQ-FW-041
    fn stops(&self) -> bool {
        self.end || self.reset || self.power_cut
    }
}

/// A chunk request's number, Fletcher pair and the bytes of its words.
struct ChunkReq<'a> {
    k: u32,
    sum: Fletcher,
    ws: &'a [u8],
}

/// [`Service::unlock`], which is for the next session alone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Unlock {
    #[default]
    No,
    /// Given; the next session has not begun.
    Waiting,
    /// That session is there.
    InSession,
}

/// The service. Its step function is [`Service::handle`]: (state = `self.st` + the store,
/// request) → (new state, [`Outcome`]); [`Service::feed`] parses stream bytes into requests.
#[derive(Debug, Default)]
// ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL
pub struct Service {
    pub st: State,
    pub policy: Policy,
    /// Both host copies unreadable: record 0 may be opened all the same.
    unlock: Unlock,
    parser: Parser,
}

// TRLC-LINKS: REQ-FW-041
fn desc_index(d: &[u32; 7]) -> u32 {
    d[0]
}
// TRLC-LINKS: REQ-FW-041
fn desc_words(d: &[u32; 7]) -> u32 {
    d[2]
}

impl Service {
    // TRLC-LINKS: REQ-FW-041
    pub fn new() -> Self {
        Self::default()
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    pub fn with_policy(policy: Policy) -> Self {
        Self {
            policy,
            ..Self::default()
        }
    }

    /// Allow record 0 to be opened while neither host copy can be read, in the next session alone: not
    /// in one that is there now, perhaps with a client that is gone, and not after a USB reset. The addressing must be proven all the same.
    // TRLC-LINKS: REQ-FW-043
    pub fn unlock(&mut self) {
        if self.policy.unlock {
            self.unlock = Unlock::Waiting;
        }
    }

    /// The session's stream is gone. The partition state stays.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    pub fn end_session(&mut self) {
        self.parser.clear();
        self.st.armed = false;
        if self.unlock == Unlock::InSession {
            self.unlock = Unlock::No;
        }
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    pub fn usb_reset(&mut self) {
        self.end_session();
        self.unlock = Unlock::No;
    }

    /// Record 0 is open or known not to be valid. One that was not looked at does not count.
    // TRLC-LINKS: REQ-FW-043
    pub fn must_stay(&self) -> bool {
        self.st.record0.is_some_and(|s| s != CopyState::Valid)
    }

    /// A new session (stream opened, §7.2): the parser starts empty, the unit state stays.
    // TRLC-LINKS: REQ-FW-041
    pub fn new_session(&mut self) {
        self.parser.clear();
        self.st.armed = false;
        if self.unlock == Unlock::Waiting {
            self.unlock = Unlock::InSession;
        }
    }

    /// Feed raw stream bytes and handle every complete request; returns the reply bytes and
    /// whether the session ended (or the unit is to reset).
    // TRLC-LINKS: REQ-FW-041
    pub fn feed<S: PartStore>(&mut self, store: &mut S, bytes: &[u8]) -> (Vec<u8>, Outcome) {
        self.parser.feed(bytes);
        let mut out = Vec::new();
        loop {
            if self.skip_bad_chunk_head() {
                out.extend(words(&[ST_BAD_SEQUENCE, 0]));
                continue;
            }
            let mut parser = core::mem::take(&mut self.parser);
            let done = parser
                .next_request()
                .map(|(q, used)| (self.handle(store, &q), used));
            parser.consume(done.as_ref().map_or(0, |d| d.1));
            self.parser = parser;
            let Some((o, _)) = done else {
                return (out, Outcome::none());
            };
            if let Some(r) = &o.reply {
                out.extend_from_slice(r);
            }
            if o.stops() {
                self.end_session();
                return (out, o);
            }
        }
    }

    /// A chunk with a wrong number is answered after its first four words only: true when
    /// those were taken.
    // TRLC-LINKS: REQ-FW-041
    fn skip_bad_chunk_head(&mut self) -> bool {
        if !(self.st.opened && self.st.active) {
            return false;
        }
        let Some(k) = self.parser.chunk_number() else {
            return false;
        };
        if k != self.st.next_chunk && self.parser.pending() >= 16 {
            self.parser.take_chunk_head();
            return true;
        }
        false
    }

    /// The states of records 0 and 1, if `rec` is one of them.
    // TRLC-LINKS: REQ-FW-043
    fn copies<S: PartStore>(&mut self, store: &mut S, rec: u32) -> Option<[CopyState; 2]> {
        let c = (rec <= 1).then(|| [0, 1].map(|r| store.copy_state(r)))?;
        self.st.record0 = Some(c[0]);
        Some(c)
    }

    /// Why record `rec` may not be opened now ([`refusal`]). I2: a host copy is not opened while
    /// it may be the only good one.
    // TRLC-LINKS: REQ-FW-043, REQ-FW-044
    pub fn refusal<S: PartStore>(&mut self, store: &mut S, rec: u32) -> u32 {
        let copies = self.copies(store, rec);
        self.refusal_for(store, rec, copies)
    }

    /// [`Self::refusal`] with the states of the host copies (`None`: `rec` is not one).
    // TRLC-LINKS: REQ-FW-043, REQ-FW-044
    fn refusal_for<S: PartStore>(
        &self,
        store: &mut S,
        rec: u32,
        copies: Option<[CopyState; 2]>,
    ) -> u32 {
        if self.policy.prove_addressing && !store.addressing_proven() {
            return refusal::ADDRESSING;
        }
        let (target, other) = match (rec, copies) {
            (0, Some([a, b])) => (a, b),
            (_, Some([a, b])) => (b, a),
            (_, None) => return refusal::NONE,
        };
        if may_open_host(target, other) {
            let kept = self.policy.keep_twin && rec == 1 && target == CopyState::Valid;
            return if kept && store.keeps_twin(0) {
                refusal::KEPT
            } else {
                refusal::NONE
            };
        }
        match (target, other) {
            (CopyState::Unreadable, CopyState::Unreadable)
                if self.unlock == Unlock::InSession && rec == 0 =>
            {
                refusal::NONE
            }
            (CopyState::Unreadable, CopyState::Unreadable) => refusal::UNREADABLE,
            _ => refusal::TWIN,
        }
    }

    /// Handle one request (spec 08 §7.4).
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: DO-FW-UPDATE-REQUEST
    pub fn handle<S: PartStore>(&mut self, store: &mut S, q: &Request) -> Outcome {
        let read_only = matches!(
            q,
            Request::Hello | Request::Info | Request::PartitionInfo(_)
        );
        let armed = core::mem::take(&mut self.st.armed);
        if !self.st.active && !read_only && *q != Request::Begin {
            return Outcome::end();
        }
        if *q == Request::Open && !armed {
            return Outcome::end();
        }
        if let Some(o) = self.query(store, q) {
            return o;
        }
        if let Some(o) = self.transfer(store, q) {
            return o;
        }
        self.control(q)
    }

    /// Hello, begin, info, partition info and progress.
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: TR-UPD-BEGIN, EVT-UPD-BEGIN, TR-UPD-BEGIN-AGAIN, TR-UPD-BEGIN-OPEN
    fn query<S: PartStore>(&mut self, store: &mut S, q: &Request) -> Option<Outcome> {
        Some(match q {
            Request::Hello => Outcome::ok(PROTOCOL_ID.to_vec()),
            Request::Begin => {
                self.st.active = true;
                Outcome::ok(words(&[0]))
            }
            Request::Info => Outcome::ok(words(&INFO_BLOCK)),
            Request::PartitionInfo(i) => self.partition_info(store, *i),
            Request::Progress => Outcome::ok(alloc::vec![0; 8]),
            _ => return None,
        })
    }

    /// Select, open, chunk and finish.
    // TRLC-LINKS: REQ-FW-041
    fn transfer<S: PartStore>(&mut self, store: &mut S, q: &Request) -> Option<Outcome> {
        Some(match q {
            Request::Select(d) => self.select(store, d),
            Request::Open => self.open(store),
            Request::Chunk(k, a, b, ws) => {
                let sum = Fletcher { a: *a, b: *b };
                self.chunk(store, &ChunkReq { k: *k, sum, ws })
            }
            Request::Finish => self.finish_request(store),
            _ => return None,
        })
    }

    /// Abort, end, and any unknown command (the other requests are handled above).
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: TR-UPD-ABORT, TR-UPD-ABORT-OPEN, TR-UPD-END, TR-UPD-END-OPEN, EVT-UPD-ABORT, EVT-UPD-END
    fn control(&mut self, q: &Request) -> Outcome {
        match q {
            Request::Abort => {
                self.st.opened = false;
                self.st.active = false;
                Outcome::none()
            }
            Request::End => {
                self.st.opened = false;
                self.st.active = false;
                if self.policy.stay && self.must_stay() {
                    return Outcome::end();
                }
                Outcome {
                    reply: Some(alloc::vec![0; 12]),
                    reset: true,
                    ..Default::default()
                }
            }
            _ => Outcome::end(),
        }
    }

    /// Cmd 4: the host copies are looked at again. A header that cannot be read, or a host copy whose contents are bad or unreadable, is
    /// status 4: the client then repairs that copy first, if word 5 does not refuse it.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    fn partition_info<S: PartStore>(&mut self, store: &mut S, i: u32) -> Outcome {
        let Some(p) = store.partition(i) else {
            return Outcome::end();
        };
        store.look_again();
        let (mut status, version) = store.header(i).map_or((ST_PART_INVALID, 0), |h| {
            let h = Header::parse(&h);
            (h.status(&p), h.version)
        });
        let copies = self.copies(store, i);
        let state = copies.and_then(|c| c.get(i as usize).copied());
        if status == ST_PART_OK && state.is_some_and(|s| s != CopyState::Valid) {
            status = ST_PART_INVALID;
        }
        let refuse = self.refusal_for(store, i, copies);
        Outcome::ok(words(&[status, version, p.kind(), 4, 0, refuse, 0]))
    }

    // ENGMODEL-LINKS: TR-UPD-SELECT-OPEN, EVT-UPD-SELECT
    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    fn select<S: PartStore>(&mut self, store: &mut S, d: &[u32; 7]) -> Outcome {
        let index = desc_index(d);
        if store.partition(index).is_none() {
            // spec 08 §7.4: no reply, the session continues
            return Outcome::none();
        }
        store.look_again();
        if self.refusal(store, index) != refusal::NONE {
            return Outcome::ok(words(&[0, 0xFFFF_FFFF]));
        }
        self.st.selected = Some(*d);
        self.st.armed = true;
        self.st.opened = false;
        let mut r = alloc::vec![1u32];
        r.extend_from_slice(&SELECT_TABLE);
        Outcome::ok(words(&r))
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-042, REQ-FW-043
    // ENGMODEL-LINKS: TR-UPD-OPEN-HOST0, TR-UPD-OPEN-HOST1, TR-UPD-OPEN-OTHER, TR-UPD-REOPEN-HOST0, TR-UPD-REOPEN-HOST1, TR-UPD-REOPEN-OTHER, EVT-UPD-OPEN
    fn open<S: PartStore>(&mut self, store: &mut S) -> Outcome {
        let Some(d) = self.st.selected else {
            return Outcome::end();
        };
        // Stricter than spec 08 §7.4, whose open checks nothing: only directly after an accepted
        // select (`handle`), and the rules of the select again. Otherwise a host could zero both
        // copies (select 1, open, end, begin, open: the last open acts on record 0) and no host
        // copy would start (Quint model formal/update/update.qnt). No order that
        // spec 08 §7.6 allows needs it.
        let rec = desc_index(&d);
        if self.refusal(store, rec) != refusal::NONE {
            return Outcome::end();
        }
        if rec == 0 {
            self.st.record0 = Some(CopyState::Invalid);
        }
        match store.open(rec) {
            Ok(()) => {}
            Err(StoreError::PowerCut) => return self.cut(),
            Err(_) => return Outcome::end(),
        }
        self.st.opened = true;
        self.st.next_chunk = 0;
        self.st.held = [0; 16];
        self.st.pos = 0;
        Outcome::ok(words(&[0]))
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    // ENGMODEL-LINKS: TR-UPD-CHUNK, EVT-UPD-CHUNK
    fn chunk<S: PartStore>(&mut self, store: &mut S, c: &ChunkReq) -> Outcome {
        let Some(d) = self.st.selected.filter(|_| self.st.opened) else {
            return Outcome::end();
        };
        if c.k != self.st.next_chunk {
            return Outcome::ok(words(&[ST_BAD_SEQUENCE, 0]));
        }
        let mut sum = Fletcher::default();
        sum.bytes(c.ws);
        if sum != c.sum {
            return Outcome::ok(words(&[ST_BAD_CHECKSUM, 0]));
        }
        match self.store_words(store, desc_index(&d), c.ws) {
            Ok(()) => {}
            Err(StoreError::PowerCut) => return self.cut(),
            Err(_) => return Outcome::ok(words(&[ST_WRITE_ERROR, 0])),
        }
        self.st.next_chunk = self.st.next_chunk.wrapping_add(1);
        Outcome::ok(words(&[ST_OK, 0]))
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    // ENGMODEL-LINKS: TR-UPD-FINISH-HOST0, TR-UPD-FINISH-HOST1, TR-UPD-FINISH-OTHER, TR-UPD-FINISH-LAST, TR-UPD-FINISH-BAD, EVT-UPD-FINISH, EVT-UPD-FINISH-LAST, EVT-UPD-FINISH-BAD
    fn finish_request<S: PartStore>(&mut self, store: &mut S) -> Outcome {
        let Some(d) = self.st.selected.filter(|_| self.st.opened) else {
            return Outcome::end();
        };
        if desc_words(&d) < 4 {
            // N < 4 (spec 08 §7.4: a host never sends it): no reply, header stays zero
            self.st.opened = false;
            return Outcome::none();
        }
        self.st.opened = false;
        match self.finish(store, &d) {
            Ok(s) => Outcome::ok(words(&[s])),
            Err(StoreError::PowerCut) => self.cut(),
            // a storage read error: no reply (spec 08 §7.4)
            Err(StoreError::Read) => Outcome::end(),
            Err(_) => Outcome::ok(words(&[ST_VERIFY_FAILED])),
        }
    }

    // TRLC-LINKS: REQ-FW-045
    // ENGMODEL-LINKS: TR-UPD-CUT-ACTIVE, TR-UPD-CUT-OPEN, EVT-POWER-CUT, TR-UPD-CUT-IDLE
    fn cut(&mut self) -> Outcome {
        self.st = State::default();
        Outcome {
            power_cut: true,
            end: true,
            ..Default::default()
        }
    }

    /// Chunk words as little-endian bytes: the first 16 bytes are held (the storage header),
    /// the rest goes straight to storage from header-sector byte 0x10 on. If the storage fails,
    /// nothing is taken and the same chunk may come again.
    // TRLC-LINKS: REQ-FW-042, REQ-FW-044
    fn store_words<S: PartStore>(
        &mut self,
        store: &mut S,
        rec: u32,
        bytes: &[u8],
    ) -> Result<(), StoreError> {
        let mut held = self.st.held;
        let at = usize::try_from(self.st.pos).unwrap_or(usize::MAX);
        let room = held.get_mut(at..).unwrap_or_default();
        let (head, rest) = bytes.split_at(room.len().min(bytes.len()));
        for (d, s) in room.iter_mut().zip(head) {
            *d = *s;
        }
        let pos = self.st.pos + head.len() as u64;
        if !rest.is_empty() {
            store.write(rec, pos - 16, rest)?;
        }
        self.st.held = held;
        self.st.pos = pos + rest.len() as u64;
        Ok(())
    }

    /// Cmd 9: read the N − 4 words back (streamed), compare the Fletcher pair of the held header
    /// and them with the descriptor, and the held header with the data; for a host copy check the
    /// image too. Only then the header is written (I1). Stricter than spec 08 §7.4, which writes a
    /// host copy's header before the image check: that would leave a copy that looks valid and
    /// does not start.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-042, REQ-FW-043
    fn finish<S: PartStore>(&mut self, store: &mut S, d: &[u32; 7]) -> Result<u32, StoreError> {
        let rec = desc_index(d);
        let p = store.partition(rec).ok_or(StoreError::Read)?;
        let total = u64::from(desc_words(d)) * 4;
        if total > p.max_image_bytes() + SECTOR {
            return Ok(ST_VERIFY_FAILED);
        }
        let held = self.st.held;
        let (sum, data) = read_back(store, rec, &held, total.saturating_sub(16))?;
        if sum != (Fletcher { a: d[3], b: d[4] }) || !header_fits(&held, &p, total, &data) {
            return Ok(ST_VERIFY_FAILED);
        }
        store.commit_header(rec, &held)?;
        if rec == 0 {
            self.st.record0 = Some(CopyState::Valid);
        }
        Ok(ST_OK)
    }
}

/// The Fletcher pair of `held` and the `n` stored bytes after it, and the checks over the image
/// (the bytes from the data area on). After the rest of the header sector the pieces are whole
/// sectors.
// TRLC-LINKS: REQ-FW-041, REQ-FW-042
fn read_back<S: PartStore>(
    store: &mut S,
    rec: u32,
    held: &[u8; 16],
    n: u64,
) -> Result<(Fletcher, DataCheck), StoreError> {
    let (mut f, mut data) = (Fletcher::default(), DataCheck::new());
    f.bytes(held);
    let mut buf = [0u8; READ_PIECE];
    let mut off = 0u64;
    while off < n {
        let piece = if off < HEADER_REST {
            HEADER_REST
        } else {
            READ_PIECE as u64
        };
        let b = &mut buf[..(n - off).min(piece) as usize];
        store.read(rec, off, b)?;
        f.bytes(b);
        if off >= HEADER_REST {
            data.feed(b);
        }
        off += b.len() as u64;
    }
    Ok((f, data))
}

/// Whether the storage header `held` is valid for `p`, describes exactly the image of a partition
/// content of `total` bytes, has its CRC-32, and a host copy is a host image (spec 02 §4.1).
// TRLC-LINKS: REQ-FW-042, REQ-FW-043
fn header_fits(held: &[u8; 16], p: &Partition, total: u64, data: &DataCheck) -> bool {
    let h = Header::parse(held);
    h.valid_for(p)
        && u64::from(h.size) + SECTOR == total
        && h.crc == data.crc()
        && (!p.is_host() || data.is_host_image())
}
