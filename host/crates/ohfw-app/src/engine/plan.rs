// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What a preset needs of the DSPs, and what each of them gets.
use super::place::{self, Items, Job, Load, Need, Shared, Split};
use super::want::Want;
use crate::files::Kind;
use crate::library::{Library, Open, Shelf};
use crate::module::{Cost, Item, Size};
use crate::preset::{At, Block, ItemId, Preset, GUITAR, PARTS};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use soundpack::limits;

/// Cycles counted for a module without a figure: a third of a block.
const UNMEASURED: u32 = 100_000;
/// Class numbers (contract §3): amplifiers and pedals before them have one input, as the real
/// ones have; the last class sends notes.
const DRIVE: u8 = 1;
const AMP: u8 = 2;
pub const MIDI_SOURCE: u8 = 14;
/// What always helps when a preset does not fit.
const REMOVE: &str = "remove a sound";

/// What makes room after the refusal `e` when no other order or input does.
// TRLC-LINKS: REQ-FW-300, REQ-FW-290
fn removal(e: &str) -> String {
    let items = place::TOO_MANY_ITEMS.iter().any(|w| e.starts_with(w));
    format!("{REMOVE}{}", if items { " with one" } else { "" })
}

/// Where the preset's modules and data come from.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub shelf: &'a Shelf,
    pub library: &'a Library,
}

/// Split the preset over the DSPs, or say why it cannot play.
// TRLC-LINKS: REQ-FW-262, REQ-FW-263, REQ-FW-271, REQ-FW-411
pub fn plan(p: &Preset, src: Source) -> Result<Split, String> {
    if p.items().iter().any(|id| src.shelf.is_crowded_out(id)) {
        return Err(format!("The sounds have too many controls: {REMOVE}"));
    }
    let open = p
        .blocks()
        .filter_map(|(_, b)| Some((src.shelf.get(&b.module.id)?, b)));
    let open: Vec<(&Open, &Block)> = open.collect();
    let whole = open.iter().find(|(o, _)| o.module.size == Size::Unit);
    match whole {
        Some((o, _)) if open.len() > 1 => Err(format!(
            "{} uses the whole unit: remove the other sounds",
            o.item.title
        )),
        Some((o, b)) => {
            let split = whole_unit(o, items_of(b, src.library));
            split.map_err(|e| format!("{e}: {REMOVE}"))
        }
        None => job(p, src).split().map_err(|e| {
            let input = mono_input(p, src);
            let order = || (0..PARTS).find_map(|k| better_order(p, k, src));
            let remedy = input.or_else(order);
            format!("{e}: {}", remedy.unwrap_or_else(|| removal(&e)))
        }),
    }
}

/// The sound whose input has to be mono for the preset to fit.
// TRLC-LINKS: REQ-FW-300
fn mono_input(p: &Preset, src: Source) -> Option<String> {
    let twice = p.blocks().filter(|(_, b)| b.stereo);
    let fits = |at: At| {
        let mut other = p.clone();
        other.block_mut(at)?.stereo = false;
        job(&other, src).split().ok()
    };
    let (_, b) = twice.into_iter().find(|(at, _)| fits(*at).is_some())?;
    let title = &src.shelf.get(&b.module.id)?.item.title;
    Some(format!("set {title}'s input to Mono"))
}

/// The move of one sound that makes the preset fit: a stereo sound goes behind the last mono
/// one that runs twice because of it. The instrument of a part keeps its place.
// TRLC-LINKS: REQ-FW-300
fn better_order(p: &Preset, part: usize, src: Source) -> Option<String> {
    let mut chain = signals(&p.parts[part], src);
    let instruments = (part != GUITAR as usize) as usize;
    let spreads = |s: &&(usize, &Open, usize)| {
        s.2 == 1 && s.0 >= instruments && width(s.1, &p.parts[part][s.0], s.2) == 2
    };
    let (from, first, _) = *chain.iter().find(spreads)?;
    chain.retain(|(i, o, n)| is_dual(o, &p.parts[part][*i], *n));
    let (to, last, _) = *chain.last()?;
    let mut other = p.clone();
    let b = other.parts[part].remove(from);
    other.parts[part].insert(to, b);
    job(&other, src).split().ok()?;
    Some(format!(
        "move {} behind {}",
        first.item.title, last.item.title
    ))
}

