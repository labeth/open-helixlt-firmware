// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The power is cut, the memory refuses, the marks contradict each other: no preset is lost.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "the numbers are the test's own, and a sum that overflows fails it"
)]
use super::*;
use crate::slots::{put_word, MAX_DATA, SECTORS};
use crate::RamDev;
use alloc::format;
use alloc::rc::Rc;
use alloc::vec;
use core::cell::RefCell;
use core::ops::Range;
use ohfw_proto::crc::crc32;

/// The memory behind the areas, one after the other. It outlives a store as the memory of a unit does.
#[derive(Clone, Debug)]
struct Memory(Rc<RefCell<RamDev>>);

/// One area of it, and the sectors of it that take no write.
#[derive(Clone, Debug)]
struct Area(Memory, u32, Range<u32>);

/// An area whose first sector keeps a mark, but says so many times that it does not.
#[derive(Clone, Debug)]
struct Liar(Area, u8);

impl BlockDev for Liar {
    // TRLC-LINKS: REQ-FW-365
    fn sectors(&self) -> u32 {
        SECTORS
    }
    // TRLC-LINKS: REQ-FW-365
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        self.0.read(lba, buf)
    }
    // TRLC-LINKS: REQ-FW-365
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        self.0.write(lba, buf)?;
        let is_mark = lba == 0 && buf[0] != 0;
        if is_mark && self.1 > 0 {
            self.1 = self.1.saturating_sub(1);
            return Err(Error::Io);
        }
        Ok(())
    }
}

impl Memory {
    // TRLC-LINKS: REQ-FW-358
    fn new() -> Memory {
        let dev = RamDev::new(SECTORS * AREAS as u32, 0xFF);
        Memory(Rc::new(RefCell::new(dev)))
    }
    /// The same content in a memory of its own.
    // TRLC-LINKS: REQ-FW-358
    fn twin(&self) -> Memory {
        Memory(Rc::new(RefCell::new(self.0.borrow().clone())))
    }
    // TRLC-LINKS: REQ-FW-365
    fn worn(&self, bad: Range<u32>) -> Kept<Area> {
        Kept::open([0, 1, 2].map(|n| self.window(n, bad.clone()))).unwrap()
    }
    /// Area `n`, of which the sectors `bad` take no write.
    // TRLC-LINKS: REQ-FW-358, REQ-FW-365
    fn window(&self, n: u32, bad: Range<u32>) -> Area {
        Area(self.clone(), n * SECTORS, bad)
    }
    /// Power on.
    // TRLC-LINKS: REQ-FW-358
    fn on(&self) -> Kept<Area> {
        self.worn(0..0)
    }
    // TRLC-LINKS: REQ-FW-358
    fn writes(&self) -> u32 {
        self.0.borrow().writes
    }
    // TRLC-LINKS: REQ-FW-365
    fn area(&self, n: usize) -> Vec<u8> {
        let all = &self.0.borrow().data;
        all.chunks(all.len() / AREAS).nth(n).unwrap().to_vec()
    }
    /// Change byte `at` of area `n`.
    // TRLC-LINKS: REQ-FW-359
    fn spoil(&self, n: usize, at: usize) {
        self.0.borrow_mut().data[n * SECTORS as usize * SECTOR + at] ^= 1;
    }
    /// What a cut in the middle of the write that made `after` of this leaves: half of the sector.
    // TRLC-LINKS: REQ-FW-358
    fn half(&self, after: &Memory) {
        let after = &after.0.borrow().data;
        let before = &mut self.0.borrow_mut().data;
        let sectors = before.chunks_mut(SECTOR).zip(after.chunks(SECTOR));
        for (b, a) in sectors.filter(|(b, a)| b != a) {
            b[..SECTOR / 2].copy_from_slice(&a[..SECTOR / 2]);
        }
    }
}

impl BlockDev for Area {
    // TRLC-LINKS: REQ-FW-358
    fn sectors(&self) -> u32 {
        SECTORS
    }
    // TRLC-LINKS: REQ-FW-358
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        self.0 .0.borrow_mut().read(self.1 + lba, buf)
    }
    // TRLC-LINKS: REQ-FW-358
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        if self.2.contains(&lba) {
            return Err(Error::Io);
        }
        self.0 .0.borrow_mut().write(self.1 + lba, buf)
    }
}

type Set = Vec<Option<Vec<u8>>>;

