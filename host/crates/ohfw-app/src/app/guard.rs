// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the unit does about the guard on the outputs. While it holds the output down the levels of
//! the sounds are watched, and the one that adds most to the level gets a mark. When it shuts, the
//! sound that is too loud is bypassed and the guard opened, also when a DSP has bypassed the sound.
use super::growth::Watch;
use super::loudness::{self, Reading};
use super::reports::What;
use super::App;
use crate::engine::wire::Levels;
use crate::engine::GuardState;
use crate::preset::{At, GUITAR, PARTS};
use alloc::vec::Vec;
use soundpack::limits::CEILING_PERCENT;

/// A peak that the guard holds down by 6 dB.
const LIMITED: f32 = 2.0 * CEILING_PERCENT as f32 / 100.0;
/// So long the levels of both DSPs are waited for, in µs.
const ANSWER_US: u64 = 200_000;
/// Time from one question for the levels to the next while the guard holds, in µs.
const POLL_US: u64 = 500_000;
/// The mark of a limited output stands for so long after the last peak, in µs.
const MARK_US: u64 = 1_000_000;
/// A guard that stays open for so long has been opened to good effect, in µs.
const GOOD_US: u64 = 10_000_000;
/// The guard is opened so long after the bypass, in µs. What is still on its way from the sound
/// must not come through: the guard would turn it down, and the rest with it for a second.
const FADED_US: u64 = 40_000;
/// The guard is opened so many times in a row.
const OPENINGS: u8 = 3;

#[derive(Clone, Debug, Default)]
pub struct Guard {
    state: GuardState,
    /// When the levels were asked for, until something has been done with the answers.
    asked: Option<u64>,
    /// When they were asked for last.
    polled: u64,
    levels: [Option<Vec<Levels>>; 2],
    /// The sound that adds most to the level, and until when the mark stands.
    adds_most: Option<At>,
    /// Which sounds grow by themselves while the guard holds.
    watch: Watch,
    /// The mean square of the guitar.
    guitar: f32,
    limited_until: u64,
    openings: u8,
    /// When to open it.
    opens: Option<u64>,
    /// When it was opened last.
    opened: u64,
    /// It stays shut until another graph plays.
    is_given_up: bool,
}

impl Guard {
    /// The level of a block now and before; none when no node of it has told one.
    // TRLC-LINKS: REQ-FW-319
    fn level(&self, slots: &[(usize, u32)]) -> Option<&Levels> {
        let of = |(dsp, slot): &(usize, u32)| {
            let mut levels = self.levels[*dsp].iter().flatten();
            levels.find(|l| l.slot == *slot)
        };
        let answers = slots.iter().filter_map(of);
        answers.max_by(|a, b| a.now.total_cmp(&b.now))
    }

    /// Whether it is time to ask for the levels.
    // TRLC-LINKS: REQ-FW-319, REQ-FW-335
    fn is_due(&self, now: u64) -> bool {
        match self.state {
            GuardState::Open => false,
            GuardState::Holds => now >= self.polled + POLL_US,
            GuardState::Shut => true,
        }
    }

    /// Whether the answers are there, or not to be expected any more.
    // TRLC-LINKS: REQ-FW-330
    fn is_answered(&self, since: u64, now: u64) -> bool {
        self.levels.iter().all(Option::is_some) || now >= since + ANSWER_US
    }
}

impl App {
    /// The guard reports a change.
    // TRLC-LINKS: REQ-FW-319, REQ-FW-330, REQ-FW-335
    pub(super) fn guard(&mut self, state: GuardState) {
        let guard = &mut self.readings.guard;
        guard.state = state;
        guard.asked = None;
        if state != GuardState::Holds {
            guard.watch = Watch::default();
        }
    }

    /// The guard of a new graph is open.
    // TRLC-LINKS: REQ-FW-331
    pub(super) fn guard_is_new(&mut self, dsp: usize) {
        if dsp == 1 {
            self.readings.guard = Guard::default();
        }
    }

    /// The levels of the nodes of a DSP.
    // TRLC-LINKS: REQ-FW-319
    pub(super) fn levels(&mut self, dsp: usize, levels: Vec<Levels>) {
        self.readings.guard.levels[dsp] = Some(levels);
    }

    /// The level of the guitar from DSP 1, or the peak of the sum of all parts from DSP 2.
    // TRLC-LINKS: REQ-FW-335, REQ-FW-499
    pub(super) fn meter(&mut self, dsp: usize, [peak, rms]: [f32; 2]) {
        if dsp == 0 {
            self.readings.guard.guitar = rms * rms;
            return;
        }
        let guard = &mut self.readings.guard;
        if peak > LIMITED && guard.state == GuardState::Holds {
            self.out.redraw |= self.now >= guard.limited_until;
            guard.limited_until = self.now + MARK_US;
        }
    }

    /// Whether the guard holds the output down by more than 6 dB.
    // TRLC-LINKS: REQ-FW-335
    pub fn is_limited(&self) -> bool {
        self.now < self.readings.guard.limited_until
    }

    /// The sound that makes the output so loud that it is limited.
    // TRLC-LINKS: REQ-FW-335
    pub fn limits(&self) -> Option<At> {
        self.readings.guard.adds_most.filter(|_| self.is_limited())
    }

