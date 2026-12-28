// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A fresh volume.
use super::volume::{geometry, BOOT_COPY, SIGNED};
use super::*;
use crate::{BlockDev, Error};
use alloc::vec;
use alloc::vec::Vec;

pub const README: &str = "open helix sounds drive\r\n\r\n\
SOUNDS  sound modules (.ohx)\r\n\
IRS     impulse responses (.ohi)\r\n\
MODELS  amp models (.ohm)\r\n\r\n\
The sound studio makes .ohi and .ohm files from .wav and .nam files.\r\n\
Eject the drive before you unplug it. The unit then checks every file;\r\n\
its library page lists the ones it cannot use, with the reason.\r\n";

/// Clusters of a fresh volume: the root folder, the folders of the library, the README.
const ROOT: u32 = 2;
const FIRST_FOLDER: u32 = 3;
const README_AT: u32 = FIRST_FOLDER + FOLDERS.len() as u32;

/// Format `dev` (the volume window). The boot sector comes last: a volume without one is not
/// mounted half-formatted.
// TRLC-LINKS: REQ-FW-083
pub fn format<D: BlockDev>(dev: &mut D, g: &Geometry, vol_id: u32) -> Result<(), Error> {
    if !g.is_fat32() || dev.sectors() < g.total {
        return Err(Error::Range);
    }
    zero(dev, g.data_start())?;
    let used = fat_start();
    for f in 0..g.fats {
        dev.write(g.reserved + f * g.fat_sectors, &used)?;
    }
    write_files(dev, g)?;
    let boot = boot_sector(g, vol_id);
    dev.write(BOOT_COPY, &boot)?;
    dev.write(7, &info_sector())?;
    dev.write(1, &info_sector())?;
    dev.write(0, &boot)
}

/// Whether the volume is one whose format was cut short, so that nothing can be lost in it: there is no boot
/// sector, neither in its place nor in the copy, and the first sector of the FAT holds nothing or a fresh start.
/// `fill` is what the sectors held before.
// TRLC-LINKS: REQ-FW-083, REQ-FW-375
pub fn is_unfinished<D: BlockDev>(dev: &mut D, g: &Geometry, fill: u8) -> Result<bool, Error> {
    let mut b = [0u8; SECTOR];
    for lba in [0, BOOT_COPY] {
        dev.read(lba, &mut b)?;
        if b.ends_with(&SIGNED) {
            return Ok(false);
        }
    }
    dev.read(g.reserved, &mut b)?;
    let is_empty = b.iter().all(|v| [0, fill].contains(v));
    Ok(is_empty || b == fat_start())
}

/// Write a first sector that is no boot sector again from its copy. Whether the volume mounts then.
// TRLC-LINKS: REQ-FW-375
pub fn mend_boot<D: BlockDev>(dev: &mut D) -> Result<bool, Error> {
    let mut b = [0u8; SECTOR];
    dev.read(0, &mut b)?;
    if b.ends_with(&SIGNED) {
        // of another kind: a computer has made it
        return Ok(false);
    }
    dev.read(BOOT_COPY, &mut b)?;
    if geometry(&b, dev.sectors()).is_none() {
        return Ok(false);
    }
    dev.write(0, &b).map(|()| true)
}

/// The first `end` sectors, in writes of 8 KiB.
// TRLC-LINKS: REQ-FW-083
fn zero<D: BlockDev>(dev: &mut D, end: u32) -> Result<(), Error> {
    let zero = vec![0u8; 16 * SECTOR];
    for lba in (0..end).step_by(16) {
        let n = (end - lba).min(16) as usize;
        dev.write(lba, &zero[..n * SECTOR])?;
    }
    Ok(())
}

/// The first sector of a FAT: media type, and one cluster for each file and folder.
// TRLC-LINKS: REQ-FW-083
fn fat_start() -> [u8; SECTOR] {
    let mut b = [0u8; SECTOR];
    put32(&mut b, 0, 0x0FFF_FFF8);
    for c in 1..=README_AT as usize {
        put32(&mut b, 4 * c, END);
    }
    b
}

