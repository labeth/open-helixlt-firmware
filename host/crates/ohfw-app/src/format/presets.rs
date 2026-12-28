// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The preset file (`docs/preset-format.md` §2).
use super::{read_into, unwrap, wrap, Error, Reader, R, W};
use crate::midi::VelocityCurve;
use crate::preset::*;

use alloc::vec::Vec;

const MAGIC: [u8; 4] = *b"OHPR";
const NAME: u8 = 0x01;
const HEAD: u8 = 0x02;
const MODULE: u8 = 0x03;
const BLOCK: u8 = 0x04;
/// Flags of a block.
const ON: u8 = 1;
const STEREO: u8 = 2;
const MIXER: u8 = 0x05;
const KEYS_PART: u8 = 0x06;
const SOURCE: u8 = 0x07;
const SNAP: u8 = 0x08;
const FS: u8 = 0x09;
const PEDALS: u8 = 0x0A;
const DRUMS_PART: u8 = 0x0B;
const PATTERN: u8 = 0x0C;
/// Values of a block, at most (contract: 40 parameters).
pub const MAX_VALUES: usize = 40;

// TRLC-LINKS: REQ-FW-011
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
pub fn encode_preset(p: &Preset) -> Vec<u8> {
    wrap(MAGIC, |body| {
        body.record(NAME, |w| {
            w.str(&p.name);
        });
        body.record(HEAD, |w| {
            w.f32(p.tempo).u8(p.snapshot);
        });
        put_blocks(body, p);
        body.record(MIXER, |w| {
            for s in &p.mixer {
                w.f32(s.level_db).f32(s.pan).u8(s.mute as u8);
            }
        });
        body.record(KEYS_PART, |w| {
            let k = &p.keys;
            w.u8(k.octave as u8).u8(k.velocity.code()).u8(k.bend);
        });
        body.record(SOURCE, |w| {
            w.u8(p.source.plays.unwrap_or(0)).u8(p.source.channel);
        });
        for s in &p.snapshots {
            body.record(SNAP, |w| put_snapshot(w, s));
        }
        put_controls(body, p);
        put_drums(body, &p.drums);
    })
}

/// Each module once, then the blocks that name them by number.
// TRLC-LINKS: REQ-FW-255
fn put_blocks(body: &mut W, p: &Preset) {
    let mut modules: Vec<&ModuleRef> = Vec::new();
    for (_, b) in p.blocks() {
        if !modules.contains(&&b.module) {
            modules.push(&b.module);
        }
    }
    for m in &modules {
        let [a, b, c] = m.version;
        body.record(MODULE, |w| {
            w.bytes(&m.id).str(&m.name).u16(a).u16(b).u16(c);
        });
    }
    for ((part, _), b) in p.blocks() {
        let m = modules.iter().position(|m| **m == b.module).unwrap_or(0);
        body.record(BLOCK, |w| {
            w.u8(part).u8(m as u8);
            w.u8((b.on as u8 * ON) | (b.stereo as u8 * STEREO));
            put_values(w, b);
        });
    }
}

// TRLC-LINKS: REQ-FW-255, REQ-FW-261
fn put_values(w: &mut W, b: &Block) {
    w.u8(b.values.len() as u8);
    for v in &b.values {
        w.f32(*v);
    }
    w.u8(b.data.len() as u8);
    for d in &b.data {
        w.u8(d.param).bytes(&d.item).str(&d.name);
    }
}

// TRLC-LINKS: REQ-FW-007, REQ-FW-011
fn put_snapshot(w: &mut W, s: &Snapshot) {
    w.str(&s.name);
    for on in s.on {
        w.u16(on);
    }
    w.f32(s.tempo).u8(s.values.len() as u8);
    for v in &s.values {
        w.u8(v.at.0 << 4 | v.at.1).u8(v.param).f32(v.value);
    }
}

/// Footswitch and pedal records.
// TRLC-LINKS: REQ-FW-011
fn put_controls(body: &mut W, p: &Preset) {
    body.record(FS, |w| {
        for f in &p.fs {
            w.bytes(&fs_code(f));
        }
    });
    body.record(PEDALS, |w| {
        for e in &p.pedals {
            w.bytes(&target_code(e.target)).f32(e.heel).f32(e.toe);
        }
    });
}

// TRLC-LINKS: REQ-FW-003, REQ-FW-270
fn put_drums(body: &mut W, d: &Drums) {
    body.record(DRUMS_PART, |w| {
        w.u8(d.swing).bytes(&d.notes);
        w.u8(d.chain.len() as u8).bytes(&d.chain);
    });
    for p in &d.patterns {
        body.record(PATTERN, |w| put_pattern(w, p));
    }
}

