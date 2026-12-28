// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The main loop: each pass feeds the application with inputs, gives every part a small share
//! of time, and carries out the effects.
use crate::boot::Retry;
use crate::console::con;
use crate::display::Display;
use crate::dsp::Dsps;
use crate::inputs::Inputs;
use crate::storage::{self, Files};
use crate::usbside::{Sectors, UsbSide};
use crate::{log, m0, svc};
use core::sync::atomic::Ordering;
use helixlt_bsp::panel_link::Message;
use lpc43xx_hal::mailbox::{self, Dir as MbDir, Mailbox};
use lpc43xx_hal::timer::MicroTimer;
use ohfw_app::app::{App, Sys};
use ohfw_app::engine::Event;
use ohfw_proto::mbox;

/// A pass may take this long (knob to sound; the display is drawn in parts to fit), and the
/// next one must start within the deadline (the 10 ms look at the footswitches slips by one
/// period at most).
const PASS_BUDGET_US: u64 = 2_000;
const DEADLINE_US: u64 = 20_000;
/// The same while a DSP starts.
const BOOT_DEADLINE_US: u64 = 10_000;
/// Messages of the M0 taken in one pass. One carries up to 128 MIDI events.
const MESSAGES: usize = 2;

/// 64-bit microseconds from the 32-bit counter of TIMER0.
pub struct Clock {
    pub timer: &'static MicroTimer,
    last: u32,
    high: u64,
}

impl Clock {
    // TRLC-LINKS: REQ-FW-072
    pub fn new(timer: &'static MicroTimer) -> Self {
        Clock {
            timer,
            last: 0,
            high: 0,
        }
    }
    // TRLC-LINKS: REQ-FW-072, REQ-FW-073, REQ-FW-077
    pub fn now(&mut self) -> u64 {
        let n = self.timer.now_us();
        if n < self.last {
            self.high += 1 << 32;
        }
        self.last = n;
        self.high | n as u64
    }
}

/// How long the passes take, for the log.
#[derive(Default)]
pub struct Timing {
    last: u64,
    writes: u32,
    /// A DSP is being started.
    pub is_boot: bool,
    gap_max: u64,
    pass_max: u64,
}

/// What the loop works on.
pub struct Main {
    pub clock: Clock,
    pub mb: Option<Mailbox>,
    pub app: App,
    pub files: Files,
    pub usb: UsbSide,
    pub inputs: Inputs,
    pub dsps: Option<Dsps>,
    pub display: Display,
    pub state: State,
}

/// What the loop remembers.
#[derive(Default)]
pub struct State {
    pub time: Timing,
    /// When a DSP that stopped may be started again.
    pub retry: [Retry; 2],
    /// Late blocks each DSP has reported.
    late: [u32; 2],
    missed: [u32; 2],

    last_status: Option<u64>,
    ticks_over: u32,
    /// The library's change that the log has.
    library: u32,
    m0_fault: bool,
    panel_version: Option<u32>,
    watchdog_reset: bool,
}

impl State {
    // TRLC-LINKS: REQ-FW-024
    pub fn new(watchdog_reset: bool) -> Self {
        State {
            watchdog_reset,
            ..State::default()
        }
    }
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-083
fn word(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]])
}

impl Main {
    // TRLC-LINKS: REQ-FW-073, REQ-FW-077, REQ-FW-091, REQ-FW-093, REQ-FW-286
    pub fn pass(&mut self) {
        let now = self.clock.now();
        self.check_gap(now);
        if let Some(c) = con() {
            c.drain();
        }
        self.app.tick(now);
        self.panel();
        self.inputs.poll(&mut self.app, self.clock.timer);
        self.mailbox();
        let inputs = self.clock.now();
        if !self.app.engine.is_switching() {
            self.app.service(&mut self.files);
            self.log_library();
            self.editor();
        }
        let library = self.clock.now();
        self.link();
        self.effects();
        let links = self.clock.now();
        if !self.app.engine.is_switching() {
            self.display.light(&self.app);
            self.display.draw(&self.app);
        }
        let screen = self.clock.now();
        self.status(now);
        self.check_budget([now, inputs, library, links, screen]);
        // Everything the loop serves is queued by the 100 µs service interrupt or due in 10 ms
        // or more, so sleeping until the next interrupt delays work by one tick at most.
        cortex_m::asm::wfi();
    }

