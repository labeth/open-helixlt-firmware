// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The tempo and the place of a MIDI clock that the unit follows.
//!
//! The pulses of a clock tremble. A line through the times of the last ones gives the tempo and the
//! place much closer than the time of a single pulse. The tempo that is told stays the same while the
//! measure is near it: a delay whose time moves all the time has holes. What such a tempo is beside
//! the clock does not add up, as the place comes from the count of the pulses.

use crate::tempo::{clamp_bpm, PPQN};

/// Pulses in a 16th step, in which the DSPs count.
const PER_STEP: f64 = PPQN as f64 / 4.0;
/// Intervals of the measure that notices a jump, and of the one that sees small changes.
const SHORT: usize = PPQN as usize;
const LONG: usize = 2 * SHORT;
/// Pulses by which the line may put the last pulse before its own time.
const EARLY: f32 = 3.0;
/// Part of the tempo in use by which each measure may be away from it.
const JUMP: f32 = 0.03;
const NEAR: f32 = 0.003;

/// A straight line through the times of pulses, in µs.
#[derive(Clone, Copy)]
struct Line {
    /// Time from one pulse to the next.
    step: f32,
    /// How long after the last pulse the line passes its place; negative when before it.
    late: f32,
}

/// For how many pulses a measure has been away from the tempo in use.
#[derive(Debug, Default)]
struct Away(usize);

impl Away {
    /// Whether the last `n` intervals all lie after the change.
    // TRLC-LINKS: REQ-FW-315, REQ-FW-316
    fn lasts(&mut self, is_away: bool, n: usize) -> bool {
        self.0 = if is_away { self.0 + 1 } else { 0 };
        self.0 >= n
    }
}

#[derive(Debug)]
pub struct ClockIn {
    last: Option<u64>,
    /// Times of the last pulses, the newest at `at`; they wrap round.
    times: [u32; LONG + 1],
    at: usize,
    /// Intervals known, at most [`LONG`].
    n: usize,
    /// The tempo in use.
    held: Option<f32>,
    jump: Away,
    drift: Away,
    /// Number of the next pulse in the song of the clock.
    next: u32,
    /// The clock has said where its song begins.
    is_told: bool,
    is_stopped: bool,
}

impl Default for ClockIn {
    // TRLC-LINKS: REQ-FW-076
    fn default() -> Self {
        ClockIn {
            last: None,
            times: [0; LONG + 1],
            at: 0,
            n: 0,
            held: None,
            jump: Away::default(),
            drift: Away::default(),
            next: 0,
            is_told: false,
            is_stopped: false,
        }
    }
}

impl ClockIn {
    /// No pulse for this long: the clock source is gone.
    pub const TIMEOUT_US: u64 = 500_000;

    /// A pulse of the clock; the tempo when it is another one from now on.
    // TRLC-LINKS: REQ-FW-076, REQ-FW-314, REQ-FW-315, REQ-FW-316
    pub fn pulse(&mut self, now: u64) -> Option<f32> {
        if !self.present(now) {
            self.n = 0;
            self.held = None;
            (self.jump, self.drift) = Default::default();
        } else {
            self.n = (self.n + 1).min(LONG);
        }
        self.last = Some(now);
        self.at = (self.at + 1) % self.times.len();
        self.times[self.at] = now as u32;
        self.next += !self.is_stopped as u32;
        let new = self.measure()?;
        // as fine as the display; the place does not depend on it
        let new = (new * 10.0 + 0.5) as u32 as f32 / 10.0;
        (self.jump, self.drift) = Default::default();
        self.held = Some(new);
        Some(new)
    }

    /// The tempo to take instead of the one in use.
    // TRLC-LINKS: REQ-FW-314, REQ-FW-315, REQ-FW-316
    fn measure(&mut self) -> Option<f32> {
        let bpm = |l: Line| clamp_bpm(60_000_000.0 / (l.step * PPQN as f32));
        let short = bpm(self.line(SHORT)?);
        let Some(held) = self.held else {
            return Some(short);
        };
        let is_away = |b: f32, part: f32| (b - held).abs() > held * part;
        if self.jump.lasts(is_away(short, JUMP), SHORT) {
            return Some(short);
        }
        let long = bpm(self.line(LONG)?);
        self.drift.lasts(is_away(long, NEAR), LONG).then_some(long)
    }

    /// The line of least squares through the last `n` intervals.
    // TRLC-LINKS: REQ-FW-076, REQ-FW-317
    fn line(&self, n: usize) -> Option<Line> {
        if self.n < n {
            return None;
        }
        let len = self.times.len();
        let newest = self.times[self.at];
        // for each pulse, its weight on both sides of the middle, and its time before the newest
        let points = (0..=n).map(|k| {
            let age = newest.wrapping_sub(self.times[(self.at + len - k) % len]);
            (n as i64 - 2 * k as i64, age as i64)
        });
        let (slope, ages) = points.fold((0, 0), |s, (w, age)| (s.0 - w * age, s.1 + age));
        let n = n as f32;
        let step = slope as f32 * 6.0 / (n * (n + 1.0) * (n + 2.0));
        let middle = ages as f32 / (n + 1.0);
        Some(Line {
            step,
            late: step * n / 2.0 - middle,
        })
    }

    // TRLC-LINKS: REQ-FW-076, REQ-FW-077
    pub fn present(&self, now: u64) -> bool {
        self.last
            .is_some_and(|l| now.saturating_sub(l) < Self::TIMEOUT_US)
    }

    /// Whether the clock gives the tempo.
    // TRLC-LINKS: REQ-FW-318
    pub fn leads(&self, now: u64) -> bool {
        self.held.is_some() && self.present(now)
    }

    /// The song of the clock begins with its next pulse.
    // TRLC-LINKS: REQ-FW-317
    pub fn start(&mut self) {
        self.next = 0;
        self.is_told = true;
        self.is_stopped = false;
    }

    /// The song stands still or goes on; pulses may come all the same.
    // TRLC-LINKS: REQ-FW-317
    pub fn set_stopped(&mut self, is_stopped: bool) {
        self.is_told = true;
        self.is_stopped = is_stopped;
    }

    /// The player starts the drums: the place in the song of the clock, or the song begins here
    /// when the clock has told nothing.
    // TRLC-LINKS: REQ-FW-317
    pub fn join(&mut self, now: u64) -> f64 {
        if !self.is_told {
            self.next = 0;
        }
        self.place(now)
    }

    /// Whether the pulse that has just come is on a beat.
    // TRLC-LINKS: REQ-FW-317
    pub fn is_on_beat(&self) -> bool {
        !self.is_stopped && self.next % PPQN == 1
    }

    /// The place in the song in 16th steps. After a day an `f32` would be 10 ms away.
    // TRLC-LINKS: REQ-FW-317
    pub fn place(&self, now: u64) -> f64 {
        let (Some(line), Some(last)) = (self.line(SHORT), self.last) else {
            return self.next as f64 / PER_STEP;
        };
        let since = now.saturating_sub(last) as f32 - line.late;
        // Not past the next pulse, which a stopped clock may send much later. Pulses that came all at once say
        // nothing: `max` makes a number of what is none, which `clamp` would not.
        let ahead = (since / line.step).max(-EARLY);
        let ahead = f64::from(ahead.min(1.0));
        ((self.next as f64 - 1.0 + ahead) / PER_STEP).max(0.0)
    }
}

#[cfg(test)]
mod tests;
