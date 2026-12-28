// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The two DSPs as the application uses them: load a preset, play notes, move controls. What
//! goes out waits in a [`resources::Port`] for each DSP; the link takes it from there.
pub mod boot;
pub mod graph;
pub mod pins;
pub mod place;
pub mod plan;
pub mod resources;
pub mod volume;
pub mod want;
pub mod wire;

use crate::files::Files;
use crate::preset::{
    At, Drums, ItemId, LooperCmd, Pattern, Preset, SourceRoute, Strip, DRUMS, LANES, PARTS,
};
use alloc::string::String;
use alloc::vec::Vec;
use graph::{click_params, strip_params, Route};
pub use graph::{TAG_ACK, TAG_PIECE, TAG_RES};
pub use place::Split;
use place::Tool;
pub use plan::{plan, Source};
use resources::Port;
use volume::Volume;
use want::Want;
use wire::{buf, fault, op, played, Msg};
pub use wire::{lin_db, Event, GuardState, LooperState, StoppedIn};

/// Period of the load reports, ms.
const LOAD_PERIOD: f32 = 250.0;
/// As often DSP 1 reports the level of the guitar, and DSP 2 that of the sum of all parts.
const METERS: [&[u32]; 2] = [
    &[LOAD_PERIOD.to_bits(), 1, buf::GUITAR],
    &[LOAD_PERIOD.to_bits(), 2, buf::BUS[0], buf::BUS[1]],
];
/// Time a control takes to reach a new value, ms.
const RAMP: f32 = 20.0;

/// A continuous controller of an instrument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    ModWheel,
    Expression,
    Sustain,
    Aftertouch,
    /// Any other MIDI controller, which a sound can follow with `[midi:ctrl N]`.
    Other(u8),
}

impl Control {
    /// The engine's number for it (MIDI controller numbers; 128 is aftertouch).
    // TRLC-LINKS: REQ-FW-002
    pub fn number(self) -> u32 {
        match self {
            Control::ModWheel => 1,
            Control::Expression => 11,
            Control::Sustain => 64,
            Control::Aftertouch => 128,
            Control::Other(n) => n.into(),
        }
    }
}

/// Tempo and whether the sequencer runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transport {
    pub play: bool,
    pub bpm: f32,
    /// Percent.
    pub swing: u8,
}

/// In the flags of TRANSPORT: the DSP jumps to the place, or works off what it is away from it.
const JUMP: u32 = 2;
const SYNC: u32 = 4;
/// 16th steps in a µs at one beat a minute.
const STEPS_PER_US: f64 = 4.0 / 60e6;

/// The place of the sequencers in their song, in 16th steps, at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    steps: f64,
    at: u64,
    /// The song begins there: its first step is to be heard.
    is_start: bool,
}

impl Place {
    /// The place at `now`, at a tempo that has not changed since. A start that goes out less than half a step
    /// late is not shortened.
    // TRLC-LINKS: REQ-FW-402, REQ-FW-403
    fn after(&self, now: u64, t: Transport) -> f64 {
        let steps = now.saturating_sub(self.at) as f64 * t.bpm as f64 * STEPS_PER_US;
        if !t.play || self.is_start && steps < 0.5 {
            return self.steps;
        }
        self.steps + steps
    }
}

/// Time in which a bypassed block fades out (10 ms in `dsp/engine/graph.c`) after its message
/// has gone, in µs, with as much again for the way.
const FADE_US: u64 = 20_000;
/// So long at most does the main loop put off its other work for a change of the graphs.
const SWITCH_US: u64 = 10_000;
/// So much of a gap between two passes counts as time in which a DSP could have been heard. Not nothing, so
/// that a dead DSP is found also when every pass is slow.
const GAP_US: u64 = 100_000;

/// The word in HELLO that lets a DSP give out full level: "FULL".
const FULL: u32 = 0x4655_4C4C;

/// Whether the tuner runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tuner {
    #[default]
    Off,
    /// The sounds on its DSP fade out first; the time at which that began, once it has.
    Fading(Option<u64>),
    On,
}

/// The graphs of a preset and what runs in them.
#[derive(Clone, Debug, Default)]
pub struct Graphs {
    pub route: Route,
    /// Where the blocks run, with the estimated loads.
    pub split: Split,
    /// The looper as its DSP has reported it.
    pub looper: LooperState,
    pub reverse: bool,
    pub half: bool,
    /// Where the notes of its MIDI source go.
    source: SourceRoute,
    tuner: Tuner,
    /// The sounds with a node on the tuner's DSP are bypassed.
    resting: bool,
}

