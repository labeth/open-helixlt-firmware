// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The library: an index of the verified files on the USB drive, built in the background, and
//! the sound modules that are open for the preset in use.
use crate::files::{File, FileError, Files, Kind, Listing};
use crate::format::Settings;
use crate::module::{Check, Item, Module, Refused, Signer};
use crate::preset::{Block, ItemId, ModuleRef, Preset};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_screen::ui::{ModuleUi, Param};

/// Most items in the index.
pub const MAX_ITEMS: usize = 256;
/// Most memory that the index takes, in bytes. 256 items of the usual size take a quarter of it; what grows
/// without end is the list of pieces in which a file lies on the drive.
const INDEX_BYTES: usize = 512 * 1024;
/// Most bytes of user interfaces that are open at once. In memory each takes up to five times as much. The
/// largest that a sound of ours has is 5 KB, and a preset has 22 sounds at most.
const OPEN_BYTES: u32 = 96 * 1024;

/// Whether a module can be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    Ready,
    Missing,
    /// It stopped a DSP: the user must allow it again.
    Held,
    /// A DSP refused it in this preset.
    Refused,
    /// Signed by a key this unit has not accepted.
    UnknownKey,
    /// Nobody has signed it.
    Unsigned,
    /// Another sound of this name was held back.
    Namesake,
    /// The unit was started without user modules.
    SafeStart,
    /// The preset kept stopping the DSPs.
    Failing,
}

impl Use {
    /// Whether the user can allow the module.
    // TRLC-LINKS: REQ-FW-253, REQ-FW-266, REQ-FW-413, REQ-FW-414
    pub fn asks(self) -> bool {
        matches!(
            self,
            Use::Held | Use::UnknownKey | Use::Unsigned | Use::Namesake
        )
    }

    /// What the screen says about a module that is not used.
    // TRLC-LINKS: REQ-FW-256
    pub fn text(self) -> &'static str {
        // in the order of the enum
        let texts = [
            "",
            "Not in the library",
            "Stopped the engine: held back",
            "A sound processor refused it",
            "Unknown maker: allow it first",
            "Not signed: allow it first",
            "A sound of this name was held back",
            "Safe start: sounds are off",
            "Off: this preset keeps failing",
        ];
        texts[self as usize]
    }
}

/// Whether a module that the user has not allowed by itself can be used: only one of a trusted maker whose
/// name no sound had that was held back.
// TRLC-LINKS: REQ-FW-253, REQ-FW-413, REQ-FW-414
fn by_maker((i, m): (&Item, &Module), s: &Settings) -> Use {
    match m.signer {
        _ if s.has_held_name(&i.as_held()) => Use::Namesake,
        Signer::None => Use::Unsigned,
        Signer::Key(k) if !s.keys.contains(&k) => Use::UnknownKey,
        Signer::Key(_) => Use::Ready,
    }
}

/// What one step of the scan did.
#[derive(Clone, Debug, PartialEq)]
pub enum Scan {
    Idle,
    Busy,
    /// This item is in the index.
    Found(ItemId),
    /// All folders are read.
    Done,
    /// The drive does not work.
    Failed,
}

#[derive(Debug, Default)]
pub struct Library {
    items: Vec<Item>,
    /// The folders that are not read to their end, the next one last.
    folders: Vec<Listing>,
    /// Their files that are not checked yet, the next one last.
    queue: Vec<File>,
    check: Option<Check>,
    /// Deleted files whose space is not free yet, and the part of [`Files::delete`] that comes next.
    freeing: Vec<(File, usize)>,
    /// Files that were deleted to the end.
    freed: u32,
    scanning: bool,
    /// The folders have been read to their end: what is not in the index is not on the drive.
    is_whole: bool,
    pub safe_start: bool,
    /// Counts the changes of the index.
    changes: u32,
    /// Files that are not used, and why.
    refused: Vec<(String, Refused)>,
}

