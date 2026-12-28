// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A preset read from JSON.
use super::{CURVES, PART_KEYS, PLAIN};
use crate::format::MAX_VALUES;
use crate::midi::VelocityCurve;
use crate::module::MODULE_NAME_MAX;
use crate::preset::*;
use alloc::string::String;
use alloc::vec::Vec;
use soundpack::json::Json;

/// Why a text is no preset, in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bad(pub &'static str);

/// The number at `key` within a range, or `or` when there is none.
// TRLC-LINKS: REQ-FW-012
fn num(j: &Json, (key, or): (&str, f32), (lo, hi): (f32, f32)) -> f32 {
    let n = j.get(key).and_then(Json::num);
    n.map_or(or, |n| n as f32).clamp(lo, hi)
}
/// A small whole number.
// TRLC-LINKS: REQ-FW-012
fn int(j: &Json, key: &str, (or, hi): (u8, u8)) -> u8 {
    num(j, (key, or as f32), (0.0, hi as f32)) as u8
}
// TRLC-LINKS: REQ-FW-012
fn byte(j: &Json, hi: u8) -> u8 {
    j.num().map_or(0.0, |n| n.clamp(0.0, hi as f64)) as u8
}
// TRLC-LINKS: REQ-FW-012
fn items<'a>(j: &'a Json, key: &str) -> &'a [Json] {
    j.get(key).map_or(&[], Json::items)
}
// TRLC-LINKS: REQ-FW-012
fn text<'a>(j: &'a Json, key: &str) -> &'a str {
    j.get(key).and_then(Json::str).unwrap_or("")
}
// TRLC-LINKS: REQ-FW-012
fn part(j: &Json) -> Option<u8> {
    let k = j.str()?;
    PART_KEYS.iter().position(|p| *p == k).map(|p| p as u8)
}
/// The block address `["guitar", 2]`.
// TRLC-LINKS: REQ-FW-012
fn at(j: &[Json]) -> Option<At> {
    Some((part(j.first()?)?, byte(j.get(1)?, 15)))
}
// TRLC-LINKS: REQ-FW-012, REQ-FW-255
fn id(s: &str) -> Option<ItemId> {
    let digit = |i: usize| (s.as_bytes().get(i).copied()? as char).to_digit(16);
    let mut id = [0; 16];
    for (i, b) in id.iter_mut().enumerate() {
        *b = (digit(2 * i)? << 4 | digit(2 * i + 1)?) as u8;
    }
    Some(id)
}

/// A preset with more snapshot values than the unit keeps is refused: to cut them would change how
/// its last snapshots sound.
// TRLC-LINKS: REQ-FW-012, REQ-FW-466
// ENGMODEL-LINKS: IF-FW-PRESET-FORMAT, DO-FW-PRESET
pub fn from_json(s: &str) -> Result<Preset, Bad> {
    let j = Json::parse(s).map_err(|_| Bad("This is not JSON"))?;
    let version = j.get("v").and_then(Json::num);
    let parts = j.get("parts").filter(|_| version == Some(1.0));
    let parts = parts.ok_or(Bad("This is not a preset"))?;
    let title = Some(text(&j, "name")).filter(|t| !t.is_empty());
    let mut p = Preset::empty(title.unwrap_or("Untitled"));
    p.tempo = crate::tempo::clamp_bpm(num(&j, ("tempo", 120.0), (0.0, 1000.0)));
    p.snapshot = int(&j, "snapshot", (0, SNAPSHOTS as u8 - 1));
    for (i, k) in PART_KEYS.iter().enumerate() {
        if let Some(j) = parts.get(k) {
            a_part(&mut p, i, j)?;
        }
    }
    p.source = source(j.get("midi_source"));
    controls(&mut p, &j);
    make_room(&mut p);
    if p.snapshot_values() > MAX_SNAP_VALUES {
        return Err(Bad("The snapshots change more than 96 values"));
    }
    p.repair();
    Ok(p)
}

