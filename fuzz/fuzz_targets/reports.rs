// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A DSP that runs hostile code may report anything. The host must not panic, keep more than a
//! limit, write to the drive or the stored presets, or pass damaged values on over USB and MIDI;
//! and with both DSPs started again and honest, a preset must play.
//!
//! The input is a list of steps: a report, a flood of reports, messages taken in silence, time
//! that passes, what the player does, a DSP that stops or stays down. See [`Attack::step`].
#![no_main]
use libfuzzer_sys::fuzz_target;
use ohfw_app::app::nav::Page;
use ohfw_app::app::store::SETTINGS;
use ohfw_app::app::{App, Persist, RamPersist};
use ohfw_app::bench::{drain, Unit};
use ohfw_app::editor::{Editor, Identity};
use ohfw_app::engine::wire::msg;
use ohfw_app::engine::{TAG_ACK, TAG_PIECE, TAG_RES};
use ohfw_app::files::{File, Kind};
use ohfw_app::fixture;
use ohfw_app::preset::{Data, SourceRoute, DRUMS, GUITAR, KEYS};
use ohfw_app::ui;
use ohfw_proto::ohep;
use ohfw_screen::samples::{self, Sample};
use ohfw_screen::List;
use std::cell::RefCell;
use std::rc::Rc;

/// Messages that may wait for the DSPs at most: live ones, a preset's data and its graph.
const MAX_MESSAGES: usize = 8192;
/// Reports the link keeps for one pass.
const FLOOD: usize = 256;
/// The presets the player changes between.
const PRESETS: u16 = 3;

const REPORTS: [u32; 10] = [
    msg::HELLO,
    msg::ACK,
    msg::LOAD,
    msg::TUNER,
    msg::STEP,
    msg::LOOPER,
    msg::GRAPH_LIVE,
    msg::NODE_METERS,
    msg::NODE_EVENT,
    msg::NODE_FAULT,
];

/// Words that code gets wrong: not a number, infinite, huge, tiny, the ends of the integers, tags.
const WORDS: [u32; 16] = [
    0x7FC0_0000,
    0x7F80_0000,
    0xFF80_0000,
    0x7F7F_FFFF,
    0xFF7F_FFFF,
    0x0000_0001,
    0x3F80_0000,
    0xBF80_0000,
    0x7FFF_FFFF,
    0x8000_0000,
    u32::MAX,
    TAG_ACK,
    TAG_RES | 1,
    TAG_ACK | TAG_RES | 33,
    TAG_ACK | TAG_RES | TAG_PIECE | 1,
    0xFFFF,
];

const PAGES: [Page; 8] = [
    Page::Home,
    Page::Edit,
    Page::Tuner,
    Page::Sequencer,
    Page::Looper,
    Page::Mixer,
    Page::Presets,
    Page::Snapshots,
];

/// Storage that keeps the numbers of the slots written.
#[derive(Clone, Debug, Default)]
struct Watched(Rc<RefCell<(RamPersist, Vec<u16>)>>);

impl Persist for Watched {
    // TRLC-LINKS: REQ-FW-232
    fn load(&mut self, slot: u16) -> Option<Vec<u8>> {
        self.0.borrow_mut().0.load(slot)
    }
    // TRLC-LINKS: REQ-FW-232
    fn save(&mut self, slot: u16, data: &[u8]) -> bool {
        let mut kept = self.0.borrow_mut();
        kept.1.push(slot);
        kept.0.save(slot, data)
    }
}

