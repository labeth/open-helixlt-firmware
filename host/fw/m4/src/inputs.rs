// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the player and other instruments do: switches, knobs, pedals and MIDI, from the
//! hardware into the application; and MIDI out.
use crate::console::LogBudget;
use crate::{log, svc, usbside};
use alloc::vec::Vec;
use helixlt_bsp::host::midi::MidiPort;
use helixlt_bsp::host::panel::PanelLink;
use helixlt_bsp::host::switches::HostSwitches;
use helixlt_bsp::host::Board;
use helixlt_bsp::panel_link::{InputEvent, SwitchValue};
use lpc43xx_hal::adc::Adc;
use lpc43xx_hal::mailbox::Mailbox;
use lpc43xx_hal::timer::MicroTimer;
use ohfw_app::app::{pedals, App, Dest};
use ohfw_app::controls::{self, SwEv};
use ohfw_app::midi::{self, Msg, Parser, Port};
use ohfw_app::outbox::Outbox;

/// MIDI bytes taken from the DIN socket in one pass; the rest waits in the BSP's ring, which a
/// pass empties far faster than 31 250 baud fills it.
const DIN_BYTES: usize = 64;
/// Time between two looks at the footswitches (spec 06 §4.2) and at the pedals, µs.
const SWITCHES_US: u64 = 10_000;
const PEDALS_US: u64 = 20_000;
/// Converter channels that have an input (spec 10 §3.1). What is connected to which is not measured:
/// the player finds it (`ohfw_app::app::pedals`).
const INPUT_CHANNELS: [u8; pedals::INPUTS] = [7, 2, 5];

/// Bytes that wait for the DIN socket at most: two of the longest SysEx messages.
const DIN_WAITING: usize = 8192 + 64;
/// Bytes given to its ring in one go; the ring holds 512.
const DIN_PART: usize = 32;
/// USB MIDI packets that wait at most: two of the longest SysEx messages.
const USB_WAITING: usize = 2800;
/// Packets in a message to the M0, whose queue holds two such messages, and the time in which it hands one to a
/// computer that listens, µs.
const USB_PART: usize = 32;
const USB_US: u64 = 3_000;

pub struct Inputs {
    switches: HostSwitches,
    din: Parser,
    usb: Parser,
    adc: Adc,
    next_switches: u64,
    next_pedals: u64,
    counts: [i32; 8],
    /// MIDI that waits for the DIN socket, and for the M0.
    din_out: Outbox<u8>,
    usb_out: Outbox<[u8; 4]>,
    next_usb: u64,
    pub midi_log: LogBudget,
}

// TRLC-LINKS: REQ-FW-060, REQ-FW-062
fn kind(v: SwitchValue) -> SwEv {
    match v {
        SwitchValue::Pressed => SwEv::Press,
        SwitchValue::Released => SwEv::Release,
        SwitchValue::ReleasedNoHold => SwEv::Tap,
        SwitchValue::Held => SwEv::Hold,
    }
}

// TRLC-LINKS: REQ-FW-060, REQ-FW-062
// ENGMODEL-LINKS: IF-FW-CONTROLS, DO-FW-CONTROL-EVENT, FLOW-FW-PLAY
fn switch(app: &mut App, e: InputEvent) {
    if let InputEvent::Switch { index, value } = e {
        let (c, ev) = (controls::switch(index as u32), kind(value));
        log!("input switch {index} {ev:?} -> {c:?}");
        app.switch(c, ev);
    }
}

impl Inputs {
    /// The inputs, and the service interrupt over the panel link and MIDI DIN.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062, REQ-FW-065, REQ-FW-078
    pub fn start(board: &Board, panel: PanelLink) -> Inputs {
        // Pressed is a low sense line (spec 10 §3.4). The BSP keeps the pull-ups of these pads
        // on; whether the board has its own is an open question (board 14), and with the
        // internal ones an open switch reads released either way.
        let midi_port = MidiPort::new();
        // SAFETY: MicroTimer holds only the 'static register block reference, and the service
        // interrupt only reads the counter.
        let timer = unsafe { core::ptr::read(&raw const board.timer) };
        // SAFETY: SysTick is used by the service interrupt alone.
        let cp = unsafe { cortex_m::Peripherals::steal() };
        let s = svc::Svc::new(panel, timer, midi_port);
        svc::start(s, cp.SYST, board.clocks.m4);
        Inputs {
            switches: HostSwitches::new(),
            din: Parser::new(),
            usb: Parser::new(),
            adc: Adc::adc0(46),
            next_switches: 0,
            next_pedals: 0,
            counts: [0; 8],
            din_out: Outbox::new(DIN_WAITING),
            usb_out: Outbox::new(USB_WAITING),
            next_usb: 0,
            midi_log: LogBudget::default(),
        }
    }