/// A block may say fewer values than it has. One that a snapshot sets is there, and unknown until
/// the module is open.
// TRLC-LINKS: REQ-FW-466, REQ-FW-255
fn make_room(p: &mut Preset) {
    let set: Vec<(At, usize)> = p
        .snapshots
        .iter()
        .flat_map(|s| &s.values)
        .map(|v| (v.at, v.param as usize + 1))
        .collect();
    for (at, n) in set {
        if let Some(b) = p
            .block_mut(at)
            .filter(|b| b.values.len() < n && n <= MAX_VALUES)
        {
            b.values.resize(n, f32::NAN);
        }
    }
}

/// Snapshots, footswitches and pedals; those left out are as in a new preset with these sounds.
// TRLC-LINKS: REQ-FW-012, REQ-FW-007, REQ-FW-060
fn controls(p: &mut Preset, j: &Json) {
    p.reset_snapshots();
    p.default_fs();
    for (s, j) in p.snapshots.iter_mut().zip(items(j, "snapshots")) {
        snapshot(s, j);
    }
    if j.get("footswitches").is_some() {
        p.fs = [FsFunc::None; 12];
    }
    for (f, j) in p.fs.iter_mut().zip(items(j, "footswitches")) {
        *f = footswitch(j);
    }
    for (e, j) in p.pedals.iter_mut().zip(items(j, "pedals")) {
        *e = pedal(j);
    }
}

