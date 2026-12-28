// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! Colours, class names and signs of the screen. Colour is never the only cue: every class also
//! has its icon and its name, every state a word or a shape.
use ohfw_gfx::Color;

// the dark ones are on the display's 5-bit grid, or rounding would tint them
pub const BG: Color = Color::hex(0x080810);
pub const SURFACE: Color = Color::hex(0x182131);
pub const RAISED: Color = Color::hex(0x313952);
pub const LINE: Color = Color::hex(0x525A73);
pub const TEXT: Color = Color::hex(0xF4F5FA);
pub const TEXT2: Color = Color::hex(0xB4BACB);
pub const TEXT3: Color = Color::hex(0x868DA3);
/// The unit's own accent (no sound class): selection, tuner in tune, transport.
pub const ACCENT: Color = Color::hex(0x5FD4B4);
pub const WARN: Color = Color::hex(0xFFB454);
pub const DANGER: Color = Color::hex(0xFF6B5E);

/// Sound classes (contract §3) in id order from 1: contract name, name on the screen, colour.
pub const CLASSES: [(&str, &str, u32); 14] = [
    ("drive", "Drive", 0xE4572E),
    ("amp", "Amp", 0xD98E04),
    ("cab", "Cab", 0xA8773A),
    ("dynamics", "Dynamics", 0x4C9F70),
    ("eq", "EQ & Filter", 0x2FA3A0),
    ("modulation", "Modulation", 0x5B7FDE),
    ("delay", "Delay", 0x3BA7DB),
    ("reverb", "Reverb", 0x8A6FE0),
    ("pitch", "Pitch", 0xC65BCF),
    ("synth", "Synth", 0xE0559A),
    ("keys", "Keys", 0xC9B458),
    ("drums", "Drums", 0xE07A5F),
    ("utility", "Utility", 0x8C96A0),
    ("midi", "MIDI Source", 0x6BBF3F),
];

// TRLC-LINKS: REQ-FW-258
fn class(id: u32) -> &'static (&'static str, &'static str, u32) {
    // an id this version does not know is shown as a utility
    CLASSES
        .get((id as usize).wrapping_sub(1))
        .unwrap_or(&CLASSES[12])
}

/// The class id of a contract class name (0: unknown).
// TRLC-LINKS: REQ-FW-258
pub fn class_id(name: &str) -> u32 {
    let name = match name {
        "eq/filter" | "filter" => "eq",
        "MIDI source" | "midi source" => "midi",
        n => n,
    };
    CLASSES
        .iter()
        .position(|c| c.0 == name)
        .map_or(0, |i| i as u32 + 1)
}

// TRLC-LINKS: REQ-FW-258
pub fn class_name(id: u32) -> &'static str {
    class(id).1
}

/// The icon of a class (its contract name).
// TRLC-LINKS: REQ-FW-258
pub fn class_icon(id: u32) -> &'static str {
    class(id).0
}

/// 0xRRGGBB, also for the footswitch rings.
// TRLC-LINKS: REQ-FW-258
pub fn class_rgb(id: u32) -> u32 {
    class(id).2
}

// TRLC-LINKS: REQ-FW-258
pub fn class_color(id: u32) -> Color {
    Color::hex(class_rgb(id))
}

/// `c`, lightened until it can be read on the surface colours (contrast 4 or more).
// TRLC-LINKS: REQ-FW-258
pub fn readable(c: Color) -> Color {
    let mut out = c;
    let mut t = 0;
    while out.contrast(RAISED) < 4.0 && t < 32 {
        t += 2;
        out = c.mix(Color::WHITE, t);
    }
    out
}

/// Text on a surface of colour `c`.
// TRLC-LINKS: REQ-FW-258
pub fn on(c: Color) -> Color {
    if c.contrast(BG) >= c.contrast(TEXT) {
        BG
    } else {
        TEXT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn colours_can_be_read() {
        for bg in [BG, SURFACE] {
            assert!(TEXT.contrast(bg) > 12.0);
            assert!(TEXT2.contrast(bg) > 7.0);
            assert!(TEXT3.contrast(bg) > 4.5);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn class_colours_can_be_read() {
        for i in 1..=14 {
            let c = class_color(i);
            assert!(c.contrast(BG) > 3.0, "{} {}", class_name(i), c.contrast(BG));
            assert!(readable(c).contrast(SURFACE) > 4.0);
            assert!(
                on(c).contrast(c) >= 4.3,
                "{} {}",
                class_name(i),
                on(c).contrast(c)
            );
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-258
    fn every_class_has_its_sign_and_name() {
        for i in 1..=14 {
            assert!(ohfw_gfx::icon(class_icon(i)).is_some());
            assert_eq!(class_id(class_icon(i)), i);
        }
        assert_eq!(class_name(99), "Utility");
    }
}