// ENGMODEL-LINKS: IF-FW-DSP-LINK
#[derive(Debug)]
pub struct Engine {
    pub ports: [Port; 2],
    /// The word `pins` of HELLO: `pins::DRIVEN`, another one only in tests.
    pins: u32,
    /// The preset that plays, or that waits for its data.
    pub now: Graphs,
    /// What plays while `now` waits.
    old: Option<Graphs>,
    /// The DSPs have been sent a graph since they started.
    has_graph: bool,
    sent: u32,
    up: [bool; 2],
    /// The sound modules that each DSP has been given a node of since it started: their code can have
    /// changed any of its memory.
    ran: [Vec<ItemId>; 2],
    pub transport: Transport,
    place: Place,
    /// Each DSP has been told where in the song it is.
    placed: [bool; 2],
    /// On, and level in dB.
    metronome: (bool, f32),
    /// The pattern that the sequencer page shows.
    pub shown: usize,
    /// Another graph is being made ready, which will have all of the preset in it: until then nothing
    /// of the preset goes to the one that plays.
    pub awaits: bool,
    clock: u64,
    /// The time in which the DSPs were served: a gap between two passes counts as [`GAP_US`] at most.
    served: u64,
    /// When the graph that played was given up last.
    begun: u64,
    /// The time served when the last graph of each DSP was sent to its end.
    ended: [u64; 2],
    /// Graphs loaded, counted on and on.
    number: u32,
    volume: Volume,
    /// Full level at the outputs, and what the DSPs were told when they started.
    pub is_full: bool,
    told_full: [bool; 2],
    /// No DSP is told of full level.
    is_locked: bool,
}

/// Full level is locked. After a start of DSP 2 its output can stay one word off: samples near full scale leave it
/// behind the guard and the volume, which cannot hold them (seen in the simulator, scenario first-start). It is
/// false only when two things are done: the engine starts its converter port right each time, and the scenarios show
/// it; and an effect that stays loud after the player has stopped is bypassed, with measured figures
/// (ADR-FW-LOUD-AFTER-PLAYING).
const FULL_LEVEL_IS_LOCKED: bool = true;

impl Default for Engine {
    // TRLC-LINKS: REQ-FW-010
    fn default() -> Self {
        Engine {
            ports: Default::default(),
            pins: pins::DRIVEN,
            now: Graphs::default(),
            old: None,
            has_graph: false,
            sent: 0,
            up: [false; 2],
            ran: Default::default(),
            transport: Transport {
                play: false,
                bpm: 120.0,
                swing: 0,
            },
            place: Place::default(),
            placed: [false; 2],
            metronome: (false, 0.0),
            shown: 0,
            awaits: false,
            clock: 0,
            served: 0,
            begun: 0,
            ended: [0; 2],
            number: 0,
            volume: Volume::default(),
            is_full: false,
            told_full: [false; 2],
            is_locked: FULL_LEVEL_IS_LOCKED,
        }
    }
}

/// What the looper of the DSP is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopTo {
    /// The first take; the DSP goes on to what follows when there is one.
    Record,
    Overdub,
    Play,
    Stop,
    Undo,
    Clear,
    Reverse(bool),
    Half(bool),
    Once,
}

impl LoopTo {
    /// The words of the command (docs/dsp-protocol.md).
    // TRLC-LINKS: REQ-FW-074
    fn words(self) -> [u32; 2] {
        match self {
            LoopTo::Record | LoopTo::Overdub | LoopTo::Play | LoopTo::Stop => [self.moves(), 0],
            LoopTo::Undo => [5, 0],
            LoopTo::Clear => [6, 0],
            LoopTo::Reverse(on) => [7, on as u32],
            LoopTo::Half(on) => [8, on as u32],
            LoopTo::Once => [9, 0],
        }
    }
    /// The commands that change what the looper does with the loop.
    // TRLC-LINKS: REQ-FW-074
    fn moves(self) -> u32 {
        match self {
            LoopTo::Record => 1,
            LoopTo::Overdub => 2,
            LoopTo::Play => 3,
            _ => 4,
        }
    }
}

/// The looper's command for the record footswitch in state `st`: record, overdub or play.
// TRLC-LINKS: REQ-FW-074
fn record_op(st: LooperState) -> LoopTo {
    match st {
        LooperState::Recording | LooperState::Overdubbing => LoopTo::Play,
        LooperState::Playing => LoopTo::Overdub,
        _ => LoopTo::Record,
    }
}

/// The looper's command for the play footswitch in state `st`: stop or play.
// TRLC-LINKS: REQ-FW-074
fn play_op(st: LooperState) -> LoopTo {
    match st {
        LooperState::Playing | LooperState::Overdubbing | LooperState::Recording => LoopTo::Stop,
        _ => LoopTo::Play,
    }
}

/// The steps of a pattern, a velocity for each lane, four to a word.
// TRLC-LINKS: REQ-FW-003, REQ-FW-270
fn pattern_msg(id: usize, p: &Pattern) -> Msg {
    let steps = 0..p.len as usize;
    let flat: Vec<u8> = steps.flat_map(|s| p.vel.map(|lane| lane[s])).collect();
    let mut o = alloc::vec![id as u32, p.len as u32, LANES as u32];
    let word = |c: &[u8]| (0..).zip(c).fold(0, |w, (i, b)| w | (*b as u32) << (8 * i));
    o.extend(flat.chunks(4).map(word));
    Msg::new(op::PATTERN_SET, &o)
}

