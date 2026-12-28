// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the unit does when it cannot get a preset to play: the preset goes on without its sounds,
//! and when nothing plays at all it does not start the DSPs again and again.
use super::loader::NEW_PRESET;
use super::App;
use crate::library::Use;
use crate::preset::{ItemId, Preset};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_proto::crc::crc32;

/// How long the player can choose to try again with the footswitch, in µs.
const OFFER_US: u64 = 10_000_000;

/// Bits of the self-test with which no sound can be right: the checksum of the link, and too
/// little memory for the engine (docs/dsp-protocol.md, HELLO).
const UNFIT: u32 = 1 | 8;

/// A preset as the reason of a stop: its sounds, whatever number it has. A change of its sounds
/// makes another one of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Reason {
    pub sounds: u32,
    pub name: String,
}

impl Reason {
    // TRLC-LINKS: REQ-FW-338
    pub fn of(p: &Preset) -> Reason {
        Reason {
            sounds: sounds(p),
            name: p.name.clone(),
        }
    }
}

/// A number for the sounds of a preset and their data.
// TRLC-LINKS: REQ-FW-338
fn sounds(p: &Preset) -> u32 {
    crc32(p.items().as_flattened())
}

/// The presets that play without their sounds since the unit was started.
#[derive(Clone, Debug, Default)]
pub struct Failing {
    /// By their sounds.
    off: Vec<u32>,
    /// The sounds whose nodes a DSP has refused since a preset was chosen last.
    refused: Vec<ItemId>,
    /// The DSPs that have failed their self-test.
    unfit: [bool; 2],
    /// The player has tried these again.
    tried: Vec<u32>,
    /// Until when the footswitch tries again: the end of the message that says so.
    offer: Option<u64>,
    /// A DSP was started for nothing: it gets no graph until the player does something, and when
    /// that fails too it gets none again.
    has_ceased: bool,
    /// This DSP failed last, and the player has not done anything yet.
    pub(super) ceased: Option<usize>,
    /// These DSPs stopped again after that: they are not started before the player does something.
    held: [bool; 2],
}

impl App {
    /// Whether a sound of preset `p` may play in it.
    // TRLC-LINKS: REQ-FW-256, REQ-FW-338, REQ-FW-376
    pub fn use_in(&self, p: &Preset, id: &ItemId) -> Use {
        match self.library.usable(id, &self.settings) {
            Use::Ready if self.refused_sounds().contains(id) => Use::Refused,
            Use::Ready if self.is_off(p) => Use::Failing,
            other => other,
        }
    }

    /// Whether preset `p` plays without its sounds because it kept failing.
    // TRLC-LINKS: REQ-FW-338
    pub(super) fn is_off(&self, p: &Preset) -> bool {
        let off = &self.readings.failing.off;
        !off.is_empty() && off.contains(&sounds(p))
    }

    /// Whether a preset has nothing that could be left out.
    // TRLC-LINKS: REQ-FW-339
    pub(super) fn is_bare(&self, p: &Preset) -> bool {
        p.blocks()
            .all(|(_, b)| self.use_in(p, &b.module.id) != Use::Ready)
    }

    /// The preset whose graph the DSPs have; not one that waits for its data.
    // TRLC-LINKS: REQ-FW-338
    pub(super) fn preset_in_dsps(&self) -> Preset {
        let p = self.loader.in_dsps(self.engine.is_held());
        p.cloned().unwrap_or_else(|| Preset::empty(NEW_PRESET))
    }

    /// This preset stops the DSPs again and again: it plays without its sounds from now on. After
    /// the next start of the unit one more stop is enough.
    // TRLC-LINKS: REQ-FW-338, REQ-FW-349
    pub(super) fn leave_out(&mut self, r: &Reason) {
        self.settings.note_failing(r.sounds);
        self.save_settings();
        let failing = &mut self.readings.failing;
        failing.off.push(r.sounds);
        let text = format!("'{}' keeps failing and plays without effects", r.name);
        if failing.tried.contains(&r.sounds) {
            return self.stop_trouble(text);
        }
        self.stop_trouble(format!("{text}: footswitch 1 tries again"));
        let end = self.now + OFFER_US;
        self.readings.failing.offer = Some(end);
        if let Some(m) = &mut self.message {
            m.1 = end;
        }
    }

    /// Whether the sounds of the preset are off and the player has not tried them again yet.
    // TRLC-LINKS: REQ-FW-338
    pub fn can_try_again(&self) -> bool {
        self.is_off(&self.preset) && !self.readings.failing.tried.contains(&sounds(&self.preset))
    }

