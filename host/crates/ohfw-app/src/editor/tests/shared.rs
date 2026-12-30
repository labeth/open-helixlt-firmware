// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The requests and answers that the studio's practice unit is tested with too: `protocol/editor.json`
//! in open-sharc-sounds, so that the two cannot drift apart.
use super::*;
use alloc::string::ToString;
use alloc::{format, vec};
use soundpack::json::Json;
use soundpack::sha256::sha256;

macro_rules! sounds {
    ($path:literal) => {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../../open-sharc-sounds/",
            $path
        )
    };
}
const STEPS: &str = include_str!(sounds!("protocol/editor.json"));
macro_rules! studio {
    ($path:literal) => {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../../open-sound-studio/",
            $path
        )
    };
}
const WIDE: &[u8] = include_bytes!(studio!("test/files/wide.ohx"));
const BOOST: &[u8] = include_bytes!(studio!("test/files/clean_boost.ohx"));
const HEAVY: &[u8] = include_bytes!(studio!("test/files/heavy.ohx"));

// TRLC-LINKS: REQ-FW-012
fn file(j: &Json) -> &'static [u8] {
    match j.str() {
        Some("wide") => WIDE,
        Some("clean_boost") => BOOST,
        Some("heavy") => HEAVY,
        _ => panic!("no file {j}"),
    }
}
// TRLC-LINKS: REQ-FW-012
fn int(j: &Json) -> i64 {
    j.num().unwrap() as i64
}
// TRLC-LINKS: REQ-FW-012
fn piece(v: &[Json]) -> &'static [u8] {
    let f = file(&v[0]);
    let to = usize::try_from(int(&v[2])).unwrap_or(f.len());
    &f[int(&v[1]) as usize..to]
}
// TRLC-LINKS: REQ-FW-012
fn types(name: &str) -> u16 {
    const TYPES: [(&str, u16); 15] = [
        ("LIBRARY_LIST", ty::LIBRARY_LIST),
        ("LIBRARY_CHANGED", ty::LIBRARY_CHANGED),
        ("ITEM_DELETE", ty::ITEM_DELETE),
        ("ITEM_ALLOW", ty::ITEM_ALLOW),
        ("ITEM_READ", ty::ITEM_READ),
        ("UPLOAD_BEGIN", ty::UPLOAD_BEGIN),
        ("UPLOAD_DATA", ty::UPLOAD_DATA),
        ("UPLOAD_END", ty::UPLOAD_END),
        ("UPLOAD_ABORT", ty::UPLOAD_ABORT),
        ("PRESET_LIST", ty::PRESET_LIST),
        ("PRESET_GET", ty::PRESET_GET),
        ("PRESET_PUT", ty::PRESET_PUT),
        ("PRESET_LIVE", ty::PRESET_LIVE),
        ("PRESET_SELECT", ty::PRESET_SELECT),
        ("PRESET_DELETE", ty::PRESET_DELETE),
    ];
    let known = TYPES.iter().find(|t| t.0 == name);
    known.unwrap_or_else(|| panic!("no message {name}")).1
}

// TRLC-LINKS: REQ-FW-012
fn said(v: &[Json]) -> String {
    format!("{}", Json::Arr(v.to_vec()))
}
/// A list of `texts`, or of `names` with their numbers.
// TRLC-LINKS: REQ-FW-012
fn list(r: &mut Rd, kind: &str) -> Option<String> {
    let text = |r: &mut Rd| Some(r.str()?.into());
    let name = |r: &mut Rd| {
        let n = Json::Num(r.u16()? as f64);
        Some(Json::Arr(vec![n, text(r)?]))
    };
    let n = r.u16()?;
    let all: Option<Vec<Json>> = match kind {
        "texts" => (0..n).map(|_| text(r)).collect(),
        "names" => (0..n).map(|_| name(r)).collect(),
        k => panic!("no field {k}"),
    };
    Some(said(&[Json::Arr(all?)]))
}

/// The numbers that the unit chose, by name.
#[derive(Default)]
struct Talk(Vec<(String, u32)>);

