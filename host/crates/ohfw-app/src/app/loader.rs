// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Loading presets, also ahead of time, and the work that needs the library's files.
use super::{nav::Page, store, tools::Seq, App};
use crate::engine::{plan, resources::Port, Source, Split};
use crate::files::{FileError, Files};
use crate::library::{self, Library, Open, Scan, Shelf, Use};
use crate::module::Item;
use crate::preset::{At, Block, ItemId, Preset};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

/// The name of a preset that has none of its own.
pub(super) const NEW_PRESET: &str = "New Preset";
/// So long after the last turn an item of a list is loaded, in µs.
const ITEM_REST_US: u64 = 400_000;
/// A guess has to stand this long before it is loaded, in µs: the player may still be turning.
const REST_US: u64 = 150_000;
/// Loading is shown when it takes longer than this, in µs.
const NOTICE_US: u64 = 250_000;

/// A DSP that takes nothing for this long while a preset loads will not get its data, in µs.
const STUCK_US: u64 = 2_000_000;

/// Work that needs files, done in the background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Job {
    /// Put this module at `at`: a new block, or in the place of the one that is there.
    Place {
        id: ItemId,
        at: At,
        replace: bool,
    },
    Delete(ItemId),
    /// Read the presets this module brings along.
    Presets(ItemId),
}

/// The preset to load ahead.
#[derive(Clone, Debug)]
struct Guess {
    preset: u16,
    since: u64,
    state: Ahead,
}

#[derive(Clone, Debug)]
enum Ahead {
    /// The player may still be turning.
    Waiting,
    /// Its modules are being opened.
    Opening(Box<Preset>),
    Done,
}

/// What a preset takes of each DSP, and what is wrong with it in words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Estimate {
    pub permille: [u16; 2],
    pub problems: Vec<String>,
}

/// A preset in use, with what belongs to it for the player.
#[derive(Clone, Debug)]
pub struct InUse {
    number: u16,
    preset: Preset,
    is_edited: bool,
    /// The tempo, which a tap or a song may have given.
    bpm: f32,
    seq: Seq,
    /// The controllers that the footswitches have turned on.
    cc_on: u16,
}

#[derive(Debug)]
pub struct Loader {
    pub jobs: VecDeque<Job>,
    /// The preset has changed in a way that the DSPs have to load.
    stale: bool,
    /// The player turns through a list of items: the chosen one is loaded at this time.
    rest: Option<u64>,
    /// How the last load ended.
    result: Result<(), String>,
    /// What played last.
    good: Option<InUse>,
    /// What plays while the preset waits for its data.
    plays: Option<InUse>,
    /// The preset that plays has been edited since `good` was noted.
    pub edited: bool,
    /// The preset has more in it than can be stored.
    is_large: bool,
    /// Messages sent to the DSPs, and when the last one went.
    progress: (u32, u64),
    /// What played before that.
    before: Option<InUse>,
    /// The tempo of the preset that waits: it begins with the preset.
    tempo: Option<f32>,
    guess: Option<Guess>,
    /// The direction the player last moved in the list of presets.
    pub back: bool,
    since: Option<u64>,
    /// When the preset that loads was asked for, and which DSPs play it.
    asked: Option<(u64, [bool; 2])>,
}

impl Default for Loader {
    // TRLC-LINKS: REQ-FW-255
    fn default() -> Self {
        Loader {
            jobs: VecDeque::new(),
            stale: false,
            rest: None,
            result: Ok(()),
            good: None,
            plays: None,
            edited: false,
            is_large: false,
            progress: (0, 0),
            before: None,
            tempo: None,
            guess: None,
            back: false,
            since: None,
            asked: None,
        }
    }
}

impl Loader {
    /// The preset that the DSPs have, when the last one `is_held` until its data is there.
    // TRLC-LINKS: REQ-FW-338
    pub fn in_dsps(&self, is_held: bool) -> Option<&Preset> {
        let p = if is_held { &self.plays } else { &self.good };
        p.as_ref().map(|u| &u.preset)
    }
}

/// The modules of a preset that are opened: also while the preset plays without them, because the
/// screen shows them.
// TRLC-LINKS: REQ-FW-255, REQ-FW-256
fn modules<'a>(p: &'a Preset, app: &'a App) -> impl Iterator<Item = &'a ItemId> {
    let ids = p.blocks().map(|(_, b)| &b.module.id);
    ids.filter(|id| app.library.usable(id, &app.settings) == Use::Ready)
}

