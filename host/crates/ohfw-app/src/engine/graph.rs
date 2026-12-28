// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The graphs of a preset, one for each DSP.
//!
//! ```text
//! DSP 1: guitar in → tuner; guitar blocks → link 0/1
//!        first blocks of keys and drums → link 4/5, 6/7; USB play → link 2/3
//! DSP 2: link 0/1 → guitar blocks → looper → strip ┐
//!        link 4/5 → keys blocks → strip            ├→ bus → main, XLR, phones
//!        link 6/7 → drum blocks → strip            │
//!        link 2/3 (USB), metronome                 ┘    (the guard is on the bus, before the outputs)
//! ```
//!
//! A whole-unit module has a node on each DSP; the link carries the first one's outputs to the
//! second. A block without its module is left out: an effect passes the signal through, an
//! instrument is silent.
use super::place::Split;
use super::plan::{input, is_dual, Input, Source};
use super::wire::{buf, op, ty, Msg, ADD};
use crate::library::Open;
use crate::module::Size;
use crate::preset::{At, Block, ItemId, Preset, Strip, DRUMS, GUITAR, KEYS, PARTS};
use alloc::vec::Vec;

/// Classes that ring out when they are turned off.
const DELAY: u8 = 7;
const REVERB: u8 = 8;
/// Nodes that belong to no part.
const NO_PART: u32 = 3;
/// The first link channel of each part, and of USB audio.
const LINK: [u32; PARTS] = [0, 4, 6];
const LINK_USB: u32 = 2;
/// A tag word that asks for an answer.
pub const TAG_ACK: u32 = 0x1_0000;
/// In a tag: the rest of it is a resource id, not a node's slot.
pub const TAG_RES: u32 = 0x8000;
/// The slot + 1 in the tag of a node, and above it the number of its graph.
const TAG_SLOT: u32 = 0xFF;
const NUMBERS: u32 = 64;

/// The tag of the node in `slot` of graph `number`.
// TRLC-LINKS: REQ-FW-010, REQ-FW-257, REQ-FW-397
fn tag(number: u32, slot: u32) -> u32 {
    TAG_ACK | graph_tag(number) | (slot + 1)
}

/// The tag of graph `number` itself. No answer is asked for.
// TRLC-LINKS: REQ-FW-397
fn graph_tag(number: u32) -> u32 {
    (number % NUMBERS) << 8
}

/// With [`TAG_RES`]: the answer to a piece of the resource, not to its end.
pub const TAG_PIECE: u32 = 0x4000;

/// Bit k is set when the k-th of `all` is true.
// TRLC-LINKS: REQ-FW-305, REQ-FW-499
fn bits(all: impl Iterator<Item = bool>) -> u64 {
    (0..).zip(all).map(|(k, is)| u64::from(is) << k).sum()
}

/// The nodes of one block: (DSP, slot).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Nodes {
    pub slots: Vec<(usize, u32)>,
    pub trails: bool,
    /// Its module has one input and gets both channels mixed.
    pub is_mixed: bool,
    /// The player can have it run for each side instead, or has chosen that.
    pub has_choice: bool,
    /// Bit k: parameter k is the number of an item, which is set with the graph only.
    pub items: u64,
    /// Bit k: parameter k is a switch with which the sound holds its level; and which are on.
    pub holds: u64,
    pub held: u64,
    /// Whether the player has the block on.
    pub on: bool,
}

/// Where everything of the preset is.
#[derive(Clone, Debug, Default)]
pub struct Route {
    pub parts: [Vec<Nodes>; PARTS],
    /// None for a part without sounds.
    pub strips: [Option<u32>; PARTS],
    pub tuner: u32,
    pub looper: u32,
    pub metronome: u32,

    pub guard: u32,
    /// Which graph this is: the answers to its nodes carry the number.
    pub number: u32,
    /// Resource ids of the items on each DSP.
    pub ids: [Vec<(ItemId, u32)>; 2],
}

