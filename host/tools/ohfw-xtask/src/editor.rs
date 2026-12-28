// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Requests of the editor protocol in scenarios (`docs/host-testing.md` §3): a line
//! `TIME editor COMMAND ... OUT` becomes the USB transfers that send the request and read its
//! answer into `NAME-OUT`.
use ohfw_app::files::Kind;
use ohfw_app::fixture::{self, MemFiles};
use ohfw_app::library::{Library, Open, Scan};
use ohfw_app::preset::{Block, Data, FsFunc, Preset, DRUMS, GUITAR, KEYS};
use ohfw_proto::ohep::{self, ty as op};
use ohfw_screen::samples::{Sample, ALL};
use std::path::PathBuf;

/// Module classes that are not for the guitar part.
const INSTRUMENT: u8 = 11;
const DRUM_KIT: u8 = 12;

/// Bytes of an upload in one frame, as the unit answers UPLOAD_BEGIN.
const CHUNK: usize = 16 * 1024;

/// Requests that are always the same.
const PLAIN: [(&str, u16, &[u8]); 5] = [
    ("hello", op::HELLO, b"\x01\0\0\x50\0\0\x04\0test"),
    ("library", op::LIBRARY_LIST, &[0, 0]),
    ("space", op::SPACE, &[]),
    ("presets", op::PRESET_LIST, &[]),
    ("drive", op::DRIVE_MODE, &[1]),
];

/// A request: its type and payload, and the end of its answer's file name.
type Request = (u16, Vec<u8>, &'static str);

// TRLC-LINKS: REQ-FW-024
fn frame(ty: u16, payload: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; ohep::HEADER + payload.len() + ohep::TRAILER];
    let n = ohep::build(&mut b, (0, ty, 1), payload);
    b.truncate(n);
    b
}

// TRLC-LINKS: REQ-FW-024
fn string(s: &str) -> Vec<u8> {
    let mut v = (s.len() as u16).to_le_bytes().to_vec();
    v.extend_from_slice(s.as_bytes());
    v
}

// TRLC-LINKS: REQ-FW-024
fn sample(name: &str) -> Option<&'static Sample> {
    ALL.into_iter().find(|s| s.module.ends_with(name))
}

/// A sample module, signed, as a file.
// TRLC-LINKS: REQ-FW-024
fn signed_sample(name: &str) -> Option<Vec<u8>> {
    let mut m = fixture::module(sample(name)?);
    m.provenance.title = format!("Uploaded {name}");
    Some(fixture::file(&fixture::signed(m, 1)))
}

/// The upload of a sound as the `n`th transfer since the unit started: a real one that waits for it, or
/// a sample module.
// TRLC-LINKS: REQ-FW-024
fn upload(name: &str, n: &str) -> Option<Vec<Request>> {
    let data = crate::fixture::to_upload(name).or_else(|| signed_sample(name))?;
    let transfer = n.parse::<u32>().ok()?.to_le_bytes();
    let mut begin = vec![8u8];
    begin.extend((data.len() as u32).to_le_bytes());
    begin.extend(soundpack::sha256::sha256(&data));
    begin.extend(string(&format!("{name}.ohx")));
    let mut all = vec![(op::UPLOAD_BEGIN, begin, "-begin")];
    for (k, piece) in data.chunks(CHUNK).enumerate() {
        let mut p = transfer.to_vec();
        p.extend(((k * CHUNK) as u32).to_le_bytes());
        p.extend((piece.len() as u32).to_le_bytes());
        p.extend_from_slice(piece);
        all.push((op::UPLOAD_DATA, p, "-data"));
    }
    all.push((op::UPLOAD_END, transfer.to_vec(), ""));
    Some(all)
}

/// The library that the unit in the simulator has, with the sounds `names` that wait for an upload.
// TRLC-LINKS: REQ-FW-024
fn library(names: &str) -> Option<(MemFiles, Library)> {
    let mut files = MemFiles::default();
    for (kind, data) in crate::fixture::library().ok()? {
        files.add(kind, &data);
    }
    for data in names.split(',').filter_map(crate::fixture::to_upload) {
        files.add(Kind::Module, &data);
    }
    let mut l = Library::default();
    l.rescan();
    while l.scan(&mut files) != Scan::Done {}
    Some((files, l))
}

