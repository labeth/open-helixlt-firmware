// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Booting both DSPs until their links run and the engine answered HELLO, with the boot-time
//! debugging output (`--watch`, `-v`, `DSP_RENDER_SPI`, `DSP_RENDER_DMATRACE`).

use crate::cli::Args;
use crate::rig::{Rig, Ring};
use board::dsp::DspChip;
use sim_core::{Ps, PS_PER_S};
use std::time::Instant;

/// A watched data address: (name as given, address).
pub type Watch = (String, u32);

/// `--watch` addresses of `a` (needs `--map`).
fn watch_list(a: &Args) -> Result<Vec<Watch>, String> {
    let Some(m) = &a.map else {
        return Ok(vec![]);
    };
    let text = std::fs::read_to_string(m).map_err(|e| e.to_string())?;
    let mut watch = Vec::new();
    for w in &a.watch {
        watch.extend(watch_addrs(w, &text));
    }
    Ok(watch)
}

/// The addresses `0xADDR` or `SYMBOL[+OFFSET]` (every map symbol of that name) stand for.
fn watch_addrs(w: &str, map: &str) -> Vec<Watch> {
    if let Some(h) = w.strip_prefix("0x") {
        return u32::from_str_radix(h, 16)
            .ok()
            .map(|adr| (w.to_string(), adr))
            .into_iter()
            .collect();
    }
    let (name, off) = match w.split_once('+') {
        Some((n, o)) => (n, o.parse::<u32>().unwrap_or(0)),
        None => (w, 0),
    };
    map.lines()
        .filter_map(|line| map_symbol(line, name))
        .map(|adr| (w.to_string(), adr + off))
        .collect()
}

/// The address of a map symbol line of `_NAME` (or a local `_NAME.N`).
fn map_symbol(line: &str, name: &str) -> Option<u32> {
    let t: Vec<&str> = line.split_whitespace().collect();
    let named =
        t.len() >= 4 && (t[3] == format!("_{name}") || t[3].starts_with(&format!("_{name}.")));
    if !named {
        return None;
    }
    u32::from_str_radix(t[0].trim_start_matches("0x"), 16).ok()
}

/// Each DSP's HELLO no earlier than this. DSP_RENDER_HELLO_MS=a,b: ms of simulated time (a
/// host that brings its links up one after the other)
// TRLC-LINKS: REQ-FW-051
pub fn hello_times() -> [Ps; 2] {
    let hello_at: Vec<Ps> = std::env::var("DSP_RENDER_HELLO_MS")
        .ok()
        .map(|v| {
            v.split(',')
                .map(|x| x.trim().parse::<u64>().unwrap_or(0) * (PS_PER_S / 1000))
                .collect()
        })
        .unwrap_or_default();
    [
        hello_at.first().copied().unwrap_or(0),
        hello_at.get(1).copied().unwrap_or(0),
    ]
}