/// Where a preset gets its sounds from: nowhere when it `is_off`.
// TRLC-LINKS: REQ-FW-338
fn source<'a>(is_off: bool, shelf: &'a Shelf, library: &'a Library) -> Source<'a> {
    let shelf = if is_off { &library::EMPTY } else { shelf };
    Source { shelf, library }
}

impl App {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-090
    // ENGMODEL-LINKS: TR-PRESET-LOAD, TR-PRESET-LOAD-EDITED, EVT-PRESET-SELECT, STATE-PRESET-CLEAN, FLOW-FW-PRESET-LOAD
    pub fn load_preset(&mut self, i: u16) {
        let i = i.min(store::PRESETS - 1);
        let by = (i + store::PRESETS - self.preset_index) % store::PRESETS;
        self.loader.back = by > store::PRESETS / 2;
        let p = self.preset_at(i);
        self.note_edits();
        self.preset = p.unwrap_or_else(|| Preset::empty(NEW_PRESET));
        self.preset_index = i;
        self.dirty = false;
        self.new_preset();
        self.keep_number();
    }

    /// The player's place in the preset starts anew, and the DSPs have to load it.
    // TRLC-LINKS: REQ-FW-001
    fn new_preset(&mut self) {
        self.forget_refused(None);
        self.foot.cc_on = 0;
        // the graph before may play on
        (0..self.nav.held.len()).for_each(|k| self.release_control(k));
        self.nav.sel = self.first_part();
        self.nav.page_no = 0;
        self.seq = Default::default();
        self.engine.shown = 0;
        self.all_notes_off();
        self.reload();
        self.set_tempo(self.preset.tempo);
    }

    /// Play `p` in the place of the preset in use, as an edit of it.
    // TRLC-LINKS: REQ-FW-012
    pub fn use_preset(&mut self, p: Preset) {
        self.note_edits();
        self.preset = p;
        self.edited();
        self.new_preset();
    }

    /// The DSPs have to load the preset again.
    // TRLC-LINKS: REQ-FW-010
    pub fn reload(&mut self) {
        self.try_dsps_again();
        self.loader.asked = Some((self.now, [false; 2]));
        self.await_graph();
        self.loader.rest = None;
        self.changed();
    }

    /// Load the preset when the player has not turned on for a moment.
    // TRLC-LINKS: REQ-FW-306
    pub fn reload_at_rest(&mut self) {
        self.loader.rest = Some(self.now + ITEM_REST_US);
        self.changed();
    }
    // TRLC-LINKS: REQ-FW-306
    pub fn is_turning(&self) -> bool {
        self.loader.rest.is_some()
    }

    /// DSP `dsp` plays its new graph. With both, the time since the player asked is known.
    // TRLC-LINKS: REQ-FW-269, REQ-FW-405
    pub fn graph_live(&mut self, dsp: usize) {
        self.source_gone(dsp);
        if !self.engine.has_changed(dsp) {
            return; // a newer graph is on its way, or the DSP refused this one
        }
        self.link_sender(dsp, true);
        self.changed();
        self.guard_is_new(dsp);
        self.readings.stops.is_taken(dsp);
        let Some((at, plays)) = &mut self.loader.asked else {
            return;
        };
        plays[dsp] = true;
        if *plays == [true; 2] {
            self.readings.load_time = Some(self.now - *at);
            self.loader.asked = None;
            self.both_play();
        }
    }

    /// Whether loading takes long enough to be shown.
    // TRLC-LINKS: REQ-FW-269
    pub fn shows_loading(&self) -> bool {
        let since = self.loader.since;
        since.is_some_and(|t| self.now >= t + NOTICE_US)
    }

    /// The background work of one pass of the main loop.
    // TRLC-LINKS: REQ-FW-250, REQ-FW-260, REQ-FW-264, REQ-FW-306
    pub fn service(&mut self, files: &mut impl Files) {
        self.service_storage();
        self.scan(files);
        if let Some(j) = self.loader.jobs.pop_front() {
            self.note_edits();
            self.run(j, files);
        }
        if self.loader.rest.is_some_and(|t| self.now >= t) {
            self.reload();
        }
        if self.loader.stale {
            self.load_step(files);
        } else if !self.is_turning() {
            self.note_edits();
            self.load_ahead(files);
        }
        self.begin_tempo();
        self.time_loading();
        self.watch_loading();
    }