/// Length, the lanes that play, then per such lane its steps and their velocities.
// TRLC-LINKS: REQ-FW-003
fn put_pattern(w: &mut W, p: &Pattern) {
    let steps = p.vel.map(|lane| {
        let hits = (0..p.len as usize).filter(|s| lane[*s] > 0);
        hits.fold(0u32, |a, s| a | 1 << s)
    });
    let lanes = (0..LANES).filter(|l| steps[*l] != 0);
    w.u8(p.len).u8(lanes.clone().fold(0, |a, l| a | 1 << l));
    for l in lanes {
        let hits = p.vel[l][..p.len as usize].iter().filter(|v| **v > 0);
        w.u32(steps[l]).bytes(&hits.copied().collect::<Vec<u8>>());
    }
}

/// Code and arguments of a footswitch function.
// TRLC-LINKS: REQ-FW-060, REQ-FW-011
fn fs_code(f: &FsFunc) -> [u8; 4] {
    match *f {
        FsFunc::Block((p, i)) => [1, p, i, 0],
        FsFunc::Hold((p, i), k) => [2, p, i, k],
        FsFunc::Snapshot(i) => [3, i, 0, 0],
        FsFunc::Looper(c) => [4, c as u8, 0, 0],
        FsFunc::Cc { cc, on, off } => [5, cc, on, off],
        FsFunc::ExtAmp(m) => [6, m & 3, 0, 0],
        _ => [plain_code(f), 0, 0, 0],
    }
}

/// Footswitch functions without arguments and their codes.
const PLAIN: [(u8, FsFunc); 6] = [
    (0, FsFunc::None),
    (7, FsFunc::Tap),
    (8, FsFunc::Tuner),
    (9, FsFunc::PresetUp),
    (10, FsFunc::PresetDown),
    (11, FsFunc::Play),
];

// TRLC-LINKS: REQ-FW-060, REQ-FW-011
fn plain_code(f: &FsFunc) -> u8 {
    PLAIN.iter().find(|(_, g)| g == f).map_or(0, |(c, _)| *c)
}

// TRLC-LINKS: REQ-FW-060, REQ-FW-011
fn fs_decode([k, a, b, c]: [u8; 4]) -> FsFunc {
    match k {
        1 => FsFunc::Block((a, b)),
        2 => FsFunc::Hold((a, b), c),
        3 => FsFunc::Snapshot(a % SNAPSHOTS as u8),
        4 => LooperCmd::from_u8(a).map_or(FsFunc::None, FsFunc::Looper),
        5 => FsFunc::Cc {
            cc: a & 0x7F,
            on: b & 0x7F,
            off: c & 0x7F,
        },
        6 => FsFunc::ExtAmp(a & 3),
        k => {
            let f = PLAIN.iter().find(|(c, _)| *c == k);
            f.map_or(FsFunc::None, |(_, f)| *f)
        }
    }
}

// TRLC-LINKS: REQ-FW-065, REQ-FW-011
fn target_code(t: PedalTarget) -> [u8; 4] {
    match t {
        PedalTarget::None => [0; 4],
        PedalTarget::Param((p, i), k) => [1, p, i, k],
        PedalTarget::KeysMod => [2, 0, 0, 0],
        PedalTarget::Level(p) => [3, p, 0, 0],
    }
}

// TRLC-LINKS: REQ-FW-065, REQ-FW-011
fn target_decode([k, a, b, c]: [u8; 4]) -> PedalTarget {
    match k {
        1 => PedalTarget::Param((a, b), c),
        2 => PedalTarget::KeysMod,
        3 => PedalTarget::Level(a.min(DRUMS)),
        _ => PedalTarget::None,
    }
}

/// A preset being read: its module records come before the blocks that name them.
struct Draft {
    p: Preset,
    modules: Vec<ModuleRef>,
}

const READERS: [(u8, Reader<Draft>); 12] = [
    (NAME, |d, r| d.p.name = name(&r.str())),
    (HEAD, |d, r| {
        d.p.tempo = crate::tempo::clamp_bpm(r.f32());
        d.p.snapshot = r.u8();
    }),
    (MODULE, |d, r| d.modules.push(get_module(r))),
    (BLOCK, get_block),
    (MIXER, get_mixer),
    (KEYS_PART, |d, r| {
        d.p.keys = Keys {
            octave: (r.u8() as i8).clamp(-3, 3),
            velocity: VelocityCurve::from_code(r.u8()),
            bend: r.u8().clamp(1, 24),
        }
    }),
    (SOURCE, |d, r| {
        d.p.source = SourceRoute {
            plays: Some(r.u8()).filter(|p| (KEYS..=DRUMS).contains(p)),
            channel: r.u8().min(16),
        }
    }),
    (SNAP, get_snapshot),
    (FS, |d, r| {
        d.p.fs.iter_mut().for_each(|f| *f = fs_decode(r.arr()))
    }),
    (PEDALS, get_pedals),
    (DRUMS_PART, get_drums),
    (PATTERN, get_pattern),
];

