// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! `cargo run -p ohfw-screen --example module_png -- DIR`: the sample modules as raw x1555 frames.
use ohfw_screen::{render, samples, Chosen, State, HEIGHT, WIDTH};

/// Page, on, touched control.
const SHOTS: [(usize, bool, Option<usize>); 3] =
    [(0, true, Some(0)), (1, true, Some(1)), (0, false, None)];

// TRLC-LINKS: REQ-FW-259
fn main() {
    let dir = std::env::args().nth(1).expect("output directory");
    for s in samples::ALL {
        for shot in SHOTS.iter().filter(|(page, ..)| *page < s.pages.len()) {
            save(&dir, s, *shot);
        }
    }
}

// TRLC-LINKS: REQ-FW-259
fn save(dir: &str, s: &samples::Sample, (page, on, touched): (usize, bool, Option<usize>)) {
    let chosen = [Chosen {
        param: 0,
        name: "Bright 2x12 open back",
        note: "40 of 200 ms used",
    }];
    let st = State {
        page,
        on,
        touched,
        meters: &[-14.0],
        items: if on { &chosen } else { &[] },
        marks: if s.class == 14 { "experimental" } else { "" },
        ..State::default()
    };
    let mut fb = vec![0u16; WIDTH * HEIGHT];
    render((s.uijs().as_bytes(), &s.parm()), &st, &mut fb).expect("sample");
    let raw: Vec<u8> = fb.iter().flat_map(|p| p.to_le_bytes()).collect();
    let name = format!("{dir}/{}-{page}{on}.raw", s.name.replace(' ', "_"));
    std::fs::write(name, raw).expect("write");
}
