// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! What the DSPs may drive although no document says that these pins are outputs of theirs: nothing,
//! until somebody has measured them on a board. If the board drives such a pin as well, two outputs work
//! against each other, and that can damage a part. HELLO tells each DSP (docs/dsp-protocol.md §3).

/// The bits of the word `pins` that every unit sends. Before a bit may be set, its pins are measured as
/// inputs (docs/first-trials.md), and they move from `dsp/board/pins-guess.txt` to
/// `dsp/board/pins.txt` with that source. It is no setting: it is the same for every unit.
pub const DRIVEN: u32 = 0;

/// A bit of the word `pins`.
pub const USB_AUDIO: u32 = 1 << 0;
pub const OUTPUTS_B: u32 = 1 << 1;

/// What the player calls the signals, and the bit that turns each on.
const SIGNALS: [(&str, u32); 3] = [
    ("Headphones", OUTPUTS_B),
    ("S/PDIF", OUTPUTS_B),
    ("USB audio", USB_AUDIO),
];

/// The signals that are off with this word.
// TRLC-LINKS: REQ-FW-346
pub fn off(driven: u32) -> impl Iterator<Item = &'static str> {
    let is_off = move |s: &(&str, u32)| driven & s.1 == 0;
    SIGNALS.into_iter().filter(is_off).map(|s| s.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const SOURCED: &str = include_str!("../../../../../dsp/board/pins.txt");
    const GUESSED: &str = include_str!("../../../../../dsp/board/pins-guess.txt");

    /// The pins that a bit turns on, as the DSPs do it (docs/dsp-protocol.md §3).
    const PINS: [(u32, &str, &str); 4] = [
        (USB_AUDIO, "dsp1", "DAI5"),
        (USB_AUDIO, "dsp1", "DAI8"),
        (USB_AUDIO, "dsp1", "DAI20"),
        (OUTPUTS_B, "dsp2", "DAI20"),
    ];

    /// Chip, pin and source of each line of a list.
    // TRLC-LINKS: REQ-FW-345
    fn list(text: &'static str) -> Vec<[&'static str; 3]> {
        let lines = text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty());
        let fields = |l: &'static str| {
            let f: Vec<&str> = l.split('|').map(str::trim).collect();
            [f[0], f[1], f[3]]
        };
        lines.map(fields).collect()
    }

    /// The pins that this word turns on and that have no source.
    // TRLC-LINKS: REQ-FW-345
    fn unknown(word: u32) -> Vec<(&'static str, &'static str)> {
        let sourced = list(SOURCED);
        let on = PINS.iter().filter(|p| word & p.0 != 0);
        let pins = on.map(|p| (p.1, p.2));
        let has_source =
            |(chip, pin): &(&str, &str)| sourced.iter().any(|l| l[0] == *chip && l[1] == *pin);
        pins.filter(|p| !has_source(p)).collect()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-345
    fn only_pins_with_a_source_are_driven() {
        assert!(!list(SOURCED).is_empty());
        assert_eq!(unknown(DRIVEN), []);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-345
    fn the_guessed_pins_are_those_of_the_bits() {
        let guessed = list(GUESSED);
        for [chip, pin, source] in guessed.iter().copied() {
            let bit = PINS.iter().find(|p| (p.1, p.2) == (chip, pin)).unwrap().0;
            assert_eq!(source, alloc::format!("guess, bit {}", bit.ilog2()));
            assert!(unknown(bit).contains(&(chip, pin)), "{chip} {pin}");
        }
        let all = unknown(USB_AUDIO | OUTPUTS_B);
        assert_eq!(all.len(), guessed.len(), "every pin is in one of the lists");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-346
    fn what_is_off_is_named() {
        let names = |word| off(word).collect::<Vec<_>>();
        assert_eq!(names(0), ["Headphones", "S/PDIF", "USB audio"]);
        assert_eq!(names(USB_AUDIO), ["Headphones", "S/PDIF"]);
        assert_eq!(names(OUTPUTS_B), ["USB audio"]);
    }
}
