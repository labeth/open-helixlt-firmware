// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The load split: which blocks run on DSP 1. Each part is a chain; its first blocks may run
//! on DSP 1, the rest runs on DSP 2, where the mixer is. Every split is tried, and the one with
//! the lowest worst load among those that fit is taken. A large module has its DSP to itself.
use alloc::string::String;
use alloc::vec::Vec;
use soundpack::limits;

/// What a sound takes of the time a DSP has for sounds, in thousandths (of the DSP with the most
/// room, as in Sound Studio).
// TRLC-LINKS: REQ-FW-134, REQ-FW-275
pub fn share(cycles: u32) -> u32 {
    let room = limits::free(0).max(limits::free(1));
    (cycles as u64 * 1000).div_ceil(room as u64) as u32
}

/// What the unit runs beside the sounds only while the player uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Tuner,
    Looper,
    Metronome,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Tuner, Tool::Looper, Tool::Metronome];
    /// The DSP it runs on, and its cycles.
    // TRLC-LINKS: REQ-FW-135
    pub fn cost(self) -> (usize, u32) {
        [
            (0, limits::TUNER),
            (1, limits::LOOPER),
            (1, limits::METRONOME),
        ][self as usize]
    }
    // TRLC-LINKS: REQ-FW-135
    pub fn name(self) -> &'static str {
        ["tuner", "looper", "metronome"][self as usize]
    }
}

/// What splitting a part over the DSPs costs in the comparison: it plays a little later.
const MOVED: u32 = 20_000;
/// A MIDI source and its instrument on different DSPs: notes take the way over the host.
const APART: u32 = 100_000;
/// A large module on DSP 2, where the mixer runs.
const LARGE_LAST: u32 = 50_000;

/// What a block needs. A block that does not play needs nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Need {
    pub cycles: u32,
    /// Nodes in the graph: one for each run, and one that mixes its input.
    pub nodes: u32,
    /// Number of its module (blocks of one module share the code), below 32.
    pub module: Option<u8>,
    /// Internal memory of this block alone.
    pub state: u32,
    /// Sends notes to the part in [`Job::plays`].
    pub is_source: bool,
    /// No other module may be on its DSP.
    pub is_large: bool,
    pub items: Items,
}

/// Nodes that a graph of the DSPs has at most (ENGINE_MAX_NODES of dsp/engine/engine.h).
pub const NODES: u32 = 32;
/// The nodes that are always there. DSP 1: tuner, guitar to DSP 2, USB to DSP 2 and the guitar to USB; DSP 2:
/// looper, three strips, USB, metronome, guard and three pairs of outputs.
const FIXED_NODES: [u32; 2] = [4, 10];

/// How many nodes play a neural model, and how many an impulse response.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Items {
    pub models: u32,
    pub responses: u32,
}

impl Items {
    // TRLC-LINKS: REQ-FW-290
    fn plus(self, o: Items) -> Items {
        Items {
            models: self.models + o.models,
            responses: self.responses + o.responses,
        }
    }
}

/// Code and internal memory of one module.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shared {
    pub code: u32,
    pub data: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Job {
    pub chains: [Vec<Need>; 3],
    pub modules: Vec<Shared>,
    /// The part whose first block a MIDI source plays.
    pub plays: Option<u8>,
    /// Name of a large module, for the message.
    pub large: String,
}

/// How a refusal begins that has too many nodes with an item: only a sound with one makes room.
pub const TOO_MANY_ITEMS: [&str; 2] = ["Too many neural models", "Too many impulse responses"];

/// Use of one DSP.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    /// With the engine's own.
    pub cycles: u32,
    /// What the engine takes of them.
    pub engine: u32,
    pub nodes: u32,
    pub code: u32,
    pub internal: u32,
    pub items: Items,
}

impl Load {
    // TRLC-LINKS: REQ-FW-262
    pub fn permille(&self) -> u16 {
        (self.cycles as u64 * 1000 / limits::BLOCK as u64).min(9999) as u16
    }
    /// Which resource is over its limit, by how much (1000: exactly full), and the limit of one that is counted
    /// in nodes, else 0.
    // TRLC-LINKS: REQ-FW-263, REQ-FW-290
    fn worst(&self) -> (u32, &'static str, u32) {
        let of = |v: u32, max: u32| (v as u64 * 1000).div_ceil(max as u64) as u32;
        let sounds = self.cycles.saturating_sub(self.engine);
        let cycles = (
            of(sounds, limits::FULL - self.engine),
            "Too much processor time",
            0,
        );
        let code = (
            of(self.code, limits::CODE_WORDS),
            "Too much program memory",
            0,
        );
        let internal = (
            of(self.internal, limits::INTERNAL_WORDS),
            "Too much sound memory",
            0,
        );
        let (models, responses) = (self.items.models, self.items.responses);
        let models = (
            of(models, limits::MODEL_NODES),
            TOO_MANY_ITEMS[0],
            limits::MODEL_NODES,
        );
        let responses = (
            of(responses, limits::IR_NODES),
            TOO_MANY_ITEMS[1],
            limits::IR_NODES,
        );
        let nodes = (of(self.nodes, NODES), "Too many sounds for a processor", 0);
        [cycles, nodes, code, internal, models, responses]
            .into_iter()
            .max_by_key(|w| w.0)
            .unwrap_or(cycles)
    }
}

