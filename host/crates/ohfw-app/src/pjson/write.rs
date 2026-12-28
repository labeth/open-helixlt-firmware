// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A preset written as JSON.
use super::{CURVES, PART_KEYS, PLAIN};
use crate::midi::VelocityCurve;
use crate::preset::*;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use soundpack::json::{num32, Json};

// TRLC-LINKS: REQ-FW-012
fn obj(fields: Vec<(&str, Json)>) -> Json {
    let named = fields.into_iter().map(|(k, v)| (k.into(), v));
    Json::Obj(named.collect())
}
// TRLC-LINKS: REQ-FW-012
fn int(n: impl Into<i32>) -> Json {
    Json::Num(n.into() as f64)
}
// TRLC-LINKS: REQ-FW-012
fn list<T>(items: impl IntoIterator<Item = T>, f: impl Fn(T) -> Json) -> Json {
    Json::Arr(items.into_iter().map(f).collect())
}
// TRLC-LINKS: REQ-FW-012
fn part(p: u8) -> Json {
    PART_KEYS[p as usize % PARTS].into()
}
// TRLC-LINKS: REQ-FW-012
fn at((p, i): At) -> Json {
    Json::Arr(vec![part(p), int(i)])
}
// TRLC-LINKS: REQ-FW-012
fn id(id: &ItemId) -> Json {
    Json::Str(soundpack::sha256::hex(id))
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-255
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
pub fn to_json(p: &Preset) -> String {
    let on = |s: &Snapshot| -> Vec<At> {
        let blocks = p.blocks().map(|(a, _)| a);
        blocks.filter(|a| s.is_on(*a)).collect()
    };
    let parts = PART_KEYS
        .into_iter()
        .zip(0..)
        .map(|(k, i)| (k, a_part(p, i)));
    let source = obj(vec![
        ("plays", p.source.plays.map_or(Json::Null, part)),
        ("channel", int(p.source.channel)),
    ]);
    let preset = obj(vec![
        ("v", int(1)),
        ("name", p.name.as_str().into()),
        ("tempo", num32(p.tempo)),
        ("snapshot", int(p.snapshot)),
        ("parts", obj(parts.collect())),
        ("midi_source", source),
        ("snapshots", list(&p.snapshots, |s| snapshot(s, on(s)))),
        ("footswitches", list(&p.fs, footswitch)),
        ("pedals", list(&p.pedals, pedal)),
    ]);
    preset.to_string()
}

/// A part: its strip, its blocks, and what only keys or drums have.
// TRLC-LINKS: REQ-FW-012
fn a_part(p: &Preset, i: usize) -> Json {
    let s = &p.mixer[i];
    let mut f = vec![
        ("level", num32(s.level_db)),
        ("pan", num32(s.pan)),
        ("mute", Json::Bool(s.mute)),
        ("blocks", list(&p.parts[i], block)),
    ];
    match i as u8 {
        KEYS => f.extend(keys(&p.keys)),
        DRUMS => f.extend(drums(&p.drums)),
        _ => {}
    }
    obj(f)
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-255, REQ-FW-261
fn block(b: &Block) -> Json {
    let [major, minor, patch] = b.module.version;
    let version = alloc::format!("{major}.{minor}.{patch}");
    let mut f = vec![
        ("module", b.module.name.as_str().into()),
        ("version", Json::Str(version)),
        ("on", Json::Bool(b.on)),
        ("values", list(&b.values, |v| value(*v))),
    ];
    if b.module.id != [0; 16] {
        f.push(("item", id(&b.module.id)));
    }
    if b.stereo {
        f.push(("stereo", Json::Bool(true)));
    }
    if !b.data.is_empty() {
        f.push(("data", list(&b.data, data)));
    }
    obj(f)
}

/// A value nobody knows is null.
// TRLC-LINKS: REQ-FW-012
fn value(v: f32) -> Json {
    if v.is_finite() {
        num32(v)
    } else {
        Json::Null
    }
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-261
fn data(d: &Data) -> Json {
    obj(vec![
        ("param", int(d.param)),
        ("item", id(&d.item)),
        ("name", d.name.as_str().into()),
    ])
}

// TRLC-LINKS: REQ-FW-012
fn keys(k: &Keys) -> Vec<(&'static str, Json)> {
    let velocity = match k.velocity {
        VelocityCurve::Fixed(v) => int(v),
        curve => CURVES[curve.code() as usize % CURVES.len()].into(),
    };
    vec![
        ("octave", int(k.octave)),
        ("bend", int(k.bend)),
        ("velocity", velocity),
    ]
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-270
fn drums(d: &Drums) -> Vec<(&'static str, Json)> {
    let pattern = |p: &Pattern| {
        let lane = |l: &[u8; MAX_STEPS]| {
            let steps = l[..p.len as usize].iter();
            let plays = l.iter().any(|v| *v > 0);
            list(steps.filter(|_| plays), |v| int(*v))
        };
        obj(vec![("steps", int(p.len)), ("lanes", list(&p.vel, lane))])
    };
    vec![
        ("swing", int(d.swing)),
        ("chain", list(&d.chain, |c| int(*c))),
        ("notes", list(&d.notes, |n| int(*n))),
        ("patterns", list(&d.patterns, pattern)),
    ]
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-007
fn snapshot(s: &Snapshot, on: Vec<At>) -> Json {
    let value = |v: &ParamValue| {
        let place = [part(v.at.0), int(v.at.1), int(v.param), num32(v.value)];
        Json::Arr(place.into())
    };
    obj(vec![
        ("name", s.name.as_str().into()),
        ("on", list(on, at)),
        ("tempo", num32(s.tempo)),
        ("values", list(&s.values, value)),
    ])
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-060
fn footswitch(f: &FsFunc) -> Json {
    let (name, mut more) = match *f {
        FsFunc::Block(a) => ("block", vec![("at", at(a))]),
        FsFunc::Hold(a, p) => ("hold", vec![("at", at(a)), ("param", int(p))]),
        FsFunc::Snapshot(n) => ("snapshot", vec![("n", int(n))]),
        FsFunc::Looper(c) => ("looper", vec![("n", int(c as u8))]),
        FsFunc::ExtAmp(n) => ("ext_amp", vec![("n", int(n))]),
        FsFunc::Cc { cc, on, off } => {
            let [cc, on, off] = [cc, on, off].map(int);
            ("cc", vec![("cc", cc), ("on", on), ("off", off)])
        }
        _ => (plain(f), vec![]),
    };
    more.insert(0, ("do", name.into()));
    obj(more)
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-060
fn plain(f: &FsFunc) -> &'static str {
    let known = PLAIN.iter().find(|(_, g)| g == f);
    known.map_or("none", |(k, _)| k)
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-065
fn pedal(p: &Pedal) -> Json {
    let mut f = match p.target {
        PedalTarget::None => vec![("do", "none".into())],
        PedalTarget::Param(a, k) => {
            vec![("do", "param".into()), ("at", at(a)), ("param", int(k))]
        }
        PedalTarget::KeysMod => vec![("do", "keys_mod".into())],
        PedalTarget::Level(p) => vec![("do", "level".into()), ("part", part(p))],
    };
    f.push(("heel", num32(p.heel)));
    f.push(("toe", num32(p.toe)));
    obj(f)
}
