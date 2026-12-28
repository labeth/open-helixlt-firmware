//! Trace replay against the Quint model of the update service (open-helixlt-sdk
//! formal/update/update.qnt, `handle`; generator tests/traces/gen.qnt): an arbitrary host's
//! requests and power cuts, as the model chose them, go to [`Service`] with a store holding a
//! real package; after every step the reply of every command, the stored headers of records 0..2 and,
//! after a cut or a reset, the start-up mode must equal the model's.
//!
//! Model → this crate: partition p of the model is record p (records 3..15 stay as installed);
//! header ZERO / OLD / NEW = invalid / valid with the old / the new package's version; the
//! model's one chunk is the record's whole content (one request of ≤ 4096 words); a chunk with
//! `sumOk` false has a wrong Fletcher pair, one with `contentOk` false a changed word with a
//! matching pair (finish then fails its verification).
mod common;
use common::pkg;
use hxupdate::proto::{chunks, Descriptor, Request as HxReq, MAX_WORDS};
use ohfw_update::proto;
use ohfw_update::startup::{self, Mode};
use ohfw_update::store::{Header, PartStore, Partition, RamStore, SECTOR};
use ohfw_update::Service;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

const OLD: u32 = 0x0001_0000;
const NEW: u32 = 0x0002_0000;
const NP: u32 = 3;

// ---- a minimal JSON reader for the slimmed ITF traces ----
#[derive(Clone, Debug, PartialEq)]
enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(BTreeMap<String, J>),
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn value(&mut self) -> J {
        self.ws();
        match self.s[self.i] {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => self.string(),
            _ => self.scalar(),
        }
    }
    fn object(&mut self) -> J {
        self.i += 1;
        let mut m = BTreeMap::new();
        self.ws();
        if self.s[self.i] == b'}' {
            self.i += 1;
            return J::Obj(m);
        }
        loop {
            let J::Str(k) = self.value() else {
                panic!("JSON key")
            };
            self.ws();
            self.i += 1; // ':'
            let v = self.value();
            m.insert(k, v);
            if self.end_of(b'}') {
                return J::Obj(m);
            }
        }
    }
    fn array(&mut self) -> J {
        self.i += 1;
        let mut v = Vec::new();
        self.ws();
        if self.s[self.i] == b']' {
            self.i += 1;
            return J::Arr(v);
        }
        loop {
            v.push(self.value());
            if self.end_of(b']') {
                return J::Arr(v);
            }
        }
    }
    /// Take the separator after an element: true when it is the closing `close`.
    fn end_of(&mut self, close: u8) -> bool {
        self.ws();
        let c = self.s[self.i];
        self.i += 1;
        c == close
    }
    fn string(&mut self) -> J {
        self.i += 1;
        let mut out = String::new();
        while self.s[self.i] != b'"' {
            if self.s[self.i] == b'\\' {
                self.i += 1;
            }
            out.push(self.s[self.i] as char);
            self.i += 1;
        }
        self.i += 1;
        J::Str(out)
    }
    fn scalar(&mut self) -> J {
        let (len, v) = match self.s[self.i] {
            b't' => (4, J::Bool(true)),
            b'f' => (5, J::Bool(false)),
            b'n' => (4, J::Null),
            _ => return self.number(),
        };
        self.i += len;
        v
    }
    fn number(&mut self) -> J {
        let st = self.i;
        while self.i < self.s.len() && b"-+.eE0123456789".contains(&self.s[self.i]) {
            self.i += 1;
        }
        J::Num(
            std::str::from_utf8(&self.s[st..self.i])
                .unwrap()
                .parse()
                .unwrap(),
        )
    }
}

impl J {
    fn get(&self, k: &str) -> &J {
        match self {
            J::Obj(m) => m.get(k).unwrap_or_else(|| panic!("ITF: no field {k}")),
            _ => panic!("ITF: not an object"),
        }
    }
    fn int(&self) -> i64 {
        match self {
            J::Num(n) => *n as i64,
            J::Obj(m) => match m.get("#bigint") {
                Some(J::Str(s)) => s.parse().unwrap(),
                _ => panic!("ITF: not an int"),
            },
            _ => panic!("ITF: not an int"),
        }
    }
    fn bool(&self) -> bool {
        matches!(self, J::Bool(true))
    }
    /// An ITF map {"#map": [[k, v], ...]} with integer keys and values.
    fn int_map(&self) -> BTreeMap<i64, i64> {
        let J::Arr(es) = self.get("#map") else {
            panic!("ITF: not a map")
        };
        es.iter()
            .map(|e| match e {
                J::Arr(kv) => (kv[0].int(), kv[1].int()),
                _ => panic!("ITF: map entry"),
            })
            .collect()
    }
}

