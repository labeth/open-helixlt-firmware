// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
use alloc::vec;

use super::wire::{buf, msg, ty, ADD};
use super::*;
use crate::bench::{drain, take};
use crate::fixture::{self, MemFiles};
use crate::library::{tests::scanned, Library, Shelf};
use crate::preset::{Data, SourceRoute, DRUMS, GUITAR, KEYS};
use ohfw_screen::samples::{self, Sample};
use soundpack::limits::{self, Limits};
use soundpack::module::Size;

/// A library, open modules, and an engine whose DSPs have started.
#[derive(Debug)]
pub struct Bench {
    pub files: MemFiles,
    pub library: Library,
    pub shelf: Shelf,
    pub engine: Engine,
}

impl Bench {
    // TRLC-LINKS: REQ-FW-010
    pub fn new(mut files: MemFiles) -> Bench {
        let library = scanned(&mut files);
        let mut shelf = Shelf::default();
        let ids: Vec<_> = library.modules().map(|(i, _)| i.id).collect();
        while shelf.open_one(ids.iter(), (&library, &mut files)) {}
        let mut engine = Engine::default();
        assert!(!engine.started(0));
        assert!(engine.started(1));
        Bench {
            files,
            library,
            shelf,
            engine,
        }
    }
    /// A preset with these samples' modules in the given parts.
    // TRLC-LINKS: REQ-FW-010
    pub fn preset(&self, blocks: &[(u8, &Sample)]) -> Preset {
        let mut p = Preset::empty("Test");
        for (part, s) in blocks {
            let of = |m: &crate::module::Module| m.name == s.module;
            let (i, _) = self.library.modules().find(|(_, m)| of(m)).unwrap();
            let at = p.parts[*part as usize].len() as u8;
            assert!(p.insert((*part, at), self.shelf.get(&i.id).unwrap().block()));
        }
        p.reset_snapshots();
        p
    }
    // TRLC-LINKS: REQ-FW-010
    pub fn source(&self) -> Source<'_> {
        Source {
            shelf: &self.shelf,
            library: &self.library,
        }
    }
    // TRLC-LINKS: REQ-FW-010
    pub fn load(&mut self, p: &Preset) -> Result<[Vec<Msg>; 2], String> {
        let src = Source {
            shelf: &self.shelf,
            library: &self.library,
        };
        self.engine.load(p, src)?;
        Ok(drain(&mut self.engine, &mut self.files))
    }
    /// Everything that can be sent to a DSP before it answers.
    // TRLC-LINKS: REQ-FW-010
    fn sent_to(&mut self, dsp: usize) -> Vec<Msg> {
        let mut out = Vec::new();
        while let Some(m) = self.engine.next(dsp, &mut self.files).cloned() {
            self.engine.sent(dsp);
            out.push(m);
        }
        out
    }
    /// Everything that waits for a DSP; a graph sent is live at once.
    // TRLC-LINKS: REQ-FW-010
    pub fn drain(&mut self, dsp: usize) -> Vec<Msg> {
        let mut out = Vec::new();
        while let Some(m) = self.engine.next(dsp, &mut self.files).cloned() {
            take(&mut self.engine, dsp, &m);
            out.push(m);
        }
        out
    }
}

/// Type, inputs and outputs of the nodes of a graph.
// TRLC-LINKS: REQ-FW-010
fn nodes(m: &[Msg]) -> Vec<(u32, Vec<u32>, Vec<u32>)> {
    let adds = m.iter().filter(|m| m.op == op::NODE_ADD);
    let node = |m: &Msg| {
        let o = &m.operands[1..];
        let (i, n) = (o[3] as usize, o[4] as usize);
        (o[0], o[5..5 + i].to_vec(), o[5 + i..5 + i + n].to_vec())
    };
    adds.map(node).collect()
}

// TRLC-LINKS: REQ-FW-010
fn is_module(t: u32) -> bool {
    t >= ty::MODULE
}

/// Inputs and outputs that the engine's own nodes have; it refuses others.
// TRLC-LINKS: REQ-FW-010
fn shape(t: u32) -> (usize, usize) {
    match t {
        ty::GAIN => (1, 1),
        ty::TUNER => (1, 0),
        ty::METRONOME => (0, 2),
        ty::MONO => (2, 1),
        _ => (2, 2),
    }
}

#[test]
// TRLC-LINKS: REQ-FW-010, REQ-FW-004
fn a_part_without_sounds_has_no_strip_and_every_node_its_width() {
    let mut b = Bench::new(fixture::library());
    let p = b.preset(&[(GUITAR, &samples::DRIVE)]);
    let graphs = b.load(&p).unwrap();
    for (t, ins, outs) in graphs.iter().flat_map(|g| nodes(g)) {
        let is_right = is_module(t) || (ins.len(), outs.len()) == shape(t);
        assert!(is_right, "{t}: {ins:?} {outs:?}");
    }
    b.engine.set_strip(KEYS, &p.mixer[KEYS as usize]);
    assert!(b.drain(1).is_empty());
    b.engine.set_strip(GUITAR, &p.mixer[GUITAR as usize]);
    assert_eq!(b.drain(1).len(), 3);
}

#[test]
// TRLC-LINKS: REQ-FW-010, REQ-FW-056
fn every_input_is_written_before_it_is_read() {
    let mut b = Bench::new(fixture::library());
    let p = b.preset(&[
        (GUITAR, &samples::DRIVE),
        (GUITAR, &samples::GATE),
        (KEYS, &samples::PIANO),
        (DRUMS, &samples::DRUMS),
    ]);
    let [d1, d2] = b.load(&p).unwrap();
    let mut written: Vec<u32> = [buf::GUITAR, buf::USB_IN, buf::USB_IN + 1].into();
    for (ty, ins, outs) in nodes(&d1) {
        assert!(ins.iter().all(|i| written.contains(i)), "{ty}: {ins:?}");
        written.extend(outs);
    }
    let link = written.iter().filter(|w| (66..82).contains(*w));
    let mut written: Vec<u32> = link.map(|w| w - 16).collect();
    for (ty, ins, outs) in nodes(&d2) {
        assert!(ins.iter().all(|i| written.contains(i)), "{ty}: {ins:?}");
        written.extend(outs);
    }
    assert!(buf::OUT_PAIRS.iter().all(|o| written.contains(o)));
}

