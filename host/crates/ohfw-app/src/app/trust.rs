// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Sounds from strangers: which of them may play, and what is done when one no longer may.
use super::nav::{Page, Row};
use super::App;
use crate::format::{maker_mark, MAX_ALLOWED};
use crate::library::Use;
use crate::module::{key_text, Item};
use crate::preset::ItemId;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// The question whether a sound may be used.
#[derive(Clone, Debug)]
pub struct Ask {
    /// One sound, or all that waited when the question was put.
    ids: Vec<ItemId>,
    /// The page that the question came from.
    pub from: Page,
    /// The user has chosen the sound for the preset: allowed, it goes there.
    is_picked: bool,
}

/// What the unit says when no more sounds can be allowed.
pub const TOO_MANY: &str = "Too many sounds are allowed: delete some first";

/// What a sound is, for one who has never thought about it.
const PROGRAM: (&str, &str) = (
    "A sound is a program",
    "It can do anything on this unit, also be very loud",
);

/// May this sound be used, or may all these? What a sound is comes first, then the way out.
// TRLC-LINKS: REQ-FW-415, REQ-FW-413
pub fn ask(app: &App) -> Vec<Row> {
    let ids = app.nav.asks.as_ref().map_or(&[][..], |a| &a.ids);
    match ids {
        [] => Vec::new(),
        [id] => app
            .library
            .get(id)
            .map_or_else(Vec::new, |i| about_one(app, i)),
        _ => about_all(ids.len()),
    }
}

// TRLC-LINKS: REQ-FW-415
fn keep_off() -> Row {
    Row::new("Keep it off", "").push(|a, _| a.back(), 0)
}

// TRLC-LINKS: REQ-FW-415, REQ-FW-413
fn about_one(app: &App, i: &Item) -> Vec<Row> {
    let why = app.library.standing(&i.id, &app.settings);
    let mut rows = alloc::vec![
        Row::new(i.title.clone(), why.text()).icon("warning"),
        Row::new(PROGRAM.0, PROGRAM.1),
    ];
    if app.has_bad_maker(i) {
        let text = "Another sound of this maker was held back";
        rows.push(Row::new(text, "").icon("warning"));
    }
    rows.push(keep_off());
    rows.push(Row::new("Allow this sound", "").push(App::answer, 0));
    if why == Use::UnknownKey {
        let who = i.module().map_or(String::new(), |m| m.signer.text());
        let trust = Row::new("Allow all sounds of its maker", who);
        rows.push(trust.push(App::answer, 1));
    }
    rows
}

/// One question for `n` sounds.
// TRLC-LINKS: REQ-FW-415
fn about_all(n: usize) -> Vec<Row> {
    let waits = format!("{n} sounds wait");
    alloc::vec![
        Row::new(waits, "Not signed, or their makers are unknown").icon("warning"),
        Row::new(PROGRAM.0, PROGRAM.1),
        keep_off(),
        Row::new(format!("Allow all {n} sounds"), "").push(App::answer, 0),
    ]
}

/// The way to one question for all sounds that wait, when there are several.
// TRLC-LINKS: REQ-FW-415
pub fn waiting(app: &App) -> Option<Row> {
    let n = app.waiting().len();
    let row = Row::new(
        format!("{n} sounds wait for you"),
        "They play when you allow them",
    );
    let row = row
        .icon("warning")
        .push(|a, _| a.ask((a.waiting(), false)), 0);
    (n > 1).then_some(row)
}

/// The makers that are trusted, and the ways to forget them.
// TRLC-LINKS: REQ-FW-418
pub fn makers(app: &App) -> Vec<Row> {
    let s = &app.settings;
    let one = |(n, k): (usize, &crate::format::Key)| {
        Row::new(key_text(k), "Push: no longer trust it").push(App::forget_maker, n)
    };
    let mut rows: Vec<Row> = s.keys.iter().enumerate().map(one).collect();
    if !s.keys.is_empty() {
        let all = Row::new("Trust no maker", "Their sounds ask again");
        rows.push(all.push(App::forget_makers, 0));
    }
    if !s.allowed.is_empty() {
        let all = Row::new("Forget the allowed sounds", "Each of them asks again");
        let count = format!("{}", s.allowed.len());
        rows.push(all.value(count).push(App::forget_allowed, 0));
    }
    rows
}

impl App {
    /// Whether DSP `dsp` has run a sound that may no longer play. The sound can have changed the program
    /// of the DSP, so nothing but a new start gets rid of it.
    // TRLC-LINKS: REQ-FW-410
    pub fn is_unclean(&self, dsp: usize) -> bool {
        let is_forbidden = |id| self.library.is_forbidden(id, &self.settings);
        self.engine.runs(dsp) && self.engine.has_run(dsp).iter().any(is_forbidden)
    }

    /// Whether another sound with the signature of `i` was held back.
    // TRLC-LINKS: REQ-FW-413
    fn has_bad_maker(&self, i: &Item) -> bool {
        let of = |maker| {
            self.settings
                .held
                .iter()
                .any(|h| h.maker == maker && h.id != i.id)
        };
        let maker = i.module().and_then(|m| m.signer.key());
        maker.is_some_and(|k| of(maker_mark(&k)))
    }