/// The register values `names` of a DSP, `NAME=Some(v)`.
fn regs(c: &DspChip, names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("{n}={:x?}", c.per.reg_addr(n).and_then(|a| c.per.peek(a))))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The watched words of a DSP, `NAME=0xV`.
pub fn watched(c: &DspChip, watch: &[Watch]) -> String {
    watch
        .iter()
        .map(|(n, adr)| format!("{n}={:#x}", c.sharc.read_dm32(*adr).unwrap_or(0)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The link port registers of both DSPs and the watched words (`--watch`, while rendering).
pub fn print_link_regs(r: &Rig, watch: &[Watch]) {
    for (k, id) in [r.d1, r.d2].into_iter().enumerate() {
        let c = r.dsp(id);
        let names = [
            "LCTL0", "IILB0", "CLB0", "LSTAT0", "LCTL1", "IILB1", "CLB1", "LSTAT1",
        ];
        eprintln!(
            "  run dsp{} pc {:#x} {} | {}",
            k + 1,
            c.sharc.core.pc,
            watched(c, watch),
            regs(c, &names)
        );
    }
}

/// The index after the last gap of more than 20 µs in an SPI log.
fn last_gap(log: &[(Ps, u32, u32)]) -> usize {
    (1..log.len())
        .rfind(|&i| log[i].0 - log[i - 1].0 > 20_000_000)
        .unwrap_or(0)
}

/// The boot loop's state.
pub struct Boot<'a> {
    pub a: &'a Args,
    pub watch: Vec<Watch>,
    pub ring: Ring,
    /// wall time from the start of the boot
    pub wall: Instant,
    limit: Ps,
    dumped: bool,
    /// DSP_RENDER_DMATRACE=LO-HI (hex): print DSP 1 DMA writes into that address range
    dmatrace: Option<(u32, u32)>,
    dmatrace_n: u32,
}

impl<'a> Boot<'a> {
    // TRLC-LINKS: REQ-FW-050, REQ-FW-051
    pub fn new(a: &'a Args, ring: Ring) -> Result<Boot<'a>, String> {
        let wall = Instant::now();
        let limit = std::env::var("DSP_RENDER_LIMIT_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .map_or(2 * PS_PER_S, |ms| ms * (PS_PER_S / 1000));
        let watch = watch_list(a)?;
        let dmatrace = std::env::var("DSP_RENDER_DMATRACE").ok().and_then(|v| {
            let (l, h) = v.split_once('-')?;
            let p = |x: &str| u32::from_str_radix(x.trim_start_matches("0x"), 16).ok();
            Some((p(l)?, p(h)?))
        });
        Ok(Boot {
            a,
            watch,
            ring,
            wall,
            limit,
            dumped: false,
            dmatrace,
            dmatrace_n: 0,
        })
    }

    /// Runs `r` in 1 ms steps until both DSPs answered HELLO.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-051
    pub fn run(&mut self, r: &mut Rig) -> Result<(), String> {
        if self.dmatrace.is_some() {
            r.dsp_mut(r.d1).per.trace_enabled = true;
        }
        loop {
            let t = r.b.now() + PS_PER_S / 1000;
            r.b.run_until(t);
            self.dma_trace(r);
            self.spi_dump(r);
            if hellos_answered(r)? {
                return Ok(());
            }
            if self.a.verbose && r.b.now() % (PS_PER_S / 10) < PS_PER_S / 1000 {
                self.report(r);
            }
            if r.b.now() > self.limit {
                return Err(self.not_up(r));
            }
        }
    }

    fn dma_trace(&mut self, r: &mut Rig) {
        let Some((lo, hi)) = self.dmatrace else {
            return;
        };
        for x in r.dsp_mut(r.d1).per.take_trace() {
            if dma_write_in(&x, lo, hi) && self.dmatrace_n < 40 && x.at > 141 * PS_PER_S / 1000 {
                self.dmatrace_n += 1;
                eprintln!(
                    "  dma write {:?} at {} ps: [{:#x}] = {:#x}",
                    x.initiator, x.at, x.addr, x.value
                );
            }
        }
    }

    /// DSP_RENDER_SPI: once, 2 ms after DSP 1's ready line, the SPI exchanges around the end
    /// of the boot stream and the link start, and the watched words.
    fn spi_dump(&mut self, r: &Rig) {
        if std::env::var("DSP_RENDER_SPI").is_err() || self.dumped {
            return;
        }
        let ready = r.host().ready_at(0);
        if ready.is_none_or(|t| r.b.now() <= t + 2 * PS_PER_S / 1000) {
            return;
        }
        self.dumped = true;
        let c = r.dsp(r.d1);
        let log = &c.spi_log;
        let gap_at = last_gap(log);
        eprintln!(
            "  spi log {} exchanges, last gap before index {gap_at}",
            log.len()
        );
        for (i, (t, m, rx)) in log
            .iter()
            .enumerate()
            .skip(gap_at.saturating_sub(6))
            .take(20)
        {
            eprintln!("  spi[{i}] {t} mosi {m:04x} miso {rx:04x}");
        }
        for (n, adr) in &self.watch {
            let v: Vec<String> = (0..8)
                .map(|k| format!("{:08x}", c.sharc.read_dm32(adr + k).unwrap_or(0)))
                .collect();
            eprintln!("  {n}: {}", v.join(" "));
        }
    }

    /// `-v`: every 100 ms of boot, each DSP's SPI registers, PC, clock and link errors.
    fn report(&self, r: &Rig) {
        for k in 0..2 {
            report_dsp(r, k, &self.watch);
        }
        let h = r.host();
        eprintln!(
            "  boot {:.0} ms: ready {:?} {:?}, {} messages (wall {:.1} s)",
            r.b.now() as f64 / 1e9,
            h.ready_at(0).map(|t| t / 1_000_000_000),
            h.ready_at(1).map(|t| t / 1_000_000_000),
            h.log.len(),
            self.wall.elapsed().as_secs_f64()
        );
    }

    /// The state of a boot that did not finish in time, as the error.
    // TRLC-LINKS: REQ-FW-050
    fn not_up(&self, r: &Rig) -> String {
        for id in [r.d1, r.d2] {
            let c = r.dsp(id);
            eprintln!("  outputs: {:?}", &c.outputs[..c.outputs.len().min(12)]);
        }
        Rig::print_ring(&self.ring);
        let h = r.host();
        format!(
            "DSPs not up after 2 s: ready {:?} {:?}, linked {} {}, notes {:?}",
            h.ready_at(0),
            h.ready_at(1),
            h.linked(0),
            h.linked(1),
            h.notes
        )
    }
}

/// A DMA write to memory in `lo..=hi`.
fn dma_write_in(x: &adsp2146x::TraceRec, lo: u32, hi: u32) -> bool {
    x.write && x.name == "mem" && (lo..=hi).contains(&x.addr)
}

/// DSP `k`'s (0-based) SPI registers, PC, clock, link errors and watched words.
fn report_dsp(r: &Rig, k: usize, watch: &[Watch]) {
    let c = r.dsp([r.d1, r.d2][k]);
    let vals = watched(c, watch);
    let extra = std::env::var("DSP_RENDER_REGS").unwrap_or_default();
    let names: Vec<&str> = ["SPICTL", "SPISTAT", "SPIFLG", "SPIBAUD"]
        .into_iter()
        .chain(extra.split(',').filter(|n| !n.is_empty()))
        .collect();
    let regs: Vec<String> = names
        .iter()
        .map(|n| {
            let v = c.per.reg_addr(n).and_then(|a| c.per.peek(a));
            format!("{n}={v:x?}")
        })
        .collect();
    eprintln!("  dsp{} regs {}", k + 1, regs.join(" "));
    let h = r.host();
    eprintln!(
        "  dsp{}: pc {:#x} cclk {} MHz link errors {:?} {}",
        k + 1,
        c.sharc.core.pc,
        c.sharc.side.clock.hz / 1_000_000,
        h.link_errors(k),
        vals
    );
}

/// Both DSPs answered HELLO (their boot self-tests are reported; a failed link CRC test is
/// the error).
// TRLC-LINKS: REQ-FW-050, REQ-FW-051, REQ-FW-124
// ENGMODEL-LINKS: EVT-DSP-HELLO
fn hellos_answered(r: &Rig) -> Result<bool, String> {
    let h = r.host();
    let mut hellos = h.log.iter().filter(|m| m.words[0] == dsp_proto::MSG_HELLO);
    if hellos.clone().count() < 2 {
        return Ok(false);
    }
    for m in hellos.by_ref() {
        // HELLO word 5 (message word 7): boot self-test results; bit 0 (link CRC) is
        // fatal, the DDR2 bits are reported; word 6: DDR2 MiB found
        let st = m.words.get(7).copied().unwrap_or(0);
        if st & 1 != 0 {
            return Err(format!("DSP {} boot self-test failed: {st:#x}", m.dsp + 1));
        }
        eprintln!(
            "DSP {} HELLO: self-test {st:#x}, DDR2 {} MiB",
            m.dsp + 1,
            m.words.get(8).copied().unwrap_or(0)
        );
    }
    Ok(true)
}
