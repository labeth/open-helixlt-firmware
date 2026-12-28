// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Render scripts: one message per line, `TIME DSP COMMAND ARGS...` (`#` comments).
//!
//! TIME in ms after t0 (or `5s`); DSP = 1, 2 or `both`. Commands (docs/dsp-protocol.md):
//!
//! ```text
//! graph_begin | graph_end
//! node SLOT TYPE PART FLAGS in=A,B out=C,D     TYPE by name (gain, looper, ...) or number;
//!                                              m1, m2...: the module with that resource id;
//!                                              FLAGS: 0 or add; buffers by name (in0, g3...)
//! param SLOT INDEX VALUE [RAMP_MS]
//! volume FACTOR [RAMP_MS]                      of the converter outputs, 0 to 1; 1 without this line
//! bypass SLOT on|off|trails
//! note_on PART NOTE VELOCITY | note_off PART NOTE | bend PART SEMITONES | control PART ID VALUE
//! transport play|stop BPM [SWING [POSITION]]
//! sync BPM POSITION                            host phase reference (TP_SYNC), position in 16ths
//! pattern ID STEPS LANES V,V,V...             velocities step-major, 0..127
//! chain ID,ID,...
//! notes N,N,...                               the MIDI note of each sequencer lane
//! route PART|none REPORT                      where the events of MIDI sources go
//! command SLOT CMD [ARGS...]
//! meters PERIOD_MS BUF,BUF...  |  load PERIOD_MS  |  raw HEXWORD...
//! stand MS                                    the program of the host stands still for so long; its
//!                                             hardware sends the last frame again and again
//! restart                                      the host resets the DSP and boots it again; what is for it
//!                                             later waits until its link is up
//! slip HALVES                                 link fault: the host sends HALVES extra 16-bit
//!                                              words between two frames (DSP word alignment
//!                                              moves by half a word per odd count)
//! resource ID KIND FILE                        FILE: raw little-endian 32-bit words (e.g.
//!                                              float32 IR samples or an .ohm model), sent as
//!                                              RES_BEGIN, RES_DATA chunks, RES_END
//! module ID FILE.ohx                           the DSP image of a sound module
//! free ID|all
//! ```

use dsp_proto as p;
use sim_core::{Ps, PS_PER_S};

// TRLC-LINKS: REQ-FW-010
fn num<T: std::str::FromStr>(s: &str, what: &str) -> Result<T, String> {
    s.parse().map_err(|_| format!("bad {what} '{s}'"))
}

// TRLC-LINKS: REQ-FW-010
fn bufs(s: &str) -> Result<Vec<u32>, String> {
    if s.is_empty() {
        return Ok(vec![]);
    }
    s.split(',')
        .map(|b| p::buffer_id(b).ok_or(format!("bad buffer '{b}'")))
        .collect()
}

/// The messages of a resource; the last one asks for an answer, as the unit's does.
// TRLC-LINKS: REQ-FW-010, REQ-FW-209
fn answered(mut messages: Vec<Vec<u32>>) -> Vec<Vec<u32>> {
    if let Some(end) = messages.last_mut() {
        end[2] = p::TAG_ACK;
    }
    messages
}

/// One script line, split into words: TIME DSP COMMAND ARGS...
struct Line<'a> {
    /// 0-based line number
    ln: usize,
    t: Vec<&'a str>,
}

impl<'a> Line<'a> {
    /// An error of this line.
    // TRLC-LINKS: REQ-FW-010
    fn e(&self, m: String) -> String {
        format!("script line {}: {m}", self.ln + 1)
    }