/// The bus is the sum of the strips, the metronome and what the computer plays, both sides of each; only the guard
/// takes it. What the computer plays has two link channels of its own.
// TRLC-LINKS: REQ-FW-004, REQ-FW-006, REQ-FW-073
fn assert_mixed([d1, d2]: &[Vec<Msg>; 2]) {
    let way = [buf::LINK_OUT + 2, buf::LINK_OUT + 3];
    let play: Vec<_> = nodes(d1)
        .into_iter()
        .filter(|n| n.2.iter().any(|o| way.contains(o)))
        .collect();
    assert_eq!(
        play,
        [(ty::GAIN2, [buf::USB_IN, buf::USB_IN + 1].into(), way.into())]
    );

    let second = nodes(d2);
    let arrived = way.map(|c| c - buf::LINK_OUT + buf::LINK_IN);
    let takes = |from: [u32; 2]| {
        second
            .iter()
            .filter(move |n| n.1.iter().any(|i| from.contains(i)))
    };
    let play: Vec<_> = takes(arrived).cloned().collect();
    assert_eq!(play, [(ty::GAIN2, arrived.into(), buf::BUS.into())]);
    let takers: Vec<_> = takes(buf::BUS).map(|n| (n.0, n.1.clone())).collect();
    assert_eq!(takers, [(ty::GUARD, buf::BUS.into())], "the guard alone");

    let is_added = d2
        .iter()
        .filter(|m| m.op == op::NODE_ADD)
        .map(|m| m.operands[3] == ADD);
    let mixed = second
        .iter()
        .zip(is_added)
        .filter(|(n, _)| n.2.iter().any(|o| buf::BUS.contains(o)));
    assert!(mixed
        .clone()
        .all(|(n, is_added)| is_added && n.2 == buf::BUS));
    let is_source =
        |n: &(u32, Vec<u32>, Vec<u32>)| matches!(n.0, ty::STRIP | ty::METRONOME) || n.1 == arrived;
    assert!(mixed.clone().all(|(n, _)| is_source(n)));
    assert_eq!(mixed.filter(|(n, _)| n.0 == ty::METRONOME).count(), 1);
}

