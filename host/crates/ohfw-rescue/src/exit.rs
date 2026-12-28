// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Every deliberate way out of the service (docs/rescue-image.md §3, steps 5 to 7), and the
//! supervision of the M0 (§7). Times are milliseconds since the start of the service.

/// Without an accepted stream the unit goes back to the vendor firmware.
pub const NO_CLIENT_MS: u32 = 60_000;
/// Footswitches count only after this time, so that a false reading never hides the service.
pub const SWITCHES_FROM_MS: u32 = 5_000;
/// Equal scans in a row that count as held.
pub const SWITCH_SCANS: u32 = 5;
/// Without traffic after a stream was accepted.
pub const IDLE_MS: u32 = 600_000;
/// The M0's heartbeat may stand still this long.
pub const M0_SILENT_MS: u32 = 1_000;
/// Between two starts of the M0.
pub const M0_RESTART_MS: u32 = 5_000;
/// Longest wait for the last reply to leave.
pub const LAST_REPLY_MS: u32 = 500;

/// Footswitches 6 and 12 in a scan of the host switches (spec 10 §3.4).
const FS6_FS12: u16 = (1 << 5) | (1 << 11);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    NoClient,
    Footswitches,
    Idle,
    M0Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing to do.
    Stay,
    /// Leave through the watchdog reset.
    Exit(Reason),
    /// Restart the M0 and USB.
    RestartM0,
}

/// What happened since the last call.
#[derive(Clone, Copy, Debug)]
pub struct Tick {
    pub now: u32,
    /// A stream has been accepted, on any port.
    pub accepted: bool,
    /// Bulk transfers so far, in either direction.
    pub transfers: u32,
    /// A scan of the host switches, if one was taken.
    pub switches: Option<u16>,
    /// The M0's heartbeat counter.
    pub beat: u32,
    /// Record 0 is open, or known not to be valid: nothing resets on purpose. One that has not
    /// been read does not count.
    pub stay: bool,
}

/// Decides when to leave the service.
#[derive(Debug)]
pub struct Supervisor {
    /// The 60 s limit applies (not after a vendor start that failed).
    limited: bool,
    held: u32,
    last_scan: Option<u16>,
    transfers: u32,
    traffic_at: u32,
    beat: u32,
    beat_at: u32,
    m0_started: u32,
}

impl Supervisor {
    // TRLC-LINKS: REQ-FW-040
    pub fn new(limited: bool) -> Self {
        Self {
            limited,
            held: 0,
            last_scan: None,
            transfers: 0,
            traffic_at: 0,
            beat: 0,
            beat_at: 0,
            m0_started: 0,
        }
    }

    /// Decide. The rules are independent of each other; the first one that applies is taken.
    // TRLC-LINKS: REQ-FW-040, REQ-FW-045
    pub fn tick(&mut self, t: &Tick) -> Action {
        self.note(t);
        if t.now.wrapping_sub(self.beat_at) >= M0_SILENT_MS {
            if !t.stay {
                return Action::Exit(Reason::M0Silent);
            }
            if t.now.wrapping_sub(self.m0_started) >= M0_RESTART_MS {
                self.m0_started = t.now;
                self.beat_at = t.now;
                return Action::RestartM0;
            }
        }
        match self.leave(t).filter(|_| !t.stay) {
            Some(r) => Action::Exit(r),
            None => Action::Stay,
        }
    }

