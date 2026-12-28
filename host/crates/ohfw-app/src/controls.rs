// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Physical controls: raw input indices (spec 06 §4.2/§5, spec 10 §3.4) to named controls.
//!
//! Which panel index is which physical control is UNVERIFIED in the specs (spec 06 §5.1,
//! §5.3, §6); this table is the one place that assignment lives, so a check on a unit changes
//! only this file. Documented in `docs/host-ui.md` §1.

/// Switch event kinds (spec 06 §4.2 values; fw/m4 maps the SDK's switch values to them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwEv {
    /// 1: pressed.
    Press,
    /// 2: released.
    Release,
    /// 3: released without a hold (sent right after `Release`).
    Tap,
    /// 5: still pressed after 1 s.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// Footswitch 1–12 as 0–11 (host-read contacts, indices 32–43).
    Fs(u8),
    /// Capacitive touch on footswitch 0–11 (panel indices 20–31).
    Touch(u8),
    /// Pedal toe switch (index 44).
    Toe,
    /// Push of knob 0–5 under the display.
    KnobPush(u8),
    JoyPush,
    JoyUp,
    JoyDown,
    JoyLeft,
    JoyRight,
    Home,
    Menu,
    Save,
    Action,
    Bypass,
    Preset,
    PageLeft,
    PageRight,
    Other(u8),
}

/// Panel switch index → control (UNVERIFIED assignment, see the module docs). Switches 8–11
/// inhibit encoder 7 on the panel (spec 06 §4.2), which fits them being the joystick
/// directions and encoder 7 its rotation.
// ENGMODEL-LINKS: IF-FW-CONTROLS
// TRLC-LINKS: REQ-FW-060, REQ-FW-062
pub fn switch(index: u32) -> Control {
    match index {
        0..=5 => Control::KnobPush(index as u8),
        6..=19 => PANEL[index as usize - 6],
        20..=31 => Control::Touch((index - 20) as u8),
        32..=43 => Control::Fs((index - 32) as u8),
        44 => Control::Toe,
        n => Control::Other(n as u8),
    }
}

/// The single panel switches 6–19 in index order.
const PANEL: [Control; 14] = {
    use Control::*;
    [
        JoyPush,
        Other(7),
        JoyUp,
        JoyDown,
        JoyLeft,
        JoyRight,
        Home,
        Menu,
        Save,
        Action,
        Bypass,
        Preset,
        PageLeft,
        PageRight,
    ]
};

/// Encoders (spec 06 §5.3): 0–5 the knobs under the display, 7 the joystick rotation
/// (UNVERIFIED), 6 unassigned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enc {
    Knob(u8),
    Joy,
    Other(u8),
}

// TRLC-LINKS: REQ-FW-061
// ENGMODEL-LINKS: IF-FW-CONTROLS
pub fn encoder(index: u32) -> Enc {
    match index {
        0..=5 => Enc::Knob(index as u8),
        7 => Enc::Joy,
        n => Enc::Other(n as u8),
    }
}

/// Counts per detent of encoder `index` (spec 06 §5.3: encoders 0–5 count 4 per cycle,
/// 6–7 one; one cycle per detent, UNVERIFIED).
// TRLC-LINKS: REQ-FW-061
pub fn counts_per_detent(index: u32) -> i32 {
    if index <= 5 {
        4
    } else {
        1
    }
}

/// Turn encoder counts into whole detents, keeping the remainder in `acc`.
// TRLC-LINKS: REQ-FW-061
pub fn detents(index: u32, counts: i32, acc: &mut i32) -> i32 {
    let k = counts_per_detent(index);
    *acc += counts;
    let d = *acc / k;
    *acc -= d * k;
    d
}

/// LED ring index (spec 06 §6) of footswitch `fs` (0–11). UNVERIFIED: identity.
// TRLC-LINKS: REQ-FW-064
pub fn led_of_fs(fs: u8) -> u8 {
    fs
}

/// Footswitch number shown to the user (1–12).
// TRLC-LINKS: REQ-FW-259
pub fn fs_label(fs: u8) -> u8 {
    fs + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec 10 §3.4: the host-read contacts report as event indices 32–44; select value i
    /// (0–5) reads footswitch i on the first sense line and i + 6 on the second, so index
    /// 32 + n is footswitch n + 1 for n = 0–11, and 44 is the toe switch. Every one of the 13
    /// indices maps, and none of them maps to a panel control.
    #[test]
    // TRLC-LINKS: REQ-FW-060
    fn host_read_switches_follow_spec_10_3_4() {
        for sel in 0..6u32 {
            assert_eq!(switch(32 + sel), Control::Fs(sel as u8), "first sense line");
            assert_eq!(
                switch(32 + sel + 6),
                Control::Fs(sel as u8 + 6),
                "second sense line"
            );
        }
        assert_eq!(switch(44), Control::Toe);
        assert!((32..=44).all(|i| matches!(switch(i), Control::Fs(_) | Control::Toe)));
        assert!(!matches!(switch(31), Control::Fs(_) | Control::Toe));
        assert!(!matches!(switch(45), Control::Fs(_) | Control::Toe));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-060, REQ-FW-061, REQ-FW-259
    fn mapping() {
        let cases = [
            (32, Control::Fs(0)),
            (43, Control::Fs(11)),
            (44, Control::Toe),
            (25, Control::Touch(5)),
        ];
        for (i, c) in cases {
            assert_eq!(switch(i), c, "switch {i}");
        }
        assert_eq!(encoder(7), Enc::Joy);
        assert_eq!(fs_label(0), 1);
        assert_eq!(fs_label(11), 12);
    }

    /// The panel table keeps the documented index order.
    #[test]
    // TRLC-LINKS: REQ-FW-062
    fn panel_switches() {
        use Control::*;
        let cases = [(6, JoyPush), (7, Other(7)), (8, JoyUp), (11, JoyRight)];
        for (i, c) in cases {
            assert_eq!(switch(i), c, "switch {i}");
        }
        let rest = [(12, Home), (15, Action), (17, Preset), (19, PageRight)];
        for (i, c) in rest {
            assert_eq!(switch(i), c, "switch {i}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-061
    fn encoder_detents() {
        let mut acc = 0;
        assert_eq!(detents(0, 3, &mut acc), 0);
        assert_eq!(detents(0, 9, &mut acc), 3);
        assert_eq!(acc, 0);
        assert_eq!(detents(0, -5, &mut acc), -1);
        let mut acc7 = 0;
        assert_eq!(detents(7, -2, &mut acc7), -2);
    }
}