    // TRLC-LINKS: REQ-FW-010
    fn cmd(&self) -> &'a str {
        self.t[2]
    }

    // TRLC-LINKS: REQ-FW-010
    fn args(&self) -> &[&'a str] {
        &self.t[3..]
    }

    // TRLC-LINKS: REQ-FW-010
    fn arg(&self, i: usize) -> Result<&'a str, String> {
        self.args()
            .get(i)
            .copied()
            .ok_or(self.e(format!("{}: missing argument", self.cmd())))
    }

    // TRLC-LINKS: REQ-FW-010
    fn f(&self, i: usize) -> Result<f32, String> {
        num(self.arg(i)?, "number").map_err(|m| self.e(m))
    }

    // TRLC-LINKS: REQ-FW-010
    fn u(&self, i: usize) -> Result<u32, String> {
        num(self.arg(i)?, "integer").map_err(|m| self.e(m))
    }

    /// Argument `i` if there is one.
    // TRLC-LINKS: REQ-FW-010
    fn opt_f(&self, i: usize) -> Result<Option<f32>, String> {
        if self.args().len() > i {
            Ok(Some(self.f(i)?))
        } else {
            Ok(None)
        }
    }

    /// TIME: ms after t0, or seconds with an `s` suffix.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-055
    fn time(&self) -> Result<Ps, String> {
        let t0 = self.t[0];
        if let Some(s) = t0.strip_suffix('s').filter(|_| !t0.ends_with("ms")) {
            Ok((num::<f64>(s, "time").map_err(|m| self.e(m))? * PS_PER_S as f64) as Ps)
        } else {
            Ok((num::<f64>(t0.trim_end_matches("ms"), "time").map_err(|m| self.e(m))? * 1e9) as Ps)
        }
    }

    // TRLC-LINKS: REQ-FW-010, REQ-FW-055
    fn dsps(&self) -> Result<Vec<usize>, String> {
        match self.t[1] {
            "1" => Ok(vec![0]),
            "2" => Ok(vec![1]),
            "both" => Ok(vec![0, 1]),
            x => Err(self.e(format!("dsp '{x}'"))),
        }
    }

    /// The messages of the line's command, each for every DSP of the line.
    // TRLC-LINKS: REQ-FW-010
    fn messages(&self) -> Result<Vec<Vec<u32>>, String> {
        match self.cmd() {
            "slip" => Ok(vec![vec![crate::host::LINK_SLIP, self.u(0)?]]),
            "stand" => Ok(vec![vec![crate::host::HOST_STANDS, self.u(0)?]]),
            "restart" => Ok(vec![vec![crate::host::DSP_RESTART]]),
            "resource" => self.resource(),
            "module" => self.module(),
            _ => Ok(vec![self.message()?]),
        }
    }

    // TRLC-LINKS: REQ-FW-010
    fn resource(&self) -> Result<Vec<Vec<u32>>, String> {
        let path = self.arg(2)?;
        let raw = std::fs::read(path).map_err(|x| self.e(format!("{path}: {x}")))?;
        let words: Vec<u32> = raw
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok(answered(p::resource(self.u(0)?, self.u(1)?, &words)))
    }

    /// The image of a module file as resource messages; of a whole-unit module, the one for the DSP.
    // TRLC-LINKS: REQ-FW-010, REQ-FW-200
    fn module(&self) -> Result<Vec<Vec<u32>>, String> {
        let path = self.arg(1)?;
        let raw = std::fs::read(path).map_err(|x| self.e(format!("{path}: {x}")))?;
        let bad = |x: soundpack::Error| self.e(format!("{path}: {x}"));
        let module = soundpack::Module::from_bytes(&raw).map_err(bad)?;
        if module.second.is_some() && self.t[1] == "both" {
            let m = format!("{path} has a part for each DSP: a line for 1 and one for 2");
            return Err(self.e(m));
        }
        let part = match self.t[1] {
            "2" => module.parts().last(),
            _ => module.parts().next(),
        };
        let image = part.unwrap_or(&module.image).encode().map_err(bad)?;
        let words: Vec<u32> = image
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok(answered(p::resource(self.u(0)?, p::RES_MODULE, &words)))
    }

    /// Argument `i`, a list of integers.
    // TRLC-LINKS: REQ-FW-010
    fn list(&self, i: usize) -> Result<Vec<u32>, String> {
        let numbers = self.arg(i)?.split(',').map(|x| num(x, "integer"));
        numbers.collect::<Result<_, _>>().map_err(|m| self.e(m))
    }

    /// Argument `i`, an integer or `word` for none.
    // TRLC-LINKS: REQ-FW-010
    fn or_none(&self, i: usize, word: &str) -> Result<u32, String> {
        if self.arg(i)? == word {
            Ok(p::NONE)
        } else {
            self.u(i)
        }
    }

    // TRLC-LINKS: REQ-FW-010
    fn message(&self) -> Result<Vec<u32>, String> {
        let cmd = self.cmd();
        let (_, build) = COMMANDS
            .iter()
            .find(|(name, _)| *name == cmd)
            .ok_or_else(|| self.e(format!("unknown command {cmd}")))?;
        build(self)
    }
}