    /// How the last load of a preset ended; nothing while one is under way.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-263
    pub fn loaded(&self) -> Option<Result<(), String>> {
        (!self.loader.stale).then(|| self.loader.result.clone())
    }

    /// Open one module of the preset; when all are open, load it.
    // TRLC-LINKS: REQ-FW-255, REQ-FW-263
    fn load_step(&mut self, files: &mut impl Files) {
        if self.open_one(None, files) {
            return;
        }
        self.loader.stale = false;
        self.engine.awaits = false;
        self.loader.result = self.apply();
        if let Err(e) = self.loader.result.clone() {
            self.toast(&e);
        }
    }

    // TRLC-LINKS: REQ-FW-269
    fn time_loading(&mut self) {
        let shown = self.shows_loading();
        let since = self.loader.since.unwrap_or(self.now);
        self.loader.since = self.engine.is_loading().then_some(since);
        if self.shows_loading() != shown {
            self.out.redraw = true;
        }
    }

    /// A preset that cannot be loaded gives way to this one with all its edits.
    // TRLC-LINKS: REQ-FW-263
    fn note_edits(&mut self) {
        if self.loader.stale || self.is_turning() {
            return;
        }
        let is_edited = core::mem::take(&mut self.loader.edited);
        if is_edited {
            self.watch_size();
        }
        let good = self.loader.good.take().filter(|_| !is_edited);
        let mut good = good.unwrap_or_else(|| self.in_use());
        good.number = self.preset_index;
        good.is_edited = self.dirty;
        good.preset.snapshot = self.preset.snapshot;
        (good.bpm, good.seq) = (self.tempo(), self.seq);
        good.cc_on = self.foot.cc_on;
        self.loader.good = Some(good);
    }
    /// Tell the player as soon as a change makes the preset too large to be stored, not at SAVE.
    // TRLC-LINKS: REQ-FW-456
    fn watch_size(&mut self) {
        let is_large = !store::fits(&self.preset);
        if is_large && !core::mem::replace(&mut self.loader.is_large, is_large) {
            self.toast(store::TOO_LARGE);
        }
        self.loader.is_large = is_large;
    }
    /// The preset as it is now.
    // TRLC-LINKS: REQ-FW-453
    fn in_use(&self) -> InUse {
        InUse {
            number: self.preset_index,
            preset: self.preset.clone(),
            is_edited: self.dirty,
            bpm: self.tempo(),
            seq: self.seq,
            cc_on: self.foot.cc_on,
        }
    }

    /// The DSPs are to get another graph, which has all of the preset in it. Until then what plays stays
    /// as it is, or a preset that is refused would leave its traces there.
    // TRLC-LINKS: REQ-FW-453
    fn await_graph(&mut self) {
        self.loader.stale = true;
        self.engine.awaits = true;
    }

    /// Whether the preset that is shown does not play yet.
    // TRLC-LINKS: REQ-FW-453
    fn is_waiting(&self) -> bool {
        self.loader.stale || self.engine.is_held()
    }
    /// The tempo of the preset that is shown.
    // TRLC-LINKS: REQ-FW-453, REQ-FW-072
    pub fn tempo(&self) -> f32 {
        self.loader.tempo.unwrap_or(self.time.bpm)
    }
    /// Set the tempo with the preset that is shown, at once when it plays.
    // TRLC-LINKS: REQ-FW-453, REQ-FW-072
    pub(super) fn set_tempo_with_preset(&mut self, bpm: f32) {
        self.loader.tempo = Some(bpm);
        self.begin_tempo();
    }
    // TRLC-LINKS: REQ-FW-453, REQ-FW-072
    fn begin_tempo(&mut self) {
        if !self.is_waiting() {
            let bpm = self.loader.tempo.take();
            let bpm = bpm.filter(|_| !self.time.clock_in.leads(self.now));
            bpm.into_iter().for_each(|b| self.play_at(b));
        }
    }

    /// When a DSP does not get the data of the preset, what plays goes on. While a DSP sets up a
    /// graph nothing plays that could go on: [`App::has_failed`] watches it then.
    // TRLC-LINKS: REQ-FW-284, REQ-FW-336
    fn watch_loading(&mut self) {
        let sent = self.engine.sent_count();
        let (before, at) = self.loader.progress;
        let settles = self.engine.ports.iter().any(Port::is_settling);
        if sent != before || settles || !self.engine.is_loading() {
            self.loader.progress = (sent, self.now);
        } else if self.now >= at + STUCK_US {
            self.loader.progress.1 = self.now;
            self.give_up("The preset could not be loaded");
        }
    }