// TRLC-LINKS: REQ-FW-358
fn set(k: &mut Kept<Area>) -> Set {
    (0..SLOTS).map(|n| k.read(n).unwrap()).collect()
}

/// `text` and its number in every slot, on the device.
// TRLC-LINKS: REQ-FW-358
fn fill(k: &mut Kept<Area>, text: &str) -> Set {
    for n in 0..SLOTS {
        k.write(n, format!("{text} {n}").as_bytes()).unwrap();
        let _ = [0; 8].map(|_| k.service());
    }
    set(k)
}

/// Passes until the copy has ended.
// TRLC-LINKS: REQ-FW-357
fn run(k: &mut Kept<Area>) -> End {
    for _ in 0..20_000 {
        let _ = k.service();
        if let Some(end) = k.ended() {
            return end;
        }
    }
    panic!("the copy does not end");
}

// TRLC-LINKS: REQ-FW-357
fn copy(k: &mut Kept<Area>, restores: bool) -> End {
    k.copy(restores).unwrap();
    let end = run(k);
    let _ = k.service();
    end
}

/// A full store that has changed since its backup: the content of the backup, then of the store.
// TRLC-LINKS: REQ-FW-358
fn full() -> (Memory, [Set; 2]) {
    let m = Memory::new();
    let mut k = m.on();
    let saved = fill(&mut k, "saved");
    assert_eq!(copy(&mut k, false), End::Written);
    let later = fill(&mut k, "later");
    (m, [saved, later])
}

/// The store after the next start, and what its backup gives.
// TRLC-LINKS: REQ-FW-358
fn both(m: &Memory) -> [Set; 2] {
    let mut k = m.on();
    let store = set(&mut k);
    assert_eq!(copy(&mut k, true), End::Restored);
    [set(&mut k), store]
}

/// A copy in which the power is cut in the middle of every write, and after it. What was there before holds
/// until the mark. Then come its copy and the emptying of the area that is no longer needed.
// TRLC-LINKS: REQ-FW-358
fn cut_everywhere(restores: bool) {
    let (m, before) = full();
    // a restore gives the store the content of the backup, a backup the other way round
    let one = &before[usize::from(!restores)];
    let after = [one.clone(), one.clone()];
    let mut k = m.on();
    let first = m.writes();
    k.copy(restores).unwrap();
    let mark = first + 2 + BLOCKS as u32 + 8 * u32::from(SLOTS) + 1;
    for _ in 0..20_000 {
        if k.copy.is_none() {
            break;
        }
        let left = m.twin();
        k.service().unwrap();
        if m.writes() == left.writes() {
            continue;
        }
        left.half(&m);
        let want = if m.writes() <= mark { &before } else { &after };
        assert!(both(&left) == *want, "in write {}", m.writes() - first);
        let want = if m.writes() < mark { &before } else { &after };
        assert!(both(&m.twin()) == *want, "after {}", m.writes() - first);
    }
    k.service().unwrap();
    let emptied = 2 + BLOCKS as u32;
    assert_eq!(m.writes(), mark + 1 + emptied, "and the copy of the mark");
    assert!(both(&m) == after);
}

#[test]
// TRLC-LINKS: REQ-FW-081, REQ-FW-358
fn a_backup_that_is_cut_leaves_the_previous_one() {
    cut_everywhere(false);
}

#[test]
// TRLC-LINKS: REQ-FW-096, REQ-FW-358
fn a_restore_that_is_cut_leaves_the_store() {
    cut_everywhere(true);
}

