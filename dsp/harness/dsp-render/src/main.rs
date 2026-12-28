// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! `dsp-render`: runs the engine image on a DSP-only board (two simulated ADSP-21469 from
//! open-helixlt-sim, booted and linked by [`host::HostStub`]) and renders WAV files.
//!
//! ```text
//! dsp-render --ldr dsp/target/engine.ldr --script patch.txt [--midi song.mid=PART@DSP]
//!            [--in dsp1:13:0=guitar.wav[:ch]] --out dsp2:18=out.wav[:slots]
//!            --time 4s [--log messages.txt] [-v]
//! ```
//!
//! Script and MIDI times are relative to t0; audio input starts at t0 and the output files
//! begin at t0. Host timing is fixed in simulated time, so in samples of the converter clock
//! (which runs from time 0), whatever the engine image or its processing cost: the host
//! starts both links at `--link-start` (default 400 ms; the engine image boots in about
//! 220 ms), and t0 is `--t0` (default 40 ms) after it, by which both DSPs must have answered
//! HELLO (otherwise t0 is the millisecond after they did, with a warning). Script syntax:
//! see [`script`].

mod boot;
mod cli;
mod ddr2size;
mod host;
mod midi;
mod report;
mod rig;
mod script;

use board::audio::{read_wav, write_wav, DaiTap, Pcm, Source};
use board::cosim::Board;
use boot::Boot;
use cli::{dsp_pin, Args};
use rig::Rig;
use sim_core::{Ps, PS_PER_S};

// TRLC-LINKS: REQ-FW-001, REQ-FW-004, REQ-FW-055
fn main() {
    if let Err(e) = run() {
        eprintln!("dsp-render: {e}");
        std::process::exit(2);
    }
}

// TRLC-LINKS: REQ-FW-001, REQ-FW-004, REQ-FW-055
fn run() -> Result<(), String> {
    let a = cli::args()?;
    let mut r = Rig::new(&a)?;
    let ring = r.trace_ring();
    r.b.power_on();
    // boot until both links run (and the engine answered HELLO)
    for (d, at) in boot::hello_times().into_iter().enumerate() {
        let number = d as u32 + 1;
        let hello = if a.low {
            dsp_proto::hello(number, a.pins)
        } else {
            dsp_proto::hello_full(number, a.pins.unwrap_or(0))
        };
        r.host_mut().send(d, at, hello);
        r.host_mut().send(d, at, dsp_proto::volume(1.0, 0.0));
    }
    let mut boot = Boot::new(&a, ring)?;
    boot.run(&mut r)?;
    let t0 = start_t0(&mut r, &a);
    if a.verbose {
        booted(&r, t0, boot.wall);
    }
    send_messages(&mut r, &a, t0)?;
    for spec in &a.inputs {
        add_input(&mut r, spec)?;
    }
    let end = render(&mut r, &boot, t0)?;
    // outputs, from t0 on
    let pad = (t0 as u128 * 48_000 / PS_PER_S as u128) as usize;
    for spec in &a.outputs {
        write_output(&r.b, spec, (r.tap, pad, end))?;
    }
    finish(&r, &a, (t0, boot.wall))
}

/// The message log, the summary, and with `-v` the simulation speed.
// TRLC-LINKS: REQ-FW-004, REQ-FW-055
fn finish(r: &Rig, a: &Args, (t0, wall): (Ps, std::time::Instant)) -> Result<(), String> {
    let h = r.host();
    if let Some(p) = &a.log {
        report::write_log(h, p, t0)?;
    }
    for d in 0..2 {
        report::summary(h, d, t0);
        let chip = r.dsp([r.d1, r.d2][d]);
        report::flag_pins(chip, d);
        report::driven_pins(chip, d);
    }
    if a.verbose {
        let s = r.b.speed_report();
        eprintln!(
            "simulated {:.2} s in {:.1} s wall ({:.3}x real time)",
            s.sim_s,
            wall.elapsed().as_secs_f64(),
            s.sim_s / wall.elapsed().as_secs_f64()
        );
    }
    Ok(())
}

