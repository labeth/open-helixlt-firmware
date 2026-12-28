// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Host firmware, Cortex-M4 side: start-up (the board's start state, display, M0, eMMC, panel);
//! then the main loop ([`pass::Main`]), which also starts the DSPs. `docs/host-architecture.md` describes the whole.
//!
//! Console lines starting with `ohfw:` are a stable log that the simulator scenarios check.
#![no_std]
#![no_main]
// Statics are reached through raw pointers (`&raw mut`) on purpose: no reference to a
// `static mut` is ever formed (static_mut_refs).
#![allow(clippy::deref_addrof)]

extern crate alloc;

mod boot;
mod console;
mod display;
mod dsp;
mod inputs;
mod m0;
mod pass;
mod rescue;
mod start;
mod storage;
mod svc;
mod update;
mod usbside;

use alloc::boxed::Box;
use console::con_flush;
use cortex_m_rt::entry;
use display::{splash, Display, FB};
use embedded_alloc::LlffHeap as Heap;
use helixlt_bsp::host::panel::PanelLink;
use helixlt_bsp::host::switches::HostSwitches;
use helixlt_bsp::host::Board;
use lpc43xx_hal::lcd::Lcd;
use lpc43xx_hal::mailbox::Mailbox;
use ohfw_app::app::{App, NoStore};
use ohfw_update::starts::Path;
use ohfw_update::startup::{self, Mode, Start};
use pass::{Clock, Main, State};
use start::{Follow, Step};
use update::Service;

#[global_allocator]
pub static HEAP: Heap = Heap::empty();

#[entry]
// TRLC-LINKS: REQ-FW-040, REQ-FW-050, REQ-FW-066, REQ-FW-370, REQ-FW-382
// ENGMODEL-LINKS: EVT-POWER-ON
fn main() -> ! {
    let begun = start::begin();
    let board = start::up(&begun);
    match begun.path {
        Path::Normal => normal(board, begun.is_watchdog),
        Path::Rescue(why) => rescue::run(board, why),
    }
}

// TRLC-LINKS: REQ-FW-040, REQ-FW-050, REQ-FW-066, REQ-FW-382
fn normal(board: &'static mut Board, is_watchdog: bool) -> ! {
    let lcd = start_display(board);
    let board: &'static Board = board;
    let held = HostSwitches::scan(&board.timer);
    start::step(Step::Switches);
    let mb = m0::start();
    start::step(Step::Usb);
    check_update(board, &lcd, (mb.as_ref(), held));
    start::step(Step::Storage);

    let mut panel = PanelLink::new();
    panel.start(&board.timer);
    start::step(Step::Panel);
    let mut clock = Clock::new(&board.timer);
    let mut app = start_app(&mut clock);
    start::step(Step::App);
    if held & SAFE_START != 0 {
        app.start_safely();
        log!("safe start: the sounds of the library are not used");
    }
    let files = storage::files();
    app.rescan();
    start::step(Step::Library);
    let inputs = inputs::Inputs::start(board, panel);
    start::step(Step::Inputs);
    // everything logged so far goes out before the loop, which sends 16 bytes in a pass
    con_flush();
    let mut m = Main {
        clock,
        mb,
        app,
        files,
        usb: usbside::UsbSide::new(0),
        inputs,
        dsps: None,
        display: Display::new(lcd),
        state: State::new(is_watchdog),
    };
    m.start_dsps(board.clocks.ssp0);
    let mut follow = Follow::new(Path::Normal, &board.timer);
    start::watch(start::LOOP_US);
    loop {
        // fed only here, never by an interrupt: a loop that hangs or starves resets the unit
        start::step(Step::Loop);
        m.pass();
        m.restart_dsps(board.clocks.ssp0);
        follow.pass(false);
    }
}

// TRLC-LINKS: REQ-FW-068
fn start_display(board: &Board) -> Lcd {
    splash(0, "Starting");
    let lcd = board.start_lcd(FB[0]);
    board.display_power(true);
    log!("lcd on");
    start::step(Step::Display);
    lcd
}

/// Footswitch 1, held at power-on, starts the unit without sound modules.
const SAFE_START: u16 = 1;

/// Update mode (spec 08 §7.1): footswitches 6 and 12 are `held`, or the start-up check of spec
/// 09 §2.1 fails. Decided before anything writes the eMMC. When it runs, this does not return;
/// when it cannot run, the unit shows why and halts instead of a normal start.
// TRLC-LINKS: REQ-FW-040, REQ-FW-046
// ENGMODEL-LINKS: FLOW-FW-UPDATE, STATE-UPD-OFF, STATE-UPD-NORMAL, TR-UPD-START-NORMAL, TR-UPD-START-UPDATE, TR-UPD-START-FORCED, EVT-POWER-ON, EVT-FORCED-START, TR-UPD-NORMAL-RESET
// ENGMODEL-LINKS: TR-UPD-START-NO-USB, EVT-NO-USB-CORE, TR-UPD-START-NO-STORAGE, EVT-NO-STORAGE
fn check_update(board: &'static Board, lcd: &Lcd, (mb, held): (Option<&Mailbox>, u16)) {
    let m4_hz = board.clocks.m4;
    let emmc = storage::start(board.timer.clock())
        .inspect_err(|e| log!("{e}"))
        .ok();
    let mode = emmc.map(|c| update::mode(c, update::fs6_fs12(held)));
    if let Some(Mode::Update(why)) = &mode {
        log!("update mode ({why:?})");
    }
    match startup::start(mode.as_ref(), mb.is_some()) {
        Start::Normal => {}
        Start::Update => {
            splash(1, "Update mode");
            lcd.swap(FB[1]);
            if let (Some(mb), Some(emmc)) = (mb, emmc) {
                let mut follow = Follow::new(Path::Normal, &board.timer);
                let service = Service { mb, emmc, m4_hz };
                update::run(&service, |has_session| {
                    follow.pass(has_session);
                });
            }
        }
        Start::Failed(f) => update::failed(lcd, f, m4_hz),
    }
}

/// The application over the store. Without one it plays, and says that it keeps nothing.
// TRLC-LINKS: REQ-FW-082, REQ-FW-088, REQ-FW-373
fn start_app(clock: &mut Clock) -> App {
    let persist = storage::open(clock.timer).unwrap_or_else(|e| {
        log!("storage unavailable ({e}), nothing is stored");
        Box::new(NoStore)
    });
    let app = App::new(persist, clock.now());
    log!("preset {} '{}'", app.preset_index + 1, app.preset.name);
    app
}
