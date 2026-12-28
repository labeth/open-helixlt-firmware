// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Kani proofs of the editor protocol frame layer (`ohep`): every input the USB editor pipe can
//! deliver, up to the bounds below, is checked or refused without a panic, and what `build`
//! writes `parse` reads back. Run by `scripts/kani.sh`; recorded in model/generated/kani/.
#![cfg(kani)]

use crate::ohep::{build, parse, FrameError, Rd, HEADER, TRAILER};

/// Longest frame the harnesses try: a header, a trailer and a payload of four bytes.
const FRAME: usize = HEADER + 4 + TRAILER;

/// Stand-in for `crc32` in the framing proofs: a cheap function of every byte. The table CRC
/// itself is checked against its known vectors by the unit tests of `crc`.
fn crc_stand_in(data: &[u8]) -> u32 {
    data.iter()
        .fold(0x1234_5678u32, |c, &b| c.rotate_left(5) ^ u32::from(b))
}

// TRLC-LINKS: REQ-FW-012
#[kani::proof]
#[kani::unwind(25)]
// Sound for these properties: build and parse both call crc32, and they hold for any
// deterministic checksum of the bytes; proving the table CRC equal to itself is what made the
// solver slow.
#[kani::stub(crate::crc::crc32, crc_stand_in)]
fn parse_accepts_only_frames_that_hold_their_payload() {
    let f: [u8; FRAME] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= FRAME);
    let r = parse(&f[..n]);
    if let Ok((h, p)) = r {
        assert_eq!(p.len(), h.len as usize);
        assert!(HEADER + p.len() + TRAILER <= n);
        assert!(p == &f[HEADER..HEADER + p.len()]);
    }
    kani::cover!(r.is_ok(), "a frame with a matching checksum is accepted");
    kani::cover!(
        r == Err(FrameError::Crc),
        "a frame with a wrong checksum is refused"
    );
    kani::cover!(
        r == Err(FrameError::Length),
        "a length past the frame is refused"
    );
}

// TRLC-LINKS: REQ-FW-012
#[kani::proof]
#[kani::unwind(25)]
// Sound for these properties: build and parse both call crc32, and they hold for any
// deterministic checksum of the bytes; proving the table CRC equal to itself is what made the
// solver slow.
#[kani::stub(crate::crc::crc32, crc_stand_in)]
fn parse_reads_back_what_build_writes() {
    let payload: [u8; 4] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= payload.len());
    let (flags, ty, seq): (u8, u16, u32) = (kani::any(), kani::any(), kani::any());
    let mut out = [0u8; FRAME];
    let n = build(&mut out, (flags, ty, seq), &payload[..len]);
    assert_eq!(n, HEADER + len + TRAILER);
    let (h, p) = parse(&out[..n]).unwrap();
    assert_eq!(
        (h.flags, h.ty, h.seq, h.len as usize),
        (flags, ty, seq, len)
    );
    assert!(p == &payload[..len]);
    kani::cover!(len == payload.len(), "the longest payload round-trips");
}

// TRLC-LINKS: REQ-FW-012
#[kani::proof]
#[kani::unwind(25)]
// Sound for these properties: build and parse both call crc32, and they hold for any
// deterministic checksum of the bytes; proving the table CRC equal to itself is what made the
// solver slow.
#[kani::stub(crate::crc::crc32, crc_stand_in)]
fn build_writes_nothing_past_a_short_buffer() {
    let len: usize = kani::any();
    let room: usize = kani::any();
    kani::assume(len <= 4 && room <= FRAME);
    let mut out = [0u8; FRAME];
    let n = build(&mut out[..room], (0, 0, 0), &[7u8; 4][..len]);
    let fits = HEADER + len + TRAILER <= room;
    assert_eq!(n, if fits { HEADER + len + TRAILER } else { 0 });
    kani::cover!(!fits, "a buffer too short for the frame");
    kani::cover!(fits, "a buffer that holds the frame");
}

/// One read of the payload reader, chosen by `op`.
fn read_one(r: &mut Rd<'_>, op: u8) -> bool {
    match op % 6 {
        0 => r.u8().is_some(),
        1 => r.u16().is_some(),
        2 => r.u32().is_some(),
        3 => r.str().is_some(),
        4 => r.bytes().is_some(),
        _ => r.id().is_some(),
    }
}

// TRLC-LINKS: REQ-FW-012
#[kani::proof]
#[kani::unwind(7)]
fn payload_reader_never_reads_past_the_payload() {
    let b: [u8; 6] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= b.len());
    let mut r = Rd::new(&b[..n]);
    let start: usize = kani::any();
    kani::assume(start <= n);
    r.i = start;
    let op: u8 = kani::any();
    let ok = read_one(&mut r, op);
    assert!(r.i <= n);
    // a failed fixed-size read leaves the cursor; a failed bytes read may have taken its 4-byte
    // length; a failed str read may have taken its length and text that is not UTF-8
    let moved_on_failure = match op % 6 {
        3 => r.i - start,
        4 => 4,
        _ => 0,
    };
    assert!(ok || r.i == start || r.i == start + moved_on_failure);
    kani::cover!(ok && r.i == n, "a read consumes the rest of the payload");
    kani::cover!(!ok, "a read past the end fails");
}
