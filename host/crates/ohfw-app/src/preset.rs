// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Preset and song model (our own design; on-device encoding in [`crate::format`], JSON in
//! [`crate::pjson`], both documented in `docs/preset-format.md`).
//!
//! A preset plays three parts at once: guitar, keys and drums, each a row of blocks. A block is a
//! sound module and its values. Snapshots are variations (blocks on or off, values) recalled
//! without a reload.
use crate::midi::VelocityCurve;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub const SNAPSHOTS: usize = 8;
pub const PARTS: usize = 3;
pub const GUITAR: u8 = 0;
pub const KEYS: u8 = 1;
pub const DRUMS: u8 = 2;
pub const PART_NAMES: [&str; PARTS] = ["Guitar", "Keys", "Drums"];
/// Blocks a part may have.
pub const MAX_BLOCKS: [usize; PARTS] = [12, 5, 5];
/// Snapshot values of a preset, all snapshots together.
pub const MAX_SNAP_VALUES: usize = 96;
pub const LANES: usize = 8;
pub const MAX_STEPS: usize = 32;
pub const MAX_PATTERNS: usize = 8;
pub const MAX_SONG_CHAIN: usize = 16;
pub const NAME_MAX: usize = 24;

/// The notes the drum lanes play at first (General MIDI percussion).
pub const LANE_NOTES: [u8; LANES] = [36, 38, 42, 46, 45, 50, 39, 37];

/// Names of the percussion notes 35 to 59.
const NOTE_NAMES: [&str; 25] = [
    "Kick",
    "Kick",
    "Rim",
    "Snare",
    "Clap",
    "Snare",
    "Low Tom",
    "Closed Hat",
    "Low Tom",
    "Closed Hat",
    "Low Tom",
    "Open Hat",
    "High Tom",
    "High Tom",
    "Crash",
    "High Tom",
    "Ride",
    "China",
    "Ride Bell",
    "Tambourine",
    "Splash",
    "Cowbell",
    "Crash",
    "Vibraslap",
    "Ride",
];

/// The usual name of a percussion note, empty for one without.
// TRLC-LINKS: REQ-FW-270
pub fn note_name(n: u8) -> &'static str {
    let i = (n as usize).wrapping_sub(35);
    NOTE_NAMES.get(i).copied().unwrap_or("")
}

pub type ItemId = [u8; 16];
/// A block address: part and place in it.
pub type At = (u8, u8);

/// Which module a block is (docs/preset-format.md §3).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleRef {
    /// The item id; all zero: any version with the same major number.
    pub id: ItemId,
    pub name: String,
    pub version: [u16; 3],
}

/// The library item a parameter chooses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Data {
    pub param: u8,
    pub item: ItemId,
    /// Kept to name an item that is missing.
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub module: ModuleRef,
    pub on: bool,
    /// The player wants both sides of a stereo signal kept where the sound would mix them
    /// (`engine::plan::input`); without effect elsewhere.
    pub stereo: bool,
    /// Values by parameter index; kept as they are while the module is missing.
    pub values: Vec<f32>,
    pub data: Vec<Data>,
}

impl Block {
    // TRLC-LINKS: REQ-FW-255
    pub fn item(&self, param: u8) -> Option<&Data> {
        self.data.iter().find(|d| d.param == param)
    }
}

/// A value a snapshot sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamValue {
    pub at: At,
    pub param: u8,
    pub value: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub name: String,
    /// Bit i of part p: block i is on.
    pub on: [u16; PARTS],
    /// Values that differ from the blocks'.
    pub values: Vec<ParamValue>,
    /// Tempo of this snapshot, or 0 to keep the current tempo.
    pub tempo: f32,
}

/// Looper commands (spec 10 §2.2 CC 60–67 address the same functions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LooperCmd {
    RecordOverdub = 0,
    PlayStop = 1,
    PlayOnce = 2,
    Undo = 3,
    Reverse = 4,
    HalfSpeed = 5,
    Clear = 6,
}

