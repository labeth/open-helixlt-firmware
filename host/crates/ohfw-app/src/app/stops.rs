// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the unit does about a DSP that has stopped: the sounds that may be the reason are left
//! out, so that the preset comes back.
use super::failing::Reason;
use super::reports::What;
use super::App;
use crate::engine::graph::Nodes;
use crate::engine::StoppedIn;
use crate::preset::ItemId;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// Stops within so many µs have one reason: three come from the sounds of the preset.
const AGAIN_US: u64 = 60_000_000;
const STOPS: usize = 3;
/// A DSP that has refused a graph so many times is started again.
const REFUSALS: u8 = 2;
/// Both DSPs stopping within so many µs is one incident: a sound may run on both.
const TOGETHER_US: u64 = 1_000_000;

/// What a DSP had when it stopped. The reason is judged when it runs again, because its first
/// report may name the node.
#[derive(Clone, Debug)]
struct Stop {
    /// Its nodes that belong to sounds: slot and sound.
    nodes: Vec<(u32, ItemId)>,
    /// Whether it had its whole graph.
    has_graph: bool,
    /// The sound that was added last, when it can be the reason.
    added: Option<ItemId>,
    /// The other DSP stopped just before: that stop is the one that counts.
    is_told: bool,
    preset: Reason,
    /// No sound of the library played.
    is_bare: bool,
}

impl Stop {
    /// The sound of the node in which the DSP stopped. Without its whole graph the DSP may have
    /// played the graph before, but a node is set up in the new one only.
    // TRLC-LINKS: REQ-FW-311
    fn culprit(&self, node: Option<StoppedIn>) -> Option<ItemId> {
        let node = node.filter(|n| self.has_graph || n.is_init)?;
        let found = self.nodes.iter().find(|(slot, _)| *slot == node.slot);
        found.map(|(_, id)| *id)
    }

    /// The sounds that played.
    // TRLC-LINKS: REQ-FW-301
    fn sounds(&self) -> Vec<ItemId> {
        let nodes = self.nodes.iter().filter(|_| self.has_graph);
        nodes.map(|(_, id)| *id).collect()
    }
}

/// A stop without a single suspect: when, with which preset, and the sounds that played on that DSP.
#[derive(Clone, Debug)]
struct Counted {
    at: u64,
    preset: u32,
    sounds: Vec<ItemId>,
}

/// What has to be done after a stop without a single suspect.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    /// Nothing but the start.
    Again,
    /// Leave out the sounds of this preset.
    Preset,
    /// Leave out all sounds: the stops came with several presets.
    Sounds,
}

/// The stops of the last time.
#[derive(Clone, Debug, Default)]
pub struct Stops {
    /// The DSP that stopped last, and when; not one that went with it.
    last: Option<(usize, u64)>,
    /// Those without a single suspect.
    counted: Vec<Counted>,
    /// When the last of them was, also when it is not among them any more.
    before: Option<u64>,
    /// The sounds that played at each of three stops.
    suspects: Vec<ItemId>,
    /// How often each DSP has refused the graph since one played, and of which preset.
    refusals: [(u8, u32); 2],
    /// Stops of each DSP that are to be judged.
    open: [Option<Stop>; 2],
}

impl Stops {
    /// Whether the other DSP stopped just before this one: that stop has been told and counted.
    // TRLC-LINKS: REQ-FW-301, REQ-FW-266
    fn is_told(&mut self, dsp: usize, now: u64) -> bool {
        let with = |(d, t): (usize, u64)| d != dsp && now < t + TOGETHER_US;
        let told = self.last.is_some_and(with);
        if !told {
            self.last = Some((dsp, now));
        }
        told
    }

    /// Whether a DSP has refused the graph a second time.
    // TRLC-LINKS: REQ-FW-337
    pub fn is_refused(&self, dsp: usize) -> bool {
        self.refusals[dsp].0 >= REFUSALS
    }

    /// DSP `dsp` has refused the graph of `preset`; one refusal for each of two presets is no
    /// second one.
    // TRLC-LINKS: REQ-FW-337
    fn refuse(&mut self, dsp: usize, preset: u32) {
        let (n, before) = self.refusals[dsp];
        self.refusals[dsp] = (if before == preset { n + 1 } else { 1 }, preset);
    }

    /// The graph plays on DSP `dsp`.
    // TRLC-LINKS: REQ-FW-337
    pub fn is_taken(&mut self, dsp: usize) {
        self.refusals[dsp].0 = 0;
    }