    /// Go on with what plays while the preset waits for data that a DSP does not get.
    // TRLC-LINKS: REQ-FW-284, REQ-FW-279
    pub fn give_up(&mut self, why: &str) {
        if self.engine.abandon() {
            if let Some(p) = self.loader.plays.take() {
                self.loader.good = Some(p.clone());
                self.go_back(p);
            }
            self.restore_tools();
            self.changed();
        }
        self.loader.asked = None;
        self.loader.result = Err(why.into());
        self.toast(why);
    }

    /// One step of the library's scan. The preset is loaded again when the last of its modules
    /// has been found, or at the end when some are missing. A preset on its way to the DSPs goes
    /// first: each step takes longer than a pass of the main loop should. The space of a deleted file does
    /// not wait for it, or DSPs that do not answer would keep the drive from the computer.
    // TRLC-LINKS: REQ-FW-250, REQ-FW-256, REQ-FW-296
    fn scan(&mut self, files: &mut impl Files) {
        if self.engine.is_loading() && self.library.freed().is_some() {
            return;
        }
        let found = self.library.scan(files);
        if matches!(found, Scan::Idle | Scan::Busy) {
            return;
        }
        if found == Scan::Failed {
            self.toast("The library cannot be read: check the drive with a computer");
        }
        self.out.redraw = true;
        if self.completes(&found) {
            self.await_graph();
        }
    }

    /// Whether the preset is to be loaded again after this step of the scan.
    // TRLC-LINKS: REQ-FW-250, REQ-FW-256
    fn completes(&self, found: &Scan) -> bool {
        let ids: Vec<&ItemId> = self.preset.blocks().map(|(_, b)| &b.module.id).collect();
        let whole = ids.iter().all(|id| self.library.get(id).is_some());
        match found {
            Scan::Found(id) => whole && ids.contains(&id),
            Scan::Done => !whole,
            _ => false,
        }
    }

    // TRLC-LINKS: REQ-FW-254, REQ-FW-414, REQ-FW-274
    fn run(&mut self, j: Job, files: &mut impl Files) {
        match j {
            Job::Place { id, at, replace } => self.place((id, at, replace), files),
            Job::Delete(id) => self.delete(&id, files),
            Job::Presets(id) => self.read_sound_presets(&id, files),
        }
    }

    // TRLC-LINKS: REQ-FW-274, REQ-FW-255
    fn place(&mut self, (id, at, replace): (ItemId, At, bool), files: &mut impl Files) {
        let open = self.library.get(&id).and_then(|i| Open::read(i, files));
        let Some(open) = open else {
            return self.toast("This sound cannot be read");
        };
        self.nav.added = Some(id);
        let block = open.block();
        let done = if replace {
            self.replace(at, block)
        } else {
            self.preset.insert(at, block)
        };
        if !done {
            return self.toast("No room for another sound here");
        }
        self.assign_free(at);
        self.nav.sel = at;
        self.nav.page_no = 0;
        self.edited();
        self.reload();
    }

    /// Another module in the place of a block. Controls of the same number keep their value when
    /// it is another version of the same module.
    // TRLC-LINKS: REQ-FW-256, REQ-FW-274
    fn replace(&mut self, at: At, mut new: Block) -> bool {
        let Some(old) = self.preset.block(at) else {
            return false;
        };
        if old.module.name == new.module.name {
            let n = old.values.len().min(new.values.len());
            new.values[..n].copy_from_slice(&old.values[..n]);
            new.data = old.data.clone();
            new.stereo = old.stereo;
        } else {
            self.preset.forget_values(at);
        }
        new.on = true;
        self.preset.block_mut(at).map(|b| *b = new).is_some()
    }

    // TRLC-LINKS: REQ-FW-254
    fn delete(&mut self, id: &ItemId, files: &mut impl Files) {
        let title = self.library.get(id).map(|i| i.title.clone());
        if self.delete_item(id, files).is_err() {
            return self.toast("Delete failed");
        }
        self.toast(&alloc::format!("Deleted {}", title.unwrap_or_default()));
    }

