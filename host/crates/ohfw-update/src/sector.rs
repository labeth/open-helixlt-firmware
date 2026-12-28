// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The update service's byte stream on a sector device that enforces the spec 08 §7.8 order
//! itself (the SDK BSP's `BoardEmmc::{open_partition, write_partition_data, finish_partition}`).
//!
//! The service writes a partition as the unit stores it: the 16-byte storage header, the
//! 0x1F0-byte pad (rest of the header sector), then the image from the data area on. The
//! device instead zeroes the whole header sector at open, takes the image in whole sectors
//! from the data area start (only the last chunk partial) and writes the header sector last,
//! as the 16 header bytes and zeros. So [`SectorStore`]:
//!
//! - accepts pad bytes only when they are zero (a conforming package's pad is zero, spec 01
//!   §4; hxpkg reports any other as a lint error), so the stored header sector is the same;
//! - collects image bytes into whole sectors and hands the partial tail over when the service
//!   first reads back (cmd 9) or commits the header.
//!
//! A write that the device failed can be repeated: what the device took before is kept.
use crate::store::{
    check_copy, CopyState, PartStore, Partition, StoreError, HEADER_REST as PAD, SECTOR,
};
use alloc::vec::Vec;

/// A device with the BSP's partition-update operations (data offsets count from the start of
/// the data area, i.e. image bytes).
pub trait PartitionDevice {
    fn partition(&self, record: u32) -> Option<Partition>;
    /// First 16 bytes of the header sector.
    fn header(&mut self, record: u32) -> Result<[u8; 16], StoreError>;
    /// [`PartStore::look_again`].
    // TRLC-LINKS: REQ-FW-043
    fn look_again(&mut self) {}
    /// What host copy `record` is worth, contents included.
    // TRLC-LINKS: REQ-FW-043
    fn copy_state(&mut self, record: u32) -> CopyState {
        let Some(p) = self.partition(record) else {
            return CopyState::Invalid;
        };
        let header = self.header(record);
        check_copy(&p, header, |off, b| self.read_data(record, off, b))
    }
    /// [`PartStore::keeps_twin`].
    // TRLC-LINKS: REQ-FW-043
    fn keeps_twin(&mut self, _record: u32) -> bool {
        false
    }
    /// [`PartStore::addressing_proven`].
    // TRLC-LINKS: REQ-FW-044
    fn addressing_proven(&mut self) -> bool {
        true
    }
    /// Twin rule and the header sector zeroed.
    fn open(&mut self, record: u32) -> Result<(), StoreError>;
    /// The next image bytes, at image offset `offset`; whole sectors except the last call. After
    /// an error the same call may be repeated.
    fn data(&mut self, record: u32, offset: u64, bytes: &[u8]) -> Result<(), StoreError>;
    /// Read image bytes back (data area, image offset `offset`).
    fn read_data(&mut self, record: u32, offset: u64, buf: &mut [u8]) -> Result<(), StoreError>;
    /// CRC readback and the image checks of a host copy, then the header sector (16 header bytes,
    /// zeros), last; on an error it is zero.
    fn finish(&mut self, record: u32, header: &[u8; 16]) -> Result<(), StoreError>;
}

/// [`PartStore`] over a [`PartitionDevice`].
#[derive(Debug)]
// ENGMODEL-LINKS: DO-FW-PARTITION
pub struct SectorStore<D> {
    pub dev: D,
    open: Option<u32>,
    /// Image bytes the device has taken so far.
    sent: u64,
    /// Image bytes after `sent` that the device has not taken: at most one sector.
    pending: Vec<u8>,
    /// Image offset of a write the device failed: only that write may follow.
    failed_at: Option<u64>,
    /// The partial tail went to the device: nothing more may be written.
    tail_sent: bool,
}

/// Pad bytes at the front of a write at `offset`: they must be zero (the device keeps the
/// header sector zero but for the header). Returns the offset and the bytes after the pad.
// TRLC-LINKS: REQ-FW-044
fn skip_pad(offset: u64, bytes: &[u8]) -> Result<(u64, &[u8]), StoreError> {
    if offset >= PAD {
        return Ok((offset, bytes));
    }
    let n = usize::try_from(PAD - offset)
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    let (pad, rest) = bytes.split_at(n);
    if pad.iter().any(|&x| x != 0) {
        return Err(StoreError::Refused);
    }
    Ok((PAD, rest))
}

impl<D: PartitionDevice> SectorStore<D> {
    // TRLC-LINKS: REQ-FW-041
    pub fn new(dev: D) -> Self {
        SectorStore {
            dev,
            open: None,
            sent: 0,
            pending: Vec::new(),
            failed_at: None,
            tail_sent: false,
        }
    }

