//! The rules for the host copies, for opens, finishes and repeated chunks (spec 08 §7.4 and §7.8,
//! docs/rescue-image.md §4), beyond what a conforming updater does.
mod common;
use common::*;
use hxupdate::proto::{chunks, Descriptor, Request as HxReq};
use ohfw_update::proto::{ST_OK, ST_VERIFY_FAILED, ST_WRITE_ERROR};
use ohfw_update::sector::{PartitionDevice, SectorStore};
use ohfw_update::service::{refusal, Policy};
use ohfw_update::store::{Partition, RamStore, StoreError};
use ohfw_update::{PartStore, Service};

const RESCUE: Policy = Policy {
    keep_twin: true,
    prove_addressing: true,
    unlock: true,
    stay: true,
};

/// Whether select and open of `rec` are taken; both must say the same as cmd 4 (its reason).
fn opens(svc: &mut Service, s: &mut RamStore, rec: u32) -> (bool, u32) {
    let p = pkg(NEW);
    let (info, o) = ask(svc, s, &HxReq::PartitionInfo { index: rec });
    assert!(!o.end, "cmd 4 ends the session");
    let reason = word(&info, 5);
    ask(svc, s, &HxReq::Begin);
    let (r, o) = ask(svc, s, &select(&p, rec));
    assert!(!o.end);
    let selected = word(&r, 0) == 1;
    let (r, o) = ask(svc, s, &HxReq::Open);
    assert_eq!(selected, r == [0; 4], "open as select");
    assert_eq!(selected, !o.end);
    assert_eq!(selected, reason == refusal::NONE, "cmd 4 as select");
    (selected, reason)
}

/// Every row of the design's table, with each way a copy can be bad.
#[test]
// TRLC-LINKS: REQ-FW-043
fn host_copies_open_as_the_table_says() {
    use Damage::*;
    let invalid = [ZeroHeader, BadData, BadImage];
    let unreadable = [UnreadableHeader, UnreadableData];
    let old = pkg(OLD);
    let kinds = [
        Good,
        ZeroHeader,
        BadData,
        BadImage,
        UnreadableHeader,
        UnreadableData,
    ];
    for a in kinds {
        for b in kinds {
            for rec in [0, 1] {
                let (target, other) = if rec == 0 { (a, b) } else { (b, a) };
                let want = other == Good || invalid.contains(&target);
                let reason = match (want, unreadable.contains(&target)) {
                    (true, _) => refusal::NONE,
                    (_, true) if unreadable.contains(&other) => refusal::UNREADABLE,
                    _ => refusal::TWIN,
                };
                let mut s = installed(&old);
                set_copy(&mut s, 0, a);
                set_copy(&mut s, 1, b);
                let got = opens(&mut Service::new(), &mut s, rec);
                assert_eq!(got, (want, reason), "{a:?}/{b:?}: open {rec}");
                assert_eq!(s.writes.len(), usize::from(want));
            }
        }
    }
}

/// The other copy goes bad after the select: the open looks again, and writes nothing.
#[test]
// TRLC-LINKS: REQ-FW-043
fn an_open_checks_the_other_copy_again() {
    let p = pkg(NEW);
    let mut s = installed(&pkg(OLD));
    let mut svc = Service::new();
    ask(&mut svc, &mut s, &HxReq::Begin);
    let (r, _) = ask(&mut svc, &mut s, &select(&p, 0));
    assert_eq!(word(&r, 0), 1);
    set_copy(&mut s, 1, Damage::ZeroHeader);
    let (r, o) = ask(&mut svc, &mut s, &HxReq::Open);
    assert!(r.is_empty() && o.end);
    assert!(s.writes.is_empty());
}

/// Two bad copies: either is repaired first, then the other.
#[test]
// TRLC-LINKS: REQ-FW-043
fn two_bad_host_copies_are_repaired() {
    let new = pkg(NEW);
    for (first, second) in [(0, 1), (1, 0)] {
        let mut s = installed(&pkg(OLD));
        set_copy(&mut s, 0, Damage::ZeroHeader);
        set_copy(&mut s, 1, Damage::BadData);
        let mut svc = Service::new();
        for rec in [first, second] {
            assert_eq!(write_record(&mut svc, &mut s, &new, rec), Some(ST_OK));
            let b = record(&new, rec).partition_bytes();
            assert!(s.peek(at(rec), b.len()) == b);
        }
    }
}

