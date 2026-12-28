// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! `ohfw-ux`: UX mode. Our host application (`ohfw-app`: the same screens, presets, footswitches
//! and MIDI that the M4 runs) runs natively in real time behind the simulator's web page
//! (`webui`, the page `helixlt-sim run --web` serves), with the library in memory.
//!
//! For trying the user experience only: there is no sound, since sound modules are code for the
//! DSPs, and nothing is cycle-exact. Evidence comes from the simulator with the real images
//! (`helixlt-sim`, `ohfw-xtask simtest`).
//!
//! ```text
//! ohfw-ux [--web 127.0.0.1:8080] [--state DIR] [--sounds DIR]
//! ```
//!
//! Without `--state`, presets and settings are gone at the end; without `--sounds` (a directory
//! of .ohx, .ohi and .ohm files) the library holds the made-up sounds of the tests.

use ohfw_app::app::{App, Dest, Persist, RamPersist};
use ohfw_app::bench::Unit;
use ohfw_app::controls::{self, SwEv};
use ohfw_app::files::Kind;
use ohfw_app::fixture::{self, MemFiles};
use ohfw_app::midi::{self, Port};
use ohfw_gfx::{Canvas, List, HEIGHT, WIDTH};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use webui::{In, Input, Server, Status};

const MODE: &str = "UX mode: the unit's own screens and controls, without sound";
/// Panel switch held this long sends Hold (spec 06 §4.2 value 5).
const HOLD: Duration = Duration::from_secs(1);

/// Presets and settings as one file per store slot in a directory (kept between runs).
#[derive(Debug)]
struct DirPersist(PathBuf);

impl Persist for DirPersist {
    // TRLC-LINKS: REQ-FW-091, REQ-FW-093
    fn load(&mut self, slot: u16) -> Option<Vec<u8>> {
        std::fs::read(self.0.join(format!("slot-{slot:03}.bin"))).ok()
    }
    // TRLC-LINKS: REQ-FW-091, REQ-FW-093
    fn save(&mut self, slot: u16, data: &[u8]) -> bool {
        let p = self.0.join(format!("slot-{slot:03}.bin"));
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, data).is_ok() && std::fs::rename(&tmp, &p).is_ok()
    }
}

/// Press/Hold/Release/Tap from press and release edges, as the panel reports them.
#[derive(Default)]
struct Switches {
    /// index -> (pressed at, Hold sent)
    down: BTreeMap<u32, (Instant, bool)>,
}

