// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Reports of the DSPs, and what happens when a sound makes trouble.
use super::guard::Guard;
use super::link::Link;
use super::nav::Page;
use super::stops::Stops;
use super::{App, FsMode};
use crate::engine::wire::{self, fault, msg, op};
use crate::engine::{Event, LooperState, TAG_PIECE, TAG_RES};
use crate::module::{Body, Item, Size};
use crate::preset::{At, DRUMS};
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// What the DSPs report for the screen and the editor.
#[derive(Clone, Debug, Default)]
pub struct Readings {
    pub tuner: super::pitch::Pitch,
    /// Position and length of the loop in seconds.
    pub looper: (f32, f32),
    /// The step the sequencer plays.
    pub step: Option<u8>,
    /// Load of each DSP in permille: average and peak.
    pub load: [(u16, u16); 2],
    /// How long the last preset took from the player's choice until both DSPs played it, in µs.
    pub load_time: Option<u64>,
    /// Meters of the blocks that have some.
    pub meters: BTreeMap<At, [f32; 4]>,
    /// Blocks that are bypassed because they made trouble.
    pub faults: Vec<At>,
    pub trouble: Vec<Trouble>,
    /// The time served when each DSP reported last.
    heard: [u64; 2],
    pub(super) stops: Stops,
    pub(super) failing: super::failing::Failing,
    pub(super) link: Link,
    pub(super) guard: Guard,
}

/// An engine that runs reports its load four times a second: after so many µs served without a report
/// it has stopped, also when its link still answers.
const SILENT_US: u64 = 600_000;
/// A graph that has been sent plays within this time, in µs, or its DSP is started again.
const LIVE_US: u64 = 3_000_000;

/// What a piece of trouble is, with the numbers of the editor protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A module is bypassed because it took too long, gave no numbers or did not get ready.
    Overrun = 1,
    /// A DSP refused a module.
    Refused = 2,
    /// A DSP stopped and starts again.
    Stopped = 3,
    /// A module became too loud and is bypassed.
    Loud = 4,
}

/// Trouble with a sound, for the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub what: What,
    pub at: At,
    pub text: String,
}

/// Trouble kept until the editor has read it, at most.
const MAX_TROUBLE: usize = 8;

impl Readings {
    /// The meters of a block, silent when it has none.
    // TRLC-LINKS: REQ-FW-258
    pub fn meters_of(&self, at: At) -> &[f32; 4] {
        const SILENT: [f32; 4] = [f32::NEG_INFINITY; 4];
        self.meters.get(&at).unwrap_or(&SILENT)
    }
}

impl App {
    /// A report of DSP `dsp` (0 or 1); what it was, for the log.
    // TRLC-LINKS: REQ-FW-070, REQ-FW-010
    pub fn report(&mut self, dsp: usize, (id, payload): (u32, &[u32])) -> Event {
        self.readings.heard[dsp] = self.engine.served();
        let e = self.engine.report(dsp, id, payload);
        match id {
            msg::NODE_LEVELS => self.levels(dsp, wire::levels(payload)),
            msg::METERS => self.meter(dsp, wire::highest(payload)),
            _ => {}
        }
        match e {
            Event::Guard(state) => self.guard(state),
            e => self.happened(dsp, e),
        }
        e
    }

    // TRLC-LINKS: REQ-FW-070, REQ-FW-010
    fn happened(&mut self, dsp: usize, e: Event) {
        match e {
            Event::Ready {
                selftest,
                stopped_in,
                is_held_low,
            } => {
                self.judge(dsp, stopped_in);
                if dsp == 1 {
                    self.outputs_are(is_held_low);
                }
                self.started(dsp, selftest);
            }
            Event::Tuner { hz, confidence, .. } => self.tuned((hz, confidence)),
            Event::Step { pattern, step } if self.engine.plays_drums(dsp) => {
                self.step_played(pattern, step)
            }
            Event::Looper {
                position, length, ..
            } if self.is_current(1) => {
                self.readings.looper = (position, length);
                self.changed();
            }
            e => self.status(dsp, e),
        }
    }

    // TRLC-LINKS: REQ-FW-257, REQ-FW-263, REQ-FW-268
    fn status(&mut self, dsp: usize, e: Event) {
        match e {
            Event::Load { .. } => self.load(dsp, e),
            Event::GraphLive { .. } => self.graph_live(dsp),
            Event::Meters { slot, values, .. } => self.meters((dsp, slot), values),
            Event::Midi { kind, a, value } => self.source_event(dsp, (kind, a, value)),

            Event::Fault {
                slot,
                reason,
                graph,
            } => self.fault((dsp, slot), (reason, graph)),
            Event::Refused { tag, op, .. } => self.refused((dsp, tag), op),
            _ => port_text(&e).into_iter().for_each(|t| self.toast(t)),
        }
    }