/// Cmd 4 answers for every state of a copy, and for a data partition that cannot be read.
#[test]
// TRLC-LINKS: REQ-FW-041, REQ-FW-043
fn partition_info_never_ends_the_session() {
    use Damage::*;
    for (c, status, version) in [
        (Good, 1, OLD),
        (ZeroHeader, 4, 0),
        (BadData, 4, OLD),
        (BadImage, 4, OLD),
        (UnreadableHeader, 4, 0),
        (UnreadableData, 4, OLD),
    ] {
        let mut s = installed(&pkg(OLD));
        set_copy(&mut s, 1, c);
        let (r, o) = ask(
            &mut Service::new(),
            &mut s,
            &HxReq::PartitionInfo { index: 1 },
        );
        assert!(!o.end, "{c:?}");
        assert_eq!((word(&r, 0), word(&r, 1)), (status, version), "{c:?}");
    }
    let mut s = installed(&pkg(OLD));
    s.bad_headers.push(5);
    let (r, o) = ask(
        &mut Service::new(),
        &mut s,
        &HxReq::PartitionInfo { index: 5 },
    );
    assert!(!o.end);
    assert_eq!((word(&r, 0), word(&r, 5)), (4, refusal::NONE));
}

/// An open acts only directly after an accepted select of the same session.
#[test]
// TRLC-LINKS: REQ-FW-042, REQ-FW-043
fn an_open_needs_an_accepted_select_directly_before_it() {
    let p = pkg(NEW);
    let mut unknown = Descriptor::from_record(record(&p, 2));
    unknown.0[0] = 16;
    let between = [
        HxReq::Hello,
        HxReq::Begin,
        HxReq::Info,
        HxReq::PartitionInfo { index: 2 },
        HxReq::Progress {
            args: [0; 3],
            data: vec![1],
        },
        HxReq::Select(unknown),
    ];
    for q in between {
        let (mut s, mut svc) = (installed(&pkg(OLD)), Service::new());
        for q in [HxReq::Begin, select(&p, 2), q.clone()] {
            assert!(!ask(&mut svc, &mut s, &q).1.end);
        }
        let (r, o) = ask(&mut svc, &mut s, &HxReq::Open);
        assert!(o.end && r.is_empty(), "open after {q:?}");
        assert!(s.writes.is_empty());
    }
    // no select at all; a select of an earlier session; an open that was used already
    let (mut s, mut svc) = (installed(&pkg(OLD)), Service::new());
    ask(&mut svc, &mut s, &HxReq::Begin);
    assert!(ask(&mut svc, &mut s, &HxReq::Open).1.end);
    ask(&mut svc, &mut s, &select(&p, 2));
    svc.new_session();
    assert!(ask(&mut svc, &mut s, &HxReq::Open).1.end);
    assert!(s.writes.is_empty());
    ask(&mut svc, &mut s, &select(&p, 2));
    assert!(!ask(&mut svc, &mut s, &HxReq::Open).1.end);
    assert!(ask(&mut svc, &mut s, &HxReq::Open).1.end);
    assert_eq!(s.writes.len(), 1);
}

/// `p` with record `rec` changed by `f` (its bytes from the header sector on), as a descriptor and
/// words with matching Fletcher pairs.
fn altered(p: &hxpkg::Package, rec: u32, f: impl Fn(&mut Vec<u8>)) -> (Descriptor, Vec<u32>) {
    let mut b = record(p, rec).partition_bytes();
    f(&mut b);
    let ws: Vec<u32> = (0..b.len() / 4).map(|i| word(&b, i)).collect();
    let sum = ohfw_update::fletcher::Fletcher::of_words(&ws);
    let n = ws.len() as u32;
    (Descriptor([rec, 0, n, sum.a, sum.b, 0, 0]), ws)
}

