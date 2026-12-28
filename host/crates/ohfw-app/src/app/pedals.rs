// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The pedals and the volume knob at the three inputs of the converter. Which of them is where has
//! not been measured on a unit, so an input moves nothing until the player has shown it: he moves
//! one pedal, and the input that follows is its input from then on.
use super::nav::{Page, Row};
use super::{App, Sys};
use crate::format::settings::LOWEST_VOLUME;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub const INPUTS: usize = 3;
/// What can be found: the pedal of the unit, the one in the jack, and the volume knob.
pub const KNOBS: usize = 3;
/// The pedal whose jack is the EXT AMP jack as well.
const JACK: usize = 1;
const VOLUME: usize = 2;

/// Readings come every 20 ms. So many are taken before anything is moved: 1 s.
const REST: u16 = 50;
/// After so many readings without a change a pedal has arrived: 0.8 s.
const ARRIVED: u16 = 40;
/// So many readings are waited for a movement: 20 s.
const PATIENCE: u16 = 1_000;
/// Counts of 1023. Smaller changes are noise.
const NOISE: u16 = 2;
/// An input that changes by more than this while nothing is moved is restless.
const RESTLESS: u16 = 30;
/// More from one reading to the next is a jump, not a foot.
const JUMP: u16 = 250;
/// So far does a pedal move at least.
const SWEEP: u16 = 300;
/// The part of the way at each end that counts as the end.
const END: f32 = 0.05;

/// The input of a pedal, with its readings at the heel and at the toe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input {
    pub channel: u8,
    pub heel: u16,
    pub toe: u16,
}

impl Input {
    /// The position of the pedal, 0 at the heel and 1 at the toe.
    // TRLC-LINKS: REQ-FW-065
    fn position(&self, raw: u16) -> f32 {
        let [raw, heel, toe] = [raw, self.heel, self.toe].map(f32::from);
        let way = (raw - heel) / (toe - heel);
        ((way - END) / (1.0 - 2.0 * END)).clamp(0.0, 1.0)
    }
}

/// What an input has done since a search began.
#[derive(Clone, Copy, Debug, Default)]
struct Track {
    /// The reading at the last change that was no noise: a slow movement adds up from there.
    last: u16,
    /// The last reading.
    now: u16,
    lowest: u16,
    highest: u16,
    /// Where it stood when the pedal was to be moved.
    heel: u16,
    /// Readings without a change.
    still: u16,
    /// It changed while nothing was moved, or faster than a foot.
    is_wild: bool,
}

impl Track {
    // TRLC-LINKS: REQ-FW-391
    fn new(raw: u16) -> Track {
        Track {
            last: raw,
            now: raw,
            lowest: raw,
            highest: raw,
            heel: raw,
            ..Track::default()
        }
    }

    // TRLC-LINKS: REQ-FW-391, REQ-FW-392
    fn take(&mut self, raw: u16) {
        self.is_wild |= raw.abs_diff(self.now) > JUMP;
        self.now = raw;
        self.still += 1;
        if raw.abs_diff(self.last) > NOISE {
            (self.last, self.still) = (raw, 0);
        }
        self.lowest = self.lowest.min(raw);
        self.highest = self.highest.max(raw);
    }

    // TRLC-LINKS: REQ-FW-391
    fn range(&self) -> u16 {
        self.highest - self.lowest
    }

    /// The time without a movement is over.
    // TRLC-LINKS: REQ-FW-392
    fn begin(&mut self) {
        let is_wild = self.is_wild || self.range() > RESTLESS;
        *self = Track {
            is_wild,
            ..Track::new(self.now)
        };
    }
}

/// A search for the input of knob `knob`.
#[derive(Clone, Copy, Debug)]
struct Search {
    knob: usize,
    readings: u16,
    tracks: [Track; INPUTS],
}

/// What a search has come to.
type Verdict = Result<Input, &'static str>;

impl Search {
    /// The next readings; the end of the search, when it has come.
    // TRLC-LINKS: REQ-FW-391, REQ-FW-392
    fn take(&mut self, raw: [u16; INPUTS]) -> Option<Verdict> {
        self.readings += 1;
        let tracks = self.tracks.iter_mut();
        tracks.zip(raw).for_each(|(t, raw)| t.take(raw));
        if self.readings == REST {
            self.tracks.iter_mut().for_each(Track::begin);
        }
        let has_arrived = |t: &Track| t.range() >= SWEEP && t.still >= ARRIVED;
        let is_over = self.tracks.iter().any(has_arrived) || self.readings == REST + PATIENCE;
        (self.is_moving() && is_over).then(|| self.verdict())
    }

    // TRLC-LINKS: REQ-FW-391
    fn is_moving(&self) -> bool {
        self.readings >= REST
    }