    /// The load report of DSP `dsp`.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-309
    fn load(&mut self, dsp: usize, e: Event) {
        let Event::Load {
            permille,
            peak,
            blocks,
            missed,
            ..
        } = e
        else {
            return;
        };
        self.readings.load[dsp] = (permille, peak);
        if dsp == 1 {
            self.link_report((missed, blocks));
        }
    }

    /// Whether a DSP plays the preset that is shown, not the graph before.
    // TRLC-LINKS: REQ-FW-302
    pub(super) fn is_current(&self, dsp: usize) -> bool {
        self.loaded().is_some() && self.engine.has_changed(dsp)
    }

    /// The block of a node; none while the DSP still plays the graph before.
    // TRLC-LINKS: REQ-FW-302, REQ-FW-257
    fn block_of(&self, node: (usize, u32)) -> Option<At> {
        let is_current = self.is_current(node.0);
        self.engine.now.route.block_of(node).filter(|_| is_current)
    }

    /// The block of a node of the graph sent last, whether it plays yet or not; none while the
    /// graph of the preset has not gone out.
    // TRLC-LINKS: REQ-FW-257, REQ-FW-336
    fn block_sent(&self, node: (usize, u32)) -> Option<At> {
        let is_sent = self.loaded().is_some() && !self.engine.ports[node.0].has_graph();
        self.engine.now.route.block_of(node).filter(|_| is_sent)
    }

    /// Whether the engine of DSP `dsp` has said nothing for too long.
    // TRLC-LINKS: REQ-FW-295
    fn is_silent(&self, dsp: usize) -> bool {
        self.engine.runs(dsp) && self.engine.served() >= self.readings.heard[dsp] + SILENT_US
    }

    /// Whether DSP `dsp` has a graph that does not begin to play: a sound does not finish its
    /// set-up, or the DSP refuses the graph. The DSP itself gives up such a sound earlier, unless
    /// the fault is in what gives up.
    // TRLC-LINKS: REQ-FW-336, REQ-FW-337
    fn is_stuck(&self, dsp: usize) -> bool {
        let is_stuck = self.engine.settles_for(dsp) >= LIVE_US;
        self.engine.runs(dsp) && (is_stuck || self.readings.stops.is_refused(dsp))
    }

    /// Whether DSP `dsp` has to be started again although its link works.
    // TRLC-LINKS: REQ-FW-295, REQ-FW-309, REQ-FW-336
    pub fn has_failed(&self, dsp: usize) -> bool {
        let is_bad = self.is_silent(dsp) || self.is_cut_off(dsp) || self.is_stuck(dsp);
        is_bad || self.has_old_level(dsp)
    }

    /// DSP `dsp` runs. The graph spans both: it is sent when the second one has started, also
    /// after a restart of one of them.
    // TRLC-LINKS: REQ-FW-001, REQ-FW-052, REQ-FW-271, REQ-FW-379
    fn started(&mut self, dsp: usize, selftest: u32) {
        if selftest != 0 {
            self.toast(&format!("Processor {} failed its self-test", dsp + 1));
        }
        if !self.is_fit(dsp, selftest) {
            return self.changed();
        }
        if self.engine.started(dsp) && self.ceased().is_none() {
            self.reload();
        }
    }

    /// The drum sequencer reached `step` of `pattern`.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-003
    fn step_played(&mut self, pattern: u8, step: u8) {
        self.readings.step = Some(step);
        if !self.preset.drums.chain.is_empty() {
            let last = self.preset.drums.patterns.len() as u8 - 1;
            self.seq.pattern = pattern.min(last);
        }
        // the names of the footswitches have their lights beside them, on every page
        if self.nav.page == Page::Sequencer || self.foot.mode == FsMode::Sequencer {
            self.out.redraw = true;
        }
    }

    // TRLC-LINKS: REQ-FW-258
    fn meters(&mut self, node: (usize, u32), values: [f32; 4]) {
        let Some(at) = self.block_of(node) else {
            return;
        };
        self.readings.meters.insert(at, values);
        let shown = matches!(self.nav.page, Page::Home | Page::Edit);
        self.out.redraw |= shown && at == self.nav.sel;
    }

    /// The title of a block's module.
    // TRLC-LINKS: REQ-FW-256, REQ-FW-257
    pub fn block_title(&self, at: At) -> String {
        let Some(b) = self.preset.block(at) else {
            return String::new();
        };
        let known = self.library.get(&b.module.id);
        known.map_or_else(|| short(&b.module.name), |i| i.title.clone())
    }