// TRLC-LINKS: REQ-FW-012
fn a_part(p: &mut Preset, i: usize, j: &Json) -> Result<(), Bad> {
    p.mixer[i] = Strip {
        level_db: num(j, ("level", 0.0), (-60.0, 12.0)),
        pan: num(j, ("pan", 0.0), (-1.0, 1.0)),
        mute: j.get("mute") == Some(&Json::Bool(true)),
    };
    let blocks: Option<Vec<Block>> = items(j, "blocks").iter().map(block).collect();
    p.parts[i] = blocks.ok_or(Bad("A sound of the preset has no name"))?;
    p.parts[i].truncate(MAX_BLOCKS[i]);
    match i as u8 {
        KEYS => p.keys = keys(j),
        DRUMS => drums(&mut p.drums, j),
        _ => {}
    }
    Ok(())
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-255
/// A sound; none when its module has no name.
fn block(j: &Json) -> Option<Block> {
    let module = ModuleRef {
        id: id(text(j, "item")).unwrap_or_default(),
        name: text(j, "module").chars().take(MODULE_NAME_MAX).collect(),
        version: crate::module::version(text(j, "version")),
    };
    // a value that is not said is found when the module is opened
    let value = |v: &Json| v.num().map_or(f32::NAN, |v| v as f32);
    let values = items(j, "values").iter().take(MAX_VALUES);
    let data = items(j, "data").iter().take(MAX_VALUES);
    (!module.name.is_empty()).then(|| Block {
        module,
        on: j.get("on") != Some(&Json::Bool(false)),
        stereo: j.get("stereo") == Some(&Json::Bool(true)),
        values: values.map(value).collect(),
        data: data.filter_map(a_choice).collect(),
    })
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-261
fn a_choice(j: &Json) -> Option<Data> {
    Some(Data {
        param: int(j, "param", (0, MAX_VALUES as u8 - 1)),
        item: id(text(j, "item"))?,
        name: text(j, "name").chars().take(NAME_MAX).collect::<String>(),
    })
}

// TRLC-LINKS: REQ-FW-012
fn keys(j: &Json) -> Keys {
    let curve = |s: &str| CURVES.iter().position(|c| *c == s).unwrap_or(0) as u8;
    let velocity = match j.get("velocity") {
        Some(Json::Num(n)) => VelocityCurve::Fixed(n.clamp(1.0, 127.0) as u8),
        v => VelocityCurve::from_code(curve(v.and_then(Json::str).unwrap_or(""))),
    };
    Keys {
        octave: num(j, ("octave", 0.0), (-3.0, 3.0)) as i8,
        velocity,
        bend: int(j, "bend", (2, 24)).max(1),
    }
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-270
fn drums(d: &mut Drums, j: &Json) {
    d.swing = int(j, "swing", (0, 75));
    // a number that names no pattern is dropped by `repair`
    let number = |c: &Json| c.num().filter(|n| *n >= 0.0).map_or(u8::MAX, |n| n as u8);
    d.chain = items(j, "chain").iter().map(number).collect();
    for (n, j) in d.notes.iter_mut().zip(items(j, "notes")) {
        *n = byte(j, 127);
    }
    if j.get("patterns").is_some() {
        d.patterns = items(j, "patterns").iter().map(pattern).collect();
    }
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-003
fn pattern(j: &Json) -> Pattern {
    let mut p = Pattern::empty(int(j, "steps", (16, MAX_STEPS as u8)));
    for (lane, j) in p.vel.iter_mut().zip(items(j, "lanes")) {
        for (v, j) in lane[..p.len as usize].iter_mut().zip(j.items()) {
            *v = byte(j, 127);
        }
    }
    p
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-268
fn source(j: Option<&Json>) -> SourceRoute {
    let j = j.unwrap_or(&Json::Null);
    SourceRoute {
        plays: j.get("plays").and_then(part).filter(|p| *p != GUITAR),
        channel: int(j, "channel", (0, 16)),
    }
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-007
fn snapshot(s: &mut Snapshot, j: &Json) {
    if let Some(n) = j.get("name").and_then(Json::str) {
        s.name = name(n);
    }
    s.tempo = num(j, ("tempo", 0.0), (0.0, 300.0));
    if j.get("on").is_some() {
        s.on = [0; PARTS];
    }
    for (p, i) in items(j, "on").iter().filter_map(|a| at(a.items())) {
        s.on[p as usize] |= 1 << i;
    }
    let value = |j: &Json| {
        let j = j.items();
        Some(ParamValue {
            at: at(j)?,
            param: byte(j.get(2)?, u8::MAX),
            value: j.get(3)?.num()? as f32,
        })
    };
    s.values = items(j, "values").iter().filter_map(value).collect();
}

/// A function that cannot be read is none.
// TRLC-LINKS: REQ-FW-012, REQ-FW-060
fn footswitch(j: &Json) -> FsFunc {
    let place = at(items(j, "at"));
    let n = |key, hi| int(j, key, (0, hi));
    let f = match text(j, "do") {
        "block" => place.map(FsFunc::Block),
        "hold" => place.map(|a| FsFunc::Hold(a, n("param", u8::MAX))),
        "snapshot" => Some(FsFunc::Snapshot(n("n", SNAPSHOTS as u8 - 1))),
        "looper" => LooperCmd::from_u8(n("n", 6)).map(FsFunc::Looper),
        "cc" => Some(FsFunc::Cc {
            cc: n("cc", 127),
            on: n("on", 127),
            off: n("off", 127),
        }),
        k => plain(k, j),
    };
    f.unwrap_or(FsFunc::None)
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-060
fn plain(k: &str, j: &Json) -> Option<FsFunc> {
    if k == "ext_amp" {
        return Some(FsFunc::ExtAmp(int(j, "n", (0, 3))));
    }
    let known = PLAIN.iter().find(|(p, _)| *p == k);
    known.map(|(_, f)| *f)
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-065
fn pedal(j: &Json) -> Pedal {
    let place = at(items(j, "at"));
    let param = int(j, "param", (0, u8::MAX));
    let target = match text(j, "do") {
        "param" => place.map(|a| PedalTarget::Param(a, param)),
        "keys_mod" => Some(PedalTarget::KeysMod),
        "level" => j.get("part").and_then(part).map(PedalTarget::Level),
        _ => None,
    };
    Pedal {
        target: target.unwrap_or(PedalTarget::None),
        heel: num(j, ("heel", 0.0), (0.0, 1.0)),
        toe: num(j, ("toe", 1.0), (0.0, 1.0)),
    }
}