/// Add the sound modules among `wants` to those that have run.
// TRLC-LINKS: REQ-FW-410
fn note_modules((ran, wants): (&mut Vec<ItemId>, &Vec<Want>)) {
    for w in wants.iter().filter(|w| w.is_module()) {
        if !ran.contains(&w.item) {
            ran.push(w.item);
        }
    }
}

impl Engine {
    /// The sound modules that may have run on DSP `dsp` since it started.
    // TRLC-LINKS: REQ-FW-410
    pub fn has_run(&self, dsp: usize) -> &[ItemId] {
        &self.ran[dsp]
    }

    /// A DSP has started and says hello: it knows nothing. True when both are there.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-051
    pub fn started(&mut self, dsp: usize) -> bool {
        self.ports[dsp].reset();
        self.ports[dsp].send(Msg::new(op::LOAD_SUB, &[LOAD_PERIOD.to_bits()]));
        self.ports[dsp].send(Msg::new(op::METER_SUB, METERS[dsp]));
        self.up[dsp] = true;
        self.placed[dsp] = false;
        self.now.looper = LooperState::Empty;
        self.now.reverse = false;
        self.now.half = false;
        self.up == [true; 2]
    }

    /// The word `pins` that the DSPs get.
    // TRLC-LINKS: REQ-FW-346
    pub fn pins(&self) -> u32 {
        self.pins
    }

    /// Simulator test builds only: the word `pins` for the DSPs that start from now on.
    // TRLC-LINKS: REQ-FW-024, REQ-FW-345
    #[cfg(any(test, feature = "sim-test-hooks"))]
    pub fn set_pins(&mut self, word: u32) {
        self.pins = word;
    }

    /// A DSP is being started: it gets the hello message with its number and the pins that it may
    /// drive, and nothing else yet.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-051, REQ-FW-345, REQ-FW-496
    pub fn starting(&mut self, dsp: usize) {
        self.up[dsp] = false;
        if dsp == 1 {
            self.volume.restart();
        }
        let is_full = self.is_full && !self.is_locked;
        self.told_full[dsp] = is_full;
        let level = if is_full { FULL } else { 0 };
        self.old = None;
        self.has_graph = false;
        self.ran[dsp].clear();
        self.ports[dsp].reset();
        self.ports[dsp].send(Msg::new(op::HELLO, &[dsp as u32 + 1, self.pins, level]));
    }

    // TRLC-LINKS: REQ-FW-295
    pub fn runs(&self, dsp: usize) -> bool {
        self.up[dsp]
    }

    // TRLC-LINKS: REQ-FW-050
    pub fn is_up(&self) -> bool {
        self.up == [true; 2]
    }

    /// Whether the preset is still on its way to the DSPs.
    // TRLC-LINKS: REQ-FW-269
    pub fn is_loading(&self) -> bool {
        self.is_up() && !self.ports.iter().all(Port::is_idle)
    }

    /// Play a preset. When it cannot, the reason; what plays then goes on.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-260, REQ-FW-263
    // ENGMODEL-LINKS: IF-FW-MODULE-LOADER
    pub fn load(&mut self, p: &Preset, src: Source) -> Result<(), String> {
        let split = plan(p, src)?;
        let wants = plan::wants(p, &split, src);
        resources::check(&wants[0])?;
        resources::check(&wants[1])?;
        let last = core::mem::replace(
            &mut self.now,
            Graphs {
                split,
                source: p.source,
                ..Graphs::default()
            },
        );
        self.transport.swing = p.drums.swing;
        if !self.is_up() {
            return Ok(());
        }
        if self.has_graph && self.old.is_none() {
            self.old = Some(last);
        }
        self.ran.iter_mut().zip(&wants).for_each(note_modules);
        self.number = self.number.wrapping_add(1);
        let start = graph::Start {
            ids: [0, 1].map(|d| self.ports[d].provide(&wants[d])),
            number: self.number,
            click: (
                self.metronome.0 && self.has_room(Tool::Metronome),
                self.metronome.1,
            ),
        };
        let (msgs, route) = graph::build((p, &split), src, start);
        self.now.route = route;
        for (port, msgs) in self.ports.iter_mut().zip(msgs) {
            msgs.into_iter().for_each(|m| port.send(m));
        }
        self.route_midi(p);
        self.set_drums(&p.drums);
        // behind the graph for its nodes; after the start of one DSP also where both are
        let is_new = self.placed != [true; 2];
        self.both(Msg::new(op::TRANSPORT, &[is_new as u32 * SYNC]));
        Ok(())
    }

    /// Messages that have gone to the DSPs, counted on and on.
    // TRLC-LINKS: REQ-FW-284
    pub fn sent_count(&self) -> u32 {
        self.sent
    }

    /// Whether a DSP plays the graph that was wanted last.
    // TRLC-LINKS: REQ-FW-302
    pub fn has_changed(&self, dsp: usize) -> bool {
        self.ports[dsp].plays_the_last()
    }

