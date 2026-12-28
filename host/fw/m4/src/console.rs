// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The console (USART2): the `ohfw:` log, and what is left to say in a panic.
use alloc::collections::VecDeque;
use core::fmt::Write;
use cortex_m_rt::{exception, ExceptionFrame};
use helixlt_bsp::host::Board;
use lpc43xx_hal::uart::Uart;

/// The console (USART2, 115 200 baud ≈ 11.5 kB/s): `log!` only queues text; the main loop
/// moves at most one transmit FIFO (16 bytes) per pass into the UART ([`Con::drain`]), so no
/// log call ever waits for the line. Text beyond [`CON_QUEUE`] bytes is dropped whole and
/// counted (`console_dropped` in the status line).
pub struct Con {
    uart: Uart,
    q: VecDeque<u8>,
    pub dropped: u32,
}
const CON_QUEUE: usize = 16 * 1024;

/// Send all queued console text, waiting for the line (before a reset).
// TRLC-LINKS: REQ-FW-024
pub fn con_flush() {
    if let Some(c) = con() {
        while let Some(b) = c.q.pop_front() {
            c.uart.write_byte(b);
        }
        c.uart.flush_blocking();
    }
}

/// Longest log line the console reserves room for before starting one.
const CON_LINE_MAX: usize = 512;

impl Con {
    /// Room for one more line? Otherwise the line is dropped whole and counted.
    // TRLC-LINKS: REQ-FW-024
    pub fn take_line(&mut self) -> bool {
        if self.q.len() + CON_LINE_MAX > CON_QUEUE {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        true
    }

    // TRLC-LINKS: REQ-FW-024
    pub fn is_empty(&self) -> bool {
        self.q.is_empty()
    }

    // TRLC-LINKS: REQ-FW-024
    pub fn drain(&mut self) {
        let q = &mut self.q;
        self.uart.fill_tx(|| q.pop_front());
    }
}
static mut CONSOLE: Option<Con> = None;

// TRLC-LINKS: REQ-FW-024
pub fn con() -> Option<&'static mut Con> {
    // SAFETY: single-threaded main loop; the console is set once at start.
    unsafe { (*(&raw mut CONSOLE)).as_mut() }
}

impl Write for Con {
    // TRLC-LINKS: REQ-FW-024
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let need = s.len() + s.bytes().filter(|&b| b == b'\n').count();
        if self.q.len() + need > CON_QUEUE {
            self.dropped = self.dropped.saturating_add(1);
            return Ok(());
        }
        for b in s.bytes() {
            if b == b'\n' {
                self.q.push_back(b'\r');
            }
            self.q.push_back(b);
        }
        self.drain();
        Ok(())
    }
}

#[macro_export]
macro_rules! log {
    ($($t:tt)*) => {
        // a line goes in whole or not at all (dropped and counted when the queue is short)
        if let Some(c) = $crate::console::con() {
            if c.take_line() {
                let _ = core::fmt::Write::write_fmt(c, format_args!("ohfw: "));
                let _ = core::fmt::Write::write_fmt(c, format_args!($($t)*));
                let _ = core::fmt::Write::write_str(c, "\n");
            }
        }
    };
}

/// MIDI log lines per 100 ms window: the console (115 200 baud, blocking) must never become
/// slower than the MIDI line, or a full-rate stream overruns the receive ring.
#[derive(Default)]
pub struct LogBudget {
    window: u64,
    used: u32,
    pub skipped: u32,
}

impl LogBudget {
    // TRLC-LINKS: REQ-FW-024
    pub fn take(&mut self, now: u64) -> bool {
        if now / 100_000 != self.window {
            self.window = now / 100_000;
            self.used = 0;
        }
        self.used += 1;
        if self.used > 4 {
            self.skipped += 1;
            false
        } else {
            true
        }
    }
}

/// The console on USART2 (the board's console UART is replaced by the queued [`Con`]).
// TRLC-LINKS: REQ-FW-024
pub fn install(board: &mut Board) {
    let console = core::mem::replace(
        &mut board.console,
        Uart::new(
            lpc43xx_hal::uart::Port::Usart2,
            helixlt_bsp::host::divisor(helixlt_bsp::board::uart::USART2_CONSOLE),
        ),
    );
    // SAFETY: single-threaded start; set once.
    unsafe {
        *(&raw mut CONSOLE) = Some(Con {
            uart: console,
            q: VecDeque::with_capacity(CON_QUEUE),
            dropped: 0,
        })
    };
}

#[cfg(feature = "semihosting-exit")]
#[allow(dead_code)]
// TRLC-LINKS: REQ-FW-024
fn exit(code: u32) -> ! {
    // a start that stops on purpose goes the way of a unit
    while crate::start::is_test() {
        cortex_m::asm::wfi();
    }
    // 50 ms more, so that the recording of the outputs shows what they do now
    cortex_m::asm::delay(10_200_000);
    let block = [0x2_0026u32, code];
    // SAFETY: semihosting SYS_EXIT_EXTENDED; simulator builds only.
    unsafe {
        core::arch::asm!("bkpt 0xAB", in("r0") 0x20u32, in("r1") block.as_ptr(), options(nostack));
    }
    loop {
        cortex_m::asm::wfi();
    }
}

#[cfg(not(feature = "semihosting-exit"))]
#[allow(dead_code)]
// TRLC-LINKS: REQ-FW-024
fn exit(_code: u32) -> ! {
    loop {
        cortex_m::asm::wfi();
    }
}

/// A fault of the processor. The watchdog resets the unit; until then the DSPs must not play on.
#[exception]
// TRLC-LINKS: REQ-FW-024, REQ-FW-370
unsafe fn HardFault(_: &ExceptionFrame) -> ! {
    crate::dsp::hold();
    exit(254)
}

#[panic_handler]
// TRLC-LINKS: REQ-FW-024, REQ-FW-370
fn panic(info: &core::panic::PanicInfo) -> ! {
    // first of all: from here on nobody watches the DSPs, and the text takes a second
    crate::dsp::hold();
    // queued log text first, so the lines before the panic are not lost
    con_flush();
    let mut con = Uart::new(
        lpc43xx_hal::uart::Port::Usart2,
        helixlt_bsp::host::divisor(helixlt_bsp::board::uart::USART2_CONSOLE),
    );
    let _ = writeln!(con, "ohfw: PANIC {info}");
    con.flush_blocking();
    exit(255)
}
