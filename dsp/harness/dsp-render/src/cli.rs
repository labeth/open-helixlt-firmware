// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The command line of `dsp-render` (see the crate documentation) and the small parsers its
//! values need.

use sim_core::{Ps, PS_PER_S};
use std::path::PathBuf;

pub struct Args {
    pub ldr: Vec<PathBuf>,
    pub script: Option<PathBuf>,
    pub midi: Vec<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub time: Ps,
    pub log: Option<PathBuf>,
    pub verbose: bool,
    /// map file + symbols to print during boot (debugging)
    pub map: Option<PathBuf>,
    pub watch: Vec<String>,
    /// extra 16-bit host exchanges before the first frame (link start-up alignment)
    pub link_pad: u32,
    /// DDR2 part size in MiB (0: unlimited); addresses past it alias, as on a smaller part
    pub ddr2_mib: u32,
    /// absolute time of the links' first frame, and t0 after it
    pub link_start: Ps,
    pub t0_after: Ps,
    /// without the word of `HELLO` for full level: the outputs stay 42 dB down
    pub low: bool,
    /// pins of unknown use that the host lets the DSPs drive (`HELLO` word 2)
    pub pins: Option<u32>,
    /// the accelerators and the core do not wait for each other: what is counted elsewhere is not seen here
    pub no_accelerator_waits: bool,
}

// TRLC-LINKS: REQ-FW-055
pub fn parse_time(s: &str) -> Result<Ps, String> {
    let (n, mul) = if let Some(v) = s.strip_suffix("ms") {
        (v, PS_PER_S / 1000)
    } else if let Some(v) = s.strip_suffix('s') {
        (v, PS_PER_S)
    } else {
        (s, PS_PER_S)
    };
    let f: f64 = n.parse().map_err(|_| format!("bad time {s}"))?;
    Ok((f * mul as f64) as Ps)
}

/// Stores the value of one option.
type Setter = fn(&mut Args, String) -> Result<(), String>;

/// The options that take a value (`take` has those without).
const OPTIONS: &[(&str, Setter)] = &[
    ("--ldr", |a, v| {
        a.ldr.push(v.into());
        Ok(())
    }),
    ("--script", |a, v| {
        a.script = Some(v.into());
        Ok(())
    }),
    ("--midi", |a, v| {
        a.midi.push(v);
        Ok(())
    }),
    ("--in", |a, v| {
        a.inputs.push(v);
        Ok(())
    }),
    ("--out", |a, v| {
        a.outputs.push(v);
        Ok(())
    }),
    ("--time", |a, v| {
        a.time = parse_time(&v)?;
        Ok(())
    }),
    ("--log", |a, v| {
        a.log = Some(v.into());
        Ok(())
    }),
    ("--map", |a, v| {
        a.map = Some(v.into());
        Ok(())
    }),
    ("--watch", |a, v| {
        a.watch = v.split(',').map(String::from).collect();
        Ok(())
    }),
    ("--ddr2-mib", |a, v| {
        a.ddr2_mib = v.parse().map_err(|_| "--ddr2-mib N".to_string())?;
        Ok(())
    }),
    ("--link-start", |a, v| {
        a.link_start = parse_time(&v)?;
        Ok(())
    }),
    ("--t0", |a, v| {
        a.t0_after = parse_time(&v)?;
        Ok(())
    }),
    ("--pins", |a, v| {
        a.pins = Some(v.parse().map_err(|_| "--pins N".to_string())?);
        Ok(())
    }),
    ("--link-pad", |a, v| {
        a.link_pad = v.parse().map_err(|_| "--link-pad N".to_string())?;
        Ok(())
    }),
];

impl Args {
    // TRLC-LINKS: REQ-FW-001, REQ-FW-055
    fn new() -> Args {
        Args {
            ldr: vec![],
            script: None,
            midi: vec![],
            inputs: vec![],
            outputs: vec![],
            time: PS_PER_S,
            log: None,
            verbose: false,
            map: None,
            watch: vec![],
            link_pad: 0,
            ddr2_mib: 0,
            link_start: 400 * (PS_PER_S / 1000),
            t0_after: 40 * (PS_PER_S / 1000),
            low: false,
            pins: None,
            no_accelerator_waits: false,
        }
    }

    /// Takes argument `x`, and its value from `rest` when the option has one.
    // TRLC-LINKS: REQ-FW-001, REQ-FW-055
    fn take(&mut self, x: &str, rest: &mut impl Iterator<Item = String>) -> Result<(), String> {
        match x {
            "-v" => self.verbose = true,
            "--low" => self.low = true,
            "--no-accelerator-waits" => self.no_accelerator_waits = true,
            _ => return self.take_value(x, rest),
        }
        Ok(())
    }

    /// The same for an option that has a value, or a file.
    // TRLC-LINKS: REQ-FW-055
    fn take_value(
        &mut self,
        x: &str,
        rest: &mut impl Iterator<Item = String>,
    ) -> Result<(), String> {
        let set = OPTIONS
            .iter()
            .find(|(name, _)| *name == x)
            .map(|&(_, set)| set)
            .ok_or(format!("unknown argument {x}"))?;
        let v = rest.next().ok_or(format!("{x} needs a value"))?;
        set(self, v)
    }

    // TRLC-LINKS: REQ-FW-001, REQ-FW-055
    fn check(self) -> Result<Args, String> {
        if self.ldr.is_empty() {
            return Err("--ldr is required (once for both DSPs, or twice)".into());
        }
        Ok(self)
    }
}

/// The program's arguments.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
pub fn args() -> Result<Args, String> {
    let mut a = Args::new();
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        a.take(&x, &mut it)?;
    }
    a.check()
}

// TRLC-LINKS: REQ-FW-050
// ENGMODEL-LINKS: DO-FW-ENGINE-IMAGE
pub fn read_stream(p: &PathBuf) -> Result<Vec<u32>, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(b.chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], *c.get(3).unwrap_or(&0)]))
        .collect())
}

/// "dsp1:13" -> (1, 13)
// TRLC-LINKS: REQ-FW-001
pub fn dsp_pin(s: &str) -> Result<(u8, u8), String> {
    let (d, p) = s.split_once(':').ok_or(format!("{s}: want dspN:PIN"))?;
    let d: u8 = d
        .strip_prefix("dsp")
        .and_then(|x| x.parse().ok())
        .ok_or(format!("{s}: dsp1 or dsp2"))?;
    Ok((d, p.parse().map_err(|_| format!("{s}: pin"))?))
}