    /// Whether the preset before still plays because data for the new one is missing.
    // TRLC-LINKS: REQ-FW-283
    pub fn is_held(&self) -> bool {
        self.old.is_some()
    }

    /// The data of the new preset does not come: what plays goes on. False when nothing plays.
    // TRLC-LINKS: REQ-FW-284
    pub fn abandon(&mut self) -> bool {
        let Some(old) = self.old.take() else {
            return false;
        };
        self.now = old;
        self.ports.iter_mut().for_each(Port::abandon);
        (0..PARTS as u8).for_each(|part| self.all_notes_off(part));
        self.send_transport(0);
        true
    }

    /// Load what the preset `p` needs while nothing else is to be done: it may come next.
    // TRLC-LINKS: REQ-FW-264
    pub fn load_ahead(&mut self, p: &Preset, src: Source) {
        let Ok(split) = plan(p, src) else {
            return;
        };
        let wants = plan::wants(p, &split, src);
        if self.is_up() {
            self.ports[0].provide_ahead(&wants[0]);
            self.ports[1].provide_ahead(&wants[1]);
        }
    }

    // TRLC-LINKS: REQ-FW-010
    fn both(&mut self, m: Msg) {
        self.ports[0].send(m.clone());
        self.ports[1].send(m);
    }

    /// Whether the next preset waits as a whole: what is played is for the one that plays. When one DSP has
    /// begun to change, both take it for the new one.
    // TRLC-LINKS: REQ-FW-401
    fn waits(&self) -> bool {
        self.ports.iter().all(Port::keeps_graph)
    }

    /// The DSPs that have blocks of `part` in what plays, or in the preset that begins.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-401
    fn heard_by(&self, part: u8) -> [bool; 2] {
        let g = match self.waits() {
            true => self.old.as_ref(),
            false => Some(&self.now),
        };
        [0, 1].map(|d| g.is_some_and(|g| g.route.has_part(d, part)))
    }

    /// A message for the instruments of the DSPs `to`, before a preset that waits.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-401
    fn play(&mut self, to: [bool; 2], m: Msg) {
        let waits = self.waits();
        for (port, _) in self.ports.iter_mut().zip(to).filter(|(_, t)| *t) {
            match waits {
                true => port.send_first(m.clone()),
                false => port.send(m.clone()),
            }
        }
    }

    /// A note or controller for the DSPs `to`: all of them get it or none, so that the halves of a
    /// whole-unit module stay the same.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-278
    fn send_part(&mut self, to: [bool; 2], m: Msg) {
        let mut here = self.ports.iter().zip(to).filter(|(_, t)| *t);
        if here.any(|(p, _)| p.is_full()) {
            self.ports[0].dropped += 1;
        } else {
            self.play(to, m);
        }
    }

    /// The end of a note or of all: it is never dropped.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-401
    fn send_end(&mut self, to: [bool; 2], m: Msg) {
        self.ports.iter_mut().for_each(|p| p.make_room(&m));
        self.play(to, m);
    }

    /// A bend or controller; a preset that waits begins with the last one.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-401
    fn send_state(&mut self, part: u8, m: Msg) {
        self.send_part(self.heard_by(part), m.clone());
        if self.waits() {
            let has = [0, 1].map(|d| self.now.route.has_part(d, part));
            for (port, _) in self.ports.iter_mut().zip(has).filter(|(_, h)| *h) {
                port.send_state(m.clone());
            }
        }
    }

    // TRLC-LINKS: REQ-FW-002
    pub fn note_on(&mut self, part: u8, note: u8, velocity: f32) {
        let o = [part as u32, note as u32, velocity.to_bits()];
        self.send_part(self.heard_by(part), Msg::new(op::NOTE_ON, &o));
    }
    // TRLC-LINKS: REQ-FW-002
    pub fn note_off(&mut self, part: u8, note: u8) {
        let m = Msg::new(op::NOTE_OFF, &[part as u32, note as u32]);
        self.send_end(self.heard_by(part), m);
    }
    // TRLC-LINKS: REQ-FW-002
    pub fn all_notes_off(&mut self, part: u8) {
        let m = Msg::new(op::ALL_NOTES_OFF, &[part as u32]);
        self.send_end(self.heard_by(part), m);
    }
    // TRLC-LINKS: REQ-FW-002
    pub fn bend(&mut self, part: u8, semitones: f32) {
        let o = [part as u32, semitones.to_bits()];
        self.send_state(part, Msg::new(op::PITCHBEND, &o));
    }
    // TRLC-LINKS: REQ-FW-002
    pub fn control(&mut self, part: u8, c: Control, value: f32) {
        let o = [part as u32, c.number(), value.to_bits()];
        self.send_state(part, Msg::new(op::CONTROL, &o));
    }