    /// Hand the pending bytes to the device; they stay pending if it fails.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    fn flush(&mut self, record: u32) -> Result<(), StoreError> {
        self.dev.data(record, self.sent, &self.pending)?;
        self.sent = self.sent.saturating_add(self.pending.len() as u64);
        self.pending.clear();
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    fn flush_tail(&mut self, record: u32) -> Result<(), StoreError> {
        if self.open == Some(record) && !self.pending.is_empty() {
            self.flush(record)?;
            self.tail_sent = true;
        }
        Ok(())
    }

    /// Image bytes in order: whole sectors go to the device, a partial one is collected.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    fn push_image(&mut self, record: u32, mut b: &[u8]) -> Result<(), StoreError> {
        let sector = SECTOR as usize;
        loop {
            if self.pending.len() == sector {
                self.flush(record)?;
            }
            if b.is_empty() {
                return Ok(());
            }
            let whole = b.len() / sector * sector;
            if self.pending.is_empty() && whole > 0 {
                let (now, rest) = b.split_at(whole);
                self.dev.data(record, self.sent, now)?;
                self.sent = self.sent.saturating_add(whole as u64);
                b = rest;
            } else {
                let room = sector - self.pending.len();
                let (now, rest) = b.split_at(room.min(b.len()));
                self.pending.extend_from_slice(now);
                b = rest;
            }
        }
    }

    /// How many bytes of a write at image offset `at` are stored already: none, or, when it
    /// repeats the failed write, what the device took then.
    // TRLC-LINKS: REQ-FW-042, REQ-FW-044
    fn stored_of(&self, at: u64) -> Result<usize, StoreError> {
        let next = self.sent.saturating_add(self.pending.len() as u64);
        if self.failed_at.unwrap_or(next) != at {
            return Err(StoreError::Refused);
        }
        usize::try_from(next - at).map_err(|_| StoreError::Refused)
    }
}

impl<D: PartitionDevice> PartStore for SectorStore<D> {
    // TRLC-LINKS: REQ-FW-041
    fn partition(&self, record: u32) -> Option<Partition> {
        self.dev.partition(record)
    }

    // TRLC-LINKS: REQ-FW-041
    fn header(&mut self, record: u32) -> Result<[u8; 16], StoreError> {
        self.dev.header(record)
    }

    // TRLC-LINKS: REQ-FW-043
    fn look_again(&mut self) {
        self.dev.look_again();
    }

    // TRLC-LINKS: REQ-FW-043
    fn copy_state(&mut self, record: u32) -> CopyState {
        self.dev.copy_state(record)
    }

    // TRLC-LINKS: REQ-FW-043
    fn keeps_twin(&mut self, record: u32) -> bool {
        self.dev.keeps_twin(record)
    }

    // TRLC-LINKS: REQ-FW-044
    fn addressing_proven(&mut self) -> bool {
        self.dev.addressing_proven()
    }

    // TRLC-LINKS: REQ-FW-042
    fn open(&mut self, record: u32) -> Result<(), StoreError> {
        self.open = None;
        self.dev.open(record)?;
        self.open = Some(record);
        self.sent = 0;
        self.pending.clear();
        self.failed_at = None;
        self.tail_sent = false;
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-044
    fn write(&mut self, record: u32, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        if self.open != Some(record) || self.tail_sent {
            return Err(StoreError::Refused);
        }
        let (off, b) = skip_pad(offset, bytes)?;
        if b.is_empty() {
            return Ok(());
        }
        let at = off - PAD;
        let rest = b.get(self.stored_of(at)?..).ok_or(StoreError::Refused)?;
        self.failed_at = Some(at);
        self.push_image(record, rest)?;
        self.failed_at = None;
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-041
    fn read(&mut self, record: u32, offset: u64, buf: &mut [u8]) -> Result<(), StoreError> {
        self.flush_tail(record)?;
        let pad = usize::try_from(PAD.saturating_sub(offset)).unwrap_or(usize::MAX);
        let (zeros, data) = buf.split_at_mut(pad.min(buf.len()));
        zeros.fill(0);
        if data.is_empty() {
            return Ok(());
        }
        self.dev.read_data(record, offset.saturating_sub(PAD), data)
    }

    // TRLC-LINKS: REQ-FW-042
    fn commit_header(&mut self, record: u32, header: &[u8; 16]) -> Result<(), StoreError> {
        if self.open != Some(record) {
            return Err(StoreError::Refused);
        }
        self.flush_tail(record)?;
        self.dev.finish(record, header)?;
        self.open = None;
        Ok(())
    }
}
