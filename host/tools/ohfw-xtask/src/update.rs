// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Sessions with the update service in scenarios (`docs/host-testing.md` §2): a line
//! `TIME update pull N OUT` sends the first N requests of a session, does not read the last answer
//! and pulls the cable; `TIME update whole OUT` is the session to its end, and
//! `TIME update host FILE OUT` a session that writes the host image FILE to both of its records,
//! `TIME update write N FILE OUT` one that writes FILE to record N, and `TIME update open N FILE OUT` the
//! same session until the record is open. The firmware's own pipe runs beside it on this computer and says how many answers there are to read.
use helixlt_bsp::emmc_map::crc32;
use ohfw_update::fletcher::Fletcher;
use ohfw_update::pipe::{Device, Message, F_ACK, F_DATA, F_OPEN, SERVICE_PORT, T_OPEN, T_SEGMENT};
use ohfw_update::proto::{words, MAX_WORDS};
use ohfw_update::store::{Partition, RamStore, HEADER_MAGIC};
use std::path::PathBuf;

/// The computer's port, the same in every session.
const PORT: u16 = 0x1001;
/// The record that a session writes: a small one that is no program.
const RECORD: u32 = 12;
/// Data of the record, and what a transfer carries at most: less than the unit's window.
const DATA: [u8; 64] = [0x5A; 64];
const PIECE: usize = 200;
/// How long the unit may take for each KiB of a record, in ms, before the answer to its check is read: about 3
/// to take it and 2 to read it back three times. A transfer of the simulated computer gives up after 1 s, and a
/// script's `+TIME` counts from the time of the line before, not from when that line was done.
const RECORD_MS: usize = 6;
/// The first acknowledgement number of either side.
const ACK: u32 = 0x100;

