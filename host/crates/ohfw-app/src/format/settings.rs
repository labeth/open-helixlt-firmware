// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The settings file (`docs/preset-format.md` §4).
use super::{read_into, unwrap, wrap, Error, Reader, R, W};
use crate::app::pedals::{Input, INPUTS, KNOBS};
use crate::library::MAX_ITEMS;
use crate::midi::{ChannelSel, Routing, VelocityCurve};
use crate::preset::ItemId;
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_proto::crc::crc32;

const MAGIC: [u8; 4] = *b"OHGS";
const ROUTING: u8 = 0x02;
const PEDAL: u8 = 0x03;
const UI: u8 = 0x04;
const KEY: u8 = 0x05;
const HELD: u8 = 0x06;
const FAILING: u8 = 0x07;
/// The volume of a unit with full level that has never been set. A choice: nobody has measured yet how
/// loud the outputs are.
pub const FIRST_VOLUME: i8 = -30;
pub const LOWEST_VOLUME: i8 = -60;
/// In the place of the volume: never set.
const NEVER: u8 = 0xFF;
/// Signing keys and held items remembered, at most.
const MAX_LIST: usize = 32;
/// Items that were allowed one by one, at most: as many as the library has.
pub const MAX_ALLOWED: usize = MAX_ITEMS;
const ALLOWED_MAGIC: [u8; 4] = *b"OHAL";
const ALLOWED: u8 = 0x01;

/// A signing key: who made a sound.
pub type Key = [u8; 32];

/// A sound that is held back, with what tells another file of the same sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub id: ItemId,
    /// Marks of its title and of its module's name ([`name_mark`]).
    pub names: [u32; 2],
    /// The first bytes of its maker's key, all zero when it was not signed.
    pub maker: [u8; 8],
}

/// What is remembered of the maker of a sound that is held back.
// TRLC-LINKS: REQ-FW-413
pub fn maker_mark(k: &Key) -> [u8; 8] {
    core::array::from_fn(|i| k[i])
}

/// A number for a name in which only its letters and figures count, not their case: a space or a dash more
/// makes no other name. 0 when nothing is left.
// TRLC-LINKS: REQ-FW-413
pub fn name_mark(name: &str) -> u32 {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    let plain: String = letters.flat_map(char::to_lowercase).collect();
    match plain.is_empty() {
        true => 0,
        false => crc32(plain.as_bytes()),
    }
}

/// Global settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub routing: Routing,
    /// The inputs of the pedals and of the volume knob that the player has found.
    pub knobs: [Option<Input>; KNOBS],
    /// Level of everything, in dB; none until the player sets it.
    pub volume: Option<i8>,
    /// The player wants full level at the outputs: with them unmeasured they are held low.
    pub is_full: bool,
    pub brightness: u8,
    /// Last preset, restored at start.
    pub last_preset: u16,
    pub velocity: VelocityCurve,
    pub metronome_level: u8,
    /// The EXT AMP jack is an output for an amplifier; else it is an input for a pedal.
    pub has_amp: bool,
    /// Signing keys the user has accepted.
    pub keys: Vec<Key>,
    /// Modules held back after they stopped a DSP.
    pub held: Vec<Held>,
    /// Modules that the user has allowed one by one.
    pub allowed: Vec<ItemId>,
    /// Presets that kept stopping the DSPs, by a number for their sounds.
    pub failing: Vec<u32>,
}

impl Default for Settings {
    // TRLC-LINKS: REQ-FW-093
    fn default() -> Self {
        Settings {
            routing: Routing::default(),
            knobs: [None; KNOBS],
            volume: None,
            is_full: false,
            brightness: 100,
            last_preset: 0,
            velocity: VelocityCurve::Linear,
            metronome_level: 70,
            has_amp: false,
            keys: Vec::new(),
            held: Vec::new(),
            allowed: Vec::new(),
            failing: Vec::new(),
        }
    }
}

/// Append `x` unless it is there; the oldest entry goes when the list is full.
// TRLC-LINKS: REQ-FW-253, REQ-FW-266
fn remember<T: PartialEq>(list: &mut Vec<T>, x: T) {
    if list.contains(&x) {
        return;
    }
    if list.len() == MAX_LIST {
        list.remove(0);
    }
    list.push(x);
}

