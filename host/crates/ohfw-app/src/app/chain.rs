// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The sounds of the preset: select, add, replace, move and remove them, turn their controls,
//! choose their data and presets, and assign them to footswitches and pedals.
use super::loader::Job;
use super::nav::{Page, Row};
use super::App;
use crate::engine::place::share;
use crate::engine::plan::second_run;
use crate::files::{Files, Kind};
use crate::library::{Open, Use};
use crate::module::{Item, Module, Size};
use crate::preset::*;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
use ohfw_screen::ui::{Item as Control, ModuleUi, Param, Widget};
use soundpack::json::Json;
use soundpack::limits::SETTINGS_MOST;

/// Class numbers (contract §3) of the instruments.
const SYNTH: u32 = 10;
const KEYBOARD: u32 = 11;
const DRUM_KIT: u32 = 12;
const SOURCE: u32 = 14;
/// All classes.
const CLASSES: u32 = 14;

/// A preset of a sound module: its name and the values it sets.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundPreset {
    pub name: String,
    pub values: Vec<(u8, f32)>,
}

/// Whether a module of this class can be at `at`: the first place of keys and drums is their
/// instrument's, all others are for effects.
// TRLC-LINKS: REQ-FW-255
pub fn fits((part, i): At, class: u32) -> bool {
    let instrument = matches!(class, SYNTH | KEYBOARD | DRUM_KIT);
    match (part, i) {
        (GUITAR, _) => !instrument,
        (KEYS, 0) => matches!(class, SYNTH | KEYBOARD),
        (_, 0) => class == DRUM_KIT,
        _ => !instrument && class != SOURCE,
    }
}

/// More ready-made settings than a sound can have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TooMany;

/// Presets of a module from its `PRES` chunk, in terms of the controls of `ui`.
// TRLC-LINKS: REQ-FW-272
pub fn read_presets(
    json: &str,
    (ui, params): (&ModuleUi, &[Param]),
) -> Result<Vec<SoundPreset>, TooMany> {
    let controls = || ui.pages.iter().flat_map(|p| &p.items);
    let value = |(label, v): &(String, Json)| {
        let c = controls().find(|c| c.label == *label)?;
        let v = params.get(c.p as usize)?.clamp(v.num()? as f32);
        Some((c.p, v))
    };
    let one = |p: &Json| {
        let values = p.get("params").map_or(&[][..], Json::members);
        Some(SoundPreset {
            name: name(p.get("name")?.str()?),
            values: values.iter().filter_map(value).collect(),
        })
    };
    let j = Json::parse(json).unwrap_or(Json::Null);
    let list = j.get("presets").map_or(&[][..], Json::items);
    if list.len() > SETTINGS_MOST as usize {
        return Err(TooMany);
    }
    Ok(list.iter().filter_map(one).collect())
}

/// What a module takes of the unit: a processor, both, or a part of one's time.
// TRLC-LINKS: REQ-FW-267, REQ-FW-271, REQ-FW-275
pub fn load_text(m: &Module) -> String {
    match (m.size, m.cycles) {
        (Size::Unit, _) => "Whole unit".into(),
        (Size::Large, _) => "Own processor".into(),
        (Size::Normal, 0) => "Load unknown".into(),
        (Size::Normal, c) => match share(c) {
            s @ 0..100 => format!("{}.{} %", s / 10, s % 10),
            s => format!("{} %", (s + 5) / 10),
        },
    }
}

/// The value of a control after its knob is pushed; `None`: as it was.
// TRLC-LINKS: REQ-FW-062
fn pushed(c: &Control, v: f32) -> Option<f32> {
    let Param { min, max, .. } = c.param;
    match c.widget {
        Widget::Switch => Some(if c.is_on(v) { min } else { max }),
        _ => {
            let next = (c.choice(v) + 1) % c.choices.len().max(1);
            c.choices.get(next).map(|c| c.1)
        }
    }
}