    /// The one input that has moved from one end to the other.
    // TRLC-LINKS: REQ-FW-391, REQ-FW-392
    fn verdict(&self) -> Verdict {
        let moved = (0..).zip(&self.tracks).filter(|(_, t)| t.range() >= SWEEP);
        let (wild, steady): (Vec<_>, Vec<_>) = moved.partition(|(_, t)| t.is_wild);
        let (channel, t) = match steady[..] {
            [one] => one,
            [] if wild.is_empty() => return Err("Nothing moved: the pedal was not found"),
            [] => return Err("An input jumps without being touched: it is not used"),
            _ => return Err("Two inputs moved: move only one pedal"),
        };
        if t.now.abs_diff(t.heel) < SWEEP {
            return Err("Leave it at the other end: try again");
        }
        Ok(Input {
            channel,
            heel: t.heel,
            toe: t.now,
        })
    }
}

/// The inputs as they were read last.
#[derive(Clone, Debug, Default)]
pub struct Pedals {
    raw: [u16; INPUTS],
    /// The readings that the knobs followed last.
    followed: [Option<u16>; KNOBS],
    search: Option<Search>,
    grip: Grip,
    /// When the volume knob moved the volume, until that is stored.
    turned: Option<u64>,
}

/// Whether the volume knob moves the volume. After a start, and when something else has set the volume, it may
/// stand far above.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Grip {
    /// It was not read yet.
    #[default]
    Unknown,
    /// It does not; the lowest and the highest place, in dB, at which it was meanwhile.
    Loose(i8, i8),
    Holds,
}

/// So many dB is a turn down more than the noise of a knob that nobody touches.
const TURN: i8 = 3;
/// The volume is stored when the knob has been still for so long, in µs: the eMMC does not take every reading.
const STILL_US: u64 = 1_000_000;

impl Grip {
    /// The knob is at `db`, the volume at `volume`. It takes hold when it comes by the volume, and also below it
    /// when it is turned down, which makes nothing louder.
    // TRLC-LINKS: REQ-FW-394, REQ-FW-396
    fn at(self, db: i8, volume: i8) -> Grip {
        let (low, high) = match self {
            Grip::Holds => return self,
            Grip::Unknown => (db, db),
            Grip::Loose(low, high) => (low.min(db), high.max(db)),
        };
        let has_passed = (low..=high).contains(&volume);
        let is_turned_down = db <= high - TURN && db < volume;
        if has_passed || is_turned_down {
            Grip::Holds
        } else {
            Grip::Loose(low, high)
        }
    }
}

impl Pedals {
    // TRLC-LINKS: REQ-FW-396
    pub(super) fn let_go_of_volume(&mut self) {
        self.grip = Grip::Unknown;
    }
}

impl App {
    /// The inputs of the converter have been read.
    // TRLC-LINKS: REQ-FW-065, REQ-FW-391
    // ENGMODEL-LINKS: IF-FW-CONTROLS
    pub fn read_inputs(&mut self, raw: [u16; INPUTS]) {
        let is_shown = self.nav.page == Page::Pedals;
        let mut both = raw.iter().zip(self.pedals.raw);
        if both.any(|(new, old)| new.abs_diff(old) > NOISE) {
            self.pedals.raw = raw;
            self.out.redraw |= is_shown;
        }
        match self.pedals.search.take().filter(|_| is_shown) {
            Some(search) => self.search(search, raw),
            None => (0..KNOBS).for_each(|knob| self.follow(knob, raw)),
        }
    }

    // TRLC-LINKS: REQ-FW-391, REQ-FW-392
    fn search(&mut self, mut search: Search, raw: [u16; INPUTS]) {
        let was_moving = search.is_moving();
        let end = search.take(raw);
        self.out.redraw |= was_moving != search.is_moving();
        match end.map(|found| found.and_then(|i| self.free(search.knob, i))) {
            None => self.pedals.search = Some(search),
            Some(Ok(input)) => {
                self.settings.knobs[search.knob] = Some(input);
                self.pedals.followed[search.knob] = None;
                self.save_settings();
                self.toast(&format!("Found at input {}", input.channel + 1));
            }
            Some(Err(why)) => self.toast(why),
        }
    }

    /// Input `i`, unless another pedal has it.
    // TRLC-LINKS: REQ-FW-391
    fn free(&self, knob: usize, i: Input) -> Verdict {
        let others = (0..).zip(self.settings.knobs).filter(|(k, _)| *k != knob);
        let mut taken = others.filter_map(|(_, input)| input);
        match taken.any(|other| other.channel == i.channel) {
            true => Err("This is the input of another pedal: forget them first"),
            false => Ok(i),
        }
    }

