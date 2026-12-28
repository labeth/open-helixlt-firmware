//! The whole service in the M4 program's heap: its allocator over a region of the same size. A
//! PC's pointers and lengths are larger, so the unit needs less.
use linked_list_allocator::Heap;
use ohfw_rescue::diag::{Op, Request, Status, PORT};
use ohfw_rescue::link::{Link, Packet};
use ohfw_rescue::server::{Server, Unit, HEAP_AT};
use ohfw_update::fletcher::Fletcher;
use ohfw_update::pipe::{
    pack, split, Message, F_ACK, F_DATA, F_OPEN, SERVICE_PORT, SERVICE_UPDATE, T_OPEN, T_SEGMENT,
};
use ohfw_update::proto::MAX_WORDS;
use ohfw_update::sector::{PartitionDevice, SectorStore};
use ohfw_update::store::{CopyState, Partition, StoreError};
use ohfw_update::Service;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ptr::{null_mut, NonNull};
use std::sync::Mutex;

const SIZE: usize = HEAP_AT.end - HEAP_AT.start;

#[repr(align(16))]
struct Region(#[allow(dead_code)] [u8; SIZE]);
static mut REGION: Region = Region([0; SIZE]);

struct Bounded(Mutex<(Heap, usize)>);

#[global_allocator]
static ALLOC: Bounded = Bounded(Mutex::new((Heap::empty(), 0)));

thread_local! {
    /// The service runs: what it allocates comes from the region.
    static IN_SERVICE: Cell<bool> = const { Cell::new(false) };
}

// SAFETY: the region is handed out by its allocator only, everything else by the system's.
unsafe impl GlobalAlloc for Bounded {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !IN_SERVICE.with(Cell::get) {
            // SAFETY: the caller's layout, handed on.
            return unsafe { System.alloc(l) };
        }
        let mut h = self.0.lock().unwrap();
        if h.0.size() == 0 {
            // SAFETY: once, and nothing else refers to the region.
            unsafe { h.0.init((&raw mut REGION).cast(), SIZE) };
        }
        let p = h.0.allocate_first_fit(l);
        h.1 = h.1.max(h.0.used());
        p.map_or(null_mut(), NonNull::as_ptr)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let first = (&raw const REGION) as usize;
        if !(first..first + SIZE).contains(&(p as usize)) {
            // SAFETY: from `System.alloc` with this layout.
            return unsafe { System.dealloc(p, l) };
        }
        let mut h = self.0.lock().unwrap();
        // SAFETY: allocated from this heap with the same layout.
        unsafe { h.0.deallocate(NonNull::new(p).unwrap(), l) };
    }
}

fn service<T>(f: impl FnOnce() -> T) -> T {
    IN_SERVICE.with(|s| s.set(true));
    let r = f();
    IN_SERVICE.with(|s| s.set(false));
    r
}

/// Most bytes in use since the last call.
fn peak() -> usize {
    let mut h = ALLOC.0.lock().unwrap();
    let (used, peak) = (h.0.used(), h.1);
    h.1 = used;
    peak
}

/// A card that takes everything.
#[derive(Default)]
struct Card {
    taken: u64,
}

impl PartitionDevice for Card {
    fn partition(&self, record: u32) -> Option<Partition> {
        (record < 16).then_some(Partition {
            record,
            header_lba: 1 + u64::from(record) * 0x1000,
            capacity: 0xFFF,
        })
    }
    fn header(&mut self, _: u32) -> Result<[u8; 16], StoreError> {
        Ok([0; 16])
    }
    fn copy_state(&mut self, _: u32) -> CopyState {
        CopyState::Valid
    }
    fn open(&mut self, _: u32) -> Result<(), StoreError> {
        Ok(())
    }
    fn data(&mut self, _: u32, _: u64, bytes: &[u8]) -> Result<(), StoreError> {
        self.taken += bytes.len() as u64;
        Ok(())
    }
    fn read_data(&mut self, _: u32, _: u64, b: &mut [u8]) -> Result<(), StoreError> {
        b.fill(0);
        Ok(())
    }
    fn finish(&mut self, _: u32, _: &[u8; 16]) -> Result<(), StoreError> {
        Ok(())
    }
}