/// What a sound with one input does to a stereo signal, and how to keep it.
pub const MONO_NOTE: &str = "Mixes stereo to mono. A stereo effect stays stereo after it.";

impl App {
    // TRLC-LINKS: REQ-FW-061
    pub fn sel_block(&self) -> Option<&Block> {
        self.preset.block(self.nav.sel)
    }
    /// The open module of a block; `None` when it cannot play.
    // TRLC-LINKS: REQ-FW-255
    pub fn open_at(&self, at: At) -> Option<&Open> {
        self.shelf.get(&self.preset.block(at)?.module.id)
    }
    // TRLC-LINKS: REQ-FW-256
    pub fn use_at(&self, at: At) -> Use {
        let id = self.preset.block(at).map(|b| b.module.id);
        id.map_or(Use::Missing, |id| self.use_in(&self.preset, &id))
    }
    /// Whether a sound gets a stereo signal mixed to one channel.
    // TRLC-LINKS: REQ-FW-291
    pub fn is_mixed(&self, at: At) -> bool {
        let nodes = self.engine.now.route.nodes(at);
        nodes.is_some_and(|n| n.is_mixed)
    }
    /// Keep both sides of a stereo signal in the selected sound, or mix them again. When it
    /// does not fit, the preset goes on as it was.
    // TRLC-LINKS: REQ-FW-299, REQ-FW-263
    fn toggle_stereo(&mut self, _: usize) {
        if let Some(b) = self.preset.block_mut(self.nav.sel) {
            b.stereo = !b.stereo;
            self.edited();
            self.reload();
        }
    }
    /// Control `k` (0..5) of the shown page of the selected block.
    // TRLC-LINKS: REQ-FW-061
    fn control(&self, k: usize) -> Option<Control> {
        let ui = &self.open_at(self.nav.sel)?.ui;
        let page = self.nav.page_no.min(ui.pages.len().checked_sub(1)?);
        ui.pages[page].items.get(k).cloned()
    }

    /// Select another block of the part, or the free place after the last one.
    // TRLC-LINKS: REQ-FW-062
    pub fn move_sel(&mut self, d: i32) {
        let (part, i) = self.nav.sel;
        let n = self.preset.parts[part as usize].len();
        let last = n.min(MAX_BLOCKS[part as usize] - 1) as i32;
        self.select((part, (i as i32 + d).clamp(0, last) as u8));
    }
    /// Select the same place in another part.
    // TRLC-LINKS: REQ-FW-062
    pub fn move_part(&mut self, d: i32) {
        let (part, i) = self.nav.sel;
        let part = (part as i32 + d).clamp(0, PARTS as i32 - 1) as usize;
        let i = (i as usize).min(self.preset.parts[part].len());
        self.select((part as u8, i as u8));
    }
    // TRLC-LINKS: REQ-FW-062
    pub fn select(&mut self, at: At) {
        if at != self.nav.sel {
            self.nav.sel = at;
            self.nav.page_no = 0;
            self.nav.touched = None;
        }
        self.changed();
    }

    /// Turn control `k` of the selected block.
    // TRLC-LINKS: REQ-FW-061
    pub fn turn_control(&mut self, k: usize, d: i32) {
        let Some(c) = self.control(k) else { return };
        self.nav.touched = Some(k);
        if c.widget == Widget::Data {
            return self.next_item(&c, d);
        }
        let old = self.preset.value(self.nav.sel, c.p);
        let v = c.turn(old, d);
        // at the end of its scale a knob does nothing
        if v != old {
            self.set_param(self.nav.sel, c.p, v);
        }
        self.changed();
    }