impl Settings {
    /// Accept a signing key.
    // TRLC-LINKS: REQ-FW-253
    pub fn allow_key(&mut self, key: Key) {
        remember(&mut self.keys, key);
    }
    /// Hold a module back, also one that was allowed.
    // TRLC-LINKS: REQ-FW-266, REQ-FW-413
    pub fn hold(&mut self, module: Held) {
        self.allowed.retain(|id| *id != module.id);
        remember(&mut self.held, module);
    }
    /// Use one module, whoever made it, also when it was held back. False when the list is full.
    // TRLC-LINKS: REQ-FW-414, REQ-FW-417, REQ-FW-266
    pub fn allow(&mut self, id: ItemId) -> bool {
        if self.allowed.contains(&id) {
            return true;
        }
        if self.allowed.len() >= MAX_ALLOWED {
            return false;
        }
        self.held.retain(|h| h.id != id);
        self.allowed.push(id);
        true
    }
    /// Whether another module that is held back has a name of `new`.
    // TRLC-LINKS: REQ-FW-413
    pub fn has_held_name(&self, new: &Held) -> bool {
        let same = |h: &Held| {
            h.names
                .iter()
                .zip(new.names)
                .any(|(a, b)| *a == b && b != 0)
        };
        self.held.iter().any(|h| h.id != new.id && same(h))
    }
    // TRLC-LINKS: REQ-FW-266
    pub fn is_held(&self, id: &ItemId) -> bool {
        self.held.iter().any(|h| h.id == *id)
    }
    /// Note the sounds of a preset that kept stopping the DSPs.
    // TRLC-LINKS: REQ-FW-338
    pub fn note_failing(&mut self, sounds: u32) {
        remember(&mut self.failing, sounds);
    }
}

// TRLC-LINKS: REQ-FW-093
fn chan_code(c: ChannelSel) -> u8 {
    match c {
        ChannelSel::Omni => 0xFF,
        ChannelSel::Ch(n) => n & 0x0F,
    }
}

// TRLC-LINKS: REQ-FW-093
fn chan_decode(v: u8) -> ChannelSel {
    if v == 0xFF {
        ChannelSel::Omni
    } else {
        ChannelSel::Ch(v & 0x0F)
    }
}

// TRLC-LINKS: REQ-FW-093
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT
pub fn encode_settings(s: &Settings) -> Vec<u8> {
    wrap(MAGIC, |body| {
        body.record(ROUTING, |w| put_routing(w, &s.routing));
        body.record(PEDAL, |w| {
            for i in s.knobs {
                let i = i.unwrap_or(NOWHERE);
                w.u8(i.channel).u16(i.heel).u16(i.toe);
            }
        });
        body.record(UI, |w| {
            w.u8(s.brightness).u16(s.last_preset);
            w.u8(s.velocity.code()).u8(s.metronome_level);
            w.u8(s.has_amp.into());
            w.u8(s.volume.map_or(NEVER, i8::unsigned_abs));
            w.u8(s.is_full.into());
        });
        for k in &s.keys {
            body.record(KEY, |w| {
                w.bytes(k);
            });
        }
        for h in &s.held {
            body.record(HELD, |w| {
                w.bytes(&h.id).u32(h.names[0]).u32(h.names[1]);
                w.bytes(&h.maker);
            });
        }
        for f in &s.failing {
            body.record(FAILING, |w| {
                w.u32(*f);
            });
        }
    })
}

// TRLC-LINKS: REQ-FW-078, REQ-FW-093
fn put_routing(w: &mut W, r: &Routing) {
    let flags = [
        r.din_thru,
        r.din_to_usb,
        r.usb_to_din,
        r.pc_receive,
        r.clock_receive,
        r.clock_send,
    ];
    w.u8((0..).zip(flags).fold(0, |a, (i, f)| a | (f as u8) << i));
    w.u8(chan_code(r.control_channel));
    w.u8(chan_code(r.keys_channel));
    w.u8(chan_code(r.drum_channel));
}

