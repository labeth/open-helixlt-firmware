// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Changing a volume: a file is written into free clusters first, and only [`Volume::commit`]
//! enters it into the FAT and then into its folder. What is cut short before leaves the volume
//! as it was, and the free clusters free (`docs/editor-protocol-impl.md` §4).
use super::*;
use crate::{BlockDev, Error};
use alloc::vec;
use alloc::vec::Vec;

/// A file to enter: 8.3 name, size and where it was written.
#[derive(Clone, Copy, Debug)]
pub struct New<'a> {
    pub name: &'a str,
    pub size: u32,
    /// The space that a [`Search`] found.
    pub runs: &'a [Run],
    /// Read to its end.
    pub folder: &'a Folder,
}

/// A file to delete: where it is, and its entry.
#[derive(Clone, Copy, Debug)]
pub struct Old<'a> {
    pub size: u32,
    pub runs: &'a [Run],
    pub name: &'a str,
    pub at: Place,
    pub before: Before,
}

/// The parts that take a file out of its folder: its entry, and what is left of a long name in the two sectors
/// before.
const ENTRY_PARTS: usize = 3;

/// FAT entries in groups that lie in one sector each.
// TRLC-LINKS: REQ-FW-087
fn by_sector<'e>(
    g: &Geometry,
    entries: &'e [(u32, u32)],
) -> impl Iterator<Item = &'e [(u32, u32)]> + use<'e> {
    let g = *g;
    entries.chunk_by(move |a, b| g.fat_entry(a.0).0 == g.fat_entry(b.0).0)
}