impl LooperCmd {
    pub const ALL: [LooperCmd; 7] = [
        LooperCmd::RecordOverdub,
        LooperCmd::PlayStop,
        LooperCmd::PlayOnce,
        LooperCmd::Undo,
        LooperCmd::Reverse,
        LooperCmd::HalfSpeed,
        LooperCmd::Clear,
    ];
    // TRLC-LINKS: REQ-FW-011
    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn name(self) -> &'static str {
        ["Record", "Play", "Once", "Undo", "Reverse", "Half", "Clear"][self as usize]
    }
}

/// What a footswitch does in stomp mode (per preset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsFunc {
    None,
    /// Turn a block on or off.
    Block(At),
    /// Hold a parameter of a block at its largest value (momentary).
    Hold(At, u8),
    Snapshot(u8),
    Looper(LooperCmd),
    /// Send a CC (toggling between `off` and `on`) on the control channel.
    Cc {
        cc: u8,
        on: u8,
        off: u8,
    },
    Tap,
    Tuner,
    PresetUp,
    PresetDown,
    /// Toggle the EXT AMP contacts (spec 10 §4): bit 0 tip, bit 1 ring.
    ExtAmp(u8),
    /// Start or stop the drums.
    Play,
}

impl FsFunc {
    /// The same function for the block that is now at `to`; nothing when it is gone.
    // TRLC-LINKS: REQ-FW-274
    fn moved(self, f: impl Fn(At) -> Option<At>) -> FsFunc {
        match self {
            FsFunc::Block(a) => f(a).map_or(FsFunc::None, FsFunc::Block),
            FsFunc::Hold(a, p) => f(a).map_or(FsFunc::None, |a| FsFunc::Hold(a, p)),
            o => o,
        }
    }
}

/// What an expression pedal controls (per preset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PedalTarget {
    None,
    Param(At, u8),
    /// The keys part's modulation wheel.
    KeysMod,
    /// A part's level in the mixer.
    Level(u8),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pedal {
    pub target: PedalTarget,
    /// Position on the target's scale at heel and toe, 0..1.
    pub heel: f32,
    pub toe: f32,
}

impl Pedal {
    pub const NONE: Pedal = Pedal {
        target: PedalTarget::None,
        heel: 0.0,
        toe: 1.0,
    };
    // TRLC-LINKS: REQ-FW-065
    pub fn map(&self, pos: f32) -> f32 {
        self.heel + (self.toe - self.heel) * pos.clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    /// Number of steps (1–32; 16 = one bar of sixteenths).
    pub len: u8,
    /// Velocity per lane and step, 0 = rest.
    pub vel: [[u8; MAX_STEPS]; LANES],
}

impl Pattern {
    // TRLC-LINKS: REQ-FW-003, REQ-FW-011
    pub fn empty(len: u8) -> Self {
        Pattern {
            len: len.clamp(1, MAX_STEPS as u8),
            vel: [[0; MAX_STEPS]; LANES],
        }
    }
    // TRLC-LINKS: REQ-FW-088
    pub fn hit(mut self, lane: usize, steps: &[usize], vel: u8) -> Self {
        for &s in steps {
            self.vel[lane][s] = vel;
        }
        self
    }
    // TRLC-LINKS: REQ-FW-003, REQ-FW-060, REQ-FW-274
    pub fn toggle(&mut self, lane: usize, step: usize, vel: u8) {
        let v = &mut self.vel[lane][step];
        *v = if *v == 0 { vel } else { 0 };
    }
}

/// The keys part's playing settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Keys {
    /// Transpose in octaves (−3..3).
    pub octave: i8,
    pub velocity: VelocityCurve,
    /// Pitch-bend range in semitones.
    pub bend: u8,
}

