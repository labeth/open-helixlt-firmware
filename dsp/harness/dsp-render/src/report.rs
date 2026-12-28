// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! What `dsp-render` reports after a render: the message log (`--log`) and, per DSP, the
//! load, link and message-timing summary that the render scripts check.

use crate::host::{HostStub, Logged};
use adsp2146x::{Output, Port};
use board::dsp::DspChip;
use sim_core::Ps;
use std::collections::BTreeSet;

/// Pin changes that `DspChip::outputs` keeps.
const PIN_CHANGES_KEPT: usize = 10_000;

/// `--log`: every DSP -> host message, time in ms after t0.
// TRLC-LINKS: REQ-FW-010
pub fn write_log(h: &HostStub, p: &std::path::Path, t0: Ps) -> Result<(), String> {
    let mut s = String::new();
    for m in &h.log {
        s.push_str(&format!(
            "{:.3} dsp{} {}\n",
            (m.at.saturating_sub(t0)) as f64 / 1e9,
            m.dsp + 1,
            m.words
                .iter()
                .map(|w| format!("{w:08x}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    std::fs::write(p, s).map_err(|e| e.to_string())
}

/// A message of DSP `d` with opcode `op` and at least `min` words.
// TRLC-LINKS: REQ-FW-004, REQ-FW-055
fn is_msg(m: &Logged, d: usize, (op, min): (u32, usize)) -> bool {
    m.dsp == d && m.words[0] == op && m.words.len() >= min
}

/// DSP `d`'s LOAD reports of at least `min` words.
// TRLC-LINKS: REQ-FW-004, REQ-FW-055
fn loads(h: &HostStub, d: usize, min: usize) -> impl DoubleEndedIterator<Item = &Logged> {
    h.log
        .iter()
        .filter(move |m| is_msg(m, d, (dsp_proto::MSG_LOAD, min)))
}

/// The load and errors summary of DSP `d` (0-based).
// TRLC-LINKS: REQ-FW-004, REQ-FW-055, REQ-FW-010, REQ-FW-052
pub fn summary(h: &HostStub, d: usize, t0: Ps) {
    let load: Vec<(f32, f32, u32)> = loads(h, d, 6)
        .map(|m| {
            (
                f32::from_bits(m.words[2]),
                f32::from_bits(m.words[3]),
                m.words[4],
            )
        })
        .collect();
    let gap_us = loads(h, d, 7).map(|m| m.words[6]).max();
    let dropped = loads(h, d, 8).map(|m| m.words[7]).max();
    if let Some(x) = dropped {
        eprintln!("DSP {} host messages dropped as too long: {x}", d + 1);
    }
    link_timing(h, d);
    graph_live(h, d, t0);
    if let Some(g) = gap_us {
        eprintln!(
            "DSP {} longest gap between link services (TX refill): {:.2} ms",
            d + 1,
            g as f64 / 1000.0
        );
    }
    load_line(h, d, &load);
    host_link(h, d);
    let (mean, longest) = h.ack_times(d);
    eprintln!(
        "DSP {} frames acknowledged after {:.2} ms, at most {:.2} ms",
        d + 1,
        mean as f64 / 1e9,
        longest as f64 / 1e9
    );
    report_gap(h, d, t0);
    eprintln!(
        "DSP {} frame count: longest time without a new count {:.2} ms (host watchdog 100 ms)",
        d + 1,
        h.count_gap(d) as f64 / 1e9
    );
    let (bad, lost) = h.link_errors(d);
    if bad + lost > 1 || !h.notes.is_empty() {
        eprintln!(
            "DSP {} link: bad frames {bad}, lost {lost}; {:?}",
            d + 1,
            h.notes
        );
    }
}

/// Every level that DSP `d` drove on FLAG2 and FLAG3 since power-on, in order. The chip keeps
/// a limited number of changes; a full list says so, because a later one is then missing.
// TRLC-LINKS: REQ-FW-340, REQ-FW-341
pub fn flag_pins(chip: &DspChip, d: usize) {
    let driven = |pin: u8| -> String {
        let level = |o: &Output| match o {
            Output::Flag { n, level, .. } if *n == pin => {
                Some(if *level { " high" } else { " low" })
            }
            _ => None,
        };
        chip.outputs.iter().filter_map(level).collect()
    };
    let full = if chip.outputs.len() < PIN_CHANGES_KEPT {
        ""
    } else {
        ", list full"
    };
    eprintln!(
        "DSP {} pins: FLAG2{}, FLAG3{}{full}",
        d + 1,
        driven(2),
        driven(3)
    );
}

/// Every pin of its FLAG, DAI and DPI groups that DSP `d` drove at any time since power-on, however short.
// TRLC-LINKS: REQ-FW-342, REQ-FW-343
pub fn driven_pins(chip: &DspChip, d: usize) {
    let name = |o: &Output| match o {
        Output::Flag { n, .. } if *n < 4 => Some(format!("FLAG{n}")),
        Output::Pin {
            port,
            pin,
            level: Some(_),
            ..
        } => Some(match port {
            Port::Dai => format!("DAI{pin}"),
            Port::Dpi => format!("DPI{pin}"),
        }),
        _ => None,
    };
    let pins: BTreeSet<String> = chip.outputs.iter().filter_map(name).collect();
    let pins: Vec<String> = pins.into_iter().collect();
    eprintln!("DSP {} drives: {}", d + 1, pins.join(" "));
}

/// LOAD words 6..13: block hand-off missed / waited / longest wait (cycles), graph
/// activations late, blocks dropped by DSP 1, messages late, periods skipped while a
/// graph played ("skipped late": an overrun) and while one was built (since boot)
// TRLC-LINKS: REQ-FW-055
fn link_timing(h: &HostStub, d: usize) {
    let Some(m) = loads(h, d, 14).next_back() else {
        return;
    };
    eprintln!(
        "DSP {} link hand-off: missed {}, dropped by DSP 1 {}, waited {}, longest wait {} \
         cycles",
        d + 1,
        m.words[8],
        m.words[12],
        m.words[9],
        m.words[10]
    );
    eprintln!(
        "DSP {} message timing: graph activations late {}, messages late {}, periods \
         skipped late {}, skipped while building {}",
        d + 1,
        m.words[11],
        m.words[13],
        m.words.get(14).copied().unwrap_or(0),
        m.words.get(15).copied().unwrap_or(0)
    );
}

// TRLC-LINKS: REQ-FW-054, REQ-FW-055
// ENGMODEL-LINKS: EVT-GRAPH-DUE
fn graph_live(h: &HostStub, d: usize, t0: Ps) {
    for m in h
        .log
        .iter()
        .filter(|m| is_msg(m, d, (dsp_proto::MSG_GRAPH_LIVE, 5)))
    {
        eprintln!(
            "DSP {} graph live at block {}{} ({:.3} ms after t0), build done {} blocks before",
            d + 1,
            m.words[2],
            if m.words[3] != 0 { " (late)" } else { "" },
            (m.at as f64 - t0 as f64) / 1e9,
            m.words.get(4).map_or(0, |&w| w as i32)
        );
    }
}

// TRLC-LINKS: REQ-FW-004
fn load_line(h: &HostStub, d: usize, loads: &[(f32, f32, u32)]) {
    let naks = h
        .log
        .iter()
        .filter(|m| m.dsp == d && m.words[0] == dsp_proto::MSG_ACK && m.words[4] != 0)
        .count();
    let Some(l) = loads.last() else {
        eprintln!("DSP {}: no load reports, refused messages {}", d + 1, naks);
        return;
    };
    let avg = loads.iter().map(|x| x.0).sum::<f32>() / loads.len() as f32;
    let pk = loads.iter().map(|x| x.1).fold(0f32, f32::max);
    eprintln!(
        "DSP {}: load avg {:.1} % peak {:.1} % overruns {}, refused messages {}",
        d + 1,
        avg,
        pk,
        l.2,
        naks
    );
}

// TRLC-LINKS: REQ-FW-010
fn host_link(h: &HostStub, d: usize) {
    let (inv, lost) = h.link_errors(d);
    eprintln!(
        "DSP {} host link: invalid frames {} (failed the frame check {}, refused by OHL {}), lost {}, stream shifts {}, first frame at halfword {:?}",
        d + 1,
        h.torn(d) + inv,
        h.torn(d),
        inv,
        lost,
        h.shifts(d),
        h.first_offset(d)
    );
    eprintln!(
        "DSP {} host link (OHL): (frames, accepted, duplicates, repeats) {:?}, messages still queued {}, frames resent {}",
        d + 1,
        h.link_state(d),
        h.pending(d),
        h.resent(d)
    );
}

/// longest silence from the DSP after t0 (load/meter reports keep coming on a
/// healthy link; the link_slip scenario checks it)
// TRLC-LINKS: REQ-FW-010
fn report_gap(h: &HostStub, d: usize, t0: Ps) {
    let ats: Vec<Ps> = h
        .log
        .iter()
        .filter(|m| m.dsp == d && m.at >= t0)
        .map(|m| m.at)
        .collect();
    if ats.len() > 1 {
        let gap = ats.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0);
        eprintln!(
            "DSP {} reports after t0 {}, longest gap {:.1} ms",
            d + 1,
            ats.len(),
            gap as f64 / 1e9
        );
    }
}