const READERS: [(u8, Reader<Settings>); 6] = [
    (ROUTING, |s, r| s.routing = get_routing(r)),
    (PEDAL, get_pedal),
    (UI, |s, r| {
        s.brightness = r.u8().min(100);
        s.last_preset = r.u16();
        s.velocity = VelocityCurve::from_code(r.u8());
        s.metronome_level = r.u8().min(100);
        s.has_amp = r.u8() == 1;
        s.volume = volume(r.u8());
        s.is_full = r.u8() == 1;
    }),
    (KEY, |s, r| s.allow_key(r.arr())),
    (HELD, |s, r| {
        s.hold(Held {
            id: r.arr(),
            names: [r.u32(), r.u32()],
            maker: r.arr(),
        });
    }),
    (FAILING, |s, r| s.note_failing(r.u32())),
];

// TRLC-LINKS: REQ-FW-093
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT
pub fn decode_settings(f: &[u8]) -> Result<Settings, Error> {
    let mut s = Settings::default();
    read_into(&mut s, unwrap(MAGIC, f)?, &READERS);
    Ok(s)
}

/// The file of the allowed modules, or of a part of them (`docs/preset-format.md` §4.4).
// TRLC-LINKS: REQ-FW-414
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT
pub fn encode_allowed(ids: &[ItemId]) -> Vec<u8> {
    wrap(ALLOWED_MAGIC, |body| {
        body.record(ALLOWED, |w| {
            w.bytes(ids.as_flattened());
        });
    })
}

/// The modules that such a file allows: none when it is damaged.
// TRLC-LINKS: REQ-FW-414
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT
pub fn decode_allowed(f: &[u8]) -> Vec<ItemId> {
    let mut ids = Vec::new();
    let read: Reader<Vec<ItemId>> = |ids, r| {
        while !r.is_empty() {
            ids.push(r.arr());
        }
    };
    if let Ok(records) = unwrap(ALLOWED_MAGIC, f) {
        read_into(&mut ids, records, &[(ALLOWED, read)]);
    }
    ids
}

// TRLC-LINKS: REQ-FW-078, REQ-FW-093
fn get_routing(r: &mut R) -> Routing {
    let fl = r.u8();
    Routing {
        din_thru: fl & 1 != 0,
        din_to_usb: fl & 2 != 0,
        usb_to_din: fl & 4 != 0,
        pc_receive: fl & 8 != 0,
        clock_receive: fl & 16 != 0,
        clock_send: fl & 32 != 0,
        control_channel: chan_decode(r.u8()),
        keys_channel: chan_decode(r.u8()),
        drum_channel: chan_decode(r.u8()),
    }
}

/// An input that no pedal has.
const NOWHERE: Input = Input {
    channel: 0xFF,
    heel: 0,
    toe: 0,
};

/// The inputs of the pedals: one with a range that no pedal has is not used.
// TRLC-LINKS: REQ-FW-065, REQ-FW-093, REQ-FW-391
fn get_pedal(s: &mut Settings, r: &mut R) {
    for k in s.knobs.iter_mut() {
        let i = Input {
            channel: r.u8(),
            heel: r.u16(),
            toe: r.u16(),
        };
        let is_input = usize::from(i.channel) < INPUTS && i.heel.max(i.toe) < 1024;
        *k = Some(i).filter(|i| is_input && i.heel != i.toe);
    }
}