// TRLC-LINKS: REQ-FW-255
fn get_module(r: &mut R) -> ModuleRef {
    ModuleRef {
        id: r.arr(),
        name: r.str(),
        version: [r.u16(), r.u16(), r.u16()],
    }
}

// TRLC-LINKS: REQ-FW-255, REQ-FW-261
fn get_block(d: &mut Draft, r: &mut R) {
    let (part, m) = (r.u8(), r.u8());
    let flags = r.u8();
    let (Some(part), Some(m)) = (d.p.parts.get_mut(part as usize), d.modules.get(m as usize))
    else {
        return;
    };
    let n = (r.u8() as usize).min(MAX_VALUES);
    let values = (0..n).map(|_| r.f32()).collect();
    let n = (r.u8() as usize).min(MAX_VALUES);
    let data = (0..n).map(|_| Data {
        param: r.u8(),
        item: r.arr(),
        name: r.str(),
    });
    part.push(Block {
        module: m.clone(),
        on: flags & ON != 0,
        stereo: flags & STEREO != 0,
        values,
        data: data.collect(),
    });
}

// TRLC-LINKS: REQ-FW-004, REQ-FW-011
fn get_mixer(d: &mut Draft, r: &mut R) {
    for s in d.p.mixer.iter_mut() {
        *s = Strip {
            level_db: r.f32().clamp(-60.0, 12.0),
            pan: r.f32().clamp(-1.0, 1.0),
            mute: r.u8() != 0,
        };
    }
}

// TRLC-LINKS: REQ-FW-007, REQ-FW-011
fn get_snapshot(d: &mut Draft, r: &mut R) {
    let (name, on, tempo) = (r.str(), [r.u16(), r.u16(), r.u16()], r.f32());
    let n = r.u8();
    let values = (0..n).map(|_| {
        let at = r.u8();
        ParamValue {
            at: (at >> 4, at & 15),
            param: r.u8(),
            value: r.f32(),
        }
    });
    d.p.snapshots.push(Snapshot {
        name: crate::preset::name(&name),
        on,
        values: values.collect(),
        tempo,
    });
}

// TRLC-LINKS: REQ-FW-065, REQ-FW-011
fn get_pedals(d: &mut Draft, r: &mut R) {
    for e in d.p.pedals.iter_mut() {
        *e = Pedal {
            target: target_decode(r.arr()),
            heel: r.f32().clamp(0.0, 1.0),
            toe: r.f32().clamp(0.0, 1.0),
        };
    }
}

// TRLC-LINKS: REQ-FW-003, REQ-FW-270
fn get_drums(d: &mut Draft, r: &mut R) {
    d.p.drums.swing = r.u8().min(75);
    d.p.drums.notes = r.arr::<LANES>().map(|n| n & 0x7F);
    let n = r.u8() as usize;
    d.p.drums.chain = r.take(n).to_vec();
}

// TRLC-LINKS: REQ-FW-003
fn get_pattern(d: &mut Draft, r: &mut R) {
    let mut p = Pattern::empty(r.u8());
    let lanes = r.u8();
    for (_, lane) in (0..)
        .zip(&mut p.vel)
        .filter(|(l, _)| lanes & 1u8 << *l != 0)
    {
        let steps = r.u32();
        let hits = (0..MAX_STEPS).filter(|s| steps & 1 << s != 0);
        hits.for_each(|s| lane[s] = r.u8() & 0x7F);
    }
    d.p.drums.patterns.push(p);
}

