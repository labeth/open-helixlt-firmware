// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Reading a volume: its folders, and where its files are.
use super::*;
use crate::{BlockDev, Error};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

/// Clusters of a folder, at most: 4096 entries (a damaged chain may be a loop).
const MAX_FOLDER: usize = 64;

/// A file or folder, by its 8.3 name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub is_folder: bool,
    pub cluster: u32,
    pub size: u32,
    /// Sector and byte in it of the entry.
    pub at: Place,
    /// A long name begins there, when it does not fit before the entry.
    pub before: Before,
}

/// Entries of a folder in a sector.
const IN_SECTOR: usize = SECTOR / 32;

impl Entry {
    /// The entry in the 32 bytes `e`; none for a free place, a part of a long name, the label
    /// of the volume, `.` and `..`, and what the computer hides (its own notes on files).
    // TRLC-LINKS: REQ-FW-085
    fn read(e: &[u8; 32], (at, before): (Place, Before)) -> Option<Entry> {
        if matches!(e[0], 0 | FREE | b'.') || e[11] & (LABEL | HIDDEN) != 0 {
            return None;
        }
        let part = |b: &[u8]| String::from(core::str::from_utf8(b).unwrap_or("?").trim_end());
        let mut name = part(&e[..8]);
        let ext = part(&e[8..11]);
        if !ext.is_empty() {
            name.push('.');
            name.push_str(&ext);
        }
        Some(Entry {
            name,
            is_folder: e[11] & FOLDER != 0,
            cluster: (get16(e, 20) as u32) << 16 | get16(e, 26) as u32,
            size: get32(e, 28),
            at,
            before,
        })
    }
}

/// A mounted volume.
#[derive(Debug)]
pub struct Volume<'d, D: BlockDev> {
    pub dev: &'d mut D,
    pub g: Geometry,
    pub root: u32,
    /// The sector with the count of free clusters; none when the volume has no such count.
    pub(super) info: Option<u32>,
    /// The FAT sector read last, and its number.
    pub(super) fat: (u32, [u8; SECTOR]),
    /// Sectors of the FAT read since the volume was mounted.
    loads: u32,
}

/// A folder that is read a cluster at a time, so that the caller can do something else in between.
#[derive(Clone, Debug)]
pub struct Folder {
    /// Looked for in the root first.
    name: Option<&'static str>,
    /// None for the first cluster of the root.
    next: Option<u32>,
    /// Clusters that may still be read: a damaged chain may be a loop.
    left: usize,
    /// The last cluster that was read.
    pub(super) last: u32,
    /// The last two sectors that were read.
    before: Before,
    /// The first free place, as [`Entry::at`].
    pub(super) free: Option<Place>,
}

impl Folder {
    /// The folder that a computer shows first.
    pub const ROOT: Folder = Folder {
        name: None,
        next: None,
        left: MAX_FOLDER,
        last: 0,
        before: [0; 2],
        free: None,
    };
    /// A folder of the root.
    // TRLC-LINKS: REQ-FW-085
    pub fn new(name: &'static str) -> Self {
        Folder {
            name: Some(name),
            ..Self::ROOT
        }
    }

    /// The cluster after which the folder can grow. A folder is read up to [`MAX_FOLDER`] clusters: nobody would
    /// see a file behind them. On a damaged volume the folder may have no cluster, or a chain without an end.
    // TRLC-LINKS: REQ-FW-087
    pub(super) fn end(&self) -> Result<u32, Error> {
        if self.left == 0 {
            return Err(Error::Full);
        }
        let is_whole = self.last != 0 && self.next.is_some_and(is_end);
        is_whole.then_some(self.last).ok_or(Error::NotFormatted)
    }
}

/// The sector with a copy of the first one.
pub(super) const BOOT_COPY: u32 = 6;

/// The geometry in a boot sector, when it is one of a FAT32 volume on a device of so many `sectors`.
// TRLC-LINKS: REQ-FW-083, REQ-FW-085
pub(super) fn geometry(b: &[u8; SECTOR], sectors: u32) -> Option<Geometry> {
    let g = Geometry {
        total: get32(b, 32),
        spc: b[13] as u32,
        reserved: get16(b, 14) as u32,
        fats: b[16] as u32,
        fat_sectors: get32(b, 36),
    };
    (is_boot_sector(b) && g.is_on(sectors)).then_some(g)
}

/// The end of a boot sector.
pub(super) const SIGNED: [u8; 2] = [0x55, 0xAA];

/// Boot signature, 512-byte sectors and the FAT32 file system type.
// TRLC-LINKS: REQ-FW-083, REQ-FW-085
fn is_boot_sector(b: &[u8; SECTOR]) -> bool {
    b.ends_with(&SIGNED) && get16(b, 11) == SECTOR as u16 && &b[82..87] == b"FAT32"
}

