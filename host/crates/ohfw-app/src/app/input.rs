// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Switches, buttons, encoders and pedals: what each does on the page that is shown.
use super::nav::Page;
use super::{App, FsMode};
use crate::controls::{Control, Enc, SwEv};
use crate::engine;
use crate::preset::*;

/// How far a pedal has to move to count.
const PEDAL_STEP: f32 = 0.004;

impl App {
    // TRLC-LINKS: REQ-FW-060, REQ-FW-062
    // ENGMODEL-LINKS: IF-FW-CONTROLS, DO-FW-CONTROL-EVENT, FLOW-FW-PLAY
    pub fn switch(&mut self, c: Control, ev: SwEv) {
        match (c, ev) {
            (Control::Fs(n), _) => self.footswitch(n.min(11), ev),
            (Control::KnobPush(k), SwEv::Press) => self.push_knob(k as usize),
            (Control::KnobPush(k), SwEv::Release) => self.release_control(k as usize),
            (_, SwEv::Press) => self.button(c),
            _ => {}
        }
    }

    /// The knobs turn the selected sound's controls.
    // TRLC-LINKS: REQ-FW-061
    fn edits(&self) -> bool {
        matches!(self.nav.page, Page::Home | Page::Edit)
    }

    // TRLC-LINKS: REQ-FW-062, REQ-FW-060
    fn button(&mut self, c: Control) {
        match c {
            Control::Toe => self.toe(),
            Control::Touch(n) => self.touch(n),
            Control::Home => self.open(Page::Home),
            Control::Menu => self.menu(),
            Control::Preset => self.open(Page::Presets),
            _ => self.work_button(c),
        }
    }
    // TRLC-LINKS: REQ-FW-062, REQ-FW-091
    fn work_button(&mut self, c: Control) {
        match c {
            Control::Save => self.save(),
            Control::Action => self.action(),
            Control::Bypass => self.bypass(),
            Control::PageLeft => self.turn_page(-1),
            Control::PageRight => self.turn_page(1),
            _ => self.joystick(c),
        }
    }
    // TRLC-LINKS: REQ-FW-062
    fn menu(&mut self) {
        let shown = self.nav.page == Page::Menu;
        self.open(if shown { Page::Home } else { Page::Menu });
    }
    /// SAVE stores the preset in its place, on the preset list in the selected one.
    // TRLC-LINKS: REQ-FW-091
    fn save(&mut self) {
        let listed = self.nav.page == Page::Presets;
        let to = if listed {
            self.nav.list as u16
        } else {
            self.preset_index
        };
        self.save_preset(to);
    }
    /// ACTION: what can be done with the selected sound; elsewhere back.
    // TRLC-LINKS: REQ-FW-062
    fn action(&mut self) {
        if self.edits() {
            self.open_actions();
        } else {
            self.back();
        }
    }
    // TRLC-LINKS: REQ-FW-062
    fn bypass(&mut self) {
        match self.nav.page {
            Page::Sequencer => self.set_playing(!self.engine.transport.play),
            _ => self.toggle_block(self.nav.sel),
        }
    }

    /// PAGE: pages of controls; on the picker the class; on other lists a screenful.
    // TRLC-LINKS: REQ-FW-062
    fn turn_page(&mut self, d: i32) {
        match self.nav.page {
            Page::Home | Page::Edit => {
                let pages = self.open_at(self.nav.sel).map_or(0, |o| o.ui.pages.len());
                let last = pages.saturating_sub(1) as i32;
                self.nav.page_no = (self.nav.page_no as i32 + d).clamp(0, last) as usize;
                self.nav.touched = None;
                self.changed();
            }
            Page::Picker => self.turn_class(d),
            Page::Sequencer => self.turn_half(d),
            _ => self.move_row(6 * d),
        }
    }

    // TRLC-LINKS: REQ-FW-062
    fn joystick(&mut self, c: Control) {
        match c {
            Control::JoyPush => self.push(),
            Control::JoyLeft => self.across(-1),
            Control::JoyRight => self.across(1),
            Control::JoyUp => self.up_down(-1),
            Control::JoyDown => self.up_down(1),
            _ => {}
        }
    }
    // TRLC-LINKS: REQ-FW-062
    fn across(&mut self, d: i32) {
        match self.nav.page {
            Page::Home | Page::Edit => self.move_sel(d),
            Page::Picker => self.turn_class(d),
            Page::Sequencer => self.move_step(d),
            _ if d < 0 => self.back(),
            _ => self.push(),
        }
    }
    // TRLC-LINKS: REQ-FW-062
    fn up_down(&mut self, d: i32) {
        match self.nav.page {
            Page::Home => self.move_part(d),
            Page::Edit => self.turn_page(d),
            Page::Sequencer => self.move_lane(d),
            _ => self.move_row(d),
        }
    }
    // TRLC-LINKS: REQ-FW-062
    fn push(&mut self) {
        match self.nav.page {
            Page::Home | Page::Edit => self.enter_sound(),
            Page::Sequencer => self.toggle_step(),
            Page::Tuner => self.set_tuner(false),
            Page::Looper => self.looper(LooperCmd::RecordOverdub),
            Page::Drive => self.out.sys.push(super::Sys::Drive(!self.drive_mode)),
            _ => self.push_row(),
        }
    }
    /// From the chain to the selected sound and back; a free place asks for a sound.
    // TRLC-LINKS: REQ-FW-062
    fn enter_sound(&mut self) {
        if self.sel_block().is_none() {
            self.add_sound();
        } else if self.nav.page == Page::Edit {
            self.open(Page::Home);
        } else {
            self.open(Page::Edit);
        }
    }
    // TRLC-LINKS: REQ-FW-062
    fn push_knob(&mut self, k: usize) {
        if self.edits() {
            self.push_control(k);
        } else if super::panel::controls(self.nav.page).is_empty() {
            self.push();
        } else {
            self.push_panel(k);
        }
    }