impl Route {
    // TRLC-LINKS: REQ-FW-010
    pub fn nodes(&self, (p, i): At) -> Option<&Nodes> {
        self.parts.get(p as usize)?.get(i as usize)
    }
    // TRLC-LINKS: REQ-FW-282
    pub fn nodes_mut(&mut self, (p, i): At) -> Option<&mut Nodes> {
        self.parts.get_mut(p as usize)?.get_mut(i as usize)
    }
    /// The places of all blocks.
    // TRLC-LINKS: REQ-FW-282
    pub fn blocks(&self) -> impl Iterator<Item = At> + '_ {
        let of = |(p, blocks): (u8, &Vec<Nodes>)| (0..blocks.len() as u8).map(move |i| (p, i));
        (0..).zip(&self.parts).flat_map(of)
    }
    /// The tag of the graph, which a DSP reports with a sound that it has bypassed.
    // TRLC-LINKS: REQ-FW-397
    pub fn graph_tag(&self) -> u32 {
        graph_tag(self.number)
    }
    /// The tag of the node in `slot`.
    // TRLC-LINKS: REQ-FW-397
    pub fn tag(&self, slot: u32) -> u32 {
        tag(self.number, slot)
    }
    /// The slot in the tag of a node; none when the node is of another graph, or of none.
    // TRLC-LINKS: REQ-FW-397
    pub fn slot(&self, node: u32) -> Option<u32> {
        let slot = (node & TAG_SLOT).checked_sub(1)?;
        (self.tag(slot) == node).then_some(slot)
    }
    /// The block of a node.
    // TRLC-LINKS: REQ-FW-257
    pub fn block_of(&self, node: (usize, u32)) -> Option<At> {
        let find = |p: usize| {
            let i = self.parts[p].iter().position(|n| n.slots.contains(&node))?;
            Some((p as u8, i as u8))
        };
        (0..PARTS).find_map(find)
    }
    /// The resource id of an item on a DSP, 0 when it is not there.
    // TRLC-LINKS: REQ-FW-261
    pub fn resource(&self, dsp: usize, item: &ItemId) -> u32 {
        let id = self.ids[dsp].iter().find(|(i, _)| i == item);
        id.map_or(0, |(_, r)| *r)
    }
    /// The item whose data a DSP has as resource `id`, when the preset needs it.
    // TRLC-LINKS: REQ-FW-279
    pub fn item(&self, dsp: usize, id: u32) -> Option<ItemId> {
        let found = self.ids[dsp].iter().find(|(_, r)| *r == id);
        found.map(|(i, _)| *i)
    }
    /// The DSPs that have blocks of a part.
    // TRLC-LINKS: REQ-FW-002
    pub fn has_part(&self, dsp: usize, part: u8) -> bool {
        let nodes = self.parts.get(part as usize);
        let mut nodes = nodes.into_iter().flatten();
        nodes.any(|n| n.slots.iter().any(|s| s.0 == dsp))
    }
}

/// A signal: the buffers that carry it (none: silence).
type Signal = Vec<u32>;

/// Type, part and flags of a node.
#[derive(Clone, Copy)]
struct Kind(u32, u32, u32);

/// The graph of one DSP in the making.
struct Graph {
    msgs: Vec<Msg>,
    number: u32,
    slots: u32,
    buffers: u32,
}

impl Graph {
    // TRLC-LINKS: REQ-FW-010
    // ENGMODEL-LINKS: EVT-GRAPH-BEGIN
    fn new(number: u32) -> Self {
        let mut begin = Msg::new(op::GRAPH_BEGIN, &[]);
        begin.operands[0] = graph_tag(number);
        Graph {
            msgs: alloc::vec![begin],
            number,
            slots: 0,
            buffers: buf::GENERAL,
        }
    }
    // TRLC-LINKS: REQ-FW-010
    fn buffers(&mut self, n: usize) -> Signal {
        let first = self.buffers;
        self.buffers += n as u32;
        (first..self.buffers).collect()
    }
    /// Add a node; its answer carries the slot in the tag.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-257
    // ENGMODEL-LINKS: EVT-NODE-ADD
    fn node(&mut self, Kind(ty, part, flags): Kind, ins: &[u32], outs: &[u32]) -> u32 {
        let slot = self.slots;
        self.slots += 1;
        let head = [ty, part, flags, ins.len() as u32, outs.len() as u32];
        let mut m = Msg::to(op::NODE_ADD, slot, &[&head, ins, outs].concat());
        m.operands[0] = tag(self.number, slot);
        self.msgs.push(m);
        slot
    }
    /// Copy a signal, channel by channel, to the buffers from `to` on.
    // TRLC-LINKS: REQ-FW-056
    fn copy(&mut self, sig: &[u32], (to, flags): (u32, u32)) {
        for (pair, to) in sig.chunks(2).zip((to..).step_by(2)) {
            let (ty, out) = match pair.len() {
                1 => (ty::GAIN, &[to][..]),
                _ => (ty::GAIN2, &[to, to + 1][..]),
            };
            self.node(Kind(ty, NO_PART, flags), pair, out);
        }
    }
    /// The inputs of a module with `n` inputs, from a signal of another width.
    // TRLC-LINKS: REQ-FW-010
    fn adapt(&mut self, sig: &[u32], n: usize) -> Signal {
        match (sig, n) {
            ([_, _], 1) => {
                let m = self.buffers(1);
                self.node(Kind(ty::MONO, NO_PART, 0), sig, &m);
                m
            }
            ([one], 2) => alloc::vec![*one, *one],
            _ => sig[..n.min(sig.len())].to_vec(),
        }
    }
}

