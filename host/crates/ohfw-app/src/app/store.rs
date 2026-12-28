// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What is stored: settings, presets and songs, each in its slot of the store.
use super::nav::Page;
use super::App;
use crate::format::{self, Settings};
use crate::preset::{first_songs, ItemId, Preset};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_store::kept::{End, Kept};
use ohfw_store::slots::{self, MAX_DATA, SLOTS};
use ohfw_store::{BlockDev, Error};

/// What the player reads about a preset that no place can hold.
pub const TOO_LARGE: &str = "Too large to save: remove a sound or a drum pattern";

/// Whether a place can hold the preset.
// TRLC-LINKS: REQ-FW-456
pub fn fits(p: &Preset) -> bool {
    format::encode_preset(p).len() <= MAX_DATA
}

/// Persistent storage as the application sees it (slot numbers of `ohfw_store::slots::map`).
pub trait Persist: core::fmt::Debug {
    fn load(&mut self, slot: u16) -> Option<Vec<u8>>;
    fn save(&mut self, slot: u16, data: &[u8]) -> bool;
    /// One main-loop pass of background work (a queued store writes a few sectors); false
    /// when a write failed (it stays queued and is tried again).
    // TRLC-LINKS: REQ-FW-091, REQ-FW-093
    fn service(&mut self) -> bool {
        true
    }
    /// Whether anything is stored at all.
    // TRLC-LINKS: REQ-FW-373
    fn is_there(&self) -> bool {
        true
    }
    /// The slots that could not be read at the start; `None` for one that is unknown.
    // TRLC-LINKS: REQ-FW-371
    fn lost(&self) -> Vec<Option<u16>> {
        Vec::new()
    }
    /// Whether what was saved is still on its way to the memory.
    // TRLC-LINKS: REQ-FW-094
    fn is_waiting(&self) -> bool {
        false
    }
    /// Begin to write the backup, or to put it back; busy while either goes on.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-372
    fn copy(&mut self, _restores: bool) -> Result<(), Error> {
        Err(Error::Io)
    }
    /// The copy that is going on: whether it puts the backup back. Then nothing is saved.
    // TRLC-LINKS: REQ-FW-357, REQ-FW-372
    fn copying(&self) -> Option<bool> {
        None
    }
    /// How a copy ended, once.
    // TRLC-LINKS: REQ-FW-357
    fn ended(&mut self) -> Option<End> {
        None
    }
    /// How many presets the backup has, if there is one.
    // TRLC-LINKS: REQ-FW-357, REQ-FW-364
    fn backup_presets(&self) -> Option<u16> {
        None
    }
    /// Give free what another version of this program has stored.
    // TRLC-LINKS: REQ-FW-097, REQ-FW-491
    fn release(&mut self) -> bool {
        true
    }
}

impl<D: BlockDev + core::fmt::Debug> Persist for Kept<D> {
    // TRLC-LINKS: REQ-FW-011
    fn load(&mut self, slot: u16) -> Option<Vec<u8>> {
        self.read(slot).ok().flatten()
    }
    // TRLC-LINKS: REQ-FW-011, REQ-FW-091, REQ-FW-093
    // ENGMODEL-LINKS: FLOW-FW-STORE
    fn save(&mut self, slot: u16, data: &[u8]) -> bool {
        self.write(slot, data).is_ok()
    }
    // TRLC-LINKS: REQ-FW-080, REQ-FW-091, REQ-FW-093
    fn service(&mut self) -> bool {
        Kept::service(self).is_ok()
    }
    // TRLC-LINKS: REQ-FW-371
    fn lost(&self) -> Vec<Option<u16>> {
        Kept::lost(self)
    }
    // TRLC-LINKS: REQ-FW-094
    fn is_waiting(&self) -> bool {
        Kept::is_waiting(self)
    }
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-372
    fn copy(&mut self, restores: bool) -> Result<(), Error> {
        Kept::copy(self, restores)
    }
    // TRLC-LINKS: REQ-FW-357, REQ-FW-372
    fn copying(&self) -> Option<bool> {
        Kept::copying(self)
    }
    // TRLC-LINKS: REQ-FW-357
    fn ended(&mut self) -> Option<End> {
        Kept::ended(self)
    }
    // TRLC-LINKS: REQ-FW-357, REQ-FW-364
    fn backup_presets(&self) -> Option<u16> {
        Kept::backup_presets(self)
    }
    // TRLC-LINKS: REQ-FW-097, REQ-FW-491
    fn release(&mut self) -> bool {
        Kept::release(self).is_ok()
    }
}

