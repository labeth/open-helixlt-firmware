// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A bounded write queue in front of a [`BlockDev`]: writes are taken at once and reach the
//! device later, a few sectors per main-loop pass ([`Queued::pump`]), so one store or FAT write
//! no longer holds the main loop for tens of milliseconds.
//!
//! Power-loss guarantees are those of the code above it, unchanged: the device still sees
//! exactly the same sector writes in exactly the same order (a write of several sectors is
//! split into single-sector writes, a refinement of the same sequence). A power cut therefore
//! leaves a prefix of that sequence on the device, which is the case the slot store and the FAT code
//! are already built and tested for (commit record last). Reads see the newest queued copy of a
//! sector, so the code above reads back what it wrote.
use crate::{BlockDev, Error, SECTOR};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// Sectors held at most; a write that does not fit first drains the queue (in order) until it
/// does, so the queue never reorders and never drops a write.
pub const CAP: usize = 256;

#[derive(Debug)]
// ENGMODEL-LINKS: FLOW-FW-STORE
pub struct Queued<D> {
    pub dev: D,
    q: VecDeque<(u32, Vec<u8>)>,
    /// Device writes that failed (the sector stays queued and is tried again).
    pub errors: u32,
}

impl<D: BlockDev> Queued<D> {
    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    pub fn new(dev: D) -> Self {
        Queued {
            dev,
            q: VecDeque::new(),
            errors: 0,
        }
    }

    /// Sectors waiting for the device.
    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    pub fn pending(&self) -> usize {
        self.q.len()
    }

    /// Write up to `n` queued sectors to the device, oldest first. A failed sector stays at
    /// the head (the order is kept) and ends the pass.
    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    pub fn pump(&mut self, n: usize) -> Result<(), Error> {
        for _ in 0..n {
            let Some((lba, data)) = self.q.front() else {
                return Ok(());
            };
            if let Err(e) = self.dev.write(*lba, data) {
                self.errors = self.errors.saturating_add(1);
                return Err(e);
            }
            self.q.pop_front();
        }
        Ok(())
    }

    /// Forget what waits.
    // TRLC-LINKS: REQ-FW-365
    pub(crate) fn drop_all(&mut self) {
        self.q.clear();
    }

    /// Everything queued to the device, in order.
    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    pub fn flush(&mut self) -> Result<(), Error> {
        while !self.q.is_empty() {
            self.pump(self.q.len())?;
        }
        Ok(())
    }
}

