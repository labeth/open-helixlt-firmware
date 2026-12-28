// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The list pages: presets, songs, snapshots, library, settings and the menu.
use super::chain::load_text;
use super::loader::{listed, Job};
use super::nav::{Page, Row};
use super::{App, Sys};
use crate::engine::pins;
use crate::library::Use;
use crate::midi::{ChannelSel, VelocityCurve};
use crate::module::{Body, Item, Refused};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// A page that is not a list.
// TRLC-LINKS: REQ-FW-259
pub fn none(_: &App) -> Vec<Row> {
    Vec::new()
}

/// The menu's pages with their signs and what they are for.
const MENU: [(Page, &str, &str); 13] = [
    (Page::Presets, "preset", "Load another preset"),
    (Page::Songs, "song", "Presets in the order of a song"),
    (Page::Snapshots, "snapshot", "Variations of this preset"),
    (
        Page::Mixer,
        "mixer",
        "Level and pan of guitar, keys and drums",
    ),
    (Page::Keys, "keys", "Octave, velocity and bend of the keys"),
    (Page::Sequencer, "drums", "Drum patterns"),
    (
        Page::Route,
        "guitar",
        "What the guitar plays, and its MIDI channel",
    ),
    (Page::Tempo, "tempo", "Tempo and metronome"),
    (Page::Looper, "looper", "Record and overdub"),
    (
        Page::Library,
        "library",
        "Sounds, impulse responses and models",
    ),
    (Page::Midi, "midi", "Channels, clock and thru"),
    (Page::Settings, "settings", "Pedals, display, backup"),
    (Page::Drive, "usb", "Copy files from a computer"),
];

