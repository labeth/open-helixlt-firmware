// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Pages: what each shows as a list, where it leads, and the player's place in it.
use super::{chain, pages, pedals, trust, App};
use crate::preset::{At, ItemId, GUITAR};
use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Home,
    /// The controls of a sound.
    Edit,
    /// What can be done with the selected sound.
    Actions,
    /// Sounds to add.
    Picker,
    /// Impulse responses or models for a control.
    Items,
    /// The presets a sound brings along.
    SoundPresets,
    /// Footswitch for a sound.
    Assign,
    Library,
    /// One item of the library.
    Item,
    /// Delete the item?
    Confirm,
    /// Write a backup of a unit without presets?
    Backup,
    /// Allow the sound?
    Allow,
    /// The makers whose sounds play without a question.
    Makers,
    /// Replace all presets with the backup?
    Restore,
    /// Delete all presets, songs and settings?
    Reset,
    Presets,
    Songs,
    Snapshots,
    Mixer,
    Keys,
    Sequencer,
    /// Where the notes of a MIDI source go.
    Route,
    Tuner,
    Tempo,
    Looper,
    Midi,
    Settings,
    Menu,
    Drive,
    Pedals,
    /// Give out full level?
    FullLevel,
}

/// What a page is: its title, its rows, and the page that "back" leads to.
#[derive(Debug)]
pub struct Info {
    pub title: &'static str,
    pub rows: fn(&App) -> Vec<Row>,
    pub back: Page,
}

// TRLC-LINKS: REQ-FW-259
const fn info(title: &'static str, rows: fn(&App) -> Vec<Row>, back: Page) -> Info {
    Info { title, rows, back }
}

/// Every page, in the order of [`Page`].
static PAGES: [Info; 31] = {
    use Page::*;
    [
        info("", pages::none, Home),
        info("", pages::none, Home),
        info("Sound", chain::actions, Home),
        info("Add a sound", chain::picker, Home),
        info("Choose", chain::items, Edit),
        info("Ready-made settings", chain::sound_presets, Actions),
        info("Footswitch", chain::assign, Actions),
        info("Library", pages::library, Menu),
        info("Library", pages::item, Library),
        info("Delete?", pages::confirm, Item),
        info("Write a backup?", pages::backup, Settings),
        info("Allow it?", trust::ask, Home),
        info("Trusted makers", trust::makers, Settings),
        info("Restore the backup?", pages::restore, Settings),
        info("Reset?", pages::reset, Settings),
        info("Presets", pages::presets, Home),
        info("Songs", pages::songs, Menu),
        info("Snapshots", pages::snapshots, Home),
        info("Mixer", pages::none, Menu),
        info("Keys", pages::none, Menu),
        info("Drum Sequencer", pages::none, Menu),
        info("Guitar to MIDI", pages::none, Menu),
        info("Tuner", pages::none, Home),
        info("Tempo", pages::none, Menu),
        info("Looper", pages::none, Menu),
        info("MIDI", pages::midi, Menu),
        info("Settings", pages::settings, Menu),
        info("Menu", pages::menu, Home),
        info("USB Drive", pages::none, Menu),
        info("Pedals", pedals::page, Settings),
        info("Full output level?", pages::full_level, Settings),
    ]
};

impl Page {
    #[cfg(test)]
    pub const ALL: [Page; 31] = {
        use Page::*;
        [
            Home,
            Edit,
            Actions,
            Picker,
            Items,
            SoundPresets,
            Assign,
            Library,
            Item,
            Confirm,
            Backup,
            Allow,
            Makers,
            Restore,
            Reset,
            Presets,
            Songs,
            Snapshots,
            Mixer,
            Keys,
            Sequencer,
            Route,
            Tuner,
            Tempo,
            Looper,
            Midi,
            Settings,
            Menu,
            Drive,
            Pedals,
            FullLevel,
        ]
    };
    // TRLC-LINKS: REQ-FW-259
    pub fn info(self) -> &'static Info {
        &PAGES[self as usize]
    }
}

/// Something to do with a number, for a row that is pushed.
pub type Do = (fn(&mut App, usize), usize);
/// The same with the detents a knob was turned.
pub type Turn = (fn(&mut App, (usize, i32)), usize);

/// One line of a list page.
#[derive(Debug, Clone, Default)]
pub struct Row {
    pub title: String,
    pub detail: String,
    pub value: String,
    /// Class of a sound (contract §3), 0 for a line without its sign.
    pub class: u32,
    /// Its sign when it is no sound.
    pub icon: &'static str,
    /// The one in use.
    pub marked: bool,
    pub push: Option<Do>,
    pub turn: Option<Turn>,
}