    /// Delete an item of the library; its page closes.
    // TRLC-LINKS: REQ-FW-254
    pub fn delete_item(&mut self, id: &ItemId, files: &mut impl Files) -> Result<(), FileError> {
        self.library.delete(id, files)?;
        if self.settings.allowed.contains(id) {
            self.settings.allowed.retain(|a| a != id);
            self.save_allowed();
        }
        if matches!(self.nav.page, Page::Item | Page::Confirm | Page::Allow) {
            self.nav.open(Page::Library);
        }
        self.reload();
        Ok(())
    }

    /// Open one module that preset `p` needs onto `shelf`; false when all are.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-255
    pub fn open_for(&self, (p, shelf): (&Preset, &mut Shelf), files: &mut impl Files) -> bool {
        shelf.open_one(modules(p, self), (&self.library, files))
    }

    /// What preset `p`, whose modules are on `shelf`, takes of the DSPs, and what keeps sounds
    /// of it from playing. Its values are completed.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-256, REQ-FW-263
    pub fn estimate(&self, p: &mut Preset, shelf: &Shelf) -> Estimate {
        shelf.complete(p);
        let mut problems = self.problems(p);
        let src = source(self.is_off(p), shelf, &self.library);
        let split = plan(p, src).unwrap_or_else(|e| {
            problems.push(e);
            Split::default()
        });
        Estimate {
            permille: split.permille(),
            problems,
        }
    }

    /// The same for the preset that plays.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-256
    pub fn playing(&self) -> Estimate {
        Estimate {
            permille: self.engine.now.split.permille(),
            problems: self.problems(&self.preset),
        }
    }