impl<D: BlockDev> Volume<'_, D> {
    /// The clusters of a file of `size` bytes in `runs`, in order, and the one that a [`Search`] may have found
    /// beside them.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-254
    fn clusters_of(&self, runs: &[Run], size: u32) -> (Vec<u32>, Option<u32>) {
        let of_run = |&(lba, n): &Run| {
            let first = (lba - self.g.data_start()) / self.g.spc + 2;
            first..first + n / self.g.spc
        };
        let mut all: Vec<u32> = runs.iter().flat_map(of_run).collect();
        let need = (size as usize).div_ceil(self.g.cluster_bytes());
        let spare = all.split_off(need.min(all.len())).first().copied();
        (all, spare)
    }

    /// Change FAT entries that lie in one sector, in all FATs.
    // TRLC-LINKS: REQ-FW-087
    pub(super) fn set_sector(&mut self, entries: &[(u32, u32)]) -> Result<(), Error> {
        let (lba, _) = self.g.fat_entry(entries[0].0);
        self.next(entries[0].0)?;
        for (c, v) in entries {
            let at = self.g.fat_entry(*c).1;
            let kept = get32(&self.fat.1, at) & RESERVED;
            put32(&mut self.fat.1, at, kept | v & END);
        }
        for f in 0..self.g.fats {
            self.dev.write(lba + f * self.g.fat_sectors, &self.fat.1)?;
        }
        Ok(())
    }

    /// Enter a written file into its folder. Each call does one part, from 0 on, with few writes, so that the
    /// caller can do something else in between; after the last one the file is there,
    /// and its place is returned ([`Entry::at`]).
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350
    // ENGMODEL-LINKS: FLOW-FW-UPLOAD
    pub fn commit(&mut self, f: &New, part: usize) -> Result<Option<Place>, Error> {
        let (chain, spare) = self.clusters_of(f.runs, f.size);
        // a full folder grows by the cluster that is left
        let grown = match f.folder.free {
            Some(_) => None,
            None => Some((f.folder.end()?, spare.ok_or(Error::Full)?)),
        };
        let new = grown.map(|(_, c)| c);
        let Some(group) = part.checked_sub(2) else {
            return self.prepare(part, new).map(|()| None);
        };
        let mut links = links(&chain);
        links.extend(grown.iter().flat_map(|(last, c)| [(*c, END), (*last, *c)]));
        if let Some(group) = by_sector(&self.g, &links).nth(group) {
            return self.set_sector(group).map(|()| None);
        }
        let start = new.map(|c| (self.g.cluster_lba(c), 0));
        let place = start.or(f.folder.free).ok_or(Error::Full)?;
        let first = chain.first().copied().unwrap_or(0);
        let e = folder_entry((short_name(f.name), ARCHIVE), (first, f.size));
        self.change_entry(place, &e).map(|()| Some(place))
    }

    /// The first two parts of entering a file: the count of free clusters becomes unknown, and a new cluster
    /// of the folder is empty.
    // TRLC-LINKS: REQ-FW-087
    fn prepare(&mut self, part: usize, new: Option<u32>) -> Result<(), Error> {
        match (part, new) {
            (0, _) => self
                .info
                .map_or(Ok(()), |lba| self.dev.write(lba, &info_sector())),
            (_, Some(c)) => {
                let empty = vec![0; self.g.cluster_bytes()];
                self.dev.write(self.g.cluster_lba(c), &empty)
            }
            _ => Ok(()),
        }
    }

    // TRLC-LINKS: REQ-FW-087, REQ-FW-254
    fn change_entry(&mut self, (lba, at): Place, new: &[u8]) -> Result<(), Error> {
        let mut b = [0u8; SECTOR];
        self.dev.read(lba, &mut b)?;
        b[at..at + new.len()].copy_from_slice(new);
        self.dev.write(lba, &b)
    }

    /// The first parts of deleting a file: its entry goes at once, with what stands of a long name in the same
    /// sector; then what the two sectors before have of the name. A computer finds a name without its entry a fault
    /// ("orphans" in Microsoft's document, "FAT Long Directory Entries").
    // TRLC-LINKS: REQ-FW-254, REQ-FW-399
    fn erase_entry(&mut self, f: &Old, part: usize) -> Result<(), Error> {
        let sum = checksum(&short_name(f.name));
        let [far, near] = f.before;
        let places = [f.at, (near, SECTOR), (far, SECTOR)];
        // the name reaches a sector only when it fills the ones behind
        for place in places.into_iter().take(part) {
            if !self.is_filled(place, sum)? {
                return Ok(());
            }
        }
        let Some((lba, end)) = places.get(part).filter(|(lba, _)| *lba != 0) else {
            return Ok(());
        };
        let mut b = [0u8; SECTOR];
        self.dev.read(*lba, &mut b)?;
        let (entries, _) = b.as_chunks_mut::<32>();
        let end = end / 32;
        let name = name_parts(entries.get(..end).unwrap_or_default(), sum);
        // behind the name in its own sector stands the entry itself
        let all = name.saturating_add(usize::from(part == 0));
        let erased = entries.iter_mut().skip(end.saturating_sub(name));
        erased.take(all).for_each(|e| e[0] = FREE);
        self.dev.write(*lba, &b)
    }

    /// Whether the long name of a short one with the checksum `sum` fills a sector up to `end`.
    // TRLC-LINKS: REQ-FW-399
    fn is_filled(&mut self, (lba, end): Place, sum: u8) -> Result<bool, Error> {
        let mut b = [0u8; SECTOR];
        self.dev.read(lba, &mut b)?;
        let entries = b.as_chunks().0.get(..end / 32).unwrap_or_default();
        Ok(lba != 0 && name_parts(entries, sum) == entries.len())
    }

    /// Delete a file in parts as [`Self::commit`] enters one: with the first it is gone, the other ones free
    /// its clusters. True when nothing is left to do.
    // TRLC-LINKS: REQ-FW-254, REQ-FW-351
    pub fn delete(&mut self, f: &Old, part: usize) -> Result<bool, Error> {
        let Some(part) = part.checked_sub(ENTRY_PARTS) else {
            if part == 0 {
                self.prepare(0, None)?;
            }
            return self.erase_entry(f, part).map(|()| false);
        };
        let (chain, _) = self.clusters_of(f.runs, f.size);
        let free: Vec<_> = chain.into_iter().map(|c| (c, 0)).collect();
        if let Some(group) = by_sector(&self.g, &free).nth(part) {
            return self.set_sector(group).map(|()| false);
        }
        Ok(true)
    }
}

/// How many entries at the end of `all` hold parts of the long name of a short one with the checksum `sum`, also if they
/// are free already.
// TRLC-LINKS: REQ-FW-399
fn name_parts(all: &[[u8; 32]], sum: u8) -> usize {
    let is_part = |e: &&[u8; 32]| e[11] == LONG && e[13] == sum;
    all.iter().rev().take_while(is_part).count()
}

/// FAT entries that make a chain of the clusters.
// TRLC-LINKS: REQ-FW-087
fn links(chain: &[u32]) -> Vec<(u32, u32)> {
    let next = chain.iter().skip(1).copied().chain([END]);
    chain.iter().copied().zip(next).collect()
}