/// The chosen split: blocks of each part on DSP 1, and the use of both DSPs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Split {
    pub first: [u8; 3],
    pub loads: [Load; 2],
}

impl Split {
    /// Load of each DSP in thousandths of a block.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-262
    pub fn permille(&self) -> [u16; 2] {
        self.loads
            .map(|l| (l.cycles / (limits::BLOCK / 1000)) as u16)
    }
    /// The split, or what it has too much of.
    // TRLC-LINKS: REQ-FW-263
    pub fn checked(self) -> Result<Split, String> {
        let (over, what, most) = self.loads[0].worst().max(self.loads[1].worst());
        if over <= 1000 {
            return Ok(self);
        }
        Err(match most {
            0 => alloc::format!("{what} ({} %)", over.div_ceil(10)),
            _ => alloc::format!(
                "{what} ({} on a processor, {most} at most)",
                over * most / 1000
            ),
        })
    }
}

/// Sums over the first blocks of a chain.
#[derive(Clone, Copy, Default)]
struct Run {
    cycles: u32,
    nodes: u32,
    state: u32,
    /// Bit k: module k is in it.
    modules: u32,
    blocks: u32,
    large: bool,
    items: Items,
}

impl Run {
    // TRLC-LINKS: REQ-FW-262
    fn with(self, n: &Need) -> Run {
        self.plus(Run {
            cycles: n.cycles,
            nodes: n.nodes,
            state: n.state,
            modules: n.module.map_or(0, |m| 1 << m),
            blocks: n.module.is_some() as u32,
            large: n.is_large,
            items: n.items,
        })
    }
    // TRLC-LINKS: REQ-FW-262
    fn plus(self, o: Run) -> Run {
        Run {
            cycles: self.cycles.saturating_add(o.cycles),
            nodes: self.nodes + o.nodes,
            state: self.state.saturating_add(o.state),
            modules: self.modules | o.modules,
            blocks: self.blocks + o.blocks,
            large: self.large | o.large,
            items: self.items.plus(o.items),
        }
    }
}

/// For each number of blocks on DSP 1: what is there, and what is on DSP 2.
// TRLC-LINKS: REQ-FW-262
fn cuts(chain: &[Need]) -> Vec<[Run; 2]> {
    let sum = |c: &[Need]| c.iter().fold(Run::default(), |r, n| r.with(n));
    (0..=chain.len())
        .map(|k| [sum(&chain[..k]), sum(&chain[k..])])
        .collect()
}

impl Job {
    // TRLC-LINKS: REQ-FW-262
    fn load(&self, r: Run, dsp: usize) -> Load {
        let fixed = limits::ENGINE[dsp];
        let here = (0..)
            .zip(&self.modules)
            .filter(|(k, _)| r.modules & 1u32 << k != 0);
        let (code, data) = here.fold((0, 0), |a, (_, m)| (a.0 + m.code, a.1 + m.data));
        Load {
            cycles: fixed.saturating_add(r.cycles),
            engine: fixed,
            nodes: FIXED_NODES[dsp] + r.nodes,
            code,
            internal: r.state.saturating_add(data),
            items: r.items,
        }
    }

    /// Whether a large module shares its DSP.
    // TRLC-LINKS: REQ-FW-267
    fn is_crowded(r: &Run) -> bool {
        r.large && r.blocks > 1
    }

    /// Whether the MIDI source is on another DSP than the instrument it plays.
    // TRLC-LINKS: REQ-FW-268
    fn apart(&self, first: [u8; 3]) -> bool {
        let source = self.chains[0].iter().position(|n| n.is_source);
        let (Some(s), Some(p)) = (source, self.plays) else {
            return false;
        };
        let source_first = s < first[0] as usize;
        source_first != (first[p as usize % 3] > 0)
    }