fn send_altered(s: &mut RamStore, d: Descriptor, ws: &[u32]) -> Option<u32> {
    let mut svc = Service::new();
    ask(&mut svc, s, &HxReq::Begin);
    ask(&mut svc, s, &HxReq::Select(d));
    assert!(!ask(&mut svc, s, &HxReq::Open).1.end);
    for (k, c) in ws.chunks(1024).enumerate() {
        let sum = ohfw_update::fletcher::Fletcher::of_words(c);
        let q = HxReq::Chunk {
            number: k as u32,
            fletcher: hxpkg::checksum::Fletcher { a: sum.a, b: sum.b },
            words: c.to_vec(),
        };
        assert_eq!(word(&ask(&mut svc, s, &q).0, 0), ST_OK);
    }
    let (r, _) = ask(&mut svc, s, &HxReq::Finish);
    (!r.is_empty()).then(|| word(&r, 0))
}

fn put(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

/// The data arrive as the descriptor says, but the storage header or the host image is wrong:
/// cmd 9 answers "verify failed" and the header stays zero.
#[test]
// TRLC-LINKS: REQ-FW-042, REQ-FW-043
fn a_finish_checks_header_crc_and_image_before_the_header() {
    let p = pkg(NEW);
    let recrc = |b: &mut Vec<u8>| {
        let c = helixlt_bsp::emmc_map::crc32(&b[512..]);
        put(b, 8, c);
    };
    type Change<'a> = (&'a str, u32, Box<dyn Fn(&mut Vec<u8>) + 'a>);
    let cases: Vec<Change> = vec![
        ("storage CRC", 0, Box::new(|b| b[8] ^= 1)),
        ("storage CRC", 2, Box::new(|b| b[8] ^= 1)),
        ("header magic", 3, Box::new(|b| b[0] ^= 1)),
        ("header size", 3, Box::new(|b| b[12] ^= 4)),
        (
            "image magic",
            1,
            Box::new(|b| {
                b[512] ^= 1;
                recrc(b)
            }),
        ),
        (
            "image CRC",
            0,
            Box::new(|b| {
                b[512 + 0x40] ^= 1;
                recrc(b)
            }),
        ),
        (
            "image format",
            0,
            Box::new(|b| {
                put(b, 512 + 0x0C, 3);
                recrc(b)
            }),
        ),
        (
            "image word 0x28",
            0,
            Box::new(|b| {
                put(b, 512 + 0x28, 1);
                recrc(b)
            }),
        ),
    ];
    for (name, rec, f) in cases {
        let mut s = installed(&pkg(OLD));
        let (d, ws) = altered(&p, rec, f);
        let st = send_altered(&mut s, d, &ws);
        assert_eq!(st, Some(ST_VERIFY_FAILED), "{name}, record {rec}");
        assert_eq!(s.peek(at(rec), 16), [0; 16], "{name}: header zero");
        assert_eq!(s.writes.iter().filter(|w| w.header.is_some()).count(), 1);
    }
    let mut s = installed(&pkg(OLD));
    let (d, ws) = altered(&p, 0, |_| {});
    assert_eq!(send_altered(&mut s, d, &ws), Some(ST_OK));
}

/// A word count past the partition is refused at the finish without reading; one that wraps in
/// 32 bits is no exception.
#[test]
// TRLC-LINKS: REQ-FW-044
fn the_word_count_is_bounded_by_the_partition() {
    let p = pkg(NEW);
    let cap = hxpkg::partition::for_record(2).unwrap().capacity as u32;
    for n in [(cap + 1) * 128 + 1, 0x4000_0004, u32::MAX] {
        let mut s = installed(&pkg(OLD));
        let (mut d, ws) = altered(&p, 2, |_| {});
        d.0[2] = n;
        s.bad_data.push(2); // a read would end the session
        assert_eq!(
            send_altered(&mut s, d, &ws),
            Some(ST_VERIFY_FAILED),
            "{n:#x}"
        );
        assert_eq!(s.peek(at(2), 16), [0; 16]);
    }
}

/// A chunk that the storage failed, chunk 0 with the held header included, can be sent again.
#[test]
// TRLC-LINKS: REQ-FW-041, REQ-FW-042
fn a_failed_chunk_can_be_repeated() {
    let p = pkg(NEW);
    let mut s = installed(&pkg(OLD));
    let mut svc = Service::new();
    for q in [HxReq::Begin, select(&p, 0), HxReq::Open] {
        assert!(!ask(&mut svc, &mut s, &q).1.end);
    }
    for q in chunks(record(&p, 0), 300) {
        s.fail_writes = true;
        for _ in 0..2 {
            assert_eq!(word(&ask(&mut svc, &mut s, &q).0, 0), ST_WRITE_ERROR);
        }
        s.fail_writes = false;
        assert_eq!(word(&ask(&mut svc, &mut s, &q).0, 0), ST_OK);
    }
    assert_eq!(word(&ask(&mut svc, &mut s, &HxReq::Finish).0, 0), ST_OK);
    let b = record(&p, 0).partition_bytes();
    assert!(s.peek(at(0), b.len()) == b);
}

/// One data partition whose device fails the calls listed in `fail` (counted from 0).
struct Flaky {
    image: Vec<u8>,
    calls: usize,
    fail: Vec<usize>,
}

impl PartitionDevice for Flaky {
    fn partition(&self, record: u32) -> Option<Partition> {
        parts().into_iter().find(|p| p.record == record)
    }
    fn header(&mut self, _: u32) -> Result<[u8; 16], StoreError> {
        Ok([0; 16])
    }
    fn open(&mut self, _: u32) -> Result<(), StoreError> {
        Ok(())
    }
    fn data(&mut self, _: u32, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        assert_eq!(offset as usize, self.image.len(), "in order, nothing twice");
        self.calls += 1;
        if self.fail.contains(&(self.calls - 1)) {
            return Err(StoreError::Write);
        }
        self.image.extend_from_slice(bytes);
        Ok(())
    }
    fn read_data(&mut self, _: u32, o: u64, buf: &mut [u8]) -> Result<(), StoreError> {
        let from = o as usize;
        buf.copy_from_slice(&self.image[from..from + buf.len()]);
        Ok(())
    }
    fn finish(&mut self, _: u32, _: &[u8; 16]) -> Result<(), StoreError> {
        Ok(())
    }
}

/// The same on the sector store: whatever part of a write reached the device, the repeated write
/// goes on from there; another write in between is refused.
#[test]
// TRLC-LINKS: REQ-FW-042, REQ-FW-044
fn a_failed_sector_write_can_be_repeated() {
    let image: Vec<u8> = (0..5000u32).map(|i| ((i * 7) >> 3) as u8).collect();
    for step in [4usize, 100, 512, 700, 1300, 5000] {
        for fail in 0..12 {
            let dev = Flaky {
                image: Vec::new(),
                calls: 0,
                fail: vec![fail, fail + 1],
            };
            let mut st = SectorStore::new(dev);
            st.open(2).unwrap();
            assert_eq!(st.write(2, 0, &[0; 0x1F0]), Ok(()));
            let mut failed = 0;
            for (i, b) in image.chunks(step).enumerate() {
                let off = 0x1F0 + (i * step) as u64;
                while st.write(2, off, b).is_err() {
                    failed += 1;
                    assert!(failed <= 2);
                    let next = off + b.len() as u64;
                    assert_eq!(st.write(2, next, b), Err(StoreError::Refused));
                }
            }
            // the partial last sector goes out at the first read back
            let mut back = vec![0; image.len()];
            while st.read(2, 0x1F0, &mut back).is_err() {
                failed += 1;
                assert!(failed <= 2);
            }
            assert!(
                back == image && st.dev.image == image,
                "step {step}, fail {fail}"
            );
        }
    }
}

/// A store whose record 0 keeps its twin, and whose addressing may be unproven.
struct Tagged {
    ram: RamStore,
    tag: bool,
    proven: bool,
}

impl PartStore for Tagged {
    fn partition(&self, r: u32) -> Option<Partition> {
        self.ram.partition(r)
    }
    fn header(&mut self, r: u32) -> Result<[u8; 16], StoreError> {
        self.ram.header(r)
    }
    fn keeps_twin(&mut self, r: u32) -> bool {
        self.tag && r == 0
    }
    fn addressing_proven(&mut self) -> bool {
        self.proven
    }
    fn open(&mut self, r: u32) -> Result<(), StoreError> {
        self.ram.open(r)
    }
    fn write(&mut self, r: u32, o: u64, b: &[u8]) -> Result<(), StoreError> {
        self.ram.write(r, o, b)
    }
    fn read(&mut self, r: u32, o: u64, b: &mut [u8]) -> Result<(), StoreError> {
        self.ram.read(r, o, b)
    }
    fn commit_header(&mut self, r: u32, h: &[u8; 16]) -> Result<(), StoreError> {
        self.ram.commit_header(r, h)
    }
}

/// The rescue image's extra rules, each with its reason, and none of them in the normal firmware.
#[test]
// TRLC-LINKS: REQ-FW-043, REQ-FW-044
fn policy_refusals() {
    let store = |tag, proven, a, b| {
        let mut ram = installed(&pkg(OLD));
        set_copy(&mut ram, 0, a);
        set_copy(&mut ram, 1, b);
        Tagged { ram, tag, proven }
    };
    use Damage::*;
    let check = |policy, s: &mut Tagged, rec, want| {
        let got = Service::with_policy(policy).refusal(s, rec);
        assert_eq!(got, want, "{policy:?} record {rec}");
    };
    // record 1 valid: kept only if record 0 carries the tag
    check(RESCUE, &mut store(true, true, Good, Good), 1, refusal::KEPT);
    check(RESCUE, &mut store(true, true, Good, Good), 0, refusal::NONE);
    check(
        RESCUE,
        &mut store(false, true, Good, Good),
        1,
        refusal::NONE,
    );
    for bad in [ZeroHeader, BadData, UnreadableHeader, UnreadableData] {
        check(RESCUE, &mut store(true, true, Good, bad), 1, refusal::NONE);
    }
    for rec in 0..16 {
        let mut s = store(true, false, Good, Good);
        check(RESCUE, &mut s, rec, refusal::ADDRESSING);
        check(Policy::default(), &mut s, rec, refusal::NONE);
    }
}

/// Both copies unreadable: the unlock allows record 0 only, and only in the next session.
#[test]
// TRLC-LINKS: REQ-FW-043
fn unlock_allows_record_0_in_the_next_session() {
    let unreadable = || {
        let mut s = installed(&pkg(OLD));
        set_copy(&mut s, 0, Damage::UnreadableHeader);
        set_copy(&mut s, 1, Damage::UnreadableData);
        s
    };
    let locked = (false, refusal::UNREADABLE);
    let mut svc = Service::with_policy(RESCUE);
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), locked);
    assert!(svc.must_stay(), "unreadable is not good");
    svc.unlock();
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), locked, "the old one");
    svc.new_session(); // the update session that uses it starts
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), (true, refusal::NONE));
    assert_eq!(opens(&mut svc, &mut unreadable(), 1), locked);
    svc.end_session();
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), locked);
    // one that was there before, with a client that is gone, makes room for the next
    svc.new_session();
    svc.unlock();
    svc.end_session();
    svc.new_session();
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), (true, refusal::NONE));
    svc.end_session();
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), locked);
    svc.unlock();
    svc.usb_reset();
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), locked);
    // the normal firmware has no unlock
    let mut svc = Service::new();
    svc.unlock();
    assert_eq!(opens(&mut svc, &mut unreadable(), 0), locked);
}

/// Cmd 10 with record 0 open or invalid: no reply and no reset under the policy; the vendor
/// behaviour without it.
#[test]
// TRLC-LINKS: REQ-FW-041, REQ-FW-043
fn no_reset_while_record_0_is_not_valid() {
    let end = HxReq::End { flag: 0, extra: 0 };
    for (policy, stays) in [(RESCUE, true), (Policy::default(), false)] {
        let p = pkg(NEW);
        let (mut s, mut svc) = (installed(&pkg(OLD)), Service::with_policy(policy));
        assert!(!svc.must_stay(), "not looked at yet");
        for q in [HxReq::Begin, select(&p, 0), HxReq::Open] {
            ask(&mut svc, &mut s, &q);
        }
        assert!(svc.must_stay());
        let (r, o) = ask(&mut svc, &mut s, &end);
        assert_eq!((r.is_empty(), o.reset, o.end), (stays, !stays, stays));
        assert_eq!(write_record(&mut svc, &mut s, &p, 0), Some(ST_OK));
        assert!(!svc.must_stay());
        let (r, o) = ask(&mut svc, &mut s, &end);
        assert_eq!((r.len(), o.reset), (12, true));
    }
}