/// Builds the message of one command.
type Build = fn(&Line) -> Result<Vec<u32>, String>;

/// The commands of one message each, by name.
const COMMANDS: &[(&str, Build)] = &[
    ("graph_begin", |_| Ok(p::graph_begin())),
    ("graph_end", |_| Ok(p::graph_end())),
    ("node", node),
    ("param", |l| {
        let ramp = l.opt_f(3)?.unwrap_or(0.0);
        Ok(p::param_ramp(l.u(0)?, l.u(1)?, [l.f(2)?, ramp]))
    }),
    ("volume", |l| {
        Ok(p::volume(l.f(0)?, l.opt_f(1)?.unwrap_or(0.0)))
    }),
    ("bypass", bypass),
    ("note_on", |l| Ok(p::note_on(l.u(0)?, l.u(1)?, l.f(2)?))),
    ("note_off", |l| Ok(p::note_off(l.u(0)?, l.u(1)?))),
    ("bend", |l| Ok(p::bend(l.u(0)?, l.f(1)?))),
    ("control", |l| Ok(p::control(l.u(0)?, l.u(1)?, l.f(2)?))),
    ("transport", transport),
    // the host's phase reference (MIDI clock, tap tempo): play | sync
    ("sync", |l| {
        Ok(p::msg(
            p::OP_TRANSPORT,
            p::NONE,
            &[1 | 4, l.f(0)?.to_bits(), 0f32.to_bits(), l.f(1)?.to_bits()],
        ))
    }),
    ("pattern", pattern),
    ("chain", |l| Ok(p::chain(&l.list(0)?))),
    ("notes", |l| {
        Ok(p::msg(p::OP_SEQ_NOTES, p::NONE, &l.list(0)?))
    }),
    ("route", |l| {
        let route = [l.or_none(0, "none")?, l.u(1)?];
        Ok(p::msg(p::OP_MIDI_ROUTE, p::NONE, &route))
    }),
    ("free", |l| {
        let id = l.or_none(0, "all")?;
        Ok(p::msg(p::OP_RES_FREE, p::NONE, &[id]))
    }),
    ("command", command),
    ("meters", |l| {
        Ok(p::meter_sub(l.f(0)?, &bufs(l.arg(1)?).map_err(|m| l.e(m))?))
    }),
    ("load", |l| {
        Ok(p::msg(p::OP_LOAD_SUB, p::NONE, &[l.f(0)?.to_bits()]))
    }),
    ("raw", |l| {
        l.args()
            .iter()
            .map(|x| u32::from_str_radix(x.trim_start_matches("0x"), 16))
            .collect::<Result<_, _>>()
            .map_err(|_| l.e("bad hex word".into()))
    }),
];

