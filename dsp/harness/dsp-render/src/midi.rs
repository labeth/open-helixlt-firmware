// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! Standard MIDI files (format 0 and 1) to note, pitch-bend and controller messages of our
//! protocol, the way the host firmware would send them after parsing MIDI (docs/dsp-protocol.md).
//! File format: MIDI 1.0 Detailed Specification, "Standard MIDI Files 1.0" (MMA): chunks MThd
//! and MTrk, variable-length delta times, running status, tempo meta event 0x51.

use dsp_proto as p;
use sim_core::Ps;

/// (tick, order, tempo us/qn or none, (status, data1, data2))
type RawEvent = (u64, usize, Option<u32>, (u8, u8, u8));

/// `FILE=PART@DSP` (DSP 1 or 2), e.g. `song.mid=1@2`: (file, part, DSP 0-based).
// TRLC-LINKS: REQ-FW-002
fn spec(spec: &str) -> Result<(&str, u32, usize), String> {
    let (file, rest) = spec
        .split_once('=')
        .ok_or(format!("--midi {spec}: FILE=PART@DSP"))?;
    let (part, dsp) = rest
        .split_once('@')
        .ok_or(format!("--midi {spec}: FILE=PART@DSP"))?;
    let part: u32 = part.parse().map_err(|_| format!("--midi {spec}: part"))?;
    let dsp: usize = match dsp {
        "1" => 0,
        "2" => 1,
        _ => return Err(format!("--midi {spec}: dsp 1 or 2")),
    };
    Ok((file, part, dsp))
}

/// A controller of `part`: all notes off (123) or a control change.
// TRLC-LINKS: REQ-FW-002
fn controller(part: u32, id: u32, value: u8) -> Vec<u32> {
    if id == 123 {
        p::msg(p::OP_ALL_NOTES_OFF, p::NONE, &[part])
    } else {
        p::control(part, id, value as f32 / 127.0)
    }
}

/// Our message for a channel event of `part` (none for the events we do not send).
// TRLC-LINKS: REQ-FW-002
fn message(part: u32, (st, d1, d2): (u8, u8, u8)) -> Option<Vec<u32>> {
    Some(match st & 0xF0 {
        0x90 if d2 > 0 => p::note_on(part, d1 as u32, d2 as f32 / 127.0),
        0x80 | 0x90 => p::note_off(part, d1 as u32),
        0xE0 => {
            let v = ((d2 as i32) << 7 | d1 as i32) - 8192;
            // the host applies the bend range; ±2 semitones is the General MIDI default
            p::bend(part, v as f32 / 8192.0 * 2.0)
        }
        0xB0 => controller(part, d1 as u32, d2),
        0xD0 => p::control(part, 128, d1 as f32 / 127.0),
        _ => return None,
    })
}

/// The messages of `FILE=PART@DSP`, timed from the file's start.
// TRLC-LINKS: REQ-FW-002
pub fn messages(spec_text: &str) -> Result<Vec<(Ps, usize, Vec<u32>)>, String> {
    let (file, part, dsp) = spec(spec_text)?;
    let b = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let ev = parse(&b).map_err(|e| format!("{file}: {e}"))?;
    Ok(ev
        .into_iter()
        .filter_map(|(t, st, d1, d2)| message(part, (st, d1, d2)).map(|m| (t, dsp, m)))
        .collect())
}

// TRLC-LINKS: REQ-FW-002
fn vlq(b: &[u8], i: &mut usize) -> Result<u32, String> {
    let mut v = 0u32;
    for _ in 0..4 {
        let c = *b.get(*i).ok_or("truncated delta time")?;
        *i += 1;
        v = (v << 7) | (c & 0x7F) as u32;
        if c & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err("bad variable-length quantity".into())
}

/// A tempo (us per quarter note) or a channel event (status, data1, data2).
type Event = (Option<u32>, (u8, u8, u8));

/// One track's events, numbered in file order from `seq` on.
struct Track<'a> {
    tr: &'a [u8],
    i: usize,
    tick: u64,
    /// running status
    run: u8,
}

