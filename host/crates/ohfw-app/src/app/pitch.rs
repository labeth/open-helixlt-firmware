// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the tuner shows of the readings of the DSP. A reading comes every 50 ms, also when no string
//! sounds: silence is 0 Hz, noise gives wrong notes with a low confidence, a stroke begins with some, and
//! hum gives a steady pitch with a high one.
//! The limits are measured with `dsp/blocks/tuner.c` on calculated strings and noise (`docs/host-ui.md` §6).
use super::nav::Page;
use super::App;
use alloc::vec::Vec;
use ohfw_screen::ui::{log2, round};

/// Confidence of the two readings with which a note begins. Noise stays below 0.35, a bright string at 0.94.
const BEGINS: f32 = 0.93;
/// Confidence with which it goes on. Below, a string that fades gives other notes.
const GOES_ON: f32 = 0.85;
/// Pitches in Hz that a report can mean; 0 is none.
const AUDIBLE: core::ops::Range<f32> = 20.0..20_000.0;
/// Cents between the two readings with which a note begins.
const AGREE: f32 = 25.0;
/// Cents from what is shown to the next reading while a string is tuned.
const TURNS: f32 = 50.0;
/// The pitches of hum from the mains: its first three harmonics, and half of 60 Hz, which a strong
/// third one looks like. No note begins there.
const HUM: [f32; 7] = [30.0, 50.0, 60.0, 100.0, 120.0, 150.0, 180.0];
/// Cents around them. No half tone is nearer than 30 cents, with A4 at 440 Hz.
const HUM_IS: f32 = 20.0;
/// So many readings make a mean: with some hum they are too high and too low in turn.
const MEAN: usize = 4;
/// Without a reading for so long, in µs, nothing sounds: the DSP may be starting again.
const SILENT_US: u64 = 200_000;
/// A note that has faded stays so long, in µs.
const STAYS_US: u64 = 1_000_000;

/// What the page of the tuner shows; pitches in Hz.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shown {
    #[default]
    Nothing,
    /// A string sounds.
    Rings(f32),
    /// It has faded: the note is still to be seen, but nothing is said about its tuning.
    Fades(f32),
}

#[derive(Clone, Debug, Default)]
pub struct Pitch {
    pub shown: Shown,
    /// The last readings of the note, the newest at the end.
    last: Vec<f32>,
    /// A reading that the next one has to confirm.
    first: Option<f32>,
    /// When the last reading of the note came.
    heard: u64,
}

// TRLC-LINKS: REQ-FW-070
fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (log2(a) - log2(b))
}

/// The MIDI note nearest to a pitch, and the cents that the pitch is above it (A4 = 440 Hz).
// TRLC-LINKS: REQ-FW-070
pub fn nearest(hz: f32) -> (usize, f32) {
    let n = 69.0 + cents(hz, 440.0) / 100.0;
    let note = round(n).clamp(0.0, 127.0);
    (note as usize, 100.0 * (n - note))
}

// TRLC-LINKS: REQ-FW-355
fn is_hum(hz: f32) -> bool {
    HUM.iter().any(|h| cents(hz, *h).abs() < HUM_IS)
}

impl Pitch {
    /// A reading: its pitch and its confidence.
    // TRLC-LINKS: REQ-FW-070, REQ-FW-353, REQ-FW-354
    fn hear(&mut self, now: u64, (hz, confidence): (f32, f32)) {
        if !(self.goes_on(hz, confidence) || self.begins(hz, confidence)) {
            return self.fades();
        }
        let from = self.last.len().saturating_sub(MEAN);
        self.last.drain(..from);
        let mean = self.last.iter().sum::<f32>() / self.last.len() as f32;
        self.shown = Shown::Rings(mean);
        self.heard = now;
    }

    // TRLC-LINKS: REQ-FW-353
    fn goes_on(&mut self, hz: f32, confidence: f32) -> bool {
        let Shown::Rings(shown) = self.shown else {
            return false;
        };
        let is_it = confidence >= GOES_ON && cents(hz, shown).abs() < TURNS;
        if is_it {
            self.last.push(hz);
        }
        is_it
    }

    // TRLC-LINKS: REQ-FW-353, REQ-FW-355
    fn begins(&mut self, hz: f32, confidence: f32) -> bool {
        let first = self.first.take();
        if confidence < BEGINS || !AUDIBLE.contains(&hz) || is_hum(hz) {
            return false;
        }
        match first.filter(|f| cents(hz, *f).abs() < AGREE) {
            Some(f) => self.last = [f, hz].into(),
            None => self.first = Some(hz),
        }
        self.first.is_none()
    }

    // TRLC-LINKS: REQ-FW-354
    fn fades(&mut self) {
        if let Shown::Rings(hz) = self.shown {
            self.shown = Shown::Fades(hz);
        }
    }

    // TRLC-LINKS: REQ-FW-354
    fn wait(&mut self, now: u64) {
        let since = now.saturating_sub(self.heard);
        if since > SILENT_US {
            self.fades();
        }
        if since > STAYS_US {
            self.shown = Shown::Nothing;
        }
    }
}

impl App {
    /// The MIDI note of the string that the tuner hears.
    // TRLC-LINKS: REQ-FW-353, REQ-FW-024
    pub fn string(&self) -> Option<usize> {
        match self.readings.tuner.shown {
            Shown::Rings(hz) => Some(nearest(hz).0),
            _ => None,
        }
    }
    /// A reading of the tuner.
    // TRLC-LINKS: REQ-FW-070, REQ-FW-353
    pub(super) fn tuned(&mut self, reading: (f32, f32)) {
        if self.nav.page == Page::Tuner {
            let before = self.readings.tuner.shown;
            self.readings.tuner.hear(self.now, reading);
            self.out.redraw |= before != self.readings.tuner.shown;
        }
    }

    /// A note that has faded goes from the page after a moment.
    // TRLC-LINKS: REQ-FW-354
    pub(super) fn watch_tuner(&mut self) {
        let before = self.readings.tuner.shown;
        self.readings.tuner.wait(self.now);
        self.out.redraw |= before != self.readings.tuner.shown;
    }
}