    /// What is on knob `knob` follows its input.
    // TRLC-LINKS: REQ-FW-065, REQ-FW-390, REQ-FW-394
    fn follow(&mut self, knob: usize, raw: [u16; INPUTS]) {
        let is_contact = knob == JACK && self.settings.has_amp;
        let Some(input) = self.settings.knobs[knob].filter(|_| !is_contact) else {
            return;
        };
        let raw = raw[input.channel as usize];
        let last = self.pedals.followed[knob];
        if last.is_some_and(|last| raw.abs_diff(last) <= NOISE) {
            return;
        }
        self.pedals.followed[knob] = Some(raw);
        let at = input.position(raw);
        match knob {
            VOLUME => self.follow_volume((f32::from(LOWEST_VOLUME) * (1.0 - at)) as i8),
            _ => self.pedal(knob, at),
        }
    }

    // TRLC-LINKS: REQ-FW-394, REQ-FW-396
    fn follow_volume(&mut self, db: i8) {
        let volume = self.volume();
        self.pedals.grip = self.pedals.grip.at(db, volume);
        if self.pedals.grip == Grip::Holds && db != volume {
            self.set_volume(db);
            self.pedals.turned = Some(self.now);
        }
    }

    /// Store the volume that the knob has set.
    // TRLC-LINKS: REQ-FW-394
    pub(super) fn keep_volume(&mut self) {
        if self.pedals.turned.is_some_and(|t| self.now >= t + STILL_US) {
            self.pedals.turned = None;
            self.save_settings();
        }
    }

    // TRLC-LINKS: REQ-FW-391
    fn find(&mut self, knob: usize) {
        if knob == JACK && self.settings.has_amp {
            return self.toast("The EXT AMP jack is set to an amplifier");
        }
        if knob == VOLUME {
            // it ends at its loud end
            self.pedals.let_go_of_volume();
        }
        self.pedals.search = Some(Search {
            knob,
            readings: 0,
            tracks: self.pedals.raw.map(Track::new),
        });
        self.changed();
    }

    // TRLC-LINKS: REQ-FW-391
    fn forget_pedals(&mut self, _: usize) {
        self.settings.knobs = [None; KNOBS];
        self.pedal = [None; 2];
        self.pedals.let_go_of_volume();
        self.save_settings();
    }

    /// A pedal in the jack must not meet closed contacts.
    // TRLC-LINKS: REQ-FW-093, REQ-FW-390
    fn turn_jack(&mut self, _: (usize, i32)) {
        self.settings.has_amp = !self.settings.has_amp;
        self.pedals.search = None;
        self.open_contacts();
        self.save_settings();
    }

    /// Open both contacts of the EXT AMP jack.
    // TRLC-LINKS: REQ-FW-390
    pub(super) fn open_contacts(&mut self) {
        if core::mem::take(&mut self.foot.ext_amp) != 0 {
            self.out.sys.push(Sys::ExtAmp(0));
        }
    }

    /// What the player has to do now to find knob `knob`; none when it is not searched for.
    // TRLC-LINKS: REQ-FW-391
    fn step_of(&self, knob: usize) -> Option<&'static str> {
        let search = self.pedals.search.filter(|s| s.knob == knob)?;
        Some(match (search.is_moving(), knob) {
            (false, _) => "Do not touch it for a moment",
            (true, VOLUME) => "Now turn it slowly from low to high, and leave it there",
            _ => "Now move it slowly from heel to toe, and leave it there",
        })
    }
}

/// The names of what can be found.
const NAMES: [(&str, &str); KNOBS] = [
    ("Find pedal 1", "The pedal of the unit"),
    ("Find pedal 2", "A pedal in the EXT AMP jack"),
    (
        "Find the volume knob",
        "Until then the menu sets the volume",
    ),
];

/// The page on which the pedals are found.
// TRLC-LINKS: REQ-FW-391, REQ-FW-390, REQ-FW-093
pub fn page(app: &App) -> Vec<Row> {
    let s = &app.settings;
    let knob = |(k, (title, detail)): (usize, (&'static str, &'static str))| {
        let found = s.knobs[k].map(|i| format!("Input {}", i.channel + 1));
        let row = Row::new(title, app.step_of(k).unwrap_or(detail));
        row.value(found.unwrap_or_else(|| "Not found".into()))
            .push(App::find, k)
    };
    let jack = Row::new("EXT AMP jack", "What is plugged into it")
        .value(if s.has_amp { "Amplifier" } else { "Pedal" })
        .turn(App::turn_jack, 0)
        .steps();
    let raw: Vec<String> = app.pedals.raw.iter().map(|r| format!("{r}")).collect();
    let raw =
        Row::new("Readings of the inputs", "0 to 1023, for a measurement").value(raw.join(" / "));
    let any = s.knobs.iter().any(Option::is_some);
    let forget =
        Row::new("Forget them", "No input moves anything then").push(App::forget_pedals, 0);
    let rows = (0..).zip(NAMES).map(knob).chain([jack, raw]);
    rows.chain(any.then_some(forget)).collect()
}
