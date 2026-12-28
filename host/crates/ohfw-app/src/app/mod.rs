// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The application: inputs in (switches, encoders, pedals, MIDI, reports of the DSPs, time),
//! effects out ([`Out`], and messages that wait in [`Engine`]). Behaviour is documented in
//! `docs/host-ui.md`.
//!
//! Inputs change the state only. What needs the library's files is done in [`App::service`], a
//! little in each pass of the main loop.
mod chain;
mod failing;
mod foot;
mod growth;
mod guard;
mod input;
mod keys;
mod leds;
mod link;
mod loader;
mod loudness;
pub mod nav;
mod pages;
pub mod panel;
pub mod pedals;
mod pitch;
mod reports;
mod stops;
pub mod store;
#[cfg(test)]
mod tests;
mod tools;
pub mod trust;
pub mod volume;

pub use chain::MONO_NOTE;
pub use foot::{FsMode, FS_CYCLE};
pub use leds::{Led, IN_TUNE};
pub use loader::Estimate;
pub use nav::{Page, Row};
pub use pitch::{nearest, Shown};
pub use store::{NoStore, Persist, RamPersist, EDITED, PRESETS};

use crate::engine::Engine;
use crate::format::Settings;
use crate::library::{Library, Shelf};
use crate::midi::Msg;
use crate::preset::{ItemId, Preset, Song};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

/// Requests to the system layer (the main loop of the M4).
#[derive(Clone, Debug, PartialEq)]
pub enum Sys {
    /// Give the drive to the computer (true) or take it back.
    Drive(bool),
    Brightness(u8),
    /// EXT AMP contacts closed: bit 0 tip, bit 1 ring (spec 10 §4).
    ExtAmp(u8),
}

/// Where a MIDI message goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    Din,
    Usb,
    Both,
}

/// Effects of the last inputs, drained by the caller.
#[derive(Default, Debug)]
pub struct Out {
    pub midi: Vec<(Dest, Msg)>,
    pub sys: Vec<Sys>,
    pub redraw: bool,
}

/// How long a message stays on the screen, in µs.
const MESSAGE_US: u64 = 2_500_000;

#[derive(Debug)]
pub struct App {
    pub now: u64,
    pub settings: Settings,
    pub preset: Preset,
    pub preset_index: u16,
    /// The preset differs from what is stored.
    pub dirty: bool,
    /// Names of the stored presets, empty for a free place.
    pub names: Vec<String>,
    /// The library items each stored preset uses.
    used: Vec<Vec<ItemId>>,
    pub songs: Vec<Song>,
    /// Active song and step.
    pub song: Option<(usize, usize)>,
    pub engine: Engine,
    pub library: Library,
    pub shelf: Shelf,
    pub nav: nav::Nav,
    pub foot: foot::Foot,
    pub keys: keys::KeysState,
    source: keys::SourceNotes,
    pub time: tools::Time,
    pub seq: tools::Seq,
    pub readings: reports::Readings,
    /// Position of the unit's pedal and of the one in a jack, 0..1; `None` until it has been read.
    pub pedal: [Option<f32>; 2],
    pub pedals: pedals::Pedals,
    pub outputs: volume::Outputs,
    /// The message on the screen and when it goes.
    pub message: Option<(String, u64)>,
    /// The computer has the drive.
    pub drive_mode: bool,
    pub out: Out,
    loader: loader::Loader,
    persist: Box<dyn Persist>,
    /// Queued storage writes are failing.
    storage_failing: bool,
    /// The slot that is read next, when the store has other content now, and what to say at the end.
    rereads: Option<(u16, String)>,
    /// The place of a preset that cannot be read, when the player has been asked whether to write over it.
    asked: Option<u16>,
    /// Counts the changes of presets that nobody asked for over USB.
    own_changes: u32,
}

impl App {
    /// Start: settings, preset names, songs and the last preset from `persist`; a store without
    /// presets gets the first ones.
    // TRLC-LINKS: REQ-FW-088, REQ-FW-093
    pub fn new(mut persist: Box<dyn Persist>, now: u64) -> Self {
        let settings = store::settings(&mut *persist);
        let mut app = App {
            now,
            settings,
            preset: Preset::empty(""),
            preset_index: 0,
            dirty: false,
            names: alloc::vec![String::new(); PRESETS as usize],
            used: alloc::vec![Vec::new(); PRESETS as usize],
            songs: Vec::new(),
            song: None,
            engine: Engine::default(),
            library: Library::default(),
            shelf: Shelf::default(),
            nav: nav::Nav::default(),
            foot: foot::Foot::default(),
            keys: keys::KeysState::default(),
            source: keys::SourceNotes::default(),
            time: tools::Time::default(),
            seq: tools::Seq::default(),
            readings: reports::Readings::default(),
            pedal: [None; 2],
            pedals: pedals::Pedals::default(),
            outputs: volume::Outputs::default(),
            message: None,
            drive_mode: false,
            out: Out::default(),
            loader: loader::Loader::default(),
            persist,
            storage_failing: false,
            rereads: None,
            asked: None,
            own_changes: 0,
        };
        app.engine.is_full = app.settings.is_full;
        app.read_store();
        app
    }

    /// A number that differs after every change of the library, and of the presets on the unit itself.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-250
    pub fn changes(&self) -> u32 {
        self.library.changes().wrapping_add(self.own_changes)
    }

    /// Show a short message.
    // TRLC-LINKS: REQ-FW-259
    pub fn toast(&mut self, s: &str) {
        self.message = Some((s.into(), self.now + MESSAGE_US));
        self.out.redraw = true;
    }

    /// Advance time: MIDI clock out, the end of a message.
    // TRLC-LINKS: REQ-FW-077, REQ-FW-259
    pub fn tick(&mut self, now: u64) {
        self.now = now;
        self.send_clock();
        self.engine.tick(now);
        self.watch_guard();
        self.keep_volume();
        self.watch_tuner();
        if self.message.as_ref().is_some_and(|(_, end)| now >= *end) {
            self.message = None;
            self.out.redraw = true;
        }
    }

    // TRLC-LINKS: REQ-FW-259, REQ-FW-064
    fn changed(&mut self) {
        self.out.redraw = true;
    }

    /// The preset is no longer what is stored.
    // TRLC-LINKS: REQ-FW-090
    // ENGMODEL-LINKS: TR-PRESET-EDIT, TR-PRESET-EDIT-MORE, EVT-PARAM-CHANGE, STATE-PRESET-EDITED
    fn edited(&mut self) {
        self.dirty = true;
        self.loader.edited = true;
        self.changed();
    }

    /// Drain the effects.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-078, REQ-FW-259
    pub fn take_out(&mut self) -> Out {
        let mut out = core::mem::take(&mut self.out);
        if self.library.freed().is_none() {
            // the drive stays here until the space of a deleted file is free
            let waits = |s: &Sys| matches!(s, Sys::Drive(true));
            let (later, now) = out.sys.into_iter().partition(waits);
            self.out.sys = later;
            out.sys = now;
        }
        out
    }
}
