// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The unit without its hardware, for tests and the PC tools: the application, a library in
//! memory, and DSPs that take everything.
use crate::app::nav::Page;
use crate::app::{App, RamPersist};
use crate::controls::{Control, SwEv};
use crate::engine::wire::{msg, op, Msg};
use crate::engine::{Engine, TAG_RES};
use crate::fixture::{self, MemFiles};
use crate::module::Signer;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use ohfw_screen::samples::Sample;

/// DSP `dsp` takes a message: resources are confirmed and a graph is live at once.
// TRLC-LINKS: REQ-FW-010, REQ-FW-283
pub fn take(engine: &mut Engine, dsp: usize, m: &Msg) {
    engine.sent(dsp);
    engine.ports[dsp].settled();
    if m.operands[0] & TAG_RES != 0 {
        engine.report(dsp, msg::ACK, &[m.operands[0], m.op as u32, 0]);
    }
}

/// Everything that waits for the DSPs, one message of each in turn; a graph sent is live at once.
// TRLC-LINKS: REQ-FW-010
pub fn drain(engine: &mut Engine, files: &mut MemFiles) -> [Vec<Msg>; 2] {
    let mut out = [Vec::new(), Vec::new()];
    loop {
        let sent = [0, 1].map(|d| {
            let m = engine.next(d, files).cloned();
            m.inspect(|m| take(engine, d, m))
        });
        if sent.iter().all(Option::is_none) {
            return out;
        }
        out.iter_mut().zip(sent).for_each(|(o, m)| o.extend(m));
    }
}

/// The unit without its hardware.
#[derive(Debug)]
pub struct Unit {
    pub app: App,
    pub files: MemFiles,
}

impl Default for Unit {
    // TRLC-LINKS: REQ-FW-250
    fn default() -> Self {
        Unit::new()
    }
}

