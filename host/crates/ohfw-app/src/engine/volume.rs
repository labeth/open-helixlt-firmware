// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The volume of the unit on its way to DSP 2: a factor that the engine puts on the outputs behind the guard. It
//! belongs to no graph, so a preset neither changes nor delays it.
use super::wire::{op, Msg};
use super::RAMP;
use crate::format::settings::LOWEST_VOLUME;
use ohfw_screen::ui::exp2;

/// So long, in µs, does it take after a start of DSP 2 until the volume has its value.
const COMES_IN_US: u64 = 1_000_000;
const RAMP_US: u64 = RAMP as u64 * 1_000;
/// A message can be so late that the DSP is ahead by this time.
const LATE_US: u64 = 100_000;

/// The factor for `db`, never above 1; the lowest volume is silence.
// TRLC-LINKS: REQ-FW-394
pub fn factor(db: i8) -> f32 {
    /// Octaves of the factor in a dB.
    const OCTAVES: f32 = 0.166_096_4;
    match db {
        ..=LOWEST_VOLUME => 0.0,
        _ => exp2(f32::from(db.min(0)) * OCTAVES),
    }
}

/// What DSP 2 has been told; the times are those of the main loop, in µs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Volume {
    db: i8,
    /// Whether the DSP has to be told.
    is_new: bool,
    /// Whether a graph has played since the start of the DSP. The engine is silent as long as it is told nothing.
    has_begun: bool,
    /// When the sound has come in; none until the DSP is told the first volume.
    is_in: Option<u64>,
    /// The way that the factor goes, and when.
    way: (f32, f32),
    time: (u64, u64),
}

impl Volume {
    /// DSP 2 starts: it is silent.
    // TRLC-LINKS: REQ-FW-398
    pub fn restart(&mut self) {
        *self = Volume {
            db: self.db,
            ..Volume::default()
        };
    }

    /// A graph plays. The first one comes in slowly.
    // TRLC-LINKS: REQ-FW-398
    pub fn come_in(&mut self) {
        self.is_new |= !self.has_begun;
        self.has_begun = true;
    }

    /// The engine has lost the volume, because something wrote over it, and is silent.
    // TRLC-LINKS: REQ-FW-495
    pub fn lost(&mut self) {
        self.restart();
        self.come_in();
    }

    /// The player wants `db`; until something plays that is only noted.
    // TRLC-LINKS: REQ-FW-394
    pub fn set(&mut self, db: i8) {
        (self.db, self.is_new) = (db, true);
    }

    /// The message that goes now: to the volume that is wanted, down at once, up not before the sound has come
    /// in. What the DSP may have passed until it reads this is down.
    // TRLC-LINKS: REQ-FW-394, REQ-FW-398
    pub fn next(&mut self, now: u64) -> Option<Msg> {
        if !(self.has_begun && self.is_new) {
            return None;
        }
        self.is_new = false;
        let is_in = *self.is_in.get_or_insert(now + COMES_IN_US);
        let (from, to) = (self.at(now), factor(self.db));
        let soon = now + RAMP_US;
        let end = if to > self.at(now + LATE_US) {
            is_in.max(soon)
        } else {
            soon
        };
        (self.way, self.time) = ((from, to), (now, end));
        let ms = (end - now) as f32 / 1_000.0;
        Some(Msg::new(op::VOLUME, &[to.to_bits(), ms.to_bits()]))
    }

    /// The factor at `now`.
    // TRLC-LINKS: REQ-FW-394, REQ-FW-398
    fn at(&self, now: u64) -> f32 {
        let ((from, to), (begun, end)) = (self.way, self.time);
        if now >= end {
            return to;
        }
        let part = now.saturating_sub(begun) as f32 / (end - begun) as f32;
        from + (to - from) * part
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The factor and the time in ms of the message at `now`.
    // TRLC-LINKS: REQ-FW-394
    fn told(v: &mut Volume, now: u64) -> Option<[f32; 2]> {
        let m = v.next(now)?;
        assert_eq!((m.op, m.operands.len()), (op::VOLUME, 3));
        Some([1, 2].map(|i| f32::from_bits(m.operands[i])))
    }

    // TRLC-LINKS: REQ-FW-394
    fn turned(v: &mut Volume, db: i8, now: u64) -> Option<[f32; 2]> {
        v.set(db);
        told(v, now)
    }

    /// One that begins to come in at 0 dB at the time 0.
    // TRLC-LINKS: REQ-FW-398
    fn coming() -> Volume {
        let mut v = Volume::default();
        assert_eq!(turned(&mut v, -3, 0), None, "nothing plays yet");
        v.set(0);
        v.come_in();
        assert_eq!(told(&mut v, 0), Some([1.0, 1_000.0]));
        v
    }

    #[test]
    // TRLC-LINKS: REQ-FW-394
    fn no_volume_makes_anything_louder() {
        assert_eq!([0, 1, 24, 127].map(factor), [1.0; 4]);
        assert_eq!([-60, -61, -128].map(factor), [0.0; 3]);
        let known = [(-6, 0.501_187), (-20, 0.1), (-40, 0.01), (-59, 0.001_122)];
        for (db, want) in known {
            assert!((factor(db) / want - 1.0).abs() < 1e-3, "{db}");
        }
        assert!((-59..=0i8).all(|db| factor(db) > factor(db - 1)));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-394, REQ-FW-398
    fn it_comes_in_slowly_and_goes_down_at_once() {
        let mut v = coming();
        v.come_in();
        assert_eq!(told(&mut v, 100_000), None, "only once");
        // half way in: down to a tenth without delay, and up again until the second is over
        assert_eq!(turned(&mut v, -20, 500_000), Some([factor(-20), 20.0]));
        assert_eq!(turned(&mut v, 0, 600_000), Some([1.0, 400.0]));
        assert_eq!(turned(&mut v, -1, 2_000_000), Some([factor(-1), 20.0]));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-398, REQ-FW-495
    fn it_begins_anew_in_a_dsp_that_has_lost_it() {
        let mut v = coming();
        assert_eq!(turned(&mut v, -10, 3_000_000), Some([factor(-10), 20.0]));
        let slow = Some([factor(-10), 1_000.0]);
        v.lost();
        assert_eq!(told(&mut v, 4_000_000), slow);
        v.restart();
        assert_eq!(told(&mut v, 5_000_000), None);
        v.come_in();
        assert_eq!(told(&mut v, 5_000_000), slow);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-398
    fn what_is_still_quieter_than_wanted_stays_slow() {
        let mut v = coming();
        // after a tenth of the way -10 dB is still louder than that
        assert_eq!(turned(&mut v, -10, 100_000), Some([factor(-10), 900.0]));
        assert!((v.at(550_000) - (0.1 + factor(-10)) / 2.0).abs() < 1e-5);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-394
    fn a_dsp_that_is_ahead_of_the_message_goes_down_too() {
        // the host thinks that it is at 0.09, and -20 dB is 0.1
        assert_eq!(
            turned(&mut coming(), -20, 90_000),
            Some([factor(-20), 20.0])
        );
    }
}
