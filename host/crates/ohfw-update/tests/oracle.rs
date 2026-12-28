//! Oracle tests against the SDK's hxupdate reference unit (the model of the unit with the maker's firmware, spec
//! 08 §7) with hxpkg packages: the same request stream the vendor's updater sends goes to both,
//! replies and stored partitions must match after every request; then a power cut after
//! every single write, with the §7.8 invariants checked and a re-run from update mode.
mod common;
use common::pkg;
use hxupdate::proto::{chunks, Descriptor, Request as HxReq, MAX_WORDS};
use hxupdate::unit::{LoaderPolicy, Unit};
use ohfw_update::invariants;
use ohfw_update::startup::{self, Mode};
use ohfw_update::store::{Partition, RamStore, SECTOR};
use ohfw_update::Service;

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

/// The stored bytes of every record as the package puts them (header sector on).
fn expected(p: &hxpkg::Package) -> Vec<Vec<u8>> {
    let mut v = vec![Vec::new(); 16];
    for r in p.archive.records.iter() {
        v[r.index as usize] = r.partition_bytes();
    }
    v
}

/// What the updater learns from a unit before writing (hxupdate `inspect`), asked of our own
/// service: hello, info and the 16 partition infos, decoded with hxupdate's reply decoder.
fn inspect(store: &mut RamStore) -> hxupdate::client::UnitInfo {
    use hxupdate::proto::{Reply, CMD_HELLO, CMD_INFO, CMD_PARTITION_INFO};
    let mut svc = Service::new();
    let mut ask = |q: HxReq, cmd: u8| {
        let (b, _) = svc.feed(store, &q.encode());
        Reply::decode(cmd, &b).unwrap().unwrap().0
    };
    let Reply::Hello(protocol_id) = ask(HxReq::Hello, CMD_HELLO) else {
        panic!()
    };
    let Reply::Info(info) = ask(HxReq::Info, CMD_INFO) else {
        panic!()
    };
    let partitions = (0..16)
        .map(
            |i| match ask(HxReq::PartitionInfo { index: i }, CMD_PARTITION_INFO) {
                Reply::PartitionInfo(p) => Some(p),
                _ => panic!(),
            },
        )
        .collect();
    hxupdate::client::UnitInfo {
        protocol_id,
        info,
        partitions,
    }
}

/// The request sequence of the maker's update program for a whole package (seen in USB recordings of one
/// unit; spec 08 §7.6 allows it), with the partitions in the order the client chooses for this unit
/// (`unit`: an interrupted earlier update's invalid copy first).
fn session_for(p: &hxpkg::Package, unit: Option<&hxupdate::client::UnitInfo>) -> Vec<HxReq> {
    let mut q = vec![HxReq::Hello, HxReq::Info, HxReq::Begin];
    for i in 0..16 {
        q.push(HxReq::PartitionInfo { index: i });
    }
    for rec in hxupdate::client::write_order(p, unit) {
        let r = p.archive.records.iter().find(|r| r.index == rec).unwrap();
        q.push(HxReq::Select(Descriptor::from_record(r)));
        q.push(HxReq::Open);
        q.extend(chunks(r, MAX_WORDS as usize));
        q.push(HxReq::Finish);
        q.push(HxReq::PartitionInfo { index: rec });
    }
    q.push(HxReq::End { flag: 0, extra: 0 });
    q
}

fn session(p: &hxpkg::Package) -> Vec<HxReq> {
    session_for(p, None)
}