    /// The sounds of a preset that do not play, each once, and whether it can be stored.
    // TRLC-LINKS: REQ-FW-256
    fn problems(&self, p: &Preset) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in p.blocks().map(|(_, b)| &b.module) {
            let why = self.use_in(p, &m.id);
            let text = alloc::format!("{}: {}", m.name, why.text());
            if why != Use::Ready && !out.contains(&text) {
                out.push(text);
            }
        }
        if !store::fits(p) {
            out.push(store::TOO_LARGE.into());
        }
        out
    }

    /// Load the preset, whose modules are open, into the DSPs. When it cannot play, what played
    /// last comes back and goes on, and the reason is returned.
    // TRLC-LINKS: REQ-FW-260, REQ-FW-263, REQ-FW-376
    fn apply(&mut self) -> Result<(), String> {
        self.loader.guess = None;
        // a module that was deleted or held back since it was opened may not play
        let (library, settings) = (&self.library, &self.settings);
        let refused = self.refused_sounds().to_vec();
        let plays =
            |id: &ItemId| !refused.contains(id) && library.usable(id, settings) == Use::Ready;
        self.shelf.keep(plays);
        self.shelf.complete(&mut self.preset);
        let src = source(self.is_off(&self.preset), &self.shelf, &self.library);
        let waited = self.engine.is_held();
        let r = self.engine.load(&self.preset, src);
        if !waited {
            self.loader.plays = self.loader.good.clone();
        }
        match (&r, self.loader.good.take()) {
            (Err(_), Some(old)) => {
                self.go_back(old);
                self.restore_tools();
            }
            (Err(_), None) => self.preset = Preset::empty(NEW_PRESET),
            (Ok(()), old) => {
                let other = old.filter(|o| o.preset.items() != self.preset.items());
                self.loader.before = other.or(self.loader.before.take());
                // what the DSPs said of the graph before is not true of the sounds in its places
                self.readings.faults.clear();
                self.readings.meters.clear();
                self.readings.looper = (0.0, 0.0);
                self.restore_tools();
            }
        }
        self.loader.good = Some(self.in_use());
        self.loader.edited = false;
        self.watch_size();
        let used: Vec<ItemId> = modules(&self.preset, self).copied().collect();
        self.shelf.keep(|id| used.contains(id));
        self.changed();
        r
    }

    /// The preset `old` is in use again, as it was.
    // TRLC-LINKS: REQ-FW-263, REQ-FW-279
    fn go_back(&mut self, old: InUse) {
        (self.preset_index, self.preset, self.dirty) = (old.number, old.preset, old.is_edited);
        (self.seq, self.foot.cc_on) = (old.seq, old.cc_on);
        self.engine.shown = old.seq.pattern as usize;
        self.loader.tempo = Some(old.bpm);
        self.send_strips();
        if self.sel_block().is_none() {
            self.nav.sel = self.first_part();
        }
        self.keep_number();
    }

    /// A DSP refused its part of a sound that has the whole unit: what played before it is
    /// loaded again.
    // TRLC-LINKS: REQ-FW-279
    pub fn undo_load(&mut self) {
        self.reload();
        let old = self.loader.before.take();
        self.loader.good = None;
        let empty = InUse {
            preset: Preset::empty(NEW_PRESET),
            is_edited: false,
            ..self.in_use()
        };
        self.go_back(old.unwrap_or(empty));
    }

    /// Open one module of the preset, or of `next`; false when all are open.
    // TRLC-LINKS: REQ-FW-255, REQ-FW-264
    fn open_one(&mut self, next: Option<&Preset>, files: &mut impl Files) -> bool {
        let mut shelf = core::mem::take(&mut self.shelf);
        let ids = modules(next.unwrap_or(&self.preset), self);
        let more = shelf.open_one(ids, (&self.library, files));
        self.shelf = shelf;
        more
    }

    /// The preset that comes next: the one selected in the list, the next step of the song, or
    /// the next in the direction the player last moved.
    // TRLC-LINKS: REQ-FW-264
    fn next_preset(&self) -> u16 {
        let listed = self.nav.list as u16;
        if self.nav.page == Page::Presets && listed != self.preset_index {
            return listed;
        }
        if let Some((s, step)) = self.song {
            let step = self.songs.get(s).and_then(|s| s.steps.get(step + 1));
            return step.map_or(self.preset_index, |s| s.preset);
        }
        let by = if self.loader.back {
            store::PRESETS - 1
        } else {
            1
        };
        (self.preset_index + by) % store::PRESETS
    }

    /// While nothing else is to be done, load what the next preset needs.
    // TRLC-LINKS: REQ-FW-264
    fn load_ahead(&mut self, files: &mut impl Files) {
        let preset = self.next_preset();
        let guess = self.loader.guess.take().filter(|g| g.preset == preset);
        let mut g = guess.unwrap_or(Guess {
            preset,
            since: self.now,
            state: Ahead::Waiting,
        });
        let rests = self.now >= g.since + REST_US && !self.library.is_scanning();
        if rests && !self.engine.is_loading() {
            g.state = self.ahead_step((preset, g.state), files);
        }
        self.loader.guess = Some(g);
    }

    /// One step of loading a preset ahead.
    // TRLC-LINKS: REQ-FW-264
    fn ahead_step(&mut self, (preset, state): (u16, Ahead), files: &mut impl Files) -> Ahead {
        match state {
            Ahead::Waiting => match self.preset_at(preset) {
                Some(p) => Ahead::Opening(Box::new(p)),
                None => Ahead::Done,
            },
            Ahead::Opening(p) if self.open_one(Some(&p), files) => Ahead::Opening(p),
            Ahead::Opening(mut p) => {
                self.shelf.complete(&mut p);
                let src = source(self.is_off(&p), &self.shelf, &self.library);
                self.engine.load_ahead(&p, src);
                Ahead::Done
            }
            Ahead::Done => Ahead::Done,
        }
    }

    /// The library is read again (the drive is back).
    // TRLC-LINKS: REQ-FW-250, REQ-FW-085
    pub fn rescan(&mut self) {
        self.library.rescan();
        self.out.redraw = true;
    }

    /// The number of an item of the library in [`Self::item`].
    // TRLC-LINKS: REQ-FW-250
    pub fn number(&self, id: &ItemId) -> usize {
        let at = self.library.items().iter().position(|i| i.id == *id);
        at.unwrap_or(usize::MAX)
    }

    /// The items of the library that a list shows, in its order.
    // TRLC-LINKS: REQ-FW-250
    pub fn item(&self, n: usize) -> Option<&Item> {
        self.library.items().get(n)
    }
}

/// What the tests see of a load ahead.
#[cfg(test)]
impl Loader {
    // TRLC-LINKS: REQ-FW-264
    pub fn guessed(&self) -> Option<(u16, bool)> {
        let g = self.guess.as_ref();
        g.map(|g| (g.preset, matches!(g.state, Ahead::Done)))
    }
}

/// Titles for a sentence: "A, B and 3 more".
// TRLC-LINKS: REQ-FW-254
pub fn listed(names: &[(u16, String)]) -> String {
    let first: Vec<&str> = names.iter().take(2).map(|n| n.1.as_str()).collect();
    let more = names.len().saturating_sub(2);
    let mut s = first.join(", ");
    if more > 0 {
        s += &alloc::format!(" and {more} more");
    }
    s
}
