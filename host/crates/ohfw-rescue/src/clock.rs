// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The measurement of a clock against the chip's own oscillator (UM10503 §12.6.1), so that no time
//! limit rests on what the loader has set up (docs/rescue-image.md §3).

/// The reference: the internal oscillator.
const REFERENCE_HZ: u64 = 12_000_000;
/// Reference cycles of one measurement: all that the 9-bit counter holds, 43 us.
pub const REFERENCE_CYCLES: u32 = 0x1FF;
/// Set to start; the chip clears it at the end.
pub const MEASURE: u32 = 1 << 23;

/// The value that starts a measurement of clock source `source` (CLK_SEL of a base clock).
// TRLC-LINKS: REQ-FW-045
pub const fn start(source: u32) -> u32 {
    (source & 0x1F) << 24 | MEASURE | REFERENCE_CYCLES
}

/// What a clock of this chip can be: the internal oscillator at its slowest up to the 204 MHz of the
/// core, with room for the error of the measurement.
const POSSIBLE_HZ: core::ops::RangeInclusive<u64> = 10_000_000..=210_000_000;

/// The frequency from the register at the end of a measurement; none if it has not ended, or if the
/// clock cannot be that slow or fast.
// TRLC-LINKS: REQ-FW-045
pub fn frequency(reg: u32) -> Option<u32> {
    let counted = u64::from(reg >> 9 & 0x3FFF);
    let reference = u64::from(REFERENCE_CYCLES.saturating_sub(reg & 0x1FF));
    if reg & MEASURE != 0 {
        return None;
    }
    let hz = (counted * REFERENCE_HZ).checked_div(reference)?;
    u32::try_from(hz).ok().filter(|_| POSSIBLE_HZ.contains(&hz))
}

#[cfg(test)]
mod tests {
    use super::*;

    // TRLC-LINKS: REQ-FW-045
    #[test]
    fn a_measured_clock() {
        let end = |counted: u32, left: u32| frequency(9 << 24 | counted << 9 | left);
        let near = |f: Option<u32>, hz: u32| f.is_some_and(|f| f.abs_diff(hz) < hz / 100);
        assert_eq!(start(9), 0x0980_01FF);
        assert!(near(end(8687, 0), 204_000_000));
        assert!(near(end(511, 0), 12_000_000));
        // outside what this chip can run at: the measurement is wrong
        assert_eq!(end(0x3FFF, 0x1FF - 393), None, "500 MHz");
        assert_eq!(end(9000, 0), None, "211 MHz");
        assert_eq!(end(400, 0), None, "9.4 MHz");
        assert!(near(end(8900, 0), 209_000_000));
        assert!(near(end(430, 0), 10_100_000));
        assert_eq!(end(0, 0), None, "the clock does not run");
        assert_eq!(end(5, 0x1FF), None);
        assert_eq!(frequency(start(9)), None, "not at its end");
    }
}