impl Library {
    // TRLC-LINKS: REQ-FW-250
    pub fn items(&self) -> &[Item] {
        &self.items
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn get(&self, id: &ItemId) -> Option<&Item> {
        self.items.iter().find(|i| i.id == *id)
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn modules(&self) -> impl Iterator<Item = (&Item, &Module)> {
        self.items.iter().filter_map(|i| Some((i, i.module()?)))
    }
    /// Items of a data kind, by title.
    // TRLC-LINKS: REQ-FW-261
    pub fn of(&self, kind: Kind) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(move |i| i.file.kind == kind)
    }
    /// The files that are not used, and why.
    // TRLC-LINKS: REQ-FW-280
    pub fn refused(&self) -> &[(String, Refused)] {
        &self.refused
    }
    /// A number that differs after every change of the index.
    // TRLC-LINKS: REQ-FW-250
    pub fn changes(&self) -> u32 {
        self.changes
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn is_scanning(&self) -> bool {
        self.scanning
    }

    /// Whether every file on the drive is known.
    // TRLC-LINKS: REQ-FW-410, REQ-FW-414
    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    /// A number that differs when there is more free space than before; none while a deleted file still
    /// takes some.
    // TRLC-LINKS: REQ-FW-254
    pub fn freed(&self) -> Option<u32> {
        self.freeing.is_empty().then_some(self.freed)
    }

    /// Forget everything and read the folders again, in the steps of [`Self::scan`].
    // TRLC-LINKS: REQ-FW-250
    pub fn rescan(&mut self) {
        self.clear();
        self.folders = Kind::ALL.iter().rev().map(|k| Listing::new(*k)).collect();
        self.scanning = true;
    }

    /// Nothing is known (the computer has the drive).
    // TRLC-LINKS: REQ-FW-250
    pub fn clear(&mut self) {
        self.items.clear();
        self.queue.clear();
        self.folders.clear();
        self.freeing.clear();
        self.refused.clear();
        self.check = None;
        self.scanning = false;
        self.is_whole = false;
        self.changes += 1;
    }

    /// One small step: space of a deleted file becomes free, or the scan goes on. After a safe start it waits:
    /// a file may be the reason why the unit did not start.
    // TRLC-LINKS: REQ-FW-250, REQ-FW-351, REQ-FW-412
    pub fn scan(&mut self, files: &mut impl Files) -> Scan {
        if let Some((f, part)) = self.freeing.pop() {
            return self.free(files, (f, part));
        }
        if !self.scanning || self.safe_start {
            return Scan::Idle;
        }
        match self.folders.pop() {
            Some(l) => self.read_folder(files, l),
            None => self.scan_file(files),
        }
    }

    /// Go on to delete a file. After an error its space stays taken, as after a power cut.
    // TRLC-LINKS: REQ-FW-254, REQ-FW-351
    fn free(&mut self, files: &mut impl Files, (f, part): (File, usize)) -> Scan {
        match files.delete(&f, part) {
            Ok(false) => self.freeing.push((f, part + 1)),
            _ => self.freed += 1,
        }
        Scan::Busy
    }

    /// The next files of a folder.
    // TRLC-LINKS: REQ-FW-250, REQ-FW-351
    fn read_folder(&mut self, files: &mut impl Files, mut l: Listing) -> Scan {
        let Ok(some) = files.list(&mut l) else {
            self.folders.clear();
            self.queue.clear();
            self.scanning = false;
            return Scan::Failed;
        };
        if let Some(some) = some {
            self.queue.extend(some);
            self.leave_out();
            self.folders.push(l);
        } else if self.folders.is_empty() {
            self.queue.reverse();
        }
        Scan::Busy
    }

    /// The files that the index has no room for: the player learns of them.
    // TRLC-LINKS: REQ-FW-474
    fn leave_out(&mut self) {
        let most = MAX_ITEMS.min(self.queue.len());
        let room = MAX_ITEMS.saturating_sub(self.refused.len());
        let more = self.queue.drain(most..).take(room);
        self.refused.extend(more.map(|f| (f.name, Refused::Full)));
    }

    /// The next piece of a file.
    // TRLC-LINKS: REQ-FW-250
    fn scan_file(&mut self, files: &mut impl Files) -> Scan {
        let next = self.check.take();
        let next = next.or_else(|| self.queue.pop().map(Check::new));
        let Some(mut c) = next else {
            self.scanning = false;
            self.is_whole = true;
            return Scan::Done;
        };
        match c.step(files) {
            Ok(None) => {
                self.check = Some(c);
                Scan::Busy
            }
            Ok(Some(i)) if !self.has_room(&i) => {
                self.refused.push((i.file.name, Refused::Room));
                Scan::Busy
            }
            Ok(Some(i)) => {
                let id = i.id;
                self.add(i);
                Scan::Found(id)
            }
            Err(e) => {
                self.refused.push((c.into_file().name, e));
                Scan::Busy
            }
        }
    }

    /// Whether the index has the memory for one more item.
    // TRLC-LINKS: REQ-FW-411
    pub fn has_room(&self, i: &Item) -> bool {
        let used: usize = self.items.iter().map(Item::weight).sum();
        used + i.weight() <= INDEX_BYTES
    }

    /// Enter an item; false when it is there already or the index is full. The index is in the
    /// order of the titles.
    // TRLC-LINKS: REQ-FW-250
    pub fn add(&mut self, i: Item) -> bool {
        if self.get(&i.id).is_some() || self.items.len() >= MAX_ITEMS {
            return false;
        }
        let key = |i: &Item| i.title.to_ascii_lowercase();
        let at = self.items.partition_point(|o| key(o) <= key(&i));
        self.items.insert(at, i);
        self.changes += 1;
        true
    }

    /// Delete an item and its file. Its space becomes free in the steps of [`Self::scan`].
    // TRLC-LINKS: REQ-FW-254
    pub fn delete(&mut self, id: &ItemId, files: &mut impl Files) -> Result<(), FileError> {
        if let Some(n) = self.items.iter().position(|i| i.id == *id) {
            files.delete(&self.items[n].file, 0)?;
            self.freeing.push((self.items.remove(n).file, 1));
            self.changes += 1;
        }
        Ok(())
    }

    /// Whether module `id` may play.
    // TRLC-LINKS: REQ-FW-256, REQ-FW-253, REQ-FW-265, REQ-FW-266, REQ-FW-414
    pub fn usable(&self, id: &ItemId, s: &Settings) -> Use {
        match self.safe_start {
            true => Use::SafeStart,
            false => self.standing(id, s),
        }
    }

    /// The same without regard to a safe start: what the user has to answer first.
    // TRLC-LINKS: REQ-FW-253, REQ-FW-266, REQ-FW-413, REQ-FW-414
    pub fn standing(&self, id: &ItemId, s: &Settings) -> Use {
        match self.get(id) {
            Some(i) if s.is_held(id) && i.module().is_some() => Use::Held,
            Some(i) if s.allowed.contains(id) && i.module().is_some() => Use::Ready,
            Some(i) => i.module().map_or(Use::Missing, |m| by_maker((i, m), s)),
            None => Use::Missing,
        }
    }

    /// Whether module `id` must not play. While the folders are being read, or the computer has the drive,
    /// that a module is missing says nothing.
    // TRLC-LINKS: REQ-FW-410
    pub fn is_forbidden(&self, id: &ItemId, s: &Settings) -> bool {
        match self.usable(id, s) {
            Use::Ready => false,
            Use::Missing => self.is_whole,
            _ => true,
        }
    }

    /// The sounds that can take the place of a missing one: of each maker the newest with the same name and
    /// major version. Anybody can give a sound that name, so the user has to choose.
    // TRLC-LINKS: REQ-FW-276, REQ-FW-416
    pub fn replacements(&self, r: &ModuleRef) -> Vec<&Item> {
        let same = |m: &Module| m.name == r.name && m.version[0] == r.version[0];
        let mut out: Vec<(&Item, &Module)> = Vec::new();
        for (i, m) in self.modules().filter(|(_, m)| same(m)) {
            match out.iter_mut().find(|(_, o)| o.signer == m.signer) {
                Some(o) if o.1.version < m.version => *o = (i, m),
                Some(_) => {}
                None => out.push((i, m)),
            }
        }
        out.into_iter().map(|(i, _)| i).collect()
    }

    /// Whether another item has this module name (older and newer versions of one module).
    // TRLC-LINKS: REQ-FW-250
    pub fn has_versions(&self, name: &str) -> bool {
        self.modules().filter(|(_, m)| m.name == name).count() > 1
    }
}

/// An open module: its parameters and its user interface.
#[derive(Clone, Debug)]
pub struct Open {
    pub item: Item,
    pub module: Module,
    pub params: Vec<Param>,
    pub ui: ModuleUi,
}

impl Open {
    /// Read the module's parameter table and user interface.
    // TRLC-LINKS: REQ-FW-255
    pub fn read(item: &Item, files: &mut impl Files) -> Option<Open> {
        let module = item.module()?.clone();
        let mut get = |s: crate::module::Span| {
            let mut b = alloc::vec![0; s.len as usize];
            files.read(&item.file, s.at, &mut b).ok()?;
            Some(b)
        };
        let params = Param::table(&get(module.params)?)?;
        let ui = ModuleUi::parse(&get(module.ui)?, &params).ok()?;
        Some(Open {
            item: item.clone(),
            module,
            params,
            ui,
        })
    }

    /// One value for each parameter, within its range.
    // TRLC-LINKS: REQ-FW-255
    fn complete(&self, values: &mut Vec<f32>) {
        values.resize(self.params.len(), f32::NAN);
        for (v, p) in values.iter_mut().zip(&self.params) {
            *v = if v.is_finite() {
                p.clamp(*v)
            } else {
                p.default
            };
        }
    }

    // TRLC-LINKS: REQ-FW-255
    pub fn reference(&self) -> ModuleRef {
        ModuleRef {
            id: self.item.id,
            name: self.module.name.clone(),
            version: self.module.version,
        }
    }

    /// A new block of this module, every control at its default.
    // TRLC-LINKS: REQ-FW-255
    pub fn block(&self) -> Block {
        Block {
            module: self.reference(),
            on: true,
            stereo: false,
            values: self.params.iter().map(|p| p.default).collect(),
            data: Vec::new(),
        }
    }
}

/// A place on the shelf.
#[derive(Debug)]
enum Place {
    Open(Box<Open>),
    /// It cannot be read. It is there so that it is not tried again and again.
    Bad,
    /// The user interfaces of the others take all the memory there is for them.
    Crowded,
}

/// The modules that are open.
#[derive(Debug, Default)]
pub struct Shelf(Vec<(ItemId, Place)>);

/// A shelf without modules: with it a preset plays without sounds.
pub static EMPTY: Shelf = Shelf(Vec::new());

impl Shelf {
    // TRLC-LINKS: REQ-FW-255
    pub fn get(&self, id: &ItemId) -> Option<&Open> {
        match &self.0.iter().find(|o| o.0 == *id)?.1 {
            Place::Open(o) => Some(o),
            Place::Bad | Place::Crowded => None,
        }
    }

    /// Whether module `id` is not open because there is no memory for it.
    // TRLC-LINKS: REQ-FW-411
    pub fn is_crowded_out(&self, id: &ItemId) -> bool {
        let is_out = |o: &(ItemId, Place)| o.0 == *id && matches!(o.1, Place::Crowded);
        self.0.iter().any(is_out)
    }

    /// Open a module, if there is memory for it.
    // TRLC-LINKS: REQ-FW-255, REQ-FW-411
    fn open(&self, i: &Item, files: &mut impl Files) -> Place {
        let ids = self.0.iter().map(|o| &o.0);
        let open = ids.filter_map(|id| self.get(id));
        let used: u32 = open.map(|o| o.module.ui.len).sum();
        let new = i.module().map_or(0, |m| m.ui.len);
        if used + new > OPEN_BYTES {
            return Place::Crowded;
        }
        Open::read(i, files).map_or(Place::Bad, |o| Place::Open(Box::new(o)))
    }

    /// Give the preset's blocks every value of their modules: the default where none is said.
    // TRLC-LINKS: REQ-FW-255
    pub fn complete(&self, p: &mut Preset) {
        for b in p.parts.iter_mut().flatten() {
            if let Some(o) = self.get(&b.module.id) {
                o.complete(&mut b.values);
            }
        }
    }

    /// Open the first of `ids` that is not open; false when there is none. One takes about the
    /// time of a pass of the main loop.
    // TRLC-LINKS: REQ-FW-255, REQ-FW-095
    pub fn open_one<'a>(
        &mut self,
        mut ids: impl Iterator<Item = &'a ItemId>,
        (lib, files): (&Library, &mut impl Files),
    ) -> bool {
        let Some(id) = ids.find(|id| self.0.iter().all(|o| o.0 != **id)) else {
            return false;
        };
        let open = lib.get(id).map(|i| self.open(i, files));
        self.0.push((*id, open.unwrap_or(Place::Bad)));
        true
    }

    /// Close all modules but those that `is_needed`.
    // TRLC-LINKS: REQ-FW-255, REQ-FW-256
    pub fn keep(&mut self, is_needed: impl Fn(&ItemId) -> bool) {
        self.0.retain(|o| is_needed(&o.0));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::fixture::{self, MemFiles};
    use ohfw_screen::samples;

    /// The library of `files` after a complete scan.
    // TRLC-LINKS: REQ-FW-250
    pub fn scanned(files: &mut impl Files) -> Library {
        let mut l = Library::default();
        l.rescan();
        while l.scan(files) != Scan::Done {}
        l
    }

    #[test]
    // TRLC-LINKS: REQ-FW-474
    fn files_that_the_index_has_no_room_for_are_told() {
        let mut files = MemFiles::default();
        for _ in 0..MAX_ITEMS + 3 {
            files.add(Kind::Module, b"not a module");
        }
        let l = scanned(&mut files);
        let full = l.refused().iter().filter(|r| r.1 == Refused::Full);
        assert_eq!((full.count(), l.refused().len()), (3, MAX_ITEMS + 3));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-250
    fn the_scan_finds_every_item_and_reports_bad_ones() {
        let mut files = fixture::library();
        files.add(Kind::Module, b"not a module");
        let mut l = Library::default();
        l.rescan();
        while l.scan(&mut files) != Scan::Done {}
        let why = Refused::Damaged("too short");
        assert_eq!(l.refused(), [("ITEM0014.OHX".into(), why)]);
        assert_eq!(l.modules().count(), samples::ALL.len());
        assert_eq!(l.of(Kind::Ir).count(), 2);
        assert_eq!(l.scan(&mut files), Scan::Idle);
        l.rescan();
        while l.scan(&mut files) != Scan::Done {}
        assert_eq!(l.refused().len(), 1, "told once after another scan");
        l.clear();
        assert!(l.refused().is_empty() && l.items().is_empty());
    }

    /// The computer takes the drive in the middle of a scan.
    #[test]
    // TRLC-LINKS: REQ-FW-250, REQ-FW-085
    fn a_scan_ends_when_the_drive_is_gone() {
        let mut files = fixture::library();
        let mut l = Library::default();
        l.rescan();
        assert_ne!(l.scan(&mut files), Scan::Idle);
        l.clear();
        assert!(!l.is_scanning());
        assert_eq!(l.scan(&mut files), Scan::Idle);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-250
    fn items_are_ordered_and_stored_once() {
        let mut files = fixture::library();
        files.add(Kind::Ir, &fixture::ir("Bright 2x12", 512));
        let l = scanned(&mut files);
        let titles: Vec<_> = l.of(Kind::Ir).map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Bright 2x12", "Warm 1x15"]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-250
    fn a_drive_that_is_away_gives_an_error() {
        let mut files = fixture::library();
        files.away = true;
        let mut l = Library::default();
        l.rescan();
        assert_eq!(l.scan(&mut files), Scan::Failed);
        assert!(!l.is_scanning());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-256, REQ-FW-265, REQ-FW-266, REQ-FW-414
    fn a_module_plays_only_when_it_may() {
        let mut l = scanned(&mut fixture::library());
        let held = l.modules().next().unwrap().0.as_held();
        let (id, mut s) = (held.id, Settings::default());
        assert_eq!(l.usable(&id, &s), Use::Unsigned);
        assert!(s.allow(id));
        assert_eq!(l.usable(&id, &s), Use::Ready);
        assert_eq!(l.usable(&[0; 16], &s), Use::Missing);
        s.hold(held);
        assert_eq!(l.usable(&id, &s), Use::Held);
        l.safe_start = true;
        assert_eq!(l.usable(&id, &s), Use::SafeStart);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-253
    fn an_unknown_key_is_asked_for() {
        let mut files = MemFiles::default();
        let m = fixture::signed(fixture::module(&samples::DRIVE), 1);
        files.add(Kind::Module, &fixture::file(&m));
        let l = scanned(&mut files);
        let (id, mut s) = (l.items()[0].id, Settings::default());
        assert_eq!(l.usable(&id, &s), Use::UnknownKey);
        s.allow_key(m.signature.unwrap().key);
        assert_eq!(l.usable(&id, &s), Use::Ready);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-276, REQ-FW-416
    fn the_newest_of_the_same_major_version_is_offered() {
        let mut files = MemFiles::default();
        for v in ["1.2.0", "1.10.0", "1.9.0", "2.0.0"] {
            let mut m = fixture::module(&samples::DRIVE);
            m.meta.set("version", v);
            files.add(Kind::Module, &fixture::file(&m));
        }
        let l = scanned(&mut files);
        let mut r = ModuleRef {
            id: [0; 16],
            name: samples::DRIVE.module.into(),
            version: [1, 0, 0],
        };
        let found = |r: &ModuleRef| {
            let all = l.replacements(r).into_iter();
            all.map(|i| i.module().unwrap().version).collect::<Vec<_>>()
        };
        assert_eq!(found(&r), [[1, 10, 0]]);
        r.version[0] = 3;
        assert!(found(&r).is_empty());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-255
    fn a_preset_is_completed_from_its_modules() {
        let mut files = fixture::library();
        let l = scanned(&mut files);
        let drive = l.items().iter().find(|i| i.title == samples::DRIVE.name);
        let open = Open::read(drive.unwrap(), &mut files).unwrap();
        let mut p = Preset::empty("Short");
        let mut b = open.block();
        b.values = alloc::vec![1e9, f32::NAN];
        p.insert((0, 0), b);
        let mut shelf = Shelf::default();
        while shelf.open_one([open.item.id].iter(), (&l, &mut files)) {}
        shelf.complete(&mut p);
        let mut want = open.block().values;
        want[0] = open.params[0].max;
        assert_eq!(p.parts[0][0].values, want);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-255
    fn the_shelf_opens_one_module_at_a_time() {
        let mut files = fixture::library();
        let l = scanned(&mut files);
        let ids: Vec<_> = l.modules().take(3).map(|(i, _)| i.id).collect();
        let mut s = Shelf::default();
        assert!(s.open_one(ids.iter(), (&l, &mut files)));
        assert!(s.get(&ids[0]).is_some() && s.get(&ids[1]).is_none());
        let b = s.get(&ids[0]).unwrap().block();
        assert_eq!(b.values.len(), s.get(&ids[0]).unwrap().params.len());
        assert!(s.open_one(ids[..2].iter(), (&l, &mut files)));
        assert!(!s.open_one(ids[..2].iter(), (&l, &mut files)));
        s.keep(|id| ids[1..].contains(id));
        assert!(s.get(&ids[0]).is_none() && s.get(&ids[1]).is_some());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-255
    fn a_module_that_cannot_be_read_is_tried_once() {
        let mut files = fixture::library();
        let l = scanned(&mut files);
        let ids: Vec<_> = l.modules().take(1).map(|(i, _)| i.id).collect();
        let mut s = Shelf::default();
        files.away = true;
        assert!(s.open_one(ids.iter(), (&l, &mut files)));
        assert!(s.get(&ids[0]).is_none());
        assert!(!s.open_one(ids.iter(), (&l, &mut files)));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-250
    fn the_index_has_a_limit_and_counts_its_changes() {
        let mut files = MemFiles::default();
        files.add(Kind::Ir, &fixture::ir("Warm", 64));
        let mut l = scanned(&mut files);
        let mut i = l.items()[0].clone();
        let before = l.changes();
        assert!(!l.add(i.clone()), "it is there");
        for n in 1..MAX_ITEMS {
            i.id = [0; 16];
            i.id[..2].copy_from_slice(&(n as u16).to_le_bytes());
            assert!(l.add(i.clone()), "item {n}");
        }
        i.id = [9; 16];
        assert!(!l.add(i), "full");
        assert_eq!(l.changes(), before + MAX_ITEMS as u32 - 1);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-254, REQ-FW-250
    fn a_deleted_item_is_gone_with_its_file() {
        let mut files = fixture::library();
        let mut l = scanned(&mut files);
        let id = l.of(Kind::Ir).next().unwrap().id;
        let (n, before) = (l.items().len(), l.changes());
        files.away = true;
        assert_eq!(l.delete(&id, &mut files), Err(FileError::Away));
        assert!(l.get(&id).is_some());
        files.away = false;
        l.delete(&id, &mut files).unwrap();
        assert_eq!((l.items().len(), l.changes()), (n - 1, before + 1));
        l.delete(&id, &mut files).unwrap();
        assert_eq!(l.changes(), before + 1, "nothing to delete");
        assert_eq!(scanned(&mut files).items().len(), n - 1);
    }
}
