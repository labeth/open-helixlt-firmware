// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Firmware storage (`docs/preset-format.md` §3–4, `open-helixlt-sounds/docs/usb-drive.md`).
//!
//! Everything here works on a [`BlockDev`]: a window of sectors whose bounds the device side
//! enforces (on the unit `helixlt_bsp::emmc_map::SectorWindow` through `BoardEmmc`), so this
//! crate can never address a sector outside the window it was given.
#![no_std]
extern crate alloc;

pub mod drive;
pub mod fat;
pub mod kept;
mod mark;
pub mod patience;
pub mod queue;
pub mod slots;

pub const SECTOR: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The device refused or failed the access.
    Io,
    /// Address outside the window.
    Range,
    /// More data than a slot takes.
    TooBig,
    /// No such slot.
    Slot,
    /// No store or volume (format it first).
    NotFormatted,
    /// No free space.
    Full,
    /// A copy between the store and its backup is going on.
    Busy,
    /// It is of a version that this program does not know.
    Version,
}

/// A window of 512-byte sectors, addressed from 0.
pub trait BlockDev {
    /// Number of sectors in the window.
    fn sectors(&self) -> u32;
    /// Read `buf.len() / 512` sectors from `lba`.
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error>;
    /// Write `buf.len() / 512` sectors at `lba`.
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error>;
}

/// A RAM-backed window for tests and tools; counts writes and can fail the n-th write
/// (power-loss tests).
#[derive(Clone, Debug)]
pub struct RamDev {
    pub data: alloc::vec::Vec<u8>,
    pub writes: u32,
    /// Sectors read and written.
    pub moved: usize,
    /// Fail (and tear: only the first half of the sectors land) write number `n`.
    pub tear_at: Option<u32>,
}

impl RamDev {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    pub fn new(sectors: u32, fill: u8) -> Self {
        RamDev {
            data: alloc::vec![fill; sectors as usize * SECTOR],
            writes: 0,
            moved: 0,
            tear_at: None,
        }
    }
}

impl BlockDev for RamDev {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn sectors(&self) -> u32 {
        (self.data.len() / SECTOR) as u32
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        let s = lba as usize * SECTOR;
        if lba as u64 + (buf.len() / SECTOR) as u64 > self.sectors() as u64 {
            return Err(Error::Range);
        }
        self.moved += buf.len() / SECTOR;
        buf.copy_from_slice(&self.data[s..s + buf.len()]);
        Ok(())
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        let s = lba as usize * SECTOR;
        if lba as u64 + (buf.len() / SECTOR) as u64 > self.sectors() as u64 {
            return Err(Error::Range);
        }
        self.writes += 1;
        self.moved += buf.len() / SECTOR;
        if self.tear_at == Some(self.writes) {
            let half = (buf.len() / SECTOR).div_ceil(2) * SECTOR / 2;
            self.data[s..s + half].copy_from_slice(&buf[..half]);
            return Err(Error::Io);
        }
        self.data[s..s + buf.len()].copy_from_slice(buf);
        Ok(())
    }
}