/// The block of `MODULE` or `MODULE=ITEM`, and its part: a module by the end of its name, with
/// the item of that title for its first data control.
// TRLC-LINKS: REQ-FW-024
fn block(spec: &str, (files, l): &mut (MemFiles, Library)) -> Option<(u8, Block)> {
    let (name, item) = spec.split_once('=').unwrap_or((spec, ""));
    let (sound, m) = l.modules().find(|(_, m)| m.name.ends_with(name))?;
    let part = match m.class {
        INSTRUMENT => KEYS,
        DRUM_KIT => DRUMS,
        _ => GUITAR,
    };
    let open = Open::read(sound, files)?;
    let mut b = open.block();
    if !item.is_empty() {
        let i = l.items().iter().find(|i| i.title == item)?;
        b.data.push(Data {
            param: open.params.iter().position(|p| p.data_kind().is_some())? as u8,
            item: i.id,
            name: item.into(),
        });
    }
    Some((part, b))
}

/// A preset with these blocks, each on the part it is for. `@DB` after a block turns its part up. Footswitch
/// 11 turns the first sound of the keys on and off.
// TRLC-LINKS: REQ-FW-024
fn preset(specs: &str) -> Option<Vec<u8>> {
    let mut l = library(specs)?;
    let mut p = Preset::empty(specs);
    for s in specs.split(',') {
        let (s, db) = s.split_once('@').unwrap_or((s, "0"));
        let (part, b) = block(s, &mut l)?;
        p.mixer[part as usize].level_db += db.parse::<f32>().ok()?;
        let at = p.parts[part as usize].len() as u8;
        p.insert((part, at), b);
    }
    p.fs[10] = FsFunc::Block((KEYS, 0));
    Some(string(&ohfw_app::pjson::to_json(&p)))
}

// TRLC-LINKS: REQ-FW-024
fn put(slot: &str, names: &str) -> Option<Vec<u8>> {
    let slot = slot.parse::<u16>().ok()?.to_le_bytes();
    Some([slot.to_vec(), preset(names)?].concat())
}

/// The deletion of a module by the end of its name, whether a preset uses it or not.
// TRLC-LINKS: REQ-FW-024
fn delete(name: &str) -> Option<Vec<u8>> {
    let (_, l) = library(name)?;
    let (item, _) = l.modules().find(|(_, m)| m.name.ends_with(name))?;
    Some([&item.id[..], &[1]].concat())
}

/// The player says yes to a sound, as Sound Studio tells it; with `again` 1 knowing that it was held back.
// TRLC-LINKS: REQ-FW-024, REQ-FW-414
fn allow(name: &str, again: &str) -> Option<Vec<u8>> {
    let (_, l) = library(name)?;
    let (item, _) = l.modules().find(|(_, m)| m.name.ends_with(name))?;
    Some([&item.id[..], &[again.parse().ok()?]].concat())
}

// TRLC-LINKS: REQ-FW-024
fn requests(f: &[&str]) -> Option<Vec<Request>> {
    let one = |ty, p: Vec<u8>| Some(vec![(ty, p, "")]);
    match f {
        [plain] => {
            let (_, ty, payload) = PLAIN.iter().find(|p| p.0 == *plain)?;
            one(*ty, payload.to_vec())
        }
        ["live", names] => one(op::PRESET_LIVE, preset(names)?),
        ["put", slot, names] => one(op::PRESET_PUT, put(slot, names)?),
        ["upload", name, n] => upload(name, n),
        ["allow", name, again] => one(op::ITEM_ALLOW, allow(name, again)?),
        ["delete", name] => one(op::ITEM_DELETE, delete(name)?),
        _ => None,
    }
}

/// How a message starts that the unit sends by itself, an event. It can come between a request and its answer.
const EVENT: &str = "4f480104";