/// `-v`: when the DSPs were ready, and t0.
fn booted(r: &Rig, t0: Ps, wall: std::time::Instant) {
    let h = r.host();
    eprintln!(
        "booted: ready at {:?} / {:?} ps, both answered at {:.1} ms (wall {:.1} s)",
        h.ready_at(0),
        h.ready_at(1),
        t0 as f64 / 1e9,
        wall.elapsed().as_secs_f64()
    );
}

/// t0: fixed after the link start (both links start together, so do both DSPs' audio); runs
/// the board to it.
// TRLC-LINKS: REQ-FW-055
fn start_t0(r: &mut Rig, a: &Args) -> Ps {
    let h = r.host();
    let fixed = (0..2)
        .filter_map(|d| h.link_started(d))
        .max()
        .unwrap_or(0)
        .max(a.link_start)
        + a.t0_after;
    if (0..2).any(|d| h.link_started(d) != Some(a.link_start)) {
        eprintln!(
            "warning: a DSP was not ready by the link start ({:?} / {:?} ps): host timing \
             depends on the boot",
            h.link_started(0),
            h.link_started(1)
        );
    }
    if r.b.now() <= fixed {
        r.b.run_until(fixed);
    } else {
        eprintln!(
            "warning: HELLO answered {:.1} ms after the link start, later than t0: host timing \
             depends on the engine",
            (r.b.now() - a.link_start) as f64 / 1e9
        );
    }
    r.b.now()
}

/// The script and MIDI messages, queued at their times after t0.
// TRLC-LINKS: REQ-FW-010, REQ-FW-055
fn send_messages(r: &mut Rig, a: &Args, t0: Ps) -> Result<(), String> {
    let mut msgs: Vec<(Ps, usize, Vec<u32>)> = Vec::new();
    if let Some(p) = &a.script {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
        msgs.extend(script::parse(&text)?);
    }
    for m in &a.midi {
        msgs.extend(midi::messages(m)?);
    }
    msgs.sort_by_key(|m| m.0);
    let h = r.host_mut();
    for (t, d, w) in msgs {
        h.send(d, t0 + t, w);
    }
    Ok(())
}

/// An `--in` argument: `dspN:PIN[:SLOT]=FILE[:CHANNEL]`.
struct InSpec<'a> {
    d: u8,
    pin: u8,
    slot: usize,
    path: &'a str,
    ch: usize,
}

