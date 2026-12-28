// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! How loud the unit is. Two things make it so: the volume, which the player sets, and the level of the
//! outputs, which a DSP holds 42 dB low until the player switches full level on. A preset, MIDI and a
//! computer change neither.
use super::nav::Page;
use super::App;
use crate::format::settings::{FIRST_VOLUME, LOWEST_VOLUME};

/// Below so many dB the title bar tells the volume.
const LOW: i8 = -20;
/// The time from the volume of a new level to the start of the DSPs with this level, in µs: the ramp of
/// the volume and the way to the DSP.
const TOLD_US: u64 = 100_000;

/// Why there is no full level, for the player.
const LOCKED: &str = "Full level is locked: a known fault can make a loud crackle";

/// The level of the outputs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outputs {
    /// DSP 2 has said that it holds them low.
    is_held_low: bool,
    /// When the player changed the level: the DSPs are started with it soon after.
    changed: Option<u64>,
}

impl App {
    /// The volume in dB. What has never been set is 0 dB while the outputs are held low, else that of a
    /// first start; and outputs that are not low although they should be get no more than that either.
    // TRLC-LINKS: REQ-FW-393
    pub fn volume(&self) -> i8 {
        let is_low = self.outputs.is_held_low;
        let first = if is_low { 0 } else { FIRST_VOLUME };
        let db = self.settings.volume.unwrap_or(first);
        match is_low || self.settings.is_full {
            true => db,
            false => db.min(FIRST_VOLUME),
        }
    }

    /// DSP 2 says at its start what it does with the outputs.
    // TRLC-LINKS: REQ-FW-393, REQ-FW-395
    pub(crate) fn outputs_are(&mut self, is_held_low: bool) {
        self.outputs.is_held_low = is_held_low;
        self.engine.set_volume(self.volume());
    }

    // TRLC-LINKS: REQ-FW-394
    pub(super) fn set_volume(&mut self, db: i8) {
        let db = db.clamp(LOWEST_VOLUME, 0);
        if self.settings.volume != Some(db) {
            self.settings.volume = Some(db);
            self.engine.set_volume(self.volume());
            self.changed();
        }
    }
    /// The menu sets it. The knob, which may stand far above, has to take hold of it again.
    // TRLC-LINKS: REQ-FW-394
    pub(crate) fn turn_volume(&mut self, (_, d): (usize, i32)) {
        let db = i32::from(self.volume()) + d;
        self.pedals.let_go_of_volume();
        self.set_volume(db.clamp(LOWEST_VOLUME.into(), 0) as i8);
        self.save_settings();
    }

    /// Why the unit is so quiet that a player may take it for broken.
    // TRLC-LINKS: REQ-FW-395
    pub fn is_quiet(&self) -> Option<Quiet> {
        let db = self.volume();
        if db < LOW {
            return Some(Quiet::Volume(db));
        }
        self.outputs.is_held_low.then_some(Quiet::HeldLow)
    }

    /// The player wants full level: a question first, or why it is not there.
    // TRLC-LINKS: REQ-FW-396, REQ-FW-496
    pub(super) fn ask_full(&mut self) {
        if self.engine.is_full_level_locked() {
            return self.toast(LOCKED);
        }
        self.open(Page::FullLevel);
    }

    /// Full level at the outputs, or the low one again. First the volume goes down, then the DSPs start anew:
    /// they take the level at a start only.
    // TRLC-LINKS: REQ-FW-396
    pub(super) fn set_full(&mut self, is_full: bool) {
        if is_full && self.engine.is_full_level_locked() {
            return self.toast(LOCKED);
        }
        if is_full {
            self.settings.volume = Some(self.volume().min(FIRST_VOLUME));
            self.pedals.let_go_of_volume();
        }
        (self.settings.is_full, self.engine.is_full) = (is_full, is_full);
        self.engine.set_volume(self.volume());
        self.outputs.changed = Some(self.now);
        self.save_settings();
    }

    /// Whether DSP `dsp` has to be started again because it has another level than the player wants.
    // TRLC-LINKS: REQ-FW-396
    pub(super) fn has_old_level(&self, dsp: usize) -> bool {
        let is_told = self.outputs.changed.is_none_or(|t| self.now >= t + TOLD_US);
        is_told && self.engine.runs(dsp) && self.engine.has_old_level(dsp)
    }
}

/// Why the unit is quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quiet {
    Volume(i8),
    HeldLow,
}