impl<'d, D: BlockDev> Volume<'d, D> {
    // TRLC-LINKS: REQ-FW-083, REQ-FW-085
    pub fn mount(dev: &'d mut D) -> Result<Self, Error> {
        let mut b = [0u8; SECTOR];
        // a first sector that cannot be read has a copy, always there (Microsoft's document, "FAT32 FSInfo
        // Sector Structure and Backup Boot Sector")
        dev.read(0, &mut b)
            .or_else(|_| dev.read(BOOT_COPY, &mut b))?;
        let g = geometry(&b, dev.sectors()).ok_or(Error::NotFormatted)?;
        Ok(Volume {
            root: get32(&b, 44),
            info: Some(get16(&b, 48).into()).filter(|lba| (1..g.reserved).contains(lba)),
            fat: (u32::MAX, b),
            loads: 0,
            dev,
            g,
        })
    }

    /// The FAT entry of cluster `c`.
    // TRLC-LINKS: REQ-FW-085, REQ-FW-087
    pub(super) fn next(&mut self, c: u32) -> Result<u32, Error> {
        let (lba, at) = self.g.fat_entry(c);
        if self.fat.0 != lba {
            self.fat.0 = u32::MAX;
            self.dev.read(lba, &mut self.fat.1)?;
            self.loads += 1;
            self.fat.0 = lba;
        }
        Ok(get32(&self.fat.1, at) & END)
    }

    // TRLC-LINKS: REQ-FW-085
    fn is_cluster(&self, c: u32) -> bool {
        (2..self.g.clusters() + 2).contains(&c)
    }

    /// Read the next cluster of `f`: its files and folders. None after the last one.
    // TRLC-LINKS: REQ-FW-085, REQ-FW-351
    pub fn read_on(&mut self, f: &mut Folder) -> Result<Option<Vec<Entry>>, Error> {
        let c = f.next.unwrap_or(self.root);
        if f.left == 0 || !self.is_cluster(c) {
            // the root ended without the folder
            return f.name.map_or(Ok(None), |_| Err(Error::NotFormatted));
        }
        let (all, free) = self.entries(c, f.before)?;
        if let Some(name) = f.name {
            let mut folders = all.iter().filter(|e| e.is_folder);
            if let Some(e) = folders.find(|e| e.name.eq_ignore_ascii_case(name)) {
                *f = Folder {
                    next: Some(e.cluster),
                    ..Folder::ROOT
                };
                return Ok(Some(Vec::new()));
            }
        }
        f.next = Some(self.next(c)?);
        f.left = f.left.saturating_sub(1);
        if f.name.is_some() {
            return Ok(Some(Vec::new()));
        }
        f.last = c;
        f.before = self.before((c, f.before), self.g.spc);
        f.free = f.free.or(free);
        Ok(Some(all))
    }

    /// The two sectors before sector `i` of cluster `c`, with those `before` the cluster.
    // TRLC-LINKS: REQ-FW-399
    fn before(&self, (c, [far, near]): (u32, Before), i: u32) -> Before {
        let first = self.g.cluster_lba(c);
        match i {
            0 => [far, near],
            1 => [near, first],
            _ => [2, 1].map(|back| first.saturating_add(i).saturating_sub(back)),
        }
    }

    /// What is in cluster `c` of a folder, with the sectors `before` it, and its first free place.
    // TRLC-LINKS: REQ-FW-085, REQ-FW-087
    fn entries(&mut self, c: u32, before: Before) -> Result<(Vec<Entry>, Option<Place>), Error> {
        let first = self.g.cluster_lba(c);
        let mut buf = vec![0u8; self.g.cluster_bytes()];
        self.dev.read(first, &mut buf)?;
        // the sector in the cluster, and the place in the sector
        let sector = |i: usize| (i / IN_SECTOR) as u32;
        let at = |i: usize| {
            let place = (i % IN_SECTOR).saturating_mul(32);
            (first.saturating_add(sector(i)), place)
        };
        let entries = || buf.as_chunks::<32>().0.iter().enumerate();
        let is_free = |(_, e): &(usize, &[u8; 32])| matches!(e[0], 0 | FREE);
        let free = entries().find(is_free).map(|(i, _)| at(i));
        let near = |i: usize| self.before((c, before), sector(i));
        let all = entries().filter_map(|(i, e)| Entry::read(e, (at(i), near(i))));
        Ok((all.collect(), free))
    }

    /// Follow the chain of a file through a few sectors of the FAT: `left` clusters from `next` on, which are
    /// added to `runs`. The cluster to go on with.
    // TRLC-LINKS: REQ-FW-085, REQ-FW-250, REQ-FW-351
    pub fn follow(
        &mut self,
        (mut next, left): (u32, usize),
        runs: &mut Vec<Run>,
    ) -> Result<u32, Error> {
        for _ in 0..left {
            if self.loads == SECTORS_A_STEP {
                break;
            }
            if !self.is_cluster(next) {
                return Err(Error::Range);
            }
            add_run(runs, (self.g.cluster_lba(next), self.g.spc));
            next = self.next(next)?;
        }
        Ok(next)
    }
}