    /// Whether there was a stop without a suspect shortly before the one at `now`.
    // TRLC-LINKS: REQ-FW-339
    fn is_second(&mut self, now: u64) -> bool {
        self.before.replace(now).is_some_and(|t| now < t + AGAIN_US)
    }

    /// Count a stop: the third in a short time has a consequence.
    // TRLC-LINKS: REQ-FW-301, REQ-FW-338
    fn count(&mut self, stop: Counted) -> Verdict {
        let (now, preset) = (stop.at, stop.preset);
        self.counted.retain(|c| now < c.at + AGAIN_US);
        self.counted.push(stop);
        if self.counted.len() < STOPS {
            return Verdict::Again;
        }
        let stops = core::mem::take(&mut self.counted);
        if stops.iter().all(|c| c.preset == preset) {
            return Verdict::Preset;
        }
        let mut stops = stops.into_iter();
        self.suspects = stops.next().map(|c| c.sounds).unwrap_or_default();
        for c in stops {
            self.suspects.retain(|id| c.sounds.contains(id));
        }
        Verdict::Sounds
    }
}

impl App {
    /// DSP `dsp` refused the end of the graph, and nothing plays there: send it once more. No sound
    /// is suspected, as the graph is the unit's own work.
    // TRLC-LINKS: REQ-FW-337
    pub(super) fn graph_refused(&mut self, dsp: usize) {
        let preset = Reason::of(&self.preset_in_dsps());
        self.readings.stops.refuse(dsp, preset.sounds);
        if !self.readings.stops.is_refused(dsp) {
            self.reload();
        }
    }

    /// DSP `dsp` has stopped and is started again, unless the DSPs were given up.
    // TRLC-LINKS: REQ-FW-266, REQ-FW-052, REQ-FW-309, REQ-FW-339, REQ-FW-410
    pub fn stopped(&mut self, dsp: usize) {
        let (nodes, preset) = (self.nodes_on_dsp(dsp), self.preset_in_dsps());
        let has_graph = !self.engine.ports[dsp].has_graph();
        let is_cut_off = self.is_cut_off(dsp);
        let is_unclean = self.is_unclean(dsp);
        let has_old_level = self.has_old_level(dsp);
        self.engine.starting(dsp);
        self.link_sender(dsp, false);
        self.source_gone(dsp);
        self.readings.step = None;
        if is_unclean {
            // no sound is suspected: this start is the unit's own wish
            return self.readings.stops.is_taken(dsp);
        }
        if is_cut_off {
            return self.link_restarted();
        }
        if has_old_level {
            return self.toast("The sound processors start with the new level");
        }
        if self.is_left_alone(dsp) {
            return;
        }
        let stops = &mut self.readings.stops;
        let is_told = stops.is_told(dsp, self.now);
        let is_refused = stops.is_refused(dsp);
        stops.is_taken(dsp);
        let stop = Stop {
            nodes,
            has_graph,
            added: if is_told || is_refused {
                None
            } else {
                self.suspect(dsp)
            },
            is_told,
            preset: Reason::of(&preset),
            is_bare: self.is_bare(&preset),
        };
        self.readings.stops.open[dsp] = Some(stop);
        self.toast("A processor stopped and starts again");
    }

    /// DSP `dsp` runs again after a stop. The sound in which it stopped is held back; when that
    /// is not known, the one that was added last.
    // TRLC-LINKS: REQ-FW-266, REQ-FW-301, REQ-FW-311
    pub(super) fn judge(&mut self, dsp: usize, node: Option<StoppedIn>) {
        let Some(stop) = self.readings.stops.open[dsp].take() else {
            return;
        };
        match stop.culprit(node).or(stop.added) {
            Some(id) => self.hold_back(id),
            None if stop.is_told => {}
            None => self.stopped_by_any(dsp, &stop),
        }
    }

    // TRLC-LINKS: REQ-FW-266, REQ-FW-311
    fn hold_back(&mut self, id: ItemId) {
        self.hold(&id);
        self.save_trust();
        let place = self.preset.blocks().find(|(_, b)| b.module.id == id);
        let at = place.map_or(self.nav.sel, |(at, _)| at);
        let text = format!("{} stopped the engine: held back", self.titles(&[id]));
        self.trouble((What::Stopped, at), text);
    }

    // TRLC-LINKS: REQ-FW-266, REQ-FW-413
    fn hold(&mut self, id: &ItemId) {
        if let Some(i) = self.library.get(id) {
            self.settings.hold(i.as_held());
        }
    }

