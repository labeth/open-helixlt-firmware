// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! FAT32 of the USB-drive volume (usb-drive.md §5): the formatter, and the little the library
//! needs of the file system while the computer does not have the drive. Structures follow
//! Microsoft's "FAT: General Overview of On-Disk Format" v1.03.
//!
//! [`Volume`] reads folders and says which sectors hold a file; [`read_at`] and [`write_at`]
//! then work on those sectors alone, in pieces of any size. What goes over a folder, a chain or the whole FAT
//! is done in steps, for a main loop that has other work.
mod change;
mod format;
mod runs;
mod search;
#[cfg(test)]
pub mod tests;
mod volume;

pub use change::{New, Old};
pub use format::{format, is_unfinished, mend_boot, README};
pub use runs::{bytes_of, read_at, write_at, Run};
pub use search::Search;
pub use volume::{Entry, Folder, Volume};

use runs::add_run;

use crate::SECTOR;

/// The folders of the library.
pub const FOLDERS: [&str; 3] = ["SOUNDS", "IRS", "MODELS"];

/// Geometry of a volume (usb-drive.md §5 for the one of the unit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub total: u32,
    /// Sectors of a cluster.
    pub spc: u32,
    pub reserved: u32,
    pub fats: u32,
    pub fat_sectors: u32,
}

impl Geometry {
    pub const DRIVE: Geometry = Geometry {
        total: 0x7F800,
        spc: 4,
        reserved: 2070,
        fats: 2,
        fat_sectors: 1013,
    };
    // TRLC-LINKS: REQ-FW-083
    pub fn data_start(&self) -> u32 {
        self.reserved + self.fats * self.fat_sectors
    }
    // TRLC-LINKS: REQ-FW-083
    pub fn clusters(&self) -> u32 {
        (self.total - self.data_start()) / self.spc
    }
    // TRLC-LINKS: REQ-FW-083
    pub fn cluster_lba(&self, c: u32) -> u32 {
        self.data_start() + (c - 2) * self.spc
    }
    // TRLC-LINKS: REQ-FW-083
    pub const fn cluster_bytes(&self) -> usize {
        self.spc as usize * SECTOR
    }
    /// Sector and byte in it of the FAT entry of cluster `c`.
    // TRLC-LINKS: REQ-FW-083
    fn fat_entry(&self, c: u32) -> (u32, usize) {
        let per_sector = SECTOR as u32 / 4;
        let at = (c % per_sector) as usize * 4;
        (self.reserved + c / per_sector, at)
    }
    /// Whether the FAT has an entry for every cluster.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-085
    fn has_entries(&self) -> bool {
        let entries = self.fat_sectors as u64 * (SECTOR / 4) as u64;
        entries >= self.clusters() as u64 + 2
    }
    /// Whether the FAT has an entry for every cluster, and these are enough for FAT32.
    // TRLC-LINKS: REQ-FW-083
    fn is_fat32(&self) -> bool {
        self.has_entries() && self.clusters() >= 65_525
    }
    /// Whether a volume with this geometry, read from a boot sector, can be on a device of
    /// `sectors`.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-085
    fn is_on(&self, sectors: u32) -> bool {
        let fats = (self.fats as u64) * self.fat_sectors as u64;
        let has_data = self.reserved as u64 + fats < self.total as u64 && self.total <= sectors;
        let has_parts = self.spc != 0 && self.fats != 0;
        has_parts && has_data && self.has_entries()
    }
}

/// Where the entry of a file or folder is: its sector, and the byte in it.
pub type Place = (u32, usize);
/// The two sectors of a folder before one of its sectors; 0 for one that there is not.
pub type Before = [u32; 2];
/// Sectors of the FAT that one step reads at most.
const SECTORS_A_STEP: u32 = 4;
/// The bits of a FAT entry that are no part of it. Only a format changes them (Microsoft's document, "FAT Data
/// Structure").
const RESERVED: u32 = 0xF000_0000;
/// The last cluster of a chain.
const END: u32 = 0x0FFF_FFFF;
/// Whether a FAT entry ends a chain: a computer may write another end than ours.
// TRLC-LINKS: REQ-FW-085, REQ-FW-087
fn is_end(entry: u32) -> bool {
    (0x0FFF_FFF8..=END).contains(&entry)
}
const FOLDER: u8 = 0x10;
const LABEL: u8 = 0x08;
const HIDDEN: u8 = 0x02;
/// The first byte of an entry that is free.
const FREE: u8 = 0xE5;
/// The attributes of an entry that holds a part of a long name.
const LONG: u8 = 0x0F;
const ARCHIVE: u8 = 0x20;
/// 2026-01-01 as a FAT date (fixed: the unit has no calendar).
const DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;

// TRLC-LINKS: REQ-FW-083
fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
// TRLC-LINKS: REQ-FW-083
fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
// TRLC-LINKS: REQ-FW-085
fn get16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
// TRLC-LINKS: REQ-FW-085
fn get32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// The 11 bytes of an 8.3 name.
// TRLC-LINKS: REQ-FW-083, REQ-FW-087
fn short_name(name: &str) -> [u8; 11] {
    let (base, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut n = [b' '; 11];
    let upper = |s: &str, d: &mut [u8]| {
        d.iter_mut()
            .zip(s.bytes())
            .for_each(|(d, c)| *d = c.to_ascii_uppercase());
    };
    upper(base, &mut n[..8]);
    upper(ext, &mut n[8..]);
    n
}

/// The checksum of a short name in the parts of the long one (Microsoft's document, "FAT Long Directory Entries").
// TRLC-LINKS: REQ-FW-399
fn checksum(short: &[u8]) -> u8 {
    short
        .iter()
        .fold(0u8, |sum, b| sum.rotate_right(1).wrapping_add(*b))
}

/// A folder entry `(name, attributes)` for what is at `(cluster, size)`.
// TRLC-LINKS: REQ-FW-083, REQ-FW-087
fn folder_entry((name, attr): ([u8; 11], u8), (cluster, size): (u32, u32)) -> [u8; 32] {
    let mut b = [0u8; 32];
    b[..11].copy_from_slice(&name);
    b[11] = attr;
    put16(&mut b, 16, DATE);
    put16(&mut b, 18, DATE);
    put16(&mut b, 20, (cluster >> 16) as u16);
    put16(&mut b, 24, DATE);
    put16(&mut b, 26, cluster as u16);
    put32(&mut b, 28, size);
    b
}

/// The sector with the count of free clusters, given as unknown: whoever needs it counts.
// TRLC-LINKS: REQ-FW-083, REQ-FW-087
fn info_sector() -> [u8; SECTOR] {
    let mut b = [0u8; SECTOR];
    put32(&mut b, 0, 0x4161_5252);
    put32(&mut b, 484, 0x6141_7272);
    put32(&mut b, 488, u32::MAX);
    put32(&mut b, 492, u32::MAX);
    put32(&mut b, 508, 0xAA55_0000);
    b
}
