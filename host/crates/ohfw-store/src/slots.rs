// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Slot store (`docs/preset-format.md` §3): settings, presets and songs, each in its slot.
//!
//! Sector 0 of the window says what it is for (`mark`); blocks of 4 KiB follow, more than there are
//! slots. A block names its slot: `u32 length, u32 sequence, u32 slot, u32 data CRC-32, u32
//! header CRC-32 (of the first 16 bytes)`, then the data. A write goes to a block that no slot
//! needs, so the previous file stays until the new one is whole; the valid block with the
//! highest sequence is the content of its slot.
use crate::{BlockDev, Error, SECTOR};
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;
use ohfw_proto::crc::crc32;

const HEADER: usize = 20;
const BLOCK_SECTORS: u32 = 8;
const BLOCK_BYTES: usize = BLOCK_SECTORS as usize * SECTOR;

/// The settings, 128 presets, 32 songs, and the list of allowed sounds in two parts.
pub const SLOTS: u16 = 163;
/// The slots of the presets.
pub const PRESETS: Range<u16> = 1..129;
/// Bytes a slot holds.
pub const MAX_DATA: usize = BLOCK_BYTES - HEADER;
/// Sectors of the window on the unit.
pub const SECTORS: u32 = 2047;
/// The mark and its copy take a sector each.
pub(crate) const BLOCKS: usize = ((SECTORS - 2) / BLOCK_SECTORS) as usize;

/// The sector behind the blocks: a copy of the first one (`mark`).
pub(crate) const MARK_COPY: u32 = 1 + BLOCKS as u32 * BLOCK_SECTORS;

/// What a block holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tag {
    slot: u16,
    seq: u32,
    /// CRC-32 of the data.
    sum: u32,
}

/// Word `i`; 0 when there is none.
// TRLC-LINKS: REQ-FW-011, REQ-FW-080
pub(crate) fn word(b: &[u8], i: usize) -> u32 {
    let four = b.chunks_exact(4).nth(i).and_then(|w| w.try_into().ok());
    four.map_or(0, u32::from_le_bytes)
}
// TRLC-LINKS: REQ-FW-011, REQ-FW-080
pub(crate) fn put_word(b: &mut [u8], i: usize, v: u32) {
    if let Some(four) = b.chunks_exact_mut(4).nth(i) {
        four.copy_from_slice(&v.to_le_bytes());
    }
}

/// The tag in the first bytes of a block, unless it is empty or damaged.
// TRLC-LINKS: REQ-FW-011, REQ-FW-080
fn tag(b: &[u8]) -> Option<Tag> {
    if crc32(b.get(..16)?) != word(b, 4) || word(b, 0) == 0 {
        return None;
    }
    let slot = u16::try_from(word(b, 2)).ok().filter(|s| *s < SLOTS)?;
    let (seq, sum) = (word(b, 1), word(b, 3));
    Some(Tag { slot, seq, sum })
}

/// Tag and data of a block, unless it is empty or damaged.
// TRLC-LINKS: REQ-FW-011, REQ-FW-080
fn decode(b: &[u8]) -> Option<(Tag, &[u8])> {
    let tag = tag(b)?;
    let data = b.get(HEADER..HEADER.checked_add(word(b, 0) as usize)?)?;
    (crc32(data) == tag.sum).then_some((tag, data))
}

// TRLC-LINKS: REQ-FW-011, REQ-FW-080
fn encode(t: Tag, data: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; BLOCK_BYTES];
    put_word(&mut b, 0, data.len() as u32);
    put_word(&mut b, 1, t.seq);
    put_word(&mut b, 2, t.slot as u32);
    put_word(&mut b, 3, t.sum);
    let head = crc32(&b[..16]);
    put_word(&mut b, 4, head);
    for (to, from) in b.iter_mut().skip(HEADER).zip(data) {
        *to = *from;
    }
    b
}

/// First sector of a block.
// TRLC-LINKS: REQ-FW-011
fn sector(block: usize) -> u32 {
    1 + block as u32 * BLOCK_SECTORS
}

// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
#[derive(Debug)]
pub struct Store<D: BlockDev> {
    pub dev: D,
    blocks: Vec<Option<Tag>>,
    /// Blocks that the device could not read, so nothing is written there; and what their first sector says when it
    /// can be read alone.
    unread: Vec<(usize, Option<Tag>)>,
    /// The block written last: the next write looks for a free one after it, so all wear alike.
    last: usize,
}

impl<D: BlockDev> Store<D> {
    /// The device back (tests; tools).
    // TRLC-LINKS: REQ-FW-080
    pub fn into_dev(self) -> D {
        self.dev
    }

    /// A store of which nothing is read yet.
    // TRLC-LINKS: REQ-FW-357
    pub(crate) fn unread(dev: D) -> Self {
        Store {
            dev,
            blocks: vec![None; BLOCKS],
            unread: Vec::new(),
            last: 0,
        }
    }

    /// Read what all blocks hold.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    pub fn open(dev: D) -> Result<Self, Error> {
        let mut s = Self::unread(dev);
        s.look_at_all()?;
        Ok(s)
    }

    /// Read what all blocks hold. One that cannot be read is left out; an error only when nothing is left.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080, REQ-FW-371
    pub(crate) fn look_at_all(&mut self) -> Result<(), Error> {
        (0..BLOCKS).for_each(|k| self.look(k));
        let is_lost = !self.unread.is_empty() && self.used() == 0;
        (!is_lost).then_some(()).ok_or(Error::Io)
    }

    /// The slots that are missing, or have their content of before, as a block could not be read. `None` for a block
    /// of which the slot is unknown too.
    // TRLC-LINKS: REQ-FW-371
    pub(crate) fn lost(&self) -> Vec<Option<u16>> {
        let is_newest = |t: &Tag| self.current(t.slot).is_none_or(|(_, c)| c.seq < t.seq);
        let unread = self.unread.iter().map(|(_, tag)| *tag);
        let lost = unread.filter(|t| t.as_ref().is_none_or(is_newest));
        lost.map(|t| t.map(|t| t.slot)).collect()
    }

    /// Read what block `k` holds. One that cannot be read is noted.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080, REQ-FW-371
    pub(crate) fn look(&mut self, k: usize) {
        self.unread.retain(|(u, _)| *u != k);
        let found = self.found(k);
        if found.is_err() {
            let mut first = [0; SECTOR];
            let read = self.dev.read(sector(k), &mut first).ok();
            self.unread.push((k, read.and_then(|()| tag(&first))));
        }
        self.note(k, found.unwrap_or_default());
    }

    /// Block `k` holds this now.
    // TRLC-LINKS: REQ-FW-011
    fn note(&mut self, k: usize, holds: Option<Tag>) {
        if let Some(block) = self.blocks.get_mut(k) {
            *block = holds;
        }
    }

    /// What the device holds in block `k`.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn found(&mut self, k: usize) -> Result<Option<Tag>, Error> {
        let mut b = vec![0u8; BLOCK_BYTES];
        self.dev.read(sector(k), &mut b)?;
        Ok(decode(&b).map(|(t, _)| t))
    }

    /// Read block `k` back: an error unless it holds what was written to it.
    // TRLC-LINKS: REQ-FW-490
    pub(crate) fn check(&mut self, k: usize) -> Result<(), Error> {
        let is_same = Some(&self.found(k)?) == self.blocks.get(k);
        is_same.then_some(()).ok_or(Error::Io)
    }

    /// An empty store in the place of what the device holds.
    // TRLC-LINKS: REQ-FW-011
    pub fn format(dev: D) -> Result<Self, Error> {
        let mut s = Self::unread(dev);
        s.empty_all()?;
        Ok(s)
    }

    // TRLC-LINKS: REQ-FW-011
    pub(crate) fn empty_all(&mut self) -> Result<(), Error> {
        if self.dev.sectors() < SECTORS {
            return Err(Error::Range);
        }
        (0..BLOCKS).try_for_each(|k| self.empty(k))
    }

    // TRLC-LINKS: REQ-FW-011
    pub(crate) fn empty(&mut self, k: usize) -> Result<(), Error> {
        self.note(k, None);
        self.unread.retain(|(u, _)| *u != k);
        self.dev.write(sector(k), &[0; SECTOR])
    }

    /// How many slots are in use.
    // TRLC-LINKS: REQ-FW-359
    pub(crate) fn used(&self) -> u16 {
        self.used_of(0..SLOTS)
    }
    // TRLC-LINKS: REQ-FW-359, REQ-FW-364
    pub(crate) fn used_of(&self, slots: Range<u16>) -> u16 {
        let is_used = |slot: &u16| self.current(*slot).is_some();
        slots.filter(is_used).count() as u16
    }

    /// The block with the content of a slot.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn current(&self, slot: u16) -> Option<(usize, Tag)> {
        let tags = self.blocks.iter().enumerate();
        let of_slot = tags.filter_map(|(k, t)| t.filter(|t| t.slot == slot).map(|t| (k, t)));
        of_slot.max_by_key(|(_, t)| t.seq)
    }

    #[cfg(test)]
    // TRLC-LINKS: REQ-FW-371
    pub(crate) fn block_of(&self, slot: u16) -> usize {
        self.current(slot).unwrap().0
    }

    /// A block that no slot needs.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn free(&self) -> Option<usize> {
        let is_free = |k: &usize| {
            let needed = |t: Tag| self.current(t.slot).is_some_and(|(c, _)| c == *k);
            let is_unread = self.unread.iter().any(|(u, _)| u == k);
            !is_unread && !self.blocks.get(*k).copied().flatten().is_some_and(needed)
        };
        let after = (0..BLOCKS).cycle().skip(self.last).skip(1);
        after.take(BLOCKS).find(is_free)
    }

    /// Read a slot; `None` if empty.
    // TRLC-LINKS: REQ-FW-011
    pub fn read(&mut self, slot: u16) -> Result<Option<Vec<u8>>, Error> {
        let Some((k, _)) = self.current(slot) else {
            return Ok(None);
        };
        let mut b = vec![0u8; BLOCK_BYTES];
        self.dev.read(sector(k), &mut b)?;
        let (_, data) = decode(&b).ok_or(Error::Io)?;
        Ok(Some(data.to_vec()))
    }

    /// Write a slot. No data empties it.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080, REQ-FW-091, REQ-FW-093
    // ENGMODEL-LINKS: FLOW-FW-STORE
    pub fn write(&mut self, slot: u16, data: &[u8]) -> Result<(), Error> {
        if slot >= SLOTS {
            return Err(Error::Slot);
        }
        if data.is_empty() {
            return self.erase(slot);
        }
        if data.len() > MAX_DATA {
            return Err(Error::TooBig);
        }
        let seq = self.current(slot).map_or(0, |(_, t)| t.seq);
        // above that of a newer block that could not be read, should it be readable again one day
        let seq = seq
            .saturating_add(1)
            .saturating_add(self.unread.len() as u32);
        let k = self.free().ok_or(Error::Full)?;
        let sum = crc32(data);
        let tag = Tag { slot, seq, sum };
        self.last = k;
        self.dev.write(sector(k), &encode(tag, data))?;
        self.note(k, Some(tag));
        Ok(())
    }

    /// Empty a slot: its old blocks first, so that none of them comes back.
    // TRLC-LINKS: REQ-FW-011
    fn erase(&mut self, slot: u16) -> Result<(), Error> {
        let tags = self.blocks.iter().enumerate();
        let of_slot = tags.filter_map(|(k, t)| t.filter(|t| t.slot == slot).map(|t| (t.seq, k)));
        let mut all: Vec<_> = of_slot.collect();
        all.sort_unstable();
        for (_, k) in all {
            self.dev.write(sector(k), &[0; SECTOR])?;
            self.note(k, None);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RamDev;

    // TRLC-LINKS: REQ-FW-011
    fn empty() -> Store<RamDev> {
        Store::format(RamDev::new(SECTORS, 0xFF)).unwrap()
    }

    // TRLC-LINKS: REQ-FW-080
    fn again(st: Store<RamDev>) -> Store<RamDev> {
        Store::open(st.into_dev()).unwrap()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn every_slot_is_full_and_rewritten_many_times() {
        let mut st = empty();
        for round in 0..3u8 {
            for slot in 0..SLOTS {
                st.write(slot, &[round ^ slot as u8; MAX_DATA]).unwrap();
            }
        }
        let mut st = again(st);
        for slot in 0..SLOTS {
            let d = st.read(slot).unwrap().unwrap();
            assert!(d == [2 ^ slot as u8; MAX_DATA], "slot {slot}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn a_slot_holds_what_was_written_last() {
        let mut st = empty();
        assert_eq!(st.read(3).unwrap(), None);
        for data in [&b"one"[..], b"two!", &[7; MAX_DATA], b"four"] {
            st.write(3, data).unwrap();
            assert_eq!(st.read(3).unwrap().unwrap(), data);
        }
        assert_eq!(st.used(), 1);
        st.write(3, &[]).unwrap();
        assert_eq!(st.used(), 0, "a slot that was emptied is free again");
        assert_eq!(again(st).read(3).unwrap(), None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn what_does_not_fit_is_refused() {
        let mut st = empty();
        assert_eq!(st.write(3, &[0; MAX_DATA + 1]), Err(Error::TooBig));
        assert_eq!(st.write(SLOTS, b"x"), Err(Error::Slot));
        let small = Store::format(RamDev::new(64, 0));
        assert_eq!(small.err(), Some(Error::Range));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn a_block_counts_only_whole_and_with_a_slot_that_exists() {
        let block = |slot| {
            let sum = crc32(b"data");
            encode(Tag { slot, seq: 7, sum }, b"data")
        };
        let slot_of = |b: &[u8]| decode(b).map(|(t, d)| (t.slot, d.to_vec()));
        let last = SLOTS - 1;
        assert_eq!(slot_of(&block(last)), Some((last, b"data".to_vec())));
        assert_eq!(slot_of(&block(SLOTS)), None);
        for at in [0, 5, 9, 13, 17, HEADER] {
            let mut b = block(1);
            b[at] ^= 1;
            assert_eq!(slot_of(&b), None, "byte {at}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn a_torn_write_keeps_the_previous_file() {
        let mut st = empty();
        st.write(1, b"old contents").unwrap();
        st.dev.tear_at = Some(st.dev.writes + 1);
        assert!(st.write(1, &[0x55; 1500]).is_err());
        st.dev.tear_at = None;
        assert_eq!(st.read(1).unwrap().unwrap(), b"old contents");
        let mut st = again(st);
        assert_eq!(st.read(1).unwrap().unwrap(), b"old contents");
        st.write(1, b"new").unwrap();
        assert_eq!(st.read(1).unwrap().unwrap(), b"new");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn the_writes_go_round_all_blocks() {
        let mut st = empty();
        st.write(1, b"keeps its place").unwrap();
        let mut used = vec![0; BLOCKS];
        for n in 0..2 * BLOCKS as u32 {
            st.write(2, &n.to_le_bytes()).unwrap();
            used[st.current(2).unwrap().0] += 1;
        }
        let kept = st.current(1).unwrap().0;
        used.remove(kept);
        assert!(used.iter().all(|n| (2..=3).contains(n)), "{used:?}");
        assert_eq!(st.read(1).unwrap().unwrap(), b"keeps its place");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011, REQ-FW-080
    fn an_emptied_slot_does_not_come_back_after_a_cut() {
        let mut st = empty();
        for data in [&b"first"[..], b"second", b"third"] {
            st.write(4, data).unwrap();
        }
        st.dev.tear_at = Some(st.dev.writes + 3);
        assert!(st.write(4, &[]).is_err());
        st.dev.tear_at = None;
        let left = again(st).read(4).unwrap();
        assert!(left.is_none_or(|d| d == b"third"));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-080
    fn a_block_that_went_bad_is_an_error() {
        let mut st = empty();
        st.write(4, b"data").unwrap();
        let (k, _) = st.current(4).unwrap();
        st.dev.data[sector(k) as usize * SECTOR + HEADER] ^= 1;
        assert_eq!(st.read(4), Err(Error::Io));
        assert_eq!(again(st).read(4), Ok(None));
    }
}