    /// The footswitches and the pedals, when it is time, and MIDI from the DIN socket.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-065, REQ-FW-002
    pub fn poll(&mut self, app: &mut App, t: &MicroTimer) {
        let now = app.now;
        if now >= self.next_switches {
            self.next_switches = now + SWITCHES_US;
            self.switches.poll(t, |e| switch(app, e));
        }
        if now >= self.next_pedals {
            self.next_pedals = now + PEDALS_US;
            app.read_inputs(INPUT_CHANNELS.map(|c| self.adc.read(c)));
        }
        self.read_din(app);
    }

    /// A switch or an encoder of the panel.
    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-062
    // ENGMODEL-LINKS: IF-FW-CONTROLS, DO-FW-CONTROL-EVENT, FLOW-FW-PLAY
    pub fn panel(&mut self, app: &mut App, e: InputEvent) {
        let InputEvent::Encoder { index, steps } = e else {
            return switch(app, e);
        };
        let left = &mut self.counts[(index & 7) as usize];
        let d = controls::detents(index as u32, steps, left);
        if d != 0 {
            log!("input encoder {index} {d}");
            app.encoder(controls::encoder(index as u32), d);
        }
    }

    // TRLC-LINKS: REQ-FW-002, REQ-FW-076, REQ-FW-078, REQ-FW-079
    // ENGMODEL-LINKS: IF-FW-MIDI, FLOW-FW-MIDI
    fn read_din(&mut self, app: &mut App) {
        for _ in 0..DIN_BYTES {
            let Some(b) = svc::with(|s| s.midi.try_read()).flatten() else {
                break;
            };
            if let Some(m) = self.din.push(b) {
                #[cfg(feature = "sim-test-hooks")]
                test_hooks(app, &m);
                self.midi(app, (Port::Din, m));
            }
        }
    }

    /// USB MIDI event packets.
    // TRLC-LINKS: REQ-FW-002, REQ-FW-006, REQ-FW-076, REQ-FW-078, REQ-FW-079
    // ENGMODEL-LINKS: IF-FW-MIDI, FLOW-FW-MIDI
    pub fn usb_midi(&mut self, app: &mut App, packets: &[u8]) {
        for p in packets.chunks_exact(4) {
            let p = [p[0], p[1], p[2], p[3]];
            let bytes = midi::usb::bytes(&p);
            let m = bytes.iter().filter_map(|b| self.usb.push(*b)).last();
            if let Some(m) = m {
                self.midi(app, (Port::Usb, m));
            }
        }
    }