/// What goes out of the unit: the pairs of the converter from the guard alone, and to USB the guitar as it comes in.
/// The guard has all of the bus, and what follows it changes no level.
// TRLC-LINKS: REQ-FW-235, REQ-FW-006
fn assert_guarded(b: &mut Bench, p: &Preset) {
    const CONVERTER: core::ops::Range<u32> = 18..34;
    const USB: core::ops::Range<u32> = 42..50;
    // TRLC-LINKS: REQ-FW-235
    fn into(m: &[Msg], to: &[u32]) -> Vec<usize> {
        let has = |(_, n): &(usize, (u32, Vec<u32>, Vec<u32>))| n.2.iter().any(|o| to.contains(o));
        let found = nodes(m).into_iter().enumerate().filter(has);
        found.map(|(slot, _)| slot).collect()
    }
    let sent = b.load(p).unwrap();
    assert_mixed(&sent);
    let [d1, d2] = sent;
    let (first, second) = (nodes(&d1), nodes(&d2));
    let [converter, usb] = [CONVERTER, USB].map(|r| r.collect::<Vec<_>>());
    assert!(into(&d1, &converter).is_empty() && into(&d2, &usb).is_empty());
    let record: Vec<_> = into(&d1, &usb).iter().map(|k| first[*k].clone()).collect();
    assert_eq!(
        record,
        [(ty::GAIN, [buf::GUITAR].into(), [buf::USB_OUT].into())]
    );

    let is_guard = |n: &(u32, Vec<u32>, Vec<u32>)| n.0 == ty::GUARD;
    let guard = second.iter().position(is_guard).unwrap();
    assert_eq!(second.iter().filter(|n| is_guard(n)).count(), 1);
    assert_eq!(guard as u32, b.engine.now.route.guard);
    let (_, mix, held) = second[guard].clone();
    assert_eq!(mix, buf::BUS);
    assert_eq!(
        into(&d2, &held),
        [guard],
        "only the guard writes its outputs"
    );
    assert!(
        into(&d2, &buf::BUS).iter().all(|k| *k < guard),
        "the guard is after all of the bus"
    );

    let outs = into(&d2, &converter);
    let pairs: Vec<_> = outs.iter().map(|k| second[*k].clone()).collect();
    let pair = |o: u32| (ty::GAIN2, held.clone(), [o, o + 1].to_vec());
    assert_eq!(pairs, buf::OUT_PAIRS.map(pair));
    let is_set = |m: &Msg| m.op != op::NODE_ADD && outs.contains(&(m.target as usize));
    assert!(
        !d2.iter().any(is_set),
        "an output is not louder than the guard"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-235, REQ-FW-006
fn every_output_hangs_on_the_guard_alone() {
    let guitar = (GUITAR, &samples::DRIVE);
    let (keys, drums) = ((KEYS, &samples::PIANO), (DRUMS, &samples::DRUMS));
    let layouts: [&[(u8, &Sample)]; 9] = [
        &[],
        &[guitar],
        &[keys],
        &[drums],
        &[guitar, keys],
        &[guitar, drums],
        &[keys, drums],
        &[
            guitar,
            (GUITAR, &samples::REVERB),
            keys,
            (KEYS, &samples::DELAY),
            drums,
        ],
        &[
            (GUITAR, &samples::GATE),
            (GUITAR, &samples::AMP),
            (GUITAR, &samples::IRCAB),
        ],
    ];
    let mut b = Bench::new(fixture::library());
    for blocks in layouts {
        let mut p = b.preset(blocks);
        assert_guarded(&mut b, &p);
        // and with sounds that are not in the library any more
        for block in p.parts.iter_mut().flatten() {
            block.module.id = [1; 16];
        }
        assert_guarded(&mut b, &p);
    }
    for (part, s) in [
        (GUITAR, samples::AMP),
        (KEYS, samples::PIANO),
        (DRUMS, samples::DRUMS),
    ] {
        let mut files = MemFiles::default();
        let whole = fixture::whole_unit(fixture::module(&s), s.name);
        files.add(crate::files::Kind::Module, &whole);
        let mut b = Bench::new(files);
        let p = b.preset(&[(part, &s)]);
        assert_guarded(&mut b, &p);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-260
fn a_module_is_loaded_before_its_node() {
    let mut b = Bench::new(fixture::library());
    let p = b.preset(&[(GUITAR, &samples::DRIVE)]);
    let sent = b.load(&p).unwrap();
    let has = |m: &&Vec<Msg>| m.iter().any(|m| m.op == op::RES_BEGIN);
    let m = sent.iter().find(has).unwrap();
    let at = |op| m.iter().position(|m| m.op == op).unwrap();
    assert!(at(op::RES_END) < at(op::GRAPH_BEGIN));
    let id = m[at(op::RES_BEGIN)].operands[1];
    let node = nodes(m).into_iter().find(|n| is_module(n.0));
    assert_eq!(node.unwrap().0, ty::MODULE + id);
}

#[test]
// TRLC-LINKS: REQ-FW-256
fn a_missing_module_lets_the_signal_pass() {
    let mut b = Bench::new(fixture::library());
    let mut p = b.preset(&[(GUITAR, &samples::DRIVE), (KEYS, &samples::PIANO)]);
    p.parts[0][0].module.id = [1; 16];
    p.parts[1][0].module.id = [2; 16];
    let m = b.load(&p).unwrap();
    assert!(m.iter().all(|m| nodes(m).iter().all(|n| !is_module(n.0))));
    let cross = nodes(&m[0]).into_iter().find(|n| n.2 == [buf::LINK_OUT]);
    assert_eq!(cross.unwrap().1, [buf::GUITAR]);
    assert_eq!(b.engine.now.route.nodes((0, 0)).unwrap().slots, []);
}

#[test]
// TRLC-LINKS: REQ-FW-263, REQ-FW-257
fn an_overload_leaves_the_playing_preset_alone() {
    let mut b = Bench::new(fixture::library());
    let good = b.preset(&[(GUITAR, &samples::DRIVE)]);
    b.load(&good).unwrap();
    let mut slow = samples::PIANO;
    slow.cycles = 290_000;
    b.files.add(
        crate::files::Kind::Module,
        &fixture::file(&fixture::module(&slow)),
    );
    let engine = core::mem::take(&mut b.engine);
    let mut b = Bench::new(core::mem::take(&mut b.files));
    b.engine = engine;
    let heavy = b.library.modules().find(|(_, m)| m.cycles == 290_000);
    let id = heavy.unwrap().0.id;
    let mut p = good.clone();
    assert!(p.insert((KEYS, 0), b.shelf.get(&id).unwrap().block()));
    let e = b.load(&p).unwrap_err();
    assert!(e.contains("processor time"), "{e}");
    assert!(b.drain(0).is_empty() && b.drain(1).is_empty());
    assert_eq!(
        b.engine
            .now
            .route
            .block_of(b.engine.now.route.parts[0][0].slots[0]),
        Some((0, 0))
    );
}

#[test]
// TRLC-LINKS: REQ-FW-261
fn a_data_control_gets_the_items_number() {
    let mut b = Bench::new(fixture::library());
    let mut p = b.preset(&[(GUITAR, &samples::IRCAB)]);
    let id = p.parts[0][0].module.id;
    let params = &b.shelf.get(&id).unwrap().params;
    let k = params
        .iter()
        .position(|q| q.data_kind() == Some(2))
        .unwrap() as u8;
    let ir = b.library.of(crate::files::Kind::Ir).next().unwrap().id;
    p.parts[0][0].data = alloc::vec![Data {
        param: k,
        item: ir,
        name: String::new(),
    }];
    let mut set = |p: &Preset| {
        let m = b.load(p).unwrap();
        let (dsp, slot) = b.engine.now.route.nodes((0, 0)).unwrap().slots[0];
        let r = b.engine.now.route.resource(dsp, &ir);
        let sent = |r: u32| m[dsp].contains(&Msg::param(slot, (k as u32, r as f32), 0.0));
        (r > 0, sent(r))
    };
    assert_eq!(set(&p), (true, true));
    // without its item the control gets 0
    p.parts[0][0].data[0].item = [9; 16];
    assert_eq!(set(&p), (false, true));
}

/// A library with one whole-unit module.
// TRLC-LINKS: REQ-FW-271
fn unit_library() -> MemFiles {
    let mut files = fixture::library();
    let m = fixture::module(&samples::PIANO);
    files.add(
        crate::files::Kind::Module,
        &fixture::whole_unit(m, "Grand Piano"),
    );
    files
}

// TRLC-LINKS: REQ-FW-271
fn unit_preset(b: &Bench) -> Preset {
    let i = b.library.items().iter().find(|i| i.title == "Grand Piano");
    let mut p = Preset::empty("Piano");
    let block = b.shelf.get(&i.unwrap().id).unwrap().block();
    assert!(p.insert((KEYS, 0), block));
    p
}

#[test]
// TRLC-LINKS: REQ-FW-271
fn a_whole_unit_module_runs_on_both() {
    let mut b = Bench::new(unit_library());
    let p = unit_preset(&b);
    let [d1, d2] = b.load(&p).unwrap();
    let part = |m: &[Msg]| nodes(m).into_iter().find(|n| is_module(n.0)).unwrap();
    assert_eq!(part(&d1).1, []);
    assert_eq!(part(&d2).1, [buf::LINK_IN + 4, buf::LINK_IN + 5]);
    let image = |m: &[Msg]| m.iter().find(|m| m.op == op::RES_DATA).cloned();
    assert_ne!(image(&d1), image(&d2), "each DSP gets its own part");
}

#[test]
// TRLC-LINKS: REQ-FW-278
fn both_halves_get_the_same_events() {
    let mut b = Bench::new(unit_library());
    let p = unit_preset(&b);
    b.load(&p).unwrap();
    for _ in 0..3000 {
        b.engine.ports[1].send_live(Msg::new(op::LOAD_SUB, &[]));
    }
    b.engine.note_on(KEYS, 60, 0.5);
    b.drain(1);
    b.engine.note_on(KEYS, 64, 0.5);
    b.engine.control(KEYS, Control::Sustain, 1.0);
    b.engine.set_param(&p, (KEYS, 0), 0);
    let ops = |m: Vec<Msg>| {
        m.into_iter()
            .map(|m| (m.op, m.operands))
            .collect::<Vec<_>>()
    };
    let (d1, d2) = (ops(b.drain(0)), ops(b.drain(1)));
    assert_eq!(
        (d1.len(), &d1),
        (3, &d2),
        "the note for a full queue is lost on both"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-277
fn nothing_goes_beside_a_whole_unit_module() {
    let mut b = Bench::new(unit_library());
    let mut p = unit_preset(&b);
    p.parts[0] = b.preset(&[(GUITAR, &samples::GATE)]).parts[0].clone();
    let e = b.load(&p).unwrap_err();
    assert_eq!(
        e,
        "Grand Piano uses the whole unit: remove the other sounds"
    );
}

#[test]
// TRLC-LINKS: REQ-FW-002, REQ-FW-268
fn notes_go_to_the_dsps_of_their_part() {
    let mut b = Bench::new(fixture::library());
    let mut p = b.preset(&[(KEYS, &samples::PIANO)]);
    p.source = SourceRoute {
        plays: Some(KEYS),
        channel: 0,
    };
    let m = b.load(&p).unwrap();
    let route = m[0].iter().find(|m| m.op == op::MIDI_ROUTE).unwrap();
    assert_eq!(route.operands, [0, 1, 1]);
    b.engine.note_on(KEYS, 60, 1.0);
    b.engine.note_on(DRUMS, 36, 1.0);
    assert_eq!(b.drain(0).len() + b.drain(1).len(), 1);
}

#[test]
// TRLC-LINKS: REQ-FW-008
fn delays_ring_out() {
    let mut b = Bench::new(fixture::library());
    let p = b.preset(&[(GUITAR, &samples::DRIVE), (GUITAR, &samples::DELAY)]);
    b.load(&p).unwrap();
    let mut mode = |i| {
        b.engine.set_on((GUITAR, i), false);
        [b.drain(0), b.drain(1)].concat()[0].operands[1]
    };
    assert_eq!((mode(0), mode(1)), (1, 2));
}

#[test]
// TRLC-LINKS: REQ-FW-074
fn the_looper_footswitches_follow_its_state() {
    let mut b = Bench::new(fixture::library());
    let mut cmd = |st, c| {
        b.engine.now.looper = st;
        b.engine.looper_command(c);
        b.drain(1).last().unwrap().operands[1..].to_vec()
    };
    use LooperCmd::{PlayStop, RecordOverdub};
    assert_eq!(cmd(LooperState::Empty, RecordOverdub), [1, 0]);
    assert_eq!(cmd(LooperState::Playing, RecordOverdub), [2, 0]);
    assert_eq!(cmd(LooperState::Playing, PlayStop), [4, 0]);
}

/// A switch of the looper turns over what the DSP says it has: during an overdub it keeps the
/// direction, and the unit goes on showing that one.
#[test]
// TRLC-LINKS: REQ-FW-451
fn the_looper_switches_are_those_of_the_dsp() {
    let mut b = Bench::new(fixture::library());
    let mut press = |c, reported: Option<u32>| {
        b.engine.looper_command(c);
        let sent = b.drain(1).last().unwrap().operands[1..].to_vec();
        if let Some(switches) = reported {
            b.engine.report(1, 7, &[2, 0, 0, 0, switches]);
        }
        (sent, b.engine.now.reverse, b.engine.now.half)
    };
    use LooperCmd::{HalfSpeed, Reverse};
    let steps = [
        ((Reverse, Some(0)), (vec![7, 1], false, false)),
        ((Reverse, Some(1)), (vec![7, 1], true, false)),
        ((HalfSpeed, Some(3)), (vec![8, 1], true, true)),
        ((Reverse, Some(2)), (vec![7, 0], false, true)),
        ((HalfSpeed, None), (vec![8, 0], false, true)),
    ];
    for ((c, reported), want) in steps {
        assert_eq!(press(c, reported), want);
    }
    b.engine.started(1);
    assert!(!b.engine.now.half);
}

#[test]
// TRLC-LINKS: REQ-FW-003, REQ-FW-270
fn patterns_are_packed_by_step() {
    let mut p = Pattern::empty(16);
    p.vel[0][0] = 100;
    p.vel[5][1] = 64;
    let m = pattern_msg(2, &p);
    assert_eq!(m.operands[1..4], [2, 16, 8]);
    assert_eq!(m.operands[4..8], [100, 0, 0, 64 << 8]);
    assert_eq!(m.operands.len(), 4 + 32);
}

#[test]
// TRLC-LINKS: REQ-FW-345
fn a_dsp_is_told_which_pins_it_may_drive() {
    let mut b = Bench::new(fixture::library());
    let hello = |b: &mut Bench| {
        [0, 1].map(|dsp| {
            b.engine.starting(dsp);
            b.drain(dsp)
        })
    };
    let to = |dsp, word| alloc::vec![Msg::new(op::HELLO, &[dsp, word, 0])];
    assert_eq!(hello(&mut b), [to(1, 0), to(2, 0)]);
    b.engine.set_pins(3);
    assert_eq!(hello(&mut b), [to(1, 3), to(2, 3)]);
}

#[test]
// TRLC-LINKS: REQ-FW-051, REQ-FW-010
fn a_restarted_dsp_gets_everything_again() {
    let mut b = Bench::new(fixture::library());
    let p = b.preset(&[(KEYS, &samples::PIANO)]);
    let first = b.load(&p).unwrap();
    b.engine.starting(1);
    assert_eq!(b.drain(1), [Msg::new(op::HELLO, &[2, 0, 0])]);
    assert!(
        b.load(&p).unwrap().concat().is_empty(),
        "not before it says hello"
    );
    assert!(b.engine.started(1));
    let again = b.load(&p).unwrap();
    let loads = |m: &[Msg]| m.iter().filter(|m| m.op == op::RES_BEGIN).count();
    assert_eq!((loads(&again[0]), loads(&again[1])), (0, loads(&first[1])));
}

#[test]
// TRLC-LINKS: REQ-FW-283
fn the_playing_graph_stays_until_the_other_processor_has_its_data() {
    let mut b = Bench::new(fixture::library());
    let first = b.preset(&[(GUITAR, &samples::GATE)]);
    b.load(&first).unwrap();
    let next = b.preset(&[(DRUMS, &samples::DRUMS)]);
    let src = Source {
        shelf: &b.shelf,
        library: &b.library,
    };
    b.engine.load(&next, src).unwrap();
    let late = (0..2).find(|d| b.engine.ports[*d].has_transfers()).unwrap();
    assert!(b.sent_to(1 - late).is_empty(), "the data is not there yet");
    let data = b.sent_to(late);
    assert_eq!(
        data.last().unwrap().op,
        op::RES_END,
        "nothing more until it is taken"
    );
    assert!(b.sent_to(1 - late).is_empty());
    let tag = data.last().unwrap().operands[0];
    b.engine
        .report(late, msg::ACK, &[tag, op::RES_END as u32, 0]);
    for dsp in 0..2 {
        assert_eq!(b.sent_to(dsp)[0].op, op::GRAPH_BEGIN, "dsp {dsp}");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-268
fn notes_of_a_source_reach_the_part_on_the_other_dsp_only() {
    let mut b = Bench::new(fixture::library());
    let p = b.preset(&[(KEYS, &samples::PIANO)]);
    b.load(&p).unwrap();
    let there = (0..2)
        .find(|d| b.engine.now.route.has_part(*d, KEYS))
        .unwrap();
    let v = 0.5f32;
    for (kind, want) in [
        (
            played::NOTE_ON,
            Msg::new(op::NOTE_ON, &[1, 60, v.to_bits()]),
        ),
        (played::NOTE_OFF, Msg::new(op::NOTE_OFF, &[1, 60])),
        (played::BEND, Msg::new(op::PITCHBEND, &[1, v.to_bits()])),
        (
            played::CONTROL,
            Msg::new(op::CONTROL, &[1, 60, v.to_bits()]),
        ),
    ] {
        b.engine.pass_on(1 - there, KEYS, (kind, 60, v));
        assert_eq!(
            (b.drain(there), b.drain(1 - there)),
            ([want].into(), [].into())
        );
        b.engine.pass_on(there, KEYS, (kind, 60, v));
        let twice = [b.drain(0), b.drain(1)].concat();
        assert_eq!(twice, [], "its own DSP has played it");
    }
}

/// The parameters of the metronome in the graph of DSP 2, before its end.
// TRLC-LINKS: REQ-FW-400
fn click_of(b: &mut Bench, p: &Preset) -> Vec<(u32, f32)> {
    let sent = &b.load(p).unwrap()[1];
    let of = |m: &&Msg| m.op == op::PARAM_SET && m.target == b.engine.now.route.metronome;
    let graph = sent.iter().skip_while(|m| m.op != op::GRAPH_BEGIN);
    let built = graph.take_while(|m| m.op != op::GRAPH_END);
    let words = |m: &Msg| (m.operands[1], f32::from_bits(m.operands[2]));
    built.filter(of).map(words).collect()
}

#[test]
// TRLC-LINKS: REQ-FW-400, REQ-FW-073
fn a_graph_brings_the_state_of_the_metronome() {
    let mut b = Bench::new(fixture::library());
    let p = b.preset(&[(DRUMS, &samples::DRUMS)]);
    assert_eq!(
        click_of(&mut b, &p)[0],
        (0, 0.0),
        "off: the node's own state is on"
    );
    b.engine.set_metronome((true, -6.0));
    assert_eq!(click_of(&mut b, &p), [(0, 1.0), (1, -6.0)]);
    b.engine.set_metronome((false, -6.0));
    assert_eq!(click_of(&mut b, &p)[0], (0, 0.0));
}

/// Cycles of the graph a DSP was sent, by its nodes; tools that are off take none.
// TRLC-LINKS: REQ-FW-262, REQ-FW-134
fn cost(b: &Bench, dsp: usize, m: &[Msg]) -> u32 {
    let module = |ty: u32| {
        let item = b.engine.now.route.item(dsp, ty - ty::MODULE).unwrap();
        limits::SOUND + b.shelf.get(&item).unwrap().module.cycles
    };
    let node = |ty: u32| match ty {
        ty::GAIN => limits::GAIN,
        ty::GAIN2 => limits::GAIN2,
        ty::STRIP => limits::STRIP,
        ty::MONO => limits::MONO,
        ty if is_module(ty) => module(ty),
        _ => 0,
    };
    // the figure of the engine has these
    let fixed = [
        2 * limits::GAIN2 + limits::GAIN,
        4 * limits::GAIN2 + 3 * limits::STRIP,
    ];
    let all = nodes(m).iter().map(|n| node(n.0)).sum::<u32>();
    (limits::ENGINE[dsp] + all).saturating_sub(fixed[dsp])
}

/// The planned load is never less than the graph costs, and not much more.
// TRLC-LINKS: REQ-FW-262, REQ-FW-134
fn assert_planned(b: &mut Bench, blocks: &[(u8, &Sample)]) {
    let p = b.preset(blocks);
    let sent = b.load(&p).unwrap();
    for (d, m) in sent.iter().enumerate() {
        let (planned, real) = (b.engine.now.split.loads[d].cycles, cost(b, d, m));
        let names: Vec<_> = blocks.iter().map(|b| b.1.name).collect();
        let spare = 3 * limits::STRIP + 6 * limits::GAIN2;
        let is_right = (real..=real + spare).contains(&planned);
        assert!(is_right, "{names:?} DSP {}: {planned} for {real}", d + 1);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-262, REQ-FW-134
fn the_planned_load_covers_every_node_of_the_graph() {
    let mut b = Bench::new(fixture::library());
    let effects = [
        &samples::DRIVE,
        &samples::AMP,
        &samples::CHORUS,
        &samples::DELAY,
        &samples::REVERB,
        &samples::IRCAB,
    ];
    let players = [(KEYS, &samples::PIANO), (DRUMS, &samples::DRUMS)];
    assert_planned(&mut b, &[]);
    let pairs = effects
        .iter()
        .flat_map(|a| effects.iter().map(move |b| (*a, *b)));
    for (one, two) in pairs {
        assert_planned(&mut b, &[(GUITAR, one), (GUITAR, two)]);
        for (part, player) in players {
            assert_planned(&mut b, &[(GUITAR, one), (part, player), (part, two)]);
        }
    }
}

/// How many nodes a DSP gets.
// TRLC-LINKS: REQ-FW-467
fn count_nodes(m: &[Msg]) -> u32 {
    m.iter().filter(|m| m.op == op::NODE_ADD).count() as u32
}

#[test]
// TRLC-LINKS: REQ-FW-467
fn no_dsp_gets_more_nodes_than_it_takes() {
    let mut b = Bench::new(fixture::library());
    let heads = [
        &samples::GATE,
        &samples::DRIVE,
        &samples::AMP,
        &samples::CAB,
    ];
    let mut most = 0;
    for (k, head) in (0..11).flat_map(|k| heads.map(|h| (k, h))) {
        // cheap sounds with one input behind a stereo one run twice
        let mut guitar = alloc::vec![&samples::GATE; 11];
        guitar.insert(0, &samples::CHORUS);
        guitar[k + 1] = head;
        let part = |p: u8, first| {
            let rest = core::iter::repeat_n((p, &samples::GATE), 4);
            core::iter::once((p, first)).chain(rest)
        };
        let blocks: Vec<(u8, &Sample)> = guitar
            .into_iter()
            .map(|s| (GUITAR, s))
            .chain(part(KEYS, &samples::PIANO))
            .chain(part(DRUMS, &samples::DRUMS))
            .collect();
        let p = b.preset(&blocks);
        let sent = b.load(&p).unwrap();
        for (d, load) in b.engine.now.split.loads.iter().enumerate() {
            let n = count_nodes(&sent[d]);
            assert_eq!(n, load.nodes, "dsp {d} {k} {}", head.name);
            assert!(n <= place::NODES, "dsp {d}: {n} with {k} {}", head.name);
            most = most.max(n);
        }
    }
    assert!(most > 24, "the test does not come near the limit: {most}");
}

#[test]
// TRLC-LINKS: REQ-FW-262, REQ-FW-271, REQ-FW-134
fn the_planned_load_covers_a_whole_unit_sound() {
    for (part, s) in [
        (KEYS, samples::PIANO),
        (GUITAR, samples::AMP),
        (DRUMS, samples::DRUMS),
    ] {
        let mut files = MemFiles::default();
        let whole = fixture::whole_unit(fixture::module(&s), s.name);
        files.add(crate::files::Kind::Module, &whole);
        assert_planned(&mut Bench::new(files), &[(part, &s)]);
    }
}

/// The part on DSP 2 may want one channel of the two that come over.
#[test]
// TRLC-LINKS: REQ-FW-262, REQ-FW-277
fn mixing_for_the_second_part_of_a_whole_unit_sound_is_planned() {
    let s = &samples::PIANO;
    let load = |inputs| {
        let mut files = MemFiles::default();
        let whole = fixture::whole_unit_of(fixture::module(s), s.name, (inputs, 2));
        files.add(crate::files::Kind::Module, &whole);
        let mut b = Bench::new(files);
        let p = b.preset(&[(KEYS, s)]);
        let sent = b.load(&p).unwrap();
        let mono = nodes(&sent[1]).iter().filter(|n| n.0 == ty::MONO).count();
        (mono, b.engine.now.split.loads[1].cycles)
    };
    let (stereo, mixed) = (load(2), load(1));
    assert_eq!((stereo.0, mixed.0), (0, 1));
    assert_eq!(mixed.1, stereo.1 + limits::MONO);
}

/// A library with one module: `s` at the limits `l`.
// TRLC-LINKS: REQ-FW-285
fn at_limit(s: &Sample, size: Size, l: Limits) -> Bench {
    let mut m = fixture::module(s);
    (m.size, m.cycles) = (size, l.cycles);
    m.image.code = alloc::vec![0; l.code as usize];
    let state = l.internal - m.image.data.len() as u32 - m.image.bss;
    // the class in the data repeats the size of the state
    (m.image.state_int, m.image.data[5]) = (state, state);
    let mut files = MemFiles::default();
    files.add(crate::files::Kind::Module, &fixture::file(&m));
    Bench::new(files)
}

#[test]
// TRLC-LINKS: REQ-FW-285
fn a_module_at_its_limit_can_be_placed_alone() {
    let sounds = [
        (GUITAR, &samples::DRIVE),
        (GUITAR, &samples::CHORUS),
        (KEYS, &samples::PIANO),
        (DRUMS, &samples::DRUMS),
    ];
    for (size, l) in [(Size::Normal, limits::NORMAL), (Size::Large, limits::LARGE)] {
        for (part, s) in sounds {
            let mut b = at_limit(s, size, l);
            let p = b.preset(&[(part, s)]);
            let job = plan::job(&p, b.source());
            let mut one = [0; 3];
            one[part as usize] = 1;
            let forced = [one, [0; 3]].map(|first| job.forced(first).map(|s| s.first));
            assert_eq!(forced, [Ok(one), Ok([0; 3])], "{} {size:?}", s.name);
            assert!(b.load(&p).is_ok());
        }
    }
}

#[test]
// TRLC-LINKS: REQ-FW-285, REQ-FW-263
fn a_module_far_over_the_limit_is_refused() {
    let over = Limits {
        cycles: limits::LARGE.cycles / 10 * 11,
        ..limits::LARGE
    };
    let mut b = at_limit(&samples::DRIVE, Size::Large, over);
    let p = b.preset(&[(GUITAR, &samples::DRIVE)]);
    assert!(b.load(&p).unwrap_err().contains("processor time"));
}

#[test]
// TRLC-LINKS: REQ-FW-285, REQ-FW-271
fn a_whole_unit_module_at_its_limit_can_be_placed() {
    let l = limits::LARGE;
    for part in [GUITAR, KEYS] {
        let mut b = whole_unit_of(l.cycles, l.code);
        let p = b.preset(&[(part, &samples::AMP)]);
        assert!(b.load(&p).is_ok(), "part {part}");
        let on = &b.engine.now.route.parts[part as usize][0].slots;
        assert_eq!([on[0].0, on[1].0], [0, 1], "a node on each DSP");
    }
}

/// A module for the whole unit with these cycles and instructions on each DSP.
// TRLC-LINKS: REQ-FW-285, REQ-FW-271
fn whole_unit_of(cycles: u32, code: u32) -> Bench {
    let mut m = fixture::module(&samples::AMP);
    m.cycles = cycles;
    m.image.code = alloc::vec![0; code as usize];
    let mut files = MemFiles::default();
    let whole = fixture::whole_unit(m, "All of it");
    files.add(crate::files::Kind::Module, &whole);
    Bench::new(files)
}

#[test]
// TRLC-LINKS: REQ-FW-285, REQ-FW-263, REQ-FW-271
fn a_whole_unit_module_fits_to_the_last_cycle_of_the_busier_dsp() {
    let load = |cycles: u32| {
        let mut b = whole_unit_of(cycles, 100);
        let p = b.preset(&[(GUITAR, &samples::AMP)]);
        b.load(&p).map(|_| b.engine.now.split.loads)
    };
    let loads = load(1000).unwrap();
    let spare = loads.map(|l| limits::FULL - l.cycles);
    let most = 1000 + spare[0].min(spare[1]);
    assert!(load(most).is_ok());
    let e = load(most + 1).unwrap_err();
    assert!(e.contains("processor time"), "{e}");
}

#[test]
// TRLC-LINKS: REQ-FW-262, REQ-FW-271
fn a_whole_unit_module_without_a_figure_counts_like_any_other_without_one() {
    let m = fixture::module(&samples::AMP);
    let file = fixture::changed(&fixture::whole_unit(m, "New"), b"MXHD", |h| {
        h[32..36].fill(0);
        h[48] |= 1;
    });
    let mut files = MemFiles::default();
    files.add(crate::files::Kind::Module, &file);
    let mut b = Bench::new(files);
    let p = b.preset(&[(GUITAR, &samples::AMP)]);
    b.load(&p).unwrap();
    let sounds = b.engine.now.split.loads.map(|l| l.cycles - l.engine);
    assert!(sounds.iter().all(|c| *c >= 100_000), "{sounds:?}");
}

/// The library's response as the choice of a cabinet's first control.
// TRLC-LINKS: REQ-FW-288
fn room(b: &Bench) -> Data {
    let ir = b.library.of(crate::files::Kind::Ir).next().unwrap();
    Data {
        param: 0,
        item: ir.id,
        name: "Room".into(),
    }
}

/// A library with a cabinet that takes `cycles` and a response of `samples`, and the preset that
/// plays both.
// TRLC-LINKS: REQ-FW-288
fn with_item(cycles: u32, samples: usize) -> (Bench, Preset) {
    let mut m = fixture::module(&samples::IRCAB);
    m.cycles = cycles;
    let mut files = MemFiles::default();
    files.add(crate::files::Kind::Module, &fixture::file(&m));
    files.add(crate::files::Kind::Ir, &fixture::ir("Room", samples));
    let b = Bench::new(files);
    let mut p = b.preset(&[(GUITAR, &samples::IRCAB)]);
    p.parts[0][0].data.push(room(&b));
    (b, p)
}

#[test]
// TRLC-LINKS: REQ-FW-288, REQ-FW-263
fn a_preset_that_just_fits_with_its_item_is_loaded() {
    let room = limits::free(0).max(limits::free(1)) - limits::SOUND;
    let item = limits::IR_CYCLES;
    for samples in [64, 2048, 5000] {
        let (mut b, p) = with_item(room - item, samples as usize);
        assert!(b.load(&p).is_ok(), "{samples}");
        let (mut b, p) = with_item(room - item + 1, samples as usize);
        let e = b.load(&p).unwrap_err();
        assert!(e.contains("processor time"), "{e}");
        let sent = [b.sent_to(0), b.sent_to(1)].concat();
        let loads = |m: &Msg| [op::RES_BEGIN, op::GRAPH_BEGIN].contains(&m.op);
        assert!(!sent.iter().any(loads));
        // without its item it plays
        let mut empty = p.clone();
        empty.parts[0][0].data.clear();
        assert!(b.load(&empty).is_ok());
    }
}

/// Ten sounds with a response play, five on each DSP. One more is refused, and the player reads how many are too
/// many and which kind of sound makes room; the preset before it plays on.
#[test]
// TRLC-LINKS: REQ-FW-290, REQ-FW-300, REQ-FW-263
fn a_response_too_many_is_refused_in_words() {
    let (mut b, mut p) = with_item(1000, 64);
    let one = p.parts[0][0].clone();
    p.parts[0].resize(2 * limits::IR_NODES as usize, one.clone());
    b.load(&p).unwrap();
    let on = b.engine.now.split.loads.map(|l| l.items.responses);
    assert_eq!(on, [limits::IR_NODES; 2]);
    p.parts[0].push(one);
    let told = "Too many impulse responses (6 on a processor, 5 at most): remove a sound with one";
    assert_eq!(b.load(&p).unwrap_err(), told);
}

/// Classes: number and name (contract §3).
const DRIVE: (u32, &str) = (1, "drive");
const AMP: (u32, &str) = (2, "amp");
const CAB: (u32, &str) = (3, "cab");

/// A stereo sound and after it a mono one of class `class` that takes `cycles`.
// TRLC-LINKS: REQ-FW-288, REQ-FW-291, REQ-FW-299
fn mono_of((class, class_name): (u32, &'static str), cycles: u32) -> (Bench, Preset) {
    let mono = Sample {
        class,
        class_name,
        cycles,
        io: (1, 1),
        ..samples::IRCAB
    };
    let mut files = MemFiles::default();
    let mono = fixture::file(&fixture::module(&mono));
    files.add(crate::files::Kind::Module, &mono);
    let stereo = fixture::module(&samples::CHORUS);
    files.add(crate::files::Kind::Module, &fixture::file(&stereo));
    files.add(crate::files::Kind::Ir, &fixture::ir("Room", 512));
    let b = Bench::new(files);
    let p = b.preset(&[(GUITAR, &samples::CHORUS), (GUITAR, &samples::IRCAB)]);
    (b, p)
}

/// The same with one that runs for each side.
// TRLC-LINKS: REQ-FW-288, REQ-FW-291
fn mono_after_stereo() -> (Bench, Preset) {
    mono_of(CAB, 1000)
}

#[test]
// TRLC-LINKS: REQ-FW-299, REQ-FW-288
fn a_drive_or_amplifier_runs_once_unless_the_player_wants_both_sides() {
    let one = limits::SOUND + 1000;
    for class in [DRIVE, AMP] {
        let (mut b, mut p) = mono_of(class, 1000);
        let mut seen = |p: &Preset| {
            b.load(p).unwrap();
            let n = &b.engine.now.route.parts[0][1];
            let need = plan::job(p, b.source()).chains[0][1];
            (n.slots.len(), n.is_mixed, n.has_choice, need.cycles)
        };
        assert_eq!(seen(&p), (1, true, true, one + limits::MONO));
        p.parts[0][1].stereo = true;
        assert_eq!(seen(&p), (2, false, true, 2 * one));
        // a mono signal in front: the choice stays and costs nothing
        p.parts[0].swap(0, 1);
        assert_eq!(plan::job(&p, b.source()).chains[0][0].cycles, one);
    }
}

#[test]
// TRLC-LINKS: REQ-FW-299
fn what_the_second_run_takes_is_known() {
    let (b, mut p) = mono_of(AMP, 1000);
    p.parts[0][1].data.push(room(&b));
    let cycles = |p: &Preset| plan::job(p, b.source()).chains[0][1].cycles;
    let once = cycles(&p);
    p.parts[0][1].stereo = true;
    let block = &p.parts[0][1];
    let open = b.shelf.get(&block.module.id).unwrap();
    let more = plan::second_run(open, block, &b.library);
    assert_eq!(cycles(&p), once + more);
}

#[test]
// TRLC-LINKS: REQ-FW-299, REQ-FW-291
fn other_sounds_run_for_each_side_without_a_choice() {
    let (mut b, mut p) = mono_after_stereo();
    p.parts[0][1].stereo = true;
    b.load(&p).unwrap();
    let n = &b.engine.now.route.parts[0][1];
    assert_eq!((n.slots.len(), n.has_choice), (2, false));
}

#[test]
// TRLC-LINKS: REQ-FW-300
fn a_refusal_names_the_sound_to_move_when_that_is_enough() {
    let free = limits::free(0).min(limits::free(1));
    let refused = |cycles: u32| {
        let (mut b, p) = mono_of(CAB, cycles);
        b.load(&p).unwrap_err()
    };
    let e = refused(free * 6 / 10);
    let order = alloc::format!(
        "move {} behind {}",
        samples::CHORUS.name,
        samples::IRCAB.name
    );
    assert!(e.starts_with("Too much processor time (1"), "{e}");
    assert!(e.ends_with(&order), "{e}");
    let e = refused(free * 11 / 10);
    assert!(e.ends_with("%): remove a sound"), "{e}");
}

#[test]
// TRLC-LINKS: REQ-FW-300
fn a_refusal_names_the_input_that_has_to_be_mono() {
    let free = limits::free(0).min(limits::free(1));
    let (mut b, mut p) = mono_of(AMP, free * 6 / 10);
    p.parts[0][1].stereo = true;
    let e = b.load(&p).unwrap_err();
    let input = alloc::format!("%): set {}'s input to Mono", samples::IRCAB.name);
    assert!(e.ends_with(&input), "{e}");
}

#[test]
// TRLC-LINKS: REQ-FW-300
fn an_instrument_is_not_to_be_moved() {
    let mut files = MemFiles::default();
    let mono = Sample {
        cycles: limits::free(0) * 6 / 10,
        io: (1, 1),
        ..samples::IRCAB
    };
    for m in [&mono, &samples::PIANO].map(fixture::module) {
        files.add(crate::files::Kind::Module, &fixture::file(&m));
    }
    let mut b = Bench::new(files);
    let p = b.preset(&[(KEYS, &samples::PIANO), (KEYS, &samples::IRCAB)]);
    let e = b.load(&p).unwrap_err();
    assert!(e.ends_with("%): remove a sound"), "{e}");
}

#[test]
// TRLC-LINKS: REQ-FW-291
fn a_sound_that_runs_for_each_channel_mixes_nothing() {
    let (mut b, p) = mono_after_stereo();
    b.load(&p).unwrap();
    let nodes = &b.engine.now.route.parts[0][1];
    assert_eq!((nodes.slots.len(), nodes.is_mixed), (2, false));
}

#[test]
// TRLC-LINKS: REQ-FW-288
fn an_item_counts_for_each_run_of_its_sound() {
    let item = limits::IR_CYCLES;
    let (b, mut p) = mono_after_stereo();
    let cycles = |p: &Preset| plan::job(p, b.source()).chains[0][1].cycles;
    assert_eq!(cycles(&p), 2 * (limits::SOUND + 1000));
    p.parts[0][1].data.push(room(&b));
    assert_eq!(cycles(&p), 2 * (limits::SOUND + 1000 + item));
    let items = plan::job(&p, b.source()).chains[0][1].items;
    assert_eq!((items.models, items.responses), (0, 2));
}

/// A preset with a feather model in a sound with `state` words of its own.
// TRLC-LINKS: REQ-FW-288
fn with_feather(state: u32) -> (Bench, Preset) {
    let mut m = fixture::capture(&samples::IRCAB, 1000);
    (m.image.state_int, m.image.data[5]) = (state, state);
    let mut files = MemFiles::default();
    files.add(crate::files::Kind::Module, &fixture::file(&m));
    let model = fixture::model_of("Feather", fixture::feather());
    files.add(crate::files::Kind::Model, &model);
    let b = Bench::new(files);
    let mut p = b.preset(&[(GUITAR, &samples::IRCAB)]);
    p.parts[0][0].data.push(Data {
        param: 0,
        item: b.library.of(crate::files::Kind::Model).next().unwrap().id,
        name: String::new(),
    });
    (b, p)
}

#[test]
// TRLC-LINKS: REQ-FW-288, REQ-FW-263
fn a_model_takes_internal_memory_beside_its_sound() {
    let (b, p) = with_feather(100);
    let words = limits::model_words(&fixture::feather()).unwrap();
    let job = plan::job(&p, b.source());
    assert_eq!(job.chains[0][0].state, 100 + words);
    let most = limits::INTERNAL_WORDS - words - job.modules[0].data;
    let (mut b, p) = with_feather(most);
    assert!(b.load(&p).is_ok());
    let (mut b, p) = with_feather(most + 1);
    assert!(b.load(&p).unwrap_err().contains("memory"));
}

#[test]
// TRLC-LINKS: REQ-FW-290, REQ-FW-010
fn a_sound_with_a_model_gets_a_stereo_signal_mixed() {
    let mut m = fixture::capture(&samples::IRCAB, 1000);
    (m.image.n_out, m.image.data[2]) = (1, 1);
    let mut files = MemFiles::default();
    files.add(crate::files::Kind::Module, &fixture::file(&m));
    let stereo = fixture::module(&samples::CHORUS);
    files.add(crate::files::Kind::Module, &fixture::file(&stereo));
    let mut b = Bench::new(files);
    let p = b.preset(&[(GUITAR, &samples::CHORUS), (GUITAR, &samples::IRCAB)]);
    let sent = b.load(&p).unwrap();
    let all: Vec<_> = sent.iter().flat_map(|m| nodes(m)).collect();
    let modules: Vec<_> = all.iter().filter(|n| is_module(n.0)).collect();
    assert_eq!(modules.len(), 2);
    assert_eq!((modules[1].1.len(), modules[1].2.len()), (1, 1));
    let mono = all.iter().find(|n| n.0 == ty::MONO).unwrap();
    assert_eq!(mono.2, modules[1].1);
    let need = plan::job(&p, b.source()).chains[0][1];
    assert_eq!(need.cycles, limits::SOUND + 1000 + limits::MONO);
}

#[test]
// TRLC-LINKS: REQ-FW-051, REQ-FW-283
fn after_a_restart_no_graph_from_before_is_held() {
    let (mut b, p) = with_item(1000, 64);
    let is_held = |b: &mut Bench| {
        let src = Source {
            shelf: &b.shelf,
            library: &b.library,
        };
        b.engine.load(&p, src).unwrap();
        b.engine.is_held()
    };
    b.load(&p).unwrap();
    assert!(is_held(&mut b));
    b.engine.starting(0);
    b.engine.started(0);
    assert!(!is_held(&mut b), "the DSP has forgotten it");
}
