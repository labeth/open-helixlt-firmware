// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Looking for free clusters. The FAT has about a thousand sectors, too many for one pass of the main loop.
use super::*;
use crate::{BlockDev, Error};
use alloc::vec;
use alloc::vec::Vec;

/// Entries in a sector of the FAT.
const ENTRIES: u32 = (SECTOR / 4) as u32;

/// The search for free clusters, from the start of the volume on.
#[derive(Clone, Debug, Default)]
pub struct Search {
    /// The file needs so many bytes; none when the free ones are only counted.
    pub bytes: Option<u32>,
    /// Clusters looked at.
    seen: u32,
    /// What was found: for the file and, when there is so much, one cluster more. The folder takes that one
    /// when it has to grow.
    pub runs: Vec<Run>,
    /// Bytes found.
    pub found: u32,
}

impl Search {
    /// Look for `bytes`, or count what is free.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-352
    pub fn new(bytes: Option<u32>) -> Self {
        Search {
            bytes,
            ..Self::default()
        }
    }

    /// The space, when the volume has it.
    // TRLC-LINKS: REQ-FW-087
    pub fn space(&self) -> Option<Vec<Run>> {
        let has_space = self.bytes.is_some_and(|b| self.found >= b);
        has_space.then(|| self.runs.clone())
    }

    /// Whether nothing more is wanted when a cluster has `cluster` bytes.
    // TRLC-LINKS: REQ-FW-087
    fn is_enough(&self, cluster: u32) -> bool {
        self.bytes.is_some_and(|b| {
            u64::from(self.found) >= u64::from(b).saturating_add(u64::from(cluster))
        })
    }

    /// A free cluster.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-352
    fn add(&mut self, run: Run) {
        self.found = self
            .found
            .saturating_add(run.1.saturating_mul(SECTOR as u32));
        if self.bytes.is_some() {
            add_run(&mut self.runs, run);
        }
    }
}

impl<D: BlockDev> Volume<'_, D> {
    /// Look at a few sectors of the FAT; true when the search is over. Nothing is written.
    // TRLC-LINKS: REQ-FW-087, REQ-FW-350, REQ-FW-352
    pub fn search(&mut self, s: &mut Search) -> Result<bool, Error> {
        let first = s.seen / ENTRIES;
        let n = SECTORS_A_STEP.min(self.g.fat_sectors.saturating_sub(first));
        let mut b = vec![0u8; SECTOR.saturating_mul(n as usize)];
        self.dev
            .read(self.g.reserved.saturating_add(first), &mut b)?;
        let cluster = self.g.cluster_bytes() as u32;
        let end = self.g.clusters().saturating_add(2);
        // (the first two entries stand for no cluster)
        let clusters = (first.saturating_mul(ENTRIES)..end).zip(b.chunks_exact(4));
        for (c, _) in clusters.filter(|(c, e)| *c >= 2 && get32(e, 0) & END == 0) {
            if s.is_enough(cluster) {
                return Ok(true);
            }
            s.add((self.g.cluster_lba(c), self.g.spc));
        }
        s.seen = first.saturating_add(n).saturating_mul(ENTRIES);
        Ok(s.seen >= end || s.is_enough(cluster))
    }
}
