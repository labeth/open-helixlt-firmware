// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The unit's own pages of controls (mixer, keys, sequencer, MIDI source, tempo), drawn and
//! turned like the pages of a sound module.
use super::nav::Page;
use super::App;
use crate::midi::VelocityCurve;
use crate::preset::*;
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_screen::ui::{Item, ModuleUi, Page as UiPage, Param, Scale, Widget};

/// A control: what it looks like, and the value it stands for.
#[derive(Debug)]
pub struct Ctl {
    label: &'static str,
    widget: Widget,
    unit: &'static str,
    /// Smallest, largest, first value and step.
    range: [f32; 4],
    choices: &'static [&'static str],
    tip: &'static str,
    get: fn(&App) -> f32,
    set: fn(&mut App, f32),
}

/// A knob without a unit, to build the others from.
// TRLC-LINKS: REQ-FW-259
const fn knob(label: &'static str, range: [f32; 4], (get, set): Access) -> Ctl {
    Ctl {
        label,
        widget: Widget::Knob,
        unit: "",
        range,
        choices: &[],
        tip: "",
        get,
        set,
    }
}
type Access = (fn(&App) -> f32, fn(&mut App, f32));

impl Ctl {
    // TRLC-LINKS: REQ-FW-259
    const fn unit(self, unit: &'static str) -> Ctl {
        Ctl { unit, ..self }
    }
    // TRLC-LINKS: REQ-FW-259
    const fn tip(self, tip: &'static str) -> Ctl {
        Ctl { tip, ..self }
    }
    // TRLC-LINKS: REQ-FW-259
    const fn switch(self) -> Ctl {
        Ctl {
            widget: Widget::Switch,
            ..self
        }
    }
    // TRLC-LINKS: REQ-FW-259
    const fn menu(self, choices: &'static [&'static str]) -> Ctl {
        Ctl {
            widget: Widget::Menu,
            choices,
            ..self
        }
    }
    // TRLC-LINKS: REQ-FW-259
    fn item(&self, p: usize) -> Item {
        let [min, max, default, step] = self.range;
        let whole = step >= 1.0;
        Item {
            p: p as u8,
            label: self.label.into(),
            widget: self.widget,
            unit: self.unit.into(),
            scale: Scale::Lin,
            choices: (0..)
                .zip(self.choices)
                .map(|(i, c)| (String::from(*c), i as f32))
                .collect(),
            tip: self.tip.into(),
            param: Param {
                min,
                max,
                default,
                step,
                flags: (whole as u32) << 1,
            },
        }
    }
}

const ON_OFF: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

// TRLC-LINKS: REQ-FW-004
fn level(a: &App, part: usize) -> f32 {
    a.preset.mixer[part].level_db
}
// TRLC-LINKS: REQ-FW-004
fn pan(a: &App, part: usize) -> f32 {
    a.preset.mixer[part].pan * 100.0
}
// TRLC-LINKS: REQ-FW-004
const fn level_knob(label: &'static str, access: Access) -> Ctl {
    knob(label, [-60.0, 12.0, 0.0, 0.5], access)
        .unit("dB")
        .tip("Push the knob to mute the part")
}
// TRLC-LINKS: REQ-FW-004
const fn pan_knob(label: &'static str, access: Access) -> Ctl {
    knob(label, [-100.0, 100.0, 0.0, 2.0], access).tip("Left to right")
}

static MIXER: [Ctl; 6] = [
    level_knob("Guitar", (|a| level(a, 0), |a, v| a.set_level(0, v))),
    level_knob("Keys", (|a| level(a, 1), |a, v| a.set_level(1, v))),
    level_knob("Drums", (|a| level(a, 2), |a, v| a.set_level(2, v))),
    pan_knob("Guitar pan", (|a| pan(a, 0), |a, v| a.set_pan(0, v))),
    pan_knob("Keys pan", (|a| pan(a, 1), |a, v| a.set_pan(1, v))),
    pan_knob("Drums pan", (|a| pan(a, 2), |a, v| a.set_pan(2, v))),
];

const TEMPO_KNOB: Ctl = knob(
    "Tempo",
    [30.0, 300.0, 120.0, 1.0],
    (|a| a.tempo(), App::turn_tempo),
)
.unit("BPM")
.tip("FS12 taps the tempo");

static TEMPO: [Ctl; 3] = [
    TEMPO_KNOB,
    knob(
        "Metronome",
        ON_OFF,
        (
            |a| a.time.metronome as u8 as f32,
            |a, v| a.set_metronome(v > 0.5),
        ),
    )
    .switch(),
    knob(
        "Click level",
        [0.0, 100.0, 70.0, 1.0],
        (
            |a| a.settings.metronome_level as f32,
            |a, v| a.set_click_level(v as u8),
        ),
    )
    .unit("%"),
];