/// A record as a session sends it: its header, the rest of the header's sector, its data.
// TRLC-LINKS: REQ-FW-024
fn record(data: &[u8]) -> Vec<u32> {
    let mut b = words(&[HEADER_MAGIC, 0x0001_0000, crc32(data), data.len() as u32]);
    b.resize(512, 0);
    b.extend(data);
    b.resize(b.len().next_multiple_of(4), 0);
    let (whole, _) = b.as_chunks::<4>();
    whole.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

// TRLC-LINKS: REQ-FW-024
fn command_words(c: u32, rest: &[u32]) -> Vec<u8> {
    words(&[&[c << 24 | 0xAA], rest].concat())
}

/// The command that lets the unit check a record.
const FINISH: u32 = 9;

/// Select, open, the data in chunks, finish.
// TRLC-LINKS: REQ-FW-024
fn write_record((number, data): (u32, &[u8])) -> Vec<Vec<u8>> {
    let r = record(data);
    let sum = Fletcher::of_words(&r);
    let select = [number, 0, r.len() as u32, sum.a, sum.b, 0, 0];
    let mut q = vec![command_words(5, &select), command_words(6, &[])];
    q.extend((0..).zip(r.chunks(MAX_WORDS)).map(|(k, ws)| {
        let sum = Fletcher::of_words(ws);
        command_words(7, &[&[k, sum.a, sum.b, ws.len() as u32], ws].concat())
    }));
    q.push(command_words(FINISH, &[]));
    q
}

/// What the computer sends after the stream is open, each answered by the unit.
// TRLC-LINKS: REQ-FW-024
fn requests(records: &[(u32, &[u8])]) -> Vec<Vec<u8>> {
    let service = |body: [u32; 3]| words(&body)[..9 + 3 * (body[1] as usize / 4)].to_vec();
    let mut q = vec![
        service([0, 1, 3]),
        service([0, 4, 0x5848]),
        command_words(1, &[]),
        command_words(2, &[]),
    ];
    q.extend(records.iter().flat_map(|r| write_record(*r)));
    q.push(command_words(10, &[0]));
    q
}

/// Requests until a record is open, with the stream's own opening.
const OPENED: usize = 7;

/// The small record of a session.
const SMALL: [(u32, &[u8]); 1] = [(RECORD, &DATA)];

/// The computer's end of a session, with the unit's pipe on this computer.
struct Talk {
    unit: Device,
    store: RamStore,
    number: u32,
    read: u32,
    /// Bytes sent since the last check of a record.
    unchecked: usize,
    /// The time of the next answer after the line before, in ms.
    wait: usize,
    lines: Vec<(usize, String)>,
    out: String,
}

impl Talk {
    // TRLC-LINKS: REQ-FW-024
    fn new(out: &str) -> Self {
        let part = |record: u32| {
            let p = hxpkg::partition::for_record(record)?;
            Some(Partition {
                record,
                header_lba: p.header_lba,
                capacity: p.capacity,
            })
        };
        let parts: Vec<Partition> = (0..16).filter_map(part).collect();
        let mut store = RamStore::new(parts.clone());
        // every partition is valid, as in the unit of a scenario: a host copy is not opened otherwise
        for p in parts {
            store.poke(
                p.header_lba * 512,
                &words(&[HEADER_MAGIC, 0x0001_0000, 0, 64]),
            );
        }
        Talk {
            unit: Device::new(),
            store,
            number: 1,
            read: 0,
            unchecked: 0,
            wait: 0,
            lines: Vec::new(),
            out: out.into(),
        }
    }

    /// Send one transfer; the answers of the unit to it are read with the next one.
    // TRLC-LINKS: REQ-FW-024
    fn send(&mut self, data: &[u8]) {
        let is_open = self.number == 1;
        let (ty, to, flags) = if is_open {
            (T_OPEN, SERVICE_PORT, F_OPEN)
        } else {
            (T_SEGMENT, 0x0380, F_DATA | F_ACK)
        };
        let mut body = words(&[
            0x0200_0000,
            u32::from(flags) << 24 | self.number << 8,
            ACK + self.read,
        ]);
        if !is_open {
            body.drain(..4);
        }
        body.extend(data);
        self.number += 1;
        let mut t = Vec::new();
        Message::new(ty, (PORT, to), body).encode(&mut t);
        self.unit.receive(&mut self.store, &t);
        let hex: String = t.iter().map(|b| format!("{b:02x}")).collect();
        self.lines.push((0, format!("usb bulk-out 0x01 {hex}\n")));
    }

    /// Send a request in its pieces, the answer to each read before the next.
    // TRLC-LINKS: REQ-FW-024
    fn ask(&mut self, request: &[u8]) {
        for piece in request.chunks(PIECE) {
            self.receive();
            self.send(piece);
        }
        self.unchecked += request.len();
        if request == command_words(FINISH, &[]) {
            self.wait = self.unchecked / 1024 * RECORD_MS;
            self.unchecked = 0;
        }
    }

    /// Read what the unit answered; the last answer stays in the file.
    // TRLC-LINKS: REQ-FW-024
    fn receive(&mut self) {
        for t in self.unit.transmit() {
            let head = |m: &Message| if m.mtype == T_OPEN { 12 } else { 8 };
            let messages = ohfw_update::pipe::split(&t).0;
            let data: usize = messages.iter().map(|m| m.body.len() - head(m)).sum();
            self.read += data as u32;
            let wait = std::mem::take(&mut self.wait);
            self.lines
                .push((wait, format!("usb bulk-in 0x81 512 {}\n", self.out)));
        }
    }
}

/// The script lines of a session up to its `last`th request, whose answer stays unread.
// TRLC-LINKS: REQ-FW-024
fn session(requests: &[Vec<u8>], last: usize, out: &str) -> Vec<(usize, String)> {
    let mut t = Talk::new(out);
    t.send(&[]);
    for q in requests.iter().take(last - 1) {
        t.ask(q);
    }
    t.lines
}

/// A session to its end.
// TRLC-LINKS: REQ-FW-024
fn whole(records: &[(u32, &[u8])], out: &str) -> Vec<(usize, String)> {
    let q = requests(records);
    let mut l = session(&q, 1 + q.len(), out);
    l.push((0, format!("usb bulk-in 0x81 512 {out}\n")));
    l
}

// TRLC-LINKS: REQ-FW-024
fn pull(n: usize, out: &str) -> Option<Vec<(usize, String)>> {
    let q = requests(&SMALL);
    if !(1..=1 + q.len()).contains(&n) {
        return None;
    }
    let mut l = session(&q, n, out);
    for x in ["unplug", "plug", &format!("enumerate {out}"), "config 1"] {
        l.push((0, format!("usb {x}\n")));
    }
    Some(l)
}

// TRLC-LINKS: REQ-FW-024
fn command(f: &[&str], out: &str) -> Option<Vec<(usize, String)>> {
    match f {
        ["pull", n] => pull(n.parse().ok()?, out),
        ["whole"] => Some(whole(&SMALL, out)),
        ["host", file] => {
            let image = std::fs::read(file).ok()?;
            Some(whole(&[(0, &image), (1, &image)], out))
        }
        ["write", record, file] => {
            let image = std::fs::read(file).ok()?;
            Some(whole(&[(record.parse().ok()?, &image)], out))
        }
        ["open", record, file] => {
            let image = std::fs::read(file).ok()?;
            let q = requests(&[(record.parse().ok()?, &image)]);
            let mut l = session(&q, OPENED, out);
            l.push((0, format!("usb bulk-in 0x81 512 {out}\n")));
            Some(l)
        }
        _ => None,
    }
}

/// The script lines of `COMMAND ... OUT`, with `@T` for the time of the first one. An unknown
/// command stays a line that the simulator refuses.
// TRLC-LINKS: REQ-FW-024
pub fn lines(f: &[&str], out: PathBuf) -> String {
    let all = f.split_last().and_then(|(o, c)| {
        let file = format!("{}-{o}", out.display());
        command(c, &file)
    });
    match all {
        Some(all) => {
            let line = |(k, (wait, l)): (usize, &(usize, String))| match (k, wait) {
                (0, _) => format!("@T {l}"),
                (_, 0) => format!("+0 {l}"),
                (_, ms) => format!("+{ms}ms {l}"),
            };
            all.iter().enumerate().map(line).collect()
        }
        None => format!("@T update {}\n", f.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session is taken to its end by the unit's own code, and what it writes is there.
    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-041
    fn a_whole_session_writes_its_record() {
        let mut t = Talk::new("x");
        t.send(&[]);
        for q in requests(&SMALL) {
            for piece in q.chunks(PIECE) {
                t.receive();
                assert!(!t.unit.reset);
                t.send(piece);
            }
        }
        assert!(t.unit.reset);
        let p = hxpkg::partition::for_record(RECORD).unwrap();
        assert_eq!(t.store.peek((p.header_lba + 1) * 512, 64), DATA);
        assert_eq!(
            t.store.peek(p.header_lba * 512, 4),
            HEADER_MAGIC.to_le_bytes()
        );
    }

    /// The unit's own code takes an image of more than one chunk for both host records.
    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-041
    fn a_host_image_is_written_twice() {
        let image: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
        let mut t = Talk::new("x");
        t.send(&[]);
        for q in requests(&[(0, &image), (1, &image)]) {
            for piece in q.chunks(PIECE) {
                t.receive();
                t.send(piece);
            }
        }
        assert!(t.unit.reset);
        for n in [0, 1] {
            let p = hxpkg::partition::for_record(n).unwrap();
            assert_eq!(t.store.peek((p.header_lba + 1) * 512, image.len()), image);
        }
    }

    /// The header of the opened record is zeros, and its data are the old ones.
    #[test]
    // TRLC-LINKS: REQ-FW-024, REQ-FW-041
    fn a_session_can_stop_at_the_open_record() {
        let mut t = Talk::new("x");
        t.send(&[]);
        for q in requests(&SMALL).iter().take(OPENED - 1) {
            t.receive();
            t.send(q);
        }
        let p = hxpkg::partition::for_record(RECORD).unwrap();
        assert_eq!(t.store.peek(p.header_lba * 512, 16), [0; 16]);
        assert_ne!(t.store.peek((p.header_lba + 1) * 512, 64), DATA);
    }

    /// The computer waits for the check of a large record, and only for that.
    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_large_record_gets_time_for_its_check() {
        let image = vec![7u8; 800 * 512];
        let waits = |records: &[(u32, &[u8])]| -> Vec<usize> {
            let l = whole(records, "x");
            l.iter().map(|l| l.0).filter(|w| *w > 0).collect()
        };
        let w = waits(&[(0, &image), (1, &image)]);
        assert_eq!(w.len(), 2);
        assert!(w.iter().all(|w| (2400..2500).contains(w)), "{w:?}");
        assert!(waits(&SMALL).is_empty());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_pull_leaves_the_last_answer_unread() {
        let lines = |f: &[&str]| lines(f, PathBuf::from("d/s"));
        let one = "@T usb bulk-out 0x01 0c0000280110ef03000000020001000100010000\n";
        let pull = "+0 usb unplug\n+0 usb plug\n+0 usb enumerate d/s-a\n+0 usb config 1\n";
        assert_eq!(lines(&["pull", "1", "a"]), format!("{one}{pull}"));
        let two = lines(&["pull", "2", "a"]);
        assert_eq!(two.matches("bulk-in").count(), 1, "{two}");
        let whole = lines(&["whole", "a"]);
        let sent = whole.matches("bulk-out").count();
        assert!(sent > 10, "{whole}");
        assert!(whole.ends_with("+0 usb bulk-in 0x81 512 d/s-a\n"));
        for wrong in [["pull", "0", "a"], ["pull", "11", "a"], ["push", "1", "a"]] {
            let l = lines(&wrong);
            assert_eq!(l, format!("@T update {}\n", wrong.join(" ")));
        }
    }
}