    /// Ask for the levels when the guard has something to do, and act when they are there. While
    /// the graph before still plays its nodes are not known: then this waits.
    // TRLC-LINKS: REQ-FW-319, REQ-FW-330, REQ-FW-335
    pub(super) fn watch_guard(&mut self) {
        self.end_of_mark();
        self.open_guard();
        let plays = self.engine.is_up() && [0, 1].iter().all(|d| self.is_current(*d));
        let guard = &mut self.readings.guard;
        match guard.asked {
            _ if !plays => {}
            None if guard.is_due(self.now) => {
                (guard.asked, guard.polled) = (Some(self.now), self.now);
                guard.levels = [None, None];
                self.engine.ask_levels();
            }
            Some(t) if guard.is_answered(t, self.now) => {
                guard.asked = None;
                self.act_on_levels();
            }
            _ => {}
        }
    }

    // TRLC-LINKS: REQ-FW-335
    fn end_of_mark(&mut self) {
        if self.readings.guard.limited_until > 0 && !self.is_limited() {
            self.readings.guard.limited_until = 0;
            self.changed();
        }
    }

    // TRLC-LINKS: REQ-FW-319, REQ-FW-335
    fn act_on_levels(&mut self) {
        let chains = [0, 1, 2].map(|p| self.levels_of(p));
        match self.readings.guard.state {
            GuardState::Shut => self.guard_shut(loudness::too_loud(&chains)),
            // of a DSP that has not answered nothing is known
            _ if self.readings.guard.levels.iter().any(Option::is_none) => {}
            _ => self.guard_holds(&chains),
        }
    }

    /// The guard has shut: bypass the sound at fault and open it, but not for ever.
    // TRLC-LINKS: REQ-FW-319, REQ-FW-330, REQ-FW-331, REQ-FW-377
    fn guard_shut(&mut self, loud: Option<At>) {
        self.readings.guard.state = GuardState::Open;
        if self.is_silenced() {
            return;
        }
        if let Some(at) = loud {
            self.silence((What::Loud, at), "became too loud");
        }
        let guard = &mut self.readings.guard;
        if self.now >= guard.opened + GOOD_US {
            guard.openings = 0;
        }
        if guard.openings == OPENINGS {
            guard.is_given_up = true;
            return self.changed();
        }
        guard.openings += 1;
        self.open_soon();
        if loud.is_none() {
            self.toast("The output became too loud: turn a level down");
        }
    }

    /// A sound that was too loud is bypassed: open the guard when it has faded out. Otherwise what
    /// is left would come back slowly from where the guard holds it.
    // TRLC-LINKS: REQ-FW-330, REQ-FW-334, REQ-FW-377
    pub(super) fn open_soon(&mut self) {
        let opens = self.now + FADED_US;
        self.readings.guard.opens = Some(opens).filter(|_| !self.is_silenced());
    }

    /// Open the guard when what the bypassed sound gave out last has gone.
    // TRLC-LINKS: REQ-FW-330
    fn open_guard(&mut self) {
        let guard = &mut self.readings.guard;
        if guard.opens.is_some_and(|t| self.now >= t) {
            guard.opens = None;
            guard.opened = self.now;
            self.engine.open_guard();
        }
    }

    /// The guard holds: look for the sound that adds most, and bypass one that grows by itself.
    // TRLC-LINKS: REQ-FW-335, REQ-FW-499
    fn guard_holds(&mut self, chains: &[Vec<Reading>; PARTS]) {
        if let Some(at) = self.grows(chains) {
            self.silence((What::Loud, at), "became too loud");
            self.open_soon();
        }
        let adds_most = loudness::adds_most(chains);
        let last = core::mem::replace(&mut self.readings.guard.adds_most, adds_most);
        self.out.redraw |= last != adds_most && self.is_limited();
    }

    /// The sound that grows by itself. One that a switch lets hold its level is not watched.
    // TRLC-LINKS: REQ-FW-499
    fn grows(&mut self, chains: &[Vec<Reading>; PARTS]) -> Option<At> {
        let guitar = self.readings.guard.guitar;
        let input = |part| if part == GUITAR { guitar } else { 0.0 };
        let all = (0..).zip(chains);
        let levels = all.flat_map(|(part, chain)| loudness::in_and_out(chain, input(part)));
        let route = &self.engine.now.route;
        let is_held = |at| route.nodes(at).is_some_and(|n| n.held != 0);
        let watched: Vec<_> = levels.filter(|(at, _)| !is_held(*at)).collect();
        self.readings.guard.watch.add(&watched)
    }

    /// Whether the outputs stay silent because everything tried left them too loud.
    // TRLC-LINKS: REQ-FW-331
    pub fn is_silenced(&self) -> bool {
        self.readings.guard.is_given_up
    }

    /// The blocks of a part that are on, in the order of the signal, with their levels.
    // TRLC-LINKS: REQ-FW-319
    fn levels_of(&self, part: usize) -> Vec<Reading> {
        let nodes = (0..).zip(&self.engine.now.route.parts[part]);
        let reading = |(i, slots): (u8, &[(usize, u32)])| {
            let l = self.readings.guard.level(slots)?;
            Some(Reading {
                at: (part as u8, i),
                now: l.now,
                before: l.before,
            })
        };
        let on = nodes.filter(|(_, n)| n.on);
        on.filter_map(|(i, n)| reading((i, &n.slots))).collect()
    }
}