// TRLC-LINKS: REQ-FW-062, REQ-FW-304, REQ-FW-394
pub fn menu(app: &App) -> Vec<Row> {
    let open = |a: &mut App, n: usize| a.open(MENU[n].0);
    let row = |(n, (p, icon, d)): (usize, &(Page, &'static str, &str))| {
        Row::new(p.info().title, *d).icon(icon).push(open, n)
    };
    let again = Row::new("Try the effects again", "This preset failed with them");
    let again = again.icon("warning").push(|a, _| a.try_again(), 0);
    let again = app.can_try_again().then_some(again);
    let volume = Row::new("Volume", "Of everything the unit gives out")
        .icon("mixer")
        .value(format!("{} dB", app.volume()).replace('-', "\u{2212}"))
        .turn(App::turn_volume, 0);
    let pages = MENU.iter().enumerate().map(row);
    let first = sounds_on(app).into_iter().chain(again).chain([volume]);
    first.chain(pages).collect()
}

/// The way out of a safe start.
// TRLC-LINKS: REQ-FW-304, REQ-FW-412
fn sounds_on(app: &App) -> Option<Row> {
    let on = Row::new(
        "Turn the sounds on",
        "They are off since the start or a stop",
    );
    let on = on.icon("warning").push(|a, _| a.sounds_on(), 0);
    app.library.safe_start.then_some(on)
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-062
pub fn presets(app: &App) -> Vec<Row> {
    let row = |(n, name): (usize, &String)| {
        let name = if name.is_empty() { "Empty" } else { name };
        Row::new(name, "")
            .value(format!("{:03}", n + 1))
            .marked(n == app.preset_index as usize)
            .push(|a, n| a.load_preset(n as u16), n)
    };
    app.names.iter().enumerate().map(row).collect()
}

// TRLC-LINKS: REQ-FW-007, REQ-FW-062
pub fn snapshots(app: &App) -> Vec<Row> {
    let all = app.preset.snapshots.iter().enumerate();
    let row = |(n, s): (usize, &crate::preset::Snapshot)| {
        let tempo = if s.tempo > 0.0 {
            format!("{:.1} BPM", s.tempo)
        } else {
            String::new()
        };
        Row::new(s.name.clone(), tempo)
            .marked(n == app.preset.snapshot as usize)
            .push(|a, n| a.select_snapshot(n as u8), n)
    };
    all.map(row).collect()
}

/// The songs, or the steps of the one that is played.
// TRLC-LINKS: REQ-FW-092, REQ-FW-062
pub fn songs(app: &App) -> Vec<Row> {
    let playing = app.song.and_then(|(s, i)| Some((app.songs.get(s)?, i)));
    let Some((song, at)) = playing else {
        let row = |(n, s): (usize, &crate::preset::Song)| {
            Row::new(s.name.clone(), format!("{} steps", s.steps.len()))
                .value(format!("{:.0} BPM", s.tempo))
                .push(App::start_song, n)
        };
        return app.songs.iter().enumerate().map(row).collect();
    };
    let step = |(n, s): (usize, &crate::preset::SongStep)| {
        let preset = app.names.get(s.preset as usize);
        Row::new(s.label.clone(), preset.cloned().unwrap_or_default())
            .value(format!("{:03}", s.preset + 1))
            .marked(n == at)
            .push(App::song_step, n)
    };
    let mut rows: Vec<Row> = song.steps.iter().enumerate().map(step).collect();
    rows.push(Row::new("Leave the song", "").push(|a, _| a.leave_song(), 0));
    rows
}

// ---------------------------------------------------------------- library

/// Signs of the kinds of files.
const DATA_ICONS: [&str; 3] = ["utility", "mic", "amp"];

/// The sounds that wait for an answer, everything in the library, then the files that cannot be used.
/// After a safe start nothing has been read.
// TRLC-LINKS: REQ-FW-250, REQ-FW-252, REQ-FW-415, REQ-FW-412
pub fn library(app: &App) -> Vec<Row> {
    let items = app.library.items().iter().enumerate();
    let item = |(n, i): (usize, &Item)| {
        let row = Row::new(i.title.clone(), detail(app, i)).push(App::open_item, n);
        match i.module() {
            Some(m) => row.class(m.class as u32).value(load_text(m)),
            None => row.icon(DATA_ICONS[i.file.kind as usize]),
        }
    };
    let bad = |(file, why): &(String, Refused)| Row::new(file.clone(), why.text()).icon("warning");
    let refused = app.library.refused().iter().map(bad);
    let first = sounds_on(app).into_iter().chain(super::trust::waiting(app));
    first.chain(items.map(item)).chain(refused).collect()
}

/// What the library says about an item: a problem first.
// TRLC-LINKS: REQ-FW-250, REQ-FW-256, REQ-FW-267, REQ-FW-307
fn detail(app: &App, i: &Item) -> String {
    match &i.body {
        Body::Module(m) => match app.library.usable(&i.id, &app.settings) {
            Use::Ready => m.class_text(),
            why => why.text().into(),
        },
        Body::Ir(ir) => format!("{}, {}", i.file.kind.title(), ir.length(u32::MAX)),
        Body::Model => i.file.kind.title().into(),
    }
}

/// The size of a file; one that is begun counts whole.
// TRLC-LINKS: REQ-FW-250
pub fn kilobytes(bytes: u32) -> String {
    format!("{} KB", bytes.div_ceil(1024))
}

/// One item: what it is, who uses it, and what can be done with it.
// TRLC-LINKS: REQ-FW-250, REQ-FW-253, REQ-FW-254, REQ-FW-415
pub fn item(app: &App) -> Vec<Row> {
    let looked_at = app.nav.item.as_ref();
    let Some((i, used)) = looked_at.and_then(|(id, u)| Some((app.library.get(id)?, u))) else {
        return Vec::new();
    };
    let size = kilobytes(i.file.size);
    let mut rows = alloc::vec![Row::new(i.title.clone(), detail(app, i)).value(size)];
    rows.extend(i.module().map(|m| Row::new("Signature", m.signer.text())));
    let use_ = match used.len() {
        0 => "No preset".into(),
        _ => listed(used),
    };
    rows.push(Row::new("Used by", use_));
    if app.library.standing(&i.id, &app.settings).asks() {
        rows.push(Row::new("Allow this sound", "").push(App::ask_about, app.number(&i.id)));
    }
    rows.push(Row::new("Delete", "").push(|a, _| a.open(Page::Confirm), 0));
    rows
}

// TRLC-LINKS: REQ-FW-254
pub fn confirm(app: &App) -> Vec<Row> {
    let used = app.nav.item.as_ref().map_or(0, |(_, u)| u.len());
    let what = match used {
        0 => String::from("No preset uses it"),
        1 => String::from("1 preset will miss it"),
        n => format!("{n} presets will miss it"),
    };
    alloc::vec![
        Row::new("Keep it", "").push(|a, _| a.back(), 0),
        Row::new("Delete it", what).push(App::delete_looked_at, 0),
    ]
}

/// Whether to do what cannot be taken back; the first line is the way out.
// TRLC-LINKS: REQ-FW-312
fn sure((title, detail): (&str, &str), f: fn(&mut App, usize)) -> Vec<Row> {
    alloc::vec![
        Row::new("Keep everything", "").push(|a, _| a.back(), 0),
        Row::new(title, detail).push(f, 0),
    ]
}
// TRLC-LINKS: REQ-FW-312, REQ-FW-363
pub fn restore(app: &App) -> Vec<Row> {
    if app.names.iter().any(|n| !n.is_empty()) {
        let text = (
            "Restore it",
            "The backup replaces all presets; changes that are not saved are lost",
        );
        return sure(text, |a, _| {
            a.back();
            a.copy_store(true);
        });
    }
    let put_back = |a: &mut App, _| {
        a.open(Page::Home);
        a.copy_store(true);
    };
    let start_new = |a: &mut App, _| {
        a.open(Page::Home);
        a.start_new();
    };
    alloc::vec![
        Row::new("Restore it", "The unit has no presets, but a backup").push(put_back, 0),
        Row::new("Start as a new unit", "The backup stays").push(start_new, 0),
    ]
}
/// Asked only when the new backup would have less in it than the one that it replaces.
// TRLC-LINKS: REQ-FW-364
pub fn backup(app: &App) -> Vec<Row> {
    let (here, backup) = app.presets();
    let there = backup.unwrap_or_default();
    let detail = format!("Presets on the unit: {here}. In the backup that it replaces: {there}");
    sure(("Write it anyway", &detail), |a, _| {
        a.back();
        a.copy_store(false);
    })
}
// TRLC-LINKS: REQ-FW-312
pub fn reset(_: &App) -> Vec<Row> {
    let text = ("Delete them", "All presets, songs and settings");
    sure(text, |a, _| {
        a.back();
        a.factory_reset();
    })
}

impl App {
    // TRLC-LINKS: REQ-FW-254
    fn open_item(&mut self, n: usize) {
        if let Some(id) = self.item(n).map(|i| i.id) {
            let used = self.presets_using(&id);
            self.nav.item = Some((id, used));
            self.open(Page::Item);
        }
    }
    // TRLC-LINKS: REQ-FW-254
    fn delete_looked_at(&mut self, _: usize) {
        if let Some((id, _)) = self.nav.item.take() {
            self.loader.jobs.push_back(Job::Delete(id));
        }
    }
}

// ---------------------------------------------------------------- settings

/// A line of the settings whose value a push or a knob changes.
// TRLC-LINKS: REQ-FW-061, REQ-FW-062
fn setting((title, detail): (&str, &str), value: String, f: fn(&mut App, (usize, i32))) -> Row {
    Row::new(title, detail).value(value).turn(f, 0).steps()
}

// TRLC-LINKS: REQ-FW-093, REQ-FW-062, REQ-FW-418
pub fn settings(app: &App) -> Vec<Row> {
    let s = &app.settings;
    let sys = |title: &str, detail: &str, push: fn(&mut App, usize)| {
        Row::new(title, detail).push(push, 0)
    };
    let makers = format!("{}", s.keys.len());
    let mut rows = alloc::vec![
        setting(
            ("Velocity curve", "For new notes from MIDI"),
            s.velocity.name().into(),
            turn_velocity,
        ),
        setting(
            ("Display brightness", ""),
            format!("{} %", s.brightness),
            turn_brightness,
        ),
        sys(
            "Pedals",
            "Find them; what is in the EXT AMP jack",
            |a, _| { a.open(Page::Pedals) }
        ),
        level(s.is_full && !app.engine.is_full_level_locked()),
        sys("Trusted makers", "Their sounds play at once", |a, _| {
            a.open(Page::Makers)
        })
        .value(makers),
        sys("Back up", "Copy all presets to the second store", |a, _| {
            if a.is_backup_better() {
                a.open(Page::Backup);
            } else {
                a.copy_store(false);
            }
        }),
        sys("Restore the backup", "Replaces all presets", |a, _| {
            a.open(Page::Restore)
        }),
        sys(
            "Reset",
            "Deletes all presets, songs and settings; the library stays",
            |a, _| a.open(Page::Reset),
        ),
    ];
    rows.splice(2..2, off(app));
    rows
}

/// The level of the outputs. It goes up only after a question.
// TRLC-LINKS: REQ-FW-396
fn level(is_full: bool) -> Row {
    let row = Row::new(
        "Output level",
        "42 dB lower until the converters are measured",
    );
    match is_full {
        true => row.value("Full").push(|a, _| a.set_full(false), 0),
        false => row.value("Low").push(|a, _| a.ask_full(), 0),
    }
}

// TRLC-LINKS: REQ-FW-396
pub fn full_level(_: &App) -> Vec<Row> {
    let text = (
        "Full level",
        "42 dB louder: only when the outputs are measured",
    );
    sure(text, |a, _| {
        a.back();
        a.set_full(true);
    })
}

/// The outputs that are off on every unit so far: the player would look for the fault elsewhere.
// TRLC-LINKS: REQ-FW-346
fn off(app: &App) -> impl Iterator<Item = Row> {
    let row = |name| Row::new(name, "Not yet measured on a real unit").value("Off");
    pins::off(app.engine.pins()).map(row)
}

// TRLC-LINKS: REQ-FW-093
fn turn_velocity(a: &mut App, (_, d): (usize, i32)) {
    let all = VelocityCurve::ALL;
    let at = all.iter().position(|c| *c == a.settings.velocity);
    let at = at.unwrap_or(0) as i32 + d;
    a.settings.velocity = all[at.rem_euclid(all.len() as i32) as usize];
    a.save_settings();
}

// TRLC-LINKS: REQ-FW-093, REQ-FW-067
fn turn_brightness(a: &mut App, (_, d): (usize, i32)) {
    // 10 to 100 %, and round again
    let b = a.settings.brightness as i32 / 10 - 1 + d;
    a.settings.brightness = (b.rem_euclid(10) as u8 + 1) * 10;
    a.out.sys.push(Sys::Brightness(a.settings.brightness));
    a.save_settings();
}

const CHANNELS: [(&str, &str); 3] = [
    ("Control channel", "Program changes and controllers"),
    ("Keys channel", "Plays the keys"),
    ("Drum channel", "Plays the drums"),
];
const SWITCHES: [(&str, &str); 6] = [
    ("Program change in", "Loads presets"),
    ("Clock in", "Follow the tempo of MIDI clock"),
    ("Clock out", "Send MIDI clock, start and stop"),
    ("DIN thru", "DIN in to DIN out"),
    ("DIN to USB", "DIN in to the computer"),
    ("USB to DIN", "From the computer to DIN out"),
];

// TRLC-LINKS: REQ-FW-078, REQ-FW-079, REQ-FW-098
fn channel(a: &mut App, n: usize) -> &mut ChannelSel {
    let r = &mut a.settings.routing;
    [
        &mut r.control_channel,
        &mut r.keys_channel,
        &mut r.drum_channel,
    ][n]
}
// TRLC-LINKS: REQ-FW-077, REQ-FW-078
fn switches(a: &App) -> [bool; 6] {
    let r = &a.settings.routing;
    [
        r.pc_receive,
        r.clock_receive,
        r.clock_send,
        r.din_thru,
        r.din_to_usb,
        r.usb_to_din,
    ]
}
// TRLC-LINKS: REQ-FW-077, REQ-FW-078
fn flip(a: &mut App, (n, _): (usize, i32)) {
    let r = &mut a.settings.routing;
    let s = [
        &mut r.pc_receive,
        &mut r.clock_receive,
        &mut r.clock_send,
        &mut r.din_thru,
        &mut r.din_to_usb,
        &mut r.usb_to_din,
    ];
    if let Some(s) = s.into_iter().nth(n) {
        *s = !*s;
    }
    a.save_settings();
}
/// Step a channel through all, 1 to 16.
// TRLC-LINKS: REQ-FW-078
fn turn_channel(a: &mut App, (n, d): (usize, i32)) {
    let c = channel(a, n);
    let at = match *c {
        ChannelSel::Omni => 0,
        ChannelSel::Ch(c) => c as i32 + 1,
    };
    *c = match (at + d).rem_euclid(17) {
        0 => ChannelSel::Omni,
        c => ChannelSel::Ch(c as u8 - 1),
    };
    a.save_settings();
}

// TRLC-LINKS: REQ-FW-077, REQ-FW-078, REQ-FW-062
pub fn midi(app: &App) -> Vec<Row> {
    let r = &app.settings.routing;
    let channels = [r.control_channel, r.keys_channel, r.drum_channel];
    let channel = |(n, c): (usize, &ChannelSel)| {
        let value = match c {
            ChannelSel::Omni => "All".into(),
            ChannelSel::Ch(c) => format!("{}", c + 1),
        };
        let row = Row::new(CHANNELS[n].0, CHANNELS[n].1).value(value);
        row.turn(turn_channel, n).steps()
    };
    let on = switches(app);
    let switch = |(n, (t, d)): (usize, &(&str, &str))| {
        let row = Row::new(*t, *d).value(if on[n] { "On" } else { "Off" });
        row.turn(flip, n).steps()
    };
    let channels = channels.iter().enumerate().map(channel);
    channels
        .chain(SWITCHES.iter().enumerate().map(switch))
        .collect()
}
