// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Tempo: tap tempo and MIDI clock out (24 pulses per quarter note).
//!
//! Times are microseconds of a free-running u64 clock.

pub const BPM_MIN: f32 = 30.0;
pub const BPM_MAX: f32 = 300.0;
/// MIDI clock: 24 pulses per quarter note.
pub const PPQN: u32 = 24;

// TRLC-LINKS: REQ-FW-072, REQ-FW-076, REQ-FW-011
pub fn clamp_bpm(b: f32) -> f32 {
    b.clamp(BPM_MIN, BPM_MAX)
}

/// Quarter-note period in µs.
// TRLC-LINKS: REQ-FW-077, REQ-FW-064
pub fn beat_us(bpm: f32) -> u64 {
    (60_000_000.0 / clamp_bpm(bpm)) as u64
}

/// Tap tempo: the average interval of the last taps, reset after a gap of 2 s.
#[derive(Debug, Default)]
pub struct Tap {
    taps: [u64; 5],
    n: usize,
}

impl Tap {
    pub const RESET_US: u64 = 2_000_000;

    /// Register a tap; returns the new tempo once two taps are in.
    // TRLC-LINKS: REQ-FW-072
    pub fn tap(&mut self, now: u64) -> Option<f32> {
        if self.n > 0 && now.saturating_sub(self.taps[self.n - 1]) > Self::RESET_US {
            self.n = 0;
        }
        if self.n == self.taps.len() {
            self.taps.copy_within(1.., 0);
            self.n -= 1;
        }
        self.taps[self.n] = now;
        self.n += 1;
        if self.n < 2 {
            return None;
        }
        let span = self.taps[self.n - 1] - self.taps[0];
        let iv = span as f32 / (self.n - 1) as f32;
        Some(clamp_bpm(60_000_000.0 / iv))
    }
}

/// Clock out: emits one pulse per 1/24 beat, phase-continuous across tempo changes.
#[derive(Debug, Default)]
pub struct ClockOut {
    next: Option<u64>,
    /// Pulse remainder in units of µs·24 to avoid drift.
    frac: u64,
}

impl ClockOut {
    /// Number of pulses due at `now` (normally 0 or 1).
    // TRLC-LINKS: REQ-FW-077
    pub fn due(&mut self, now: u64, bpm: f32) -> u32 {
        let num = beat_us(bpm); // µs per beat
        let next = *self.next.get_or_insert(now);
        if now < next {
            return 0;
        }
        let mut n = 0;
        let mut t = next;
        while t <= now && n < 4 {
            n += 1;
            self.frac += num;
            let step = self.frac / PPQN as u64;
            self.frac %= PPQN as u64;
            t += step;
        }
        if t <= now {
            // fell far behind (debugger, long stall): resynchronise instead of bursting
            t = now + num / PPQN as u64;
        }
        self.next = Some(t);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-072
    fn tap_tempo() {
        let mut t = Tap::default();
        assert_eq!(t.tap(0), None);
        assert_eq!(t.tap(500_000), Some(120.0));
        assert!((t.tap(1_000_000).unwrap() - 120.0).abs() < 0.01);
        gap_resets(&mut t);
    }

    /// After three taps at 120 BPM, a long gap starts a new measurement.
    fn gap_resets(t: &mut Tap) {
        assert_eq!(t.tap(5_000_000), None);
        assert!((t.tap(5_600_000).unwrap() - 100.0).abs() < 0.01);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-077
    fn clock_out_rate_is_exact() {
        let mut c = ClockOut::default();
        let mut pulses = 0;
        // one simulated minute at 1 ms polling, 120 BPM: 120 × 24 pulses
        for ms in 0..60_000u64 {
            pulses += c.due(ms * 1000, 120.0);
        }
        assert!((2879..=2881).contains(&pulses), "{pulses}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-072
    fn the_last_five_taps_count() {
        let mut t = Tap::default();
        for k in 0..5 {
            t.tap(k * 1_000_000);
        }
        let faster = (1..=4).map(|k| t.tap(4_000_000 + k * 500_000).unwrap());
        assert_eq!(faster.last(), Some(120.0));
        let mut t = Tap::default();
        t.tap(0);
        assert_eq!(
            t.tap(Tap::RESET_US),
            Some(BPM_MIN),
            "two seconds still count"
        );
        assert_eq!(t.tap(2 * Tap::RESET_US + 1), None);
        assert_eq!(t.tap(2 * Tap::RESET_US + 10_001), Some(BPM_MAX));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-077
    fn a_stall_does_not_burst_the_clock() {
        let mut c = ClockOut::default();
        let pulse = beat_us(120.0) / PPQN as u64;
        assert_eq!(
            [0, 1, pulse - 1, pulse].map(|t| c.due(t, 120.0)),
            [1, 0, 0, 1]
        );
        assert_eq!(c.due(10_000_000, 120.0), 4);
        assert_eq!(c.due(10_000_000 + pulse - 1, 120.0), 0);
        assert_eq!(c.due(10_000_000 + pulse, 120.0), 1);
    }
}
