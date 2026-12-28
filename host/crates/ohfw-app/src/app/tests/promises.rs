// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The table `promises.json`: every control on every page, and what it promises. A control goes
//! in with the number that the panel sends; what it did is read in the state of the unit and in
//! the messages to the DSPs. A control without a line fails, and so does a line without use.
use super::stage::{changes, stage, state};
use super::words::words;
use super::*;
use crate::controls::{detents, encoder, switch};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use soundpack::json::Json;

/// What a control did or should do: group and name, and the new state or the change.
type Effect = BTreeMap<(String, String), Json>;

const TABLE: &str = include_str!("promises.json");

/// The panel's switches from number 6 on; 0 to 5 are the pushes of the knobs.
const BUTTONS: [&str; 14] = [
    "stick push",
    "switch 7",
    "stick up",
    "stick down",
    "stick left",
    "stick right",
    "HOME",
    "MENU",
    "SAVE",
    "ACTION",
    "BYPASS",
    "PRESET",
    "PAGE left",
    "PAGE right",
];

/// What a player does.
#[derive(Clone, Copy, Debug)]
enum Act {
    /// A short press of a switch.
    Press(u32),
    /// A long one.
    Hold(u32),
    /// An encoder turned by so many of its counts.
    Turn(u32, i32),
    /// Line `n` of a list pushed.
    Line(usize),
    /// The value of line `n` turned one up.
    LineTurned(usize),
}
use Act::*;

/// Every switch and encoder by its name.
// TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
fn controls() -> Vec<(String, Act)> {
    let mut all = Vec::new();
    for k in 0..6 {
        let name = |what: &str| format!("knob {} {what}", k + 1);
        all.push((name("left"), Turn(k, -4)));
        all.push((name("right"), Turn(k, 4)));
        all.push((name("push"), Press(k)));
    }
    all.extend((6..).zip(BUTTONS).map(|(i, n)| (n.into(), Press(i))));
    for n in 0..12 {
        all.push((format!("pad {}", n + 1), Press(20 + n)));
        all.push((format!("FS {}", n + 1), Press(32 + n)));
        all.push((format!("FS {} held", n + 1), Hold(32 + n)));
    }
    all.push(("toe".into(), Press(44)));
    all.push(("encoder 6".into(), Turn(6, 1)));
    all.push(("stick turned left".into(), Turn(7, -1)));
    all.push(("stick turned right".into(), Turn(7, 1)));
    all
}

/// The lines of a list page, each title once.
// TRLC-LINKS: REQ-FW-062
fn lines(u: &Unit) -> Vec<(String, Act)> {
    let mut seen = BTreeSet::new();
    let rows = u.app.rows().into_iter().enumerate();
    let rows = rows.filter(|(_, r)| seen.insert(r.title.clone()));
    let acts = rows.flat_map(|(n, r)| {
        let turned = r.turn.is_some();
        let turned = turned.then(|| (format!("line {} turned", r.title), LineTurned(n)));
        [(format!("line {}", r.title), Line(n))]
            .into_iter()
            .chain(turned)
    });
    acts.collect()
}

// TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
fn act(u: &mut Unit, act: Act) {
    match act {
        Press(i) => u.press(switch(i)),
        Hold(i) => [SwEv::Press, SwEv::Hold, SwEv::Release]
            .into_iter()
            .for_each(|e| u.app.switch(switch(i), e)),
        Turn(i, counts) => u.app.encoder(encoder(i), detents(i, counts, &mut 0)),
        Line(n) => {
            u.app.nav.list = n;
            u.press(switch(6));
        }
        LineTurned(n) => {
            u.app.nav.list = n;
            u.app.encoder(encoder(5), 1);
        }
    }
}

/// What a command to the tuner or the looper asks for.
// TRLC-LINKS: REQ-FW-070, REQ-FW-074
fn command(m: &DspMsg) -> &'static str {
    const LOOPER: [&str; 9] = [
        "record", "overdub", "play", "stop", "undo", "clear", "reverse", "half", "once",
    ];
    match m.operands[1..] {
        [1, 0, _, _] => "tuner off",
        [1, 1, _, _] => "tuner on",
        [n, _] => LOOPER[n as usize - 1],
        _ => "unknown command",
    }
}
/// What a message to a DSP is for.
// TRLC-LINKS: REQ-FW-010
fn meaning(m: &DspMsg) -> String {
    const NAMES: [(u8, &str); 11] = [
        (op::GRAPH_BEGIN, "graph"),
        (op::PARAM_SET, "value"),
        (op::VOLUME, "volume"),
        (op::BYPASS, "bypass"),
        (op::TRANSPORT, "transport"),
        (op::PATTERN_SET, "pattern"),
        (op::CHAIN_SET, "order"),
        (op::SEQ_NOTES, "lanes"),
        (op::CONTROL, "controller"),
        (op::MIDI_ROUTE, "route"),
        (op::ALL_NOTES_OFF, "notes off"),
    ];
    let known = NAMES.iter().find(|(o, _)| *o == m.op);
    known.map_or_else(|| format!("message {:#04x}", m.op), |k| k.1.into())
}
/// What the DSPs were told, each thing once; a new graph has all the others with it.
// TRLC-LINKS: REQ-FW-010
fn heard(sent: &[Vec<DspMsg>; 2]) -> String {
    let all = sent.iter().flatten();
    let all: BTreeSet<String> = all
        .map(|m| match m.op {
            op::COMMAND => command(m).into(),
            _ => meaning(m),
        })
        .collect();
    if all.contains("graph") {
        return "graph".into();
    }
    all.into_iter().collect::<Vec<_>>().join(", ")
}