/// Builds the graphs of `p`.
struct Builder<'a> {
    p: &'a Preset,
    split: &'a Split,
    src: Source<'a>,
    /// The metronome: on, and its level in dB.
    click: (bool, f32),
    g: [Graph; 2],
    r: Route,
}

/// What the graphs begin with.
#[derive(Clone, Debug, Default)]
pub struct Start {
    /// The resource ids of the items on each DSP.
    pub ids: [Vec<(ItemId, u32)>; 2],
    pub number: u32,
    /// The metronome: on, and its level in dB.
    pub click: (bool, f32),
}

/// The two graphs' messages and where everything is.
// TRLC-LINKS: REQ-FW-010, REQ-FW-056, REQ-FW-400
pub fn build((p, split): (&Preset, &Split), src: Source, start: Start) -> ([Vec<Msg>; 2], Route) {
    let r = Route {
        ids: start.ids,
        number: start.number,
        ..Route::default()
    };
    let g = [r.number, r.number].map(Graph::new);
    let mut b = Builder {
        p,
        split,
        src,
        click: start.click,
        g,
        r,
    };
    b.r.tuner = b.g[0].node(Kind(ty::TUNER, NO_PART, 0), &[buf::GUITAR], &[]);
    b.guitar();
    b.instrument(KEYS);
    b.instrument(DRUMS);
    b.bus();
    let msgs = b.g.map(|mut g| {
        g.msgs.push(Msg::new(op::GRAPH_END, &[]));
        g.msgs
    });
    (msgs, b.r)
}

impl<'a> Builder<'a> {
    /// The guitar's blocks and the looper after them.
    // TRLC-LINKS: REQ-FW-001, REQ-FW-056
    fn guitar(&mut self) {
        let sig = self.chain(GUITAR, alloc::vec![buf::GUITAR]);
        let sig = self.g[1].adapt(&sig, 2);
        let out = self.g[1].buffers(2);
        self.r.looper = self.g[1].node(Kind(ty::LOOPER, 0, 0), &sig, &out);
        self.strip(GUITAR, &out);
    }

    // TRLC-LINKS: REQ-FW-002, REQ-FW-003
    fn instrument(&mut self, part: u8) {
        let sig = self.chain(part, Signal::new());
        self.strip(part, &sig);
    }