    // TRLC-LINKS: REQ-FW-061, REQ-FW-062
    // ENGMODEL-LINKS: IF-FW-CONTROLS, DO-FW-CONTROL-EVENT
    pub fn encoder(&mut self, e: Enc, d: i32) {
        match e {
            Enc::Joy => match self.nav.page {
                Page::Home | Page::Edit => self.move_sel(d),
                Page::Sequencer => self.move_step(d),
                Page::Tempo => self.turn_panel(0, d),
                _ => self.move_row(d),
            },
            Enc::Knob(k) => self.knob(k as usize, d),
            Enc::Other(_) => {}
        }
    }
    // TRLC-LINKS: REQ-FW-061, REQ-FW-062
    fn knob(&mut self, k: usize, d: i32) {
        match (self.nav.page, k) {
            (Page::Home | Page::Edit, _) => self.turn_control(k, d),
            (Page::Picker, 0) => self.turn_class(d),
            (Page::Picker, 1) => self.turn_letter(d),
            (p, _) if !super::panel::controls(p).is_empty() => self.turn_panel(k, d),
            (_, 5) => self.turn_row(d),
            _ => self.move_row(d),
        }
    }

    /// Toe switch: the sound that a pedal moves is turned on and off; without one, the tuner.
    // TRLC-LINKS: REQ-FW-060
    fn toe(&mut self) {
        match self.preset.pedals[0].target {
            PedalTarget::Param(at, _) => self.toggle_block(at),
            _ => self.toggle_tuner(),
        }
    }
    /// Touching a footswitch selects its sound.
    // TRLC-LINKS: REQ-FW-060
    fn touch(&mut self, n: u8) {
        let f = self.preset.fs[n as usize % 12];
        if let (FsMode::Stomp, FsFunc::Block(at)) = (self.foot.mode, f) {
            if !self.edits() {
                self.open(Page::Home);
            }
            self.select(at);
        }
    }

    /// Expression pedal `n` (0 = that of the unit, 1–2 jacks) at position 0..1.
    // TRLC-LINKS: REQ-FW-065
    // ENGMODEL-LINKS: IF-FW-CONTROLS
    pub fn pedal(&mut self, n: usize, pos: f32) {
        let place = &mut self.pedal[n.min(1)];
        if place.is_some_and(|last| (last - pos).abs() < PEDAL_STEP) {
            return;
        }
        *place = Some(pos);
        self.apply_pedal(n.min(1));
    }
    /// The pedals stand where they stand: a new graph, another snapshot and the end of the tuner get their
    /// places too.
    // TRLC-LINKS: REQ-FW-454
    pub(super) fn apply_pedals(&mut self) {
        (0..self.pedal.len()).for_each(|n| self.apply_pedal(n));
    }
    /// What pedal `n` moves gets the place of the pedal, when that is known.
    // TRLC-LINKS: REQ-FW-065, REQ-FW-454
    pub(super) fn apply_pedal(&mut self, n: usize) {
        let p = self.preset.pedals[n];
        let Some(u) = self.pedal[n].map(|pos| p.map(pos)) else {
            return;
        };
        match p.target {
            PedalTarget::None => {}
            PedalTarget::KeysMod => self.engine.control(KEYS, engine::Control::ModWheel, u),
            PedalTarget::Level(part) => self.send_strip(part),
            PedalTarget::Param(at, param) => self.pedal_param((at, param), u),
        }
    }
    /// The mixer's strip of a part, turned down by the pedals that are on it.
    // TRLC-LINKS: REQ-FW-004, REQ-FW-065, REQ-FW-454
    pub(super) fn send_strip(&mut self, part: u8) {
        let mut strip = self.preset.mixer[part as usize];
        let mine = |p: &&Pedal| p.target == PedalTarget::Level(part);
        let pedals = self.preset.pedals.iter().zip(self.pedal);
        let known = pedals
            .filter(|(p, _)| mine(p))
            .filter_map(|(p, pos)| pos.map(|x| p.map(x)));
        strip.level_db += known.map(engine::lin_db).sum::<f32>();
        self.engine.set_strip(part, &strip);
    }
    /// A pedal at `u` of the control's scale. The preset stays as it is.
    // TRLC-LINKS: REQ-FW-065
    fn pedal_param(&mut self, (at, param): (At, u8), u: f32) {
        let open = self.open_at(at);
        let mut controls = open
            .into_iter()
            .flat_map(|o| &o.ui.pages)
            .flat_map(|p| &p.items);
        let c = controls.find(|c| c.p == param);
        if let Some(v) = c.map(|c| c.at(u)) {
            self.engine.move_param(at, (param, v));
        }
    }
}