/// The drum sequencer.
#[derive(Clone, Debug, PartialEq)]
pub struct Drums {
    pub patterns: Vec<Pattern>,
    /// Pattern indices played in order, looping; empty = loop the current pattern.
    pub chain: Vec<u8>,
    /// Swing 0–75 %.
    pub swing: u8,
    /// The note each lane plays.
    pub notes: [u8; LANES],
}

/// Where the notes of a MIDI source module (guitar to MIDI) go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SourceRoute {
    /// Part that is played: [`KEYS`] or [`DRUMS`].
    pub plays: Option<u8>,
    /// MIDI out channel 1–16, 0 = not sent.
    pub channel: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub level_db: f32,
    /// −1 left … +1 right.
    pub pan: f32,
    pub mute: bool,
}

impl Strip {
    pub const UNITY: Strip = Strip {
        level_db: 0.0,
        pan: 0.0,
        mute: false,
    };
}

#[derive(Clone, Debug, PartialEq)]
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
pub struct Preset {
    pub name: String,
    pub tempo: f32,
    pub parts: [Vec<Block>; PARTS],
    pub mixer: [Strip; PARTS],
    pub keys: Keys,
    pub drums: Drums,
    pub source: SourceRoute,
    pub snapshots: Vec<Snapshot>,
    pub snapshot: u8,
    /// Stomp-mode footswitch functions, FS1–FS12.
    pub fs: [FsFunc; 12],
    pub pedals: [Pedal; 2],
}

/// A song: an ordered list of preset/snapshot steps.
#[derive(Clone, Debug, PartialEq)]
// ENGMODEL-LINKS: DO-FW-PRESET
pub struct Song {
    pub name: String,
    pub tempo: f32,
    pub steps: Vec<SongStep>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongStep {
    pub label: String,
    pub preset: u16,
    pub snapshot: u8,
}

/// A name for the screen: printable, at most [`NAME_MAX`] characters.
// TRLC-LINKS: REQ-FW-011
pub fn name(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX)
        .collect()
}

/// Bits `0..n`.
// TRLC-LINKS: REQ-FW-007
fn low(n: usize) -> u16 {
    ((1u32 << n) - 1) as u16
}

impl Snapshot {
    // TRLC-LINKS: REQ-FW-007, REQ-FW-011
    pub fn new(i: usize, on: [u16; PARTS]) -> Self {
        Snapshot {
            name: alloc::format!("Snapshot {}", i + 1),
            on,
            values: Vec::new(),
            tempo: 0.0,
        }
    }
    // TRLC-LINKS: REQ-FW-007
    pub fn is_on(&self, (p, i): At) -> bool {
        self.on[p as usize] & 1 << i != 0
    }
    // TRLC-LINKS: REQ-FW-007
    fn set_on(&mut self, (p, i): At, on: bool) {
        let m = &mut self.on[p as usize];
        *m = *m & !(1 << i) | (on as u16) << i;
    }
    // TRLC-LINKS: REQ-FW-007
    fn value_mut(&mut self, at: At, param: u8) -> Option<&mut ParamValue> {
        self.values
            .iter_mut()
            .find(|v| v.at == at && v.param == param)
    }
    /// The snapshot after an edit of part `part`; `f` maps an old place in it to the new one.
    // TRLC-LINKS: REQ-FW-274
    fn renumber(&mut self, part: u8, f: &impl Fn(u8) -> Option<u8>) {
        let old = self.on[part as usize];
        self.on[part as usize] = (0..16u8)
            .filter(|i| old & 1 << i != 0)
            .filter_map(f)
            .fold(0, |a, i| a | 1 << i);
        let values = core::mem::take(&mut self.values);
        let moved = values.into_iter().filter_map(|v| {
            let at = moved(v.at, part, f)?;
            Some(ParamValue { at, ..v })
        });
        self.values = moved.collect();
    }
    /// Only what blocks of these sizes have, at most `left` values.
    // TRLC-LINKS: REQ-FW-011
    fn repair(&mut self, parts: &[Vec<Block>; PARTS], left: usize) {
        for (o, p) in self.on.iter_mut().zip(parts) {
            *o &= low(p.len());
        }
        self.values.retain(|v| is_there(parts, v));
        self.values.truncate(left);
    }
}