    /// Messages for the nodes of a block.
    // TRLC-LINKS: REQ-FW-010
    fn send_block(&mut self, at: At, m: impl Fn((usize, u32)) -> Msg) {
        let nodes = self.now.route.nodes(at).cloned().unwrap_or_default();
        for (dsp, slot) in nodes.slots {
            self.ports[dsp].send_live(m((dsp, slot)));
        }
    }
    /// Whether a block is bypassed for the tuner, whatever the player wants of it. A sound that
    /// has the whole unit rests on both DSPs, so that its parts start again together.
    // TRLC-LINKS: REQ-FW-282
    fn is_resting(&self, at: At) -> bool {
        let nodes = self.now.route.nodes(at);
        self.now.resting && nodes.is_some_and(|n| n.slots.iter().any(|(d, _)| *d == 0))
    }
    /// Control `param` has moved.
    // TRLC-LINKS: REQ-FW-005, REQ-FW-010
    pub fn set_param(&mut self, p: &Preset, at: At, param: u8) {
        self.move_param(at, (param, p.value(at, param)));
    }
    /// Move a control to a value the preset does not keep (a pedal does). An item is never
    /// chosen in the graph that plays: to get it ready can take longer than a block.
    // TRLC-LINKS: REQ-FW-065, REQ-FW-010, REQ-FW-305
    pub fn move_param(&mut self, at: At, (param, v): (u8, f32)) {
        if self.awaits {
            return;
        }
        let bit = 1u64 << param;
        if let Some(n) = self.now.route.nodes_mut(at) {
            if n.items & bit != 0 {
                return;
            }
            n.held = n.held & !bit | n.holds & if v > 0.0 { bit } else { 0 };
        }
        self.send_block(at, |(_, slot)| Msg::param(slot, (param as u32, v), RAMP));
    }
    /// Turn a block on or off; delays and reverbs ring out.
    // TRLC-LINKS: REQ-FW-008, REQ-FW-257, REQ-FW-282
    pub fn set_on(&mut self, at: At, on: bool) {
        if self.awaits {
            return;
        }
        let Some(n) = self.now.route.nodes_mut(at) else {
            return;
        };
        n.on = on;
        let mode = if on { 0 } else { 1 + n.trails as u32 };
        if !self.is_resting(at) {
            self.send_block(at, |(_, slot)| Msg::to(op::BYPASS, slot, &[mode]));
        }
    }

    /// Bypass a block that makes trouble, also what rings in it.
    // TRLC-LINKS: REQ-FW-257, REQ-FW-330
    pub fn silence(&mut self, at: At) {
        if let Some(n) = self.now.route.nodes_mut(at) {
            n.on = false;
        }
        self.send_block(at, |(_, slot)| Msg::to(op::BYPASS, slot, &[1]));
    }

    /// The volume in dB. It goes ahead of all that waits, and no graph is needed for it.
    // TRLC-LINKS: REQ-FW-394
    pub fn set_volume(&mut self, db: i8) {
        self.volume.set(db);
    }

    /// Whether DSP `dsp` was started with another level at the outputs than is wanted now.
    // TRLC-LINKS: REQ-FW-396
    pub fn has_old_level(&self, dsp: usize) -> bool {
        self.told_full[dsp] != (self.is_full && !self.is_locked)
    }

    // TRLC-LINKS: REQ-FW-496
    pub fn is_full_level_locked(&self) -> bool {
        self.is_locked
    }

    /// For the simulator and the tests on a computer: a program for a unit does not have this.
    #[cfg(any(not(target_os = "none"), feature = "sim-test-hooks"))]
    // TRLC-LINKS: REQ-FW-496
    pub fn unlock_full_level(&mut self) {
        self.is_locked = false;
    }

    /// The tuner silences every part.
    // TRLC-LINKS: REQ-FW-004, REQ-FW-071
    pub fn set_strip(&mut self, part: u8, s: &Strip) {
        if self.awaits {
            return;
        }
        let Some(slot) = self.now.route.strips[part as usize] else {
            return;
        };
        let s = Strip {
            mute: s.mute || self.now.tuner != Tuner::Off,
            ..*s
        };
        for m in strip_params(slot, &s, RAMP) {
            self.ports[1].send_live(m);
        }
    }

    /// Where the notes of the MIDI source that plays go.
    // TRLC-LINKS: REQ-FW-268, REQ-FW-404
    pub fn source(&self) -> SourceRoute {
        self.old.as_ref().unwrap_or(&self.now).source
    }

    /// The MIDI out channel for the notes of the source, 0 for none.
    // TRLC-LINKS: REQ-FW-268
    pub fn set_source_channel(&mut self, channel: u8) {
        if self.awaits {
            return;
        }
        self.now.source.channel = channel;
    }

    /// A MIDI source on DSP `from` has played: the part's blocks on the other DSP hear it too.
    // TRLC-LINKS: REQ-FW-268, REQ-FW-404
    pub fn pass_on(&mut self, from: usize, part: u8, (kind, a, value): (u32, u32, f32)) {
        let mut to = self.heard_by(part);
        to[from] = false;
        let (p, v) = (part as u32, value.to_bits());
        match kind {
            played::NOTE_ON => self.send_part(to, Msg::new(op::NOTE_ON, &[p, a, v])),
            played::NOTE_OFF => self.send_end(to, Msg::new(op::NOTE_OFF, &[p, a])),
            played::BEND => self.send_part(to, Msg::new(op::PITCHBEND, &[p, v])),
            played::CONTROL => self.send_part(to, Msg::new(op::CONTROL, &[p, a, v])),
            played::ALL_OFF => self.send_end(to, Msg::new(op::ALL_NOTES_OFF, &[p])),
            _ => {}
        }
    }

