//! The update service on a device with the SDK BSP's partition-update rules (header sector
//! zeroed at open, image in order in whole sectors, CRC readback, header sector last): the
//! whole request sequence must leave exactly the package's bytes.
mod common;
use common::pkg;
use helixlt_bsp::emmc_map::crc32;
use hxupdate::proto::{chunks, Descriptor, Request as HxReq, MAX_WORDS};
use ohfw_update::sector::{PartitionDevice, SectorStore};
use ohfw_update::store::{Partition, StoreError, SECTOR};
use ohfw_update::Service;

const S: usize = SECTOR as usize;

/// The BSP's `PartitionWrite` rules over a byte image of the eMMC.
struct Bsp {
    parts: Vec<Partition>,
    bytes: Vec<u8>,
    written: Vec<u64>,
    tail: Vec<bool>,
    header_writes: Vec<(u32, [u8; 16])>,
}

impl Bsp {
    fn p(&self, r: u32) -> Partition {
        *self.parts.iter().find(|p| p.record == r).unwrap()
    }
    fn at(&self, lba: u64) -> usize {
        (lba * SECTOR) as usize
    }
}

impl PartitionDevice for Bsp {
    fn partition(&self, record: u32) -> Option<Partition> {
        self.parts.iter().copied().find(|p| p.record == record)
    }
    fn header(&mut self, record: u32) -> Result<[u8; 16], StoreError> {
        let a = self.at(self.p(record).header_lba);
        Ok(self.bytes[a..a + 16].try_into().unwrap())
    }
    fn open(&mut self, record: u32) -> Result<(), StoreError> {
        let a = self.at(self.p(record).header_lba);
        self.bytes[a..a + S].fill(0);
        self.written[record as usize] = 0;
        self.tail[record as usize] = false;
        self.header_writes.push((record, [0; 16]));
        Ok(())
    }
    fn data(&mut self, record: u32, offset: u64, b: &[u8]) -> Result<(), StoreError> {
        let r = record as usize;
        assert!(!self.tail[r], "data after the partial last chunk");
        assert_eq!(offset, self.written[r], "data out of order");
        assert!(!b.is_empty());
        let p = self.p(record);
        assert!(
            offset + b.len() as u64 <= p.capacity * SECTOR,
            "past the capacity"
        );
        if !b.len().is_multiple_of(S) {
            self.tail[r] = true;
        }
        let a = self.at(p.data_lba()) + offset as usize;
        self.bytes[a..a + b.len()].copy_from_slice(b);
        let pad_end = (a + b.len()).div_ceil(S) * S;
        self.bytes[a + b.len()..pad_end].fill(0);
        self.written[r] += b.len() as u64;
        Ok(())
    }
    fn read_data(&mut self, record: u32, offset: u64, buf: &mut [u8]) -> Result<(), StoreError> {
        let a = self.at(self.p(record).data_lba()) + offset as usize;
        buf.copy_from_slice(&self.bytes[a..a + buf.len()]);
        Ok(())
    }
    fn finish(&mut self, record: u32, h: &[u8; 16]) -> Result<(), StoreError> {
        let p = self.p(record);
        let w = |i: usize| u32::from_le_bytes(h[4 * i..4 * i + 4].try_into().unwrap());
        let n = self.written[record as usize] as usize;
        let a = self.at(p.data_lba());
        if w(0) != 0x5611_2603 || w(3) as usize != n || w(2) != crc32(&self.bytes[a..a + n]) {
            return Err(StoreError::Refused);
        }
        let ha = self.at(p.header_lba);
        self.bytes[ha..ha + S].fill(0);
        self.bytes[ha..ha + 16].copy_from_slice(h);
        self.header_writes.push((record, *h));
        Ok(())
    }
}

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

fn device(old: &hxpkg::Package) -> Bsp {
    let ps = parts();
    let end = ps
        .iter()
        .map(|p| (p.data_lba() + p.capacity) * SECTOR)
        .max()
        .unwrap();
    let mut d = Bsp {
        parts: ps,
        bytes: vec![0; end as usize],
        written: vec![0; 16],
        tail: vec![false; 16],
        header_writes: Vec::new(),
    };
    for r in old.archive.records.iter() {
        let a = d.at(d.p(r.index).header_lba);
        let b = r.partition_bytes();
        d.bytes[a..a + b.len()].copy_from_slice(&b);
    }
    d
}

fn session(p: &hxpkg::Package) -> Vec<HxReq> {
    let mut q = vec![HxReq::Hello, HxReq::Info, HxReq::Begin];
    for i in 0..16 {
        q.push(HxReq::PartitionInfo { index: i });
    }
    for rec in hxupdate::client::write_order(p, None) {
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

#[test]
// TRLC-LINKS: REQ-FW-041, REQ-FW-042
fn whole_update_on_the_bsp_sector_rules() {
    let (old, new) = (pkg(0x0001_0000), pkg(0x0002_0000));
    let mut st = SectorStore::new(device(&old));
    let mut svc = Service::new();
    svc.new_session();
    let mut ended = false;
    for q in session(&new) {
        let (_r, o) = svc.feed(&mut st, &q.encode());
        ended |= o.reset;
    }
    assert!(ended, "cmd 10 asks for the reset");
    let d = &st.dev;
    for r in new.archive.records.iter() {
        let a = d.at(d.p(r.index).header_lba);
        let b = r.partition_bytes();
        assert_eq!(
            &d.bytes[a..a + b.len()],
            &b[..],
            "record {} stored",
            r.index
        );
    }
    // every partition: zeroed first, its header last
    for r in new.archive.records.iter() {
        let w: Vec<_> = d.header_writes.iter().filter(|x| x.0 == r.index).collect();
        assert_eq!(w.len(), 2, "record {}: one open, one commit", r.index);
        assert_eq!(w[0].1, [0; 16]);
        assert_eq!(&w[1].1[..], &r.partition_bytes()[..16]);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-044
fn a_non_zero_pad_is_refused() {
    use ohfw_update::PartStore;
    let old = pkg(0x0001_0000);
    let mut st = SectorStore::new(device(&old));
    st.open(2).unwrap();
    assert_eq!(st.write(2, 0, &[0, 0, 0, 0]), Ok(()));
    assert_eq!(st.write(2, 4, &[1, 0, 0, 0]), Err(StoreError::Refused));
}

#[test]
/// Byte-identical replies to the plain RAM store, request by request.
// TRLC-LINKS: REQ-FW-041
fn same_replies_as_the_ram_store() {
    use ohfw_update::store::RamStore;
    let (old, new) = (pkg(0x0001_0000), pkg(0x0002_0000));
    let mut st = SectorStore::new(device(&old));
    let mut ram = RamStore::new(parts());
    for r in old.archive.records.iter() {
        let p = hxpkg::partition::for_record(r.index).unwrap();
        ram.poke(p.header_lba * SECTOR, &r.partition_bytes());
    }
    let (mut a, mut b) = (Service::new(), Service::new());
    a.new_session();
    b.new_session();
    for (i, q) in session(&new).iter().enumerate() {
        let (ra, _) = a.feed(&mut st, &q.encode());
        let (rb, _) = b.feed(&mut ram, &q.encode());
        assert_eq!(
            ra,
            rb,
            "request {i} {:?}",
            format!("{q:?}").chars().take(80).collect::<String>()
        );
    }
}
