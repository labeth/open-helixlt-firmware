// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! A stand-in for the program of the front panel's processor, for the simulator only. On a unit the panel
//! keeps the program that it has.
//!
//! It says that it is ready, reports switches and knobs and shows the lights, as spec 06 describes the
//! link. It is written from the same reading of that specification as the host's side: a scenario with it
//! shows that both sides fit together, not that the panel of a unit behaves like this. Touch is left out.
//!
//! `OHFW_PANEL_KIND` at build time makes it a panel with a fault (see [`Kind`]).
#![no_std]
#![no_main]

mod inputs;
mod lights;
mod link;

use cortex_m::peripheral::syst::SystClkSource;
use cortex_m::peripheral::SYST;
use cortex_m_rt::entry;
use helixlt_bsp::panel_link::{InputEvent, Message, SwitchValue};
use helixlt_bsp::panel_pins as pins;
use lpc40xx_hal::clocks::{self, pconp};
use lpc40xx_hal::gpio::Pin;
use lpc40xx_hal::{iocon, pac};

/// The build of packages and images refuses whatever contains this text.
#[used]
static MARK: [u8; 27] = *b"open-helixlt:panel-stand-in";

/// The version that it reports; no panel program has it.
const VERSION: u32 = 0x5349_0001;
/// The switch that sets off the fault of a kind.
const FAULT_SWITCH: u8 = 19;
/// How long its start takes, µs: our guess, a unit's panel may need up to 70 ms (spec 06 §2.3). The host sees a
/// start by itself at the ready line, which is high meanwhile, and overlooks one of less than 1 ms.
const START_US: u32 = 5_000;
/// A panel that is late says that it is ready after this time.
const LATE_US: u32 = 2_000_000;

/// How the panel behaves.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// As specified.
    Good,
    /// It is ready after two seconds only.
    Late,
    /// It never says anything.
    Silent,
    /// At a press of switch 19 it sends messages that mean nothing, and bytes without permission.
    Garbage,
    /// At a press of switch 19 it starts again by itself.
    Restart,
}

// TRLC-LINKS: REQ-FW-024
const fn kind(name: Option<&str>) -> Kind {
    let Some(name) = name else { return Kind::Good };
    match name.as_bytes() {
        b"late" => Kind::Late,
        b"silent" => Kind::Silent,
        b"garbage" => Kind::Garbage,
        b"restart" => Kind::Restart,
        b"good" => Kind::Good,
        _ => panic!("unknown OHFW_PANEL_KIND"),
    }
}

const KIND: Kind = kind(option_env!("OHFW_PANEL_KIND"));

/// Microseconds since the start, from SysTick; to be asked at least every 170 ms.
struct Clock {
    last: u32,
    cycles: u32,
    us: u32,
}

impl Clock {
    const RANGE: u32 = 0x00FF_FFFF;
    const CYCLES_A_US: u32 = 96;

    // TRLC-LINKS: REQ-FW-024
    fn start(mut syst: SYST) -> Clock {
        syst.set_clock_source(SystClkSource::Core);
        syst.set_reload(Self::RANGE);
        syst.clear_current();
        syst.enable_counter();
        let last = SYST::get_current();
        Clock {
            last,
            cycles: 0,
            us: 0,
        }
    }

    // TRLC-LINKS: REQ-FW-024
    fn now(&mut self) -> u32 {
        let at = SYST::get_current();
        self.cycles += self.last.wrapping_sub(at) & Self::RANGE;
        self.last = at;
        self.us = self.us.wrapping_add(self.cycles / Self::CYCLES_A_US);
        self.cycles %= Self::CYCLES_A_US;
        self.us
    }
}

/// Something that is due every so many microseconds.
struct Every {
    period: u32,
    last: u32,
}

impl Every {
    // TRLC-LINKS: REQ-FW-024
    const fn new(period: u32) -> Every {
        Every { period, last: 0 }
    }

    // TRLC-LINKS: REQ-FW-024
    fn is_due(&mut self, now: u32) -> bool {
        let is_due = now.wrapping_sub(self.last) >= self.period;
        if is_due {
            self.last = now;
        }
        is_due
    }
}

// TRLC-LINKS: REQ-FW-024
const fn pin(p: pins::Pin) -> Pin {
    Pin::new(p.port, p.pin)
}

// TRLC-LINKS: REQ-FW-024
fn configure_pins(io: &pac::Iocon) {
    let set = |p: pins::Pin, value| iocon::set(io, pin(p), value);
    set(pins::UART0_TXD, pins::UART0_IOCON);
    set(pins::UART0_RXD, pins::UART0_IOCON);
    for p in pins::SWITCHES {
        set(p, pins::switch_iocon(p, false));
    }
    for (a, b, _) in pins::ENCODERS {
        set(a, pins::encoder_iocon(a, false));
        set(b, pins::encoder_iocon(b, false));
    }
    for p in pins::PWM1_OUTPUTS {
        set(p, pins::PWM1_IOCON);
    }
    for (p, value) in pins::ROW_SELECT {
        set(p, value);
    }
    set(pins::LED_ENABLE, pins::LED_ENABLE_IOCON);
    // the touch controller is held in reset, but its pins are driven as on a unit
    set(pins::I2C0_SDA, pins::I2C0_IOCON);
    set(pins::I2C0_SCL, pins::I2C0_IOCON);
    pin(pins::TOUCH_RESET_N).into_output(false);
}

// TRLC-LINKS: REQ-FW-024
#[entry]
fn main() -> ! {
    let (Some(chip), Some(core)) = (pac::Peripherals::take(), cortex_m::Peripherals::take()) else {
        rest()
    };
    let on = pconp::GPIO | pconp::UART0 | pconp::PWM1;
    clocks::init_96mhz(&chip.syscon, on);
    configure_pins(&chip.iocon);
    let mut clock = Clock::start(core.SYST);
    while clock.now() < START_US {}
    let mut link = link::Link::start(chip.uart0);
    let mut inputs = inputs::Inputs::start();
    let mut lights = lights::Lights::start(chip.pwm1);
    if KIND == Kind::Silent {
        rest();
    }
    let ready_at = if KIND == Kind::Late { LATE_US } else { 0 };
    while clock.now() < ready_at {}
    link.send(Message::Ready { version: VERSION });
    loop {
        let now = clock.now();
        if let Some(Message::Led(c)) = link.receive(now) {
            lights.command(c);
        }
        lights.run(now);
        inputs.run(now, |e| {
            link.send(Message::Input(e));
            fault(&mut link, e);
        });
        link.run();
    }
}

/// The fault of this kind of panel, at a press of the switch for it.
// TRLC-LINKS: REQ-FW-024, REQ-FW-067
fn fault(link: &mut link::Link, e: InputEvent) {
    let press = InputEvent::Switch {
        index: FAULT_SWITCH,
        value: SwitchValue::Pressed,
    };
    match KIND {
        Kind::Garbage if e == press => link.spoil(),
        Kind::Restart if e == press => cortex_m::peripheral::SCB::sys_reset(),
        _ => {}
    }
}

// TRLC-LINKS: REQ-FW-024
fn rest() -> ! {
    loop {
        cortex_m::asm::wfi();
    }
}

// TRLC-LINKS: REQ-FW-024
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    cortex_m::asm::bkpt();
    rest()
}