    /// Knob `k` is pushed: switches flip, buttons are held, lists go on, and a data control opens
    /// its list, or loads the item that was turned to.
    // TRLC-LINKS: REQ-FW-062, REQ-FW-061, REQ-FW-306
    pub fn push_control(&mut self, k: usize) {
        let Some(c) = self.control(k) else { return };
        self.nav.touched = Some(k);
        let (at, p) = (self.nav.sel, c.p);
        match c.widget {
            Widget::Data => self.push_data(&c),
            Widget::Button => {
                self.nav.held[k] = Some((at, p, c.param.min));
                self.hold_button((at, p), c.param.max);
            }
            _ => {
                let v = pushed(&c, self.preset.value(at, p));
                v.into_iter().for_each(|v| self.set_param(at, p, v));
            }
        }
        self.changed();
    }
    /// Knob `k` is let go: the button it held is off again, whatever is on the screen by now.
    // TRLC-LINKS: REQ-FW-062
    pub fn release_control(&mut self, k: usize) {
        if let Some((at, p, off)) = self.nav.held[k].take() {
            self.hold_button((at, p), off);
        }
    }
    /// The panel has started, perhaps again: whether its knobs are still pushed is not known, and a
    /// message that one was let go may be lost.
    // TRLC-LINKS: REQ-FW-062, REQ-FW-356
    pub fn panel_started(&mut self) {
        (0..self.nav.held.len()).for_each(|k| self.release_control(k));
    }
    /// A button is on only while it is held: the preset and its snapshots do not learn of it.
    // TRLC-LINKS: REQ-FW-062, REQ-FW-090
    fn hold_button(&mut self, (at, param): (At, u8), v: f32) {
        self.engine.move_param(at, (param, v));
        self.changed();
    }
    /// The values of a sound as its page shows them: a button that is held is on.
    // TRLC-LINKS: REQ-FW-062, REQ-FW-455
    pub fn shown_values(&self, at: At) -> Vec<f32> {
        let mut values = self.preset.values(at);
        let params = self.open_at(at).map_or(&[][..], |o| &o.params);
        let held = self.nav.held.iter().flatten().filter(|h| h.0 == at);
        for k in held.map(|h| h.1 as usize) {
            if let (Some(v), Some(p)) = (values.get_mut(k), params.get(k)) {
                *v = p.max;
            }
        }
        values
    }

    // TRLC-LINKS: REQ-FW-062, REQ-FW-306
    fn push_data(&mut self, c: &Control) {
        if self.is_turning() {
            return self.reload();
        }
        self.nav.param = c.p;
        self.open(Page::Items);
    }

