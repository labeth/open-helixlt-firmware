//! The counterexample of the Quint model to spec 08 §7.4 as written: an arbitrary host must not be
//! able to invalidate both host copies.
mod common;
use hxupdate::proto::{Descriptor, Request as HxReq};
use ohfw_update::store::{Header, PartStore, Partition, RamStore, SECTOR};
use ohfw_update::Service;

fn store_with_valid_hosts() -> RamStore {
    let parts: Vec<Partition> = (0..16)
        .map(|r| {
            let p = hxpkg::partition::for_record(r).unwrap();
            Partition {
                record: r,
                header_lba: p.header_lba,
                capacity: p.capacity,
            }
        })
        .collect();
    let mut s = RamStore::new(parts);
    let pkg = common::pkg(0x0001_0000);
    for r in pkg.archive.records.iter() {
        let p = hxpkg::partition::for_record(r.index).unwrap();
        s.poke(p.header_lba * SECTOR, &r.partition_bytes());
    }
    s
}

fn host_valid(s: &mut RamStore, rec: u32) -> bool {
    let p = s.partition(rec).unwrap();
    Header::parse(&s.header(rec).unwrap()).valid_for(&p)
}

#[test]
// TRLC-LINKS: REQ-FW-043
fn an_arbitrary_host_cannot_invalidate_both_host_copies() {
    let mut s = store_with_valid_hosts();
    let pkg = common::pkg(0x0002_0000);
    let r1 = pkg.archive.records.iter().find(|r| r.index == 1).unwrap();
    let mut svc = Service::new();
    for q in [
        HxReq::Hello,
        HxReq::Begin,
        HxReq::Select(Descriptor::from_record(r1)),
        HxReq::Open,
        HxReq::End { flag: 0, extra: 0 },
    ] {
        svc.feed(&mut s, &q.encode());
    }
    assert!(!host_valid(&mut s, 1), "record 1 opened (zeroed)");
    // reset: volatile state gone, a new session opens with no select (acts on record 0)
    let mut svc = Service::new();
    for q in [HxReq::Begin, HxReq::Open, HxReq::Open] {
        svc.feed(&mut s, &q.encode());
        svc.new_session();
    }
    assert!(
        host_valid(&mut s, 0),
        "record 0 must stay valid while its twin is invalid"
    );
}