    /// The loads of a split and its rank: the lowest is the best.
    // TRLC-LINKS: REQ-FW-262, REQ-FW-267
    fn rate(&self, first: [u8; 3], runs: [[Run; 2]; 3]) -> Rated {
        let on = [0, 1].map(|d: usize| runs[0][d].plus(runs[1][d]).plus(runs[2][d]));
        let moved = first[1..].iter().filter(|k| **k > 0).count() as u32;
        let way = Run {
            cycles: moved * limits::GAIN2,
            nodes: moved,
            ..Run::default()
        };
        let loads = [self.load(on[0].plus(way), 0), self.load(on[1], 1)];
        let over = loads[0].worst().0.max(loads[1].worst().0);
        let slow = loads[0].cycles.max(loads[1].cycles);
        let awkward = self.apart(first) as u32 * APART + on[1].large as u32 * LARGE_LAST;
        Rated {
            crowded: on.iter().any(Self::is_crowded),
            over: over.max(1000),
            rank: slow + moved * MOVED + awkward,
            split: Split { first, loads },
        }
    }

    /// The split `first`, or why it does not fit.
    // TRLC-LINKS: REQ-FW-285
    #[cfg(test)]
    pub fn forced(&self, first: [u8; 3]) -> Result<Split, String> {
        let runs = [0, 1, 2].map(|p: usize| cuts(&self.chains[p])[first[p] as usize]);
        self.rate(first, runs).split.checked()
    }

    /// The best split, or why none fits.
    // TRLC-LINKS: REQ-FW-262, REQ-FW-263, REQ-FW-267
    pub fn split(&self) -> Result<Split, String> {
        let c = [0, 1, 2].map(|p: usize| cuts(&self.chains[p]));
        let (n1, n2) = (c[1].len(), c[2].len());
        let all = (0..c[0].len() * n1 * n2).map(|i| {
            let k = [i / (n1 * n2), i / n2 % n1, i % n2];
            self.rate(k.map(|k| k as u8), [0, 1, 2].map(|p| c[p][k[p]]))
        });
        let best = all.min_by_key(|r| (r.crowded, r.over, r.rank));
        let Some(best) = best else {
            return Ok(Split::default());
        };
        if best.crowded {
            return Err(alloc::format!("{} needs a processor to itself", self.large));
        }
        best.split.checked()
    }
}