    /// Set a control and let it be heard.
    // TRLC-LINKS: REQ-FW-061, REQ-FW-007
    pub fn set_param(&mut self, at: At, param: u8, v: f32) {
        if !self.preset.set_value(at, param, v) {
            self.toast("Snapshots are full: changed in all of them");
        }
        self.engine.set_param(&self.preset, at, param);
        self.edited();
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-062
    pub fn toggle_block(&mut self, at: At) {
        if self.preset.block(at).is_some() {
            let on = !self.is_heard(at);
            self.preset.set_on(at, on);
            self.turn(at, on);
            self.edited();
        }
    }

    /// Whether a block is on and has not been bypassed because it made trouble.
    // TRLC-LINKS: REQ-FW-257, REQ-FW-332
    pub fn is_heard(&self, at: At) -> bool {
        self.preset.is_on(at) && !self.readings.faults.contains(&at)
    }

    /// Turn a block on or off in the DSPs. One that made trouble gets another chance: the engine
    /// resets a bypassed sound when it plays again.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-332
    pub(super) fn turn(&mut self, at: At, on: bool) {
        if on {
            self.readings.faults.retain(|f| *f != at);
        }
        self.engine.set_on(at, on);
    }

    // ------------------------------------------------------------ data items

    /// The kind of item that parameter `param` of the selected block takes.
    // TRLC-LINKS: REQ-FW-261
    fn data_kind(&self, param: u8) -> Option<Kind> {
        let open = self.open_at(self.nav.sel)?;
        open.params
            .get(param as usize)?
            .data_kind()
            .and_then(Kind::from_code)
    }

    /// The library's items for parameter `param`, in the order of the list.
    // TRLC-LINKS: REQ-FW-261
    fn data_items(&self, param: u8) -> Vec<&Item> {
        let kind = self.data_kind(param);
        kind.map_or(Vec::new(), |k| self.library.of(k).collect())
    }

    /// Turn a data control: the next item of its kind.
    // TRLC-LINKS: REQ-FW-261
    fn next_item(&mut self, c: &Control, d: i32) {
        let list: Vec<ItemId> = self.data_items(c.p).iter().map(|i| i.id).collect();
        if list.is_empty() {
            return self.toast("Nothing of this kind in the library");
        }
        let cur = self.sel_block().and_then(|b| b.item(c.p)).map(|i| i.item);
        let at = list.iter().position(|i| Some(*i) == cur);
        let next = match at {
            Some(i) => (i as i32 + d).clamp(0, list.len() as i32 - 1) as usize,
            None => 0,
        };
        self.nav.param = c.p;
        if self.set_item(next) {
            self.reload_at_rest();
        }
    }

    /// Item `n` of the list for the chosen parameter is pushed.
    // TRLC-LINKS: REQ-FW-261
    fn choose_item(&mut self, n: usize) {
        if self.set_item(n) {
            self.reload();
        }
    }

    /// Give the selected block item `n` of the list for the chosen parameter.
    // TRLC-LINKS: REQ-FW-261
    fn set_item(&mut self, n: usize) -> bool {
        let param = self.nav.param;
        let item = self.data_items(param).get(n).map(|i| Data {
            param,
            item: i.id,
            name: name(&i.title),
        });
        let (Some(item), Some(b)) = (item, self.preset.block_mut(self.nav.sel)) else {
            return false;
        };
        b.data.retain(|d| d.param != param);
        b.data.push(item);
        self.edited();
        true
    }

    // ------------------------------------------------------------ adding and moving

    /// Open the list of sounds for the place after the selected one, or the free place.
    // TRLC-LINKS: REQ-FW-062
    pub fn add_sound(&mut self) {
        let from = self.nav.sel;
        if self.sel_block().is_some() {
            self.nav.sel.1 += 1;
        }
        self.open_picker(0);
        self.nav.picks_from = from;
    }
    // TRLC-LINKS: REQ-FW-062
    fn open_picker(&mut self, replace: usize) {
        self.nav.replace = replace != 0;
        self.nav.class = 0;
        self.open(Page::Picker);
        self.nav.picks_from = self.nav.sel;
    }
    /// The classes with sounds for the selected place; 0 stands for all.
    // TRLC-LINKS: REQ-FW-062
    pub fn classes(&self) -> Vec<u32> {
        let some = |c: &u32| *c == 0 || self.offered(*c).next().is_some();
        (0..=CLASSES).filter(some).collect()
    }
    /// Show the next class that fits the place.
    // TRLC-LINKS: REQ-FW-062
    pub fn turn_class(&mut self, d: i32) {
        let classes = self.classes();
        let at = classes.iter().position(|c| *c == self.nav.class);
        let at = at.unwrap_or(0) as i32 + d;
        self.nav.class = classes[at.rem_euclid(classes.len() as i32) as usize];
        self.nav.list = 0;
        self.changed();
    }
    /// Jump to the next sound (or the previous one) that starts with another letter.
    // TRLC-LINKS: REQ-FW-062
    pub fn turn_letter(&mut self, d: i32) {
        let rows = self.rows();
        let first = |i: usize| rows[i].title.bytes().next().map(|b| b.to_ascii_lowercase());
        let here = self.nav.list;
        let to = if d > 0 {
            (here..rows.len()).find(|i| first(*i) != first(here))
        } else {
            let before = (0..here).rev().find(|i| first(*i) != first(here));
            before.map(|b| (0..=b).find(|i| first(*i) == first(b)).unwrap_or(b))
        };
        self.nav.list = to.unwrap_or(here);
        self.changed();
    }

    /// Modules of a class (0: all) for the selected place: number in the library, item, module.
    // TRLC-LINKS: REQ-FW-062, REQ-FW-255
    fn offered(&self, class: u32) -> impl Iterator<Item = (usize, &Item, &Module)> {
        let at = self.nav.sel;
        let all = self.library.items().iter().enumerate();
        let modules = all.filter_map(|(n, i)| Some((n, i, i.module()?)));
        modules.filter(move |(_, _, m)| {
            let c = m.class as u32;
            fits(at, c) && (class == 0 || class == c)
        })
    }

    /// Put item `n` of the library at the selected place.
    // TRLC-LINKS: REQ-FW-255, REQ-FW-253, REQ-FW-415
    pub fn pick(&mut self, n: usize) {
        let Some(id) = self.item(n).map(|i| i.id) else {
            return;
        };
        match self.library.usable(&id, &self.settings) {
            Use::Ready => {}
            why if why.asks() => return self.ask((vec![id], true)),
            why => return self.toast(why.text()),
        }
        self.loader.jobs.push_back(Job::Place {
            id,
            at: self.nav.sel,
            replace: self.nav.replace,
        });
        self.nav.open(Page::Home);
    }

    // TRLC-LINKS: REQ-FW-274
    fn move_block(&mut self, right: usize) {
        let (p, i) = self.nav.sel;
        let first = (p, i + right as u8 - 1);
        if self.preset.swap(first) {
            self.nav.sel = (p, i + 2 * right as u8 - 1);
            self.edited();
            self.reload();
        }
        self.nav.open(Page::Home);
    }

    // TRLC-LINKS: REQ-FW-274
    pub fn remove_block(&mut self, _: usize) {
        if self.preset.remove(self.nav.sel) {
            self.nav.page_no = 0;
            self.edited();
            self.reload();
        }
        self.nav.open(Page::Home);
    }

    /// Take the version of the library in the place of one that is missing.
    // TRLC-LINKS: REQ-FW-256
    fn take_replacement(&mut self, n: usize) {
        self.nav.replace = true;
        self.pick(n);
    }

    // ------------------------------------------------------------ footswitches, pedals, presets

    /// Give a new effect the first footswitch that has no function.
    // TRLC-LINKS: REQ-FW-060
    pub fn assign_free(&mut self, at: At) {
        if at.0 != GUITAR && at.1 == 0 {
            return;
        }
        let free = |s: &&usize| self.preset.fs[**s] == FsFunc::None;
        let given = self.preset.fs.contains(&FsFunc::Block(at));
        if let (Some(s), false) = (FS_SLOTS.iter().find(free), given) {
            self.preset.fs[*s] = FsFunc::Block(at);
        }
    }
    /// Footswitch `n` turns the selected block on and off, or no longer does.
    // TRLC-LINKS: REQ-FW-060
    fn assign_fs(&mut self, n: usize) {
        let f = FsFunc::Block(self.nav.sel);
        let old = self.preset.fs[n];
        self.preset.fs[n] = if old == f { FsFunc::None } else { f };
        self.edited();
    }
    /// Pedal `n` moves the control that was touched last.
    // TRLC-LINKS: REQ-FW-065
    fn assign_pedal(&mut self, n: usize) {
        let target = PedalTarget::Param(self.nav.sel, self.nav.param);
        let new = Pedal {
            target,
            ..Pedal::NONE
        };
        let old = core::mem::replace(&mut self.preset.pedals[n], new);
        // what the pedal moved goes back to the value of the preset
        match old.target {
            PedalTarget::Param(at, param) => self.engine.set_param(&self.preset, at, param),
            PedalTarget::Level(part) => self.send_strip(part),
            _ => {}
        }
        self.apply_pedal(n);
        self.edited();
        self.toast(&format!("Pedal {} set", n + 1));
    }

    /// Open the actions of the selected block.
    // TRLC-LINKS: REQ-FW-062
    pub fn open_actions(&mut self) {
        if self.sel_block().is_none() {
            return self.add_sound();
        }
        let touched = self.nav.touched.and_then(|k| self.control(k));
        self.nav.param = touched.map_or(u8::MAX, |c| c.p);
        self.open(Page::Actions);
    }

    /// Read the presets that the selected block's module brings along.
    // TRLC-LINKS: REQ-FW-272
    fn open_sound_presets(&mut self, _: usize) {
        if let Some(id) = self.sel_block().map(|b| b.module.id) {
            self.loader.jobs.push_back(Job::Presets(id));
        }
        self.nav.presets.clear();
        self.open(Page::SoundPresets);
    }
    // TRLC-LINKS: REQ-FW-272, REQ-FW-411
    pub fn read_sound_presets(&mut self, id: &ItemId, files: &mut impl Files) {
        let Some(open) = self.shelf.get(id) else {
            return;
        };
        let span = open.module.presets;
        let mut b = vec![0; span.len as usize];
        if files.read(&open.item.file, span.at, &mut b).is_ok() {
            let text = core::str::from_utf8(&b).unwrap_or("");
            match read_presets(text, (&open.ui, &open.params)) {
                Ok(all) => self.nav.presets = all,
                Err(TooMany) => return self.toast("The sound has too many ready-made settings"),
            }
        }
        self.changed();
    }
    // TRLC-LINKS: REQ-FW-272
    fn use_sound_preset(&mut self, n: usize) {
        let Some(p) = self.nav.presets.get(n).cloned() else {
            return;
        };
        for (k, v) in p.values {
            self.set_param(self.nav.sel, k, v);
        }
        self.toast(&p.name);
        self.nav.open(Page::Edit);
    }
}

// ---------------------------------------------------------------- the lists

/// What can be done with the selected sound.
// TRLC-LINKS: REQ-FW-062, REQ-FW-256
pub fn actions(app: &App) -> Vec<Row> {
    let Some(b) = app.sel_block() else {
        return Vec::new();
    };
    let (p, i) = app.nav.sel;
    let mut rows = trouble(app, b);
    rows.push(Row::new("Add a sound after it", "").push(|a, _| a.add_sound(), 0));
    rows.push(Row::new("Replace it", "").push(App::open_picker, 1));
    if app
        .open_at(app.nav.sel)
        .is_some_and(|o| o.module.presets.len > 0)
    {
        rows.push(Row::new("Ready-made settings", "").push(App::open_sound_presets, 0));
    }
    rows.extend(input_row(app, b));
    rows.push(Row::new("Footswitch", "").push(|a, _| a.open(Page::Assign), 0));
    rows.extend(pedal_rows(app));
    // the first place of keys and drums is the instrument's
    let first = (p != GUITAR) as u8;
    if i > first {
        rows.push(Row::new("Move left", "").push(App::move_block, 0));
    }
    if i >= first && app.preset.block((p, i + 1)).is_some() {
        rows.push(Row::new("Move right", "").push(App::move_block, 1));
    }
    rows.push(Row::new("Remove", "").push(App::remove_block, 0));
    rows
}

/// What the sound does with a stereo signal, where that is not plain: the choice between one run
/// on the mean of both sides and one for each side, with what the second run takes, or the advice.
// TRLC-LINKS: REQ-FW-299, REQ-FW-291
fn input_row(app: &App, b: &Block) -> Option<Row> {
    let nodes = app.engine.now.route.nodes(app.nav.sel)?;
    if !nodes.has_choice {
        return nodes.is_mixed.then(|| Row::new("Mono input", MONO_NOTE));
    }
    let open = app.open_at(app.nav.sel)?;
    let percent = (share(second_run(open, b, &app.library)) + 5) / 10;
    let (title, note) = match b.stereo {
        true => (
            "Input: Stereo (runs twice)",
            format!("Mono: {percent} % less of a processor"),
        ),
        false => (
            "Input: Mono",
            format!("Stereo (runs twice): {percent} % more of a processor"),
        ),
    };
    Some(Row::new(title, note).push(App::toggle_stereo, 0))
}

/// What helps when the selected sound does not play.
// TRLC-LINKS: REQ-FW-256, REQ-FW-253, REQ-FW-266, REQ-FW-276, REQ-FW-376, REQ-FW-416
fn trouble(app: &App, b: &Block) -> Vec<Row> {
    let why = app.use_at(app.nav.sel);
    if why.asks() {
        let row = Row::new("Allow this sound", why.text());
        return vec![row.push(App::ask_about, app.number(&b.module.id))];
    }
    if why == Use::Refused {
        let row = Row::new("Try this sound again", why.text());
        return vec![row.push(App::try_refused, app.number(&b.module.id))];
    }
    if why != Use::Missing {
        return Vec::new();
    }
    let others = app.library.replacements(&b.module).into_iter();
    let row = |i: &Item| {
        let m = i.module()?;
        let [a, b, c] = m.version;
        let who = format!("In the library. {}", m.signer.text());
        let row = Row::new(format!("Use version {a}.{b}.{c}"), who);
        Some(row.push(App::take_replacement, app.number(&i.id)))
    };
    others.filter_map(row).collect()
}

/// The pedals, for the control that was touched last.
// TRLC-LINKS: REQ-FW-065
fn pedal_rows(app: &App) -> Vec<Row> {
    let open = app.open_at(app.nav.sel);
    let controls = open.iter().flat_map(|o| &o.ui.pages).flat_map(|p| &p.items);
    let mut touched = controls.filter(|c| c.p == app.nav.param && c.widget != Widget::Data);
    let Some(c) = touched.next() else {
        return Vec::new();
    };
    let row = |n: usize| {
        let title = format!("Pedal {} moves {}", n + 1, c.label);
        Row::new(title, "").push(App::assign_pedal, n)
    };
    vec![row(0), row(1)]
}

// TRLC-LINKS: REQ-FW-062, REQ-FW-267, REQ-FW-275
pub fn picker(app: &App) -> Vec<Row> {
    let row = |(n, i, m): (usize, &Item, &Module)| {
        let version = |[a, b, c]: [u16; 3]| format!(", version {a}.{b}.{c}");
        let more = app
            .library
            .has_versions(&m.name)
            .then(|| version(m.version));
        let detail = m.class_text() + &more.unwrap_or_default();
        Row::new(i.title.clone(), detail)
            .value(load_text(m))
            .class(m.class as u32)
            .push(App::pick, n)
    };
    app.offered(app.nav.class).map(row).collect()
}

// TRLC-LINKS: REQ-FW-261
pub fn items(app: &App) -> Vec<Row> {
    let cur = app.sel_block().and_then(|b| b.item(app.nav.param));
    let sound = app.open_at(app.nav.sel);
    let row = |(n, i): (usize, &Item)| {
        let note = sound.map(|o| i.note(&o.module));
        Row::new(i.title.clone(), note.unwrap_or_default())
            .marked(cur.is_some_and(|c| c.item == i.id))
            .push(
                |a, n| {
                    a.choose_item(n);
                    a.open(Page::Edit);
                },
                n,
            )
    };
    let list = app.data_items(app.nav.param);
    list.into_iter().enumerate().map(row).collect()
}

// TRLC-LINKS: REQ-FW-272
pub fn sound_presets(app: &App) -> Vec<Row> {
    let list = app.nav.presets.iter().enumerate();
    let row =
        |(n, p): (usize, &SoundPreset)| Row::new(p.name.clone(), "").push(App::use_sound_preset, n);
    list.map(row).collect()
}

// TRLC-LINKS: REQ-FW-060
pub fn assign(app: &App) -> Vec<Row> {
    let row = |s: &usize| {
        let f = app.preset.fs[*s];
        Row::new(format!("Footswitch {}", s + 1), app.fs_text(f))
            .marked(f == FsFunc::Block(app.nav.sel))
            .push(App::assign_fs, *s)
    };
    FS_SLOTS.iter().map(row).collect()
}
