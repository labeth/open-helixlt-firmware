// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Every page looks as it did when it was last looked at.
use super::*;
use crate::scenes;
use ohfw_proto::crc::crc32;
use ohfw_screen::{Canvas, List, HEIGHT, WIDTH};

/// Name and checksum of each picture. After a wanted change look at all of them
/// (`cargo run -p ohfw-xtask -- preview`), then put the lines the test prints into the file.
const LOOKED_AT: &str = include_str!("pictures.txt");

// TRLC-LINKS: REQ-FW-259
fn checksum(u: &Unit) -> u32 {
    let mut l = List::default();
    crate::ui::draw(&mut l, &u.app);
    let mut fb = alloc::vec![0u16; WIDTH * HEIGHT];
    l.draw(&mut Canvas::new(&mut fb, WIDTH));
    let bytes: Vec<u8> = fb.iter().flat_map(|p| p.to_le_bytes()).collect();
    crc32(&bytes)
}

#[test]
// TRLC-LINKS: REQ-FW-259, REQ-FW-258, REQ-FW-257
fn every_page_looks_as_it_was_last_looked_at() {
    let mut now = String::new();
    scenes::all(&mut |u, name| now += &alloc::format!("{name} {:08x}\n", checksum(u)));
    let changed = now.lines().zip(LOOKED_AT.lines()).filter(|(a, b)| a != b);
    let changed: Vec<&str> = changed.map(|(a, _)| a).collect();
    assert!(now == LOOKED_AT, "changed: {changed:?}\n{now}");
}