    /// The engine bypassed a node: its block, or both parts of a sound that has the whole unit.
    // TRLC-LINKS: REQ-FW-132, REQ-FW-257
    fn fault(&mut self, node: (usize, u32), (reason, graph): (u32, u32)) {
        if reason == fault::VOLUME {
            return self.toast("A sound has damaged the volume: it comes in again");
        }
        if graph != self.engine.now.route.graph_tag() {
            return; // a late report of the graph before says nothing about this one
        }
        // a sound that does not get ready is reported before its graph plays
        let at = match reason {
            fault::SET_UP => self.block_sent(node),
            _ => self.block_of(node),
        };
        let Some(at) = at else {
            return;
        };
        let (what, why) = trouble(reason);
        self.silence((what, at), why);
        if what == What::Loud {
            self.open_soon();
        }
    }

    /// Bypass a block that makes trouble, and say why.
    // TRLC-LINKS: REQ-FW-257
    pub(super) fn silence(&mut self, (what, at): (What, At), why: &str) {
        if !self.readings.faults.contains(&at) {
            self.readings.faults.push(at);
        }
        self.engine.silence(at);
        let title = self.block_title(at);
        self.trouble((what, at), format!("{title} {why}: bypassed"));
    }

    /// An operation was refused. A graph's nodes are tagged with their slot + 1.
    // TRLC-LINKS: REQ-FW-263, REQ-FW-279, REQ-FW-337, REQ-FW-397
    fn refused(&mut self, (dsp, tag): (usize, u32), op: u8) {
        if op == op::GRAPH_END {
            return self.graph_refused(dsp);
        }
        if tag & TAG_PIECE != 0 {
            return; // the end of the resource is refused as well
        }
        if tag & TAG_RES != 0 {
            return self.refused_data((dsp, tag & 0xFF));
        }
        // a late answer to a node of the graph before says nothing about this one
        let Some(slot) = self.engine.now.route.slot(tag) else {
            return;
        };
        let at = self.engine.now.route.block_of((dsp, slot));
        match at {
            Some(at) => self.refused_block(at),
            None => self.toast("The preset could not be loaded"),
        }
    }

    /// A DSP refused a node of a block: the graph is sent without its sound.
    // TRLC-LINKS: REQ-FW-263, REQ-FW-279, REQ-FW-376
    fn refused_block(&mut self, at: At) {
        let title = self.block_title(at);
        self.trouble((What::Refused, at), format!("{title} could not be loaded"));
        match self.open_at(at).map(|o| (o.module.size, o.item.id)) {
            Some((Size::Unit, _)) => self.undo_load(),
            Some((_, id)) => self.leave_out_refused(id),
            None => {}
        }
    }

    /// A DSP refused resource `id`. The part of a sound that has the whole unit stops the preset;
    /// without another sound the rest plays, and its node is refused in turn.
    // TRLC-LINKS: REQ-FW-279, REQ-FW-263
    fn refused_data(&mut self, (dsp, id): (usize, u32)) {
        let item = self.engine.now.route.item(dsp, id);
        let item = item.and_then(|i| self.library.get(&i));
        let is_whole = |i: &&Item| matches!(&i.body, Body::Module(m) if m.size == Size::Unit);
        let Some(i) = item.filter(is_whole) else {
            return;
        };
        let text = format!("{} could not be loaded", i.title);
        self.give_up(&text);
    }

    /// Tell the player and the editor.
    // TRLC-LINKS: REQ-FW-257
    pub(super) fn trouble(&mut self, (what, at): (What, At), text: String) {
        self.toast(&text);
        if self.readings.trouble.len() < MAX_TROUBLE {
            self.readings.trouble.push(Trouble { what, at, text });
        }
    }

    /// Whether the preset plays drums.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-064
    pub fn has_drums(&self) -> bool {
        !self.preset.parts[DRUMS as usize].is_empty()
    }

    /// State of the looper.
    // TRLC-LINKS: REQ-FW-074
    pub fn loop_state(&self) -> LooperState {
        self.engine.now.looper
    }
}

/// The last part of a module's name: "org.name.big-muffler" is "big-muffler".
// TRLC-LINKS: REQ-FW-256
fn short(name: &str) -> String {
    name.rsplit(['.', '/']).next().unwrap_or(name).into()
}

/// What the player reads when the outputs lost their place. The DSP starts its port anew eight times; then it stays
/// silent until it is reset (docs/dsp-protocol.md).
// TRLC-LINKS: REQ-FW-498
fn port_text(e: &Event) -> Option<&'static str> {
    match e {
        Event::Port { before: 0..=7 } => {
            Some("The outputs were out of step: the sound comes in again")
        }
        Event::Port { .. } => Some("The outputs do not stay in step: switch the unit off and on"),
        _ => None,
    }
}

/// What a node has done, by the reason in its report.
// TRLC-LINKS: REQ-FW-257
fn trouble(reason: u32) -> (What, &'static str) {
    match reason {
        fault::NO_NUMBER => (What::Overrun, "gave no usable signal"),
        fault::LOUD => (What::Loud, "became too loud"),
        fault::SET_UP => (What::Overrun, "did not get ready"),
        _ => (What::Overrun, "took too long"),
    }
}