/// The address `at` has after an edit of part `part` that moves its place `i` to `f(i)`.
// TRLC-LINKS: REQ-FW-274
fn moved((p, i): At, part: u8, f: &impl Fn(u8) -> Option<u8>) -> Option<At> {
    if p == part {
        f(i).map(|i| (p, i))
    } else {
        Some((p, i))
    }
}

/// Whether the control of a snapshot value is there.
// TRLC-LINKS: REQ-FW-011
fn is_there(parts: &[Vec<Block>; PARTS], v: &ParamValue) -> bool {
    let b = block_at(parts, v.at);
    b.is_some_and(|b| (v.param as usize) < b.values.len())
}

// TRLC-LINKS: REQ-FW-061
fn block_at(parts: &[Vec<Block>; PARTS], (p, i): At) -> Option<&Block> {
    parts.get(p as usize)?.get(i as usize)
}

/// The eight assignable switches of the two rows and the two outer ones: every switch but FS6
/// (mode) and FS12 (tap).
pub const FS_SLOTS: [usize; 10] = [0, 1, 2, 3, 4, 6, 7, 8, 9, 10];

impl Preset {
    /// A preset without sounds, with two drum patterns to start from.
    // TRLC-LINKS: REQ-FW-011, REQ-FW-088
    pub fn empty(name_: &str) -> Self {
        let beat = Pattern::empty(16)
            .hit(0, &[0, 8, 10], 120)
            .hit(1, &[4, 12], 110)
            .hit(2, &[0, 2, 4, 6, 8, 10, 12, 14], 80);
        let fill = Pattern::empty(16)
            .hit(0, &[0, 8], 120)
            .hit(1, &[4, 12, 13, 14, 15], 100)
            .hit(4, &[10, 11], 100)
            .hit(5, &[8, 9], 100);
        let mut fs = [FsFunc::None; 12];
        fs[11] = FsFunc::Tap;
        Preset {
            name: name(name_),
            tempo: 120.0,
            parts: Default::default(),
            mixer: [Strip::UNITY; PARTS],
            keys: Keys {
                octave: 0,
                velocity: VelocityCurve::Linear,
                bend: 2,
            },
            drums: Drums {
                patterns: vec![beat, fill],
                chain: Vec::new(),
                swing: 0,
                notes: LANE_NOTES,
            },
            source: SourceRoute::default(),
            snapshots: (0..SNAPSHOTS)
                .map(|i| Snapshot::new(i, [0; PARTS]))
                .collect(),
            snapshot: 0,
            fs,
            pedals: [Pedal::NONE; 2],
        }
    }

    // TRLC-LINKS: REQ-FW-061, REQ-FW-255
    pub fn block(&self, at: At) -> Option<&Block> {
        block_at(&self.parts, at)
    }
    // TRLC-LINKS: REQ-FW-061, REQ-FW-255
    pub fn block_mut(&mut self, (p, i): At) -> Option<&mut Block> {
        self.parts.get_mut(p as usize)?.get_mut(i as usize)
    }
    /// Every block with its address.
    // TRLC-LINKS: REQ-FW-255
    pub fn blocks(&self) -> impl Iterator<Item = (At, &Block)> {
        self.parts.iter().enumerate().flat_map(|(p, b)| {
            b.iter()
                .enumerate()
                .map(move |(i, b)| ((p as u8, i as u8), b))
        })
    }

