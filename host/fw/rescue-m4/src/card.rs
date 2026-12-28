// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The card, brought up when it is first needed (docs/rescue-image.md §3 step 6, §4).
use crate::{hw, vendor, wdt};
use helixlt_bsp::emmc_map::{self, PartitionHeader, PartitionWrite, WritePolicy, SECTOR};
use helixlt_bsp::host::emmc::{BoardEmmc, PartitionError};
use lpc43xx_hal::sdmmc::{Bus, CardInfo};
use ohfw_rescue::policy::{self, Failures, Proof};
use ohfw_rescue::tag::{Finder, UPDATE_SERVICE};
use ohfw_update::sector::PartitionDevice;
use ohfw_update::store::{CopyState, Partition, StoreError};

/// Sectors per read of a long search.
const PIECE: usize = 4;

/// The fast bus if a sector can be read on it, else the slow one. Read-only. The bring-up itself moves
/// no data over the fast bus, so its success does not show that the bus works.
// TRLC-LINKS: REQ-FW-040, REQ-FW-044
pub fn bring_up() -> Option<BoardEmmc> {
    let hz = hw::card_hz();
    let up = |bus| {
        wdt::feed();
        BoardEmmc::init_bus(hz, bus).ok().map(|(card, _)| card)
    };
    // two sectors far apart: one of them may be bad
    let reads = |card: &mut BoardEmmc| {
        [1, 2].into_iter().filter_map(part).any(|p| {
            wdt::feed();
            card.read(p.header, &mut [0; SECTOR]).is_ok()
        })
    };
    if let Some(mut card) = up(Bus::Fast) {
        if reads(&mut card) {
            return Some(card);
        }
    }
    up(Bus::Slow)
}

#[derive(Default)]
pub struct Card {
    emmc: Option<BoardEmmc>,
    write: Option<(u32, PartitionWrite)>,
    /// Record 0 carries our tag, as far as known; looked for again when it was written.
    ours: Option<bool>,
    proven: Proof<CardInfo>,
    /// For the present request: failed reads, and whether the bring-up was tried.
    failures: Failures,
    tried: bool,
}

// TRLC-LINKS: REQ-FW-044
fn part(record: u32) -> Option<&'static emmc_map::Partition> {
    u8::try_from(record).ok().and_then(emmc_map::partition)
}

// TRLC-LINKS: REQ-FW-042
fn error(e: PartitionError) -> StoreError {
    match e {
        PartitionError::Emmc(_) => StoreError::Write,
        PartitionError::Write(_) => StoreError::Refused,
        PartitionError::HeaderReadBack => StoreError::Verify,
    }
}

impl Card {
    /// A new request: its time for errors starts again.
    // TRLC-LINKS: REQ-FW-041
    pub fn begin(&mut self) {
        self.failures = Failures::default();
        self.tried = false;
    }

    /// What the last bring-up said of the card; none if it failed.
    // TRLC-LINKS: REQ-FW-044
    fn info(&self) -> Option<CardInfo> {
        self.emmc.as_ref()?.emmc.info
    }

    /// The card, brought up if it is not. One whose last bring-up failed has lost its proof and what
    /// was open for writing.
    // TRLC-LINKS: REQ-FW-040, REQ-FW-044
    pub fn get(&mut self) -> Result<&mut BoardEmmc, StoreError> {
        if self.info().is_none() {
            self.proven = Proof::default();
            self.write = None;
            if !self.tried && vendor::card_clocks() {
                self.tried = true;
                self.emmc = bring_up().map(|mut e| {
                    e.set_between(wdt::feed);
                    e.set_policy(WritePolicy::FirmwarePartitions);
                    e
                });
            }
        }
        let up = self.emmc.as_mut().filter(|e| e.emmc.info.is_some());
        up.ok_or(StoreError::Read)
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), StoreError> {
        self.read_tries(Failures::TRIES, lba, buf)
    }

    /// At most `tries` tries. A sector that fails costs the others of the request nothing but its time.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    fn read_tries(&mut self, tries: usize, lba: u32, buf: &mut [u8]) -> Result<(), StoreError> {
        for _ in 0..tries {
            if !self.failures.may_try() {
                break;
            }
            wdt::feed();
            let start = crate::now();
            if self.get()?.read(lba, buf).is_ok() {
                return Ok(());
            }
            self.failures.add(crate::now().wrapping_sub(start));
        }
        Err(StoreError::Read)
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn storage_header(&mut self, record: u32) -> Result<PartitionHeader, StoreError> {
        self.header_sector(Failures::TRIES, record)
            .map(|s| PartitionHeader::parse(&s))
    }

    /// [`Self::storage_header`] with one try, for a look at many headers: a bad one must leave time for
    /// the others.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    pub fn look_at_header(&mut self, record: u32) -> Option<PartitionHeader> {
        let s = self.header_sector(1, record).ok()?;
        Some(PartitionHeader::parse(&s))
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    fn header_sector(&mut self, tries: usize, record: u32) -> Result<[u8; SECTOR], StoreError> {
        let p = part(record).ok_or(StoreError::Read)?;
        let mut sec = [0; SECTOR];
        self.read_tries(tries, p.header, &mut sec)?;
        Ok(sec)
    }

