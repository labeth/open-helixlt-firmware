// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The twelve lights, two of them in each of six turns (spec 06 §4.3, §6).
use crate::{pin, Every};
use helixlt_bsp::panel_link::LedCommand;
use helixlt_bsp::panel_pins::{LED_ENABLE, ROW_SELECT};
use lpc40xx_hal::led_mux::{self, LedEngine, SLOTS};
use lpc40xx_hal::pac;
use lpc40xx_hal::pwm::Pwm1;

pub struct Lights {
    leds: LedEngine,
    pwm: Pwm1,
    slot: usize,
    blink: Every,
    turn: Every,
}

impl Lights {
    // TRLC-LINKS: REQ-FW-024
    pub fn start(pwm: pac::Pwm1) -> Lights {
        for (p, _) in ROW_SELECT {
            pin(p).into_output(false);
        }
        pin(LED_ENABLE).into_output(true);
        Lights {
            leds: LedEngine::new(),
            pwm: Pwm1::new(pwm),
            slot: 0,
            blink: Every::new(900),
            turn: Every::new(2_150),
        }
    }

    // TRLC-LINKS: REQ-FW-024
    pub fn command(&mut self, c: LedCommand) {
        let command = led_mux::LedCommand::new(c.mode as u8, c.period, c.colour);
        self.leds.command(c.index, command);
    }

    // TRLC-LINKS: REQ-FW-024
    pub fn run(&mut self, now: u32) {
        if self.blink.is_due(now) {
            self.leds.step();
        }
        if self.turn.is_due(now) {
            self.next();
        }
    }

    /// Dark, the next row, its colours.
    // TRLC-LINKS: REQ-FW-024
    fn next(&mut self) {
        self.slot = (self.slot + 1) % SLOTS;
        self.pwm.blank();
        for (bit, (p, _)) in ROW_SELECT.into_iter().enumerate() {
            pin(p).write(self.slot & (1 << bit) != 0);
        }
        self.pwm.show(self.leds.slot_duty(self.slot));
    }
}