/// A split and what is wrong with it.
struct Rated {
    crowded: bool,
    /// 1000 when it fits.
    over: u32,
    rank: u32,
    split: Split,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    // TRLC-LINKS: REQ-FW-262
    fn job(cycles: [&[u32]; 3]) -> Job {
        let need = |c: &u32| Need {
            cycles: *c,
            ..Need::default()
        };
        Job {
            chains: cycles.map(|c| c.iter().map(need).collect()),
            ..Job::default()
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-262
    fn the_load_is_spread_over_both() {
        let s = job([&[60_000, 60_000], &[], &[]]).split().unwrap();
        assert_eq!(s.first, [1, 0, 0]);
        let light = job([&[1_000], &[5_000], &[5_000]]).split().unwrap();
        assert_eq!(light.first[1..], [0, 0], "instruments stay at the mixer");
        let heavy = job([&[], &[90_000], &[90_000]]).split().unwrap();
        assert_eq!(heavy.first[1] + heavy.first[2], 1);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-263
    fn too_much_time_is_refused_in_words() {
        let e = job([&[250_000], &[], &[]]).split().unwrap_err();
        assert!(e.starts_with("Too much processor time (1"), "{e}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-467
    fn sounds_go_where_there_are_nodes_for_them() {
        let twice = |n: usize| {
            let mut j = job([&[1000; 12], &[1000; 5], &[1000; 5]]);
            let all = j.chains.iter_mut().flatten().take(n);
            all.for_each(|c| c.nodes = 2);
            j
        };
        let s = twice(22).split().unwrap();
        assert!(s.loads.iter().all(|l| l.nodes <= NODES), "{s:?}");
        assert!(twice(22).forced([0; 3]).is_err());
        let mut j = twice(22);
        j.chains[0].iter_mut().for_each(|c| c.nodes = 3);
        let e = j.split().unwrap_err();
        assert!(e.starts_with("Too many sounds for a processor"), "{e}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-263
    fn memory_counts_a_module_once_for_each_dsp() {
        let mut j = job([&[1000; 4], &[], &[]]);
        j.modules = vec![Shared {
            code: 16_000,
            data: 1_000,
        }];
        j.chains[0].iter_mut().for_each(|n| n.module = Some(0));
        assert!(j.split().is_ok(), "four blocks of one module");
        j.modules = vec![j.modules[0]; 4];
        for (n, k) in j.chains[0].iter_mut().zip(0..) {
            n.module = Some(k);
        }
        let e = j.split().unwrap_err();
        assert!(e.contains("program memory"), "{e}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-263, REQ-FW-134
    fn each_memory_is_full_at_its_limit() {
        let with = |code: u32, (data, state): (u32, u32)| {
            let mut j = job([&[1000], &[], &[]]);
            j.modules = vec![Shared { code, data }];
            (j.chains[0][0].module, j.chains[0][0].state) = (Some(0), state);
            j.split().map(|_| ()).map_err(|e| e.contains("memory"))
        };
        let (code, internal) = (limits::CODE_WORDS, limits::INTERNAL_WORDS);
        assert_eq!(with(code, (internal, 0)), Ok(()));
        assert_eq!(with(code, (internal - 10, 10)), Ok(()));
        assert_eq!(with(code + 1, (0, 0)), Err(true));
        assert_eq!(with(0, (internal, 1)), Err(true), "data and state add up");
    }

    /// The largest reverb of the library takes 16 068 words for each block, and 150 for its data: one for each
    /// DSP. Sound Studio's fit.test.ts has the same case.
    #[test]
    // TRLC-LINKS: REQ-FW-263, REQ-FW-134
    fn a_second_large_reverb_has_no_room_on_a_dsp() {
        let of = |blocks: usize| {
            let mut j = job([&[1000, 1000, 1000][..blocks], &[], &[]]);
            for n in &mut j.chains[0] {
                (n.module, n.state) = (Some(0), 16_068);
            }
            let data = 150;
            j.modules = vec![Shared {
                data,
                ..Shared::default()
            }];
            j
        };
        assert_eq!(of(2).split().unwrap().first, [1, 0, 0], "one on each");
        let refused = Err("Too much sound memory (125 %)".into());
        assert_eq!(of(2).forced([0; 3]), refused, "both on DSP 2");
        assert_eq!(of(3).split(), refused);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-267
    fn a_large_module_has_a_dsp_to_itself() {
        let mut j = job([&[10_000, 10_000], &[100_000, 5_000], &[]]);
        for n in j.chains.iter_mut().flatten() {
            n.module = Some(0);
        }
        j.modules = vec![Shared::default()];
        j.large = "Grand Piano".into();
        j.chains[1][0].is_large = true;
        assert_eq!(j.split().unwrap().first, [0, 1, 0]);
        // a second one behind it has no place
        j.chains[1][1].is_large = true;
        let e = j.split().unwrap_err();
        assert!(e.starts_with("Grand Piano needs a processor"), "{e}");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-268
    fn a_source_is_placed_with_its_instrument() {
        let mut j = job([&[10_000, 60_000], &[60_000], &[]]);
        j.chains[0][0].is_source = true;
        j.plays = Some(1);
        let s = j.split().unwrap();
        assert_eq!(s.first[0] > 0, s.first[1] > 0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-290
    fn a_dsp_takes_one_model_and_so_many_responses() {
        let with = |n: u32, items: Items| {
            let need = Need {
                cycles: 100,
                items,
                ..Need::default()
            };
            let mut j = Job::default();
            j.chains[0] = vec![need; n as usize];
            j.split().map(|s| s.first[0])
        };
        let (none, both) = (Items::default(), 2 * limits::IR_NODES);
        let model = Items { models: 1, ..none };
        let response = Items {
            responses: 1,
            ..none
        };
        assert_eq!(
            with(2 * limits::MODEL_NODES, model),
            Ok(limits::MODEL_NODES as u8)
        );
        let e = with(2 * limits::MODEL_NODES + 1, model).unwrap_err();
        let told = "Too many neural models (2 on a processor, 1 at most)";
        assert_eq!(e, told);
        assert_eq!(with(both, response), Ok(limits::IR_NODES as u8));
        let e = with(both + 1, response).unwrap_err();
        assert!(e.starts_with("Too many impulse responses"), "{e}");
    }

    /// The FIR accelerator of a DSP is in time for five responses, one a node.
    #[test]
    // TRLC-LINKS: REQ-FW-290
    fn six_responses_are_never_on_one_dsp() {
        let chain = |n: u8| {
            let items = Items {
                responses: 1,
                ..Items::default()
            };
            let need = Need {
                cycles: 100,
                items,
                ..Need::default()
            };
            let mut j = Job::default();
            j.chains[0] = vec![need; n as usize];
            j
        };
        let refused = "Too many impulse responses (6 on a processor, 5 at most)";
        for (first, all) in [(5, 5), (0, 5)] {
            assert!(chain(all).forced([first, 0, 0]).is_ok());
        }
        for (first, all) in [(6, 6), (0, 6), (6, 10), (4, 10)] {
            let e = chain(all).forced([first, 0, 0]).unwrap_err();
            assert_eq!(e, refused, "{first} of {all}");
        }
        for n in 1..=10 {
            let loads = chain(n).split().unwrap().loads;
            let on = loads.map(|l| l.items.responses);
            assert_eq!(on[0] + on[1], n as u32);
            assert!(on[0] <= 5 && on[1] <= 5, "{on:?}");
        }
        assert_eq!(chain(11).split().unwrap_err(), refused);
    }
}
