// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The unit's store with its backup, in three equal areas (`docs/preset-format.md` §2): one is in use, one may
//! hold the backup, and one is free. Writing the backup and putting it back go on in small steps while the
//! unit plays.
//!
//! Every copy goes to the free area, whose mark is written last: until then nothing has changed. A copy that is
//! cut, or that the device refuses, leaves the store and the backup as they were. A backup holds what was stored at
//! the moment when it began, whatever is saved while it is written. That a write has succeeded is not taken from
//! the device: all of the copy is read back before its mark is written, and the mark before it counts. After
//! that the area that it replaces is emptied, so that no later start can mistake it for the newer one.
use crate::mark::{Mark, Role, Said, PLACES};
use crate::queue::Queued;
use crate::slots::{Store, BLOCKS, PRESETS, SLOTS};
use crate::{BlockDev, Error, SECTOR};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::cmp::Reverse;

pub const AREAS: usize = 3;
/// Passes in a row in which the device refuses a write until a copy is given up. Assumed: a fault that passes
/// is gone at the second attempt, which the access itself makes.
const REFUSED: u8 = 8;

/// What the player should know of the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The backup is written.
    Written,
    /// The backup is in the store.
    Restored,
    /// The backup is in the store, but for so many slots that cannot be read in it: these are as they were.
    RestoredBut(u16),
    /// There is no backup, or nothing in it can be read; nothing has changed.
    NoBackup,
    /// No area is free, as another version of this program has its presets there.
    NoRoom,
    /// The device failed during a copy; nothing has changed.
    Failed,
    /// No area was marked as the store: one that holds presets is used.
    Found,
    /// A part of the store could not be read at the start; the rest is there.
    Damaged,
    /// The store of another version of this program is there. It is kept, and an empty one is used.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Read what a block of the backup holds.
    Look(usize),
    /// Empty the area: its marks first, so that nobody trusts it from here on, then its blocks.
    Empty(usize),
    Slot(u16),
    /// Read a block back.
    Check(usize),
    Mark,
    /// The mark is on the device: when it can be read back, the area counts.
    Switch,
}

#[derive(Clone, Copy, Debug)]
struct Copy {
    restores: bool,
    from: usize,
    to: usize,
    stage: Stage,
    refused: u8,
    /// The copy counts. `to` is the area that it replaces, which is emptied.
    is_over: bool,
}

#[derive(Debug)]
struct Area<D: BlockDev> {
    store: Store<Queued<D>>,
    mark: Option<Mark>,
    /// Another version of this program uses it.
    is_other: bool,
}

impl<D: BlockDev> Area<D> {
    // TRLC-LINKS: REQ-FW-363, REQ-FW-491
    fn is_unmarked(&self) -> bool {
        self.mark.is_none() && !self.is_other
    }
}

/// The store and its backup.
#[derive(Debug)]
pub struct Kept<D: BlockDev> {
    areas: [Area<D>; AREAS],
    live: usize,
    copy: Option<Copy>,
    /// What slots held when the backup began that is being written, if they were changed since.
    before: BTreeMap<u16, Result<Option<Vec<u8>>, Error>>,
    end: Option<End>,
}

impl<D: BlockDev> Kept<D> {
    // TRLC-LINKS: REQ-FW-011, REQ-FW-088, REQ-FW-363
    pub fn open(devs: [D; AREAS]) -> Result<Self, Error> {
        let unread = |d| Area {
            store: Store::unread(Queued::new(d)),
            mark: None,
            is_other: false,
        };
        let mut k = Kept {
            areas: devs.map(unread),
            live: 0,
            copy: None,
            before: BTreeMap::new(),
            end: None,
        };
        let mut unknown = Ok(());
        for area in &mut k.areas {
            match Mark::read(&mut area.store.dev) {
                Ok(Said::Mark(m)) => area.mark = Some(m),
                Ok(said) => area.is_other = said == Said::Other,
                Err(e) => unknown = Err(e),
            }
        }
        if let Some(at) = k.holder(Role::Live) {
            k.live = at;
            k.store(at).look_at_all()?;
        } else {
            // the area that cannot be read may be the store: nothing is made anew then
            unknown?;
            k.begin()?;
        }
        if !k.lost().is_empty() {
            k.end = Some(End::Damaged);
        }
        Ok(k)
    }

