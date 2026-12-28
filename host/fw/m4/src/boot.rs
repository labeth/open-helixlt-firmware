// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The start of the DSPs, at power-on and after a stop. It takes some tenths of a second, and
//! the main loop goes on in between: [`Main::pass`] runs about every other ms.
use crate::dsp::{self, Dsps, Image, Reader, Reset};
use crate::log;
use crate::pass::Main;
use alloc::rc::Rc;
use helixlt_bsp::host::dsp::{BootClock, BootError};
use lpc43xx_hal::i2s::I2s;
use ohfw_app::engine::boot::{first_boot, Piece, FIRST_BOOT_TRIES};

/// The least time a boot gets between two passes, µs.
const BETWEEN_US: u64 = 1_000;
/// Pause after a failed start of a DSP, for each failure in a row, and the longest, µs.
const RETRY_US: u64 = 5_000_000;
const LONGEST_RETRY_US: u64 = 30_000_000;
const DAMAGED: &str = "The sound engine is damaged: install the firmware again. No audio";

/// For a test of the simulator: DSP 2 gets half an engine.
#[cfg(feature = "sim-test-hooks")]
pub static HALF: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

/// When a DSP that stopped may be started again, and how often that failed.
#[derive(Clone, Copy, Default)]
pub struct Retry {
    at: u64,
    failures: u64,
}

impl Main {
    /// Start both DSPs, several times when it fails. Without them the unit runs without sound
    /// and says so.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-050, REQ-FW-058, REQ-FW-303, REQ-FW-370
    // ENGMODEL-LINKS: FLOW-FW-DSP-START, TR-LINK-BOOT, TR-LINK-NO-IMAGE, STATE-LINK-NO-IMAGE, EVT-NO-ENGINE-IMAGE, STATE-LINK-HELD, EVT-POWER-ON, EVT-DSP-BOOTED
    // ENGMODEL-LINKS: TR-LINK-FIRST-BOOT-RETRY, TR-LINK-FIRST-BOOT-FAILED, EVT-DSP-BOOT-FAILED
    pub fn start_dsps(&mut self, pclk: u32) {
        dsp::hold();
        let Some(image) = self.read_engine() else {
            return log!("dsp absent (no engine in record 2)");
        };
        log!("dsp boot: {} stream words", image.len());
        let r = first_boot(
            || self.boot_both(pclk, &image),
            |n, e| {
                // the one that started must not play alone either
                dsp::hold();
                log!("dsp boot failed (attempt {n} of {FIRST_BOOT_TRIES}): {e:?}");
            },
        );
        let Some(tries) = r else {
            log!("dsp boot failed {FIRST_BOOT_TRIES} times: running without audio");
            return self
                .app
                .toast("The sound processors did not start: no audio");
        };
        // USB audio to DSP 1 (spec 05 §3) was muted until now
        I2s::i2s0().unmute();
        (0..2).for_each(|d| self.app.engine.starting(d));
        self.dsps = Some(Dsps::new(self.clock.timer.now_us(), Rc::new(image)));
        log!("dsp booted (attempt {tries})");
    }

    /// A pass while DSPs start. Three attempts with one that never gets ready take longer than the watchdog's
    /// time, and a unit without sound is better than one that starts for ever.
    // TRLC-LINKS: REQ-FW-303, REQ-FW-381
    fn pass_in_start(&mut self) {
        self.pass();
        crate::start::feed();
    }

    /// The engine's image, a piece in each pass. One that is damaged is not used.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-303, REQ-FW-378
    fn read_engine(&mut self) -> Option<Image> {
        let mut r = Reader::open()?;
        crate::start::feed();
        loop {
            match r.read() {
                Some(Piece::More) => self.pass_in_start(),
                Some(Piece::Done(image)) => return Some(image),
                end => {
                    log!("record 2: the engine image is damaged or cannot be read: {end:?}");
                    self.app.toast(DAMAGED);
                    return None;
                }
            }
        }
    }

    // TRLC-LINKS: REQ-FW-050
    // ENGMODEL-LINKS: STATE-LINK-BOOTING
    fn boot_both(&mut self, pclk: u32, image: &Image) -> Result<(), BootError> {
        dsp::hold();
        self.boot(pclk, (0, Reset::PowerOn, image))?;
        self.boot(pclk, (1, Reset::PowerOn, image))
    }

    /// Boot one DSP while the main loop goes on. One that does not start is held in reset.
    // TRLC-LINKS: REQ-FW-303, REQ-FW-370
    fn boot(&mut self, pclk: u32, what: (usize, Reset, &Image)) -> Result<(), BootError> {
        #[cfg(feature = "sim-test-hooks")]
        let cut = what.2[..what.2.len() / 2].to_vec();
        #[cfg(feature = "sim-test-hooks")]
        let what = match what.0 == 1 && HALF.load(core::sync::atomic::Ordering::Relaxed) {
            true => (what.0, what.1, &cut),
            false => what,
        };
        let timer = self.clock.timer;
        let mut due = 0;
        self.state.time.is_boot = true;
        let r = dsp::boot(BootClock { timer, pclk }, what, &mut || {
            if self.clock.now() >= due {
                self.pass_in_start();
                due = self.clock.now() + BETWEEN_US;
            }
        });
        self.state.time.is_boot = false;
        r.inspect_err(|_| dsp::hold_one(what.0))
    }

    /// Start the DSPs again that have stopped.
    // TRLC-LINKS: REQ-FW-052
    pub fn restart_dsps(&mut self, pclk: u32) {
        (0..2).for_each(|dsp| self.restart(pclk, dsp));
    }

    /// Start a DSP again that has stopped: the application sends it everything anew. A DSP that
    /// keeps failing is tried again after a growing pause; one that was given up stays in reset.
    // TRLC-LINKS: REQ-FW-052, REQ-FW-303, REQ-FW-339
    // ENGMODEL-LINKS: TR-LINK-REBOOT, STATE-LINK-BOOTING, TR-LINK-RESTART-FAILED, EVT-DSP-BOOT-FAILED
    fn restart(&mut self, pclk: u32, dsp: usize) {
        let is_due = self.app.now >= self.state.retry[dsp].at && self.app.may_start(dsp);
        let down = |d: &&Dsps| d.is_down(dsp) && is_due;
        let Some(image) = self.dsps.as_ref().filter(down).map(Dsps::image) else {
            return;
        };
        let r = self.boot(pclk, (dsp, Reset::Again, &image));
        log!("dsp {} reboot {r:?}", dsp + 1);
        let failures = match r {
            Ok(()) => 0,
            Err(_) => self.state.retry[dsp].failures + 1,
        };
        let at = self.clock.now() + (RETRY_US * failures).min(LONGEST_RETRY_US);
        self.state.retry[dsp] = Retry { at, failures };
        match &mut self.dsps {
            Some(d) if failures == 0 => d.restarted(dsp, self.clock.timer.now_us()),
            _ => self.app.not_started(dsp),
        }
    }
}