impl Switches {
    // TRLC-LINKS: REQ-FW-060, REQ-FW-062
    fn edge(&mut self, index: u32, pressed: bool, now: Instant) -> Vec<SwEv> {
        match (pressed, self.down.contains_key(&index)) {
            (true, false) => {
                self.down.insert(index, (now, false));
                vec![SwEv::Press]
            }
            (false, true) => {
                let (_, held) = self.down.remove(&index).unwrap();
                if held {
                    vec![SwEv::Release]
                } else {
                    vec![SwEv::Release, SwEv::Tap]
                }
            }
            _ => Vec::new(),
        }
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-062
    fn holds(&mut self, now: Instant) -> Vec<u32> {
        let mut h = Vec::new();
        for (i, (at, held)) in self.down.iter_mut() {
            if !*held && now.duration_since(*at) >= HOLD {
                *held = true;
                h.push(*i);
            }
        }
        h
    }
}

/// The 16-bit x1555 frame of ohfw-gfx as 0x00RRGGBB.
// TRLC-LINKS: REQ-FW-259
fn rgb(fb: &[u16]) -> Vec<u32> {
    fb.iter()
        .map(|&p| {
            let e = |v: u16| ((v << 3) | (v >> 2)) as u32 & 0xFF;
            e((p >> 10) & 31) << 16 | e((p >> 5) & 31) << 8 | e(p & 31)
        })
        .collect()
}

/// The value after option `n` on the command line.
fn opt(args: &[String], n: &str) -> Option<String> {
    args.iter()
        .position(|a| a == n)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// Where presets and settings live.
// TRLC-LINKS: REQ-FW-091, REQ-FW-093
fn persist(dir: Option<PathBuf>) -> Result<Box<dyn Persist>, String> {
    let Some(dir) = dir else {
        return Ok(Box::new(RamPersist::default()));
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(Box::new(DirPersist(dir)))
}

// TRLC-LINKS: REQ-FW-250
fn kind(p: &Path) -> Option<Kind> {
    let x = p.extension()?.to_str()?;
    let mut all = Kind::ALL.into_iter();
    all.find(|k| k.extension().eq_ignore_ascii_case(x))
}

/// The items in `dir`, or the made-up ones.
// TRLC-LINKS: REQ-FW-250
fn library(dir: Option<PathBuf>) -> Result<MemFiles, String> {
    let Some(dir) = dir else {
        return Ok(fixture::library());
    };
    let said = |e| format!("{}: {e}", dir.display());
    let mut files = MemFiles::default();
    for f in std::fs::read_dir(&dir).map_err(said)?.flatten() {
        if let Some(k) = kind(&f.path()) {
            files.add(k, &std::fs::read(f.path()).map_err(said)?);
        }
    }
    Ok(files)
}

// TRLC-LINKS: REQ-FW-259
fn start(args: &[String]) -> Result<(), String> {
    let addr = opt(args, "--web").unwrap_or_else(|| "127.0.0.1:8080".into());
    let persist = persist(opt(args, "--state").map(PathBuf::from))?;
    let files = library(opt(args, "--sounds").map(PathBuf::from))?;
    let server = Server::start(&addr)?;
    eprintln!("ohfw-ux: {MODE}\nohfw-ux: open {}", server.url());
    let mut ux = Ux::new(persist, files);
    loop {
        ux.pass(&server, Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("ohfw-ux [--web 127.0.0.1:8080] [--state DIR] [--sounds DIR]   ({MODE})");
        return;
    }
    if let Err(e) = start(&args) {
        eprintln!("ohfw-ux: {e}");
        std::process::exit(1);
    }
}

/// The LED rings at `ms` (blinking ones lit in the first half of their period).
// TRLC-LINKS: REQ-FW-064
fn led_rings(app: &App, ms: u64) -> Vec<[f32; 3]> {
    let mut leds = vec![[0f32; 3]; 12];
    for (i, l) in app.leds().iter().enumerate() {
        let lit = l.blink == 0 || ms % l.blink as u64 * 2 < l.blink as u64;
        let ring = controls::led_of_fs(i as u8) as usize;
        if lit && ring < 12 {
            let c = |s: u32| ((l.color >> s) & 0xFF) as f32 / 255.0;
            leds[ring] = [c(0), c(8), c(16)];
        }
    }
    leds
}

/// The main loop's state between passes.
struct Ux {
    unit: Unit,
    sw: Switches,
    parser: midi::Parser,
    fb: Vec<u16>,
    redraw: bool,
    t0: Instant,
    last_draw: Instant,
    last_status: Instant,
    last_midi: Instant,
    errors: Vec<String>,
    /// DIN MIDI out not yet sent to the page.
    din: Vec<u8>,
}

impl Ux {
    // TRLC-LINKS: REQ-FW-259
    fn new(persist: Box<dyn Persist>, files: MemFiles) -> Self {
        let t0 = Instant::now();
        let app = App::new(persist, 0);
        let mut unit = Unit { app, files };
        unit.app.rescan();
        unit.start_dsps();
        Ux {
            unit,
            sw: Switches::default(),
            parser: midi::Parser::new(),
            fb: vec![0u16; WIDTH * HEIGHT],
            redraw: true,
            t0,
            last_draw: t0,
            last_status: t0,
            last_midi: t0,
            errors: Vec::new(),
            din: Vec::new(),
        }
    }

    /// One main-loop pass.
    // TRLC-LINKS: REQ-FW-259, REQ-FW-062
    fn pass(&mut self, server: &Server, now: Instant) {
        self.inbox(server, now);
        for i in self.sw.holds(now) {
            self.unit.app.switch(controls::switch(i), SwEv::Hold);
        }
        self.unit
            .pass(now.duration_since(self.t0).as_micros() as u64);
        let out = self.unit.app.take_out();
        self.midi_out(&out, server, now);
        self.redraw |= out.redraw;
        self.draw(server, now);
        self.status(server, now);
    }

    /// The page's inputs. There is nothing that could play its audio.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
    fn inbox(&mut self, server: &Server, now: Instant) {
        for m in server.take_inbox() {
            match m {
                In::Line(text) => self.lines(&text, now),
                In::File(_) => server.refuse_file("there is no sound in UX mode"),
                In::Pcm(_) | In::Mic(_) => {}
            }
        }
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
    fn lines(&mut self, text: &str, now: Instant) {
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Err(e) = self.input(line, now) {
                self.errors.push(e);
            }
        }
    }

    /// DIN out to the page in 5 ms batches (MIDI clock alone is a byte every ~20 ms).
    // TRLC-LINKS: REQ-FW-077, REQ-FW-078
    fn midi_out(&mut self, out: &ohfw_app::app::Out, server: &Server, now: Instant) {
        for (dest, m) in &out.midi {
            if matches!(dest, Dest::Din | Dest::Both) {
                m.encode(&mut self.din);
            }
        }
        if !self.din.is_empty() && now.duration_since(self.last_midi) >= Duration::from_millis(5) {
            self.last_midi = now;
            server.midi_out(&std::mem::take(&mut self.din));
        }
    }

    /// The screen (the App's full frame; at most ~60 per second).
    // TRLC-LINKS: REQ-FW-259
    fn draw(&mut self, server: &Server, now: Instant) {
        if !(self.redraw && now.duration_since(self.last_draw) >= Duration::from_millis(16)) {
            return;
        }
        self.redraw = false;
        self.last_draw = now;
        let mut l = List::default();
        ohfw_app::ui::draw(&mut l, &self.unit.app);
        l.draw(&mut Canvas::new(&mut self.fb, WIDTH));
        server.frame(WIDTH, HEIGHT, rgb(&self.fb));
    }

    /// LEDs and status, every 40 ms.
    // TRLC-LINKS: REQ-FW-064
    fn status(&mut self, server: &Server, now: Instant) {
        if now.duration_since(self.last_status) < Duration::from_millis(40) {
            return;
        }
        self.last_status = now;
        let time = now.duration_since(self.t0);
        server.status(&Status {
            kind: "native",
            mode: MODE.into(),
            time: time.as_secs_f64(),
            wall: time.as_secs_f64(),
            ratio: 1.0,
            paused: false,
            throttle: false,
            dsps: false,
            leds: led_rings(&self.unit.app, time.as_millis() as u64),
            level_in: 0.0,
            level_out: 0.0,
            voices: 0,
            file: None,
            mic: false,
            errors: std::mem::take(&mut self.errors),
            clients: server.clients(),
        });
    }

    /// One input line from the page.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
    fn input(&mut self, line: &str, now: Instant) -> Result<(), String> {
        if line.starts_with("web ") {
            return Ok(()); // simulator-only commands (pause, real-time cap, timed holds)
        }
        self.apply(webui::parse_input(line)?, now);
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062, REQ-FW-065
    fn apply(&mut self, input: Input, now: Instant) {
        match input {
            // host-read footswitch contacts 32-43, toe 44 (spec 10 §3.4); touch = panel 20-31
            Input::Footswitch { n, pressed } => self.edge(31 + n as u32, pressed, now),
            Input::Toe { pressed } => self.edge(44, pressed, now),
            Input::Switch { index, pressed } => self.edge(index as u32, pressed, now),
            Input::Touch { index, on } => self.edge(20 + index as u32, on, now),
            Input::Encoder { index, detents } => self
                .unit
                .app
                .encoder(controls::encoder(index as u32), detents),
            Input::Pedal { channel, position } => self.pedal(channel, position),
            Input::Midi(bytes) => self.midi_in(&bytes),
        }
    }

    // TRLC-LINKS: REQ-FW-060, REQ-FW-062
    fn edge(&mut self, index: u32, pressed: bool, now: Instant) {
        for ev in self.sw.edge(index, pressed, now) {
            self.unit.app.switch(controls::switch(index), ev);
        }
    }

    /// Expression inputs: 0 = ADC0 channel 7 (treadle), 1 = channel 2, 2 = channel 5.
    // TRLC-LINKS: REQ-FW-065
    fn pedal(&mut self, channel: u8, position: f32) {
        if let Some(k) = [7u8, 2, 5].iter().position(|c| *c == channel) {
            self.unit.app.pedal(k, position);
        }
    }

    // TRLC-LINKS: REQ-FW-002, REQ-FW-079
    fn midi_in(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if let Some(m) = self.parser.push(b) {
                self.unit.app.midi_in(Port::Din, m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-060, REQ-FW-062
    fn switch_values_as_the_panel_sends_them() {
        let mut s = Switches::default();
        let t = Instant::now();
        assert_eq!(s.edge(32, true, t), vec![SwEv::Press]);
        assert!(s.holds(t + Duration::from_millis(500)).is_empty());
        assert_eq!(s.edge(32, false, t), vec![SwEv::Release, SwEv::Tap]);
        s.edge(33, true, t);
        assert_eq!(s.holds(t + HOLD), vec![33]);
        assert!(s.holds(t + HOLD * 2).is_empty());
        assert_eq!(s.edge(33, false, t + HOLD * 2), vec![SwEv::Release]);
        // a second press without a release in between changes nothing
        s.edge(34, true, t);
        assert!(s.edge(34, true, t).is_empty());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-064, REQ-FW-259
    fn the_unit_starts_and_shows_its_preset() {
        let mut ux = Ux::new(Box::new(RamPersist::default()), fixture::library());
        for ms in 1..200 {
            ux.unit.pass(ms * 1000);
        }
        assert_eq!(ux.unit.app.library.modules().count(), 11);
        assert_eq!(led_rings(&ux.unit.app, 0).len(), 12);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-259
    fn frame_colours() {
        assert_eq!(
            rgb(&[0x7C00, 0x03E0, 0x001F, 0]),
            vec![0xFF0000, 0x00FF00, 0x0000FF, 0]
        );
    }
}
