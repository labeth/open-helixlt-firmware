//! A RAM store with an installed package, and requests to the service.
#![allow(dead_code)]
use hxupdate::proto::{chunks, Descriptor, Request as HxReq, MAX_WORDS};
use ohfw_update::service::Outcome;
use ohfw_update::store::{Partition, RamStore, SECTOR};
use ohfw_update::Service;

pub const OLD: u32 = 0x0001_0000;
pub const NEW: u32 = 0x0002_0000;

pub fn parts() -> Vec<Partition> {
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

/// Small records, and host images whose only section holds the entry.
pub fn pkg(version: u32) -> hxpkg::Package {
    pkg_sized(version, 3000)
}

pub fn pkg_sized(version: u32, size: usize) -> hxpkg::Package {
    let p = hxupdate::testpkg::synth_package_sized(version, 0x0315_0161, size);
    let mut records = p.archive.records;
    for r in records.iter_mut().filter(|r| r.index <= 1) {
        let n = r.image.len() as u32;
        let words = [
            (0x10, 1),
            (0x14, 0x1000_0001),
            (0x34, n - 0x40),
            (0x38, 0x1000_0000),
            (0x3C, n),
        ];
        for (at, w) in words {
            r.image[at..at + 4].copy_from_slice(&u32::to_le_bytes(w));
        }
        hxpkg::images::fix_host(&mut r.image);
        let head = hxpkg::RecordHead {
            index: r.index,
            version: r.version,
            kind: r.kind,
        };
        *r = hxpkg::Record::new(head, r.image.clone()).unwrap();
    }
    hxpkg::Package::new(hxpkg::Archive::new(records))
}

pub fn record(p: &hxpkg::Package, index: u32) -> &hxpkg::Record {
    p.archive.records.iter().find(|r| r.index == index).unwrap()
}

/// Byte offset of `record`'s header sector on the device.
pub fn at(record: u32) -> u64 {
    hxpkg::partition::for_record(record).unwrap().header_lba * SECTOR
}

pub fn installed(p: &hxpkg::Package) -> RamStore {
    let mut s = RamStore::new(parts());
    for r in p.archive.records.iter() {
        s.poke(at(r.index), &r.partition_bytes());
    }
    s
}

/// Damage host copy `record` in one of three ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    Good,
    ZeroHeader,
    /// The header is valid, the data do not match its CRC.
    BadData,
    /// Header and CRC are valid, the image is not a host image.
    BadImage,
    UnreadableHeader,
    UnreadableData,
}

pub fn set_copy(s: &mut RamStore, rec: u32, c: Damage) {
    match c {
        Damage::Good => {}
        Damage::ZeroHeader => s.poke(at(rec), &[0; 16]),
        Damage::BadData => s.poke(at(rec) + 512 + 0x100, &[0xEE; 8]),
        Damage::BadImage => {
            let n = u32::from_le_bytes(s.peek(at(rec) + 12, 4).try_into().unwrap()) as usize;
            s.poke(at(rec) + 512, &[0; 4]);
            let crc = helixlt_bsp::emmc_map::crc32(s.peek(at(rec) + 512, n));
            s.poke(at(rec) + 8, &crc.to_le_bytes());
        }
        Damage::UnreadableHeader => s.bad_headers.push(rec),
        Damage::UnreadableData => s.bad_data.push(rec),
    }
}

pub fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap())
}

pub fn ask(svc: &mut Service, s: &mut RamStore, q: &HxReq) -> (Vec<u8>, Outcome) {
    svc.feed(s, &q.encode())
}

pub fn select(p: &hxpkg::Package, rec: u32) -> HxReq {
    HxReq::Select(Descriptor::from_record(record(p, rec)))
}

/// Begin, select, open and all chunks of record `rec`; then finish. Its reply's status, `None`
/// without a reply.
pub fn write_record(
    svc: &mut Service,
    s: &mut RamStore,
    p: &hxpkg::Package,
    rec: u32,
) -> Option<u32> {
    let mut q = vec![HxReq::Begin, select(p, rec), HxReq::Open];
    q.extend(chunks(record(p, rec), MAX_WORDS as usize));
    for q in q {
        let (r, o) = ask(svc, s, &q);
        assert!(!o.end && !r.is_empty(), "record {rec}: {q:?} refused");
    }
    let (r, _) = ask(svc, s, &HxReq::Finish);
    (!r.is_empty()).then(|| word(&r, 0))
}