    /// Pass `size` data bytes of `record` from `offset` (whole sectors) on to `f`.
    // TRLC-LINKS: REQ-FW-041
    pub fn data_pieces(
        &mut self,
        record: u32,
        (offset, size): (u32, u32),
        mut f: impl FnMut(&[u8]),
    ) -> Result<(), StoreError> {
        let p = part(record).ok_or(StoreError::Read)?;
        let mut buf = [0; PIECE * SECTOR];
        let mut done = 0;
        while done < size {
            let n = (size - done).min(buf.len() as u32);
            let sectors = n.div_ceil(SECTOR as u32) as usize;
            let b = buf.get_mut(..sectors * SECTOR).ok_or(StoreError::Read)?;
            self.read(p.data + (offset + done) / SECTOR as u32, b)?;
            f(b.get(..n as usize).ok_or(StoreError::Read)?);
            done += n;
        }
        Ok(())
    }

    /// [`policy::marker_wanted`].
    // TRLC-LINKS: REQ-FW-040
    pub fn marker_wanted(&self) -> bool {
        policy::marker_wanted(self.ours)
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-044
    fn writer(&mut self, record: u32) -> Result<(&mut BoardEmmc, &mut PartitionWrite), StoreError> {
        match (&mut self.emmc, &mut self.write) {
            (Some(e), Some((r, w))) if *r == record => Ok((e, w)),
            _ => Err(StoreError::Refused),
        }
    }
}

impl PartitionDevice for Card {
    // TRLC-LINKS: REQ-FW-044
    fn partition(&self, record: u32) -> Option<Partition> {
        part(record).map(|p| Partition {
            record,
            header_lba: u64::from(p.header),
            capacity: u64::from(p.capacity),
        })
    }

    // TRLC-LINKS: REQ-FW-041
    fn header(&mut self, record: u32) -> Result<[u8; 16], StoreError> {
        let sec = self.header_sector(Failures::TRIES, record)?;
        sec.first_chunk().copied().ok_or(StoreError::Read)
    }

    // TRLC-LINKS: REQ-FW-043
    fn look_again(&mut self) {
        if let Some(card) = &mut self.emmc {
            card.look_again();
        }
    }

    // TRLC-LINKS: REQ-FW-043
    fn copy_state(&mut self, record: u32) -> CopyState {
        let state = match (u8::try_from(record), self.get()) {
            (Ok(r), Ok(card)) => card.copy_state(r),
            _ => CopyState::Unreadable,
        };
        // it has brought the card up again itself: not once more in this request
        self.tried |= self.info().is_none();
        state
    }

    /// Whether record 0 carries our tag. If it cannot be read, it does as far as the rules go.
    // TRLC-LINKS: REQ-FW-043
    fn keeps_twin(&mut self, record: u32) -> bool {
        if let Some(known) = self.ours {
            return known;
        }
        let mut f = Finder::new(UPDATE_SERVICE);
        let r = self
            .storage_header(record)
            .and_then(|h| self.data_pieces(record, (0, h.size), |b| f.feed(b)));
        if r.is_err() {
            return true;
        }
        self.ours = Some(f.found());
        f.found()
    }

    // TRLC-LINKS: REQ-FW-044
    fn addressing_proven(&mut self) -> bool {
        if self.get().is_err() || !wdt::is_long() {
            return false;
        }
        if !self.proven.holds(self.info().as_ref()) {
            // time of its own: neither a host copy that cannot be read nor a bad header may block the
            // proof
            let before = core::mem::replace(&mut self.failures, Failures::of_the_proof());
            let sectors = self.info().map_or(0, |i| i.sectors);
            let is_proven = policy::addressing_proven(sectors, |r| self.look_at_header(r));
            self.failures = before;
            self.proven = Proof::of(self.info().filter(|_| is_proven));
        }
        self.proven.holds(self.info().as_ref())
    }

    /// The service has applied the rules of §4, the unlock among them; the board support applies
    /// its own twin rule to every other case.
    // TRLC-LINKS: REQ-FW-042, REQ-FW-043, REQ-FW-044
    fn open(&mut self, record: u32) -> Result<(), StoreError> {
        self.write = None;
        let r = u8::try_from(record).map_err(|_| StoreError::Refused)?;
        if r == 0 {
            self.ours = None;
        }
        let card = self.get()?;
        let w = match r {
            0 => card.open_unreadable(),
            _ => card.open_partition(r),
        };
        self.write = Some((record, w.map_err(error)?));
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-042, REQ-FW-044
    fn data(&mut self, record: u32, offset: u64, bytes: &[u8]) -> Result<(), StoreError> {
        let (card, w) = self.writer(record)?;
        card.write_partition_data(w, offset, bytes).map_err(error)
    }

    // TRLC-LINKS: REQ-FW-041
    fn read_data(&mut self, record: u32, offset: u64, buf: &mut [u8]) -> Result<(), StoreError> {
        let p = part(record).ok_or(StoreError::Read)?;
        let mut at = usize::try_from(offset).map_err(|_| StoreError::Read)?;
        let mut sec = [0; SECTOR];
        let mut left = buf;
        while !left.is_empty() {
            let lba = u32::try_from(at / SECTOR).map_err(|_| StoreError::Read)?;
            self.read(p.data + lba, &mut sec)?;
            let from = sec.get(at % SECTOR..).ok_or(StoreError::Read)?;
            let n = from.len().min(left.len());
            let (now, rest) = left.split_at_mut(n);
            for (d, s) in now.iter_mut().zip(from) {
                *d = *s;
            }
            at += n;
            left = rest;
        }
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-042
    fn finish(&mut self, record: u32, header: &[u8; 16]) -> Result<(), StoreError> {
        let (card, w) = self.writer(record)?;
        let r = card.finish_partition(w, &PartitionHeader::parse(header));
        self.write = None;
        r.map_err(error)?;
        if record == 0 {
            // the marker of the exit depends on what record 0 holds now; errors of the read-back
            // before must not keep it from being read
            self.failures = Failures::default();
            self.keeps_twin(0);
        }
        Ok(())
    }
}