pub const SETTINGS: u16 = 0;
pub const PRESETS: u16 = slots::PRESETS.end - FIRST_PRESET;
/// The number of the preset that is being edited, for the editor.
pub const EDITED: u16 = 0xFFFF;
pub const SONGS: u16 = 32;
/// The name of the preset of a new unit.
const FIRST: &str = "First Preset";
const RESTORING: &str = "Not saved: the backup is being put back";
const NOT_THERE: &str = "Not saved: the unit cannot use its memory";
const FAILED: &str = "Save failed";
const ASK: &str = "What is stored there cannot be read: SAVE again replaces it";
/// What the player hears of the other ends.
const ENDS: [(End, &str); 6] = [
    (End::Written, "Backup written"),
    (End::NoBackup, "There is no backup that can be read"),
    (End::Failed, "Storage error: nothing has changed"),
    (
        End::Found,
        "The mark of the store was damaged: presets found",
    ),
    (
        End::NoRoom,
        "No room for a backup: the presets of another version are kept until a reset",
    ),
    (
        End::Other,
        "The presets of another version of this program are kept: this one starts without them",
    ),
];
/// Stands for the name of a preset that is there but cannot be understood.
const UNKNOWN: &str = "(cannot be read)";
const FIRST_PRESET: u16 = slots::PRESETS.start;
const FIRST_SONG: u16 = FIRST_PRESET + PRESETS;
/// The modules that the user has allowed, in two parts: one slot does not take them all.
const ALLOWED: u16 = FIRST_SONG + SONGS;
const ALLOWED_PART: usize = format::MAX_ALLOWED / 2;

/// No storage: the unit plays, but keeps nothing.
#[derive(Debug)]
pub struct NoStore;

impl Persist for NoStore {
    // TRLC-LINKS: REQ-FW-082, REQ-FW-373
    fn load(&mut self, _: u16) -> Option<Vec<u8>> {
        None
    }
    // TRLC-LINKS: REQ-FW-082, REQ-FW-373
    fn save(&mut self, _: u16, _: &[u8]) -> bool {
        false
    }
    // TRLC-LINKS: REQ-FW-373
    fn is_there(&self) -> bool {
        false
    }
}

/// Storage in memory, for tests and tools.
#[derive(Debug, Default)]
pub struct RamPersist(pub BTreeMap<u16, Vec<u8>>);

impl Persist for RamPersist {
    // TRLC-LINKS: REQ-FW-082
    fn load(&mut self, slot: u16) -> Option<Vec<u8>> {
        self.0.get(&slot).cloned()
    }
    // TRLC-LINKS: REQ-FW-082
    fn save(&mut self, slot: u16, data: &[u8]) -> bool {
        self.0.insert(slot, data.to_vec());
        self.0.retain(|_, data| !data.is_empty());
        true
    }
}

/// The stored settings, or the first ones.
// TRLC-LINKS: REQ-FW-093, REQ-FW-414
pub fn settings(p: &mut dyn Persist) -> Settings {
    let stored = p.load(SETTINGS);
    let s = stored.and_then(|b| format::decode_settings(&b).ok());
    let mut s = s.unwrap_or_default();
    s.allowed = allowed(p);
    s
}

/// The modules that the user has allowed, as far as they can be read.
// TRLC-LINKS: REQ-FW-414
fn allowed(p: &mut dyn Persist) -> Vec<ItemId> {
    let parts = (ALLOWED..SLOTS).filter_map(|n| p.load(n));
    let ids = parts.flat_map(|b| format::decode_allowed(&b));
    ids.take(format::MAX_ALLOWED).collect()
}

