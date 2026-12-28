// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Update mode after failed starts, on a way as short as it can be: no display at first, no panel, no
//! footswitches, no drive, no sounds, no DSPs. A computer can begin a session before the display starts.
use crate::display::{splash_lines, FB};
use crate::start::{self, Follow, Step};
use crate::update::{self, Service};
use crate::{log, m0, storage};
use alloc::format;
use helixlt_bsp::host::Board;
use lpc43xx_hal::lcd::Lcd;
use ohfw_update::starts::{Path, Why, WAIT_MS};
use ohfw_update::startup::Failure;

/// Seconds without a display, which may be what hangs.
const DARK_S: u64 = 5;

// TRLC-LINKS: REQ-FW-382, REQ-FW-383, REQ-FW-386
// ENGMODEL-LINKS: TR-UPD-START-RESCUE, TR-UPD-RESCUE-BACK
pub fn run(board: &'static Board, why: Why) -> ! {
    log!("update mode: the last start failed ({why:?})");
    let m4_hz = board.clocks.m4;
    let mb = m0::start();
    start::step(Step::Usb);
    let emmc = storage::start(board.timer.clock())
        .inspect_err(|e| log!("{e}"))
        .ok();
    start::step(Step::Storage);
    let mut notice = Notice {
        board,
        lcd: None,
        shown: None,
    };
    let (Some(mb), Some(emmc)) = (&mb, emmc) else {
        let why = match emmc {
            Some(_) => Failure::NoUsb,
            None => Failure::NoStorage,
        };
        splash_lines(0, &["Update mode"]);
        update::failed(notice.lcd(0), why, m4_hz)
    };
    let mut follow = Follow::new(Path::Rescue(why), &board.timer);
    let service = Service { mb, emmc, m4_hz };
    update::run(&service, |has_session| {
        notice.show(follow.pass(has_session));
    })
}

/// What the display says about the wait for a session.
struct Notice {
    board: &'static Board,
    lcd: Option<Lcd>,
    /// The seconds that are shown (none: there is a session).
    shown: Option<Option<u64>>,
}

impl Notice {
    /// The display, started with the first picture in `buffer`.
    // TRLC-LINKS: REQ-FW-383
    fn lcd(&mut self, buffer: usize) -> &Lcd {
        let board = self.board;
        self.lcd.get_or_insert_with(|| {
            let lcd = board.start_lcd(FB[buffer]);
            board.display_power(true);
            lcd
        })
    }

    /// `left`: the seconds until the normal start.
    // TRLC-LINKS: REQ-FW-383
    fn show(&mut self, left: Option<u64>) {
        let is_dark = self.lcd.is_none() && left.is_none_or(|s| s > WAIT_MS / 1000 - DARK_S);
        let is_busy = self.lcd.as_ref().is_some_and(|l| !l.swap_done());
        if is_dark || is_busy || self.shown == Some(left) {
            return;
        }
        let below = match left {
            Some(s) => format!("Normal start in {s} s, or switch off and on"),
            None => "A computer is connected".into(),
        };
        let hidden = left.unwrap_or(0) as usize % 2;
        splash_lines(hidden, &["Update mode: the last start failed", &below]);
        self.lcd(hidden).swap(FB[hidden]);
        self.shown = Some(left);
    }
}