// ---- the real side ----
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

/// The model's header value of record `rec`: 0 invalid, 1 the old version, 2 the new.
fn header_class(s: &mut RamStore, rec: u32) -> i64 {
    let p = s.partition(rec).unwrap();
    let h = Header::parse(&s.header(rec).unwrap());
    if !h.valid_for(&p) {
        0
    } else if h.version == OLD {
        1
    } else if h.version == NEW {
        2
    } else {
        panic!("record {rec}: version {:#x}", h.version)
    }
}

fn word(b: &[u8], i: usize) -> Option<u32> {
    b.get(4 * i..4 * i + 4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

/// The model's request (cmd, p, k, sumOk, contentOk) for this crate.
fn request(new: &hxpkg::Package, picks: &J) -> HxReq {
    let cmd = picks.get("cmd").int() as u32;
    let p = picks.get("p").int() as u32;
    no_operand(cmd).unwrap_or_else(|| with_operand(new, cmd, p))
}

fn no_operand(cmd: u32) -> Option<HxReq> {
    match cmd {
        1 => Some(HxReq::Hello),
        2 => Some(HxReq::Begin),
        3 => Some(HxReq::Info),
        6 => Some(HxReq::Open),
        8 => Some(HxReq::Abort),
        9 => Some(HxReq::Finish),
        _ => None,
    }
}

fn with_operand(new: &hxpkg::Package, cmd: u32, p: u32) -> HxReq {
    let rec = |i: u32| new.archive.records.iter().find(|r| r.index == i).unwrap();
    match cmd {
        4 => HxReq::PartitionInfo { index: p },
        5 => HxReq::Select(Descriptor::from_record(rec(p))),
        7 => {
            // the content of the record the unit has open is not known here: the chunk is
            // that of the selected record in the model; take it from the trace (`sel`)
            unreachable!()
        }
        10 => HxReq::End { flag: 0, extra: 0 },
        _ => panic!("model command {cmd}"),
    }
}

/// The model's one chunk k of record `rec` as this crate's chunk requests: the record's n real
/// chunks numbered k·n + j (so a wrong model number is a wrong real one). A wrong Fletcher pair
/// (`sumOk` false) sends only the first, which is discarded as in the model; `contentOk` false
/// changes a word of the first with a matching pair.
fn chunk(new: &hxpkg::Package, rec: u32, picks: &J) -> Vec<HxReq> {
    let r = new.archive.records.iter().find(|r| r.index == rec).unwrap();
    let cs = chunks(r, MAX_WORDS as usize);
    let n = cs.len() as u32;
    let k = picks.get("k").int() as u32;
    let mut out = Vec::new();
    for (j, c) in cs.into_iter().enumerate() {
        let (fletcher, words, bad) = model_chunk(c, j == 0, picks);
        out.push(HxReq::Chunk {
            number: k * n + j as u32,
            fletcher,
            words,
        });
        if bad {
            break;
        }
    }
    out
}

/// A real chunk's pair and words as the model picks them (only the `first` is changed), and
/// whether its pair is wrong.
fn model_chunk(c: HxReq, first: bool, picks: &J) -> (hxpkg::checksum::Fletcher, Vec<u32>, bool) {
    let HxReq::Chunk {
        mut fletcher,
        mut words,
        ..
    } = c
    else {
        unreachable!()
    };
    if first && !picks.get("contentOk").bool() {
        words[8] ^= 0x0100_0000;
        let mut f = hxpkg::checksum::Fletcher::new();
        for w in &words {
            f.update(&w.to_le_bytes());
        }
        fletcher = f;
    }
    let bad = first && !picks.get("sumOk").bool();
    if bad {
        fletcher.a ^= 1;
    }
    (fletcher, words, bad)
}

fn traces() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/traces");
    let mut v: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    v.sort();
    v
}

/// One step of a trace: its context for messages, the unit state before it, the state after
/// it and the model's picks.
struct Step<'a> {
    ctx: &'a str,
    prev: &'a J,
    s: &'a J,
    picks: &'a J,
}

/// The real side of a replay: the service and its store, against the new package, and what it answered.
struct Replay<'a> {
    seen: Seen,
    new: &'a hxpkg::Package,
    store: RamStore,
    svc: Service,
}