impl Talk {
    // TRLC-LINKS: REQ-FW-012
    fn kept(&self, j: &Json) -> u32 {
        let mut all = self.0.iter().rev();
        all.find(|k| Some(&k.0[..]) == j.str()).unwrap().1
    }
    // TRLC-LINKS: REQ-FW-012
    fn write(&self, w: &mut Wr, field: &Json) {
        let (kind, v) = field.items().split_first().unwrap();
        let x = &v[0];
        match kind.str().unwrap() {
            "u8" => w.u8(int(x) as u8),
            "u16" => w.u16(int(x) as u16),
            "u32" => w.u32(int(x) as u32),
            "str" => w.str(x.str().unwrap()),
            "preset" => w.str(&x.to_string()),
            "kept" => w.u32(self.kept(x)),
            k => Talk::write_file(w, k, v),
        };
    }
    /// A field that says something of a file.
    // TRLC-LINKS: REQ-FW-012
    fn write_file<'a>(w: &'a mut Wr, kind: &str, v: &[Json]) -> &'a mut Wr {
        let f = file(&v[0]);
        match kind {
            "size" => w.u32(f.len() as u32),
            "sha" => w.raw(&sha256(f)),
            "id" => w.raw(&sha256(f)[..16]),
            "data" => w.bytes(piece(v)),
            k => panic!("no field {k}"),
        }
    }
    /// The next field of an answer, as the table would have it.
    // TRLC-LINKS: REQ-FW-012
    fn read(&mut self, r: &mut Rd, field: &Json) -> Option<String> {
        let (kind, v) = field.items().split_first()?;
        let num = |n: u32| said(&[Json::Num(n as f64)]);
        Some(match kind.str()? {
            "u8" => num(r.u8()? as u32),
            "u16" => num(r.u16()? as u32),
            "u32" => num(r.u32()?),
            "any" => r.u16().map(|_| said(v))?,
            "keep" => {
                self.0.push((v[0].str()?.into(), r.u32()?));
                said(v)
            }
            k => return self.compare(r, k, v),
        })
    }
    /// A field that has to be what the table names.
    // TRLC-LINKS: REQ-FW-012
    fn compare(&self, r: &mut Rd, kind: &str, v: &[Json]) -> Option<String> {
        let is_same = match kind {
            "size" => r.u32()? as usize == file(&v[0]).len(),
            "id" => r.id()? == sha256(file(&v[0]))[..16],
            "data" => r.bytes()? == piece(v),
            "kept" => r.u32()? == self.kept(&v[0]),
            "preset" => {
                let p = Json::parse(r.str()?).ok()?;
                v[0].members().iter().all(|(k, v)| p.get(k) == Some(v))
            }
            k => return list(r, k),
        };
        Some(if is_same { said(v) } else { "another".into() })
    }
    // TRLC-LINKS: REQ-FW-012
    fn check(&mut self, a: &[u8], fields: &[Json]) {
        let mut r = Rd::new(a);
        for f in fields {
            if f.items()[0].str() == Some("rest") {
                return;
            }
            let want = format!("{}", Json::Arr(f.items()[1..].to_vec()));
            assert_eq!(self.read(&mut r, f), Some(want), "{f}");
        }
        assert_eq!(r.u8(), None, "nothing more");
    }
}

#[test]
// TRLC-LINKS: REQ-FW-012, REQ-FW-087, REQ-FW-254, REQ-FW-263, REQ-FW-466
fn the_unit_answers_what_the_practice_unit_answers() {
    let mut d = Desk::new(Unit::with(Default::default()));
    let mut talk = Talk::default();
    let steps = Json::parse(STEPS).unwrap();
    for (i, s) in steps.items().iter().enumerate() {
        let line = i + 2;
        if let Some(e) = s.get("event").and_then(Json::str) {
            assert_eq!(d.next().map(|f| f.0), Some(types(e)), "line {line}");
        }
        let Some(name) = s.get("ask").and_then(Json::str) else {
            continue;
        };
        let a = d.ask(types(name), |w| {
            for f in s.get("say").unwrap().items() {
                talk.write(w, f);
            }
        });
        let error = s.get("error").map(|e| {
            let e = e.items();
            (int(&e[0]) as u16, e[1].str().unwrap().to_string())
        });
        assert_eq!(a.clone().err(), error, "line {line}: {name}");
        if let (Ok(a), Some(fields)) = (a, s.get("answer")) {
            talk.check(&a, fields.items());
        }
    }
}