struct Pc {
    store: SectorStore<Card>,
    rx: Vec<u8>,
    tx: Vec<u8>,
}

impl Unit for Pc {
    type Store = SectorStore<Card>;
    fn store(&mut self) -> &mut Self::Store {
        &mut self.store
    }
    fn take(&mut self, to: &mut [u8]) {
        to.copy_from_slice(&self.rx[..to.len()]);
    }
    fn put(&mut self, t: &[u8]) {
        self.tx.clear();
        self.tx.extend_from_slice(t);
    }
    /// The longest answer: a piece of the loader, read twice.
    fn answer(&mut self, _: Op, _: &mut Service, out: &mut Vec<u8>) -> Status {
        (0..64).for_each(|_| out.extend([7; 4]));
        let mut again = Vec::new();
        (0..64).for_each(|_| again.extend([7; 4]));
        assert_eq!(*out, again);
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
    window: u16,
}

impl Bench {
    fn new() -> Self {
        let link = Link::default();
        link.reset(204_000_000);
        let pc = Pc {
            store: SectorStore::new(Card::default()),
            rx: Vec::new(),
            // not from the region, whoever fills it
            tx: Vec::with_capacity(512),
        };
        Bench {
            link,
            server: service(Server::new),
            pc,
            now: 0,
            window: 0x200,
        }
    }

    fn turn(&mut self) {
        self.now += 1;
        service(|| self.server.turn(&self.link, &mut self.pc, self.now));
    }

    fn deliver(&mut self, m: Message) -> bool {
        for t in pack(&[m], 512) {
            if !self.link.may_receive() {
                return false;
            }
            self.pc.rx = t;
            self.link.deliver(Packet {
                len: self.pc.rx.len(),
                more: false,
            });
        }
        true
    }

    fn collect(&mut self) -> Vec<Message> {
        let mut got = Vec::new();
        for _ in 0..12 {
            self.turn();
            if self.link.to_send().is_some() {
                got.extend(split(&self.pc.tx).0);
                self.link.sent();
            }
        }
        got
    }

    fn open(&mut self, host: u16, port: u16) -> Client {
        let mut body = (u32::from(self.window) << 16).to_le_bytes().to_vec();
        body.extend((u32::from(F_OPEN) << 24 | 1 << 8).to_le_bytes());
        body.extend([0; 4]);
        assert!(self.deliver(Message::new(T_OPEN, (host, port), body)));
        let got = self.collect();
        let unit = got.iter().find(|m| m.dst == host).unwrap().src;
        Client {
            host,
            unit,
            seq: 1,
            got: 0,
        }
    }

    fn segment(c: &mut Client, data: &[u8]) -> Message {
        c.seq = c.seq.wrapping_add(1);
        let flags = u32::from(F_DATA | F_ACK) << 24 | u32::from(c.seq) << 8;
        let mut body = flags.to_le_bytes().to_vec();
        body.extend(c.got.to_le_bytes());
        body.extend(data);
        Message::new(T_SEGMENT, (c.host, c.unit), body)
    }

    /// Send stream bytes; the stream bytes that come back.
    fn ask(&mut self, c: &mut Client, data: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for piece in data.chunks(256) {
            let m = Self::segment(c, piece);
            assert!(self.deliver(m));
            for m in self.collect().iter().filter(|m| m.src == c.unit) {
                bytes.extend_from_slice(&m.body[8..]);
                c.got += m.body.len() as u32 - 8;
            }
        }
        bytes
    }