/// The stored volume: how far it is below 0 dB. None when it cannot be right.
// TRLC-LINKS: REQ-FW-093, REQ-FW-393
fn volume(below: u8) -> Option<i8> {
    let db = -i8::try_from(below).ok()?;
    Some(db).filter(|db| *db >= LOWEST_VOLUME)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    // TRLC-LINKS: REQ-FW-093
    fn settings_come_back() {
        let mut g = Settings::default();
        g.routing.control_channel = ChannelSel::Ch(15);
        g.routing.keys_channel = ChannelSel::Ch(3);
        g.routing.drum_channel = ChannelSel::Omni;
        let input = |channel, heel, toe| Some(Input { channel, heel, toe });
        g.knobs = [input(2, 1, 2), None, input(0, 1023, 0)];
        (g.volume, g.is_full) = (Some(-7), true);
        g.velocity = VelocityCurve::Fixed(90);
        g.has_amp = true;
        (g.brightness, g.last_preset, g.metronome_level) = (35, 300, 12);
        g.allow_key([5; 32]);
        g.hold(held(6));
        g.note_failing(7);
        assert_eq!(decode_settings(&encode_settings(&g)), Ok(g));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-078, REQ-FW-093
    fn each_midi_route_is_kept_by_itself() {
        let flags: [fn(&mut Routing) -> &mut bool; 6] = [
            |r| &mut r.din_thru,
            |r| &mut r.din_to_usb,
            |r| &mut r.usb_to_din,
            |r| &mut r.pc_receive,
            |r| &mut r.clock_receive,
            |r| &mut r.clock_send,
        ];
        for flag in flags {
            let mut g = Settings::default();
            let f = flag(&mut g.routing);
            *f = !*f;
            assert_eq!(decode_settings(&encode_settings(&g)), Ok(g));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-065, REQ-FW-093
    fn wild_settings_are_brought_into_range() {
        let f = wrap(MAGIC, |w| {
            w.record(PEDAL, |w| {
                w.u8(0).u16(500).u16(500).u8(1).u16(10).u16(9000);
                w.u8(3).u16(7).u16(800);
            });
            w.record(UI, |w| {
                w.u8(200).u16(9).u8(0).u8(101).u8(2).u8(61).u8(3);
            });
        });
        let g = decode_settings(&f).unwrap();
        assert_eq!(g.knobs, [None; 3]);
        assert_eq!((g.brightness, g.metronome_level), (100, 100));
        assert!(!g.has_amp, "anything but 1 keeps the contacts open");
        assert_eq!((g.volume, g.is_full), (None, false));
        let read = [0, 1, 60, 61, 127, 128, 255].map(volume);
        assert_eq!(read, [Some(0), Some(-1), Some(-60), None, None, None, None]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-253, REQ-FW-266
    fn the_lists_stay_short_and_without_doubles() {
        let mut g = Settings::default();
        for i in 0..40 {
            g.hold(held(i));
            g.hold(held(i));
        }
        assert_eq!((g.held.len(), g.held[0].id), (MAX_LIST, [8; 16]));
    }

    // TRLC-LINKS: REQ-FW-266
    fn held(i: u8) -> Held {
        Held {
            id: [i; 16],
            names: [7, 8],
            maker: [9; 8],
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-414, REQ-FW-417
    fn a_sound_is_held_back_or_allowed_and_never_both() {
        let mut g = Settings::default();
        g.allow([1; 16]);
        g.hold(held(1));
        assert!(g.is_held(&[1; 16]));
        assert_eq!(g.allowed, [[0; 16]; 0]);
        g.allow([1; 16]);
        assert!(!g.is_held(&[1; 16]));
        assert_eq!((g.allowed, g.keys), (vec![[1; 16]], vec![]));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-093, REQ-FW-413
    fn full_lists_fit_the_slot_of_the_settings() {
        let mut g = Settings::default();
        for i in 0..40 {
            g.allow_key([i; 32]);
            g.hold(held(i));
        }
        assert_eq!((g.keys.len(), g.held.len()), (MAX_LIST, MAX_LIST));
        assert!(encode_settings(&g).len() <= ohfw_store::slots::MAX_DATA);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-414
    fn a_full_list_of_allowed_sounds_takes_no_other() {
        let mut g = Settings::default();
        let ids: Vec<ItemId> = (0..=255).map(|n| [n; 16]).collect();
        assert!(ids.iter().all(|id| g.allow(*id)));
        assert!(
            !g.allow([[1; 8], [2; 8]].concat().try_into().unwrap()),
            "there is no place for it"
        );
        let is_known = g.allow(ids[0]);
        assert_eq!((is_known, g.allowed), (true, ids));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-414
    fn a_damaged_list_allows_nothing() {
        let ids = [[1; 16], [2; 16]];
        let good = encode_allowed(&ids);
        assert_eq!(decode_allowed(&good), ids);
        for i in 0..good.len() {
            let mut bad = good.clone();
            bad[i] ^= 1;
            assert!(decode_allowed(&bad).is_empty(), "byte {i}");
            assert!(decode_allowed(&good[..i]).is_empty(), "{i} bytes");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-413
    fn spaces_dashes_and_case_make_no_other_name() {
        let mark = name_mark("Tape Echo 2");
        for same in ["tape echo 2", "TapeEcho2", " Tape-Echo. 2 "] {
            assert_eq!(name_mark(same), mark, "{same}");
        }
        for other in ["Tape Echo", "Tape Echo 3", ""] {
            assert_ne!(name_mark(other), mark, "{other}");
        }
        assert_eq!(name_mark(" - "), 0);
    }
}
