// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Switches and knobs of the panel (spec 06 §4.2, §5).
use crate::{pin, Every};
use helixlt_bsp::panel_link::{InputEvent, SwitchValue};
use helixlt_bsp::panel_pins::{Steps, ENCODERS, SWITCHES};
use lpc40xx_hal::gpio::Pin;
use lpc40xx_hal::input::{Encoder, StepMode, Switch, SwitchEvent};

/// A switch is held after a second of samples.
const HOLD: u32 = 100;
/// While the joystick is pushed to a side, its knob does not turn.
const JOYSTICK: core::ops::Range<usize> = 8..12;
const JOYSTICK_KNOB: usize = 7;

pub struct Inputs {
    pins: [Pin; SWITCHES.len()],
    switches: [Switch; SWITCHES.len()],
    knobs: [(Pin, Pin, Encoder); ENCODERS.len()],
    sample: Every,
    report: Every,
}

// TRLC-LINKS: REQ-FW-024
fn value(e: SwitchEvent) -> SwitchValue {
    match e {
        SwitchEvent::Pressed => SwitchValue::Pressed,
        SwitchEvent::Released => SwitchValue::Released,
        SwitchEvent::ReleasedNoHold => SwitchValue::ReleasedNoHold,
        SwitchEvent::Held => SwitchValue::Held,
    }
}

impl Inputs {
    // TRLC-LINKS: REQ-FW-024
    pub fn start() -> Inputs {
        let knob = |(a, b, steps)| {
            let mode = match steps {
                Steps::Full => StepMode::Full,
                Steps::Single => StepMode::Single,
            };
            let input = |p| pin(p).into_input();
            (input(a), input(b), Encoder::new(mode))
        };
        Inputs {
            pins: SWITCHES.map(|p| pin(p).into_input()),
            switches: [Switch::new(HOLD); SWITCHES.len()],
            knobs: ENCODERS.map(knob),
            sample: Every::new(250),
            report: Every::new(10_000),
        }
    }

    // TRLC-LINKS: REQ-FW-024
    pub fn run(&mut self, now: u32, mut say: impl FnMut(InputEvent)) {
        if self.sample.is_due(now) {
            for (a, b, knob) in &mut self.knobs {
                knob.sample(a.read(), b.read());
            }
        }
        if self.report.is_due(now) {
            self.report_switches(&mut say);
            self.report_knobs(&mut say);
        }
    }

    // TRLC-LINKS: REQ-FW-024
    fn report_switches(&mut self, say: &mut impl FnMut(InputEvent)) {
        for (i, (p, s)) in self.pins.iter().zip(&mut self.switches).enumerate() {
            // a pressed switch pulls its pin low
            for e in s.sample(!p.read()).into_iter().flatten() {
                say(InputEvent::Switch {
                    index: i as u8,
                    value: value(e),
                });
            }
        }
    }

    // TRLC-LINKS: REQ-FW-024
    fn report_knobs(&mut self, say: &mut impl FnMut(InputEvent)) {
        let is_pushed = self.switches[JOYSTICK].iter().any(Switch::is_pressed);
        for (i, (_, _, knob)) in self.knobs.iter_mut().enumerate() {
            let steps = knob.take();
            if steps != 0 && !(is_pushed && i == JOYSTICK_KNOB) {
                say(InputEvent::Encoder {
                    index: i as u8,
                    steps,
                });
            }
        }
    }
}