static KEYS_PANEL: [Ctl; 3] = [
    knob(
        "Octave",
        [-3.0, 3.0, 0.0, 1.0],
        (
            |a| a.preset.keys.octave as f32,
            |a, v| a.set_octave(v as i8),
        ),
    ),
    knob(
        "Velocity",
        [0.0, 3.0, 0.0, 1.0],
        (
            |a| {
                let all = VelocityCurve::ALL;
                let kind = core::mem::discriminant(&a.preset.keys.velocity);
                let i = all.iter().position(|c| core::mem::discriminant(c) == kind);
                i.unwrap_or(0) as f32
            },
            |a, v| {
                a.preset.keys.velocity = VelocityCurve::ALL[v as usize];
                a.edited();
            },
        ),
    )
    .menu(&["Linear", "Soft", "Hard", "Fixed"])
    .tip("How hard playing becomes loudness"),
    knob(
        "Bend range",
        [1.0, 24.0, 2.0, 1.0],
        (
            |a| a.preset.keys.bend as f32,
            |a, v| {
                a.preset.keys.bend = v as u8;
                a.edited();
            },
        ),
    )
    .unit("st"),
];

static SEQUENCER: [Ctl; 6] = [
    TEMPO_KNOB,
    knob(
        "Swing",
        [0.0, 75.0, 0.0, 1.0],
        (|a| a.preset.drums.swing as f32, |a, v| a.set_swing(v as u8)),
    )
    .unit("%"),
    knob(
        "Pattern",
        [1.0, MAX_PATTERNS as f32, 1.0, 1.0],
        (
            |a| a.seq.pattern as f32 + 1.0,
            |a, v| a.show_pattern(v as u8 - 1),
        ),
    )
    .tip("Push: add this pattern to the order"),
    knob(
        "Steps",
        [1.0, MAX_STEPS as f32, 16.0, 1.0],
        (|a| a.pattern().len as f32, |a, v| a.set_steps(v as u8)),
    )
    .tip("Push: forget the order"),
    knob(
        "Lane",
        [1.0, LANES as f32, 1.0, 1.0],
        (
            |a| a.seq.lane as f32 + 1.0,
            |a, v| {
                a.seq.lane = v as u8 - 1;
                a.changed();
            },
        ),
    ),
    knob(
        "Lane note",
        [0.0, 127.0, 36.0, 1.0],
        (
            |a| a.preset.drums.notes[a.seq.lane as usize] as f32,
            |a, v| a.set_lane_note(v as u8),
        ),
    )
    .tip("The note this lane plays on the drum kit"),
];

static ROUTE: [Ctl; 2] = [
    knob(
        "Guitar plays",
        [0.0, 2.0, 0.0, 1.0],
        (
            |a| a.preset.source.plays.map_or(0.0, |p| p as f32),
            |a, v| a.route_source(v as u8),
        ),
    )
    .menu(&["Nothing", "Keys", "Drums"])
    .tip("The part that plays the notes of the guitar. Needs a MIDI source in the guitar's row."),
    knob(
        "MIDI out",
        [0.0, 16.0, 0.0, 1.0],
        (
            |a| a.preset.source.channel as f32,
            |a, v| a.set_source_channel(v as u8),
        ),
    )
    .menu(&[
        "Off", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
        "16",
    ])
    .tip("Channel on which the notes are sent to DIN and USB"),
];

/// The controls of a page, none for a page that is not one of these.
// TRLC-LINKS: REQ-FW-259
pub fn controls(p: Page) -> &'static [Ctl] {
    match p {
        Page::Mixer => &MIXER,
        Page::Tempo => &TEMPO,
        Page::Keys => &KEYS_PANEL,
        Page::Sequencer => &SEQUENCER,
        Page::Route => &ROUTE,
        _ => &[],
    }
}

/// A page of controls as the screen draws it, with its values.
// TRLC-LINKS: REQ-FW-259
pub fn ui(app: &App, p: Page) -> (ModuleUi, Vec<f32>) {
    let c = controls(p);
    let items = c.iter().enumerate().map(|(i, c)| c.item(i)).collect();
    let ui = ModuleUi {
        name: p.info().title.into(),
        class: 0,
        meters: Vec::new(),
        pages: alloc::vec![UiPage {
            title: String::new(),
            items,
        }],
        color: Some(0x5FD4B4),
        icon: None,
    };
    (ui, c.iter().map(|c| (c.get)(app)).collect())
}

impl App {
    /// Turn control `k` of the page.
    // TRLC-LINKS: REQ-FW-061
    pub fn turn_panel(&mut self, k: usize, d: i32) {
        if let Some(c) = controls(self.nav.page).get(k) {
            self.nav.touched = Some(k);
            let old = (c.get)(self);
            let v = c.item(k).turn(old, d);
            // at the end of its scale a knob does nothing
            if v != old {
                (c.set)(self, v);
            }
            self.changed();
        }
    }

    /// Knob `k` of the page is pushed.
    // TRLC-LINKS: REQ-FW-062
    pub fn push_panel(&mut self, k: usize) {
        match (self.nav.page, k) {
            (Page::Mixer, k) => self.toggle_mute(k as u8 % PARTS as u8),
            (Page::Sequencer, 2) => self.order_pattern(true),
            (Page::Sequencer, 3) => self.order_pattern(false),
            _ => self.flip_panel(k),
        }
    }
    // TRLC-LINKS: REQ-FW-062
    fn flip_panel(&mut self, k: usize) {
        let c = controls(self.nav.page).get(k);
        if let Some(c) = c.filter(|c| c.widget == Widget::Switch) {
            let on = (c.get)(self) > 0.5;
            (c.set)(self, !on as u8 as f32);
        }
    }
}