    /// Whether the footswitch tries again: only while the message that says so is on the screen.
    // TRLC-LINKS: REQ-FW-338
    pub fn offers_again(&self) -> bool {
        let end = self.message.as_ref().map(|m| m.1);
        end.is_some() && end == self.readings.failing.offer && self.can_try_again()
    }

    /// Play the preset with its sounds once more.
    // TRLC-LINKS: REQ-FW-338
    pub fn try_again(&mut self) {
        let sounds = sounds(&self.preset);
        let failing = &mut self.readings.failing;
        failing.off.retain(|s| *s != sounds);
        failing.tried.push(sounds);
        self.toast("The effects are on again");
        self.reload();
    }

    /// DSP `dsp` stops without any sound: it is not started for a graph again before the player
    /// does something.
    // TRLC-LINKS: REQ-FW-339
    pub(super) fn cease(&mut self, dsp: usize) {
        let failing = &mut self.readings.failing;
        (failing.has_ceased, failing.ceased) = (true, Some(dsp));
        self.stop_trouble(format!(
            "Sound processor {} does not answer, no sound is possible: switch the unit off and on",
            dsp + 1
        ));
    }

    /// DSP `dsp` has stopped. Whether it stays held in reset: nothing could play in it, as the DSPs
    /// were given up before, and the player has not done anything since.
    // TRLC-LINKS: REQ-FW-339
    pub(super) fn is_left_alone(&mut self, dsp: usize) -> bool {
        let is_held = self.ceased().is_some();
        self.readings.failing.held[dsp] = is_held;
        if is_held {
            self.cease(dsp);
        }
        is_held
    }

    /// Whether DSP `dsp` may be started again after a stop.
    // TRLC-LINKS: REQ-FW-339
    pub fn may_start(&self, dsp: usize) -> bool {
        !self.readings.failing.held[dsp]
    }

    /// The player does something: both DSPs get one more try.
    // TRLC-LINKS: REQ-FW-339
    pub(super) fn try_dsps_again(&mut self) {
        let failing = &mut self.readings.failing;
        (failing.ceased, failing.held) = (None, [false; 2]);
    }

    /// The DSP that failed last, while both wait for the player to do something, or that cannot be used.
    // TRLC-LINKS: REQ-FW-339, REQ-FW-379
    pub fn ceased(&self) -> Option<usize> {
        let failing = &self.readings.failing;
        let unfit = failing.unfit.iter().position(|u| *u);
        unfit.or(failing.ceased)
    }

    /// Whether a DSP has failed its self-test: another preset does not help.
    // TRLC-LINKS: REQ-FW-379
    pub fn is_unfit(&self) -> bool {
        self.readings.failing.unfit.contains(&true)
    }

    /// The result of the self-test of DSP `dsp`; whether the DSP can be used.
    // TRLC-LINKS: REQ-FW-379
    pub(super) fn is_fit(&mut self, dsp: usize, selftest: u32) -> bool {
        let is_fit = selftest & UNFIT == 0;
        self.readings.failing.unfit[dsp] = !is_fit;
        is_fit
    }

    /// The sounds that a DSP has refused since a preset was chosen last.
    // TRLC-LINKS: REQ-FW-376
    pub(super) fn refused_sounds(&self) -> &[ItemId] {
        &self.readings.failing.refused
    }

    /// A DSP refused the node of a sound: without it the graph plays.
    // TRLC-LINKS: REQ-FW-376
    pub(super) fn leave_out_refused(&mut self, id: ItemId) {
        let refused = &mut self.readings.failing.refused;
        if !refused.contains(&id) {
            refused.push(id);
            self.reload();
        }
    }

    /// The player wants the refused sound `id`, or all of them, to be tried again.
    // TRLC-LINKS: REQ-FW-376
    pub(super) fn forget_refused(&mut self, id: Option<&ItemId>) {
        let refused = &mut self.readings.failing.refused;
        refused.retain(|r| id.is_some_and(|id| id != r));
    }

    /// Whether the DSPs were given up before, and nothing has played since.
    // TRLC-LINKS: REQ-FW-339
    pub(super) fn has_ceased(&self) -> bool {
        self.readings.failing.has_ceased
    }

    /// Both DSPs play.
    // TRLC-LINKS: REQ-FW-339
    pub(super) fn both_play(&mut self) {
        self.readings.failing.has_ceased = false;
    }
}