impl Unit {
    /// With all sample modules, both DSPs running and the library read.
    // TRLC-LINKS: REQ-FW-250
    pub fn new() -> Unit {
        Unit::with(fixture::library())
    }
    // TRLC-LINKS: REQ-FW-250
    pub fn with(files: MemFiles) -> Unit {
        let mut app = App::new(Box::new(RamPersist::default()), 0);
        // as a player has set it; what a new unit does has tests of its own
        (app.settings.volume, app.settings.is_full) = (Some(0), true);
        app.engine.is_full = true;
        #[cfg(not(target_os = "none"))]
        app.engine.unlock_full_level();
        (0..2).for_each(|dsp| app.engine.starting(dsp));
        let mut u = Unit { app, files };
        u.app.rescan();
        while u.app.library.is_scanning() {
            u.app.service(&mut u.files);
        }
        u.allow_unsigned();
        u.start_dsps();
        // the first graph, and then the volume that comes in; a pause is no silence of the DSPs
        u.wait(20);
        u.pass(u.app.now + 1_000_000);
        u
    }
    /// DSP `dsp` has bypassed the node in `slot` of the graph sent last.
    // TRLC-LINKS: REQ-FW-257
    pub fn fault(&mut self, (dsp, slot): (usize, u32), reason: u32) {
        let graph = self.app.engine.now.route.graph_tag();
        let words = [slot, reason, 0, graph];
        self.app.report(dsp, (msg::NODE_FAULT, &words));
    }
    /// As if the player had allowed every sound that nobody has signed.
    // TRLC-LINKS: REQ-FW-414
    pub fn allow_unsigned(&mut self) {
        let modules = self.app.library.modules();
        let unsigned = modules.filter(|(_, m)| m.signer == Signer::None);
        let ids: Vec<_> = unsigned.map(|(i, _)| i.id).collect();
        self.app.settings.allowed.extend(ids);
        self.app.reload();
    }
    /// Both DSPs say hello.
    // TRLC-LINKS: REQ-FW-050
    pub fn start_dsps(&mut self) {
        self.app.report(0, (msg::HELLO, &[0; 8]));
        self.app.report(1, (msg::HELLO, &[0; 8]));
    }
    /// `ms` of time in passes of 10 ms; what was sent to the DSPs.
    // TRLC-LINKS: REQ-FW-010
    pub fn wait(&mut self, ms: u64) -> [Vec<Msg>; 2] {
        let mut out = [Vec::new(), Vec::new()];
        for _ in 0..ms.div_ceil(10) {
            let [one, two] = self.pass(self.app.now + 10_000);
            out[0].extend(one);
            out[1].extend(two);
        }
        out
    }
    /// The tuner reports these pitches and confidences, one every 50 ms.
    // TRLC-LINKS: REQ-FW-070
    pub fn hears(&mut self, readings: &[(f32, f32)]) {
        for (hz, confidence) in readings {
            let report = [hz.to_bits(), 0, 0, confidence.to_bits()];
            self.app.report(0, (msg::TUNER, &report));
            self.wait(50);
        }
    }
    /// One pass of the main loop at `now` µs; what was sent to the DSPs.
    // TRLC-LINKS: REQ-FW-010
    pub fn pass(&mut self, now: u64) -> [Vec<Msg>; 2] {
        let unclean = [0, 1].map(|dsp| self.app.is_unclean(dsp));
        for dsp in (0..2).filter(|dsp| unclean[*dsp]) {
            self.app.stopped(dsp);
        }
        self.app.tick(now);
        self.app.service(&mut self.files);
        let sent = drain(&mut self.app.engine, &mut self.files);
        for (dsp, msgs) in sent.iter().enumerate() {
            if msgs.iter().any(|m| m.op == op::GRAPH_END) {
                self.app.report(dsp, (msg::GRAPH_LIVE, &[0; 3]));
            }
            if unclean[dsp] {
                self.app.report(dsp, (msg::HELLO, &[0; 8]));
            }
        }
        sent
    }
    // TRLC-LINKS: REQ-FW-062
    pub fn press(&mut self, c: Control) {
        self.app.switch(c, SwEv::Press);
        self.app.switch(c, SwEv::Release);
        self.app.switch(c, SwEv::Tap);
    }
    /// Push the line of the page that starts with `title`.
    // TRLC-LINKS: REQ-FW-062
    pub fn choose(&mut self, title: &str) {
        let titles: Vec<String> = self.app.rows().into_iter().map(|r| r.title).collect();
        let at = titles.iter().position(|t| t.starts_with(title));
        assert!(at.is_some(), "no {title} in {titles:?}");
        self.app.nav.list = at.unwrap_or(0);
        self.press(Control::JoyPush);
        self.wait(10);
    }
    /// Add a sample's sound to a part, as a player does.
    // TRLC-LINKS: REQ-FW-255
    pub fn add(&mut self, part: u8, s: &Sample) {
        self.app.open(Page::Home);
        let n = self.app.preset.parts[part as usize].len();
        self.app.select((part, n as u8));
        self.press(Control::JoyPush);
        self.choose(s.name);
        self.until_loaded();
    }
    /// Passes in which no time goes by and nothing is sent, until the preset is loaded or refused.
    // TRLC-LINKS: REQ-FW-255
    pub fn until_loaded(&mut self) {
        let mut passes = 0;
        while self.app.loaded().is_none() {
            assert!(passes < 100, "the preset is never loaded");
            self.app.service(&mut self.files);
            passes += 1;
        }
    }
    // TRLC-LINKS: REQ-FW-259
    pub fn message(&self) -> String {
        let m = self.app.message.as_ref();
        m.map_or(String::new(), |m| m.0.clone())
    }
    /// Titles of the preset's sounds, part by part.
    // TRLC-LINKS: REQ-FW-255
    pub fn sounds(&self) -> [Vec<String>; 3] {
        [0u8, 1, 2].map(|p| {
            let n = self.app.preset.parts[p as usize].len() as u8;
            (0..n).map(|i| self.app.block_title((p, i))).collect()
        })
    }
}
