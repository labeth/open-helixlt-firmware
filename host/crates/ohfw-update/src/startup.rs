// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Start-up mode (spec 09 §2.1, spec 08 §7.1): update mode when a header is invalid, the 16
//! versions differ, or footswitches 6 and 12 are held at power-on.
use crate::store::{Header, PartStore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Update mode, with the reason.
    Update(Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Footswitches 6 + 12 held at power-on.
    Forced,
    /// This record's header is invalid.
    Invalid(u32),
    /// This record's version differs from record 0's.
    Version(u32),
}

/// The start-up check over records 0..16.
// TRLC-LINKS: REQ-FW-040
// ENGMODEL-LINKS: TR-UPD-START-NORMAL, TR-UPD-START-UPDATE, TR-UPD-START-FORCED, EVT-POWER-ON, EVT-FORCED-START
pub fn mode<S: PartStore>(store: &mut S, fs6_fs12: bool) -> Mode {
    if fs6_fs12 {
        return Mode::Update(Reason::Forced);
    }
    let mut v0 = None;
    for rec in 0..16u32 {
        let Some(p) = store.partition(rec) else {
            return Mode::Update(Reason::Invalid(rec));
        };
        let h = match store.header(rec) {
            Ok(h) => Header::parse(&h),
            Err(_) => return Mode::Update(Reason::Invalid(rec)),
        };
        if !h.valid_for(&p) {
            return Mode::Update(Reason::Invalid(rec));
        }
        match v0 {
            None => v0 = Some(h.version),
            Some(v) if v != h.version => return Mode::Update(Reason::Version(rec)),
            _ => {}
        }
    }
    Mode::Normal
}

/// What the start does once the start-up rule has run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Normal start: every partition is valid with one version.
    Normal,
    /// Update mode with the update service on the USB device.
    Update,
    /// Update mode that cannot serve updates: shown on the display and halted, never a normal
    /// start over partitions the rule did not find valid (spec 08 §7.8: a failed update is
    /// reported on the display; a power cycle tries again).
    Failed(Failure),
}

/// Why update mode cannot run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The eMMC could not be read, so the start-up rule could not show the partitions valid.
    NoStorage,
    /// The image has no USB core (M0) for the update pipe.
    NoUsb,
}

/// The start from the start-up rule's mode (`None`: the eMMC could not be initialised) and
/// whether the USB device for the update pipe is there.
// TRLC-LINKS: REQ-FW-040, REQ-FW-046
// ENGMODEL-LINKS: TR-UPD-START-NO-USB, EVT-NO-USB-CORE, TR-UPD-START-NO-STORAGE, EVT-NO-STORAGE, STATE-UPD-FAILED
pub fn start(mode: Option<&Mode>, usb: bool) -> Start {
    match mode {
        None => Start::Failed(Failure::NoStorage),
        Some(Mode::Normal) => Start::Normal,
        Some(Mode::Update(_)) if usb => Start::Update,
        Some(Mode::Update(_)) => Start::Failed(Failure::NoUsb),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Update mode without its USB device, or without a readable eMMC, never falls through to
    /// a normal start (model/behavior.yml SM-FW-UPDATE, INV-UPD-NORMAL-VALID).
    #[test]
    // TRLC-LINKS: REQ-FW-040, REQ-FW-046
    // ENGMODEL-LINKS: TR-UPD-START-NO-USB, TR-UPD-START-NO-STORAGE
    fn update_mode_without_its_service_fails_safe() {
        let why = [Reason::Forced, Reason::Invalid(2), Reason::Version(5)];
        for r in why {
            let m = Mode::Update(r);
            assert_eq!(start(Some(&m), true), Start::Update);
            assert_eq!(start(Some(&m), false), Start::Failed(Failure::NoUsb));
        }
        assert_eq!(start(Some(&Mode::Normal), true), Start::Normal);
        assert_eq!(start(Some(&Mode::Normal), false), Start::Normal);
        for usb in [false, true] {
            assert_eq!(start(None, usb), Start::Failed(Failure::NoStorage));
        }
    }
}
