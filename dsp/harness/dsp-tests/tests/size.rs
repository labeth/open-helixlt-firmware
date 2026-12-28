// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Where the sections of the image lie: board/engine21469.mem gives each its place.

/// The sections of each place, with its first and last address in the words of its view.
const PLACES: [(&str, u32, u32); 7] = [
    (".ivt", 0x8C000, 0x8C0FF),
    (".text", 0x92100, 0x93FFF), // the code of modules lies before it
    (".text2", 0xAC000, 0xB2ABF),
    (".data .rodata .bss", 0xBC020, 0xBDFF7), // the words that a start keeps follow
    (".bss2", 0xC0000, 0xC7FFF),
    (".bss3", 0xE0000, 0xE77FF), // the stack follows
    (".ext .extbss", 0x30_0000, 0x30_FFFF),
];

/// Neither the code of modules nor the kept words nor the stack is in a section.
// TRLC-LINKS: REQ-FW-014
#[test]
fn the_sections_lie_in_their_places() {
    let mut sections = dsp_tests::run::image().section_sizes();
    sections.retain(|(_, start, _)| *start != 0); // the others are notes of the tools, not in memory
    assert!(sections.len() >= 9, "{sections:?}");
    for (name, start, words) in sections {
        let of = |(names, ..): &&(&str, u32, u32)| names.split(' ').any(|n| n == name.as_str());
        let (_, first, last) = PLACES.iter().find(of).expect("a section without a place");
        let end = start + words as u32 - 1;
        assert!(
            *first <= start && end <= *last,
            "{name}: {start:#x} to {end:#x}"
        );
    }
}