    /// The sound that was added last, when it can have stopped DSP `dsp`: it plays, and is not
    /// known to run on the other DSP only.
    // TRLC-LINKS: REQ-FW-266
    fn suspect(&mut self, dsp: usize) -> Option<ItemId> {
        let id = self.nav.added?;
        let (at, _) = self.preset.blocks().find(|(_, b)| b.module.id == id)?;
        let mut nodes = self.engine.now.route.nodes(at).into_iter();
        if nodes.any(|n| !n.slots.is_empty() && n.slots.iter().all(|s| s.0 != dsp)) {
            return None;
        }
        self.nav.added = None;
        Some(id)
    }

    /// No single sound is suspected of a stop. A DSP that stops without any sound soon after
    /// another stop is given up.
    // TRLC-LINKS: REQ-FW-301, REQ-FW-338, REQ-FW-339
    fn stopped_by_any(&mut self, dsp: usize, stop: &Stop) {
        let is_second = self.readings.stops.is_second(self.now);
        if self.has_ceased() || stop.is_bare && is_second {
            return self.cease(dsp);
        }
        match self.verdict(stop) {
            Verdict::Again => {
                self.stop_trouble("A processor stopped and starts again".into());
            }
            Verdict::Preset => self.leave_out(&stop.preset),
            Verdict::Sounds => {
                self.library.safe_start = true;
                let text =
                    "Three stops of a processor: the sounds are off. Footswitch 1 turns them on";
                self.stop_trouble(text.into());
            }
        }
    }

    /// One stop is enough for a preset that is known to fail.
    // TRLC-LINKS: REQ-FW-301, REQ-FW-338
    fn verdict(&mut self, stop: &Stop) -> Verdict {
        let preset = stop.preset.sounds;
        if !stop.is_bare && self.settings.failing.contains(&preset) {
            return Verdict::Preset;
        }
        self.readings.stops.count(Counted {
            at: self.now,
            preset,
            sounds: stop.sounds(),
        })
    }

    /// Tell the player about a stop.
    // TRLC-LINKS: REQ-FW-301, REQ-FW-338, REQ-FW-339
    pub(super) fn stop_trouble(&mut self, text: String) {
        self.trouble((What::Stopped, self.nav.sel), text);
    }

    /// Use the sounds of the library again after a safe start or repeated stops, but not those
    /// that played at each of the stops: each of them has to be allowed.
    // TRLC-LINKS: REQ-FW-304
    pub fn sounds_on(&mut self) {
        let suspects = core::mem::take(&mut self.readings.stops.suspects);
        for id in &suspects {
            self.hold(id);
        }
        self.library.safe_start = false;
        self.save_trust();
        let text = match suspects[..] {
            [] => "The sounds are on".into(),
            _ => format!("The sounds are on, without: {}", self.titles(&suspects)),
        };
        self.toast(&text);
        self.reload();
    }

    /// The nodes of the preset's sounds on DSP `dsp`: slot and sound.
    // TRLC-LINKS: REQ-FW-301, REQ-FW-311
    fn nodes_on_dsp(&self, dsp: usize) -> Vec<(u32, ItemId)> {
        if self.loaded().is_none() {
            return Vec::new(); // the graph is that of the preset before
        }
        let route = &self.engine.now.route;
        let of = |at| {
            let block = self.preset.block(at)?;
            Some((route.nodes(at)?, block.module.id))
        };
        let slots = |(n, id): (&Nodes, ItemId)| {
            let here = n.slots.iter().filter(|s| s.0 == dsp);
            here.map(|s| (s.1, id)).collect::<Vec<_>>()
        };
        route.blocks().filter_map(of).flat_map(slots).collect()
    }

    /// DSP `dsp` could not be started again. The other one goes on with its sounds, but the
    /// outputs are at DSP 2 and the guitar comes in at DSP 1.
    // TRLC-LINKS: REQ-FW-308
    pub fn not_started(&mut self, dsp: usize) {
        self.toast(match dsp {
            0 => "Sound processor 1 does not start: no guitar, presets do not change",
            _ => "Sound processor 2 does not start: no audio",
        });
    }

    // TRLC-LINKS: REQ-FW-266, REQ-FW-304
    fn titles(&self, ids: &[ItemId]) -> String {
        let items = ids.iter().filter_map(|id| self.library.get(id));
        let titles: Vec<&str> = items.map(|i| i.title.as_str()).collect();
        titles.join(", ")
    }
}
