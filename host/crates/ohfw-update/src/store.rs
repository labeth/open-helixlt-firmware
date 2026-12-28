// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Partitions, their headers (spec 09 §2.1) and the storage the service writes through.
//!
//! [`PartStore`] mirrors the BSP's `PartitionWrite` (open zeroes the header, data in order,
//! header last), so the firmware adapter is thin and the order rules cannot be broken from
//! here. [`RamStore`] is a byte-exact model for tests, with a power cut after any write.
use alloc::vec;
use alloc::vec::Vec;
pub use helixlt_bsp::emmc_map::{may_open_host, CopyState, DataCheck};

pub const SECTOR: u64 = 512;
/// Storage-header magic (spec 09 §2.1).
pub const HEADER_MAGIC: u32 = 0x5611_2603;
/// Partition kinds as command 4 reports them (spec 01 §5): 2 host, 3 host twin, 6 others.
pub const KIND_HOST: u32 = 2;
pub const KIND_HOST_TWIN: u32 = 3;
pub const KIND_DATA: u32 = 6;

/// One firmware partition: header sector, data area right after it, and its capacity in
/// sectors (cut at the next area, as the BSP's write policy does).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// ENGMODEL-LINKS: DO-FW-PARTITION
pub struct Partition {
    pub record: u32,
    pub header_lba: u64,
    pub capacity: u64,
}