impl Replay<'_> {
    fn step(&mut self, st: &Step) {
        let J::Str(a) = st.s.get("action") else {
            panic!("{}: action", st.ctx)
        };
        match a.as_str() {
            "hostAny" => self.host_any(st),
            "powerCut" => self.power_cut(st),
            a => panic!("{}: action {a}", st.ctx),
        }
        let hdr = st.s.get("unit").get("hdr").int_map();
        for rec in 0..NP {
            assert_eq!(
                header_class(&mut self.store, rec),
                hdr[&(rec as i64)],
                "{}: record {rec} header",
                st.ctx
            );
        }
    }

    fn host_any(&mut self, st: &Step) {
        let ctx = st.ctx;
        let cmd = st.picks.get("cmd").int();
        let qs = self.requests(cmd, st);
        let (reply, o) = self.send(&qs);
        // cmd 10 in the active state resets the unit (model: powerOn + start-up)
        let model_reset = cmd == 10 && st.prev.get("active").bool();
        let want = check_reply(st, cmd, (&reply, o.end));
        self.seen.insert((cmd, want));
        if o.end {
            self.svc.new_session(); // the host closes the stream and opens a new one
        }
        assert_eq!(o.reset, model_reset, "{ctx}: reset");
        if o.reset {
            self.svc = Service::new();
            let m = startup::mode(&mut self.store, false);
            assert_eq!(
                m == Mode::Normal,
                st.s.get("mode").int() == 1,
                "{ctx}: mode {m:?}"
            );
        }
    }

    /// The model's request as this crate's: a chunk carries the content of the record the
    /// unit has open (model `openP` before the step).
    fn requests(&self, cmd: i64, st: &Step) -> Vec<HxReq> {
        if cmd != 7 {
            return vec![request(self.new, st.picks)];
        }
        let open = st.prev.get("openP").int();
        chunk(self.new, if open >= 0 { open as u32 } else { 0 }, st.picks)
    }

    /// Feed the requests until one ends the session or resets: the last reply and outcome.
    fn send(&mut self, qs: &[HxReq]) -> (Vec<u8>, ohfw_update::service::Outcome) {
        let (mut reply, mut o) = (Vec::new(), ohfw_update::service::Outcome::default());
        for q in qs {
            let (r, oo) = self.svc.feed(&mut self.store, &q.encode());
            reply = r;
            o = oo;
            if o.end || o.reset {
                break;
            }
        }
        (reply, o)
    }

    fn power_cut(&mut self, st: &Step) {
        self.svc = Service::new();
        let forced = st.picks.get("forced").bool();
        let m = startup::mode(&mut self.store, forced);
        let model = st.s.get("mode").int();
        assert_eq!(
            m == Mode::Normal,
            model == 1,
            "{}: start-up mode {m:?}, model {model}",
            st.ctx
        );
    }
}

/// The commands and their replies in the traces.
type Seen = BTreeSet<(i64, Want)>;

/// What the model answers to a request.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Want {
    /// These bytes and no others.
    Bytes(Vec<u8>),
    /// A chunk with a wrong number: the answer comes after its head, the rest of it is noise.
    BadSequence,
    /// Status, version and refusal of a partition.
    Info([u32; 3]),
    /// No reply, and the session ends.
    Ends,
}

fn words(ws: &[u32]) -> Want {
    Want::Bytes(ws.iter().flat_map(|w| w.to_le_bytes()).collect())
}

/// The reply of the model's `handle`; a command it does not know fails.
fn model_reply(st: &Step, cmd: i64) -> Want {
    match cmd {
        1..=4 => model_query(st, cmd),
        5..=10 if st.prev.get("active").bool() => model_active(st, cmd),
        5..=10 => Want::Ends,
        _ => panic!("{}: the model has no command {cmd}", st.ctx),
    }
}

fn model_query(st: &Step, cmd: i64) -> Want {
    match cmd {
        1 => Want::Bytes(proto::PROTOCOL_ID.to_vec()),
        2 => words(&[0]),
        3 => words(&proto::INFO_BLOCK),
        _ => model_info(st),
    }
}

fn model_active(st: &Step, cmd: i64) -> Want {
    match cmd {
        5 => model_select(st),
        6 => model_open(st),
        7 => model_chunk_reply(st),
        8 => Want::Bytes(Vec::new()),
        9 => model_finish(st),
        _ => words(&[0; 3]),
    }
}

/// A partition is open for a chunk or a finish.
fn is_open(st: &Step) -> bool {
    st.prev.get("openP").int() >= 0
}

fn model_accepted() -> Want {
    let table: Vec<u32> = [1].into_iter().chain(proto::SELECT_TABLE).collect();
    words(&table)
}