    // TRLC-LINKS: REQ-FW-040
    fn note(&mut self, t: &Tick) {
        if t.beat != self.beat {
            self.beat = t.beat;
            self.beat_at = t.now;
        }
        if t.transfers != self.transfers {
            self.transfers = t.transfers;
            self.traffic_at = t.now;
        }
        let Some(s) = t.switches else { return };
        let counts = t.now >= SWITCHES_FROM_MS && s & FS6_FS12 == FS6_FS12;
        self.held = match (counts, self.last_scan == Some(s)) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => self.held.saturating_add(1),
        };
        self.last_scan = Some(s);
    }

    // TRLC-LINKS: REQ-FW-040
    fn leave(&self, t: &Tick) -> Option<Reason> {
        if t.accepted {
            return (t.now.wrapping_sub(self.traffic_at) >= IDLE_MS).then_some(Reason::Idle);
        }
        if self.held >= SWITCH_SCANS {
            return Some(Reason::Footswitches);
        }
        (self.limited && t.now >= NO_CLIENT_MS).then_some(Reason::NoClient)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: u32 = 10;

    /// Run in 10 ms steps with a living M0 until something happens; `f` changes each step.
    fn run(s: &mut Supervisor, to: u32, f: impl Fn(&mut Tick)) -> Option<(u32, Action)> {
        for now in (0..=to).step_by(STEP as usize) {
            let mut t = Tick {
                now,
                accepted: false,
                transfers: 0,
                switches: None,
                beat: now / STEP + 1,
                stay: false,
            };
            f(&mut t);
            let a = s.tick(&t);
            if a != Action::Stay {
                return Some((now, a));
            }
        }
        None
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn no_client() {
        let at = |limited, stay| {
            run(&mut Supervisor::new(limited), 2 * NO_CLIENT_MS, |t| {
                t.stay = stay;
            })
        };
        let exit = Some((NO_CLIENT_MS, Action::Exit(Reason::NoClient)));
        assert_eq!(at(true, false), exit);
        assert_eq!(at(false, false), None, "after a failed vendor start");
        assert_eq!(at(true, true), None);
    }

    /// A stream accepted at the last moment ends the limit.
    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn client_at_the_last_moment() {
        let r = run(&mut Supervisor::new(true), 2 * NO_CLIENT_MS, |t| {
            if t.now >= NO_CLIENT_MS {
                t.accepted = true;
                t.transfers = 1;
            }
        });
        assert_eq!(r, None);
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn idle_after_a_stream() {
        let quiet_from = 20_000;
        let r = |stay| {
            run(&mut Supervisor::new(true), 2 * IDLE_MS, |t| {
                t.accepted = t.now >= 1_000;
                t.transfers = t.now.min(quiet_from) / 1_000;
                t.stay = stay;
            })
        };
        assert_eq!(
            r(false),
            Some((quiet_from + IDLE_MS, Action::Exit(Reason::Idle)))
        );
        assert_eq!(r(true), None);
    }

    /// The exits come once record 0 is good again.
    // TRLC-LINKS: REQ-FW-040, REQ-FW-045
    #[test]
    fn a_blocked_exit_follows_the_repair() {
        let r = run(&mut Supervisor::new(true), 100_000, |t| {
            t.stay = t.now < 90_000;
        });
        assert_eq!(r, Some((90_000, Action::Exit(Reason::NoClient))));
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn footswitches() {
        let scan = |held: fn(u32) -> bool, accepted: bool, stay| {
            run(&mut Supervisor::new(false), 20_000, |t| {
                t.switches = Some(if held(t.now) { FS6_FS12 } else { 0 });
                t.accepted = accepted;
                t.stay = stay;
            })
        };
        let last = SWITCHES_FROM_MS + (SWITCH_SCANS - 1) * STEP;
        let exit = Some((last, Action::Exit(Reason::Footswitches)));
        assert_eq!(scan(|_| true, false, false), exit, "not before 5 s");
        assert_eq!(scan(|_| true, true, false), None, "a client is there");
        assert_eq!(scan(|_| true, false, true), None);
        assert_eq!(scan(|n| n % 50 != 0, false, false), None, "bounces");
        assert_eq!(scan(|n| n < SWITCHES_FROM_MS, false, false), None);
        let one = run(&mut Supervisor::new(false), 20_000, |t| {
            t.switches = Some(1 << 5);
        });
        assert_eq!(one, None, "one of the two");
        let changing = run(&mut Supervisor::new(false), 20_000, |t| {
            t.switches = Some(FS6_FS12 | u16::from(t.now % 20 == 0));
        });
        assert_eq!(changing, None, "the scans differ");
    }

    // TRLC-LINKS: REQ-FW-040, REQ-FW-045
    #[test]
    fn m0_silent() {
        let dead = |s: &mut Supervisor, stay| {
            run(s, 20_000, |t| {
                t.beat = t.beat.min(100);
                t.stay = stay;
                t.accepted = true;
            })
        };
        let at = 990 + M0_SILENT_MS;
        let exit = Some((at, Action::Exit(Reason::M0Silent)));
        assert_eq!(dead(&mut Supervisor::new(true), false), exit);
        let mut s = Supervisor::new(true);
        let mut starts = Vec::new();
        for now in (0..20_000).step_by(STEP as usize) {
            let t = Tick {
                now,
                accepted: false,
                transfers: 0,
                switches: None,
                beat: 0,
                stay: true,
            };
            match s.tick(&t) {
                Action::Stay => {}
                Action::RestartM0 => starts.push(now),
                a => panic!("{a:?}"),
            }
        }
        assert_eq!(starts, [5_000, 10_000, 15_000], "limited rate");
    }
}