/// What `a` does on the screen that `u` is on.
// TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
fn effect(u: &mut Unit, a: Act) -> Effect {
    u.wait(10);
    u.app.message = None;
    u.app.take_out();
    if let Line(n) | LineTurned(n) = a {
        u.app.nav.list = n;
    }
    let (old, seen) = (state(&u.app), words(&u.app));
    act(u, a);
    let out = u.app.take_out();
    let sent = u.wait(100);
    let is_drawn = out.redraw || u.app.take_out().redraw;
    assert!(is_drawn || words(&u.app) == seen, "{a:?} is not drawn");
    let mut all = changes((&old, &state(&u.app)));
    let mut add = |group: &str, name: &str, s: String| {
        if !s.is_empty() {
            all.insert((group.into(), name.into()), Json::Str(s));
        }
    };
    add("sound", "gets", heard(&sent));
    let asks: Vec<String> = out.sys.iter().map(|s| format!("{s:?}")).collect();
    add("unit", "asks", asks.join(", "));
    let midi: Vec<String> = out.midi.iter().map(|(_, m)| format!("{m:?}")).collect();
    add("unit", "MIDI", midi.join(", "));
    all
}

/// Whether the words of `line` are those of `name`; `*` is any one word.
// TRLC-LINKS: REQ-FW-062
fn fits(line: &str, name: &str) -> bool {
    let (a, b): (Vec<_>, Vec<_>) = (line.split(' ').collect(), name.split(' ').collect());
    a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| a == b || *a == "*")
}

/// The texts of a list of the table.
// TRLC-LINKS: REQ-FW-062
fn texts<'a>(of: &'a Json, key: &str) -> Vec<&'a str> {
    let all = of.get(key).map_or(&[][..], Json::items);
    all.iter().filter_map(Json::str).collect()
}

/// The effect a line of the table promises.
// TRLC-LINKS: REQ-FW-062
fn promise(line: &Json) -> Effect {
    let groups = line.get("sends").map_or(&[][..], Json::members);
    let of = |(group, values): &(String, Json)| {
        let one = |(name, v): &(String, Json)| ((group.clone(), name.clone()), v.clone());
        values.members().iter().map(one).collect::<Vec<_>>()
    };
    groups.iter().flat_map(of).collect()
}

/// The selected sound is one that a maker has signed whom the unit does not know.
// TRLC-LINKS: REQ-FW-062, REQ-FW-253
fn by_a_maker(u: &mut Unit) {
    let m = fixture::signed(fixture::module(&samples::BOX), 1);
    let file = fixture::file(&m);
    u.files.add(crate::files::Kind::Module, &file);
    u.app.rescan();
    let sel = u.app.nav.sel;
    let sha = soundpack::sha256::sha256(&file);
    let id = &mut u.app.preset.block_mut(sel).unwrap().module.id;
    id.copy_from_slice(&sha[..16]);
    u.wait(1_000);
    u.app.reload();
}

/// The unit in a state that comes from elsewhere.
// TRLC-LINKS: REQ-FW-062
fn given(u: &mut Unit, what: &str) {
    match what {
        "" => {}
        "sounds off" => {
            u.app.library.safe_start = true;
            u.app.reload();
        }
        "drive given" => u.app.drive_mode = true,
        "loop plays" => {
            u.app.report(1, (msg::LOOPER, &[2, 0, 0]));
        }
        "only a backup" => u.app.open(Page::Backup),
        s => given_store(u, s),
    }
    u.wait(10);
}

/// What the unit remembers comes from elsewhere.
// TRLC-LINKS: REQ-FW-062
fn given_store(u: &mut Unit, what: &str) {
    match what {
        "no presets, but a backup" => {
            u.app.names.iter_mut().for_each(String::clear);
            u.app.open(Page::Restore);
        }
        "two makers trusted" => {
            u.app.settings.allow_key([1; 32]);
            u.app.settings.allow_key([2; 32]);
        }
        s => given_box(u, s),
    }
}