// TRLC-LINKS: REQ-FW-011
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
pub fn decode_preset(f: &[u8]) -> Result<Preset, Error> {
    let records = unwrap(MAGIC, f)?;
    let mut d = Draft {
        p: Preset::empty(""),
        modules: Vec::new(),
    };
    d.p.snapshots.clear();
    d.p.drums.patterns.clear();
    read_into(&mut d, records, &READERS);
    d.p.repair();
    Ok(d.p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preset::tests::preset;
    use alloc::vec;

    /// A preset with something in every record.
    // TRLC-LINKS: REQ-FW-011
    fn rich() -> Preset {
        let mut p = preset();
        p.snapshot = 1;
        p.set_value((0, 1), 2, 0.25);
        p.parts[0][3].data.push(Data {
            param: 1,
            item: [7; 16],
            name: "Bright 2x12".into(),
        });
        p.source = SourceRoute {
            plays: Some(KEYS),
            channel: 3,
        };
        p.pedals[1] = Pedal {
            target: PedalTarget::Param((1, 1), 2),
            heel: 1.0,
            toe: 0.25,
        };
        p.pedals[0].target = PedalTarget::Level(2);
        p.mixer[2] = Strip {
            level_db: -3.5,
            pan: -0.5,
            mute: true,
        };
        p.keys = Keys {
            octave: -2,
            velocity: VelocityCurve::Fixed(99),
            bend: 7,
        };
        p.snapshots[2].tempo = 93.5;
        p.drums.notes[7] = 56;
        p.drums.chain = vec![1, 0];
        p.drums.swing = 40;
        p
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn a_preset_comes_back() {
        let p = rich();
        assert_eq!(decode_preset(&encode_preset(&p)), Ok(p));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-060, REQ-FW-011
    fn every_footswitch_function_comes_back() {
        let mut p = preset();
        p.fs = [
            FsFunc::Hold((1, 1), 2),
            FsFunc::Snapshot(3),
            FsFunc::Looper(LooperCmd::Undo),
            FsFunc::Cc {
                cc: 80,
                on: 127,
                off: 1,
            },
            FsFunc::ExtAmp(2),
            FsFunc::None,
            FsFunc::Tuner,
            FsFunc::PresetUp,
            FsFunc::PresetDown,
            FsFunc::Play,
            FsFunc::Block((2, 0)),
            FsFunc::Tap,
        ];
        assert_eq!(decode_preset(&encode_preset(&p)).unwrap().fs, p.fs);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-065, REQ-FW-011
    fn every_pedal_target_comes_back() {
        for t in [
            PedalTarget::None,
            PedalTarget::Param((1, 1), 2),
            PedalTarget::KeysMod,
            PedalTarget::Level(1),
        ] {
            assert_eq!(target_decode(target_code(t)), t);
        }
        assert_eq!(target_decode([3, 9, 0, 0]), PedalTarget::Level(DRUMS));
    }

    /// The preset that has only this record.
    // TRLC-LINKS: REQ-FW-011
    fn only(tag: u8, fill: impl FnOnce(&mut W)) -> Preset {
        decode_preset(&wrap(MAGIC, |w| w.record(tag, fill))).unwrap()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-004, REQ-FW-011
    fn wild_mixer_and_keys_are_brought_into_range() {
        let p = only(MIXER, |w| {
            w.f32(90.0).f32(-9.0).u8(0).f32(-900.0).f32(9.0).u8(0);
        });
        let strips = [0, 1].map(|i| (p.mixer[i].level_db, p.mixer[i].pan));
        assert_eq!(strips, [(12.0, -1.0), (-60.0, 1.0)]);
        for (octave, bend, want) in [(100, 0, (3, 1)), (-100i8 as u8, 99, (-3, 24))] {
            let p = only(KEYS_PART, |w| {
                w.u8(octave).u8(0).u8(bend);
            });
            assert_eq!((p.keys.octave, p.keys.bend), want);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-003, REQ-FW-065, REQ-FW-011
    fn wild_controls_and_drums_are_brought_into_range() {
        let p = only(PEDALS, |w| {
            w.bytes(&[2, 0, 0, 0]).f32(-4.0).f32(4.0);
        });
        assert_eq!((p.pedals[0].heel, p.pedals[0].toe), (0.0, 1.0));
        let p = only(DRUMS_PART, |w| {
            w.u8(200).bytes(&[0xFF; LANES]).u8(0);
        });
        assert_eq!((p.drums.swing, p.drums.notes), (75, [127; LANES]));
        let p = only(SOURCE, |w| {
            w.u8(9).u8(99);
        });
        assert_eq!((p.source.plays, p.source.channel), (None, 16));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-011
    fn cut_records_read_as_a_safe_preset() {
        let whole = encode_preset(&rich());
        let body = &whole[super::super::HEAD..whole.len() - 4];
        for n in (0..body.len()).step_by(7) {
            let f = wrap(MAGIC, |w| {
                w.bytes(&body[..n]);
            });
            let p = decode_preset(&f).unwrap();
            assert_eq!(p.snapshots.len(), SNAPSHOTS, "{n}");
        }
    }
}