/// The slots of the allowed modules with their content.
// TRLC-LINKS: REQ-FW-414
pub fn allowed_slots(ids: &[ItemId]) -> [(u16, Vec<u8>); 2] {
    let (a, b) = ids.split_at(ids.len().min(ALLOWED_PART));
    [
        (ALLOWED, format::encode_allowed(a)),
        (ALLOWED + 1, format::encode_allowed(b)),
    ]
}

/// The slot of a preset; `None` after the last one, where the songs begin.
// TRLC-LINKS: REQ-FW-012, REQ-FW-091
fn place(preset: u16) -> Option<u16> {
    (preset < PRESETS).then(|| FIRST_PRESET + preset)
}

/// What is in the store after a restore.
// TRLC-LINKS: REQ-FW-359
fn restored(end: End) -> String {
    match end {
        End::RestoredBut(n) => {
            format!("Backup restored, but for what is damaged in it ({n}): that stays as it was")
        }
        _ => "Backup restored".into(),
    }
}

/// What could not be read at the start, for the player.
// TRLC-LINKS: REQ-FW-371
pub(super) fn unreadable(lost: &[Option<u16>]) -> String {
    let name = |slot: &u16| match *slot {
        SETTINGS => "the settings".into(),
        s if s < FIRST_SONG => format!("preset {s:03}"),
        s => format!("song {}", s - FIRST_SONG + 1),
    };
    let known: Vec<_> = lost.iter().flatten().map(name).collect();
    if known.is_empty() {
        return "Part of the memory cannot be read: a preset may be missing or old".into();
    }
    let more = if known.len() < lost.len() {
        ", maybe more"
    } else {
        ""
    };
    format!(
        "Cannot be read, so missing or old: {}{more}",
        known.join(", ")
    )
}

impl App {
    /// Whether all that was saved is in the memory; `None` while it is on its way.
    // TRLC-LINKS: REQ-FW-094
    pub fn is_saved(&self) -> Option<bool> {
        match self.persist.is_waiting() {
            false => Some(true),
            true => self.storage_failing.then_some(false),
        }
    }

    /// Background storage work, once in each pass.
    // TRLC-LINKS: REQ-FW-091, REQ-FW-093, REQ-FW-094
    pub fn service_storage(&mut self) {
        let ok = self.persist.service();
        self.copied();
        if !ok && !self.storage_failing {
            // a save was taken but cannot reach the eMMC (yet): it is tried again every pass
            self.toast(FAILED);
        }
        self.storage_failing = !ok;
    }

    /// Write the backup (false), or put it back. Either goes on in the background.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-357, REQ-FW-372
    pub fn copy_store(&mut self, restores: bool) {
        let text = match (self.persist.copy(restores), restores) {
            (Err(_), _) => self.copying().unwrap_or("Storage error"),
            (Ok(()), false) => "Writing the backup",
            (Ok(()), true) => "Putting the backup back",
        };
        self.toast(text);
    }