/// The USB transfers of the requests: each is sent, and its answer read into a file that starts with `out`. The
/// events that come before an answer are in the file with `-events` behind its name.
// TRLC-LINKS: REQ-FW-024
fn transfers(all: Vec<Request>, out: &str) -> Vec<String> {
    let both = |(ty, payload, suffix): Request| {
        let file = format!("{out}{suffix}");
        let _ = std::fs::remove_file(&file);
        let events = format!("{out}-events");
        let _ = std::fs::remove_file(&events);
        let f = frame(ty, &payload);
        let hex: String = f.iter().map(|b| format!("{b:02x}")).collect();
        [
            format!("usb bulk-out 0x05 {hex}\n"),
            format!("usb bulk-in 0x85 20480 {file} past {EVENT} {events}\n"),
        ]
    };
    all.into_iter().flat_map(both).collect()
}

/// The transfers of a command. An upload can come in two halves: `begin NAME OUT` sends its first request,
/// and `rest NAME N OUT` reads the answer and sends the other ones, so that a scenario can do something
/// while the unit begins.
// TRLC-LINKS: REQ-FW-024
fn command(f: &[&str], out: &str) -> Option<Vec<String>> {
    match f {
        ["begin", name] => Some(transfers(upload(name, "0")?, out).drain(..1).collect()),
        ["rest", name, n] => Some(transfers(upload(name, n)?, out).split_off(1)),
        _ => Some(transfers(requests(f)?, out)),
    }
}

/// The script lines of `COMMAND ... OUT`, with `@T` for the time of the first one; the answers
/// go to files that start with `out`. An unknown command stays a line that the simulator
/// refuses.
// TRLC-LINKS: REQ-FW-024
pub fn lines(f: &[&str], out: PathBuf) -> String {
    let all = f.split_last().and_then(|(o, c)| {
        let file = format!("{}-{o}", out.display());
        command(c, &file)
    });
    match all {
        Some(all) => format!("@T {}", all.join("+0 ")),
        None => format!("@T editor {}\n", f.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_request_becomes_transfers() {
        let out = std::env::temp_dir().join("ohfw-xtask-none/s");
        let s = lines(&["library", "list"], out.clone());
        let mut l = s.lines();
        let hex = "4f48010010000000010000000200000000";
        assert!(l
            .next()
            .unwrap()
            .starts_with(&format!("@T usb bulk-out 0x05 {hex}")));
        let out_list = format!("{}-list", out.display());
        let answer =
            format!("+0 usb bulk-in 0x85 20480 {out_list} past 4f480104 {out_list}-events");
        assert_eq!(l.next(), Some(&*answer));
        assert_eq!(
            lines(&["nonsense", "x"], out.clone()),
            "@T editor nonsense x\n"
        );
        assert_eq!(
            lines(&["put", "1", "green=No such item", "x"], out.clone())
                .lines()
                .count(),
            1
        );
        let name = "cab.ir=Bright 2x12";
        assert!(lines(&["put", "1", name, "p"], out.clone()).contains("-p past "));
        let name = "green";
        assert!(lines(&["upload", name, "1", "u"], out.clone()).contains("-u-begin past "));
        assert_eq!(lines(&["live", name, "u"], out.clone()).lines().count(), 2);
        assert!(lines(&["allow", name, "0", "a"], out.clone()).contains("4f4801001400"));
        assert!(lines(&["delete", name, "d"], out).contains("4f4801001200"));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn an_upload_in_two_halves_is_the_whole_one() {
        let out = std::env::temp_dir().join("ohfw-xtask-none/s");
        let lines = |f: &[&str]| lines(f, out.clone());
        let whole = lines(&["upload", "green", "1", "u"]);
        let (begin, rest) = (
            lines(&["begin", "green", "u"]),
            lines(&["rest", "green", "1", "u"]),
        );
        assert_eq!(begin.lines().count(), 1);
        assert_eq!(whole, begin + &rest.replacen("@T", "+0", 1));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_block_can_turn_its_part_up() {
        let level = |specs: &str| {
            let json = String::from_utf8(preset(specs)?.split_off(2)).ok()?;
            let p = ohfw_app::pjson::from_json(&json).ok()?;
            Some([GUITAR, KEYS].map(|part| p.mixer[part as usize].level_db))
        };
        let plain = level("green,tines").unwrap();
        assert_eq!(level("green,tines@6"), Some([plain[0], plain[1] + 6.0]));
        assert_eq!(level("green,tines@loud"), None);
    }
}