/// The root folder, the empty folders and the README.
// TRLC-LINKS: REQ-FW-083
fn write_files<D: BlockDev>(dev: &mut D, g: &Geometry) -> Result<(), Error> {
    let readme = (short_name("README.TXT"), ARCHIVE);
    let mut root = vec![folder_entry((*b"OHSOUNDS   ", LABEL), (0, 0))];
    for (c, name) in (FIRST_FOLDER..).zip(FOLDERS) {
        root.push(folder_entry((short_name(name), FOLDER), (c, 0)));
        let own = folder_entry((*b".          ", FOLDER), (c, 0));
        let parent = folder_entry((*b"..         ", FOLDER), (0, 0));
        dev.write(g.cluster_lba(c), &cluster(g, &[own, parent].concat()))?;
    }
    root.push(folder_entry(readme, (README_AT, README.len() as u32)));
    dev.write(g.cluster_lba(README_AT), &cluster(g, README.as_bytes()))?;
    dev.write(g.cluster_lba(ROOT), &cluster(g, &root.concat()))
}

/// A cluster that begins with `data`.
// TRLC-LINKS: REQ-FW-083
fn cluster(g: &Geometry, data: &[u8]) -> Vec<u8> {
    let mut b = data.to_vec();
    b.resize(g.cluster_bytes(), 0);
    b
}

// TRLC-LINKS: REQ-FW-083
fn boot_sector(g: &Geometry, vol_id: u32) -> [u8; SECTOR] {
    let mut b = [0u8; SECTOR];
    b[..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    b[3..11].copy_from_slice(b"OHFW1.0 ");
    put16(&mut b, 11, SECTOR as u16);
    b[13] = g.spc as u8;
    put16(&mut b, 14, g.reserved as u16);
    b[16] = g.fats as u8;
    b[21] = 0xF8;
    put16(&mut b, 24, 63);
    put16(&mut b, 26, 255);
    put32(&mut b, 32, g.total);
    put32(&mut b, 36, g.fat_sectors);
    put32(&mut b, 44, ROOT);
    put16(&mut b, 48, 1);
    put16(&mut b, 50, 6);
    b[64] = 0x80;
    b[66] = 0x29;
    put32(&mut b, 67, vol_id);
    b[71..82].copy_from_slice(b"OHSOUNDS   ");
    b[82..90].copy_from_slice(b"FAT32   ");
    b[510..].copy_from_slice(&SIGNED);
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RamDev;

    /// The fields in which a computer finds the volume, as Microsoft's FAT32 File System
    /// Specification 1.03 places them.
    #[test]
    // TRLC-LINKS: REQ-FW-083, REQ-FW-085
    fn a_computer_reads_the_volume_from_the_first_sector() {
        let g = Geometry::DRIVE;
        let b = boot_sector(&g, 0x1234_5678);
        let get = |at: usize, n: usize| (0..n).fold(0, |v, i| v | u32::from(b[at + i]) << (8 * i));
        let fields = [
            (11, 2),
            (13, 1),
            (14, 2),
            (16, 1),
            (17, 4),
            (21, 1),
            (22, 2),
        ];
        let disk = [512, g.spc, g.reserved, 2, 0, 0xF8, 0];
        assert_eq!(fields.map(|(at, n)| get(at, n)), disk);
        let sizes = [(32, 4), (36, 4), (40, 4), (44, 4), (48, 2), (50, 2)];
        let fat32 = [g.total, g.fat_sectors, 0, 2, 1, 6];
        assert_eq!(sizes.map(|(at, n)| get(at, n)), fat32);
        assert_eq!(
            [get(64, 1), get(66, 1), get(67, 4)],
            [0x80, 0x29, 0x1234_5678]
        );
        assert_eq!((&b[82..90], get(510, 2)), (&b"FAT32   "[..], 0xAA55));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-083
    fn clearing_ends_at_the_sector() {
        let mut dev = RamDev::new(48, 7);
        zero(&mut dev, 20).unwrap();
        let (cleared, rest) = dev.data.split_at(20 * SECTOR);
        assert!(cleared.iter().all(|b| *b == 0));
        assert!(rest.iter().all(|b| *b == 7));
    }
}