    /// Where the notes of a MIDI source go: to a part on its own DSP, and to the host, which
    /// passes them to the other DSP and to MIDI out.
    // TRLC-LINKS: REQ-FW-268
    fn route_midi(&mut self, p: &Preset) {
        let part = p.source.plays.map_or(wire::NONE, u32::from);
        self.both(Msg::new(op::MIDI_ROUTE, &[part, 1]));
    }

    // TRLC-LINKS: REQ-FW-003, REQ-FW-270
    pub fn set_drums(&mut self, d: &Drums) {
        if self.awaits {
            return;
        }
        let notes = d.notes.map(u32::from);
        self.both(Msg::new(op::SEQ_NOTES, &notes));
        for i in 0..d.patterns.len() {
            self.set_pattern(d, i);
        }
        self.set_chain(d);
    }
    // TRLC-LINKS: REQ-FW-003
    pub fn set_pattern(&mut self, d: &Drums, i: usize) {
        if self.awaits {
            return;
        }
        if let Some(p) = d.patterns.get(i) {
            self.both(pattern_msg(i, p));
        }
    }
    /// Show pattern `n`, which plays while there is no order of patterns.
    // TRLC-LINKS: REQ-FW-452
    pub fn show_pattern(&mut self, d: &Drums, n: usize) {
        self.shown = n;
        self.set_chain(d);
    }
    /// The order of the patterns; an empty one is the pattern that is shown.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-452
    pub fn set_chain(&mut self, d: &Drums) {
        if self.awaits {
            return;
        }
        let shown = [self.shown.min(d.patterns.len().saturating_sub(1)) as u8];
        let order = match d.chain.is_empty() {
            true => &shown[..],
            false => &d.chain,
        };
        let n = core::iter::once(order.len() as u32);
        let o: Vec<u32> = n.chain(order.iter().map(|c| *c as u32)).collect();
        self.both(Msg::new(op::CHAIN_SET, &o));
    }

    /// Start the sequencer at a place in 16th steps, or stop it.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-317
    pub fn set_play(&mut self, play: bool, place: f64) {
        self.transport.play = play;
        self.place = Place {
            steps: place,
            at: self.clock,
            is_start: true,
        };
        self.placed = [false; 2];
        self.send_transport(0);
    }
    // TRLC-LINKS: REQ-FW-005
    pub fn set_tempo(&mut self, bpm: f32) {
        self.set_place(self.place.after(self.clock, self.transport));
        self.transport.bpm = bpm;
        self.send_transport(0);
    }
    // TRLC-LINKS: REQ-FW-003
    pub fn set_swing(&mut self, swing: u8) {
        if self.awaits {
            return;
        }
        self.transport.swing = swing;
        self.send_transport(0);
    }
    /// Where the clock that leads is now: the sequencer works off what it is away from there.
    // TRLC-LINKS: REQ-FW-317, REQ-FW-402
    pub fn sync(&mut self, place: f64) {
        self.set_place(place);
        self.send_transport(SYNC);
    }
    // TRLC-LINKS: REQ-FW-402
    fn set_place(&mut self, steps: f64) {
        self.place = Place {
            steps,
            at: self.clock,
            is_start: false,
        };
    }
    /// Tempo, swing and place go to both DSPs; [`Engine::next`] fills them in.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-005, REQ-FW-402
    fn send_transport(&mut self, flags: u32) {
        let m = Msg::new(op::TRANSPORT, &[flags]);
        self.ports
            .iter_mut()
            .for_each(|p| p.send_transport(m.clone()));
    }
    /// The words of TRANSPORT as they are now; a DSP that does not know its place jumps to it.
    // TRLC-LINKS: REQ-FW-003, REQ-FW-005, REQ-FW-317, REQ-FW-402, REQ-FW-403
    fn transport_words(&self, dsp: usize) -> [u32; 4] {
        let t = self.transport;
        // the engine's swing is a part of a 16th step, 0 to 0.5
        let swing = t.swing as f32 / 150.0;
        let jump = !self.placed[dsp] as u32 * JUMP;
        [
            t.play as u32 | jump,
            t.bpm.to_bits(),
            swing.to_bits(),
            (self.place.after(self.clock, t) as f32).to_bits(),
        ]
    }

    /// Whether a tool runs.
    // TRLC-LINKS: REQ-FW-135
    fn uses(&self, t: Tool) -> bool {
        match t {
            Tool::Tuner => self.now.tuner != Tuner::Off,
            Tool::Looper => self.now.looper != LooperState::Empty,
            Tool::Metronome => self.metronome.0,
        }
    }