/// The blocks of a part whose modules are open: place, module, and the channels before it.
// TRLC-LINKS: REQ-FW-010
fn signals<'a>(blocks: &[Block], src: Source<'a>) -> Vec<(usize, &'a Open, usize)> {
    let mut channels = 1;
    let mut out = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        if let Some(o) = src.shelf.get(&b.module.id) {
            out.push((i, o, channels));
            channels = width(o, b, channels);
        }
    }
    out
}

/// A module that has both DSPs.
// TRLC-LINKS: REQ-FW-271, REQ-FW-277
fn whole_unit(o: &Open, (cost, items): (Cost, Items)) -> Result<Split, String> {
    let m = &o.module;
    // its signal goes over to DSP 2, where a part with one input gets both channels mixed
    let mixed = (m.images[0].outs, m.images[1].ins) == (2, 1);
    let ways = [limits::GAIN2, mixed as u32 * limits::MONO];
    let loads = [0, 1].map(|d| Load {
        cycles: limits::ENGINE[d] + ways[d] + one_run(o, cost),
        engine: limits::ENGINE[d],
        code: m.images[d].code,
        internal: m.images[d].data + m.state_int + cost.words,
        // one sound: the engine's own and it are far from the most
        nodes: 0,
        items,
    });
    let split = Split {
        first: [0; 3],
        loads,
    };
    split.checked()
}

// TRLC-LINKS: REQ-FW-262
pub fn job(p: &Preset, src: Source) -> Job {
    let mut j = Job {
        plays: p.source.plays,
        ..Job::default()
    };
    let mut known: Vec<ItemId> = Vec::new();
    for (chain, blocks) in p.parts.iter().enumerate() {
        // a block without its module needs nothing
        j.chains[chain].resize(blocks.len(), Need::default());
        for (i, o, channels) in signals(blocks, src) {
            j.chains[chain][i] = Need {
                module: Some(number(o, &mut known, &mut j)),
                ..need((o, &blocks[i]), channels, src.library)
            };
        }
    }
    j
}

/// The number of a module among those of the job.
// TRLC-LINKS: REQ-FW-262
fn number(o: &Open, known: &mut Vec<ItemId>, j: &mut Job) -> u8 {
    if let Some(n) = known.iter().position(|k| *k == o.item.id) {
        return n as u8;
    }
    let i = o.module.images[0];
    known.push(o.item.id);
    j.modules.push(Shared {
        code: i.code,
        data: i.data,
    });
    if o.module.size == Size::Large {
        j.large = o.item.title.clone();
    }
    known.len() as u8 - 1
}

/// What a block takes for the items of its data controls, and nodes that play one.
// TRLC-LINKS: REQ-FW-288, REQ-FW-290
fn items_of(b: &Block, lib: &Library) -> (Cost, Items) {
    let items = || b.data.iter().filter_map(|d| lib.get(&d.item));
    let has = |k: Kind| items().any(|i| i.file.kind == k) as u32;
    let nodes = Items {
        models: has(Kind::Model),
        responses: has(Kind::Ir),
    };
    let cost = Cost {
        cycles: items().map(|i| i.cost.cycles).sum(),
        words: items().map(|i| i.cost.words).sum(),
    };
    (cost, nodes)
}

/// What a block needs on a signal of `channels` channels, with what its items take.
// TRLC-LINKS: REQ-FW-288, REQ-FW-262, REQ-FW-267, REQ-FW-268
fn need((o, b): (&Open, &Block), channels: usize, lib: &Library) -> Need {
    let m = &o.module;
    let (cost, items) = items_of(b, lib);
    let runs = 1 + is_dual(o, b, channels) as u32;
    let is_mixed = runs == 1 && input(o, channels) != Input::Fits;
    Need {
        nodes: runs + is_mixed as u32,
        cycles: runs * one_run(o, cost) + is_mixed as u32 * limits::MONO,
        module: None,
        state: runs * (m.state_int + cost.words),
        is_source: m.class == MIDI_SOURCE,
        is_large: m.size == Size::Large,
        items: Items {
            responses: runs * items.responses,
            ..items
        },
    }
}