// TRLC-LINKS: REQ-FW-010
fn node(l: &Line) -> Result<Vec<u32>, String> {
    let a = l.args();
    let ty = p::type_id(l.arg(1)?).ok_or(l.e(format!("unknown type {}", a[1])))?;
    let flags = match l.arg(3)? {
        "add" => p::NF_ADD,
        x => num(x, "flags").map_err(|m| l.e(m))?,
    };
    let mut ins = vec![];
    let mut outs = vec![];
    for x in &a[4..] {
        if let Some(v) = x.strip_prefix("in=") {
            ins = bufs(v).map_err(|m| l.e(m))?;
        } else if let Some(v) = x.strip_prefix("out=") {
            outs = bufs(v).map_err(|m| l.e(m))?;
        }
    }
    Ok(p::node([l.u(0)?, ty, l.u(2)?, flags], &ins, &outs))
}

// TRLC-LINKS: REQ-FW-010
fn bypass(l: &Line) -> Result<Vec<u32>, String> {
    let mode = match l.arg(1)? {
        "on" | "bypass" => p::BYP_BYPASS,
        "off" | "active" => p::BYP_ACTIVE,
        "trails" => p::BYP_TRAILS,
        x => num(x, "mode").map_err(|m| l.e(m))?,
    };
    Ok(p::bypass(l.u(0)?, mode))
}

// TRLC-LINKS: REQ-FW-003, REQ-FW-010
fn transport(l: &Line) -> Result<Vec<u32>, String> {
    let play = l.arg(0)? == "play";
    let swing = l.opt_f(2)?.unwrap_or(0.0);
    let pos = l.opt_f(3)?;
    Ok(p::transport(play, [l.f(1)?, swing], pos))
}

// TRLC-LINKS: REQ-FW-003, REQ-FW-010
fn pattern(l: &Line) -> Result<Vec<u32>, String> {
    let (steps, lanes) = (l.u(1)? as usize, l.u(2)? as usize);
    let v: Vec<u8> = l
        .arg(3)?
        .split(',')
        .map(|x| num::<u8>(x, "velocity"))
        .collect::<Result<_, _>>()
        .map_err(|m| l.e(m))?;
    if lanes == 0 || v.len() != steps * lanes {
        return Err(l.e(format!("pattern needs {} velocities", steps * lanes)));
    }
    let rows: Vec<Vec<u8>> = v.chunks(lanes).map(|c| c.to_vec()).collect();
    Ok(p::pattern(l.u(0)?, &rows))
}

// TRLC-LINKS: REQ-FW-010
fn command(l: &Line) -> Result<Vec<u32>, String> {
    let rest: Vec<u32> = l.args()[2..]
        .iter()
        .map(|x| {
            x.parse::<u32>()
                .or_else(|_| x.parse::<f32>().map(f32::to_bits))
                .map_err(|_| l.e(format!("bad operand {x}")))
        })
        .collect::<Result<_, _>>()?;
    Ok(p::command(l.u(0)?, l.u(1)?, &rest))
}

/// The messages of one script line (none for a blank or comment line), each with its time
/// and DSP.
// TRLC-LINKS: REQ-FW-010, REQ-FW-055
fn parse_line(ln: usize, line: &str) -> Result<Vec<(Ps, usize, Vec<u32>)>, String> {
    let line = line.split('#').next().unwrap().trim();
    if line.is_empty() {
        return Ok(vec![]);
    }
    let l = Line {
        ln,
        t: line.split_whitespace().collect(),
    };
    if l.t.len() < 3 {
        return Err(l.e("want TIME DSP COMMAND".into()));
    }
    let at = l.time()?;
    let dsps = l.dsps()?;
    let mut out = Vec::new();
    for m in l.messages()? {
        for &d in &dsps {
            out.push((at, d, m.clone()));
        }
    }
    Ok(out)
}

// TRLC-LINKS: REQ-FW-010, REQ-FW-055
pub fn parse(text: &str) -> Result<Vec<(Ps, usize, Vec<u32>)>, String> {
    let mut out = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        out.extend(parse_line(ln, line)?);
    }
    Ok(out)
}