#[test]
// TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-357
fn the_areas_take_turns() {
    let m = Memory::new();
    let mut k = m.on();
    for round in ["one", "two", "three", "four"] {
        let kept = fill(&mut k, round);
        assert_eq!(copy(&mut k, false), End::Written);
        k.write(5, &[]).unwrap();
        k.write(6, b"changed").unwrap();
        assert_eq!(copy(&mut k, true), End::Restored);
        assert!(set(&mut k) == kept);
        k = m.on();
        assert!(set(&mut k) == kept, "after a start");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-081, REQ-FW-359
fn a_backup_holds_nothing_of_what_was_in_its_area() {
    let (m, _) = full();
    let mut k = m.on();
    // the store of before becomes the free area, with all slots in use
    assert_eq!(copy(&mut k, true), End::Restored);
    k.write(9, &[]).unwrap();
    let _ = [0; 20].map(|_| k.service());
    let store = set(&mut k);
    assert_eq!(copy(&mut k, false), End::Written);
    let _ = [0; 20].map(|_| k.service());
    let mut k = m.on();
    k.write(9, b"later").unwrap();
    assert_eq!(copy(&mut k, true), End::Restored);
    assert!(set(&mut k) == store && store[9].is_none());
}

#[test]
// TRLC-LINKS: REQ-FW-359
fn without_a_backup_nothing_changes() {
    let mut k = Memory::new().on();
    assert!(!k.has_backup());
    assert_eq!(copy(&mut k, true), End::NoBackup);
    let (m, [_, later]) = full();
    let mut k = m.on();
    assert!(k.has_backup());
    (0..BLOCKS).for_each(|block| m.spoil(1, SECTOR + block * 8 * SECTOR + 22));
    let before = m.writes();
    assert_eq!(copy(&mut k, true), End::NoBackup);
    assert!(m.writes() == before && set(&mut k) == later);
    k.write(3, b"goes on").unwrap();
}

#[test]
// TRLC-LINKS: REQ-FW-359
fn what_is_damaged_in_the_backup_stays_as_it_is_in_the_store() {
    let (m, [saved, later]) = full();
    let mut k = m.on();
    k.store(1).look_at_all().unwrap();
    let block = k.store(1).block_of(7);
    let mut want = saved;
    want[7] = later[7].clone();
    let copied = |bad: Range<u32>| {
        let area = |n: u32| Spots(m.window(n, 0..0), if n == 1 { bad.clone() } else { 0..0 });
        let mut k = Kept::open([0, 1, 2].map(area)).unwrap();
        k.copy(true).unwrap();
        let end = (0..20_000).find_map(|_| {
            k.service().unwrap();
            k.ended()
        });
        let all: Set = (0..SLOTS).map(|n| k.read(n).unwrap()).collect();
        (end, all)
    };
    // the device cannot read a block of it; then it reads what is not right
    let first = 1 + block as u32 * 8;
    let half = m.twin();
    let one = copied(first..first + 8);
    assert!(one == (Some(End::RestoredBut(1)), want.clone()));
    half.spoil(1, SECTOR + block * 8 * SECTOR + 22);
    let mut k = half.on();
    assert_eq!(copy(&mut k, true), End::RestoredBut(1));
    assert!(set(&mut k) == want);
    k = half.on();
    assert!(set(&mut k) == want, "after a start");
}

/// An area that says that it has written these sectors, but has not.
#[derive(Debug)]
struct Forgets(Area, Range<u32>);

impl BlockDev for Forgets {
    // TRLC-LINKS: REQ-FW-490
    fn sectors(&self) -> u32 {
        SECTORS
    }
    // TRLC-LINKS: REQ-FW-490
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        self.0.read(lba, buf)
    }
    // TRLC-LINKS: REQ-FW-490
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        if self.1.contains(&lba) {
            return Ok(());
        }
        self.0.write(lba, buf)
    }
}

#[test]
// TRLC-LINKS: REQ-FW-490
fn a_copy_that_did_not_reach_the_device_does_not_count() {
    let (m, before) = full();
    // the mark; one sector, and all, of the blocks in use; one that is not used, but not empty either
    for lost in [0..1, 81..82, 1..2041, 2033..2034] {
        let [backup, restore] = [false, true].map(|r| copied_with_loss(&m, r, lost.clone()));
        assert!(backup == before, "{lost:?}");
        assert!(restore == before, "{lost:?}");
    }
}

/// The store and what its backup gives after a copy whose area has forgotten the sectors `lost`. The area holds
/// what an earlier copy left there: the same slots with other content.
// TRLC-LINKS: REQ-FW-490
fn copied_with_loss(m: &Memory, restores: bool, lost: Range<u32>) -> [Set; 2] {
    let m = m.twin();
    let one = SECTORS as usize * SECTOR;
    let other = if restores { 0..one } else { one..2 * one };
    m.0.borrow_mut().data.copy_within(other, 2 * one);
    mark(&m, 2, None);
    let junk = m.area(0)[81 * SECTOR..82 * SECTOR].to_vec();
    m.window(2, 0..0).write(2033, &junk).unwrap();
    let area = |n: u32| Forgets(m.window(n, 0..0), if n == 2 { lost.clone() } else { 0..0 });
    let mut k = Kept::open([0, 1, 2].map(area)).unwrap();
    k.copy(restores).unwrap();
    let end = (0..20_000).find_map(|_| {
        k.service().unwrap();
        k.ended()
    });
    assert_eq!(end, Some(End::Failed), "{lost:?} {restores}");
    both(&m)
}