impl<D: BlockDev> BlockDev for Queued<D> {
    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    fn sectors(&self) -> u32 {
        self.dev.sectors()
    }

    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        self.dev.read(lba, buf)?;
        // newer data still in the queue (the newest copy of each sector wins)
        for (k, dst) in buf.chunks_mut(SECTOR).enumerate() {
            let want = u32::try_from(k)
                .ok()
                .and_then(|k| lba.checked_add(k))
                .ok_or(Error::Range)?;
            if let Some((_, d)) = self.q.iter().rev().find(|(l, _)| *l == want) {
                dst.copy_from_slice(d.get(..dst.len()).ok_or(Error::Range)?);
            }
        }
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        let n = buf.len() / SECTOR;
        let end = u32::try_from(n)
            .ok()
            .and_then(|n| lba.checked_add(n))
            .ok_or(Error::Range)?;
        if end > self.dev.sectors() {
            return Err(Error::Range);
        }
        for (k, s) in buf.chunks(SECTOR).enumerate() {
            while self.q.len() >= CAP {
                self.pump(1)?;
            }
            let at = u32::try_from(k)
                .ok()
                .and_then(|k| lba.checked_add(k))
                .ok_or(Error::Range)?;
            self.q.push_back((at, s.to_vec()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slots::{Store, SECTORS};
    use crate::RamDev;
    use alloc::vec;

    /// A store write through the queue, with the power cut after every possible number of
    /// sector writes reaching the device: the slot reads back either the old or the new value,
    /// never anything else (the store's guarantee, unchanged by the queue).
    #[test]
    // TRLC-LINKS: REQ-FW-080
    fn power_cut_anywhere_in_the_queue() {
        let base = {
            let mut s = Store::format(RamDev::new(SECTORS, 0xFF)).unwrap();
            s.write(3, b"old preset").unwrap();
            s.into_dev().data
        };
        // how many sector writes one store write makes
        let total = {
            let mut dev = RamDev::new(SECTORS, 0);
            dev.data = base.clone();
            let mut s = Store::open(Queued::new(dev)).unwrap();
            s.write(3, b"new preset, longer than the old one").unwrap();
            let mut q = s.into_dev();
            let n = q.pending();
            q.flush().unwrap();
            n
        };
        assert!(total > 1, "a store write is several sectors ({total})");
        for cut in 0..=total {
            let mut dev = RamDev::new(SECTORS, 0);
            dev.data = base.clone();
            let mut s = Store::open(Queued::new(dev)).unwrap();
            s.write(3, b"new preset, longer than the old one").unwrap();
            let mut q = s.into_dev();
            q.pump(cut).unwrap(); // the power goes after `cut` sector writes
            let raw = q.dev; // whatever reached the device
            let mut s = Store::open(raw).unwrap();
            let got = s.read(3).unwrap().unwrap();
            assert!(
                got == b"old preset" || got == b"new preset, longer than the old one",
                "cut after {cut} of {total}: {got:?}"
            );
            if cut == total {
                assert_eq!(got, b"new preset, longer than the old one");
            }
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-080
    fn reads_see_queued_writes_and_order_is_kept() {
        let mut q = Queued::new(RamDev::new(8, 0));
        q.write(2, &[1u8; SECTOR]).unwrap();
        q.write(2, &[2u8; SECTOR]).unwrap();
        let mut b = [0u8; SECTOR];
        q.read(2, &mut b).unwrap();
        assert_eq!(b[0], 2, "newest queued copy");
        assert_eq!(q.dev.data[2 * SECTOR], 0, "not on the device yet");
        q.pump(1).unwrap();
        assert_eq!(q.dev.data[2 * SECTOR], 1, "first write first");
        q.pump(1).unwrap();
        assert_eq!(q.dev.data[2 * SECTOR], 2);
        assert_eq!(q.dev.writes, 2);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-080, REQ-FW-093
    fn a_full_queue_writes_the_oldest_first() {
        let mut q = Queued::new(RamDev::new(CAP as u32 + 2, 0));
        let mut data = vec![0u8; (CAP + 2) * SECTOR];
        for (k, s) in data.chunks_mut(SECTOR).enumerate() {
            s.fill(k as u8 ^ 0x55);
        }
        q.write(0, &data[..CAP * SECTOR]).unwrap();
        assert_eq!((q.pending(), q.dev.writes), (CAP, 0));
        q.write(CAP as u32, &data[CAP * SECTOR..]).unwrap();
        assert_eq!((q.pending(), q.dev.writes), (CAP, 2));
        let mut back = vec![0u8; data.len()];
        q.read(0, &mut back).unwrap();
        assert!(back == data);
        q.flush().unwrap();
        assert!(q.dev.data == data);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-080, REQ-FW-091
    fn a_failed_write_is_tried_again() {
        let mut q = Queued::new(RamDev::new(4, 0));
        q.write(0, &[1u8; SECTOR]).unwrap();
        q.write(1, &[2u8; SECTOR]).unwrap();
        q.dev.tear_at = Some(1);
        assert_eq!(q.pump(2), Err(Error::Io));
        assert_eq!((q.pending(), q.errors), (2, 1));
        q.flush().unwrap();
        assert_eq!((q.pending(), q.errors), (0, 1));
        assert_eq!((q.dev.data[0], q.dev.data[SECTOR]), (1, 2));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-080
    fn nothing_is_queued_beyond_the_device() {
        let mut q = Queued::new(RamDev::new(4, 0));
        for lba in [3, 4, u32::MAX] {
            assert_eq!(q.write(lba, &[0; 2 * SECTOR]), Err(Error::Range), "{lba}");
        }
        assert_eq!((q.pending(), q.sectors()), (0, 4));
        q.write(2, &[7; 2 * SECTOR]).unwrap();
        assert_eq!(q.pending(), 2);
    }
}