    /// The sounds that are not used only because nobody has allowed them. One that was held back, or has the
    /// name of such a sound, has a question of its own.
    // TRLC-LINKS: REQ-FW-415, REQ-FW-413
    fn waiting(&self) -> Vec<ItemId> {
        let waits = |id: &ItemId| {
            let why = self.library.standing(id, &self.settings);
            matches!(why, Use::Unsigned | Use::UnknownKey)
        };
        let ids = self.library.modules().map(|(i, _)| i.id);
        ids.filter(waits).collect()
    }

    /// Ask whether sounds may be used; one that `is_picked` goes into the preset then.
    // TRLC-LINKS: REQ-FW-415
    pub fn ask(&mut self, (ids, is_picked): (Vec<ItemId>, bool)) {
        let from = self.nav.page;
        self.open(Page::Allow);
        self.nav.asks = Some(Ask {
            ids,
            from,
            is_picked,
        });
    }
    /// The same for item `n` of the library.
    // TRLC-LINKS: REQ-FW-415
    pub fn ask_about(&mut self, n: usize) {
        if let Some(id) = self.item(n).map(|i| i.id) {
            self.ask((alloc::vec![id], false));
        }
    }

    /// The user allows the sounds that were asked about; with `trusts` 1 all sounds of the maker.
    // TRLC-LINKS: REQ-FW-253, REQ-FW-414, REQ-FW-415
    fn answer(&mut self, trusts: usize) {
        let Some(asked) = self.nav.asks.clone() else {
            return;
        };
        self.back();
        let is_done = match trusts {
            1 => self.trust_maker(&asked.ids),
            _ => self.permit(&asked.ids),
        };
        if let (true, true, [id]) = (is_done, asked.is_picked, &asked.ids[..]) {
            self.pick(self.number(id));
        }
    }

    /// Use every sound that is signed like this one.
    // TRLC-LINKS: REQ-FW-253
    fn trust_maker(&mut self, ids: &[ItemId]) -> bool {
        let modules = ids.iter().filter_map(|id| self.library.get(id)?.module());
        let keys: Vec<_> = modules.filter_map(|m| m.signer.key()).collect();
        for k in keys {
            self.settings.allow_key(k);
        }
        self.allowed_now(ids);
        self.reload();
        true
    }

    /// Use these files from now on, and no other of their makers. False when the list has no place for them.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-253, REQ-FW-266, REQ-FW-414, REQ-FW-417
    pub fn permit(&mut self, ids: &[ItemId]) -> bool {
        self.make_room(ids.len());
        let is_done = ids.iter().all(|id| self.settings.allow(*id));
        self.allowed_now(ids);
        if !is_done {
            self.toast(TOO_MANY);
        }
        is_done
    }

    /// Should a DSP stop now, a sound that was allowed by itself is the suspect.
    // TRLC-LINKS: REQ-FW-266, REQ-FW-414
    fn allowed_now(&mut self, ids: &[ItemId]) {
        ids.iter().for_each(|id| self.forget_refused(Some(id)));
        if let [id] = ids {
            self.nav.added = Some(*id);
        }
        self.save_trust();
        self.toast("Allowed");
        // what plays without these sounds goes on
        if self.preset.items().iter().any(|id| ids.contains(id)) {
            self.reload();
        }
    }

    /// When the list of allowed sounds has no place for `n` more, those go that the computer has deleted.
    // TRLC-LINKS: REQ-FW-414
    fn make_room(&mut self, n: usize) {
        if self.settings.allowed.len() + n > MAX_ALLOWED && self.library.is_whole() {
            let library = &self.library;
            self.settings.allowed.retain(|id| library.get(id).is_some());
        }
    }

    // TRLC-LINKS: REQ-FW-418
    fn forget_maker(&mut self, n: usize) {
        self.settings.keys.remove(n);
        self.trust_changed("No longer trusted");
    }
    // TRLC-LINKS: REQ-FW-418
    fn forget_makers(&mut self, _: usize) {
        self.settings.keys.clear();
        self.trust_changed("No maker is trusted");
    }
    // TRLC-LINKS: REQ-FW-418
    fn forget_allowed(&mut self, _: usize) {
        self.settings.allowed.clear();
        self.trust_changed("Every sound asks again");
    }

    /// The player wants a sound to be tried again that a DSP has refused.
    // TRLC-LINKS: REQ-FW-376, REQ-FW-266
    pub fn try_refused(&mut self, n: usize) {
        if let Some(id) = self.item(n).map(|i| i.id) {
            self.forget_refused(Some(&id));
            self.nav.added = Some(id);
            self.reload();
        }
    }

    /// Other sounds may play than before.
    // TRLC-LINKS: REQ-FW-253, REQ-FW-418, REQ-FW-410
    fn trust_changed(&mut self, text: &str) {
        self.save_trust();
        self.toast(text);
        self.reload();
    }

    // TRLC-LINKS: REQ-FW-253, REQ-FW-266, REQ-FW-414
    pub fn save_trust(&mut self) {
        self.save_settings();
        self.save_allowed();
    }
}