impl<'a> InSpec<'a> {
    // TRLC-LINKS: REQ-FW-001
    fn parse(spec: &'a str) -> Result<InSpec<'a>, String> {
        let (dst, file) = spec.split_once('=').ok_or(format!("--in {spec}"))?;
        let mut parts = dst.splitn(3, ':');
        let dp = format!(
            "{}:{}",
            parts.next().unwrap_or(""),
            parts.next().ok_or(format!("--in {spec}"))?
        );
        let (d, pin) = dsp_pin(&dp)?;
        let slot: usize = parts.next().unwrap_or("0").parse().map_err(|_| "slot")?;
        let (path, ch) = match file.rsplit_once(':') {
            Some((p, c)) if c.parse::<usize>().is_ok() => (p, c.parse().unwrap()),
            _ => (file, 0usize),
        };
        Ok(InSpec {
            d,
            pin,
            slot,
            path,
            ch,
        })
    }
}

/// `--in`: a WAV file into a DSP's DAI pin from now (t0) on, one sample in each frame.
// TRLC-LINKS: REQ-FW-001
fn add_input(r: &mut Rig, spec: &str) -> Result<(), String> {
    let s = InSpec::parse(spec)?;
    let path = s.path;
    let pcm = read_wav(path.as_ref()).map_err(|e| format!("{path}: {e}"))?;
    if pcm.rate != 48_000 {
        return Err(format!("{path}: {} Hz, need 48000", pcm.rate));
    }
    let samples = (0..pcm.frames()).map(|k| pcm.get(k, s.ch)).collect();
    let port = DaiTap::port(s.d, s.pin).index;
    r.b.get_mut::<DaiTap>(r.tap)
        .unwrap()
        .sources
        .insert((port, s.slot), Source::Live(samples));
    Ok(())
}

/// Runs the board from t0 for `--time` in 50 ms steps; returns the end time.
// TRLC-LINKS: REQ-FW-001, REQ-FW-055
fn render(r: &mut Rig, boot: &Boot, t0: Ps) -> Result<Ps, String> {
    let (a, watch) = (boot.a, &boot.watch);
    let end = t0 + a.time;
    let mut last_report = std::time::Instant::now();
    while r.b.now() < end {
        let t = (r.b.now() + PS_PER_S / 20).min(end);
        r.b.run_until(t);
        if std::env::var("DSP_RENDER_TRACE").is_ok() && r.dsp(r.d1).sharc.core.pc == 0 {
            Rig::print_ring(&boot.ring);
            return Err("DSP 1 at PC 0".into());
        }
        if !watch.is_empty() {
            boot::print_link_regs(r, watch);
        }
        if a.verbose && last_report.elapsed().as_secs() >= 10 {
            eprintln!(
                "  {:.2} s of {:.2} s simulated",
                (r.b.now() - t0) as f64 / 1e12,
                a.time as f64 / 1e12
            );
            last_report = std::time::Instant::now();
        }
    }
    Ok(end)
}

/// The slots of an `--out` file name `FILE:SLOT,SLOT...` (none: every slot).
// TRLC-LINKS: REQ-FW-001, REQ-FW-054
fn out_slots(file: &str) -> Result<(&str, Option<Vec<usize>>), String> {
    match file.rsplit_once(':') {
        Some((f, s)) if s.contains(',') || s.parse::<usize>().is_ok() => Ok((
            f,
            Some(
                s.split(',')
                    .map(|x| x.parse::<usize>().map_err(|_| format!("slot {x}")))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
        )),
        _ => Ok((file, None)),
    }
}

/// `--out dspN:PIN=FILE[:SLOTS]`: what the DSP sent on the pin from t0 to `end`; `skip` is
/// t0 in frames.
// TRLC-LINKS: REQ-FW-001, REQ-FW-054
fn write_output(b: &Board, spec: &str, (tap, skip, end): (usize, usize, Ps)) -> Result<(), String> {
    let (src, file) = spec.split_once('=').ok_or(format!("--out {spec}"))?;
    let (file, slots) = out_slots(file)?;
    let (d, pin) = dsp_pin(src)?;
    let t = b.get::<DaiTap>(tap).unwrap();
    let pcm = t
        .pcm(d, pin, 48_000)
        .ok_or(format!("{src}: the DSP sent nothing on that pin"))?;
    let nc = pcm.channels as usize;
    let sel = slots.unwrap_or_else(|| (0..nc).collect());
    let frames = pcm.frames();
    // The tap records from the SPORT's first frame; align to t0 using the frame count.
    let start = skip.saturating_sub(pad_frames_before_tx(b, frames, end));
    let mut out = Vec::new();
    for f in start.min(frames)..frames {
        for &c in &sel {
            out.push(pcm.get(f, c));
        }
    }
    write_wav(
        file.as_ref(),
        &Pcm {
            rate: 48_000,
            channels: sel.len() as u16,
            samples: out,
        },
    )
    .map_err(|e| format!("{file}: {e}"))?;
    eprintln!(
        "wrote {file}: {} channels, {:.2} s",
        sel.len(),
        (frames - start.min(frames)) as f64 / 48_000.0
    );
    Ok(())
}

/// Frames the tap recorded before t0 is not known directly: the tap records from the first
/// frame the SPORT sent. The SPORT runs continuously from its start, so the frames recorded
/// before `end - (frames / 48 kHz)` are the ones before t0 - (start offset).
// TRLC-LINKS: REQ-FW-001, REQ-FW-054
fn pad_frames_before_tx(b: &Board, frames: usize, end: Ps) -> usize {
    // first recorded frame time = end - frames/fs
    let first = end.saturating_sub((frames as u128 * PS_PER_S as u128 / 48_000) as Ps);
    let _ = b;
    (first as u128 * 48_000 / PS_PER_S as u128) as usize
}