    #[allow(
        clippy::indexing_slicing,
        reason = "an area is one of 0..AREAS; nothing that a device holds is used as one"
    )]
    // TRLC-LINKS: REQ-FW-011, REQ-FW-358
    fn area(&mut self, at: usize) -> &mut Area<D> {
        &mut self.areas[at]
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-358
    fn store(&mut self, at: usize) -> &mut Store<Queued<D>> {
        &mut self.area(at).store
    }

    /// No area is marked as the store. One that holds slots is taken as it is; only when there is none, a free
    /// area becomes an empty store.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-088, REQ-FW-363, REQ-FW-491
    fn begin(&mut self) -> Result<(), Error> {
        for area in self.areas.iter_mut().filter(|a| a.is_unmarked()) {
            area.store.look_at_all()?;
        }
        if let Some(at) = self.fullest(AREAS) {
            self.live = at;
            self.end = Some(End::Found);
        } else {
            self.live = self.free().ok_or(Error::Version)?;
            self.store(self.live).empty_all()?;
            let has_other = self.areas.iter().any(|a| a.is_other);
            self.end = has_other.then_some(End::Other);
        }
        // What else holds slots is not free to be written over: it can be put back. Its mark comes first, as
        // nobody looks for it any more once a store is marked.
        if let Some(at) = self.fullest(self.live).filter(|_| !self.has_backup()) {
            self.claim(Role::Backup, at)?;
        }
        self.claim(Role::Live, self.live)
    }

    /// Of the areas without a mark and other than `but`, the one with the most slots in use; the first of two
    /// with the same.
    // TRLC-LINKS: REQ-FW-363
    fn fullest(&self, but: usize) -> Option<usize> {
        let areas = self.areas.iter().enumerate();
        let unmarked = areas.filter(|(at, a)| *at != but && a.is_unmarked());
        let used = unmarked.map(|(at, a)| (a.store.used(), Reverse(at)));
        let most = used.filter(|(slots, _)| *slots > 0).max();
        most.map(|(_, Reverse(at))| at)
    }

    /// Mark an area at once, as nothing runs yet.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-363
    fn claim(&mut self, role: Role, at: usize) -> Result<(), Error> {
        let mark = self.next_mark(role, at);
        self.area(at).mark = Some(mark);
        let dev = &mut self.store(at).dev;
        PLACES.iter().try_for_each(|lba| mark.write(dev, *lba))?;
        dev.flush()
    }

    /// The area that holds the store or the backup: of those marked so, the one with the highest number, and
    /// the first of two with the same.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-358
    fn holder(&self, role: Role) -> Option<usize> {
        let of_role = |(at, a): (usize, &Area<D>)| {
            let m = a.mark.filter(|m| m.role == role)?;
            Some((m.seq, Reverse(at)))
        };
        let marked = self.areas.iter().enumerate().filter_map(of_role);
        marked.max().map(|(_, Reverse(at))| at)
    }

    /// An area that holds neither the store nor the backup, nor anything of another version.
    // TRLC-LINKS: REQ-FW-358, REQ-FW-491
    fn free(&self) -> Option<usize> {
        let taken = [Role::Live, Role::Backup].map(|r| self.holder(r));
        let areas = self.areas.iter().enumerate();
        let mut free = areas.filter(|(at, a)| !a.is_other && !taken.contains(&Some(*at)));
        free.next().map(|(at, _)| at)
    }

    /// Give the areas of another version free: the player deletes everything.
    // TRLC-LINKS: REQ-FW-097, REQ-FW-491
    pub fn release(&mut self) -> Result<(), Error> {
        for area in self.areas.iter_mut().filter(|a| a.is_other) {
            for lba in PLACES {
                area.store.dev.write(lba, &[0; SECTOR])?;
            }
            area.is_other = false;
        }
        Ok(())
    }

    /// The mark that makes area `at` the holder.
    // TRLC-LINKS: REQ-FW-358
    fn next_mark(&mut self, role: Role, at: usize) -> Mark {
        let numbers = self.areas.iter().filter_map(|a| a.mark);
        let newest = numbers.map(|m| m.seq).max();
        Mark {
            seq: newest.unwrap_or(0).saturating_add(1),
            role,
            slots: self.store(at).used(),
            presets: self.store(at).used_of(PRESETS),
        }
    }

    // TRLC-LINKS: REQ-FW-363, REQ-FW-364
    pub fn has_backup(&self) -> bool {
        self.backup_presets().is_some()
    }

    /// How many presets the backup has, if there is one.
    // TRLC-LINKS: REQ-FW-363, REQ-FW-364
    pub fn backup_presets(&self) -> Option<u16> {
        let mark = self.areas.get(self.holder(Role::Backup)?)?.mark?;
        Some(mark.presets)
    }

    /// The slots that are missing, or have their content of before, as a block could not be read at the start. `None`
    /// for a block of which the slot is unknown too.
    // TRLC-LINKS: REQ-FW-371
    pub fn lost(&self) -> Vec<Option<u16>> {
        let live = self.areas.get(self.live);
        live.map(|a| a.store.lost()).unwrap_or_default()
    }

    /// Whether what was saved is still on its way to the device.
    // TRLC-LINKS: REQ-FW-094
    pub fn is_waiting(&self) -> bool {
        let live = self.areas.get(self.live);
        live.is_some_and(|a| a.store.dev.pending() > 0)
    }

    /// The copy that is going on: whether it puts the backup back.
    // TRLC-LINKS: REQ-FW-357
    pub fn copying(&self) -> Option<bool> {
        self.copy.filter(|c| !c.is_over).map(|c| c.restores)
    }

    /// The store takes no writes while the backup is put back: they would be lost.
    // TRLC-LINKS: REQ-FW-357
    pub fn is_restoring(&self) -> bool {
        self.copying() == Some(true)
    }

    // TRLC-LINKS: REQ-FW-011
    pub fn read(&mut self, slot: u16) -> Result<Option<Vec<u8>>, Error> {
        self.store(self.live).read(slot)
    }

    // TRLC-LINKS: REQ-FW-011, REQ-FW-091, REQ-FW-093, REQ-FW-357, REQ-FW-374
    // ENGMODEL-LINKS: FLOW-FW-STORE
    pub fn write(&mut self, slot: u16, data: &[u8]) -> Result<(), Error> {
        if self.is_restoring() {
            return Err(Error::Busy);
        }
        if self.copying().is_some() && !self.before.contains_key(&slot) {
            let old = self.read(slot);
            self.before.insert(slot, old);
        }
        self.store(self.live).write(slot, data)
    }

    /// Begin to write the backup, or to put it back. Refused while either goes on.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-357, REQ-FW-359, REQ-FW-372
    pub fn copy(&mut self, restores: bool) -> Result<(), Error> {
        if self.copying().is_some() {
            return Err(Error::Busy);
        }
        // the area that is being emptied is the one that this copy goes to, or not needed
        self.give_up();
        self.before.clear();
        let Some(to) = self.free() else {
            self.end = Some(End::NoRoom);
            return Ok(());
        };
        let (from, stage) = match (restores, self.holder(Role::Backup)) {
            (false, _) => (self.live, Stage::Empty(0)),
            (true, Some(at)) => (at, Stage::Look(0)),
            (true, None) => {
                self.end = Some(End::NoBackup);
                return Ok(());
            }
        };
        self.copy = Some(Copy {
            restores,
            from,
            to,
            stage,
            refused: 0,
            is_over: false,
        });
        Ok(())
    }

    /// What the player should know, once.
    // TRLC-LINKS: REQ-FW-357
    pub fn ended(&mut self) -> Option<End> {
        self.end.take()
    }

    /// One pass of the work: a sector that waits, or else a step of the copy. An error is a write that the
    /// device refused; it is tried again.
    // TRLC-LINKS: REQ-FW-091, REQ-FW-093, REQ-FW-357
    pub fn service(&mut self) -> Result<(), Error> {
        let mut devs = self.areas.iter_mut().map(|a| &mut a.store.dev);
        if let Some(waiting) = devs.find(|d| d.pending() > 0) {
            let done = waiting.pump(1);
            self.count(done.is_err());
            return done;
        }
        if let Some(c) = self.copy {
            match self.step(c) {
                Ok(next) => self.copy = next,
                Err(_) => self.give_up(),
            }
        }
        Ok(())
    }

    /// A copy ends when the device goes on refusing.
    // TRLC-LINKS: REQ-FW-365
    fn count(&mut self, is_refused: bool) {
        let Some(c) = &mut self.copy else { return };
        c.refused = if is_refused {
            c.refused.saturating_add(1)
        } else {
            0
        };
        if c.refused >= REFUSED {
            self.give_up();
        }
    }

    /// One step, and the next; `None` at the end. All that was written before is on the device.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-357, REQ-FW-358
    // ENGMODEL-LINKS: FLOW-FW-STORE
    fn step(&mut self, c: Copy) -> Result<Option<Copy>, Error> {
        let stage = match c.stage {
            Stage::Look(k) => return Ok(self.look(c.from, k).map(|stage| Copy { stage, ..c })),
            Stage::Empty(n) => match self.empty(c.to, n)? {
                None if c.is_over => return Ok(None),
                next => next.unwrap_or(Stage::Slot(0)),
            },
            Stage::Slot(n) => self.slot(c, n)?,
            Stage::Check(k) => {
                self.store(c.to).check(k)?;
                after(k, BLOCKS).map_or(Stage::Mark, Stage::Check)
            }
            Stage::Mark => {
                let mark = self.next_mark(c.role(), c.to);
                mark.write(&mut self.store(c.to).dev, PLACES[0])?;
                Stage::Switch
            }
            Stage::Switch => return self.switch(c),
        };
        Ok(Some(Copy { stage, ..c }))
    }

    /// Empty the mark in place `n` of area `at`, or a block behind the marks.
    // TRLC-LINKS: REQ-FW-357, REQ-FW-490
    fn empty(&mut self, at: usize, n: usize) -> Result<Option<Stage>, Error> {
        self.area(at).mark = None;
        match PLACES.get(n) {
            Some(lba) => self.store(at).dev.write(*lba, &[0; SECTOR])?,
            None => self.store(at).empty(n.saturating_sub(PLACES.len()))?,
        }
        let all = PLACES.len().saturating_add(BLOCKS);
        Ok(after(n, all).map(Stage::Empty))
    }

    /// How many slots of the backup in area `at` are damaged.
    // TRLC-LINKS: REQ-FW-359
    fn missing(&mut self, at: usize) -> u16 {
        let slots = self.area(at).mark.map_or(0, |m| m.slots);
        slots.saturating_sub(self.store(at).used())
    }

    /// Read a block of the backup. It is put back when any of it is there.
    // TRLC-LINKS: REQ-FW-357, REQ-FW-359
    fn look(&mut self, from: usize, k: usize) -> Option<Stage> {
        self.store(from).look(k);
        if let Some(k) = after(k, BLOCKS) {
            return Some(Stage::Look(k));
        }
        if self.missing(from) == 0 || self.store(from).used() > 0 {
            return Some(Stage::Empty(0));
        }
        self.end = Some(End::NoBackup);
        None
    }

    /// Copy a slot. What a damaged backup does not have stays as it is in the store.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-357, REQ-FW-359, REQ-FW-374
    fn slot(&mut self, c: Copy, n: u16) -> Result<Stage, Error> {
        let before = self.before.remove(&n);
        let mut data = before.unwrap_or_else(|| self.store(c.from).read(n))?;
        if data.is_none() && c.restores && self.missing(c.from) > 0 {
            data = self.read(n)?;
        }
        if let Some(data) = data {
            self.store(c.to).write(n, &data)?;
        }
        let next = after(n.into(), SLOTS.into());
        Ok(next.map_or(Stage::Check(0), |n| Stage::Slot(n as u16)))
    }

    /// The copy counts from now on. The second record is for the case that the first one goes bad. What is left
    /// is to empty the area that held the store, or the backup, before.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-358, REQ-FW-490
    fn switch(&mut self, c: Copy) -> Result<Option<Copy>, Error> {
        let mark = self.next_mark(c.role(), c.to);
        if Mark::read_at(&mut self.store(c.to).dev, PLACES[0])? != Said::Mark(mark) {
            return Err(Error::Io);
        }
        mark.write(&mut self.store(c.to).dev, PLACES[1])?;
        let old = self.holder(c.role());
        self.area(c.to).mark = Some(mark);
        self.end = Some(match (c.restores, self.missing(c.from)) {
            (false, _) => End::Written,
            (true, 0) => End::Restored,
            (true, n) => End::RestoredBut(n),
        });
        if c.restores {
            self.live = c.to;
        }
        Ok(old.map(|to| Copy {
            to,
            stage: Stage::Empty(0),
            refused: 0,
            is_over: true,
            ..c
        }))
    }

    /// End the copy and drop what waits for the free area.
    // TRLC-LINKS: REQ-FW-365
    fn give_up(&mut self) {
        if let Some(c) = self.copy.take() {
            self.store(c.to).dev.drop_all();
            if c.is_over {
                return;
            }
            self.end = Some(End::Failed);
            if c.restores && c.stage == Stage::Switch {
                self.outdo();
            }
        }
    }

    /// The device refused the mark of a new store, but may have kept it. The next start would then take that
    /// store and lose what is saved from here on, so the store in use gets a higher number before any save.
    // TRLC-LINKS: REQ-FW-363, REQ-FW-365
    fn outdo(&mut self) {
        let mut mark = self.next_mark(Role::Live, self.live);
        mark.seq = mark.seq.saturating_add(1);
        self.area(self.live).mark = Some(mark);
        for lba in PLACES {
            // only a sector of the wrong size or place fails here; the write itself waits
            let _ = mark.write(&mut self.store(self.live).dev, lba);
        }
    }
}

impl Copy {
    /// What the copy is once it is whole.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096
    fn role(self) -> Role {
        if self.restores {
            Role::Live
        } else {
            Role::Backup
        }
    }
}

/// The number after `k` of so many.
// TRLC-LINKS: REQ-FW-357
fn after(k: usize, count: usize) -> Option<usize> {
    (k..count).nth(1)
}

#[cfg(test)]
mod tests;