impl Row {
    // TRLC-LINKS: REQ-FW-259
    pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Row {
        Row {
            title: title.into(),
            detail: detail.into(),
            ..Row::default()
        }
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn value(self, value: impl Into<String>) -> Row {
        Row {
            value: value.into(),
            ..self
        }
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn class(self, class: u32) -> Row {
        Row { class, ..self }
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn icon(self, icon: &'static str) -> Row {
        Row { icon, ..self }
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn marked(self, marked: bool) -> Row {
        Row { marked, ..self }
    }
    // TRLC-LINKS: REQ-FW-062
    pub fn push(self, f: fn(&mut App, usize), n: usize) -> Row {
        Row {
            push: Some((f, n)),
            ..self
        }
    }
    // TRLC-LINKS: REQ-FW-061
    pub fn turn(self, f: fn(&mut App, (usize, i32)), n: usize) -> Row {
        Row {
            turn: Some((f, n)),
            ..self
        }
    }
    /// A push turns the value one step on.
    // TRLC-LINKS: REQ-FW-062
    pub fn steps(self) -> Row {
        Row {
            push: Some((App::step_row, 1)),
            ..self
        }
    }
}

/// The player's place.
#[derive(Debug, Default)]
pub struct Nav {
    pub page: Page,
    before_tuner: Page,
    /// The selected block, or the free place after the last one.
    pub sel: At,
    /// Page of the selected block's controls.
    pub page_no: usize,
    /// Selected line of a list.
    pub list: usize,
    /// Class shown by the picker, 0 for all.
    pub class: u32,
    /// The control touched last (0..5).
    pub touched: Option<usize>,
    /// Buttons that are held, by knob: the sound, the parameter and its value when it is let go.
    pub held: [Option<(At, u8, f32)>; 6],
    /// The picker puts the sound in the place of the selected one.
    pub replace: bool,
    /// The selected block when the picker was opened: it is selected again when nothing is picked.
    pub picks_from: At,
    /// The parameter whose item is chosen.
    pub param: u8,
    /// The library item looked at, and the presets that use it.
    pub item: Option<(ItemId, Vec<(u16, String)>)>,
    /// The sound that the user is asked about.
    pub asks: Option<trust::Ask>,
    /// Presets of the selected block's module.
    pub presets: Vec<chain::SoundPreset>,
    /// The module added last: it is suspected when a DSP stops.
    pub added: Option<ItemId>,
}

impl Nav {
    // TRLC-LINKS: REQ-FW-062
    pub fn open(&mut self, page: Page) {
        self.page = page;
        self.list = 0;
        self.touched = None;
    }
}

impl App {
    /// The lines of the page.
    // TRLC-LINKS: REQ-FW-259
    pub fn rows(&self) -> Vec<Row> {
        (self.nav.page.info().rows)(self)
    }

    /// The selected line of a list page.
    // TRLC-LINKS: REQ-FW-062
    pub fn row(&self) -> Option<Row> {
        let mut rows = self.rows();
        let n = self.nav.list.min(rows.len().checked_sub(1)?);
        Some(rows.swap_remove(n))
    }

    /// Go to page `n`.
    // TRLC-LINKS: REQ-FW-062, REQ-FW-070
    pub fn open(&mut self, page: Page) {
        if page == Page::Tuner {
            return self.set_tuner(true);
        }
        self.leave_tuner();
        if self.nav.page == Page::Picker {
            self.nav.sel = self.nav.picks_from;
        }
        self.nav.open(page);
        self.nav.list = match page {
            Page::Presets => self.preset_index as usize,
            Page::Snapshots => self.preset.snapshot as usize,
            _ => 0,
        };
        self.changed();
    }

    // TRLC-LINKS: REQ-FW-062
    pub fn back(&mut self) {
        let asks = self.nav.asks.take();
        let from = asks
            .filter(|_| self.nav.page == Page::Allow)
            .map(|a| a.from);
        self.open(from.unwrap_or(self.nav.page.info().back));
    }

    // TRLC-LINKS: REQ-FW-070
    // ENGMODEL-LINKS: TR-TUNER-ON, TR-TUNER-OFF, EVT-TUNER-TOGGLE, STATE-TUNER-ON, STATE-TUNER-OFF
    pub fn set_tuner(&mut self, on: bool) {
        if on == (self.nav.page == Page::Tuner) {
            return;
        }
        if on {
            self.nav.before_tuner = self.nav.page;
            self.nav.page = Page::Tuner;
        } else {
            self.nav.page = self.nav.before_tuner;
        }
        self.readings.tuner = Default::default();
        self.tune(on);
        self.changed();
    }
    // TRLC-LINKS: REQ-FW-070
    pub fn toggle_tuner(&mut self) {
        self.set_tuner(self.nav.page != Page::Tuner);
    }
    /// A page change away from the tuner turns it off (its output mute ends with it).
    // TRLC-LINKS: REQ-FW-070, REQ-FW-071
    // ENGMODEL-LINKS: TR-TUNER-LEAVE, EVT-PAGE-LEAVE
    pub fn leave_tuner(&mut self) {
        self.set_tuner(false);
    }

    /// The first block of the first part that has one.
    // TRLC-LINKS: REQ-FW-062
    pub fn first_part(&self) -> At {
        self.preset.blocks().next().map_or((GUITAR, 0), |(a, _)| a)
    }

    /// Turn the value of the selected line by `d`, as its knob does.
    // TRLC-LINKS: REQ-FW-061, REQ-FW-062
    fn step_row(&mut self, d: usize) {
        self.turn_row(d as i32);
    }
    // TRLC-LINKS: REQ-FW-061
    pub fn turn_row(&mut self, d: i32) {
        if let Some((f, n)) = self.row().and_then(|r| r.turn) {
            f(self, (n, d));
        }
    }
    // TRLC-LINKS: REQ-FW-062
    pub fn push_row(&mut self) {
        if let Some((f, n)) = self.row().and_then(|r| r.push) {
            f(self, n);
            self.changed();
        }
    }
    /// Select another line.
    // TRLC-LINKS: REQ-FW-062
    pub fn move_row(&mut self, d: i32) {
        let last = self.rows().len().saturating_sub(1) as i32;
        self.nav.list = (self.nav.list as i32 + d).clamp(0, last) as usize;
        self.changed();
    }
}
