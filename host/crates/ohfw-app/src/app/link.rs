// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The link that brings the guitar from DSP 1 to DSP 2. Both DSPs can run and report while
//! nothing arrives over it: only DSP 2 knows, and says so in its load report.
use super::reports::What;
use super::App;

/// So many reports in a row without the blocks of DSP 1, four a second, are a broken link.
const REPORTS: u8 = 2;
/// Starts of DSP 2 in a row that have not mended the link.
const STARTS: u8 = 5;

/// Whether blocks can come from DSP 1: only while it plays a graph.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Sender {
    #[default]
    Silent,
    /// It plays since the last report, which is for a time that it did not play all through.
    Begins,
    Plays,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Link {
    sender: Sender,
    /// Blocks missed and blocks played since the start of DSP 2, in its last report.
    pub(super) seen: (u32, u32),
    /// Bad reports in a row.
    bad: u8,
    /// Starts of DSP 2 since the last good report.
    starts: u8,
}

impl Link {
    /// A report of DSP 2: blocks missed and blocks played since its start.
    // TRLC-LINKS: REQ-FW-309
    fn report(&mut self, (missed, blocks): (u32, u32)) {
        let new = missed.saturating_sub(self.seen.0);
        let period = blocks.saturating_sub(self.seen.1);
        self.seen = (missed, blocks);
        if new > period / 2 {
            self.bad = self.bad.saturating_add(1);
        } else {
            *self = Link {
                seen: self.seen,
                sender: self.sender,
                ..Link::default()
            };
        }
    }

    // TRLC-LINKS: REQ-FW-309
    fn is_broken(&self) -> bool {
        self.bad >= REPORTS && self.starts < STARTS
    }

    /// Whether this report is the one after which no further start is tried.
    // TRLC-LINKS: REQ-FW-310
    fn is_given_up(&self) -> bool {
        self.bad == REPORTS && self.starts == STARTS
    }
}

impl App {
    /// How many of its blocks DSP 2 has missed. They count when DSP 1 has played since the report before.
    // TRLC-LINKS: REQ-FW-309, REQ-FW-310, REQ-FW-339
    pub(super) fn link_report(&mut self, seen: (u32, u32)) {
        let link = &mut self.readings.link;
        if link.sender != Sender::Plays {
            link.seen = seen;
            link.bad = 0;
            if link.sender == Sender::Begins {
                link.sender = Sender::Plays;
            }
            return;
        }
        link.report(seen);
        if link.is_given_up() {
            self.toast("The sound processors do not reach each other: no guitar");
        }
    }

    /// DSP `dsp` stops, or a graph of it begins to play.
    // TRLC-LINKS: REQ-FW-309, REQ-FW-339
    pub(super) fn link_sender(&mut self, dsp: usize, plays: bool) {
        let sender = &mut self.readings.link.sender;
        match (dsp, plays) {
            (0, false) => *sender = Sender::Silent,
            (0, true) if *sender == Sender::Silent => *sender = Sender::Begins,
            _ => {}
        }
    }

    /// Whether DSP `dsp` has to be started again because nothing reaches it over the link.
    // TRLC-LINKS: REQ-FW-309
    pub(super) fn is_cut_off(&self, dsp: usize) -> bool {
        dsp == 1 && self.readings.link.is_broken()
    }

    /// DSP 2 is started again for the link's sake: no sound is suspected.
    // TRLC-LINKS: REQ-FW-309, REQ-FW-257
    pub(super) fn link_restarted(&mut self) {
        let link = self.readings.link;
        self.readings.link = Link {
            starts: link.starts + 1,
            sender: link.sender,
            ..Link::default()
        };
        let text = "The sound processors lost each other: one starts again";
        self.trouble((What::Stopped, self.nav.sel), text.into());
    }
}
