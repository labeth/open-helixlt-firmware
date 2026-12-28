// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A unit in the middle of everything, so that each control can go both ways, and what of it a
//! player can change: by name, for the table of promises.
use super::*;
use crate::files::Kind;
use crate::fixture::{file, library, module};
use alloc::collections::BTreeMap;
use alloc::format;
use ohfw_screen::ui::Widget;
use soundpack::json::Json;

/// The sound that is selected on the stage.
const HERE: At = (GUITAR, 1);

/// A number, of which the table tells the change, or a state in words.
#[derive(Clone, Debug, PartialEq)]
pub enum Now {
    Num(f32),
    Word(String),
}
use Now::*;

/// Values by group and name, as in the table.
pub type State = BTreeMap<(&'static str, String), Now>;

/// A preset with sounds in all parts, the middle one of the guitar's selected.
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
pub fn stage() -> Unit {
    let mut files = library();
    files.add(Kind::Module, &file(&module(&samples::BOX)));
    let mut u = Unit::with(files);
    let guitar = [&samples::GATE, &samples::BOX, &samples::CHORUS];
    guitar.into_iter().for_each(|s| u.add(GUITAR, s));
    [&samples::PIANO, &samples::DELAY]
        .into_iter()
        .for_each(|s| u.add(KEYS, s));
    u.add(DRUMS, &samples::DRUMS);
    u.wait(3000);
    let a = &mut u.app;
    a.preset.name = "Wide Lead".into();
    a.preset.snapshot = 2;
    (a.seq.lane, a.seq.step) = (3, 5);
    a.select(HERE);
    a.nav.page_no = 1;
    a.save_preset(9);
    a.turn_volume((0, -6));
    a.message = None;
    u.wait(10);
    u
}

/// Everything the table can name.
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
pub fn state(a: &App) -> State {
    let mut all = State::new();
    let groups = [
        ("unit", place(a)),
        ("unit", tools(a)),
        ("preset", sounds(a)),
        ("preset", parts(a)),
        ("preset", feet(a)),
        ("keeps", settings(a)),
    ];
    for (group, values) in groups {
        all.extend(values.into_iter().map(|(n, v)| ((group, n), v)));
    }
    all
}

type Values = Vec<(String, Now)>;

// TRLC-LINKS: REQ-FW-061, REQ-FW-062
fn num(name: &str, v: impl Into<f64>) -> (String, Now) {
    (name.into(), Num(v.into() as f32))
}
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
fn word(name: &str, v: impl Into<String>) -> (String, Now) {
    (name.into(), Word(v.into()))
}
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
fn switch(name: &str, on: bool) -> (String, Now) {
    word(name, if on { "on" } else { "off" })
}

/// Where the player is.
// TRLC-LINKS: REQ-FW-062
fn place(a: &App) -> Values {
    let (n, classes) = (&a.nav, a.classes());
    let class = classes.iter().position(|c| *c == n.class).unwrap_or(0);
    let touched = n
        .touched
        .map_or("nothing".into(), |k| format!("knob {}", k + 1));
    let line = if a.rows().is_empty() { 0 } else { n.list };
    let message = a.message.as_ref().map_or("", |m| &m.0);
    alloc::vec![
        word("page", format!("{:?}", n.page)),
        num("part", n.sel.0),
        num("place", n.sel.1),
        num("tab", n.page_no as u32),
        num("line", line as u32),
        num("class", class as u32),
        word("touched", touched),
        num("lane", a.seq.lane),
        num("step", a.seq.step),
        num("pattern", a.seq.pattern),
        word("message", message),
    ]
}

/// What the unit does beside the sounds.
// TRLC-LINKS: REQ-FW-060, REQ-FW-072, REQ-FW-073
fn tools(a: &App) -> Values {
    let song = a
        .song
        .map_or("none".into(), |(s, i)| format!("{s}, step {i}"));
    alloc::vec![
        word("mode", a.foot.mode.name()),
        num("preset", a.preset_index),
        num("snapshot", a.preset.snapshot),
        word("song", song),
        num("tempo", a.time.bpm),
        switch("playing", a.engine.transport.play),
        switch("click", a.time.metronome),
        switch("reverse", a.engine.now.reverse),
        switch("half speed", a.engine.now.half),
        num("contacts", a.foot.ext_amp),
    ]
}

/// The sounds of the preset, and the controls of the one that was selected.
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
fn sounds(a: &App) -> Values {
    let title = |(at, _): (At, &Block)| a.block_title(at);
    let row: Vec<String> = a.preset.blocks().map(title).collect();
    let mut all = alloc::vec![word("sounds", row.join(", "))];
    for (at, b) in a.preset.blocks() {
        all.push(switch(&a.block_title(at), a.preset.is_on(at)));
        all.push(switch(&format!("{} stereo", a.block_title(at)), b.stereo));
    }
    let here = a
        .open_at(HERE)
        .filter(|o| o.item.title == samples::BOX.name);
    let open = here.into_iter();
    let controls = open.flat_map(|o| &o.ui.pages).flat_map(|p| &p.items);
    let controls = controls.filter(|c| c.widget != Widget::Data);
    all.extend(controls.map(|c| num(&c.label, a.preset.value(HERE, c.p))));
    let data = a.preset.block(HERE).map_or(&[][..], |b| &b.data);
    let item = data.iter().map(|d| d.name.as_str()).collect::<Vec<_>>();
    all.push(word("item", item.join(", ")));
    all
}

/// Mixer, keys, drums and what the guitar plays.
// TRLC-LINKS: REQ-FW-002, REQ-FW-003, REQ-FW-004, REQ-FW-268
fn parts(a: &App) -> Values {
    let p = &a.preset;
    let mut all = Vec::new();
    for (name, s) in PART_NAMES.iter().zip(&p.mixer) {
        all.push(num(&format!("{name} level"), s.level_db));
        all.push(num(&format!("{name} pan"), s.pan * 100.0));
        all.push(switch(&format!("{name} muted"), s.mute));
    }
    for (n, shown) in p.drums.patterns.iter().enumerate() {
        let set = shown.vel.iter().flatten().filter(|v| **v > 0).count();
        all.push(num(&format!("pattern {} steps", n + 1), shown.len));
        all.push(num(&format!("pattern {} set", n + 1), set as u32));
    }
    let notes = p.drums.notes.iter().enumerate();
    all.extend(notes.map(|(n, v)| num(&format!("lane {} note", n + 1), *v)));
    all.extend([
        num("octave", p.keys.octave),
        word("velocity", p.keys.velocity.name()),
        num("bend", p.keys.bend),
        num("swing", p.drums.swing),
        num("patterns", p.drums.patterns.len() as u32),
        word("order", format!("{:?}", p.drums.chain)),
        word(
            "guitar plays",
            p.source.plays.map_or("nothing", |p| PART_NAMES[p as usize]),
        ),
        num("MIDI out", p.source.channel),
    ]);
    all
}

/// The sound and the control that a pedal moves.
// TRLC-LINKS: REQ-FW-065
fn target(a: &App, t: PedalTarget) -> String {
    let PedalTarget::Param(at, p) = t else {
        return format!("{t:?}");
    };
    let open = a.open_at(at).into_iter();
    let mut controls = open.flat_map(|o| &o.ui.pages).flat_map(|p| &p.items);
    let label = controls.find(|c| c.p == p).map_or("nothing", |c| &c.label);
    format!("{} {label}", a.block_title(at))
}

/// What footswitches and pedals are for.
// TRLC-LINKS: REQ-FW-060, REQ-FW-065, REQ-FW-090
fn feet(a: &App) -> Values {
    let fs = a.preset.fs.iter().enumerate();
    let fs = fs.map(|(n, f)| word(&format!("FS {}", n + 1), a.fs_text(*f)));
    let pedals = a.preset.pedals.iter().enumerate();
    let pedals = pedals.map(|(n, p)| word(&format!("pedal {}", n + 1), target(a, p.target)));
    let saved = [switch("changed", a.dirty)];
    fs.chain(pedals).chain(saved).collect()
}

// TRLC-LINKS: REQ-FW-093, REQ-FW-078
fn settings(a: &App) -> Values {
    let (s, r) = (&a.settings, &a.settings.routing);
    alloc::vec![
        word("velocity curve", s.velocity.name()),
        switch("amplifier", s.has_amp),
        num("volume", s.volume.unwrap_or(1)),
        switch("full level", s.is_full),
        num("brightness", s.brightness),
        num("click level", s.metronome_level),
        num("sounds held back", s.held.len() as u32),
        num("trusted makers", s.keys.len() as u32),
        num("sounds allowed", s.allowed.len() as u32),
        word("control channel", format!("{:?}", r.control_channel)),
        word("keys channel", format!("{:?}", r.keys_channel)),
        word("drum channel", format!("{:?}", r.drum_channel)),
        switch("program change in", r.pc_receive),
        switch("clock in", r.clock_receive),
        switch("clock out", r.clock_send),
        switch("DIN thru", r.din_thru),
        switch("DIN to USB", r.din_to_usb),
        switch("USB to DIN", r.usb_to_din),
    ]
}

/// What differs, in the form of the table: numbers by how much, words as they are now. On another
/// page the line is told from its first one. After a change of the preset only the unit is
/// compared: its sounds are others; so are the controls of another sound.
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
pub fn changes((old, new): (&State, &State)) -> BTreeMap<(String, String), Json> {
    let differs = |name: &str| {
        let key = ("unit", String::from(name));
        old.get(&key) != new.get(&key)
    };
    let (is_other, is_away) = (differs("preset"), differs("page"));
    let change = |(k, v): (&(&'static str, String), &Now)| {
        let from = match (old.get(k)?, v) {
            (Num(_), _) if is_away && k.1 == "line" => Num(0.0),
            (o, _) => o.clone(),
        };
        let what = match (from, v) {
            (Num(o), Num(n)) if o != *n => Json::Num(((n - o) * 100.0).round() as f64 / 100.0),
            (Word(o), Word(w)) if o != *w => Json::Str(w.clone()),
            _ => return None,
        };
        let told = !is_other || k.0 != "preset";
        told.then(|| ((k.0.into(), k.1.clone()), what))
    };
    new.iter().filter_map(change).collect()
}