impl Partition {
    // TRLC-LINKS: REQ-FW-044
    pub fn data_lba(&self) -> u64 {
        self.header_lba + 1
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn kind(&self) -> u32 {
        match self.record {
            0 => KIND_HOST,
            1 => KIND_HOST_TWIN,
            _ => KIND_DATA,
        }
    }
    // TRLC-LINKS: REQ-FW-041, REQ-FW-043
    pub fn is_host(&self) -> bool {
        self.record <= 1
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn max_image_bytes(&self) -> u64 {
        self.capacity * SECTOR
    }
}

/// The 16-byte storage header (spec 09 §2.1), little-endian words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
// ENGMODEL-LINKS: DO-FW-PARTITION
pub struct Header {
    pub magic: u32,
    pub version: u32,
    pub crc: u32,
    pub size: u32,
}

impl Header {
    // TRLC-LINKS: REQ-FW-040, REQ-FW-041
    pub fn parse(b: &[u8; 16]) -> Self {
        let w = |i: usize| u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        Header {
            magic: w(0),
            version: w(1),
            crc: w(2),
            size: w(3),
        }
    }

    /// Command 4 status (spec 08 §7.4): 1 valid, 4 magic wrong or size 0, 5 too big.
    // TRLC-LINKS: REQ-FW-040, REQ-FW-041
    pub fn status(&self, p: &Partition) -> u32 {
        if self.magic != HEADER_MAGIC || self.size == 0 {
            4
        } else if u64::from(self.size) > p.max_image_bytes() {
            5
        } else {
            1
        }
    }

    // TRLC-LINKS: REQ-FW-040, REQ-FW-043
    pub fn valid_for(&self, p: &Partition) -> bool {
        self.status(p) == 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreError {
    /// The storage refused or failed the write (status 0xFFFFFFFC at a chunk).
    Write,
    /// A read failed (cmd 9 ends the session without a reply).
    Read,
    /// The BSP refused the operation (twin rule at open, order).
    Refused,
    /// The written data or the header do not read back as they should be: the header is zero.
    Verify,
    /// The power went: nothing more is written.
    PowerCut,
}

/// What the service needs from storage. Offsets of `write` and `read` count from header-sector
/// byte 0x10 (where the device writes the chunk stream after the kept 16-byte header, spec 08
/// §7.4), so byte 0x1F0 is the first byte of the data area.
pub trait PartStore {
    fn partition(&self, record: u32) -> Option<Partition>;
    fn header(&mut self, record: u32) -> Result<[u8; 16], StoreError>;
    /// A request that needs the state of the host copies begins: what could not be read is tried
    /// again, once. The answer must come before the client gives up (30 s).
    // TRLC-LINKS: REQ-FW-043
    fn look_again(&mut self) {}
    /// What host copy `record` is worth, contents included.
    // TRLC-LINKS: REQ-FW-043
    fn copy_state(&mut self, record: u32) -> CopyState {
        let Some(p) = self.partition(record) else {
            return CopyState::Invalid;
        };
        let header = self.header(record);
        check_copy(&p, header, |off, b| self.read(record, HEADER_REST + off, b))
    }
    /// Whether host copy `record` is a firmware that keeps the other copy
    /// ([`crate::service::Policy::keep_twin`]).
    // TRLC-LINKS: REQ-FW-043
    fn keeps_twin(&mut self, _record: u32) -> bool {
        false
    }
    /// Whether the partitions were found where the map puts them
    /// ([`crate::service::Policy::prove_addressing`]).
    // TRLC-LINKS: REQ-FW-044
    fn addressing_proven(&mut self) -> bool {
        true
    }
    /// Cmd 6: zero the 16 header bytes (the partition is invalid from here, I1).
    fn open(&mut self, record: u32) -> Result<(), StoreError>;
    /// Chunk data, in order: `offset` = bytes already written in this partition. After an error
    /// the same bytes may be written again.
    fn write(&mut self, record: u32, offset: u64, bytes: &[u8]) -> Result<(), StoreError>;
    fn read(&mut self, record: u32, offset: u64, buf: &mut [u8]) -> Result<(), StoreError>;
    /// Cmd 9 success: write the 16 header bytes, the last write of the partition (I1).
    fn commit_header(&mut self, record: u32, header: &[u8; 16]) -> Result<(), StoreError>;
}

/// Bytes of the header sector after the 16-byte storage header.
pub const HEADER_REST: u64 = SECTOR - 16;
/// Bytes per read of a partition: whole sectors, small enough for the stack.
pub const READ_PIECE: usize = 2048;

/// The state of a host copy from its header and its data (`read`: image offset, buffer).
// TRLC-LINKS: REQ-FW-043
pub(crate) fn check_copy(
    p: &Partition,
    header: Result<[u8; 16], StoreError>,
    mut read: impl FnMut(u64, &mut [u8]) -> Result<(), StoreError>,
) -> CopyState {
    let Ok(h) = header.map(|h| Header::parse(&h)) else {
        return CopyState::Unreadable;
    };
    if !h.valid_for(p) {
        return CopyState::Invalid;
    }
    let mut c = DataCheck::new();
    let mut buf = [0u8; READ_PIECE];
    let mut off = 0usize;
    while off < h.size as usize {
        let n = (h.size as usize - off).min(READ_PIECE);
        if read(off as u64, &mut buf[..n]).is_err() {
            return CopyState::Unreadable;
        }
        c.feed(&buf[..n]);
        off += n;
    }
    if c.crc() == h.crc && c.is_host_image() {
        CopyState::Valid
    } else {
        CopyState::Invalid
    }
}

/// One write the RAM store recorded (for the invariant checks).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteRec {
    pub record: u32,
    /// Absolute byte offset on the device, and length.
    pub at: u64,
    pub len: usize,
    /// A header write and the 16 bytes it wrote (zeros at an open, the header at a commit).
    pub header: Option<[u8; 16]>,
}

/// Byte-exact eMMC model over a set of partitions. `cut_after` = the number of writes that
/// succeed before the power goes (`None` = never).
#[derive(Debug)]
pub struct RamStore {
    pub parts: Vec<Partition>,
    pub bytes: Vec<u8>,
    pub base: u64,
    pub writes: Vec<WriteRec>,
    pub cut_after: Option<usize>,
    pub fail_writes: bool,
    /// Records whose header or data cannot be read.
    pub bad_headers: Vec<u32>,
    pub bad_data: Vec<u32>,
}

impl RamStore {
    /// A store covering all partitions (`bytes` spans from the first header to the last end).
    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    pub fn new(parts: Vec<Partition>) -> Self {
        let base = parts.iter().map(|p| p.header_lba).min().unwrap_or(0) * SECTOR;
        let end = parts
            .iter()
            .map(|p| (p.data_lba() + p.capacity) * SECTOR)
            .max()
            .unwrap_or(0);
        RamStore {
            parts,
            bytes: vec![0; (end - base) as usize],
            base,
            writes: Vec::new(),
            cut_after: None,
            fail_writes: false,
            bad_headers: Vec::new(),
            bad_data: Vec::new(),
        }
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn at(&self, abs: u64) -> usize {
        (abs - self.base) as usize
    }

    /// Store raw bytes at an absolute device offset (used to install a package).
    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    pub fn poke(&mut self, abs: u64, data: &[u8]) {
        let a = self.at(abs);
        self.bytes[a..a + data.len()].copy_from_slice(data);
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    pub fn peek(&self, abs: u64, len: usize) -> &[u8] {
        let a = self.at(abs);
        &self.bytes[a..a + len]
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-043
    pub fn header_of(&self, p: &Partition) -> Header {
        let mut h = [0u8; 16];
        h.copy_from_slice(self.peek(p.header_lba * SECTOR, 16));
        Header::parse(&h)
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    pub fn powered(&self) -> bool {
        self.cut_after.is_none_or(|n| self.writes.len() < n)
    }

    /// Record `w` and write `data` (its bytes) at `w.at`.
    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn write_abs(&mut self, w: WriteRec, data: &[u8]) -> Result<(), StoreError> {
        if !self.powered() {
            return Err(StoreError::PowerCut);
        }
        if self.fail_writes {
            return Err(StoreError::Write);
        }
        self.poke(w.at, data);
        self.writes.push(w);
        Ok(())
    }
}

impl PartStore for RamStore {
    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn partition(&self, record: u32) -> Option<Partition> {
        self.parts.iter().copied().find(|p| p.record == record)
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn header(&mut self, record: u32) -> Result<[u8; 16], StoreError> {
        let p = self.partition(record).ok_or(StoreError::Read)?;
        if self.bad_headers.contains(&record) {
            return Err(StoreError::Read);
        }
        let mut h = [0u8; 16];
        h.copy_from_slice(self.peek(p.header_lba * SECTOR, 16));
        Ok(h)
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn open(&mut self, record: u32) -> Result<(), StoreError> {
        let p = self.partition(record).ok_or(StoreError::Refused)?;
        let w = WriteRec {
            record,
            at: p.header_lba * SECTOR,
            len: 16,
            header: Some([0; 16]),
        };
        self.write_abs(w, &[0; 16])
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn write(&mut self, record: u32, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        let p = self.partition(record).ok_or(StoreError::Refused)?;
        let abs = p.header_lba * SECTOR + 16 + offset;
        let end = (p.data_lba() + p.capacity) * SECTOR;
        if abs + bytes.len() as u64 > end {
            return Err(StoreError::Refused);
        }
        let w = WriteRec {
            record,
            at: abs,
            len: bytes.len(),
            header: None,
        };
        self.write_abs(w, bytes)
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn read(&mut self, record: u32, offset: u64, buf: &mut [u8]) -> Result<(), StoreError> {
        let p = self.partition(record).ok_or(StoreError::Read)?;
        let abs = p.header_lba * SECTOR + 16 + offset;
        let end = (p.data_lba() + p.capacity) * SECTOR;
        if abs + buf.len() as u64 > end || self.bad_data.contains(&record) {
            return Err(StoreError::Read);
        }
        buf.copy_from_slice(self.peek(abs, buf.len()));
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-045
    fn commit_header(&mut self, record: u32, header: &[u8; 16]) -> Result<(), StoreError> {
        let p = self.partition(record).ok_or(StoreError::Refused)?;
        let w = WriteRec {
            record,
            at: p.header_lba * SECTOR,
            len: header.len(),
            header: Some(*header),
        };
        self.write_abs(w, header)
    }
}