/// The twin rule (model `twinRefuseIn`).
fn is_refused(st: &Step, p: i64) -> bool {
    let hdr = st.prev.get("hdr").int_map();
    p <= 1 && hdr[&p] != 0 && hdr[&(1 - p)] == 0
}

/// The model's headers are zeroed or valid.
fn model_info(st: &Step) -> Want {
    let p = st.picks.get("p").int();
    let h = st.prev.get("hdr").int_map()[&p] as usize;
    Want::Info([
        // spec 08 §7.4: 1 valid, 4 zeroed
        [4, 1, 1][h],
        [0, OLD, NEW][h],
        u32::from(is_refused(st, p)),
    ])
}

fn model_select(st: &Step) -> Want {
    if is_refused(st, st.picks.get("p").int()) {
        return words(&[0, u32::MAX]);
    }
    model_accepted()
}

fn model_open(st: &Step) -> Want {
    // only directly after an accepted select, with the twin rule checked again
    if !st.prev.get("armed").bool() || is_refused(st, st.prev.get("sel").int()) {
        return Want::Ends;
    }
    words(&[proto::ST_OK])
}

fn model_chunk_reply(st: &Step) -> Want {
    if !is_open(st) {
        Want::Ends
    } else if st.picks.get("k").int() != st.prev.get("next").int() {
        Want::BadSequence
    } else if !st.picks.get("sumOk").bool() {
        words(&[proto::ST_BAD_CHECKSUM, 0])
    } else {
        words(&[proto::ST_OK, 0])
    }
}

fn model_finish(st: &Step) -> Want {
    if !is_open(st) {
        return Want::Ends;
    }
    let is_whole = st.prev.get("stored").int() >= 1 && st.prev.get("content").bool();
    words(&[if is_whole {
        proto::ST_OK
    } else {
        proto::ST_VERIFY_FAILED
    }])
}

/// The reply and the end of the session are the model's.
fn check_reply(st: &Step, cmd: i64, (reply, ends): (&[u8], bool)) -> Want {
    let want = model_reply(st, cmd);
    let got = match want {
        Want::Info(_) => Want::Info([0, 1, 5].map(|i| word(reply, i).unwrap_or(u32::MAX))),
        Want::BadSequence if word(reply, 0) == Some(proto::ST_BAD_SEQUENCE) => return want,
        _ if ends && reply.is_empty() => Want::Ends,
        _ => Want::Bytes(reply.to_vec()),
    };
    assert_eq!(got, want, "{}: reply to command {cmd}", st.ctx);
    assert_eq!(ends, want == Want::Ends, "{}: end of the session", st.ctx);
    want
}

/// The store with the old package installed.
fn installed(old: &hxpkg::Package) -> RamStore {
    let mut store = RamStore::new(parts());
    for r in old.archive.records.iter() {
        let p = hxpkg::partition::for_record(r.index).unwrap();
        store.poke(p.header_lba * SECTOR, &r.partition_bytes());
    }
    store
}

/// Replay one trace file; the replies in it.
fn replay_file(f: &PathBuf, old: &hxpkg::Package, new: &hxpkg::Package) -> Seen {
    let name = f.file_name().unwrap().to_string_lossy().to_string();
    let t = P {
        s: &fs::read(f).unwrap(),
        i: 0,
    }
    .value();
    let J::Arr(states) = t.get("states") else {
        panic!("{name}: states")
    };
    let mut r = Replay {
        new,
        store: installed(old),
        svc: Service::new(),
        seen: Seen::new(),
    };
    for (i, s) in states.iter().enumerate().skip(1) {
        let ctx = format!("{name} step {i}");
        let picks = s.get("picks");
        let prev = states[i - 1].get("unit");
        r.step(&Step {
            ctx: &ctx,
            prev,
            s,
            picks,
        });
    }
    r.seen
}

#[test]
// TRLC-LINKS: REQ-FW-040, REQ-FW-041, REQ-FW-042, REQ-FW-043, REQ-FW-045
fn replay_quint_unit_traces() {
    let (old, new) = (pkg(OLD), pkg(NEW));
    let files = traces();
    assert!(!files.is_empty());
    let seen: Seen = files
        .iter()
        .flat_map(|f| replay_file(f, &old, &new))
        .collect();
    // how many different replies the model has to each command, and the traces show every one
    let kinds = [1, 1, 1, 4, 3, 2, 4, 2, 3, 2];
    for (cmd, n) in (1..).zip(kinds) {
        let of_cmd: Vec<_> = seen.iter().filter(|s| s.0 == cmd).collect();
        assert_eq!(of_cmd.len(), n, "command {cmd}: {of_cmd:?}");
    }
}