    // TRLC-LINKS: REQ-FW-256
    fn open(&self, (p, i): At) -> Option<&'a Open> {
        let b = &self.p.parts[p as usize][i as usize];
        self.src.shelf.get(&b.module.id)
    }

    /// The blocks of a part on both DSPs, from `sig` on DSP 1 to the result on DSP 2.
    // TRLC-LINKS: REQ-FW-130, REQ-FW-262, REQ-FW-271, REQ-FW-056
    fn chain(&mut self, part: u8, mut sig: Signal) -> Signal {
        let n = self.p.parts[part as usize].len() as u8;
        let first = self.split.first[part as usize].min(n);
        let whole = |i: u8| {
            self.open((part, i))
                .is_some_and(|o| o.module.size == Size::Unit)
        };
        let whole = (0..n).find(|i| whole(*i));
        self.r.parts[part as usize].resize(n as usize, Nodes::default());
        for i in (0..first).chain(whole) {
            sig = self.block((part, i), 0, sig);
        }
        let link = LINK[part as usize];
        self.g[0].copy(&sig, (buf::LINK_OUT + link, 0));
        let mut sig: Signal = (0..sig.len() as u32)
            .map(|c| buf::LINK_IN + link + c)
            .collect();
        for i in first..n {
            sig = self.block((part, i), 1, sig);
        }
        sig
    }

    /// One block on the signal `sig` of a DSP; returns the new signal.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-256
    fn block(&mut self, at: At, dsp: usize, sig: Signal) -> Signal {
        let Some(o) = self.open(at) else { return sig };
        let image = o.module.image_for(dsp);
        let ty = ty::MODULE + self.r.resource(dsp, &o.item.id);
        let kind = Kind(ty, at.0 as u32, 0);
        let g = &mut self.g[dsp];
        let dual = is_dual(o, &self.p.parts[at.0 as usize][at.1 as usize], sig.len());
        let out = g.buffers(if dual { 2 } else { image.outs });
        let slots: Vec<u32> = if dual {
            let one = |c: usize| g.node(kind, &sig[c..=c], &out[c..=c]);
            (0..2).map(one).collect()
        } else {
            let ins = g.adapt(&sig, image.ins);
            alloc::vec![g.node(kind, &ins, &out)]
        };
        for s in &slots {
            self.settings(at, (dsp, *s), o);
        }
        let nodes = &mut self.r.parts[at.0 as usize][at.1 as usize];
        nodes.slots.extend(slots.iter().map(|s| (dsp, *s)));
        nodes.on = self.p.is_on(at);
        // a module without outputs only listens: the signal stays as it is
        nodes.is_mixed |= !dual && (sig.len(), image.ins) == (2, 1) && !out.is_empty();
        nodes.has_choice |= input(o, sig.len()) == Input::Choice;
        nodes.trails = matches!(o.module.class, DELAY | REVERB);
        if out.is_empty() {
            sig
        } else {
            out
        }
    }

    /// The controls of a node, and whether its block is on.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-261, REQ-FW-305
    fn settings(&mut self, at: At, (dsp, slot): (usize, u32), o: &Open) {
        let b = &self.p.parts[at.0 as usize][at.1 as usize];
        let values = self.p.values(at);
        if let Some(n) = self.r.nodes_mut(at) {
            n.items = bits(o.params.iter().map(|q| q.data_kind().is_some()));
            n.holds = bits(o.params.iter().map(ohfw_screen::Param::is_hold));
            n.held = bits(values.iter().map(|v| *v > 0.0)) & n.holds;
        }
        for (i, (v, q)) in (0..).zip(values.iter().zip(&o.params)) {
            let v = match q.data_kind() {
                Some(_) => data_value(&self.r, (dsp, i), b),
                None => q.clamp(*v),
            };
            if !q.is_tempo() {
                self.g[dsp].msgs.push(Msg::param(slot, (i as u32, v), 0.0));
            }
        }
        if !self.p.is_on(at) {
            self.g[dsp].msgs.push(Msg::to(op::BYPASS, slot, &[1]));
        }
    }

    // TRLC-LINKS: REQ-FW-004
    fn strip(&mut self, part: u8, sig: &[u32]) {
        if sig.is_empty() {
            return;
        }
        let sig = self.g[1].adapt(sig, 2);
        let slot = self.g[1].node(Kind(ty::STRIP, part as u32, ADD), &sig, &buf::BUS);
        self.r.strips[part as usize] = Some(slot);
        let m = strip_params(slot, &self.p.mixer[part as usize], 0.0);
        self.g[1].msgs.extend(m);
    }

    /// USB audio (play into the bus, record the dry guitar), the metronome, and the bus through
    /// the guard to the outputs. What follows the guard must not make the sound louder.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-073, REQ-FW-004, REQ-FW-319, REQ-FW-400
    fn bus(&mut self) {
        let usb = [buf::USB_IN, buf::USB_IN + 1];
        self.g[0].copy(&usb, (buf::LINK_OUT + LINK_USB, 0));
        self.g[0].copy(&[buf::GUITAR], (buf::USB_OUT, 0));
        let g = &mut self.g[1];
        let usb = [buf::LINK_IN + LINK_USB, buf::LINK_IN + LINK_USB + 1];
        g.copy(&usb, (buf::BUS[0], ADD));
        self.r.metronome = g.node(Kind(ty::METRONOME, NO_PART, ADD), &[], &buf::BUS);
        g.msgs
            .extend(click_params(self.r.metronome, self.click, 0.0));
        let out = g.buffers(2);
        self.r.guard = g.node(Kind(ty::GUARD, NO_PART, 0), &buf::BUS, &out);
        for o in buf::OUT_PAIRS {
            g.copy(&out, (o, 0));
        }
    }
}

/// The value of data control `param`: the resource id of its item, 0 without one.
// TRLC-LINKS: REQ-FW-261
fn data_value(r: &Route, (dsp, param): (usize, u8), b: &Block) -> f32 {
    b.item(param)
        .map_or(0.0, |d| r.resource(dsp, &d.item) as f32)
}

/// Level, balance and mute of a part, reached after `ms`.
// TRLC-LINKS: REQ-FW-004
pub fn strip_params(slot: u32, s: &Strip, ms: f32) -> [Msg; 3] {
    let values = [(0, s.level_db), (1, s.pan), (2, s.mute as u8 as f32)];
    values.map(|v| Msg::param(slot, v, ms))
}

/// The metronome, on or off, and its level in dB, reached after `ms`.
// TRLC-LINKS: REQ-FW-073, REQ-FW-400
pub fn click_params(slot: u32, (on, level): (bool, f32), ms: f32) -> [Msg; 2] {
    [(0, on as u8 as f32), (1, level)].map(|v| Msg::param(slot, v, ms))
}
