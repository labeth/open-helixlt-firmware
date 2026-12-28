//! Run-time helpers the image uses (libsharc-rt rt.c, built by the pinned compiler).
use dsp_tests::run;

// TRLC-LINKS: REQ-FW-001, REQ-FW-002, REQ-FW-003
#[test]
fn unsigned_remainder() {
    let mut d = run::dsp();
    for (a, b) in [
        (0u32, 4u32),
        (1, 4),
        (2, 4),
        (3, 4),
        (4, 4),
        (5, 4),
        (4095, 4096),
        (4096, 4096),
        (7, 3),
        (1000000, 7),
    ] {
        let (_, r) = d.call_ret("__sharc_urem", &[a, b]).unwrap();
        assert_eq!(r, a % b, "{a} % {b}");
    }
}
