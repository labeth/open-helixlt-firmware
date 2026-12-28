// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the player sees: the display and the lights.
use crate::{log, svc};
use alloc::string::String;
use helixlt_bsp::board::lcd;
use helixlt_bsp::host::panel::State;
use helixlt_bsp::panel_link::{LedCommand, LedMode, Message};
use lpc43xx_hal::lcd::Lcd;
use ohfw_app::app::{App, Led};
use ohfw_app::controls;
use ohfw_app::ui;
use ohfw_gfx::{Align, Canvas, Color, Font, List, Rect, Screen, WIDTH};

pub const FB: [u32; 2] = [0x2860_0000, 0x2860_0000 + lcd::FRAME_BYTES as u32];

/// Drawing in one pass, in the units of [`Canvas::cost`]: well under the 2 ms of a pass.
const DRAW_BUDGET: u32 = 4_000;
/// The panel is asked with a light after so long without a message to it, µs.
const ASK_US: u64 = 1_000_000;

// TRLC-LINKS: REQ-FW-259
fn frame(i: usize) -> &'static mut [u16] {
    // SAFETY: the two frame buffers are SDRAM reserved by memory.x; the LCD reads the shown
    // one while the loop draws only into the hidden one.
    unsafe { core::slice::from_raw_parts_mut(FB[i] as *mut u16, lcd::WIDTH * lcd::HEIGHT) }
}

/// The unit's name and a line about what it is doing, into buffer `i`.
// TRLC-LINKS: REQ-FW-068
pub fn splash(i: usize, line: &str) {
    splash_lines(i, &[line]);
}

/// [`splash`] with a few lines.
// TRLC-LINKS: REQ-FW-068, REQ-FW-383
pub fn splash_lines(i: usize, lines: &[&str]) {
    let mut l = List::default();
    l.fill(Rect::SCREEN, Color::hex(0x0B0D12));
    let name = Rect::new((0, 170), (800, 60));
    let title = (Font::Xl, Color::hex(0xF4F6FA), Align::Center);
    l.text_in(name, title, "open helix");
    let note = (Font::M, Color::hex(0xA9B1C2), Align::Center);
    for (n, line) in (0..).zip(lines) {
        l.text_in(Rect::new((0, 250 + 40 * n), (800, 40)), note, line);
    }
    l.draw(&mut Canvas::new(frame(i), WIDTH));
}

// TRLC-LINKS: REQ-FW-064
// ENGMODEL-LINKS: IF-FW-PANEL-LINK, DO-FW-PANEL-MESSAGE
fn command(fs: usize, l: Led) -> LedCommand {
    let mode = match l {
        Led { color: 0, .. } => LedMode::Off,
        Led { blink: 0, .. } => LedMode::On,
        _ => LedMode::BlinkFree,
    };
    LedCommand {
        index: controls::led_of_fs(fs as u8),
        mode,
        period: l.blink as u32,
        colour: LedCommand::rgb(l.color),
    }
}

pub struct Display {
    lcd: Lcd,
    screen: Screen,
    shown: usize,
    pub redraw: bool,
    /// A frame is being drawn.
    drawing: bool,
    frames: u32,
    lights: [Option<Led>; 12],
    /// When a light goes out again although none has changed, µs.
    ask: u64,
    message: Option<(String, u64)>,
    /// The string that the tuner showed last.
    string: Option<usize>,
}

impl Display {
    // TRLC-LINKS: REQ-FW-259, REQ-FW-064
    pub fn new(lcd: Lcd) -> Self {
        Display {
            lcd,
            screen: Screen::default(),
            shown: 1,
            redraw: true,
            drawing: false,
            frames: 0,
            lights: [None; 12],
            ask: 0,
            message: None,
            string: None,
        }
    }

    /// The panel has started: it shows no light.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-067, REQ-FW-356
    pub fn panel_started(&mut self) {
        self.lights = [None; 12];
    }

    /// The display's share of a pass: find what changed, or draw a part of it into the hidden
    /// buffer. A frame is shown when all of it is drawn; what changes meanwhile comes with the
    /// next one.
    // TRLC-LINKS: REQ-FW-259
    pub fn draw(&mut self, app: &App) {
        if !self.drawing {
            return self.begin(app);
        }
        let hidden = self.shown ^ 1;
        if self.screen.step(hidden, frame(hidden), DRAW_BUDGET) {
            self.lcd.swap(FB[hidden]);
            self.shown = hidden;
            self.drawing = false;
            self.frames += 1;
            log!("frame {} page {:?}", self.frames, app.nav.page);
        }
    }

    // TRLC-LINKS: REQ-FW-259
    fn begin(&mut self, app: &App) {
        if self.redraw && self.lcd.swap_done() {
            self.redraw = false;
            ui::draw(&mut self.screen.list, app);
            self.screen.update();
            self.drawing = self.screen.pending(self.shown) > 0;
        }
    }

    /// One changed light, at the panel link's pace. When nothing has changed for a while, one that does not blink
    /// goes out again: only a message shows whether the panel still listens. One that has started again by itself
    /// may wait in its bootloader, with its line as the link expects it.
    // TRLC-LINKS: REQ-FW-064, REQ-FW-067, REQ-FW-356
    // ENGMODEL-LINKS: IF-FW-PANEL-LINK, DO-FW-PANEL-MESSAGE
    pub fn light(&mut self, app: &App) {
        let running = svc::with(|s| matches!(s.link.state, State::Running { .. }));
        if running != Some(true) {
            return;
        }
        let mut want = app.leds().into_iter().enumerate();
        let changed = want.clone().find(|(i, l)| self.lights[*i] != Some(*l));
        let again = || want.find(|(_, l)| app.now >= self.ask && l.blink == 0);
        let Some((i, l)) = changed.or_else(again) else {
            return;
        };
        let m = Message::Led(command(i, l));
        if svc::with(|s| s.link.try_send(&s.timer, &m)) == Some(true) {
            self.ask = app.now + ASK_US;
            if self.lights[i].replace(l) != Some(l) {
                log!("led {} {:06x} {}", i, l.color, l.blink);
            }
        }
    }

    /// New messages on the screen and the string that the tuner shows go into the log too.
    // TRLC-LINKS: REQ-FW-024
    pub fn log_shown(&mut self, app: &App) {
        self.log_string(app.string());
        if app.message != self.message {
            self.message = app.message.clone();
            if let Some((text, _)) = &self.message {
                log!("message {text}");
            }
        }
    }

    // TRLC-LINKS: REQ-FW-024
    fn log_string(&mut self, now: Option<usize>) {
        if now == self.string {
            return;
        }
        self.string = now;
        match now {
            Some(note) => log!("tuner note {note}"),
            None => log!("tuner without a note"),
        }
    }
}
