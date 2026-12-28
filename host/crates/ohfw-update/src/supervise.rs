// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Whether the M0 still runs, from its heartbeat (`Mailbox::beat`, once per main-loop pass) and its
//! fault record. In update mode the M4 feeds the watchdog only while it does: without the M0
//! there is no USB, so nobody could end the session or start another.

/// Longest time without a heartbeat, ms. The M0's main loop turns every few microseconds; its
/// longest pass is a change of the USB mode (some ms).
pub const SILENT_MS: u32 = 1000;

/// Milliseconds since the first call, from a free-running counter of the core clock.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    last: Option<u32>,
    rest: u32,
    per_ms: u32,
    pub ms: u32,
}

impl Clock {
    // TRLC-LINKS: REQ-FW-045
    pub const fn new(hz: u32) -> Self {
        Clock {
            last: None,
            rest: 0,
            per_ms: hz / 1000,
            ms: 0,
        }
    }
    /// The time at counter value `count`. To be called at least once per turn of the counter.
    // TRLC-LINKS: REQ-FW-045
    pub fn at(&mut self, count: u32) -> u32 {
        let passed = u64::from(count.wrapping_sub(self.last.unwrap_or(count)));
        self.last = Some(count);
        let t = passed + u64::from(self.rest);
        let per_ms = u64::from(self.per_ms.max(1));
        self.rest = (t % per_ms) as u32;
        self.ms = self.ms.wrapping_add((t / per_ms) as u32);
        self.ms
    }
}

/// The M0 as last seen.
#[derive(Clone, Copy, Debug, Default)]
pub struct M0Watch {
    /// Last heartbeat count and when it changed.
    seen: Option<(u32, u32)>,
}

impl M0Watch {
    /// Whether the M0 runs: no fault record, and a heartbeat in the last [`SILENT_MS`].
    // TRLC-LINKS: REQ-FW-045
    pub fn alive(&mut self, now_ms: u32, beat: u32, fault: bool) -> bool {
        let since = match self.seen {
            Some((b, t)) if b == beat => t,
            _ => {
                self.seen = Some((beat, now_ms));
                now_ms
            }
        };
        !fault && now_ms.wrapping_sub(since) < SILENT_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-045
    fn a_silent_or_faulted_m0_is_seen() {
        let mut w = M0Watch::default();
        let mut t = u32::MAX - 1500; // the time wraps on the way
        for beat in 0..5000u32 {
            assert!(w.alive(t, beat, false));
            t = t.wrapping_add(1);
        }
        assert!(!w.alive(t, 5000, true), "fault");
        assert!(w.alive(t, 5000, false));
        assert!(w.alive(t.wrapping_add(SILENT_MS - 1), 5000, false));
        assert!(!w.alive(t.wrapping_add(SILENT_MS), 5000, false), "silent");
        assert!(w.alive(t.wrapping_add(SILENT_MS + 1), 5001, false), "back");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-045
    fn the_clock_counts_over_the_counters_wrap() {
        let mut c = Clock::new(204_000_000);
        let start = u32::MAX - 100_000;
        assert_eq!(c.at(start), 0);
        for k in 1..=3000u32 {
            c.at(start.wrapping_add(k.wrapping_mul(2_040_100)));
        }
        assert_eq!(c.ms, 30_001, "3000 steps of 10 ms and 100 counts");
    }
}