/// Cycles of a sound each time it runs.
// TRLC-LINKS: REQ-FW-288, REQ-FW-262
fn one_run(o: &Open, items: Cost) -> u32 {
    let own = match o.module.cycles {
        0 => UNMEASURED,
        n => n,
    };
    limits::SOUND + own + items.cycles
}

/// How a sound gets the signal in front of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// It has an input for each channel, or the signal has one channel.
    Fits,
    /// Both sides mixed.
    Mixed,
    /// It runs for each side.
    Each,
    /// Mixed, or for each side when the player wants that.
    Choice,
}

/// A mono sound on a stereo signal runs for the left and for the right. A drive or an
/// amplifier gets both mixed, as the real ones have one input, unless the player wants
/// otherwise; one with a neural model always does: a DSP has room for one model.
// TRLC-LINKS: REQ-FW-010, REQ-FW-290, REQ-FW-299
pub fn input(o: &Open, channels: usize) -> Input {
    let i = o.module.images[0];
    let model = Some(Kind::Model.code());
    let has_model = o.params.iter().any(|q| q.data_kind() == model);
    match o.module.class {
        _ if (channels, i.ins) != (2, 1) => Input::Fits,
        _ if i.outs != 1 || has_model => Input::Mixed,
        DRIVE | AMP => Input::Choice,
        _ => Input::Each,
    }
}

/// Whether a block runs twice.
// TRLC-LINKS: REQ-FW-010, REQ-FW-299
pub fn is_dual(o: &Open, b: &Block, channels: usize) -> bool {
    match input(o, channels) {
        Input::Each => true,
        Input::Choice => b.stereo,
        Input::Fits | Input::Mixed => false,
    }
}

/// What a second run of a block takes beyond mixing its input.
// TRLC-LINKS: REQ-FW-299
pub fn second_run(o: &Open, b: &Block, lib: &Library) -> u32 {
    one_run(o, items_of(b, lib).0).saturating_sub(limits::MONO)
}

/// The channels after a block. A module without outputs only listens.
// TRLC-LINKS: REQ-FW-010
fn width(o: &Open, b: &Block, channels: usize) -> usize {
    match o.module.images[0].outs {
        0 => channels,
        1 if is_dual(o, b, channels) => 2,
        n => n,
    }
}

/// The items the blocks on each DSP need.
// TRLC-LINKS: REQ-FW-260, REQ-FW-261
pub fn wants(p: &Preset, split: &Split, src: Source) -> [Vec<Want>; 2] {
    let on = |dsp: usize| {
        let mut out: Vec<Want> = Vec::new();
        for ((part, i), b) in p.blocks() {
            let Some(o) = src.shelf.get(&b.module.id) else {
                continue;
            };
            let first = i < split.first[part as usize];
            if o.module.size != Size::Unit && first != (dsp == 0) {
                continue;
            }
            for i in items(o, b, src.library) {
                add(&mut out, Want::new(i, dsp));
            }
        }
        out
    };
    [on(0), on(1)]
}

// TRLC-LINKS: REQ-FW-260
fn add(list: &mut Vec<Want>, w: Want) {
    if list.iter().all(|k| k.item != w.item) {
        list.push(w);
    }
}

/// The module of a block and the items of its data controls, as far as they are there.
// TRLC-LINKS: REQ-FW-261
fn items<'a>(o: &'a Open, b: &'a Block, lib: &'a Library) -> impl Iterator<Item = &'a Item> {
    let data = b.data.iter().filter_map(|d| lib.get(&d.item));
    core::iter::once(&o.item).chain(data)
}