/// The fuzzer's bytes; zeros when they are used up.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    // TRLC-LINKS: REQ-FW-231
    fn u8(&mut self) -> u8 {
        let Some((first, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        *first
    }
    /// A small number, one of [`WORDS`], or any word.
    // TRLC-LINKS: REQ-FW-231
    fn word(&mut self) -> u32 {
        match self.u8() {
            n @ 0..=127 => n.into(),
            n @ 128..=191 => WORDS[n as usize % WORDS.len()],
            _ => u32::from_le_bytes([(); 4].map(|()| self.u8())),
        }
    }
}

/// The files of the drive.
type Drive = Vec<(File, Vec<u8>)>;

/// A unit in use, with an editor connected to it.
struct Attack {
    u: Unit,
    ed: Editor,
    stored: Watched,
    /// The drive before the attack.
    drive: Drive,
}

/// Three presets: an effect chain with an impulse response and a source, instruments, and a sound
/// that has the whole unit.
// TRLC-LINKS: REQ-FW-231
fn unit(stored: &Watched) -> Unit {
    let mut files = fixture::library();
    let whole = fixture::whole_unit(fixture::module(&samples::PIANO), "Grand");
    files.add(Kind::Module, &whole);
    let app = App::new(Box::new(stored.clone()), 0);
    let mut u = Unit { app, files };
    u.app.rescan();
    while u.app.library.is_scanning() {
        u.app.service(&mut u.files);
    }
    u.start_dsps();
    u.wait(10);
    let grand = Sample {
        name: "Grand",
        ..samples::PIANO
    };
    let chain = [&samples::TRACKER, &samples::DRIVE, &samples::IRCAB];
    let chain = chain.map(|s| (GUITAR, s));
    let band = [(DRUMS, &samples::DRUMS), (KEYS, &samples::PIANO)];
    let presets: [&[(u8, &Sample)]; PRESETS as usize] =
        [&[&chain[..], &band].concat(), &band, &[(KEYS, &grand)]];
    for (n, sounds) in (0..PRESETS).zip(presets) {
        u.app.load_preset(n);
        u.wait(10);
        sounds.iter().for_each(|(part, s)| u.add(*part, s));
        finish(&mut u);
        u.app.save_preset(n);
    }
    u.app.load_preset(0);
    u.wait(100);
    u
}

/// What the player adds to a preset: a response for the cabinet, the source's route, two patterns.
// TRLC-LINKS: REQ-FW-231
fn finish(u: &mut Unit) {
    let ir = u
        .app
        .library
        .items()
        .iter()
        .find(|i| i.title == "Warm 1x15");
    let (item, name) = ir.map(|i| (i.id, i.title.clone())).expect("a response");
    if let Some(b) = u.app.preset.block_mut((GUITAR, 2)) {
        b.data = vec![Data {
            param: 0,
            item,
            name,
        }];
    }
    u.app.preset.source = SourceRoute {
        plays: Some(KEYS),
        channel: 1,
    };
    let first = u.app.preset.drums.patterns[0].clone();
    u.app.preset.drums.patterns.push(first);
    u.app.preset.drums.chain = vec![0, 1];
}

/// What a DSP says of its stop: the function (bits 4 to 6 of `how`) and the slot of the node, or none.
// TRLC-LINKS: REQ-FW-231
fn stopped_node(how: u8, b: &mut Bytes) -> u32 {
    match u32::from(how >> 4 & 7) {
        0 | 7 => 0,
        function => function << 8 | u32::from(b.u8()),
    }
}

impl Attack {
    // TRLC-LINKS: REQ-FW-231
    fn new() -> Self {
        let stored = Watched::default();
        let u = unit(&stored);
        let mut ed = Editor::new(Identity::default());
        ed.connected(&u.app);
        let drive = u.files.files.clone();
        let mut a = Attack {
            u,
            ed,
            stored,
            drive,
        };
        a.ask(ohep::ty::METER_SUBSCRIBE, &50u16.to_le_bytes());
        a.stored.0.borrow_mut().1.clear();
        a
    }

    /// A request of the editor.
    // TRLC-LINKS: REQ-FW-231
    fn ask(&mut self, ty: u16, payload: &[u8]) {
        let mut f = vec![0; ohep::HEADER + payload.len() + ohep::TRAILER];
        ohep::build(&mut f, (0, ty, 1), payload);
        let at = (&mut self.u.app, &mut self.u.files);
        let answer = self.ed.handle(&f, at).expect("an answer");
        ohep::parse(&answer).expect("a whole frame");
    }

    /// One step of the input.
    // TRLC-LINKS: REQ-FW-231
    fn step(&mut self, b: &mut Bytes) {
        let how = b.u8();
        let dsp = usize::from(how >> 7);
        match how & 7 {
            0..=2 => self.report(dsp, b, 1),
            3 => self.report(dsp, b, FLOOD),
            4 => self.silent(dsp, b.u8()),
            5 => {
                let ms = u64::from(b.u8()) * 10;
                self.pass(ms);
            }
            6 => self.player(b.u8()),
            _ if how & 8 != 0 => self.down(dsp),
            _ => self.stop(dsp, stopped_node(how, b)),
        }
    }

    /// The same report `n` times; the last word counts when the bytes say so.
    // TRLC-LINKS: REQ-FW-231
    fn report(&mut self, dsp: usize, b: &mut Bytes, n: usize) {
        let how = b.u8();
        let id = REPORTS.get(usize::from(how & 15)).copied();
        let id = id.unwrap_or_else(|| b.word());
        let len = usize::from(b.u8() % 14);
        let mut words: Vec<u32> = (0..len).map(|_| b.word()).collect();
        for _ in 0..n {
            self.u.app.report(dsp, (id, &words));
            if let Some(w) = words.last_mut().filter(|_| how & 16 != 0) {
                *w = w.wrapping_add(1);
            }
        }
    }

    /// A DSP takes `n` messages and answers none.
    // TRLC-LINKS: REQ-FW-231
    fn silent(&mut self, dsp: usize, n: u8) {
        for _ in 0..n {
            if self.u.app.engine.next(dsp, &mut self.u.files).is_none() {
                return;
            }
            self.u.app.engine.sent(dsp);
        }
    }

    // TRLC-LINKS: REQ-FW-231
    fn player(&mut self, n: u8) {
        let app = &mut self.u.app;
        match n {
            0..=2 => app.load_preset(u16::from(n) % PRESETS),
            3 => app.set_playing(!app.engine.transport.play),
            4 => {
                honest(&mut self.u);
            }
            5 => app.sounds_on(),
            n => app.open(PAGES[usize::from(n) % PAGES.len()]),
        }
    }

    /// A DSP stops and does not start again yet.
    // TRLC-LINKS: REQ-FW-231
    fn down(&mut self, dsp: usize) {
        self.u.app.stopped(dsp);
        self.u.app.not_started(dsp);
    }

    /// The host starts a DSP again that has failed. The DSP names the function (high byte) and the slot of
    /// the node in which it stopped; 0 for none.
    // TRLC-LINKS: REQ-FW-231
    fn stop(&mut self, dsp: usize, node: u32) {
        self.u.app.stopped(dsp);
        self.u
            .app
            .report(dsp, (msg::HELLO, &[0, 0, 0, 0, 0, 0, 0, node]));
    }

    /// `ms` pass in the main loop, while the DSPs take nothing. The host starts one again that has failed.
    // TRLC-LINKS: REQ-FW-231
    fn pass(&mut self, ms: u64) {
        self.u.app.tick(self.u.app.now + 1000 * ms);
        let failed = [0, 1].map(|dsp| self.u.app.has_failed(dsp));
        (0..2)
            .filter(|dsp| failed[*dsp])
            .for_each(|dsp| self.stop(dsp, 0));
        self.u.app.service(&mut self.u.files);
        let at = (&mut self.u.app, &mut self.u.files);
        if let Some(f) = self.ed.service(at) {
            check_event(&f);
        }
        self.check();
    }

    /// What holds after every pass.
    // TRLC-LINKS: REQ-FW-231, REQ-FW-232
    fn check(&mut self) {
        let app = &mut self.u.app;
        let mut l = List::default();
        ui::draw(&mut l, app);
        let blocks = app.preset.blocks().count();
        let r = &app.readings;
        // (the marks of the old preset stay while the modules of the new one are opened)
        let is_opening = app.loaded().is_none();
        assert!(is_opening || (r.meters.len() <= blocks && r.faults.len() <= blocks));
        assert!(r.trouble.len() <= FLOOD, "trouble without limit");
        for (_, m) in app.take_out().midi {
            let mut b = Vec::new();
            m.encode(&mut b);
            let is_whole = b[0] >= 0x80 && b[1..].iter().all(|b| *b < 0x80);
            assert!(is_whole, "{m:?}");
        }
        let written = &self.stored.0.borrow().1;
        assert!(written.iter().all(|s| *s == SETTINGS), "{written:?}");
    }

    /// Both DSPs are started again and behave: the player's preset plays.
    // TRLC-LINKS: REQ-FW-231
    fn recover(&mut self) {
        let waiting = honest(&mut self.u);
        assert!(waiting <= MAX_MESSAGES, "{waiting} messages waited");
        (0..2).for_each(|dsp| self.stop(dsp, 0));
        self.u.wait(100);
        self.u.app.load_preset(0);
        self.u.wait(1000);
        let app = &self.u.app;
        assert!(app.engine.is_up() && !app.engine.is_loading());
        assert_eq!(app.loaded(), Some(Ok(())));
        assert_eq!(app.preset_index, 0);
        assert!(self.u.files.files == self.drive, "the drive has changed");
        self.pass(10);
    }
}

/// The DSPs take all that waits and answer as they should; the number of messages.
// TRLC-LINKS: REQ-FW-231
fn honest(u: &mut Unit) -> usize {
    drain(&mut u.app.engine, &mut u.files)
        .iter()
        .map(Vec::len)
        .sum()
}

/// A frame for the studio is whole, and its meters are numbers.
// TRLC-LINKS: REQ-FW-231
fn check_event(f: &[u8]) {
    let (h, p) = ohep::parse(f).expect("a whole frame");
    if h.ty != ohep::ty::METER {
        return;
    }
    let (head, meters) = p.split_at(10);
    let n = usize::from(u16::from_le_bytes([head[8], head[9]]));
    assert_eq!(meters.len(), 7 * n);
    for m in meters.chunks_exact(7) {
        let v = f32::from_le_bytes([m[3], m[4], m[5], m[6]]);
        assert!(!v.is_nan(), "a meter is not a number");
    }
}

fuzz_target!(|data: &[u8]| {
    let mut a = Attack::new();
    let mut b = Bytes(data);
    while !b.0.is_empty() {
        a.step(&mut b);
    }
    a.pass(10);
    a.recover();
});
