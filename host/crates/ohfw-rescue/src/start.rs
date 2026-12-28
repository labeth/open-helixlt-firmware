// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the image does at its start (docs/rescue-image.md §3, steps 0 to 2).
use crate::vendor::VendorError;

/// The two fixed words of the SRAM marker; each is followed by its complement.
const MARKER_WORDS: [u32; 2] = [0x5265_7363, 0xB1C6_3A95];

/// Where the marker stands: local SRAM bank 2, outside every section of this image, its heap and
/// the loader's hand-over area.
pub const MARKER_AT: u32 = 0x1009_0800;

/// The marker as it stands in SRAM.
pub const MARKER: [u32; 4] = [
    MARKER_WORDS[0],
    !MARKER_WORDS[0],
    MARKER_WORDS[1],
    !MARKER_WORDS[1],
];

/// The two signs that the last reset was one of our exits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signs {
    /// The watchdog's time-out flag.
    pub watchdog: bool,
    /// The marker in SRAM.
    pub marker: bool,
}

impl Signs {
    // TRLC-LINKS: REQ-FW-040
    pub fn new(watchdog: bool, marker: &[u32; 4]) -> Self {
        Self {
            watchdog,
            marker: *marker == MARKER,
        }
    }

    /// Either sign is enough: which of them survives the boot ROM and the loader is unknown.
    // TRLC-LINKS: REQ-FW-040
    pub fn any(self) -> bool {
        self.watchdog || self.marker
    }
}

/// Register access of step 1.
pub trait StartHw {
    fn signs(&mut self) -> Signs;
    /// Clear both signs and read them back.
    fn clear_signs(&mut self) -> Signs;
    /// Load the vendor image into SDRAM and do every check. Nothing of the running program is
    /// overwritten.
    fn load_vendor(&mut self) -> Result<(), VendorError>;
}

/// Why a wanted vendor start did not happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoVendor {
    SignsStay,
    Vendor(VendorError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The vendor image is loaded and checked: run the copier.
    Vendor,
    /// Run the service. Without a failed vendor start it is left after a time limit.
    Service(Option<NoVendor>),
}

/// Step 1. The signs are cleared before anything else is tried, so that a crash from here on
/// leads to the service at the next start.
// TRLC-LINKS: REQ-FW-040
// ENGMODEL-LINKS: EVT-FORCED-START
pub fn step1<H: StartHw>(hw: &mut H) -> Start {
    if !hw.signs().any() {
        return Start::Service(None);
    }
    if hw.clear_signs().any() {
        return Start::Service(Some(NoVendor::SignsStay));
    }
    match hw.load_vendor() {
        Ok(()) => Start::Vendor,
        Err(e) => Start::Service(Some(NoVendor::Vendor(e))),
    }
}

/// Where the program is, for its fault and panic handlers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Phase {
    /// Steps 0 and 1: the watchdog is off.
    Start = 0,
    /// Step 2 on: the watchdog runs.
    Service = 1,
}

/// What a fault or panic does. Neither way waits for anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnFault {
    /// Clear both signs, reset the core without the watchdog: the next start is the service.
    ClearSignsCoreReset,
    /// Set the marker, reset through the watchdog: the next start is the vendor firmware.
    MarkerWatchdogReset,
}

/// The same whatever the state of record 0: a program that has faulted cannot repair it.
// TRLC-LINKS: REQ-FW-040, REQ-FW-045
pub const fn on_fault(p: Phase) -> OnFault {
    match p {
        Phase::Start => OnFault::ClearSignsCoreReset,
        Phase::Service => OnFault::MarkerWatchdogReset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Hw {
        signs: Signs,
        stuck: Signs,
        load: Result<(), VendorError>,
        log: Vec<&'static str>,
    }

    impl StartHw for Hw {
        fn signs(&mut self) -> Signs {
            self.log.push("signs");
            self.signs
        }
        fn clear_signs(&mut self) -> Signs {
            self.log.push("clear");
            self.stuck
        }
        fn load_vendor(&mut self) -> Result<(), VendorError> {
            self.log.push("load");
            self.load
        }
    }

    fn run(
        signs: Signs,
        stuck: Signs,
        load: Result<(), VendorError>,
    ) -> (Start, Vec<&'static str>) {
        let mut hw = Hw {
            signs,
            stuck,
            load,
            log: Vec::new(),
        };
        let s = step1(&mut hw);
        (s, hw.log)
    }

    const NONE: Signs = Signs {
        watchdog: false,
        marker: false,
    };
    const WATCHDOG: Signs = Signs {
        watchdog: true,
        marker: false,
    };
    const MARKED: Signs = Signs {
        watchdog: false,
        marker: true,
    };
    const BOTH: Signs = Signs {
        watchdog: true,
        marker: true,
    };

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn no_sign_starts_the_service_and_touches_nothing() {
        let (s, log) = run(NONE, NONE, Ok(()));
        assert_eq!(s, Start::Service(None));
        assert_eq!(log, ["signs"]);
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn each_sign_alone_starts_the_vendor_image() {
        for signs in [WATCHDOG, MARKED, BOTH] {
            let (s, log) = run(signs, NONE, Ok(()));
            assert_eq!(s, Start::Vendor, "{signs:?}");
            assert_eq!(log, ["signs", "clear", "load"], "cleared before the load");
        }
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn a_sign_that_stays_or_a_failed_check_leads_to_the_service() {
        for stuck in [WATCHDOG, MARKED, BOTH] {
            let (s, log) = run(BOTH, stuck, Ok(()));
            assert_eq!(s, Start::Service(Some(NoVendor::SignsStay)));
            assert_eq!(log, ["signs", "clear"], "the card is not touched");
        }
        let (s, _) = run(BOTH, NONE, Err(VendorError::Crc));
        assert_eq!(s, Start::Service(Some(NoVendor::Vendor(VendorError::Crc))));
    }

    // TRLC-LINKS: REQ-FW-040
    #[test]
    fn marker_needs_every_bit() {
        assert!(Signs::new(false, &MARKER).marker);
        for bit in 0..128 {
            let mut m = MARKER;
            m[bit / 32] ^= 1 << (bit % 32);
            assert!(!Signs::new(false, &m).any(), "bit {bit}");
        }
        assert!(!Signs::new(false, &[0; 4]).any());
        assert!(!Signs::new(false, &[u32::MAX; 4]).any());
        assert!(Signs::new(true, &[0; 4]).any());
    }

    // TRLC-LINKS: REQ-FW-040, REQ-FW-045
    #[test]
    fn faults() {
        assert_eq!(on_fault(Phase::Start), OnFault::ClearSignsCoreReset);
        assert_eq!(on_fault(Phase::Service), OnFault::MarkerWatchdogReset);
    }
}