    /// What to say to somebody who has to wait for the end of a copy.
    // TRLC-LINKS: REQ-FW-372
    fn copying(&self) -> Option<&'static str> {
        Some(match self.persist.copying()? {
            false => "Not now: the backup is being written",
            true => "Not now: the backup is being put back",
        })
    }

    /// Why nothing is saved at present.
    // TRLC-LINKS: REQ-FW-094, REQ-FW-357, REQ-FW-373
    pub fn refusal(&self) -> Option<&'static str> {
        if !self.is_stored() {
            Some(NOT_THERE)
        } else if self.is_restoring() {
            Some(RESTORING)
        } else {
            self.storage_failing.then_some(FAILED)
        }
    }

    /// Whether anything is stored at all.
    // TRLC-LINKS: REQ-FW-373
    pub fn is_stored(&self) -> bool {
        self.persist.is_there()
    }

    /// Give a slot to the store. While the device refuses, it takes no more: what is not stored is said each time.
    // TRLC-LINKS: REQ-FW-091, REQ-FW-093, REQ-FW-094
    // ENGMODEL-LINKS: FLOW-FW-STORE
    fn put(&mut self, slot: u16, data: &[u8]) -> bool {
        self.refusal().is_none() && self.persist.save(slot, data)
    }

    /// Say how a copy ended. When the store has other content now it is read again, one slot in each pass.
    // TRLC-LINKS: REQ-FW-081, REQ-FW-096, REQ-FW-357, REQ-FW-359, REQ-FW-365
    fn copied(&mut self) {
        if let Some((slot, text)) = self.rereads.take() {
            return self.reread(slot, text);
        }
        if let Some(end) = self.persist.ended() {
            self.say_end(end);
        }
    }

    // TRLC-LINKS: REQ-FW-357, REQ-FW-359, REQ-FW-363, REQ-FW-365, REQ-FW-371
    fn say_end(&mut self, end: End) {
        let text = match end {
            End::Restored | End::RestoredBut(_) => {
                self.rereads = Some((0, restored(end)));
                return;
            }
            End::Damaged => unreadable(&self.persist.lost()),
            _ => ENDS
                .iter()
                .find(|(e, _)| *e == end)
                .map_or("", |e| e.1)
                .into(),
        };
        self.toast(&text);
    }

    // TRLC-LINKS: REQ-FW-096, REQ-FW-357
    fn reread(&mut self, slot: u16, text: String) {
        if let Some(slot) = (slot..SLOTS).next() {
            // how loud the unit is comes from the player, never from a file, and so do the sounds and makers
            // that the player trusts
            let own = self.settings.clone();
            self.learn(slot);
            let s = &mut self.settings;
            (s.volume, s.is_full) = (own.volume, own.is_full);
            (s.allowed, s.keys, s.held) = (own.allowed, own.keys, own.held);
            // its knob may be another one, or have another range
            self.pedals.let_go_of_volume();
            self.rereads = Some((slot + 1, text));
        } else {
            self.save_trust();
            // the sound goes on when it is the one that was put back
            if !self.plays_stored() {
                self.load_preset(self.settings.last_preset);
            }
            self.own_changes += 1;
            self.toast(&text);
        }
    }

    /// Take over what a slot holds.
    // TRLC-LINKS: REQ-FW-088, REQ-FW-093
    fn learn(&mut self, slot: u16) {
        if slot == SETTINGS {
            self.settings = settings(&mut *self.persist);
            self.songs.clear();
            self.song = None;
        } else if slot < FIRST_SONG {
            let i = slot - FIRST_PRESET;
            let read = match self.preset_at(i) {
                Some(p) => (p.items(), p.name),
                None if self.is_unknown(i) => (Vec::new(), UNKNOWN.into()),
                None => Default::default(),
            };
            (self.used[i as usize], self.names[i as usize]) = read;
        } else if slot < ALLOWED {
            let b = self.persist.load(slot);
            let song = b.and_then(|b| format::decode_song(&b).ok());
            self.songs.extend(song);
        } else {
            self.settings.allowed = allowed(&mut *self.persist);
        }
    }

    /// Read what is stored, and load the last preset.
    // TRLC-LINKS: REQ-FW-088, REQ-FW-093
    pub fn read_store(&mut self) {
        (0..SLOTS).for_each(|s| self.learn(s));
        self.start_over();
        self.load_preset(self.settings.last_preset);
        let settings = self.persist.load(SETTINGS);
        if !self.is_stored() {
            self.toast("The unit cannot use its memory: nothing is stored");
        } else if settings.is_some_and(|b| format::decode_settings(&b).is_err()) {
            self.toast("The settings cannot be read: they start anew");
        }
    }

    /// What is stored has been read. A unit without presets starts as a new one, but offers the backup first
    /// when there is one.
    // TRLC-LINKS: REQ-FW-088, REQ-FW-093, REQ-FW-363
    fn start_over(&mut self) {
        let is_empty = self.names.iter().all(String::is_empty);
        match (is_empty, self.has_backup()) {
            // (presets that cannot be read may be there)
            (true, false) if self.persist.lost().is_empty() => self.write_first(),
            (true, true) => self.open(Page::Restore),
            _ => {}
        }
    }

    /// Whether the last preset plays as it is stored.
    // TRLC-LINKS: REQ-FW-357
    fn plays_stored(&mut self) -> bool {
        let last = self.settings.last_preset;
        last == self.preset_index && self.preset_at(last).as_ref() == Some(&self.preset)
    }

    /// Whether there are no presets but the one of a new unit.
    // TRLC-LINKS: REQ-FW-364
    pub fn is_new(&self) -> bool {
        let first = &self.names[0];
        let others = self.names[1..].iter().all(String::is_empty);
        others && (first.is_empty() || first == FIRST)
    }

    /// Whether the backup is being put back: nothing is stored meanwhile.
    // TRLC-LINKS: REQ-FW-357
    pub fn is_restoring(&self) -> bool {
        self.persist.copying() == Some(true)
    }

    /// Whether a backup is there to be put back.
    // TRLC-LINKS: REQ-FW-357
    pub fn has_backup(&self) -> bool {
        self.persist.backup_presets().is_some()
    }

    /// How many presets there are, and in the backup.
    // TRLC-LINKS: REQ-FW-364
    pub fn presets(&self) -> (usize, Option<u16>) {
        let here = self.names.iter().filter(|n| !n.is_empty()).count();
        (here, self.persist.backup_presets())
    }

    /// Whether a new backup would have less in it than the one that is there.
    // TRLC-LINKS: REQ-FW-364
    pub fn is_backup_better(&self) -> bool {
        let (here, backup) = self.presets();
        backup.is_some_and(|n| self.is_new() || here < n.into())
    }

    /// The content of a new unit: one empty preset and one song.
    // TRLC-LINKS: REQ-FW-088
    fn write_first(&mut self) {
        self.store_preset(0, &Preset::empty(FIRST));
        self.songs = first_songs();
        let songs: Vec<_> = self.songs.iter().map(format::encode_song).collect();
        for (i, song) in (FIRST_SONG..).zip(songs) {
            self.put(i, &song);
        }
    }

    /// Forget all presets, songs and settings.
    // TRLC-LINKS: REQ-FW-097, REQ-FW-357, REQ-FW-372
    pub fn factory_reset(&mut self) {
        if let Some(text) = self.copying().or(self.refusal()) {
            return self.toast(text);
        }
        let mut is_done = true;
        for slot in 0..SLOTS {
            is_done &= self.put(slot, &[]);
            self.learn(slot);
        }
        self.set_full(false);
        self.open_contacts();
        is_done &= self.persist.release();
        self.own_changes += 1;
        if !is_done {
            return self.toast(FAILED);
        }
        self.start_new();
        self.toast("Presets and settings reset");
    }

    /// Start as a new unit does.
    // TRLC-LINKS: REQ-FW-088, REQ-FW-097
    pub fn start_new(&mut self) {
        self.write_first();
        self.load_preset(0);
    }

    // TRLC-LINKS: REQ-FW-093
    // ENGMODEL-LINKS: FLOW-FW-STORE
    pub fn save_settings(&mut self) {
        let b = format::encode_settings(&self.settings);
        if !self.put(SETTINGS, &b) {
            self.not_saved();
        }
        self.out.redraw = true;
    }

    // TRLC-LINKS: REQ-FW-414
    // ENGMODEL-LINKS: FLOW-FW-STORE
    pub fn save_allowed(&mut self) {
        let slots = allowed_slots(&self.settings.allowed);
        if !slots.iter().all(|(slot, b)| self.put(*slot, b)) {
            self.not_saved();
        }
    }

    /// A stored preset, or `None` for a free place.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-001
    pub fn preset_at(&mut self, i: u16) -> Option<Preset> {
        let b = self.persist.load(place(i)?)?;
        format::decode_preset(&b).ok()
    }

    /// Whether something is stored in the place of preset `i` that this program cannot understand: a damaged preset,
    /// or one of another version.
    // TRLC-LINKS: REQ-FW-492
    fn is_unknown(&mut self, i: u16) -> bool {
        let stored = place(i).and_then(|slot| self.persist.load(slot));
        stored.is_some_and(|b| format::decode_preset(&b).is_err())
    }

    /// The presets that use library item `id`: number and name. The one that is being edited counts
    /// too, as [`EDITED`] when it is not stored with the item.
    // TRLC-LINKS: REQ-FW-254
    pub fn presets_using(&self, id: &ItemId) -> Vec<(u16, String)> {
        let using = (0..).zip(&self.used).filter(|(_, u)| u.contains(id));
        let name = |i: u16| (i, self.names[i as usize].clone());
        let mut all: Vec<_> = using.map(|(i, _)| name(i)).collect();
        let stored = all.iter().any(|(i, _)| *i == self.preset_index);
        if !stored && self.preset.items().contains(id) {
            all.push((EDITED, self.preset.name.clone()));
        }
        all
    }

    /// A preset has come from the editor for place `i`. When it is the place of the preset in use, the unit
    /// plays what is stored there now; what the player has changed on the unit and not saved stays, as edited.
    // TRLC-LINKS: REQ-FW-457
    pub fn preset_came(&mut self, i: u16, p: &Preset) {
        if i != self.preset_index {
            return;
        }
        let here = Preset {
            snapshot: self.preset.snapshot,
            ..p.clone()
        };
        let is_same = here == self.preset;
        if self.dirty && !is_same {
            return self.toast("Changed on the computer too: SAVE replaces that");
        }
        if is_same {
            self.dirty = false;
            self.loader.edited = true;
            self.out.redraw = true;
        } else {
            self.load_preset(i);
        }
    }

    /// Store a preset (not loading it).
    // TRLC-LINKS: REQ-FW-012, REQ-FW-091
    pub fn store_preset(&mut self, i: u16, p: &Preset) -> bool {
        let b = format::encode_preset(p);
        let slot = place(i).filter(|_| b.len() <= MAX_DATA);
        let ok = slot.is_some_and(|slot| self.put(slot, &b));
        if ok {
            self.names[i as usize] = p.name.clone();
            self.used[i as usize] = p.items();
            self.out.redraw = true;
        }
        ok
    }

    /// The preset in use is the one that comes up after power-off.
    // TRLC-LINKS: REQ-FW-458
    pub(super) fn keep_number(&mut self) {
        if self.settings.last_preset != self.preset_index {
            self.settings.last_preset = self.preset_index;
            self.save_settings();
        }
    }

    /// Free the place of a preset.
    // TRLC-LINKS: REQ-FW-012
    pub fn delete_preset(&mut self, i: u16) -> bool {
        let ok = place(i).is_some_and(|slot| self.put(slot, &[]));
        if ok {
            self.names[i as usize].clear();
            self.used[i as usize].clear();
            self.dirty |= i == self.preset_index;
            self.out.redraw = true;
        }
        ok
    }

    // TRLC-LINKS: REQ-FW-091, REQ-FW-090, REQ-FW-094
    // ENGMODEL-LINKS: TR-PRESET-SAVE, TR-PRESET-SAVE-CLEAN, EVT-PRESET-SAVE, FLOW-FW-STORE
    // ENGMODEL-LINKS: TR-PRESET-SAVE-FAILED, TR-PRESET-SAVE-FAILED-CLEAN, EVT-PRESET-SAVE-FAILED
    pub fn save_preset(&mut self, to: u16) {
        if self.is_unknown(to) && self.asked.replace(to) != Some(to) {
            return self.toast(ASK);
        }
        self.asked = None;
        let p = self.preset.clone();
        if !self.store_preset(to, &p) {
            return match fits(&p) {
                true => self.not_saved(),
                false => self.toast(TOO_LARGE),
            };
        }
        self.own_changes += 1;
        self.preset_index = to;
        self.keep_number();
        self.dirty = false;
        self.loader.edited = true;
        self.toast(&format!("Saved to {:03}", to + 1));
    }

    // TRLC-LINKS: REQ-FW-094, REQ-FW-357, REQ-FW-373
    fn not_saved(&mut self) {
        self.toast(self.refusal().unwrap_or(FAILED));
    }
}