    /// Whether a tool runs or can run beside the sounds and the other tools in use.
    // TRLC-LINKS: REQ-FW-135
    pub fn has_room(&self, t: Tool) -> bool {
        let (dsp, cycles) = t.cost();
        let others = Tool::ALL.into_iter().filter(|o| *o != t && self.uses(*o));
        let here = others.map(Tool::cost).filter(|(d, _)| *d == dsp);
        let used: u32 = here.map(|(_, c)| c).sum();
        self.now.split.loads[dsp].cycles + used + cycles <= soundpack::limits::FULL
    }

    /// Bypass the sounds on the tuner's DSP, or give each back the state it should have.
    // TRLC-LINKS: REQ-FW-282
    fn rest(&mut self, resting: bool) {
        if self.now.resting == resting {
            return;
        }
        self.now.resting = true;
        let all: Vec<At> = self.now.route.blocks().collect();
        let mine: Vec<At> = all.into_iter().filter(|at| self.is_resting(*at)).collect();
        self.now.resting = resting;
        for at in mine {
            let on = !resting && self.now.route.nodes(at).is_some_and(|n| n.on);
            self.send_block(at, |(_, slot)| Msg::to(op::BYPASS, slot, &[!on as u32]));
        }
    }

    /// The metronome, on or off, with its level in dB.
    // TRLC-LINKS: REQ-FW-073
    pub fn set_metronome(&mut self, (on, level): (bool, f32)) {
        self.metronome = (on, level);
        for m in click_params(self.now.route.metronome, (on, level), RAMP) {
            self.ports[1].send_live(m);
        }
    }

    /// The tuner; the outputs are silent while it is on. Without room for it the sounds on its
    /// DSP rest: they fade out first, and return when it has stopped.
    // TRLC-LINKS: REQ-FW-070, REQ-FW-282
    // ENGMODEL-LINKS: TR-TUNER-ON, TR-TUNER-OFF
    pub fn set_tuner(&mut self, on: bool) {
        let rests = on && !self.has_room(Tool::Tuner);
        if rests {
            self.now.tuner = Tuner::Fading(None);
        } else {
            self.run_tuner(on);
        }
        self.rest(rests);
    }

    /// Ask both DSPs how loud their nodes are.
    // TRLC-LINKS: REQ-FW-319
    pub fn ask_levels(&mut self) {
        self.both(Msg::new(op::LEVELS, &[]));
    }

    /// The guard of the outputs fades in again.
    // TRLC-LINKS: REQ-FW-330
    pub fn open_guard(&mut self) {
        self.ports[1].send_live(Msg::to(op::COMMAND, self.now.route.guard, &[1]));
    }

    // TRLC-LINKS: REQ-FW-070, REQ-FW-071
    fn run_tuner(&mut self, on: bool) {
        self.now.tuner = if on { Tuner::On } else { Tuner::Off };
        // command 1: enable, report every 50 ms, mute
        let o = [1, on as u32, 50, on as u32];
        self.ports[0].send_live(Msg::to(op::COMMAND, self.now.route.tuner, &o));
    }

    /// Start the tuner when the sounds on its DSP have faded out.
    // TRLC-LINKS: REQ-FW-282
    pub fn tick(&mut self, now: u64) {
        self.served += now.saturating_sub(self.clock).min(GAP_US);
        self.clock = now;
        let Tuner::Fading(since) = self.now.tuner else {
            return;
        };
        let since = since.or(self.ports[0].is_quiet().then_some(now));
        self.now.tuner = Tuner::Fading(since);
        if since.is_some_and(|t| now >= t + FADE_US) {
            self.run_tuner(true);
        }
    }

    /// The switches turn over what the DSP has reported; it reports what it has made of that.
    // TRLC-LINKS: REQ-FW-074, REQ-FW-451
    // ENGMODEL-LINKS: EVT-LOOP-RECORD, EVT-LOOP-OVERDUB, EVT-LOOP-PLAY, EVT-LOOP-STOP, EVT-LOOP-UNDO, EVT-LOOP-CLEAR
    pub fn looper_command(&mut self, c: LooperCmd) {
        self.loop_to(match c {
            LooperCmd::RecordOverdub => record_op(self.now.looper),
            LooperCmd::PlayStop => play_op(self.now.looper),
            LooperCmd::Undo => LoopTo::Undo,
            LooperCmd::Clear => LoopTo::Clear,
            LooperCmd::Reverse => LoopTo::Reverse(!self.now.reverse),
            LooperCmd::HalfSpeed => LoopTo::Half(!self.now.half),
            LooperCmd::PlayOnce => LoopTo::Once,
        });
    }
    /// The looper does this, whatever it does now. A loop that is cleared takes its direction and its
    /// speed with it.
    // TRLC-LINKS: REQ-FW-074, REQ-FW-459, REQ-FW-460
    pub fn loop_to(&mut self, to: LoopTo) {
        let mut m = Msg::to(op::COMMAND, self.now.route.looper, &to.words());
        m.operands[0] = TAG_ACK;
        self.ports[1].send_live(m);
        if to == LoopTo::Clear {
            self.now.looper = LooperState::Empty;
            let [reverse, half] = self.loop_way();
            let back = [
                (reverse, LoopTo::Reverse(false)),
                (half, LoopTo::Half(false)),
            ];
            for (_, to) in back.into_iter().filter(|(is_set, _)| *is_set) {
                self.loop_to(to);
            }
        }
    }
    /// Whether the loop runs backwards, and at half speed.
    // TRLC-LINKS: REQ-FW-460
    pub fn loop_way(&self) -> [bool; 2] {
        [self.now.reverse, self.now.half]
    }