#[test]
// TRLC-LINKS: REQ-FW-490
fn the_area_that_a_copy_replaces_is_emptied() {
    for (restores, old) in [(false, 1), (true, 0)] {
        let (m, _) = full();
        let mut k = m.on();
        k.copy(restores).unwrap();
        run(&mut k);
        // saves go on meanwhile, also when the player asks for another copy at once
        k.write(5, b"saved at once").unwrap();
        assert_eq!(k.copying(), None);
        let _ = [0; 600].map(|_| k.service());
        let area = m.area(old);

        let blocks = area[SECTOR..].chunks(8 * SECTOR).take(BLOCKS);
        let left = blocks.filter(|b| b[..SECTOR].iter().any(|b| *b != 0));
        assert_eq!(left.count(), 0, "{restores}");
        let marks = PLACES.map(|lba| area[lba as usize * SECTOR]);
        assert_eq!((marks, k.ended()), ([0; 2], None));
        // without any mark the newer one is still the only one
        let live = k.live;
        mark(&m, live, None);
        assert_eq!(m.on().read(5).unwrap().unwrap(), b"saved at once");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-365, REQ-FW-490
fn an_area_that_cannot_be_emptied_is_no_failed_copy() {
    let (m, _) = full();
    // the store of before takes no writes any more
    let area = |n: u32| m.window(n, if n == 0 { 0..SECTORS } else { 0..0 });
    let mut k = Kept::open([0, 1, 2].map(area)).unwrap();
    k.copy(true).unwrap();
    assert_eq!(run(&mut k), End::Restored);
    let ends = [0; 2_000].map(|_| (k.service(), k.ended()).1);
    assert!(ends.iter().all(Option::is_none));
    k.write(5, b"goes on").unwrap();
    let _ = [0; 20].map(|_| k.service());
    assert_eq!(m.on().read(5).unwrap().unwrap(), b"goes on");
}

#[test]
// TRLC-LINKS: REQ-FW-372, REQ-FW-490
fn a_copy_may_follow_another_at_once() {
    let (m, _) = full();
    let mut k = m.on();
    for passes in [0, 1, 2, 100] {
        let text = format!("{passes}");
        k.write(5, text.as_bytes()).unwrap();
        let want = set(&mut k);
        assert_eq!(copy(&mut k, false), End::Written);
        k.write(5, b"other").unwrap();
        (0..passes).for_each(|_| k.service().unwrap());
        assert_eq!(copy(&mut k, true), End::Restored);
        assert!(set(&mut k) == want, "{passes}");
        (0..passes).for_each(|_| k.service().unwrap());
    }
    let now = set(&mut k);
    let _ = [0; 600].map(|_| k.service());
    assert!(both(&m)[1] == now);
}

/// The mark of an area as another version of this program writes it.
// TRLC-LINKS: REQ-FW-491
fn of_another_version(m: &Memory, n: usize) {
    let mut area = m.window(n as u32, 0..0);
    let mut s = [0; SECTOR];
    area.read(0, &mut s).unwrap();
    put_word(&mut s, 2, 9);
    let sum = crc32(&s[..508]);
    put_word(&mut s, 127, sum);
    PLACES.iter().for_each(|lba| area.write(*lba, &s).unwrap());
}

#[test]
// TRLC-LINKS: REQ-FW-491
fn the_store_of_another_version_is_not_written_over() {
    // the store; and its backup too
    for others in [&[0][..], &[0, 1]] {
        let (m, _) = full();
        others.iter().for_each(|n| of_another_version(&m, *n));
        let before = [0, 1].map(|n| m.area(n));
        let mut k = m.on();
        assert_eq!(k.ended(), Some(End::Other));
        assert!(set(&mut k).iter().all(Option::is_none));
        k.write(5, b"new").unwrap();
        let ends = [false, true].map(|restores| copy(&mut k, restores));
        assert_eq!(ends, [End::NoRoom; 2]);
        assert!([0, 1].map(|n| m.area(n)) == before);
        let mut k = m.on();
        assert_eq!(
            (k.read(5).unwrap().unwrap(), k.ended()),
            (b"new".to_vec(), None)
        );
        // the player deletes everything
        k.release().unwrap();
        let _ = [0; 20].map(|_| k.service());
        assert_eq!(copy(&mut m.on(), false), End::Written);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-491
fn nothing_is_made_when_all_areas_are_of_another_version() {
    let (m, _) = full();
    copy(&mut m.on(), false);
    mark(&m, 0, Some((9, Role::Live)));
    mark(&m, 1, Some((9, Role::Live)));
    mark(&m, 2, Some((9, Role::Live)));
    (0..3).for_each(|n| of_another_version(&m, n));
    let writes = m.writes();
    let on = Kept::open([0, 1, 2].map(|n| m.window(n, 0..0)));
    assert_eq!((on.err(), m.writes()), (Some(Error::Version), writes));
}

#[test]
// TRLC-LINKS: REQ-FW-357
fn while_the_backup_is_put_back_nothing_is_saved() {
    let mut k = full().0.on();
    k.copy(true).unwrap();
    assert_eq!(k.write(3, b"lost"), Err(Error::Busy));
    assert_eq!(run(&mut k), End::Restored);
    assert_eq!(k.write(3, b"kept"), Ok(()));
    k.copy(false).unwrap();
    assert_eq!(k.write(4, b"kept"), Ok(()));
    assert_eq!(run(&mut k), End::Written);
    assert_eq!(k.read(4).unwrap().unwrap(), b"kept");
}

#[test]
// TRLC-LINKS: REQ-FW-365
fn a_copy_ends_when_the_device_refuses() {
    let (m, before) = full();
    // a mark, one block, all blocks
    for bad in [0..1, 81..89, 1..2041] {
        for restores in [false, true] {
            let m = m.twin();
            let mut k = m.worn(bad.clone());
            let store = m.area(0);
            assert_eq!(copy(&mut k, restores), End::Failed);
            assert_eq!([0; 20].map(|_| k.service()), [Ok(()); 20], "nothing waits");
            // not a byte of the store is written
            assert!(m.area(0) == store && set(&mut k) == before[1]);
            assert!(both(&m) == before, "{bad:?} {restores}");
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-363, REQ-FW-365
fn a_mark_that_was_refused_but_kept_does_not_take_the_next_saves() {
    let (m, [saved, _]) = full();
    step_in(&m, (2, &saved));
    // now the free area is the first one, which wins with an equal number
    step_in(&m, (0, &saved));
}

/// A restore whose mark area `liar` keeps but denies, a save, and a restore that succeeds.
// TRLC-LINKS: REQ-FW-363, REQ-FW-365
fn step_in(m: &Memory, (liar, saved): (u32, &Set)) {
    let lies = |n: u32| if n == liar { REFUSED } else { 0 };
    let at = |n: u32| Liar(m.window(n, 0..0), lies(n));
    let mut k = Kept::open([0, 1, 2].map(at)).unwrap();
    let restore = |k: &mut Kept<Liar>| {
        k.copy(true).unwrap();
        let mut steps = (0..20_000).map(|_| {
            let _ = k.service();
            k.ended()
        });
        steps.find_map(|end| end)
    };
    assert_eq!(restore(&mut k), Some(End::Failed));
    k.write(5, b"saved after it").unwrap();
    let _ = [0; 20].map(|_| k.service());
    let mut again = m.on();
    assert_eq!(again.read(5).unwrap().unwrap(), b"saved after it");
    assert_eq!(again.ended(), None);
    // the store that is put back at last has a higher number than the one that stepped in
    assert_eq!(restore(&mut k), Some(End::Restored));
    let _ = [0; 20].map(|_| k.service());
    assert!(set(&mut m.on()) == *saved);
}

#[test]
// TRLC-LINKS: REQ-FW-365
fn the_eighth_refusal_in_a_row_ends_a_copy() {
    let (m, _) = full();
    let mut k = m.worn(0..1);
    k.copy(false).unwrap();
    let refused = (0..20_000).filter(|_| k.end.is_none() && k.service().is_err());
    assert_eq!((refused.count(), k.ended()), (8, Some(End::Failed)));
}

#[test]
// TRLC-LINKS: REQ-FW-365
fn a_fault_that_passes_does_not_end_a_copy() {
    let (m, before) = full();
    let mut k = m.on();
    k.copy(false).unwrap();
    let _ = [0; 100].map(|_| k.service());
    let refuse = |k: &mut Kept<Area>, bad: Range<u32>| {
        for a in &mut k.areas {
            a.store.dev.dev.2 = bad.clone();
        }
    };
    for _ in 0..3 {
        refuse(&mut k, 0..SECTORS);
        let waits = |k: &Kept<Area>| k.areas.iter().any(|a| a.store.dev.pending() > 0);
        let found = waits(&k) || (0..1000).any(|_| k.service().is_ok() && waits(&k));
        assert!(found, "the copy goes on");
        let _ = [0; REFUSED as usize - 1].map(|_| k.service());
        refuse(&mut k, 0..0);
        let _ = [0; 10].map(|_| k.service());
    }
    assert_eq!(run(&mut k), End::Written);
    assert!(both(&m) == [before[1].clone(), before[1].clone()]);
}

/// Area `n` with this mark, in both places.
// TRLC-LINKS: REQ-FW-363
fn mark(m: &Memory, n: usize, mark: Option<(u32, Role)>) {
    let mut area = m.window(n as u32, 0..0);
    for lba in PLACES {
        area.write(lba, &[0; SECTOR]).unwrap();
        if let Some((seq, role)) = mark {
            let (slots, presets) = (SLOTS, 128);
            let mark = Mark {
                seq,
                role,
                slots,
                presets,
            };
            mark.write(&mut area, lba).unwrap();
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-363
fn marks_that_contradict_each_other_lose_nothing() {
    use Role::{Backup, Live};
    let (m, [saved, later]) = full();
    // the store is in the first area, its backup in the second; the third was never used
    let cases: [([_; 2], &Set, bool); 6] = [
        // two in use: the higher number, or the first of two with the same
        ([Some((9, Live)), Some((7, Live))], &later, false),
        ([Some((7, Live)), Some((9, Live))], &saved, false),
        ([Some((7, Live)), Some((7, Live))], &later, false),
        ([Some((7, Live)), Some((7, Backup))], &later, true),
        // none in use: the one that holds slots without a mark
        ([None, Some((7, Backup))], &later, true),
        ([None, None], &later, true),
    ];
    for (marks, want, has_backup) in cases {
        let m = m.twin();
        for (n, one) in marks.into_iter().enumerate() {
            mark(&m, n, one);
        }
        let mut k = m.on();
        assert!(set(&mut k) == *want, "{marks:?}");
        assert_eq!(k.has_backup(), has_backup, "{marks:?}");
        let is_marked = marks.iter().flatten().any(|m| m.1 == Live);
        assert_eq!(k.ended(), (!is_marked).then_some(End::Found));
        let mut k = m.on();
        assert!(set(&mut k) == *want && k.ended().is_none(), "{marks:?}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-363
fn of_two_areas_without_a_mark_the_other_is_the_backup() {
    let (m, [saved, later]) = full();
    let mut k = m.on();
    // the store has a slot less than its backup
    k.write(9, &[]).unwrap();
    let _ = [0; 9].map(|_| k.service());
    mark(&m, 0, None);
    mark(&m, 1, None);
    let mut k = m.on();
    assert!(set(&mut k) == saved, "the one with the most slots");
    assert_eq!((k.ended(), k.has_backup()), (Some(End::Found), true));
    assert_eq!(copy(&mut k, true), End::Restored);
    let mut less = later;
    less[9] = None;
    assert!(set(&mut k) == less, "the other one is not lost");
}

#[test]
// TRLC-LINKS: REQ-FW-363
fn a_start_that_is_cut_while_it_marks_two_areas_loses_neither() {
    let (m, [saved, later]) = full();
    mark(&m, 0, None);
    mark(&m, 1, None);
    let area = |m: &Memory, n| m.window(n, 0..0);
    // a mark has two places, and two areas get one
    for cut in 1..=4 {
        let m = m.twin();
        let at = m.writes() + cut;
        m.0.borrow_mut().tear_at = Some(at);
        assert!(Kept::open([0, 1, 2].map(|n| area(&m, n))).is_err(), "{cut}");
        let mut k = m.on();
        let store = set(&mut k);
        k.ended();
        assert_eq!(copy(&mut k, true), End::Restored, "{cut}");
        let found = [store, set(&mut k)];
        assert!(found.contains(&saved) && found.contains(&later), "{cut}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-363
fn an_empty_store_is_made_beside_a_backup() {
    let (m, [saved, _]) = full();
    m.0.borrow_mut().data[..SECTORS as usize * SECTOR].fill(0);
    let mut k = m.on();
    assert!(set(&mut k).iter().all(Option::is_none) && k.has_backup());
    assert_eq!(copy(&mut k, true), End::Restored);
    assert!(set(&mut k) == saved);
}

#[test]
// TRLC-LINKS: REQ-FW-363
fn a_backup_in_the_first_area_is_not_emptied_for_a_new_store() {
    let (m, _) = full();
    let mut k = m.on();
    assert_eq!(copy(&mut k, true), End::Restored);
    // the backup of before, in the second area, is another one
    let saved = fill(&mut k, "newer");
    assert_eq!(copy(&mut k, false), End::Written);
    let _ = [0; 600].map(|_| k.service());
    assert_eq!((k.live, k.holder(Role::Backup)), (2, Some(0)));
    let one = m.area(2).len();
    m.0.borrow_mut()
        .data
        .rchunks_mut(one)
        .take(1)
        .for_each(|a| a.fill(0));
    let mut k = m.on();
    assert!(set(&mut k).iter().all(Option::is_none) && k.has_backup());
    assert_eq!(copy(&mut k, true), End::Restored);
    assert!(set(&mut k) == saved);
}

#[test]
// TRLC-LINKS: REQ-FW-011, REQ-FW-363
fn a_store_that_cannot_be_read_is_not_made_anew() {
    struct Deaf(Area, u32);
    impl BlockDev for Deaf {
        // TRLC-LINKS: REQ-FW-363
        fn sectors(&self) -> u32 {
            SECTORS
        }
        // TRLC-LINKS: REQ-FW-363
        fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
            let is_dead = lba == self.1;
            (!is_dead).then_some(()).ok_or(Error::Io)?;
            self.0.read(lba, buf)
        }
        // TRLC-LINKS: REQ-FW-363
        fn write(&mut self, _: u32, _: &[u8]) -> Result<(), Error> {
            panic!("a write");
        }
    }
    let (m, _) = full();
    let on = |dead: u32| {
        let area = |n: u32| Deaf(m.window(n, 0..0), dead);
        Kept::open([0, 1, 2].map(area)).err()
    };
    assert_eq!(on(0), None, "the copy of the mark is there");
    mark(&m, 0, None);
    assert_eq!(
        on(0),
        Some(Error::Io),
        "no mark, and one that cannot be read"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-351, REQ-FW-357
fn a_pass_moves_a_few_sectors() {
    let m = Memory::new();
    let mut k = m.on();
    for n in 0..SLOTS {
        k.write(n, &[n as u8; MAX_DATA]).unwrap();
        let _ = [0; 8].map(|_| k.service());
    }
    let moved = || m.0.borrow().moved;
    for restores in [false, true] {
        k.copy(restores).unwrap();
        let mut most = 0;
        for _ in 0..20_000 {
            let before = moved();
            k.service().unwrap();
            most = most.max(moved() - before);
        }
        assert_eq!((most, k.ended().is_some()), (8, true), "a block is read");
    }
}

/// An area with blocks that cannot be read.
#[derive(Debug)]
struct Spots(Area, Range<u32>);

impl BlockDev for Spots {
    // TRLC-LINKS: REQ-FW-371
    fn sectors(&self) -> u32 {
        SECTORS
    }
    // TRLC-LINKS: REQ-FW-371
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
        let mut read = (lba..).zip(buf.chunks(SECTOR));
        let is_good = read.all(|(at, _)| !self.1.contains(&at));
        is_good.then_some(()).ok_or(Error::Io)?;
        self.0.read(lba, buf)
    }
    // TRLC-LINKS: REQ-FW-371
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
        assert!(!self.1.contains(&lba), "written over at {lba}");
        self.0.write(lba, buf)
    }
}

/// Power on with these sectors of the store unreadable; the other areas are whole.
// TRLC-LINKS: REQ-FW-371
fn spotted(m: &Memory, bad: Range<u32>) -> Result<Kept<Spots>, Error> {
    let area = |n: u32| Spots(m.window(n, 0..0), if n == 0 { bad.clone() } else { 0..0 });
    Kept::open([0, 1, 2].map(area))
}

#[test]
// TRLC-LINKS: REQ-FW-371
fn a_block_that_cannot_be_read_loses_no_other_slot() {
    let (m, [_, later]) = full();
    let whole = m.on().store(0).block_of(5);
    let first = 1 + whole as u32 * 8;
    let mut k = spotted(&m, first..first + 8).unwrap();
    assert_eq!((k.ended(), k.lost()), (Some(End::Damaged), vec![None]));
    let same = |n: &u16| k.read(*n).unwrap() == later[usize::from(*n)];
    assert_eq!((0..SLOTS).filter(same).count(), 162);
    // every block but that one takes writes, and what is saved now counts even when the block can be read again
    for n in 0..300u32 {
        k.write(5, &n.to_le_bytes()).unwrap();
        let _ = [0; 8].map(|_| k.service());
    }
    assert_eq!(m.on().read(5).unwrap(), Some(299u32.to_le_bytes().to_vec()));
}

#[test]
// TRLC-LINKS: REQ-FW-371
fn the_slot_of_a_bad_block_is_known_while_its_first_sector_can_be_read() {
    let (m, _) = full();
    let mut k = m.on();
    let older = 1 + k.store(0).block_of(5) as u32 * 8;
    let whole = 1 + k.store(0).block_of(6) as u32 * 8;
    k.write(5, b"newer").unwrap();
    let _ = [0; 9].map(|_| k.service());
    let newer = 1 + k.store(0).block_of(5) as u32 * 8;
    let lost = |first: u32| {
        let mut k = spotted(&m, first + 1..first + 8).unwrap();
        (k.lost(), k.ended())
    };
    assert_eq!(lost(whole), (vec![Some(6)], Some(End::Damaged)));
    assert_eq!(lost(newer), (vec![Some(5)], Some(End::Damaged)));
    assert_eq!(lost(older), (vec![], None), "nobody needs it");
}

#[test]
// TRLC-LINKS: REQ-FW-363, REQ-FW-371
fn a_store_of_which_nothing_can_be_read_is_left_alone() {
    let (m, _) = full();
    let before = m.writes();
    // its marks can be read, its blocks cannot; then neither
    assert_eq!(spotted(&m, 1..2041).err(), Some(Error::Io));
    assert_eq!(spotted(&m, 0..SECTORS).err(), Some(Error::Io));
    mark(&m, 0, None);
    let marked = m.writes();
    assert_eq!(spotted(&m, 1..2041).err(), Some(Error::Io));
    assert_eq!((before, m.writes()), (marked - 2, marked));
}

#[test]
// TRLC-LINKS: REQ-FW-081, REQ-FW-374
fn a_backup_holds_what_was_stored_when_it_began() {
    let (m, [_, later]) = full();
    let mut k = m.on();
    // slots before and behind the place where the copy is, changed, emptied and changed again
    for passes in [0, 10, 300, 900, 1400] {
        let before = set(&mut k);
        k.copy(false).unwrap();
        (0..passes).for_each(|_| k.service().unwrap());
        for slot in [0, 40, 80, 160] {
            k.write(slot, format!("new {passes}").as_bytes()).unwrap();
            k.write(slot, &[]).unwrap();
            k.write(slot, format!("last {passes}").as_bytes()).unwrap();
        }
        assert_eq!(run(&mut k), End::Written);
        let _ = [0; 100].map(|_| k.service());
        assert!(both(&m)[0] == before, "after {passes} passes");
    }
    assert!(set(&mut k) != later);
}

#[test]
// TRLC-LINKS: REQ-FW-364
fn the_mark_tells_how_many_presets_the_backup_has() {
    let m = Memory::new();
    let mut k = m.on();
    assert_eq!(k.backup_presets(), None);
    for slot in [0, 1, 128, 129, 160] {
        k.write(slot, b"x").unwrap();
    }
    copy(&mut k, false);
    assert_eq!(k.backup_presets(), Some(2));
    let _ = [0; 20].map(|_| k.service());
    assert_eq!(m.on().backup_presets(), Some(2));
}

#[test]
// TRLC-LINKS: REQ-FW-372
fn a_second_copy_is_refused_while_one_goes_on() {
    let mut k = full().0.on();
    for (first, end) in [(false, End::Written), (true, End::Restored)] {
        assert_eq!((k.copying(), k.copy(first)), (None, Ok(())));
        let again = [false, true].map(|second| k.copy(second));
        assert_eq!((again, k.copying()), ([Err(Error::Busy); 2], Some(first)));
        assert_eq!(run(&mut k), end);
    }
}