/// The selected sound in a state that comes from elsewhere.
// TRLC-LINKS: REQ-FW-062
fn given_box(u: &mut Unit, what: &str) {
    let sel = u.app.nav.sel;
    let id = u.app.sel_block().unwrap().module.id;
    match what {
        "box held back" => {
            let held = u.app.library.get(&id).unwrap().as_held();
            u.app.settings.hold(held);
        }
        "box of a maker" => by_a_maker(u),
        "box of another version" => {
            u.app.preset.block_mut(sel).unwrap().module.id = [9; 16];
        }
        s => panic!("unknown state {s}"),
    }
    u.app.reload();
}

/// The unit on a screen of the table, reached from home as a player does.
// TRLC-LINKS: REQ-FW-062
fn on_screen(screen: &Json) -> Unit {
    let mut u = stage();
    given(
        &mut u,
        screen.get("given").and_then(Json::str).unwrap_or(""),
    );
    for step in texts(screen, "open") {
        let mut all = controls().into_iter().chain(lines(&u));
        let a = all.find(|(name, _)| name == step);
        let a = a.unwrap_or_else(|| panic!("no {step} on {:?}", u.app.nav.page));
        act(&mut u, a.1);
        u.wait(600);
    }
    u
}

/// A line of the table with where it stands.
type Line<'a> = (String, &'a Json);

/// The lines that count for a screen: its own, those of its groups, those of every page.
// TRLC-LINKS: REQ-FW-062
fn lines_for<'a>(table: &'a Json, screen: &'a Json) -> Vec<Line<'a>> {
    let groups = table.get("groups").unwrap();
    let own = [(
        screen.get("screen").and_then(Json::str).unwrap(),
        screen.get("lines"),
    )];
    let like = texts(screen, "like").into_iter().chain(["every page"]);
    let shared = like.map(|g| (g, groups.get(g)));
    let of = |(name, lines): (&str, Option<&'a Json>)| {
        let lines = lines
            .unwrap_or_else(|| panic!("no lines of {name}"))
            .items();
        let named = |l: &'a Json| (format!("{name}: {}", control(l)), l);
        lines.iter().map(named).collect::<Vec<_>>()
    };
    own.into_iter().chain(shared).flat_map(of).collect()
}
// TRLC-LINKS: REQ-FW-062
fn control(line: &Json) -> &str {
    line.get("control").and_then(Json::str).unwrap()
}

/// Every control on one screen against its first line; the lines that were used.
// TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
fn check(name: &str, (screen, all): (&Json, &[Line]), wrong: &mut Vec<String>) -> Vec<String> {
    let mut used = Vec::new();
    let only = texts(screen, "only");
    let is_meant = |name: &str| only.is_empty() || only.iter().any(|o| name.starts_with(o));
    let hands = controls().into_iter().chain(lines(&on_screen(screen)));
    for (hand, a) in hands.filter(|(name, _)| is_meant(name)) {
        let of = |(_, l): &&Line| control(l).split(", ").any(|c| fits(c, &hand));
        let line = all.iter().find(of);
        let did = effect(&mut on_screen(screen), a);
        let promised = line.map(|(_, l)| promise(l));
        if promised.as_ref() != Some(&did) {
            wrong.push(format!("{name}: {hand}: {did:?}, not {promised:?}"));
        }
        used.extend(line.map(|(at, _)| at.clone()));
    }
    used
}

#[test]
// TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062, REQ-FW-312, REQ-FW-313
fn every_control_on_every_page_keeps_its_promise() {
    let table = Json::parse(TABLE).unwrap();
    let screens = table.get("screens").unwrap().items();
    let (mut wrong, mut used) = (Vec::new(), BTreeSet::new());
    let (mut written, mut pages) = (BTreeSet::new(), BTreeSet::new());
    for s in screens {
        let all = lines_for(&table, s);
        written.extend(all.iter().map(|(at, _)| at.clone()));
        let name = s.get("screen").and_then(Json::str).unwrap();
        used.extend(check(name, (s, &all), &mut wrong));
        pages.insert(format!("{:?}", on_screen(s).app.nav.page));
    }
    assert!(
        wrong.is_empty(),
        "{} broken:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    let idle: Vec<_> = written.difference(&used).collect();
    assert!(idle.is_empty(), "lines without use: {idle:?}");
    let away = Page::ALL
        .iter()
        .find(|p| !pages.contains(&format!("{p:?}")));
    assert_eq!(away, None, "a page without lines");
}