    // TRLC-LINKS: REQ-FW-002, REQ-FW-076, REQ-FW-078, REQ-FW-079
    // ENGMODEL-LINKS: DO-FW-MIDI-MESSAGE
    fn midi(&mut self, app: &mut App, (from, m): (Port, Msg)) {
        let shown = !m.is_realtime() || matches!(m, Msg::Start | Msg::Stop);
        if shown && self.midi_log.take(app.now) {
            log!("midi in {from:?} {m:?}");
        }
        app.midi_in(from, m);
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-077, REQ-FW-078
    // ENGMODEL-LINKS: IF-FW-MIDI, DO-FW-MIDI-MESSAGE
    pub fn send_midi(&mut self, out: &[(Dest, Msg)], (mb, now): (Option<&Mailbox>, u64)) {
        let din = out.iter().filter(|o| o.0 != Dest::Usb);
        din.for_each(|(_, m)| self.send_din(m, now));
        let usb = out.iter().filter(|o| o.0 != Dest::Din);
        usb.for_each(|(_, m)| self.send_usb(m, (mb, now)));
        while self.din_out.give(DIN_PART, write_din) {}
        if let Some(mb) = mb.filter(|_| now >= self.next_usb) {
            if self.usb_out.give(USB_PART, |p| usbside::send_midi(mb, p)) {
                self.next_usb = now + USB_US;
            }
        }
    }

    /// A message for the DIN socket. A clock may go between the bytes of a long one, which would delay it.
    // TRLC-LINKS: REQ-FW-009, REQ-FW-077, REQ-FW-468
    fn send_din(&mut self, m: &Msg, now: u64) {
        let mut b = Vec::new();
        m.encode(&mut b);
        let sent = m.is_realtime() && write_din(&b) || self.din_out.put(&b);
        let shown = !sent || *m != Msg::Clock;
        if shown && self.midi_log.take(now) {
            let what = if sent { "" } else { " dropped (queue full)" };
            log!("midi out Din {m:?}{what}");
        }
    }

    /// A message for USB, a clock before those that wait.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-009, REQ-FW-468
    fn send_usb(&mut self, m: &Msg, (mb, now): (Option<&Mailbox>, u64)) {
        let mut p = Vec::new();
        midi::usb::encode(m, &mut p);
        let is_first = |mb| m.is_realtime() && usbside::send_midi(mb, &p);
        let sent = mb.is_none_or(is_first) || self.usb_out.put(&p);
        if !sent && self.midi_log.take(now) {
            log!("midi out Usb {m:?} dropped (queue full)");
        }
    }
}

/// Queue bytes for the DIN socket, all or none.
// TRLC-LINKS: REQ-FW-009, REQ-FW-468
fn write_din(b: &[u8]) -> bool {
    svc::with(|s| s.midi.write_all(b)).unwrap_or(false)
}

/// Stop the host for a test: with a panic (1), else with a fault of the processor.
#[cfg(feature = "sim-test-hooks")]
// TRLC-LINKS: REQ-FW-370
fn fail(cause: u8) {
    assert_ne!(cause, 1, "a panic for the test");
    cortex_m::asm::udf();
}

/// Simulator test builds only, on channel 16: CC 119 = 127 starves the main loop, CC 118 is the word
/// `pins` for the DSPs when they start, CC 117 stops the host, CC 116 is full level at the outputs with the
/// volume at 0 dB, with CC 115 DSP 2 gets half an engine at its next start, CC 114 is a push of the
/// panel's switch with that number, CC 112 opens the lock of full
/// level, and CC 111 holds the main loop up for 8 ms times its value.
#[cfg(feature = "sim-test-hooks")]
// TRLC-LINKS: REQ-FW-024
fn test_hooks(app: &mut App, m: &Msg) {
    let Msg::Control { ch: 15, cc, value } = *m else {
        return;
    };
    if (cc, value) == (119, 127) {
        log!("test: starving the main loop (SysTick never returns)");
        crate::console::con_flush();
        svc::STARVE.store(true, core::sync::atomic::Ordering::Relaxed);
    }
    if cc == 117 {
        log!("test: the host stops with cause {value}");
        crate::console::con_flush();
        fail(value);
    }
    if cc == 116 {
        log!("test: full level at the outputs, volume 0 dB");
        (app.settings.volume, app.settings.is_full) = (Some(0), true);
        app.engine.is_full = true;
        app.engine.unlock_full_level();
        app.engine.set_volume(0);
    }
    more_hooks(app, (cc, value));
}

/// The main loop does nothing for `us` of the timer; the service interrupt goes on.
#[cfg(feature = "sim-test-hooks")]
// TRLC-LINKS: REQ-FW-024
fn stand_still(us: u32) {
    let now = || svc::with(|s| s.timer.now_us()).unwrap_or(0);
    let from = now();
    while now().wrapping_sub(from) < us {}
}

/// The hooks that concern the DSPs, the panel and the store.
#[cfg(feature = "sim-test-hooks")]
// TRLC-LINKS: REQ-FW-024
fn more_hooks(app: &mut App, (cc, value): (u8, u8)) {
    if cc == 115 {
        log!("test: DSP 2 gets half an engine from now on: {value}");
        crate::boot::HALF.store(value > 0, core::sync::atomic::Ordering::Relaxed);
    }
    if cc == 114 {
        log!("test: the player pushes switch {value}");
        let c = controls::switch(value.into());
        let push = [SwEv::Press, SwEv::Release, SwEv::Tap];
        push.into_iter().for_each(|e| app.switch(c, e));
    }
    if cc == 112 {
        log!("test: full level may be chosen");
        app.engine.unlock_full_level();
    }
    if cc == 113 {
        log!(
            "test: the backup is {}",
            if value > 0 { "written" } else { "put back" }
        );
        app.copy_store(value == 0);
    }
    if cc == 118 {
        log!("test: the DSPs may drive the pins of the word {value:#x}");
        app.engine.set_pins(value.into());
    }
    if cc == 111 {
        let ms = 8 * u32::from(value);
        log!("test: the main loop stands still for {ms} ms");
        crate::console::con_flush();
        stand_still(ms * 1000);
    }
}