impl Track<'_> {
    /// Every event of the track into `raw`.
    // TRLC-LINKS: REQ-FW-002
    fn events(&mut self, raw: &mut Vec<RawEvent>, seq: &mut usize) -> Result<(), String> {
        while self.i < self.tr.len() {
            self.tick += vlq(self.tr, &mut self.i)? as u64;
            if let Some(e) = self.event()? {
                raw.push((self.tick, *seq, e.0, e.1));
                *seq += 1;
            }
        }
        Ok(())
    }

    /// The next event after its delta time: a tempo or a channel event (none for others).
    // TRLC-LINKS: REQ-FW-002
    fn event(&mut self) -> Result<Option<Event>, String> {
        let mut st = self.tr[self.i];
        if st & 0x80 != 0 {
            self.i += 1;
        } else {
            st = self.run;
        }
        match st {
            0xFF => self.meta(),
            0xF0 | 0xF7 => {
                let l = vlq(self.tr, &mut self.i)? as usize;
                self.i += l;
                Ok(None)
            }
            _ => self.channel(st).map(|e| Some((None, e))),
        }
    }

    /// A meta event: the tempo (us per quarter note) of a tempo event.
    // TRLC-LINKS: REQ-FW-002
    fn meta(&mut self) -> Result<Option<Event>, String> {
        let (tr, i) = (self.tr, self.i);
        let ty = tr[i];
        self.i += 1;
        let l = vlq(tr, &mut self.i)? as usize;
        let i = self.i;
        self.i += l;
        if ty == 0x51 && l == 3 {
            let us = (tr[i] as u32) << 16 | (tr[i + 1] as u32) << 8 | tr[i + 2] as u32;
            return Ok(Some((Some(us), (0, 0, 0))));
        }
        Ok(None)
    }

    /// A channel event with status `st`.
    // TRLC-LINKS: REQ-FW-002
    fn channel(&mut self, st: u8) -> Result<(u8, u8, u8), String> {
        let tr = self.tr;
        self.run = st;
        let n = if matches!(st & 0xF0, 0xC0 | 0xD0) {
            1
        } else {
            2
        };
        let d1 = *tr.get(self.i).ok_or("truncated event")?;
        let d2 = if n == 2 {
            *tr.get(self.i + 1).ok_or("truncated event")?
        } else {
            0
        };
        self.i += n;
        Ok((st, d1, d2))
    }
}

/// The raw events of every track of a file whose header ends at `o`, in file order.
// TRLC-LINKS: REQ-FW-002
fn tracks(b: &[u8], mut o: usize, ntrk: usize) -> Result<Vec<RawEvent>, String> {
    let mut raw: Vec<RawEvent> = Vec::new();
    let mut seq = 0usize;
    for _ in 0..ntrk {
        if o + 8 > b.len() || &b[o..o + 4] != b"MTrk" {
            return Err("missing track chunk".into());
        }
        let len = u32::from_be_bytes([b[o + 4], b[o + 5], b[o + 6], b[o + 7]]) as usize;
        let tr = &b[o + 8..(o + 8 + len).min(b.len())];
        o += 8 + len;
        Track {
            tr,
            i: 0,
            tick: 0,
            run: 0,
        }
        .events(&mut raw, &mut seq)?;
    }
    Ok(raw)
}

/// Channel events (time ps, status, data1, data2) of all tracks, merged and time ordered.
// TRLC-LINKS: REQ-FW-002
pub fn parse(b: &[u8]) -> Result<Vec<(Ps, u8, u8, u8)>, String> {
    if b.len() < 14 || &b[0..4] != b"MThd" {
        return Err("not a standard MIDI file".into());
    }
    let ntrk = u16::from_be_bytes([b[10], b[11]]) as usize;
    let div = u16::from_be_bytes([b[12], b[13]]);
    if div & 0x8000 != 0 {
        return Err("SMPTE time division not supported".into());
    }
    let tpq = div as u64;
    let o = 8 + u32::from_be_bytes([b[4], b[5], b[6], b[7]]) as usize;
    // (tick, order, kind) kind: Tempo(us/qn) or Event
    let mut raw = tracks(b, o, ntrk)?;
    raw.sort_by_key(|r| (r.0, r.1));
    let mut out = Vec::new();
    let mut us_per_q = 500_000u64;
    let mut last_tick = 0u64;
    let mut t_ps: u128 = 0;
    for (tick, _, tempo, e) in raw {
        t_ps += (tick - last_tick) as u128 * us_per_q as u128 * 1_000_000 / tpq as u128;
        last_tick = tick;
        match tempo {
            Some(us) => us_per_q = us as u64,
            None => out.push((t_ps as Ps, e.0, e.1, e.2)),
        }
    }
    Ok(out)
}