    /// The library items the preset uses, each once.
    // TRLC-LINKS: REQ-FW-254
    pub fn items(&self) -> Vec<ItemId> {
        let blocks = || self.blocks().map(|(_, b)| b);
        let data = blocks().flat_map(|b| b.data.iter().map(|d| d.item));
        let mut ids: Vec<ItemId> = blocks().map(|b| b.module.id).chain(data).collect();
        ids.retain(|id| *id != [0; 16]);
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// Whether the item `id`, which is new in the library, can be one that the preset has missed: it names
    /// this item, or a module without an item.
    // TRLC-LINKS: REQ-FW-250, REQ-FW-276
    pub fn waits_for(&self, id: &ItemId) -> bool {
        let is_open = |b: &Block| b.module.id == [0; 16];
        self.items().contains(id) || self.blocks().any(|(_, b)| is_open(b))
    }

    /// Default stomp assignments: the first ten blocks that are not instruments, in order; FS12
    /// taps the tempo.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-088
    pub fn default_fs(&mut self) {
        let stomps: Vec<At> = self
            .blocks()
            .map(|(a, _)| a)
            .filter(|a| a.0 == GUITAR || a.1 > 0)
            .collect();
        self.fs = [FsFunc::None; 12];
        for (slot, at) in FS_SLOTS.iter().zip(stomps) {
            self.fs[*slot] = FsFunc::Block(at);
        }
        self.fs[11] = FsFunc::Tap;
    }

    /// Every snapshot as the blocks are stored.
    // TRLC-LINKS: REQ-FW-007, REQ-FW-088
    pub fn reset_snapshots(&mut self) {
        let mut on = [0u16; PARTS];
        for ((p, i), b) in self.blocks() {
            on[p as usize] |= (b.on as u16) << i;
        }
        self.snapshots = (0..SNAPSHOTS).map(|i| Snapshot::new(i, on)).collect();
    }

    /// Address changes after an edit of part `part`: `f` maps an old place to the new one.
    // TRLC-LINKS: REQ-FW-274
    fn renumber(&mut self, part: u8, f: impl Fn(u8) -> Option<u8>) {
        for s in &mut self.snapshots {
            s.renumber(part, &f);
        }
        self.retarget(|a| moved(a, part, &f));
    }

    /// Give footswitches and pedals the new addresses of their blocks; one whose block is gone
    /// has no function.
    // TRLC-LINKS: REQ-FW-274
    fn retarget(&mut self, m: impl Fn(At) -> Option<At>) {
        for s in &mut self.fs {
            *s = s.moved(&m);
        }
        for p in &mut self.pedals {
            if let PedalTarget::Param(a, k) = p.target {
                p.target = m(a).map_or(PedalTarget::None, |a| PedalTarget::Param(a, k));
            }
        }
    }

    /// Insert a block; false when the part is full.
    // TRLC-LINKS: REQ-FW-274
    pub fn insert(&mut self, (p, i): At, b: Block) -> bool {
        let part = &mut self.parts[p as usize];
        if part.len() >= MAX_BLOCKS[p as usize] || i as usize > part.len() {
            return false;
        }
        let on = b.on;
        part.insert(i as usize, b);
        self.renumber(p, |k| Some(if k >= i { k + 1 } else { k }));
        for s in &mut self.snapshots {
            s.set_on((p, i), on);
        }
        true
    }

    // TRLC-LINKS: REQ-FW-274
    pub fn remove(&mut self, (p, i): At) -> bool {
        if self.block((p, i)).is_none() {
            return false;
        }
        self.parts[p as usize].remove(i as usize);
        self.renumber(p, |k| match k.cmp(&i) {
            core::cmp::Ordering::Less => Some(k),
            core::cmp::Ordering::Equal => None,
            core::cmp::Ordering::Greater => Some(k - 1),
        });
        true
    }

    /// Swap a block with its right neighbour.
    // TRLC-LINKS: REQ-FW-274
    pub fn swap(&mut self, (p, i): At) -> bool {
        if self.block((p, i + 1)).is_none() {
            return false;
        }
        self.parts[p as usize].swap(i as usize, i as usize + 1);
        self.renumber(p, |k| {
            Some(if k == i {
                i + 1
            } else if k == i + 1 {
                i
            } else {
                k
            })
        });
        true
    }

    /// Value of a parameter as the current snapshot has it.
    // TRLC-LINKS: REQ-FW-007
    pub fn value(&self, at: At, param: u8) -> f32 {
        let own = self
            .block(at)
            .and_then(|b| b.values.get(param as usize))
            .copied()
            .unwrap_or(0.0);
        self.cur()
            .values
            .iter()
            .find(|v| v.at == at && v.param == param)
            .map_or(own, |v| v.value)
    }

    /// A block's values in the current snapshot.
    // TRLC-LINKS: REQ-FW-007
    pub fn values(&self, at: At) -> Vec<f32> {
        let mut out = self.block(at).map_or(Vec::new(), |b| b.values.clone());
        for v in self.cur().values.iter().filter(|v| v.at == at) {
            if let Some(o) = out.get_mut(v.param as usize) {
                *o = v.value;
            }
        }
        out
    }

    // TRLC-LINKS: REQ-FW-007
    pub fn cur(&self) -> &Snapshot {
        &self.snapshots[self.snapshot as usize % SNAPSHOTS]
    }

    /// Whether a block is on in the current snapshot.
    // TRLC-LINKS: REQ-FW-007
    pub fn is_on(&self, at: At) -> bool {
        self.cur().is_on(at)
    }

    /// Set a parameter in the current snapshot: the other snapshots keep what they had. False
    /// when the preset's snapshot values are used up (then every snapshot changes).
    // TRLC-LINKS: REQ-FW-061, REQ-FW-007
    pub fn set_value(&mut self, at: At, param: u8, v: f32) -> bool {
        let cur = self.snapshot as usize % SNAPSHOTS;
        if let Some(pv) = self.snapshots[cur].value_mut(at, param) {
            pv.value = v;
            return true;
        }
        let own = self
            .block_mut(at)
            .and_then(|b| b.values.get_mut(param as usize));
        let Some(own) = own else {
            return true;
        };
        let value = core::mem::replace(own, v);
        if value == v || !self.snapshots_used() {
            return true;
        }
        self.keep(ParamValue { at, param, value })
    }

    /// The snapshots no longer set values of a block (another module takes its place).
    // TRLC-LINKS: REQ-FW-274
    pub fn forget_values(&mut self, at: At) {
        for s in &mut self.snapshots {
            s.values.retain(|v| v.at != at);
        }
    }

    /// Give every other snapshot the value the preset had; false when there is no room.
    // TRLC-LINKS: REQ-FW-007
    fn keep(&mut self, was: ParamValue) -> bool {
        let cur = self.snapshot as usize % SNAPSHOTS;
        let used: usize = self.snapshots.iter().map(|s| s.values.len()).sum();
        let mut others: Vec<&mut Snapshot> = Vec::new();
        for (i, s) in self.snapshots.iter_mut().enumerate() {
            if i != cur && s.value_mut(was.at, was.param).is_none() {
                others.push(s);
            }
        }
        let room = used + others.len() <= MAX_SNAP_VALUES;
        if room {
            others.into_iter().for_each(|s| s.values.push(was));
        }
        room
    }

    /// Whether the player has made the snapshots differ: until then a knob changes the preset.
    // TRLC-LINKS: REQ-FW-007
    fn snapshots_used(&self) -> bool {
        self.snapshot != 0
            || self
                .snapshots
                .iter()
                .any(|s| s.on != self.snapshots[0].on || !s.values.is_empty() || s.tempo != 0.0)
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-007
    pub fn set_on(&mut self, at: At, on: bool) {
        if self.block(at).is_some() {
            let cur = self.snapshot as usize % SNAPSHOTS;
            self.snapshots[cur].set_on(at, on);
        }
    }

    /// How many values the snapshots set together, of controls that the blocks have.
    // TRLC-LINKS: REQ-FW-007, REQ-FW-466
    pub fn snapshot_values(&self) -> usize {
        let values = self.snapshots.iter().flat_map(|s| &s.values);
        values.filter(|v| is_there(&self.parts, v)).count()
    }

    /// What the rest of the firmware relies on, whatever a file said.
    // TRLC-LINKS: REQ-FW-011
    pub fn repair(&mut self) {
        for (p, b) in self.parts.iter_mut().enumerate() {
            b.truncate(MAX_BLOCKS[p]);
        }
        let lens = [0, 1, 2].map(|p: usize| self.parts[p].len());
        for i in self.snapshots.len()..SNAPSHOTS {
            self.snapshots.push(Snapshot::new(i, lens.map(low)));
        }
        self.snapshots.truncate(SNAPSHOTS);
        self.snapshot %= SNAPSHOTS as u8;
        let mut left = MAX_SNAP_VALUES;
        for s in &mut self.snapshots {
            s.repair(&self.parts, left);
            left -= s.values.len();
        }
        self.retarget(|(p, i)| {
            let n = lens.get(p as usize).copied().unwrap_or(0);
            ((i as usize) < n).then_some((p, i))
        });
        self.repair_drums();
    }

    // TRLC-LINKS: REQ-FW-011
    fn repair_drums(&mut self) {
        let d = &mut self.drums;
        d.patterns.truncate(MAX_PATTERNS);
        if d.patterns.is_empty() {
            d.patterns.push(Pattern::empty(16));
        }
        let n = d.patterns.len() as u8;
        d.chain.retain(|&c| c < n);
        d.chain.truncate(MAX_SONG_CHAIN);
    }
}

/// The one song a new unit has.
// TRLC-LINKS: REQ-FW-088
pub fn first_songs() -> Vec<Song> {
    let step = |label: &str, snapshot| SongStep {
        label: name(label),
        preset: 0,
        snapshot,
    };
    vec![Song {
        name: name("First Song"),
        tempo: 120.0,
        steps: vec![step("Verse", 0), step("Chorus", 1), step("Solo", 2)],
    }]
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A block of made-up module `n` with `k` values.
    // TRLC-LINKS: REQ-FW-255
    pub fn block(n: u8, k: usize) -> Block {
        Block {
            module: ModuleRef {
                id: [n; 16],
                name: alloc::format!("org.test.m{n}"),
                version: [1, n as u16, 0],
            },
            on: true,
            stereo: n == 2,
            values: (0..k).map(|i| i as f32).collect(),
            data: Vec::new(),
        }
    }

    /// Four guitar blocks, two in keys, one in drums.
    // TRLC-LINKS: REQ-FW-255
    pub fn preset() -> Preset {
        let mut p = Preset::empty("Test");
        for (part, n) in [(0u8, 4u8), (1, 2), (2, 1)] {
            for i in 0..n {
                assert!(p.insert((part, i), block(part * 16 + i, 3)));
            }
        }
        p.reset_snapshots();
        p.default_fs();
        p
    }

    /// The preset with block (0, 2) off, one of its values changed in snapshot 2, and a
    /// footswitch and a pedal on it.
    // TRLC-LINKS: REQ-FW-274
    fn edited() -> Preset {
        let mut p = preset();
        p.snapshot = 1;
        p.set_on((0, 2), false);
        p.set_value((0, 2), 1, 9.0);
        p.pedals[0].target = PedalTarget::Param((0, 2), 1);
        p
    }

    /// Block `at` is off with value 9 and has its footswitch and pedal.
    // TRLC-LINKS: REQ-FW-274
    fn is_edited(p: &Preset, at: At) -> bool {
        let controls = (p.fs[2], p.pedals[0].target);
        let own = (p.is_on(at), p.value(at, 1));
        controls == (FsFunc::Block(at), PedalTarget::Param(at, 1)) && own == (false, 9.0)
    }

    #[test]
    // TRLC-LINKS: REQ-FW-254
    fn the_items_of_a_preset_are_listed_once() {
        let mut p = preset();
        p.parts[0][1] = p.parts[0][2].clone();
        p.parts[0][3].data.push(Data {
            param: 1,
            item: [7; 16],
            name: String::new(),
        });
        let ids: Vec<u8> = p.items().iter().map(|i| i[0]).collect();
        assert_eq!(ids, [2, 3, 7, 16, 17, 32]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-274, REQ-FW-007
    fn addresses_follow_insert_and_swap() {
        let mut p = edited();
        assert!(p.insert((0, 1), block(99, 3)));
        assert!(is_edited(&p, (0, 3)) && p.is_on((0, 1)));
        assert!(p.swap((0, 3)));
        assert!(is_edited(&p, (0, 4)) && p.is_on((0, 3)));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-274
    fn removing_a_block_frees_its_controls() {
        let mut p = edited();
        assert!(p.remove((0, 2)));
        assert_eq!(
            (p.fs[2], p.pedals[0].target),
            (FsFunc::None, PedalTarget::None)
        );
        assert!(p.snapshots.iter().all(|s| s.values.is_empty()));
        assert!(p.is_on((1, 1)), "other parts are untouched");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-274
    fn edits_outside_a_part_are_refused() {
        let mut p = preset();
        assert!(!p.remove((2, 1)) && !p.swap((2, 0)));
        for i in 4..12 {
            assert!(p.insert((0, i), block(i, 1)));
        }
        assert!(!p.insert((0, 0), block(1, 1)), "full");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-007
    fn snapshots_keep_their_values() {
        let mut p = preset();
        p.set_value((0, 0), 0, 5.0);
        assert!(p.snapshots.iter().all(|s| s.values.is_empty()));
        p.snapshot = 2;
        p.set_value((0, 0), 0, 7.0);
        assert_eq!((p.value((0, 0), 0), p.values((0, 0))[0]), (7.0, 7.0));
        p.snapshot = 0;
        assert_eq!(p.value((0, 0), 0), 5.0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-007
    fn the_store_of_snapshot_values_is_bounded() {
        let mut p = preset();
        p.snapshot = 1;
        let fits = (0..4).all(|i| (0..3).all(|k| p.set_value((0, i), k, 100.0)));
        assert!(fits, "12 parameters for 7 other snapshots");
        // then a knob still works, for all snapshots
        let kept = (0..3).filter(|k| p.set_value((1, 0), *k, 50.0)).count();
        assert_eq!((kept, p.value((1, 0), 2)), (1, 50.0));
        p.snapshot = 0;
        assert_eq!((p.value((1, 0), 0), p.value((1, 0), 2)), (0.0, 50.0));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn repair_makes_any_preset_safe() {
        let mut p = preset();
        p.snapshots.truncate(3);
        p.snapshots[0].on = [0xFFFF; 3];
        p.snapshots[0].values.push(ParamValue {
            at: (0, 9),
            param: 0,
            value: 1.0,
        });
        p.snapshot = 200;
        p.fs[0] = FsFunc::Hold((2, 3), 1);
        p.repair();
        assert_eq!((p.snapshots.len(), p.snapshot), (SNAPSHOTS, 0));
        assert_eq!(p.snapshots[0].on, [0xF, 3, 1]);
        assert!(p.snapshots[0].values.is_empty());
        assert_eq!(p.fs[0], FsFunc::None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011, REQ-FW-003
    fn repair_leaves_a_pattern_to_play() {
        let mut p = preset();
        p.drums.patterns.clear();
        p.drums.chain = vec![0, 7];
        p.repair();
        assert_eq!((p.drums.patterns.len(), &p.drums.chain[..]), (1, &[0][..]));
    }
}