    /// The panel's messages, received by the service interrupt.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062, REQ-FW-064, REQ-FW-067, REQ-FW-356
    // ENGMODEL-LINKS: IF-FW-PANEL-LINK, DO-FW-PANEL-MESSAGE
    fn panel(&mut self) {
        while let Some(m) = svc::next_message() {
            match m {
                Message::Ready { version } => {
                    log!("panel ready, version {version:#010x}");
                    self.state.panel_version = Some(version);
                    self.display.panel_started();
                    self.app.panel_started();
                }
                Message::Input(e) => self.inputs.panel(&mut self.app, e),
                Message::Led(_) => {}
            }
        }
    }

    /// Messages of the M0. Under a flood of USB MIDI it sends as fast as they are taken here,
    /// so a pass takes a few only.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-083
    // ENGMODEL-LINKS: IF-FW-MAILBOX
    fn mailbox(&mut self) {
        let mut buf = [0u8; mailbox::MAX_PAYLOAD];
        for _ in 0..MESSAGES {
            let Some(mb) = &self.mb else { return };
            let Ok(Some((ty, n))) = mb.recv(MbDir::M0ToM4, &mut buf) else {
                return;
            };
            let n = n.min(buf.len());
            self.message(ty, &buf[..n]);
        }
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-083
    // ENGMODEL-LINKS: DO-FW-MAILBOX-MESSAGE
    fn message(&mut self, ty: u16, b: &[u8]) {
        match (ty, b.len()) {
            (mbox::MIDI_IN, _) => self.inputs.usb_midi(&mut self.app, b),
            (mbox::USB_STATE, 1..) => self.usb_state(b[0]),
            (mbox::EDITOR_RX, 4) => self.usb.received(word(b, 0) as usize),
            (mbox::EDITOR_TX_DONE, _) => self.usb.sent(),
            (mbox::MSC_READ | mbox::MSC_WRITE, 8) => self.sectors(ty, b),
            (mbox::MSC_EJECT, _) => self.drive(false),
            _ => {}
        }
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-494
    fn usb_state(&mut self, state: u8) {
        if let Some(mb) = &self.mb {
            self.usb.state(mb, (state, &self.app));
        }
    }

    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    // ENGMODEL-LINKS: DO-FW-DRIVE-SECTOR
    fn sectors(&mut self, ty: u16, b: &[u8]) {
        let req = Sectors {
            write: ty == mbox::MSC_WRITE,
            lba: word(b, 0),
            count: word(b, 1),
        };
        if let Some(mb) = &self.mb {
            self.usb.sectors(req, (mb, &self.files));
        }
    }

    // TRLC-LINKS: REQ-FW-083, REQ-FW-085
    fn drive(&mut self, on: bool) {
        if let Some(mb) = &self.mb {
            self.usb.drive(mb, (&mut self.app, &mut self.files, on));
        }
    }

    /// The library after a scan or another change.
    // TRLC-LINKS: REQ-FW-024
    fn log_library(&mut self) {
        let l = &self.app.library;
        if l.changes() == self.state.library || l.is_scanning() {
            return;
        }
        self.state.library = l.changes();
        log!("library {} items", l.items().len());
        for (file, why) in l.refused() {
            log!("library refused {file}: {why:?}");
        }
    }

    // TRLC-LINKS: REQ-FW-012
    fn editor(&mut self) {
        if let Some(mb) = &self.mb {
            self.usb.service(mb, (&mut self.app, &mut self.files));
        }
    }

    /// The DSPs' links: their reports into the application, its messages out.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-052, REQ-FW-266, REQ-FW-295, REQ-FW-309, REQ-FW-336, REQ-FW-410
    // ENGMODEL-LINKS: IF-FW-DSP-LINK, TR-LINK-WATCHDOG, STATE-LINK-DEAD
    fn link(&mut self) {
        let Some(dsps) = &mut self.dsps else { return };
        let app = &self.app;
        for dsp in (0..2).filter(|&d| app.has_failed(d) || app.is_unclean(d)) {
            dsps.give_up(dsp);
        }
        dsps.receive(self.clock.timer.now_us());
        for dsp in 0..2 {
            dsps.log_changes(dsp);
            if dsps.take_stop(dsp) {
                stopped(&mut self.app, dsp);
            }
            for (id, payload) in dsps.take_reports(dsp) {
                let e = self.app.report(dsp, (id, &payload));
                log_event(dsp, e);
                let s = &mut self.state;
                log_load((dsp, e), (&mut s.late[dsp], &mut s.missed[dsp]));
            }
        }
        // with both answers known the two graphs go out together
        for dsp in 0..2 {
            send((dsps, dsp), (&mut self.app, &mut self.files));
        }
        self.log_loading();
    }

    /// How long a preset took from the request until both DSPs play it.
    // TRLC-LINKS: REQ-FW-024, REQ-FW-269
    fn log_loading(&mut self) {
        if let Some(t) = self.app.readings.load_time.take() {
            let (n, name) = (self.app.preset_index + 1, &self.app.preset.name);
            log!("number {n}, preset '{name}' plays after {t} us");
        }
    }

    /// Carry out what the application asks for.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-077, REQ-FW-078, REQ-FW-081, REQ-FW-083
    fn effects(&mut self) {
        let out = self.app.take_out();
        self.display.redraw |= out.redraw;
        let to = (self.mb.as_ref(), self.app.now);
        self.inputs.send_midi(&out.midi, to);
        for s in out.sys {
            log!("system {s:?}");
            self.system(s);
        }
        self.display.log_shown(&self.app);
    }

    // TRLC-LINKS: REQ-FW-065, REQ-FW-083
    fn system(&mut self, s: Sys) {
        match s {
            Sys::Drive(on) => self.drive(on),
            // the control of the backlight is an open question (spec 07 §1.4)
            Sys::Brightness(_) => {}
            Sys::ExtAmp(m) => {
                // tip GPIO4[10], ring GPIO4[1], high closes (spec 10 §4)
                use helixlt_bsp::{host::gpio, pins};
                gpio(&pins::EXT_AMP_TIP).write(m & 1 != 0);
                gpio(&pins::EXT_AMP_RING).write(m & 2 != 0);
            }
        }
    }

    // TRLC-LINKS: REQ-FW-024, REQ-FW-303
    fn check_gap(&mut self, now: u64) {
        let t = &mut self.state.time;
        let gap = if t.last == 0 { 0 } else { now - t.last };
        let writes = storage::WRITES.load(Ordering::Relaxed);
        t.gap_max = t.gap_max.max(gap);
        let limit = if t.is_boot {
            BOOT_DEADLINE_US
        } else {
            DEADLINE_US
        };
        if gap > limit {
            let after = if writes == t.writes {
                ""
            } else {
                " after eMMC writes"
            };
            log!("DEADLINE main loop pass gap {gap} us (budget {limit}){after}");
        }
        (t.last, t.writes) = (now, writes);
    }

    /// `marks`: the start of the pass, and the times after the inputs, the library and the
    /// editor, the DSPs, and the screen.
    // TRLC-LINKS: REQ-FW-024
    fn check_budget(&mut self, marks: [u64; 5]) {
        let end = self.clock.now();
        let t = &mut self.state.time;
        let all = end - marks[0];
        t.pass_max = t.pass_max.max(all);
        if all > PASS_BUDGET_US {
            let [inputs, library, links, screen] = [1, 2, 3, 4].map(|i| marks[i] - marks[i - 1]);
            let rest = end - marks[4];
            log!("OVERBUDGET main loop pass took {all} us (budget {PASS_BUDGET_US}): inputs {inputs} library {library} links {links} screen {screen} rest {rest}");
        }
    }

    /// The status lines, twice a second (every 5 s without DSPs).
    // TRLC-LINKS: REQ-FW-024, REQ-FW-067
    fn status(&mut self, now: u64) {
        let period = if self.dsps.is_some() {
            500_000
        } else {
            5_000_000
        };
        // with the period that holds now: when the DSPs have just started, a line comes soon
        if self.state.last_status.is_some_and(|t| now < t + period) {
            return;
        }
        self.state.last_status = Some(now);
        if let Some(d) = &self.dsps {
            d.log_status();
        }
        let longest = self.check_ticks();
        self.check_m0();
        self.log_status(longest);
        self.state.time.gap_max = 0;
        self.state.time.pass_max = 0;
    }

    /// Passes of the service interrupt that took too long; the longest one since the last look.
    // TRLC-LINKS: REQ-FW-024
    fn check_ticks(&mut self) -> u32 {
        let longest = svc::TICK_MAX_US.swap(0, Ordering::Relaxed);
        let over = svc::TICK_OVER.load(Ordering::Relaxed);
        let new = over.wrapping_sub(self.state.ticks_over);
        if new > 0 {
            let budget = svc::TICK_BUDGET_US;
            log!("DEADLINE systick: {new} passes over {budget} us (longest {longest} us)");
            self.state.ticks_over = over;
        }
        longest
    }

    // TRLC-LINKS: REQ-FW-024
    fn check_m0(&mut self) {
        if self.state.m0_fault {
            return;
        }
        if let Some([kind, pc, lr, xpsr]) = m0::fault() {
            let hard = kind == mbox::shared::FAULT_HARD;
            let kind = if hard { "hardfault" } else { "panic" };
            log!("m0 fault: {kind} pc={pc:#010x} lr={lr:#010x} xpsr={xpsr:#010x} (USB stopped)");
            self.state.m0_fault = true;
        }
    }

    // TRLC-LINKS: REQ-FW-024, REQ-FW-067
    fn log_status(&self, tick_max: u32) {
        let (s, a) = (&self.state, &self.app);
        log!(
            "status t={}ms preset={} page={:?} panel={:?} dsp={} midi_overruns={} midi_unlogged={} pass_gap_max_us={} pass_max_us={} tick_max_us={tick_max} console_dropped={} watchdog_reset={} wdt_tv={:#x} m0_fault={} heap_used={}",
            a.now / 1000,
            a.preset_index + 1,
            a.nav.page,
            s.panel_version,
            a.engine.is_up(),
            svc::with(|s| s.midi.overruns()).unwrap_or(0),
            self.inputs.midi_log.skipped,
            s.time.gap_max,
            s.time.pass_max,
            con().map_or(0, |c| c.dropped),
            s.watchdog_reset as u8,
            crate::start::counter(),
            s.m0_fault as u8,
            crate::HEAP.used(),
        );
    }
}

/// Send to a DSP what its link takes now.
// TRLC-LINKS: REQ-FW-010, REQ-FW-260
// ENGMODEL-LINKS: IF-FW-DSP-LINK
fn send((dsps, dsp): (&mut Dsps, usize), (app, files): (&mut App, &mut Files)) {
    while let Some(m) = app.engine.next(dsp, files) {
        if !dsps.send(dsp, m) {
            break;
        }
        app.engine.sent(dsp);
    }
}

/// A rise of a DSP's count of late blocks is a missed deadline; one of the blocks that did not
/// come from the other DSP is a link that is not whole.
// TRLC-LINKS: REQ-FW-024, REQ-FW-054, REQ-FW-309
fn log_load((dsp, e): (usize, Event), (was_late, was_missed): (&mut u32, &mut u32)) {
    let Event::Load { late, missed, .. } = e else {
        return;
    };
    let n = dsp + 1;
    if late > *was_late {
        log!("DEADLINE dsp {n} late blocks {late}");
    }
    if missed > *was_missed {
        log!("dsp {n} missed blocks {missed}");
    }
    (*was_late, *was_missed) = (late, missed);
}

/// A graph plays, and whether it was built in time.
// TRLC-LINKS: REQ-FW-024
fn log_graph(n: usize, late: u32, spare: u32) {
    let how = if late > 0 { "DEADLINE " } else { "" };
    log!("{how}dsp {n} graph live (late {late}, {spare} blocks to spare)");
}

/// DSP `dsp` has stopped: the application says whether it starts again.
// TRLC-LINKS: REQ-FW-052, REQ-FW-339
fn stopped(app: &mut App, dsp: usize) {
    app.stopped(dsp);
    let next = match app.may_start(dsp) {
        true => "booting it again",
        false => "held in reset",
    };
    log!("dsp {} stopped: {next}", dsp + 1);
}

/// Reports of DSP `dsp` that belong into the log.
// TRLC-LINKS: REQ-FW-024, REQ-FW-051, REQ-FW-054, REQ-FW-055
fn log_event(dsp: usize, e: Event) {
    let n = dsp + 1;
    match e {
        Event::Ready {
            selftest,
            stopped_in,
            is_held_low,
        } => log!(
            "dsp {n} hello, self-test {selftest:#x}, stopped in {stopped_in:?}, outputs held low {is_held_low}"
        ),
        Event::Refused { tag, op, status } => {
            log!("dsp {n} refused op {op:#04x} (tag {tag:#x}): status {status}")
        }

        Event::Guard(state) => log!("dsp {n} guard {state:?}"),
        Event::Log { id, a, b } => log!("dsp {n} message {id:#x} {a:#x} {b:#x}"),
        Event::GraphLive { late, spare } => log_graph(n, late, spare),
        _ => log_fault(n, e),
    }
}

/// A sound that was bypassed, or the port to the converters that was started anew.
// TRLC-LINKS: REQ-FW-024, REQ-FW-498
fn log_fault(n: usize, e: Event) {
    match e {
        Event::Fault { slot, reason, .. } => log!("dsp {n} bypassed node {slot}: reason {reason}"),
        Event::Port { before } => {
            log!("dsp {n} converter port lost its place, {before} times before")
        }
        _ => {}
    }
}