#[test]
// TRLC-LINKS: REQ-FW-040, REQ-FW-041, REQ-FW-042, REQ-FW-044
fn same_replies_and_storage_as_the_reference_unit() {
    let (old, new) = (pkg(0x0001_0000), pkg(0x0002_0000));
    let mut unit = Unit::new(LoaderPolicy::FallbackHeader);
    unit.install(&old);
    let mut store = RamStore::new(parts());
    install(&mut store, &old);
    let mut svc = Service::new();
    svc.new_session();
    for (i, q) in session(&new).iter().enumerate() {
        let r = unit.handle(q);
        let (mine, o) = svc.feed(&mut store, &q.encode());
        let theirs = r.reply.map(|x| x.encode()).unwrap_or_default();
        assert_eq!(mine, theirs, "request {i} {q:?}: replies differ");
        assert_eq!(o.end, r.end, "request {i}: session end differs");
        for p in store.parts.clone() {
            let n = ((p.capacity + 1) * SECTOR) as usize;
            assert!(
                store.peek(p.header_lba * SECTOR, n)
                    == unit.emmc.read_vec(p.header_lba * SECTOR, n),
                "request {i}: record {} differs from the reference",
                p.record
            );
        }
    }
    invariants::header_last(&store).unwrap();
    invariants::inside(&store).unwrap();
    assert_eq!(startup::mode(&mut store, false), Mode::Normal);
}

/// The update of [`power_cut_at_every_write_keeps_the_contract`]: the packages, the session's
/// requests and the stored bytes each package means.
struct CutRun {
    old: hxpkg::Package,
    new: hxpkg::Package,
    reqs: Vec<Vec<u8>>,
    exp_old: Vec<Vec<u8>>,
    exp_new: Vec<Vec<u8>>,
}

impl CutRun {
    fn installed(&self) -> RamStore {
        let mut s = RamStore::new(parts());
        install(&mut s, &self.old);
        s
    }

    /// The update with the power cut after `cut` writes: the store as the cut left it.
    fn cut_at(&self, cut: usize) -> RamStore {
        let mut s = self.installed();
        s.cut_after = Some(cut);
        let mut svc = Service::new();
        for b in &self.reqs {
            let (_, o) = svc.feed(&mut s, b);
            if o.power_cut || !s.powered() {
                break;
            }
        }
        s
    }

    /// The §7.8 contract after a cut at `cut`, then recovery: from update mode the updater
    /// inspects the unit and runs the whole update again in the order it chooses for it.
    fn check(&self, cut: usize) {
        let start = self.installed();
        let mut s = self.cut_at(cut);
        invariants::header_last(&s).unwrap_or_else(|e| panic!("cut {cut}: {e}"));
        invariants::twin_rule(&start, &s).unwrap_or_else(|e| panic!("cut {cut}: {e}"));
        invariants::inside(&s).unwrap_or_else(|e| panic!("cut {cut}: {e}"));
        let m = invariants::next_start(&mut s, &self.exp_old, &self.exp_new)
            .unwrap_or_else(|e| panic!("cut {cut}: {e}"));
        s.cut_after = None;
        let info = inspect(&mut s);
        let mut svc = Service::new();
        for q in session_for(&self.new, Some(&info)) {
            svc.feed(&mut s, &q.encode());
        }
        assert_eq!(
            startup::mode(&mut s, false),
            Mode::Normal,
            "cut {cut} (was {m:?}): not recovered"
        );
        assert!(
            invariants::next_start(&mut s, &self.exp_old, &self.exp_new).is_ok(),
            "cut {cut}: recovered unit not the new package"
        );
    }
}

#[test]
// TRLC-LINKS: REQ-FW-040, REQ-FW-042, REQ-FW-043, REQ-FW-044, REQ-FW-045
fn power_cut_at_every_write_keeps_the_contract() {
    let (old, new) = (pkg(0x0001_0000), pkg(0x0002_0000));
    let run = CutRun {
        exp_old: expected(&old),
        exp_new: expected(&new),
        reqs: session(&new).iter().map(|q| q.encode()).collect(),
        old,
        new,
    };
    // how many writes a full update makes
    let mut full = run.installed();
    let mut svc = Service::new();
    for b in &run.reqs {
        svc.feed(&mut full, b);
    }
    let total = full.writes.len();
    assert!(total > 32);
    for cut in 0..=total {
        run.check(cut);
    }
}