    /// Take a report of DSP `dsp`; what concerns only the engine itself is dealt with here.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-260, REQ-FW-451
    pub fn report(&mut self, dsp: usize, id: u32, payload: &[u32]) -> Event {
        let e = wire::decode(id, payload);
        match &e {
            Event::Accepted { tag } if tag & TAG_RES != 0 => self.ports[dsp].arrived(*tag, true),
            Event::Refused { tag, .. } if tag & TAG_RES != 0 => {
                self.ports[dsp].arrived(*tag, false)
            }
            Event::Refused {
                op: op::GRAPH_END, ..
            } => self.ports[dsp].refused(),
            Event::GraphLive { .. } => self.ports[dsp].settled(),
            // the loop of the graph before ends with it
            Event::Looper {
                state,
                reverse,
                half,
                ..
            } if self.has_changed(1) => {
                self.now.looper = *state;
                self.now.reverse = *reverse;
                self.now.half = *half;
            }
            _ => {}
        }
        if dsp == 1 {
            self.bring_volume(&e);
        }
        e
    }

    /// DSP 2 is silent until it is told a volume: at its first graph, and when it has lost the one it had.
    // TRLC-LINKS: REQ-FW-398, REQ-FW-495
    fn bring_volume(&mut self, e: &Event) {
        match e {
            Event::GraphLive { .. } if self.ports[1].plays() => self.volume.come_in(),
            Event::Fault {
                reason: fault::VOLUME,
                ..
            } => self.volume.lost(),
            _ => {}
        }
    }

    /// The next message for a DSP, until [`Engine::sent`]. The preset that plays goes on until
    /// both DSPs have what the next one needs.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-283, REQ-FW-402
    pub fn next(&mut self, dsp: usize, files: &mut impl Files) -> Option<&Msg> {
        if dsp == 1 && self.ports[1].is_free() {
            let m = self.volume.next(self.clock);
            m.into_iter().for_each(|m| self.ports[1].send_now(m));
        }
        let words = self.transport_words(dsp);
        let hold = !self.up[1 - dsp] || self.ports.iter().any(Port::has_transfers);
        let m = self.ports[dsp].front(files, hold)?;
        if m.op == op::TRANSPORT {
            let sync = m.operands[1] & SYNC;
            m.operands = [&[m.operands[0], words[0] | sync], &words[1..]].concat();
        }
        Some(m)
    }
    // TRLC-LINKS: REQ-FW-010, REQ-FW-283
    pub fn sent(&mut self, dsp: usize) {
        self.sent = self.sent.wrapping_add(1);
        match self.ports[dsp].pop() {
            Some(op::GRAPH_BEGIN) => {
                self.old = None;
                self.has_graph = true;
                self.begun = self.clock;
            }
            Some(op::GRAPH_END) => self.ended[dsp] = self.served,
            Some(op::TRANSPORT) => self.placed[dsp] = true,
            _ => {}
        }
    }
    /// The time in which the main loop ran, in µs. While it stands still nobody reads the reports, so that
    /// time says nothing about a DSP.
    // TRLC-LINKS: REQ-FW-295, REQ-FW-336
    pub fn served(&self) -> u64 {
        self.served
    }
    /// How long DSP `dsp` has had a graph that does not play yet, in µs of the time served.
    // TRLC-LINKS: REQ-FW-336
    pub fn settles_for(&self, dsp: usize) -> u64 {
        match self.ports[dsp].is_settling() {
            true => self.served.saturating_sub(self.ended[dsp]),
            false => 0,
        }
    }
    /// The DSPs are silent until the rest of their new graphs arrives: nothing may delay it.
    // TRLC-LINKS: REQ-FW-286
    pub fn is_switching(&self) -> bool {
        let is_waiting = self.old.is_none() && self.ports.iter().any(Port::has_graph);
        is_waiting && self.clock < self.begun + SWITCH_US
    }
    /// Whether DSP `dsp` runs the drum sequencer's instrument; both sequencers report steps.
    // TRLC-LINKS: REQ-FW-003
    pub fn plays_drums(&self, dsp: usize) -> bool {
        let first = !self.now.route.has_part(1, DRUMS) && self.now.route.has_part(0, DRUMS);
        (dsp == 0) == first
    }
}

#[cfg(test)]
pub mod tests;