    fn update(&mut self, host: u16) -> Client {
        let mut c = self.open(host, SERVICE_PORT);
        self.ask(&mut c, &[0, 0, 0, 0, 1, 0, 0, 0, SERVICE_UPDATE]);
        self.ask(&mut c, &[0, 0, 0, 0, 2, 0, 0, 0, 1, 1]);
        c
    }
}

fn cmd(c: u8, ws: &[u32]) -> Vec<u8> {
    let head = [0xAA, 0, 0, c];
    let words = ws.iter().flat_map(|w| w.to_le_bytes());
    head.into_iter().chain(words).collect()
}

/// Three of the largest chunks into record 2.
fn largest_chunks(b: &mut Bench, u: &mut Client) {
    let chunk = vec![0u32; MAX_WORDS];
    let n = 3 * MAX_WORDS as u32;
    let sum = Fletcher::of_words(&vec![0; n as usize]);
    b.ask(u, &cmd(2, &[]));
    let r = b.ask(u, &cmd(5, &[2, 0, n, sum.a, sum.b, 0, 0]));
    assert_eq!(r[0], 1, "selected");
    assert_eq!(b.ask(u, &cmd(6, &[])), [0; 4]);
    for k in 0..3 {
        let mut q = cmd(7, &[k, 0, 0, MAX_WORDS as u32]);
        q.extend(chunk.iter().flat_map(|w| w.to_le_bytes()));
        assert_eq!(b.ask(u, &q), [0; 8], "chunk {k}");
    }
    assert!(b.ask(u, &cmd(8, &[])).is_empty(), "abort");
}
// TRLC-LINKS: REQ-FW-041
/// 200 streams, then diagnostics and the largest chunks beside each other, twice.
#[test]
fn an_update_fits_the_heap() {
    let mut b = Bench::new();
    for round in 0..2 {
        for host in 0..200 {
            b.open(0x1040 + host % 64, SERVICE_PORT);
            b.now += 5000;
        }
        let mut u = b.update(0x1022);
        let mut d = b.open(0x1021, PORT);
        let request = Request {
            op: 3,
            seq: 1,
            args: [0; 3],
        };
        let r = b.ask(&mut d, &request.to_bytes());
        assert!(r.len() > 256, "{r:?}");
        largest_chunks(&mut b, &mut u);
        assert_eq!(
            b.pc.store.dev.taken,
            (round + 1) * (3 * 4 * MAX_WORDS as u64 - 512) / 512 * 512
        );
    }
    let update = peak();
    println!("an update: {update} of {SIZE} bytes");
    assert!(update < SIZE / 2, "{update}");
    drop(b);
    does_not_read();
}

/// A computer that asks and never reads, on every stream, with a chunk almost complete.
fn does_not_read() {
    for window in [0, 0xFFFF] {
        let mut b = Bench::new();
        b.window = window;
        let mut u = b.update(0x1022);
        let mut others: Vec<Client> = (0..3).map(|k| b.open(0x1030 + k, SERVICE_PORT)).collect();
        for c in &mut others {
            b.ask(c, &[0, 0, 0, 0, 1, 0, 0, 0, SERVICE_UPDATE]);
        }
        let mut d = b.open(0x1021, PORT);
        let mut q = cmd(7, &[0, 0, 0, MAX_WORDS as u32]);
        q.resize(20 + 4 * MAX_WORDS - 256, 0);
        b.ask(&mut u, &q);
        let request = Request {
            op: 3,
            seq: 1,
            args: [0; 3],
        };
        let echo = [2u8, 0, 0, 0, 0x40, 0, 0, 0];
        for k in 0..2000 {
            let m = match k % 8 {
                0 => Bench::segment(&mut u, &cmd(3, &[]).repeat(64)),
                1 => Bench::segment(&mut d, &request.to_bytes().repeat(12)),
                n => {
                    let mut f = echo.to_vec();
                    f.resize(72, 0);
                    Bench::segment(&mut others[n % 3], &f.repeat(3))
                }
            };
            b.deliver(m);
            b.turn();
        }
        let p = peak();
        println!("window {window}: {p} of {SIZE} bytes");
        assert!(p < SIZE * 3 / 4, "{p}");
    }
}
