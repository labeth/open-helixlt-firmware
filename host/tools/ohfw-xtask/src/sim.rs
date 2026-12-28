// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Simulator runs (`helixlt-sim run`) and scripted scenarios.
use crate::needs::{missing, Count, Has};
use crate::timeline::{pieces, Timeline};
use crate::{outputs, pins, run as run_cmd, Ctx};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The simulator CLI: `HELIXLT_SIM`, else built from the sibling checkout.
// TRLC-LINKS: REQ-FW-024
pub fn simulator(ctx: &Ctx) -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("HELIXLT_SIM") {
        return Ok(PathBuf::from(p));
    }
    let repo = ctx.root.join("../../open-helixlt-sim");
    if !repo.join("Cargo.toml").exists() {
        return Err("simulator not found: set HELIXLT_SIM".into());
    }
    let tdir = ctx.root.join("target/sim");
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(&repo)
        .env_remove("CARGO_TARGET_DIR")
        .args([
            "build",
            "-q",
            "--release",
            "-p",
            "helixlt-sim",
            "--target-dir",
        ])
        .arg(&tdir);
    run_cmd(&mut cmd)?;
    Ok(tdir.join("release/helixlt-sim"))
}

/// One run; returns the console log path.
/// What a scenario run is stopped for (scenarios only; `ohfw-xtask run` is not watched).
#[derive(Clone, Copy, Debug)]
pub struct Watch {
    /// A scripted USB transfer that timed out ends the run as a failure.
    pub fail_on_usb_timeout: bool,
    /// Simulated-time limit in ps: allowed timeouts that stretch the run past it end it.
    pub limit_ps: u64,
}

/// Simulated time like `2s`, `500ms`, `2.5s`, in ps.
// TRLC-LINKS: REQ-FW-024
pub fn time_ps(t: &str) -> Option<u64> {
    let (v, unit) = if let Some(v) = t.strip_suffix("ms") {
        (v, 1_000_000_000.0)
    } else if let Some(v) = t.strip_suffix("us") {
        (v, 1_000_000.0)
    } else if let Some(v) = t.strip_suffix('s') {
        (v, 1_000_000_000_000.0)
    } else {
        return None;
    };
    v.parse::<f64>().ok().map(|x| (x * unit) as u64)
}

/// The same in seconds, as the simulator writes them; not a number for what it does not read.
// TRLC-LINKS: REQ-FW-024
fn time_s(t: &str) -> f64 {
    time_ps(t).map_or(f64::NAN, |ps| ps as f64 / 1e12)
}

/// The first line of a simulator log that stops a watched run: a scripted USB transfer that
/// timed out (`usb: Timeout { .., at: PS }`), unless allowed, or an allowed one past the limit.
// TRLC-LINKS: REQ-FW-024
fn usb_timeout_stop(text: &str, w: Watch) -> Option<&str> {
    text.lines()
        .filter(|l| l.contains("usb: Timeout"))
        .find(|l| {
            let at = l
                .split("at: ")
                .nth(1)
                .and_then(|r| r.trim_end_matches(['}', ' ']).parse::<u64>().ok())
                .unwrap_or(0);
            w.fail_on_usb_timeout || at > w.limit_ps
        })
}

// TRLC-LINKS: REQ-FW-024
fn exit_result(desc: &str, st: std::process::ExitStatus) -> Result<(), String> {
    if st.success() {
        Ok(())
    } else {
        Err(format!("{desc}: {st}"))
    }
}

/// Run the simulator, polling its log once a second: a scripted USB transfer that timed out
/// (`usb: Timeout { .., at: PS }`) stops it at once (unless allowed), and an allowed one past
/// the simulated-time limit stops it too, so a stall costs seconds of wall time, not an hour.
// TRLC-LINKS: REQ-FW-024
fn run_watched(cmd: &mut Command, log: &Path, w: Watch) -> Result<(), String> {
    let desc = format!("{cmd:?}");
    let mut child = cmd.spawn().map_err(|e| format!("{desc}: {e}"))?;
    loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            return exit_result(&desc, st);
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
        let text = std::fs::read_to_string(log).unwrap_or_default();
        if let Some(l) = usb_timeout_stop(&text, w) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("stopped: {}", l.trim()));
        }
    }
}

/// One simulator run: the input script, the simulated time (`3s`) and extra helixlt-sim
/// arguments (`--fresh` and `--emmc-image FILE` are ours, see [`storage_args`]).
pub struct SimRun<'a> {
    pub script: Option<&'a Path>,
    pub time: &'a str,
    pub extra: &'a [String],
}

// TRLC-LINKS: REQ-FW-024
pub fn run(ctx: &Ctx, r: &SimRun) -> Result<PathBuf, String> {
    run_with(ctx, r, None)
}

/// One console log per script, so parallel runs do not share it.
// TRLC-LINKS: REQ-FW-024
fn console_log(ctx: &Ctx, script: Option<&Path>) -> PathBuf {
    match script.and_then(|s| s.file_stem()) {
        Some(n) => ctx.out.join(format!("{}.console", n.to_string_lossy())),
        None => ctx.out.join("console.log"),
    }
}

/// Scenarios start from the claimed-eMMC fixture (`fixture`); `--fresh` boots the package
/// on an empty eMMC (first start, including the drive-region claim), `--emmc-image FILE`
/// from that eMMC image.
// TRLC-LINKS: REQ-FW-024
fn storage_args(cmd: &mut Command, ctx: &Ctx, extra: &[String]) {
    let fx = ctx.out.join("emmc-fixture.img");
    let fresh = extra.iter().any(|a| a == "--fresh");
    let image = extra
        .iter()
        .position(|a| a == "--emmc-image")
        .and_then(|i| extra.get(i + 1));
    if let Some(img) = image {
        cmd.arg("--emmc").arg(img);
    } else if fx.exists() && !fresh {
        cmd.arg("--emmc").arg(&fx);
    } else {
        cmd.arg("--package").arg(ctx.out.join("ohfw-sim.hxf"));
    }
}

/// The extra arguments helixlt-sim gets: all but ours (`--fresh`, `--emmc-image FILE`).
// TRLC-LINKS: REQ-FW-024
fn sim_args(extra: &[String]) -> Vec<&String> {
    let mut skip = false;
    let mut v = Vec::new();
    for a in extra {
        if skip {
            skip = false;
        } else if a == "--emmc-image" {
            skip = true;
        } else if a != "--fresh" {
            v.push(a);
        }
    }
    v
}

/// The simulator's own output (core stops, warnings) goes to NAME.sim.log, for `sim TEXT`
/// expectations, and is echoed afterwards.
// TRLC-LINKS: REQ-FW-024
fn capture(cmd: &mut Command, sim_log: &Path) {
    let Ok(f) = std::fs::File::create(sim_log) else {
        return;
    };
    if let Ok(g) = f.try_clone() {
        cmd.stdout(f).stderr(g);
    }
}

// TRLC-LINKS: REQ-FW-024
fn echo(p: &Path) {
    if let Ok(t) = std::fs::read_to_string(p) {
        eprint!("{t}");
    }
}

// TRLC-LINKS: REQ-FW-024
pub fn run_with(ctx: &Ctx, r: &SimRun, watch: Option<Watch>) -> Result<PathBuf, String> {
    let sim = simulator(ctx)?;
    let log = console_log(ctx, r.script);
    let mut cmd = Command::new(sim);
    cmd.arg("run");
    storage_args(&mut cmd, ctx, r.extra);
    let extra = sim_args(r.extra);
    let has_stand_in = r.extra.iter().any(|a| a == "--panel");
    if ctx.panel_image().exists() && !has_stand_in {
        cmd.arg("--panel").arg(ctx.panel_image());
    }
    cmd.args(["--time", r.time])
        .arg("--uart")
        .arg(format!("usart2=file:{}", log.display()))
        .arg("--lcd-png")
        .arg(ctx.out.join("lcd.png"));
    if let Some(s) = r.script {
        cmd.arg("--inputs").arg(s);
    }
    cmd.args(extra);
    let sim_log = log.with_extension("sim.log");
    capture(&mut cmd, &sim_log);
    let res = match watch {
        Some(w) => run_watched(&mut cmd, &sim_log, w),
        None => run_cmd(&mut cmd),
    };
    echo(&sim_log);
    echo(&log);
    res.map(|_| log)
}

/// Width, height and the concatenated IDAT data of an 8-bit RGB PNG.
// TRLC-LINKS: REQ-FW-024
fn png_chunks(b: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let (mut w, mut h, mut z) = (0, 0, Vec::new());
    let mut i = 8;
    while i + 8 <= b.len() {
        let n = u32::from_be_bytes(b[i..i + 4].try_into().ok()?) as usize;
        let t = &b[i + 4..i + 8];
        let d = b.get(i + 8..i + 8 + n)?;
        match t {
            b"IHDR" => (w, h) = png_header(d)?,
            b"IDAT" => z.extend_from_slice(d),
            _ => {}
        }
        i += 12 + n;
    }
    Some((w, h, z))
}

/// Width and height of an IHDR chunk; None unless 8-bit RGB.
// TRLC-LINKS: REQ-FW-024
fn png_header(d: &[u8]) -> Option<(usize, usize)> {
    let w = u32::from_be_bytes(d[0..4].try_into().ok()?) as usize;
    let h = u32::from_be_bytes(d[4..8].try_into().ok()?) as usize;
    if d[8] != 8 || d[9] != 2 {
        return None;
    }
    Some((w, h))
}

/// The data of a zlib stream of stored blocks (None for a compressed block: not ours).
// TRLC-LINKS: REQ-FW-024
fn stored_blocks(z: &[u8]) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    let mut k = 2; // after the zlib header
    loop {
        let last = *z.get(k)? & 1;
        if *z.get(k)? & 6 != 0 {
            return None;
        }
        let len = u16::from_le_bytes([*z.get(k + 1)?, *z.get(k + 2)?]) as usize;
        raw.extend_from_slice(z.get(k + 5..k + 5 + len)?);
        k += 5 + len;
        if last == 1 {
            return Some(raw);
        }
    }
}

/// Read a PNG of stored deflate blocks, no filtering, 8-bit RGB (what the simulator and our
/// preview writer produce). Returns (width, height, RGB bytes).
// TRLC-LINKS: REQ-FW-024
pub fn read_png(b: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    if b.get(..8)? != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let (w, h, z) = png_chunks(b)?;
    let raw = stored_blocks(&z)?;
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let row = raw.get(y * (1 + 3 * w)..(y + 1) * (1 + 3 * w))?;
        if row[0] != 0 {
            return None;
        }
        rgb.extend_from_slice(&row[1..]);
    }
    Some((w, h, rgb))
}

/// PCM samples (16, 24 or 32 bits) as −1..1; None for another width.
// TRLC-LINKS: REQ-FW-024
fn pcm(body: &[u8], bits: u16) -> Option<Vec<f64>> {
    let k = (bits / 8) as usize;
    if !(2..=4).contains(&k) {
        return None;
    }
    // left-aligned in 32 bits
    let sample = |c: &[u8]| {
        let mut w = [0; 4];
        w[4 - k..].copy_from_slice(c);
        i32::from_le_bytes(w) as f64 / 2_147_483_648.0
    };
    Some(body.chunks_exact(k).map(sample).collect())
}

/// The format a WAV's `fmt ` chunk sets: (bits, channels, rate).
// TRLC-LINKS: REQ-FW-024
fn wav_format(body: &[u8]) -> Option<(u16, usize, u32)> {
    let ch = u16::from_le_bytes([body[2], body[3]]) as usize;
    let rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
    let bits = u16::from_le_bytes([body[14], body[15]]);
    Some((bits, ch, rate))
}

/// Samples of a PCM 16/24-bit WAV: (channels, rate, interleaved samples −1..1).
// TRLC-LINKS: REQ-FW-024
pub fn wav_read(b: &[u8]) -> Option<(usize, u32, Vec<f64>)> {
    if b.get(..4)? != b"RIFF" || b.get(8..12)? != b"WAVE" {
        return None;
    }
    let ((mut bits, mut ch, mut rate), mut i) = ((0u16, 1usize, 48_000u32), 12);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let body = b.get(i + 8..(i + 8 + n).min(b.len()))?;
        if id == b"fmt " {
            (bits, ch, rate) = wav_format(body)?;
        }
        if id == b"data" {
            return Some((ch.max(1), rate, pcm(body, bits)?));
        }
        i += 8 + n + (n & 1);
    }
    None
}

/// RMS (0..1) of one channel, or of all channels.
// TRLC-LINKS: REQ-FW-024
pub fn wav_rms_ch(b: &[u8], channel: Option<usize>) -> Option<f64> {
    let (ch, _, v) = wav_read(b)?;
    let sel: Vec<f64> = match channel {
        Some(c) if c < ch => v.iter().skip(c).step_by(ch).copied().collect(),
        Some(_) => return None,
        None => v,
    };
    let r = (sel.iter().map(|x| x * x).sum::<f64>() / sel.len() as f64).sqrt();
    r.is_finite().then_some(r)
}

/// Frequency of `x` from upward zero crossings between the first and last sample above 1 %
/// of full scale (48 kHz).
// TRLC-LINKS: REQ-FW-024
pub fn wav_hz(x: &[f64]) -> Option<f64> {
    let a = x.iter().position(|v| v.abs() > 0.01)?;
    let b = x.iter().rposition(|v| v.abs() > 0.01)?;
    let seg = &x[a..=b];
    let up: Vec<usize> = (1..seg.len())
        .filter(|&i| seg[i - 1] < 0.0 && seg[i] >= 0.0)
        .collect();
    if up.len() < 3 {
        return None;
    }
    let periods = (up.len() - 1) as f64;
    Some(48_000.0 * periods / (up[up.len() - 1] - up[0]) as f64)
}

/// True when `x` is non-silent and repeats exactly with a period of at most 256 samples.
// TRLC-LINKS: REQ-FW-024
pub fn wav_stuck(x: &[f64]) -> bool {
    if x.len() < 1024 || x.iter().all(|v| v.abs() < 1e-6) {
        return false;
    }
    (1..=256).any(|p| x.iter().zip(&x[p..]).all(|(a, b)| a == b))
}

// TRLC-LINKS: REQ-FW-024
pub fn wav_rms(b: &[u8]) -> Option<f64> {
    wav_rms_ch(b, None)
}

/// WAV bytes: `ch` channels, 48 kHz, 24-bit, from interleaved samples.
// TRLC-LINKS: REQ-FW-024
pub fn wav_bytes(ch: usize, samples: &[f64]) -> Vec<u8> {
    let n = samples.len() * 3;
    let mut v = Vec::with_capacity(44 + n);
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&((36 + n) as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&(ch as u16).to_le_bytes());
    v.extend_from_slice(&48_000u32.to_le_bytes());
    v.extend_from_slice(&(48_000 * 3 * ch as u32).to_le_bytes());
    v.extend_from_slice(&((3 * ch) as u16).to_le_bytes());
    v.extend_from_slice(&24u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(n as u32).to_le_bytes());
    for x in samples {
        let i = (x.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
        v.extend_from_slice(&i.to_le_bytes()[..3]);
    }
    v
}

const RATE: f64 = 48_000.0;

/// A plucked string from `start` s on for `secs` (Karplus–Strong, "Digital Synthesis of
/// Plucked-String and Drum Timbres", 1983), our own test material.
// TRLC-LINKS: REQ-FW-024
fn strike(out: &mut [f64], (note, start, secs): (i32, f64, f64), seed: &mut u32) {
    let f = 440.0 * 2f64.powf(f64::from(note - 69) / 12.0);
    let len = (RATE / f).round() as usize;
    let mut buf: Vec<f64> = (0..len)
        .map(|_| {
            *seed ^= *seed << 13;
            *seed ^= *seed >> 17;
            *seed ^= *seed << 5;
            f64::from(*seed) / f64::from(u32::MAX) * 2.0 - 1.0
        })
        .collect();
    let of_string = out.iter_mut().skip((start * RATE) as usize);
    for (i, o) in of_string.take((secs * RATE) as usize).enumerate() {
        let (a, b) = (buf[i % len], buf[(i + 1) % len]);
        buf[i % len] = 0.996 * 0.5 * (a + b);
        *o += 0.3 * a;
    }
}

/// An open-E arpeggio, `shift` semitones transposed.
// TRLC-LINKS: REQ-FW-024
pub fn pluck(secs: f64, shift: i32) -> Vec<f64> {
    let mut out = vec![0.0; (secs * RATE) as usize];
    let mut seed = 0x1234_5678;
    let notes = [40, 47, 52, 55, 59, 64, 59, 55, 52, 47];
    for (k, n) in notes.into_iter().enumerate() {
        strike(&mut out, (n + shift, k as f64 * 0.3, 1.5), &mut seed);
    }
    out
}

/// `HZ[:DBFS]`, by default at −12 dBFS.
// TRLC-LINKS: REQ-FW-024
fn tone(secs: f64, spec: &str) -> Option<Vec<f64>> {
    let (hz, db) = spec.split_once(':').unwrap_or((spec, "-12"));
    let hz: f64 = hz.parse().ok()?;
    let a = 10f64.powf(db.parse::<f64>().ok()? / 20.0);
    let at = |i: usize| a * (2.0 * std::f64::consts::PI * hz * i as f64 / RATE).sin();
    Some((0..(RATE * secs) as usize).map(at).collect())
}

/// For the tuner: hum of 50 Hz all the time, and four bright strings for 1 s each from 2.6, 3.8, 5 and
/// 6.2 s on: E2, A2, G3 and E4.
// TRLC-LINKS: REQ-FW-024
fn strings(secs: f64) -> Option<Vec<f64>> {
    let mut out = tone(secs, "50:-60")?;
    let mut seed = 0x1234_5678;
    for (note, start) in [(40, 2.6), (45, 3.8), (55, 5.0), (64, 6.2)] {
        strike(&mut out, (note, start, 1.0), &mut seed);
    }
    Some(out)
}

// TRLC-LINKS: REQ-FW-024
fn mono(spec: &str, secs: f64) -> Option<Vec<f64>> {
    let (kind, rest) = spec.split_once(':').unwrap_or((spec, ""));
    match kind {
        "tone" => tone(secs, rest),
        "pluck" => Some(pluck(secs, rest.parse().unwrap_or(0))),
        "strings" => strings(secs),
        _ => None,
    }
}

/// Generated input from a spec: `tone:HZ[:DBFS]`, `pluck[:SEMITONES]`, `strings`, or `tdm8:CH:SPEC`
/// (that signal on slot CH of an 8-slot TDM file, the others silent). Mono otherwise.
// TRLC-LINKS: REQ-FW-024
pub fn gen_wav(spec: &str, secs: f64) -> Option<Vec<u8>> {
    if let Some(rest) = spec.strip_prefix("tdm8:") {
        let (ch, inner) = rest.split_once(':')?;
        let ch: usize = ch.parse().ok()?;
        let m = mono(inner, secs)?;
        let mut v = vec![0.0; m.len() * 8];
        for (i, x) in m.iter().enumerate() {
            v[i * 8 + ch.min(7)] = *x;
        }
        return Some(wav_bytes(8, &v));
    }
    Some(wav_bytes(1, &mono(spec, secs)?))
}

// TRLC-LINKS: REQ-FW-024
fn parse_time(s: &str) -> f64 {
    let s = s.trim_start_matches('@');
    if let Some(v) = s.strip_suffix("ms") {
        v.parse::<f64>().unwrap_or(0.0) / 1000.0
    } else {
        s.trim_end_matches('s').parse().unwrap_or(0.0)
    }
}

/// LED `led` at time `t` from a `--leds-out` log: Some(true) lit (any channel ≥ 0.05).
// TRLC-LINKS: REQ-FW-024
fn led_at(log: &str, led: u32, t: f64) -> Option<bool> {
    let mut st = None;
    for l in log.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        if f.len() < 5 {
            continue;
        }
        let (tt, i): (f64, u32) = (f[0].parse().ok()?, f[1].parse().ok()?);
        if tt > t {
            break;
        }
        if i == led {
            st = Some(
                f[2..5]
                    .iter()
                    .any(|v| v.parse::<f64>().unwrap_or(0.0) >= 0.05),
            );
        }
    }
    st
}

/// Run scenarios `tests/sim/<name>.txt` (all when none named). What cannot run here is skipped
/// and counted; with `--complete` that is an error, except for what `--without panel` (`dsp`,
/// `sounds`) leaves out. Lines starting with `#!` are
/// directives (`docs/host-testing.md` §3):
///
/// ```text
/// #! time 4s                      simulated time
/// #! args --no-dsp                extra helixlt-sim arguments
/// #! allow-stop                   a core stop ending the run is not an error by itself
/// #! allow-usb-timeout            a scripted USB transfer may time out (otherwise the run is
///                                 stopped and fails at the first one); runs past TIME + 2 s stop
/// #! panel KIND                   the stand-in for the panel's program: good, late, silent, garbage, restart
/// #! needs panel                  skipped without the panel's firmware; also `dsp` (an engine),
///                                 `dsp NAME` (one that misbehaves), `sounds` (OHFW_SOUNDS)
/// #! expect sim "text"            the simulator's own output contains text (!sim: must not)
/// #! expect console "text"        the console log contains text   (!console: must not)
/// #! expect led 0 off @1.5s       LED ring 0 dark (on: lit) at that time (--leds-out log)
/// #! expect midi-out f8           MIDI DIN out carried this byte (hex) (--midi-out log)
/// #! expect pixel NAME x y RRGGBB screenshot NAME has this colour at (x, y) (±16 per channel)
/// #! expect file NAME HEX         an output file (usb bulk-in) starts with these bytes
/// #! expect text NAME "text"      an output file (usb enumerate) contains the text (!text: it is
///                                 there, and must not)
/// #! expect wav NAME 0.01         a recorded WAV (--audio-out) has at least this RMS (0..1)
/// #! expect !wav NAME 0.001       … at most this RMS (silence)
/// #! expect wav-lasts NAME S      the recording covers S seconds: a DSP that is started again
///                                 records nothing meanwhile
/// #! expect order TEXT TEXT...     the console holds these texts one after the other
/// #! expect wav-window NAME CH FROM TO MIN   between FROM and TO seconds it has at least this RMS
///                                 (FROM and TO are times of the run, like those of the events)
/// #! expect wav-most NAME CH FROM TO MAX   … at most this RMS
/// #! expect wav-rise NAME CH FROM TO MS   a sound that begins in this time comes in slowly: from 1 % to half
///   of its largest sample takes MS or more; FROM is `start` for the start of the recording
/// #! expect wav-gap NAME CH FROM TO MS   no silence longer than MS between FROM and TO seconds
/// #! expect wav-from NAME CH A MS   quiet just before A seconds, sound within MS after it
/// #! expect wav-to NAME CH A MS   sound just before A seconds, quiet from MS after it
/// #! expect wav-same NAME CH A B C D   as loud from A to B as from C to D seconds, within 6 dB
/// #! expect passes FROM TO US      no pass of the main loop longer than US in the status lines between FROM
///                                 and TO seconds; each stands for the half second before it
/// ```
// TRLC-LINKS: REQ-FW-024
pub fn simtest(ctx: &Ctx, args: &[String]) -> Result<(), String> {
    let dir = ctx.root.join("tests/sim");
    let o = options(args)?;
    let list = if o.names.is_empty() {
        all_scenarios(&dir)?
    } else {
        o.names.clone()
    };
    let read = |name: String| {
        std::fs::read_to_string(dir.join(format!("{name}.txt")))
            .map_err(|e| format!("{name}: {e}"))
            .map(|src| (name, src))
    };
    let list = list.into_iter().map(read).collect::<Result<Vec<_>, _>>()?;
    let o = Options {
        names: Vec::new(),
        ..o
    };
    scenarios(ctx, &o, &list)
}

/// Runs scenarios, each with its name and its text.
// TRLC-LINKS: REQ-FW-024
fn scenarios(ctx: &Ctx, o: &Options, list: &[(String, String)]) -> Result<(), String> {
    let out = ctx.out.join("sim");
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let has = Has {
        panel: ctx.panel_image().exists(),
        dsp: o.dsp.clone(),
        sounds: std::env::var_os("OHFW_SOUNDS"),
    };
    let mut count = Count::default();
    let mut report = String::new();
    for (name, src) in list {
        let sd = ScenarioDir { out: &out, name };
        report += &one_scenario(ctx, (&sd, src), (&has, &o.without, &mut count))?;
    }
    report += &report_scenario(&format!("{}\n", count.line()), &[]);
    std::fs::write(out.join("report.txt"), &report).map_err(|e| e.to_string())?;
    count.result(o.complete)
}

/// Scenarios that no file holds, each by its name and text.
// TRLC-LINKS: REQ-FW-381, REQ-FW-382
pub fn generated(ctx: &Ctx, list: &[(String, String)]) -> Result<(), String> {
    scenarios(ctx, &Options::default(), list)
}

/// Runs a scenario when all that it needs is there; its part of the report.
// TRLC-LINKS: REQ-FW-024
fn one_scenario(
    ctx: &Ctx,
    (sd, src): (&ScenarioDir, &str),
    (has, without, count): (&Has, &[String], &mut Count),
) -> Result<String, String> {
    let mut sc = scenario(src, sd).map_err(|e| format!("{}: {e}", sd.name))?;
    let words: Vec<Vec<&str>> = sc
        .needs
        .iter()
        .map(|n| n.iter().map(String::as_str).collect())
        .collect();
    if words.iter().any(|n| without.iter().any(|w| w == n[0])) {
        count.left_out += 1;
        return Ok(String::new());
    }
    for n in &words {
        if let Some(what) = missing(n, has)? {
            count.skipped += 1;
            let line = format!("{}: SKIPPED, it needs {what}\n", sd.name);
            return Ok(report_scenario(&line, &[]));
        }
    }
    if let Some(kb) = sc.drive_left {
        crate::fixture::nearly_full(ctx, &sd.own("full"), kb)?;
    }
    if let Some(kind) = &sc.panel {
        let image = crate::build::panel_stand_in(ctx, kind)?;
        let image = image.display().to_string();
        sc.args.extend([String::from("--panel"), image]);
    }
    let (errs, line) = check_scenario(ctx, sd, (sc, src))?;
    match errs.is_empty() {
        true => count.passed += 1,
        false => count.failed += 1,
    }
    Ok(report_scenario(&line, &errs))
}

/// The arguments of `simtest`.
#[derive(Debug, Default, PartialEq)]
struct Options {
    names: Vec<String>,
    dsp: Option<String>,
    without: Vec<String>,
    complete: bool,
}

// TRLC-LINKS: REQ-FW-024
fn options(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut args = args.iter();
    while let Some(a) = args.next() {
        let mut value = || {
            args.next()
                .cloned()
                .ok_or(format!("{a}: a value is missing"))
        };
        match a.as_str() {
            "--dsp" => o.dsp = Some(value()?),
            "--without" => o.without.push(value()?),
            "--complete" => o.complete = true,
            "--debug" => {}
            _ if a.starts_with("--") => return Err(format!("simtest: unknown option {a}")),
            _ => o.names.push(a.clone()),
        }
    }
    Ok(o)
}

/// Every `tests/sim/*.txt`.
// TRLC-LINKS: REQ-FW-024
fn all_scenarios(dir: &Path) -> Result<Vec<String>, String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_suffix(".txt"))
                .map(String::from)
        })
        .collect();
    v.sort();
    Ok(v)
}

/// Where a scenario's files go: `target/ohfw/sim/NAME.*` and `NAME-*`.
struct ScenarioDir<'a> {
    out: &'a Path,
    name: &'a str,
}

impl ScenarioDir<'_> {
    /// An output file the script or the simulator writes, `NAME-FILE`.
    // TRLC-LINKS: REQ-FW-024
    fn file(&self, f: &str) -> PathBuf {
        self.out.join(format!("{}-{f}", self.name))
    }

    /// The scenario's own file `NAME.EXT`.
    // TRLC-LINKS: REQ-FW-024
    fn own(&self, ext: &str) -> PathBuf {
        self.out.join(format!("{}.{ext}", self.name))
    }
}

/// The `#!` directives of a scenario.
struct Scenario {
    time: String,
    args: Vec<String>,
    expects: Vec<Vec<String>>,
    /// The words after `needs` (see [`missing`]).
    needs: Vec<Vec<String>>,
    allow_stop: bool,
    allow_usb_timeout: bool,
    /// KB that are left on the drive.
    drive_left: Option<u32>,
    /// The pins that are only a guess and that the scenario drives on purpose (`CHIP PIN`).
    guessed: Vec<String>,
    /// The chips that must not run: they drive no pin.
    off: Vec<String>,
    /// How the stand-in for the panel's program behaves.
    panel: Option<String>,
}

/// `time`, `args`, `expect`, `needs` and those of [`chip_directive`]; false for another directive.
// TRLC-LINKS: REQ-FW-024
fn list_directive(sc: &mut Scenario, f: &[String]) -> bool {
    match f.first().map(String::as_str) {
        Some("time") => sc.time = f.get(1).cloned().unwrap_or(std::mem::take(&mut sc.time)),
        Some("args") => sc.args.extend(f[1..].iter().cloned()),
        Some("expect") => sc.expects.push(f[1..].to_vec()),
        Some("needs") => sc.needs.push(f[1..].to_vec()),
        _ => return chip_directive(sc, f),
    }
    true
}

/// `panel`, `guessed-pins CHIP PIN...`, `stays-off CHIP...`; false for another directive.
// TRLC-LINKS: REQ-FW-024
fn chip_directive(sc: &mut Scenario, f: &[String]) -> bool {
    match f.first().map(String::as_str) {
        Some("stays-off") if f.len() > 1 => sc.off.extend(f[1..].iter().cloned()),
        Some("guessed-pins") if f.len() > 2 => {
            let on_chip = |pin: &String| format!("{} {pin}", f[1]);
            sc.guessed.extend(f[2..].iter().map(on_chip));
        }
        Some("panel") => sc.panel = f.get(1).cloned(),
        _ => return false,
    }
    true
}

/// `allow-stop`, `allow-usb-timeout`; false for another directive.
// TRLC-LINKS: REQ-FW-024
fn flag_directive(sc: &mut Scenario, f: &[String]) -> bool {
    match f.first().map(String::as_str) {
        // the run may end in a core stop (e.g. a chip reset, which the simulator models
        // as the M4 stopping): the simulator's exit is then judged by `sim` expectations
        Some("allow-stop") => sc.allow_stop = true,
        // scripted USB transfers may time out (the scenario expects the device to NAK)
        Some("allow-usb-timeout") => sc.allow_usb_timeout = true,
        _ => return false,
    }
    true
}

/// Power-cut pairs: one run saves what survived (`save-emmc`), the next boots from it
/// (`emmc-from NAME`). A drive with little space left (`drive-left KB`). False for another directive.
// TRLC-LINKS: REQ-FW-024
fn emmc_directive(sc: &mut Scenario, f: &[String], sd: &ScenarioDir) -> bool {
    match (f.first().map(String::as_str), f.get(1)) {
        (Some("save-emmc"), _) => sc.args.extend([
            String::from("--emmc-out"),
            sd.own("emmc").display().to_string(),
        ]),
        (Some("emmc-from"), Some(o)) => sc.args.extend([
            String::from("--emmc-image"),
            sd.out.join(format!("{o}.emmc")).display().to_string(),
        ]),
        (Some("drive-left"), Some(kb)) => {
            sc.drive_left = Some(kb.parse().unwrap_or(0));
            let image = sd.own("full").display().to_string();
            sc.args.extend([String::from("--emmc-image"), image]);
        }
        _ => return false,
    }
    true
}

/// The directives of a scenario; one that is unknown or that expects nothing is an error.
// TRLC-LINKS: REQ-FW-024
fn scenario(src: &str, sd: &ScenarioDir) -> Result<Scenario, String> {
    let mut sc = Scenario {
        time: String::from("3s"),
        args: Vec::new(),
        expects: Vec::new(),
        needs: Vec::new(),
        allow_stop: false,
        allow_usb_timeout: false,
        drive_left: None,
        guessed: Vec::new(),
        off: Vec::new(),
        panel: None,
    };
    for d in src.lines().filter_map(|l| l.strip_prefix("#!")) {
        let f = split_args(d);
        let is_known = list_directive(&mut sc, &f)
            || flag_directive(&mut sc, &f)
            || emmc_directive(&mut sc, &f, sd);
        if !is_known {
            return Err(format!("unknown directive:{d}"));
        }
    }
    if sc.expects.is_empty() {
        return Err("it expects nothing".into());
    }
    if time_ps(&sc.time).is_none() {
        return Err(format!("no time: {}", sc.time));
    }
    Ok(sc)
}

/// `usb iso-out EP N @gen[MS]:SPEC[:32]`: generated input (MS ms, default 8 s), e.g.
/// `@gen50:tdm8:0:tone:440:-12:32` for 50 ms of an 8-channel 32-bit stream (each script
/// action runs to completion: alternate short chunks with iso-in reads). `f` is the line's
/// fields `[T, usb, iso-out, EP, N, @gen...]`.
// TRLC-LINKS: REQ-FW-024
fn generated_iso_out(f: &[&str], out: &Path) -> String {
    let (t, ep, n, src) = (f[0], f[3], f[4], f[5]);
    let (ms, spec) = src[4..].split_once(':').unwrap_or(("", ""));
    let secs = ms.parse::<f64>().map_or(8.0, |m| m / 1000.0);
    let (spec, fmt) = match spec.strip_suffix(":32") {
        Some(sp) => (sp, ":32"),
        None => (spec, ""),
    };
    let p = out.join(format!("gen-{}-{ms}.wav", spec.replace(':', "_")));
    if !p.exists() {
        write_generated(&p, gen_wav(spec, secs));
    }
    format!("{t} usb iso-out {ep} {n} @{}{fmt}\n", p.display())
}

// TRLC-LINKS: REQ-FW-024
fn write_generated(p: &Path, w: Option<Vec<u8>>) {
    if let Some(w) = w {
        let _ = std::fs::write(p, w);
    }
}

/// Script actions whose last field names an output file.
// TRLC-LINKS: REQ-FW-024
fn has_output(f: &[&str]) -> bool {
    matches!(
        f,
        [_, "screenshot", _]
            | [_, "leds", _]
            | [_, "usb", "enumerate", _]
            | [_, "usb", "iso-in", _, _, _, _]
            | [_, "usb", "bulk-in", _, _, _]
    )
}

/// A script line as run: screenshots and other outputs are written as NAME-FILE into
/// target/ohfw/sim/, generated inputs are written there first.
// TRLC-LINKS: REQ-FW-024
fn script_line(l: &str, sd: &ScenarioDir) -> String {
    let f: Vec<&str> = l.split_whitespace().collect();
    if matches!(f.as_slice(), [_, "usb", "iso-out", _, _, src] if src.starts_with("@gen")) {
        return generated_iso_out(&f, sd.out);
    }
    if let [t, "editor", rest @ ..] = f.as_slice() {
        return crate::editor::lines(rest, sd.out.join(sd.name)).replace("@T", t);
    }
    if let [t, "drive", rest @ ..] = f.as_slice() {
        return crate::drive::lines(rest, sd.out.join(sd.name)).replace("@T", t);
    }
    if let [t, "update", rest @ ..] = f.as_slice() {
        return crate::update::lines(rest, sd.out.join(sd.name)).replace("@T", t);
    }
    if !has_output(&f) {
        return format!("{l}\n");
    }
    // one of an earlier run would answer for this one
    let p = sd.file(f[f.len() - 1]);
    let _ = std::fs::remove_file(&p);
    format!("{} {}\n", f[..f.len() - 1].join(" "), p.display())
}

/// `#! args --audio-in guitar=tone:110` uses a generated 110 Hz test tone that lasts for the
/// whole run of `secs`; audio outputs are written into the scenario directory. None: the
/// argument is passed as it is.
// TRLC-LINKS: REQ-FW-024
fn audio_arg((a, secs): (&str, f64), sd: &ScenarioDir) -> Option<String> {
    let (jack, spec) = a.split_once('=')?;
    if let Some(w) = gen_wav(spec, secs) {
        let p = sd.out.join(format!("gen-{}.wav", spec.replace(':', "_")));
        let _ = std::fs::write(&p, w);
        return Some(format!("{jack}={}", p.display()));
    }
    (spec.ends_with(".wav") && !spec.contains('/'))
        .then(|| format!("{jack}={}", sd.file(spec).display()))
}

/// The lines to the converters that a scenario records: both when it runs the DSPs.
// TRLC-LINKS: REQ-FW-497
fn recorded_lines(sc: &mut Scenario, sd: &ScenarioDir) -> Vec<(&'static outputs::Line, PathBuf)> {
    if sc.needs.iter().flatten().any(|n| n == "dsp") {
        return outputs::record(&mut sc.args, |f| sd.file(f));
    }
    Vec::new()
}

/// Runs one scenario: its errors and its report line.
// TRLC-LINKS: REQ-FW-024
fn check_scenario(
    ctx: &Ctx,
    sd: &ScenarioDir,
    (mut sc, src): (Scenario, &str),
) -> Result<(Vec<String>, String), String> {
    let script = sd.own("script");
    let body: String = src.lines().map(|l| script_line(l, sd)).collect();
    std::fs::write(&script, body).map_err(|e| e.to_string())?;
    let (leds, midi) = (sd.own("leds"), sd.own("midi"));
    let has_panel = ctx.panel_image().exists() || sc.panel.is_some();
    let chips = pins::chips(&sc.args, has_panel, &sc.off);
    let recorded = recorded_lines(&mut sc, sd);
    let mut extra = scenario_args(&mut sc, sd, (&leds, &midi));
    extra.extend([
        "--driven-pins".into(),
        pins::list(ctx)?.display().to_string(),
    ]);
    let t0 = std::time::Instant::now();
    let watch = Watch {
        fail_on_usb_timeout: !sc.allow_usb_timeout,
        limit_ps: time_ps(&sc.time).unwrap_or(0) + 2_000_000_000_000,
    };
    let run = SimRun {
        script: Some(&script),
        time: &sc.time,
        extra: &extra,
    };
    let r = run_with(ctx, &run, Some(watch));
    let res = Results::read(ctx, sd, (&leds, &midi));
    let log = res.sim_text();
    let run_err = r
        .err()
        .filter(|e| !pins::explain(e, &log, (res.time, time_s(&sc.time))));
    let mut errs = scenario_errors(&sc, run_err, &res);
    errs.extend(pins::errors(&log, &chips, &sc.guessed));
    errs.extend(pins::not_off(&log, &sc.off));
    let (wrong, largest) = outputs::check_all(&recorded, (&res.console, &log));
    errs.extend(wrong);
    let line = format!(
        "{}: {} ({} expectations, {:.0} s wall)\n{largest}",
        sd.name,
        if errs.is_empty() { "PASS" } else { "FAIL" },
        sc.expects.len(),
        t0.elapsed().as_secs_f64()
    );
    Ok((errs, line))
}

/// The helixlt-sim arguments of a scenario: the LED and MIDI logs, then its `#! args`
/// (generated audio inputs written, see [`audio_arg`]).
// TRLC-LINKS: REQ-FW-024
fn scenario_args(sc: &mut Scenario, sd: &ScenarioDir, (leds, midi): (&Path, &Path)) -> Vec<String> {
    let mut extra = vec![
        String::from("--leds-out"),
        leds.display().to_string(),
        String::from("--midi-out"),
        midi.display().to_string(),
    ];
    let secs = time_s(&sc.time);
    for a in sc.args.iter_mut() {
        if let Some(new) = audio_arg((a, secs), sd) {
            *a = new;
        }
    }
    extra.extend(std::mem::take(&mut sc.args));
    extra
}

/// A scenario's errors: the simulator's (unless a stop is allowed), each expectation that
/// failed.
// TRLC-LINKS: REQ-FW-024
fn scenario_errors(sc: &Scenario, run_err: Option<String>, res: &Results) -> Vec<String> {
    let mut errs = Vec::new();
    if let Some(e) = run_err.filter(|_| !sc.allow_stop) {
        errs.push(format!("simulator: {e}"));
    }
    errs.extend(
        sc.expects
            .iter()
            .filter(|e| !expect_ok(e, res))
            .map(|e| format!("expect {}", e.join(" "))),
    );
    errs
}

/// Prints a scenario's report line and errors; returns them for report.txt.
// TRLC-LINKS: REQ-FW-024
fn report_scenario(line: &str, errs: &[String]) -> String {
    eprint!("{line}");
    let mut report = line.to_string();
    for e in errs {
        eprintln!("    {e}");
        report += &format!("    {e}\n");
    }
    report
}

/// The time in seconds at which the simulator says that it stopped; not a number when it does not say so.
// TRLC-LINKS: REQ-FW-024
fn end_of_run(sim_log: &str) -> f64 {
    let said = |l: &str| {
        l.strip_prefix("stopped at ")?
            .split(' ')
            .next()?
            .parse()
            .ok()
    };
    sim_log.lines().rev().find_map(said).unwrap_or(f64::NAN)
}

/// What a scenario run left behind, for its expectations.
struct Results<'a> {
    sd: &'a ScenarioDir<'a>,
    /// When the run ended, in seconds: a power cut or a chip reset ends it before its `#! time`.
    time: f64,
    /// The simulator's own output (read when an expectation asks).
    sim_log: PathBuf,
    console: String,
    led_log: String,
    midi_log: String,
}

impl<'a> Results<'a> {
    // TRLC-LINKS: REQ-FW-024
    fn read(ctx: &Ctx, sd: &'a ScenarioDir<'a>, (leds, midi): (&Path, &Path)) -> Self {
        let log_path = ctx.out.join(format!("{}.console", sd.name));
        let sim_log = log_path.with_extension("sim.log");
        let said = std::fs::read_to_string(&sim_log).unwrap_or_default();
        Results {
            sd,
            time: end_of_run(&said),
            sim_log,
            console: std::fs::read_to_string(&log_path).unwrap_or_default(),
            led_log: std::fs::read_to_string(leds).unwrap_or_default(),
            midi_log: std::fs::read_to_string(midi)
                .unwrap_or_default()
                .to_lowercase(),
        }
    }

    /// The channel `ch` of the recording `file` in the time of the run.
    // TRLC-LINKS: REQ-FW-024
    fn timeline(&self, file: &str, ch: &str) -> Option<Timeline> {
        let file = self.sd.file(file);
        let of_file = pieces(&self.sim_text(), &file.display().to_string());
        Timeline::new(&channel(&file, ch)?, &of_file, self.time)
    }

    // TRLC-LINKS: REQ-FW-024
    fn sim_text(&self) -> String {
        std::fs::read_to_string(&self.sim_log).unwrap_or_default()
    }
}

// TRLC-LINKS: REQ-FW-024
fn expect_ok(e: &[String], res: &Results) -> bool {
    let e: Vec<&str> = e.iter().map(String::as_str).collect();
    expect_log(&e, res)
        .or_else(|| expect_order(&e, res))
        .or_else(|| expect_io(&e, res))
        .or_else(|| expect_file(&e, res))
        .or_else(|| expect_wav(&e, res))
        .or_else(|| expect_channel(&e, res))
        .or_else(|| expect_window(&e, res))
        .or_else(|| expect_level(&e, res))
        .unwrap_or(false)
}

/// `console`, `sim` and their negations; None for another expectation.
// TRLC-LINKS: REQ-FW-024
fn expect_log(e: &[&str], res: &Results) -> Option<bool> {
    Some(match e {
        ["console", text] => res.console.contains(text),
        ["passes", from, to, us] => passes_ok(&res.console, (from, to), us),
        ["sim", text] => res.sim_text().contains(text),
        // (a log that is not there says nothing)
        ["!console", text] => is_without(&res.console, text),
        ["!sim", text] => is_without(&res.sim_text(), text),
        _ => return None,
    })
}

/// The scenario `name` with `text` judged by what it expects of the simulator's own output, when that is `said`.
// TRLC-LINKS: REQ-FW-024
#[cfg(test)]
pub fn holds_when_simulator_said(name: &str, text: &str, said: &str) -> bool {
    let out = std::env::temp_dir().join(format!("ohfw-said-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    let sd = ScenarioDir { out: &out, name };
    std::fs::write(sd.own("sim.log"), said).unwrap();
    let res = Results {
        sd: &sd,
        time: end_of_run(said),
        sim_log: sd.own("sim.log"),
        console: String::new(),
        led_log: String::new(),
        midi_log: String::new(),
    };
    let mut expects = scenario(text, &sd).unwrap().expects;
    expects.retain(|e| e[0].ends_with("sim"));
    let holds = !expects.is_empty() && expects.iter().all(|e| expect_ok(e, &res));
    std::fs::remove_dir_all(&out).unwrap();
    holds
}

/// `order`; None for another expectation.
// TRLC-LINKS: REQ-FW-024
fn expect_order(e: &[&str], res: &Results) -> Option<bool> {
    let ["order", texts @ ..] = e else {
        return None;
    };
    Some(is_in_order(&res.console, texts))
}

// TRLC-LINKS: REQ-FW-024
fn is_in_order(log: &str, texts: &[&str]) -> bool {
    let mut rest = log;
    !texts.is_empty()
        && texts.iter().all(|t| {
            let found = rest.split_once(t);
            rest = found.map_or("", |(_, after)| after);
            found.is_some()
        })
}

// TRLC-LINKS: REQ-FW-024
fn is_without(log: &str, text: &str) -> bool {
    !log.is_empty() && !log.contains(text)
}

/// `led`, `midi-out`; None for another expectation.
// TRLC-LINKS: REQ-FW-024
fn expect_io(e: &[&str], res: &Results) -> Option<bool> {
    Some(match e {
        ["led", i, st, at] => {
            led_at(&res.led_log, i.parse().unwrap_or(99), parse_time(at)) == Some(*st == "on")
        }
        ["midi-out", hex] => res
            .midi_log
            .split_whitespace()
            .any(|w| w == hex.to_lowercase()),
        _ => return None,
    })
}

/// The longest pass of the main loop in each status line of the console, with the time in seconds.
// TRLC-LINKS: REQ-FW-024
fn longest_passes(console: &str) -> impl Iterator<Item = (f64, f64)> + '_ {
    let value = |l: &str, name: &str| -> Option<f64> {
        let rest = l.split_once(name)?.1;
        let end = rest.find(|c: char| !c.is_ascii_digit());
        rest[..end.unwrap_or(rest.len())].parse().ok()
    };
    let lines = console.lines().filter(|l| l.contains("status t="));
    lines.filter_map(move |l| Some((value(l, " t=")? / 1000.0, value(l, " pass_max_us=")?)))
}

/// Whether the console goes on until `to`, there are status lines between the two times, and all of their passes
/// are within `us`.
// TRLC-LINKS: REQ-FW-024
fn passes_ok(console: &str, (from, to): (&str, &str), us: &str) -> bool {
    let time = |t: &str| t.parse::<f64>().unwrap_or(f64::NAN);
    let (from, to, most) = (time(from), time(to), time(us));
    let mut all: Vec<_> = longest_passes(console).collect();
    let is_whole = all.last().is_some_and(|(t, _)| *t >= to);
    all.retain(|(t, _)| (from..=to).contains(t));
    let longest = all.iter().map(|(_, us)| *us).reduce(f64::max);
    is_whole && longest.is_some_and(|l| l <= most)
}

/// Bytes of a hex string (pairs that do not parse are left out).
// TRLC-LINKS: REQ-FW-024
fn hex_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2)
        .filter_map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// Whether an output file contains the text; `None` when there is no such file, or nothing in it.
// TRLC-LINKS: REQ-FW-024
fn has_text(file: &Path, text: &str) -> Option<bool> {
    let b = std::fs::read(file).ok().filter(|b| !b.is_empty())?;
    Some(String::from_utf8_lossy(&b).contains(text))
}

// TRLC-LINKS: REQ-FW-024
fn begins_with(file: &Path, want: &[u8]) -> bool {
    std::fs::read(file).is_ok_and(|b| !want.is_empty() && b.starts_with(want))
}

/// Whether two files have the same content, and any.
// TRLC-LINKS: REQ-FW-024
fn are_same(a: &Path, b: &Path) -> bool {
    let read = |f: &Path| std::fs::read(f).ok().filter(|d| !d.is_empty());
    read(a).is_some_and(|d| Some(d) == read(b))
}

/// `file`, `text`, `pixel`; None for another expectation.
// TRLC-LINKS: REQ-FW-024
fn expect_file(e: &[&str], res: &Results) -> Option<bool> {
    let file = |f: &str| res.sd.file(f);
    Some(match e {
        ["file", f] => std::fs::metadata(file(f)).is_ok_and(|m| m.len() > 0),
        ["file", f, hex] => begins_with(&file(f), &hex_bytes(hex)),
        ["same", a, b] => are_same(&file(a), &file(b)),
        ["text", f, text] => has_text(&file(f), text) == Some(true),
        ["!text", f, text] => has_text(&file(f), text) == Some(false),
        ["pixel", f, x, y, col] => pixel_ok(&file(f), [x, y, col]),
        _ => return None,
    })
}

/// Screenshot `p` has colour RRGGBB at (x, y), ±16 per channel.
// TRLC-LINKS: REQ-FW-024
fn pixel_ok(p: &Path, [x, y, col]: [&str; 3]) -> bool {
    let Some((w, _, rgb)) = std::fs::read(p).ok().and_then(|b| read_png(&b)) else {
        return false;
    };
    let (x, y): (usize, usize) = (x.parse().unwrap_or(0), y.parse().unwrap_or(0));
    let c = u32::from_str_radix(col.trim_start_matches('#'), 16).unwrap_or(0);
    let px = &rgb[(y * w + x) * 3..(y * w + x) * 3 + 3];
    let want = [(c >> 16) as u8, (c >> 8) as u8, c as u8];
    px.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 16)
}

/// RMS of a recorded WAV, of one channel or of all.
// TRLC-LINKS: REQ-FW-024
fn file_rms(p: &Path, channel: Option<usize>) -> Option<f64> {
    std::fs::read(p).ok().and_then(|b| wav_rms_ch(&b, channel))
}

/// RMS of all channels of a recorded WAV.
// TRLC-LINKS: REQ-FW-024
fn file_rms_all(p: &Path) -> Option<f64> {
    std::fs::read(p).ok().and_then(|b| wav_rms(&b))
}

/// `wav` (at least this RMS, of one channel or all) and `!wav` (at most); None for another
/// expectation.
// TRLC-LINKS: REQ-FW-024
fn expect_wav(e: &[&str], res: &Results) -> Option<bool> {
    let file = |f: &str| res.sd.file(f);
    Some(match e {
        ["wav", f, min_rms, ch] => file_rms(&file(f), ch.parse().ok())
            .is_some_and(|r| r >= min_rms.parse::<f64>().unwrap_or(1.0)),
        ["wav", f, min_rms] => {
            file_rms_all(&file(f)).is_some_and(|r| r >= min_rms.parse::<f64>().unwrap_or(1.0))
        }
        ["!wav", f, max_rms] => {
            file_rms_all(&file(f)).is_some_and(|r| r <= max_rms.parse::<f64>().unwrap_or(0.0))
        }
        ["!wav", f, max_rms, ch] => {
            channel(&file(f), ch).is_some_and(|x| rms(&x) <= max_rms.parse::<f64>().unwrap_or(0.0))
        }
        _ => return None,
    })
}

/// The samples of a recording: a WAV, or a stream captured from USB (8 channels of 32 bits, no header).
// TRLC-LINKS: REQ-FW-024
fn samples(p: &Path) -> Option<(usize, Vec<f64>)> {
    let b = std::fs::read(p).ok()?;
    if p.extension().is_some_and(|e| e == "bin") {
        return Some((8, pcm(&b, 32)?));
    }
    wav_read(&b).map(|(n, _, v)| (n, v))
}

/// The samples of channel `ch` of a recording; None when there are none, or no numbers.
// TRLC-LINKS: REQ-FW-024
fn channel(p: &Path, ch: &str) -> Option<Vec<f64>> {
    let (n, v) = samples(p)?;
    let c: usize = ch.parse().unwrap_or(0);
    let x: Vec<f64> = v.iter().skip(c).step_by(n.max(1)).copied().collect();
    (!x.is_empty() && x.iter().all(|v| v.is_finite())).then_some(x)
}

/// The last second of a channel (48 kHz).
// TRLC-LINKS: REQ-FW-024
fn last_second(x: &[f64]) -> &[f64] {
    &x[x.len().saturating_sub(48_000)..]
}

// TRLC-LINKS: REQ-FW-024
fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// The seconds that a text says; not a number when it says none.
// TRLC-LINKS: REQ-FW-024
fn seconds(text: &str) -> f64 {
    text.parse().unwrap_or(f64::NAN)
}

/// How long a sound takes from a hundredth to half of its largest sample, in seconds; 0 for silence.
// TRLC-LINKS: REQ-FW-497
fn rise(x: &[f64]) -> f64 {
    let most = x.iter().fold(0.0, |m: f64, v| m.max(v.abs()));
    let from = |part: f64| x.iter().position(|v| v.abs() >= most * part);
    match (from(0.01), from(0.5)) {
        (Some(a), Some(b)) if most > 0.0 => (b - a) as f64 / 48_000.0,
        _ => 0.0,
    }
}

/// The longest time without sound, in seconds.
// TRLC-LINKS: REQ-FW-024
fn longest_gap(x: &[f64]) -> f64 {
    const SILENT: f64 = 1e-3;
    let quiet = x.split(|v| v.abs() >= SILENT).map(<[f64]>::len);
    quiet.max().unwrap_or(0) as f64 / 48_000.0
}

// TRLC-LINKS: REQ-FW-024
fn is_quiet(x: &[f64]) -> bool {
    x.iter().all(|v| v.abs() < 1e-3)
}

/// Whether both parts have sound and differ by at most 6 dB.
// TRLC-LINKS: REQ-FW-024
fn as_loud(a: &[f64], b: &[f64]) -> bool {
    let (a, b) = (rms(a), rms(b));
    a.min(b) >= 1e-3 && a.max(b) <= 2.0 * a.min(b)
}

/// The dominant frequency (upward zero crossings over the samples with signal) is HZ within
/// 5 %.
// TRLC-LINKS: REQ-FW-024
fn hz_near(x: &[f64], hz: &str) -> bool {
    wav_hz(x).is_some_and(|got| {
        let want: f64 = hz.parse().unwrap_or(0.0);
        (got - want).abs() <= want * 0.05
    })
}

/// Whether a tone is not yet as it `is_on` in the 10 ms before A, and turns within MS after it: sound somewhere
/// in that time, or quiet in the 10 ms that follow it. A DSP that transmits no more is quiet too.
// TRLC-LINKS: REQ-FW-024
fn turns(t: &Timeline, (a, ms): (&str, &str), is_on: bool) -> bool {
    let a = seconds(a);
    let end = a + seconds(ms) / 1000.0;
    let before = t.sounding((a - 0.01, a));
    let after = if is_on {
        t.sounding((a, end))
    } else {
        t.part((end, end + 0.01))
    };
    let both = before.zip(after);
    both.is_some_and(|(b, x)| is_quiet(b) == is_on && is_quiet(x) != is_on)
}

/// The expectations of a part of a channel; None for another expectation.
// TRLC-LINKS: REQ-FW-024
fn expect_window(e: &[&str], res: &Results) -> Option<bool> {
    let part = |f: &str, c: &str, (from, to): (&str, &str)| {
        let t = res.timeline(f, c)?;
        let x = t.sounding((seconds(from), seconds(to)))?;
        Some(x.to_vec())
    };
    let is_turning = |(f, c): (&str, &str), time, is_on| {
        let t = res.timeline(f, c);
        t.is_some_and(|t| turns(&t, time, is_on))
    };
    let number = |m: &str| m.parse::<f64>().unwrap_or(1.0);
    Some(match e {
        // there is sound after a preset change
        ["wav-window", f, c, from, to, m] => {
            part(f, c, (from, to)).is_some_and(|x| rms(&x) >= number(m))
        }
        ["wav-gap", f, c, from, to, ms] => {
            part(f, c, (from, to)).is_some_and(|x| longest_gap(&x) * 1000.0 <= number(ms))
        }
        // a tone begins, or ends
        ["wav-from", f, c, a, ms] => is_turning((f, c), (a, ms), true),
        ["wav-to", f, c, a, ms] => is_turning((f, c), (a, ms), false),
        // a preset sounds the same each time it is chosen
        ["wav-same", f, c, a, b, from, to] => {
            let both = part(f, c, (a, b)).zip(part(f, c, (from, to)));
            both.is_some_and(|(x, y)| as_loud(&x, &y))
        }
        _ => return None,
    })
}

/// How loud a part of a channel is at most, and how slowly a sound comes in; None for another expectation.
// TRLC-LINKS: REQ-FW-497
fn expect_level(e: &[&str], res: &Results) -> Option<bool> {
    let [kind, f, c, from, to, limit] = e else {
        return None;
    };
    let limit = limit.parse().unwrap_or(f64::NAN);
    let t = res.timeline(f, c)?;
    let part = |from| t.sounding((from, seconds(to)));
    match *kind {
        "wav-most" => Some(part(seconds(from)).is_some_and(|x| rms(x) <= limit)),
        // `start`: the first sound begins with the recording, whenever that is
        "wav-rise" => {
            let from = match *from {
                "start" => t.start(),
                from => seconds(from),
            };
            Some(part(from).is_some_and(|x| rise(x) * 1000.0 >= limit))
        }
        _ => None,
    }
}

/// The per-channel WAV expectations; None for another expectation.
// TRLC-LINKS: REQ-FW-024
fn expect_channel(e: &[&str], res: &Results) -> Option<bool> {
    let ch = |f: &str, c: &str| channel(&res.sd.file(f), c);
    let min = |m: &str| m.parse::<f64>().unwrap_or(1.0);
    Some(match e {
        // the channel's last second is not one short block replayed (a stalled DSP
        // leaves its output DMA repeating the last buffer)
        ["wav-live", f, c] => ch(f, c).is_some_and(|x| !wav_stuck(last_second(&x))),
        // the channel's last second has signal (RMS at least MIN): the source kept
        // flowing to the end of the run
        ["wav-tail", f, m, c] => {
            let t = res.timeline(f, c);
            t.is_some_and(|t| rms(t.last_second()) >= min(m))
        }
        ["wav-hz", f, c, hz] => ch(f, c).is_some_and(|x| hz_near(&x, hz)),
        ["wav-lasts", f, s] => {
            ch(f, "0").is_some_and(|x| x.len() as f64 / 48_000.0 >= s.parse().unwrap_or(f64::MAX))
        }
        // at most 0.1 % of the channel's samples at full scale
        ["noclip", f, c] => ch(f, c).is_some_and(|x| {
            let clipped = x.iter().filter(|v| v.abs() > 0.999).count();
            clipped * 1000 <= x.len()
        }),
        _ => return None,
    })
}

/// Adds the word in `cur` (if any) to `v`.
// TRLC-LINKS: REQ-FW-024
fn flush_word(v: &mut Vec<String>, cur: &mut String) {
    if !cur.is_empty() {
        v.push(std::mem::take(cur));
    }
}

// TRLC-LINKS: REQ-FW-024
fn split_args(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    for c in s.chars() {
        match c {
            '"' => q = !q,
            c if c.is_whitespace() && !q => flush_word(&mut v, &mut cur),
            c => cur.push(c),
        }
    }
    flush_word(&mut v, &mut cur);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn simulated_time_in_ps() {
        assert_eq!(time_ps("2s"), Some(2_000_000_000_000));
        assert_eq!(time_ps("500ms"), Some(500_000_000_000));
        assert_eq!(time_ps("2.5s"), Some(2_500_000_000_000));
        assert_eq!(time_ps("x"), None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn frequency_from_zero_crossings() {
        let x: Vec<f64> = (0..24_000)
            .map(|i| {
                if i < 4800 {
                    0.0
                } else {
                    0.3 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 48_000.0).sin()
                }
            })
            .collect();
        assert!((wav_hz(&x).unwrap() - 440.0).abs() < 2.0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn stuck_blocks_detected() {
        let block: Vec<f64> = (0..32).map(|i| (i as f64 * 0.3).sin()).collect();
        let stuck: Vec<f64> = block.iter().cycle().take(4800).copied().collect();
        assert!(wav_stuck(&stuck));
        let live: Vec<f64> = (0..4800)
            .map(|i| (i as f64 * 0.0123).sin() * (1.0 - i as f64 / 9600.0))
            .collect();
        assert!(!wav_stuck(&live));
        assert!(!wav_stuck(&vec![0.0; 4800]));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn the_longest_silence_in_a_window() {
        let mut x = vec![0.5; 48_000];
        x[1000..1480].fill(0.0);
        x[30_000..40_000].fill(1e-4);
        assert!((longest_gap(&x[..24_000]) - 0.010).abs() < 1e-6);
        assert!((longest_gap(&x) - 10_000.0 / 48_000.0).abs() < 1e-6);
        assert_eq!(longest_gap(&[]), 0.0);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn two_plays_are_as_loud_within_6_db() {
        let level = |v: f64| vec![v; 480];
        assert!(as_loud(&level(0.1), &level(0.19)) && as_loud(&level(0.19), &level(0.1)));
        assert!(!as_loud(&level(0.1), &level(0.21)) && !as_loud(&level(0.21), &level(0.1)));
        assert!(
            !as_loud(&level(0.0), &level(0.0)),
            "two silences are no sound"
        );
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn png_reader_reads_our_writer() {
        let px: Vec<u16> = (0..12u16).map(|i| i * 0x0421).collect();
        let png = crate::png::encode_x1555(4, 3, &px);
        let (w, h, rgb) = read_png(&png).unwrap();
        assert_eq!((w, h, rgb.len()), (4, 3, 36));
        assert_eq!(&rgb[3..6], &[8, 8, 8]);
    }

    /// A stream captured from USB has no header: 8 channels of 32 bits, whose sides are not to be mistaken.
    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_captured_stream_has_eight_channels() {
        let p = std::env::temp_dir().join(format!("ohfw-xtask-stream-{}.bin", std::process::id()));
        let frame = [i32::MIN, 0x4000_0000, 0, 0, 0, 0, 0, 0x2000_0000];
        let bytes: Vec<u8> = frame
            .repeat(2)
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        std::fs::write(&p, &bytes).unwrap();
        let first = ["0", "1", "2", "7"].map(|c| channel(&p, c).unwrap());
        assert_eq!(first, [-1.0, 0.5, 0.0, 0.25].map(|v| vec![v; 2]));
        std::fs::write(&p, []).unwrap();
        assert_eq!(channel(&p, "0"), None, "nothing was captured");
        std::fs::remove_file(&p).unwrap();
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn the_input_of_the_tuner_is_hum_and_four_strings() {
        let x = strings(7.6).unwrap();
        let peak = |from: f64, to: f64| {
            let part = &x[(from * RATE) as usize..(to * RATE) as usize];
            part.iter().fold(0.0, |m: f64, v| m.max(v.abs()))
        };
        let quiet =
            [(0.0, 2.6), (3.6, 3.8), (4.8, 5.0), (6.0, 6.2), (7.2, 7.6)].map(|(a, b)| peak(a, b));
        assert!(
            quiet.iter().all(|p| (0.0009..0.0011).contains(p)),
            "{quiet:?}"
        );
        assert!([2.6, 3.8, 5.0, 6.2].iter().all(|t| peak(*t, t + 0.1) > 0.1));
        assert_eq!(x.len(), 364_800);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn wav_rms_of_a_tone() {
        let r = wav_rms(&gen_wav("tone:440", 0.1).unwrap()).unwrap();
        let q = wav_rms(&gen_wav("tone:440:-24", 0.1).unwrap()).unwrap();
        assert!((r / q - 10f64.powf(12.0 / 20.0)).abs() < 0.01);
        assert!((r - 0.25 / 2f64.sqrt()).abs() < 0.01, "{r}");
        let t = gen_wav("tdm8:7:pluck", 1.0).unwrap();
        assert!(wav_rms_ch(&t, Some(7)).unwrap() > 0.01);
        assert_eq!(wav_rms_ch(&t, Some(6)), Some(0.0));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn script_lines_name_outputs() {
        let out = std::env::temp_dir().join(format!("ohfw-xtask-script-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let sd = ScenarioDir {
            out: &out,
            name: "s",
        };
        let o = out.display();
        let line = |l: &str| script_line(l, &sd);
        let cases = [
            ("1.0 screenshot a", format!("1.0 screenshot {o}/s-a\n")),
            ("2s  leds x", format!("2s leds {o}/s-x\n")),
            ("1 usb enumerate d", format!("1 usb enumerate {o}/s-d\n")),
            (
                "1 usb iso-in 1 2 3 f",
                format!("1 usb iso-in 1 2 3 {o}/s-f\n"),
            ),
            (
                "1 usb bulk-in 1 2 f",
                format!("1 usb bulk-in 1 2 {o}/s-f\n"),
            ),
            (
                "1 usb iso-out 1 2 x.wav",
                "1 usb iso-out 1 2 x.wav\n".to_string(),
            ),
            ("#  a comment", "#  a comment\n".to_string()),
        ];
        for (l, want) in cases {
            assert_eq!(line(l), want);
        }
        for l in [
            "1 screenshot old",
            "1 leds old",
            "1 usb enumerate old",
            "1 usb bulk-in 1 2 old",
        ] {
            std::fs::write(out.join("s-old"), "of an earlier run").unwrap();
            line(l);
            assert!(!out.join("s-old").exists(), "{l}");
        }
        let gen = line("1 usb iso-out 1 2 @gen50:tone:440:32");
        assert_eq!(
            gen,
            format!("1 usb iso-out 1 2 @{o}/gen-tone_440-50.wav:32\n")
        );
        assert!(out.join("gen-tone_440-50.wav").exists());
        std::fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_generated_input_lasts_as_long_as_the_run() {
        let out = std::env::temp_dir().join(format!("ohfw-input-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        let sd = ScenarioDir {
            out: &out,
            name: "s",
        };
        let src = "#! time 14s\n#! args --audio-in guitar=tone:110\n#! expect x\n";
        let mut sc = scenario(src, &sd).unwrap();
        let args = scenario_args(&mut sc, &sd, (Path::new("l"), Path::new("m")));
        let path = args[5].strip_prefix("guitar=").unwrap();
        let bytes = std::fs::metadata(path).unwrap().len();
        std::fs::remove_dir_all(&out).unwrap();
        let bytes_a_second = gen_wav("tone:110", 1.0).unwrap().len() as u64;
        assert!(bytes / (bytes_a_second - 44) >= 14, "{bytes} bytes");
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn the_length_of_a_run_in_seconds() {
        assert_eq!(
            [time_s("16500ms"), time_s("9.1s"), time_s("20us")],
            [16.5, 9.1, 0.00002]
        );
        assert!(time_s("9").is_nan());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn scenario_directives() {
        let out = PathBuf::from("/o");
        let sd = ScenarioDir {
            out: &out,
            name: "s",
        };
        let src = "#! time 4s\n#! args --no-dsp x\n#! expect console \"a b\"\n#! time\n\
                   #! needs panel\n#! allow-stop\n#! save-emmc\n#! emmc-from p\n\
                   plain line\n";
        let sc = scenario(src, &sd).unwrap();
        assert_eq!(sc.time, "4s");
        let args = [
            "--no-dsp",
            "x",
            "--emmc-out",
            "/o/s.emmc",
            "--emmc-image",
            "/o/p.emmc",
        ];
        assert_eq!(sc.args, args);
        assert_eq!(sc.expects, [["console", "a b"]]);
        assert!(sc.allow_stop && !sc.allow_usb_timeout);
        assert_eq!(sc.needs, [["panel"]]);
        for bad in [
            "#! time 4s\n",
            "#! expect\n#! other\n",
            "#! emmc-from\n#! expect x\n",
            "#! time 4\n#! expect x\n",
        ] {
            assert!(scenario(bad, &sd).is_err(), "{bad}");
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn the_options_of_a_run() {
        let read = |line: &str| {
            let args: Vec<String> = line.split_whitespace().map(String::from).collect();
            options(&args)
        };
        let o = read("a --dsp f --complete b --without panel --without dsp").unwrap();
        assert_eq!(
            (o.names, o.without),
            (
                vec!["a".into(), "b".into()],
                vec!["panel".into(), "dsp".into()]
            )
        );
        assert_eq!((o.dsp.as_deref(), o.complete), (Some("f"), true));
        assert!(read("--other").is_err() && read("a --dsp").is_err());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_run_ends_when_the_simulator_says_so() {
        let log = "usb: bulk in\nstopped at 2.909125 s simulated\nohfw: hello\n";
        assert_eq!(end_of_run(log), 2.909125);
        assert!(end_of_run("host m4 stopped: ResetRequested\n").is_nan());
    }

    /// A tone from 0.5 to 0.7 s in a run of a second. When the DSP is in reset from then on, its recording ends
    /// there; with no word of the times nothing is shown.
    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_tone_begins_and_ends_when_it_does() {
        let out = std::env::temp_dir().join("ohfw-tone");
        std::fs::create_dir_all(&out).unwrap();
        let sd = ScenarioDir {
            out: &out,
            name: "s",
        };
        let tone = |k: usize| f64::from(u8::from((24_000..33_600).contains(&k))) * 0.5;
        let res = Results {
            sd: &sd,
            time: 1.0,
            sim_log: sd.own("sim.log"),
            console: String::new(),
            led_log: String::new(),
            midi_log: String::new(),
        };
        let recorded = |frames: usize, from: &str| {
            let x: Vec<f64> = (0..frames).map(tone).collect();
            std::fs::write(sd.file("w"), wav_bytes(1, &x)).unwrap();
            let line = format!(
                "{}: frames from {from} s: {frames}\n",
                sd.file("w").display()
            );
            std::fs::write(&res.sim_log, line).unwrap();
        };
        let hold = |all: &[&str]| -> Vec<bool> {
            let holds = |e: &&str| expect_ok(&split_args(&format!("wav-{e}")), &res);
            all.iter().map(holds).collect()
        };
        let ends = ["to w 0 0.68 21", "to w 0 0.68 19", "to w 0 0.72 9"];
        recorded(48_000, "0.0");
        let begins = ["from w 0 0.49 20", "from w 0 0.49 9", "from w 0 0.52 9"];
        assert_eq!(hold(&begins), [true, false, false]);
        assert_eq!(hold(&ends), [true, false, false]);
        assert_eq!(hold(&["to w 0 0.68 400"]), [false]);
        recorded(33_600, "0.0");
        assert_eq!(hold(&ends), [true, false, false]);
        assert_eq!(hold(&["most w 0 0.8 0.9 1", "tail w 0.1 0"]), [false, true]);
        recorded(33_600, "unknown");
        assert_eq!(hold(&ends), [false; 3]);
        std::fs::remove_dir_all(&out).unwrap();
    }

    #[test]
    // TRLC-LINKS: REQ-FW-497
    fn a_sound_that_comes_in_slowly() {
        let tone = |t: usize| (t as f64 * 0.0144).sin();
        // silence for 0.1 s, then a ramp of `ms`
        let after = |ms: f64| {
            let gain = move |t: usize| ((t as f64 - 4_800.0) / (48.0 * ms)).clamp(0.0, 1.0);
            let x: Vec<f64> = (0..96_000).map(|t| gain(t) * tone(t)).collect();
            rise(&x)
        };
        assert!((after(1_000.0) - 0.49).abs() < 0.01);
        assert!(after(1.0) < 0.003);
        assert_eq!((rise(&[]), rise(&[0.0; 100])), (0.0, 0.0));
    }

    /// Results of a run that has written nothing: no expectation holds, not even one of silence.
    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn nothing_is_true_of_a_run_without_results() {
        let out = std::env::temp_dir().join("ohfw-no-results");
        let sd = ScenarioDir {
            out: &out,
            name: "s",
        };
        let res = Results {
            sd: &sd,
            time: 10.0,
            sim_log: sd.own("sim.log"),
            console: String::new(),
            led_log: String::new(),
            midi_log: String::new(),
        };
        let all = "console x|!console x|sim x|!sim x|led 0 off @1s|midi-out f8|file f|file f 00\
                   |text f x|same f f|pixel f 0 0 000000|wav f 0|!wav f 1|wav f 0 0|wav-window f 0 0 1 0\
                   |wav-gap f 0 0 1 9|wav-from f 0 1 9|wav-to f 0 1 9|wav-same f 0 0 1 1 2|wav-most f 0 0 1 1|wav-rise f 0 0 1 0|wav-live f 0|wav-tail f 0 0|wav-lasts f 0\
                   |wav-hz f 0 440|noclip f 0|passes 0 9 9|unknown";
        for e in all.split('|') {
            assert!(!expect_ok(&split_args(e), &res), "{e}");
        }
        assert_eq!(wav_rms(&wav_bytes(1, &[])), None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn passes_are_held_to_a_limit_between_two_times() {
        let line = |t: u32, us: u32| {
            format!("ohfw: status t={t}ms preset=1 pass_gap_max_us=9999 pass_max_us={us} x=1\n")
        };
        let console = line(1000, 5000) + "other\n" + &line(1500, 900) + &line(2000, 1200);
        let ok = |a: &str, b: &str, us: &str| passes_ok(&console, (a, b), us);
        assert!(ok("1.2", "2", "1200"));
        assert!(!ok("1.2", "2", "1199"));
        assert!(!ok("1", "2", "2000"));
        // no line, a run that ends too early, and what is no number
        let nothing = [
            ("1.6", "1.9", "9999"),
            ("1.2", "2.1", "9999"),
            ("0", "two", "9999"),
            ("0", "2", "much"),
        ];
        assert!(nothing.iter().all(|(a, b, us)| !ok(a, b, us)));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn led_log_lookup() {
        let log = "0.1 0 0 0 0\n1.0 0 1.0 0 0\n1.5 0 0.0 0.0 0.0\n";
        assert_eq!(led_at(log, 0, 1.2), Some(true));
        assert_eq!(led_at(log, 0, 1.6), Some(false));
        assert_eq!(led_at(log, 1, 1.6), None);
        assert_eq!(split_args(r#" console "a b" x"#), ["console", "a b", "x"]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_text_is_missing_only_from_a_file_that_is_there() {
        let f = std::env::temp_dir().join(format!("ohfw-text-{}", std::process::id()));
        assert_eq!(has_text(&f, "tape"), None);
        std::fs::write(&f, "").unwrap();
        assert_eq!(has_text(&f, "tape"), None);
        std::fs::write(&f, b"\xffOH tape").unwrap();
        assert_eq!(
            ["tape", "hall"].map(|t| has_text(&f, t)),
            [Some(true), Some(false)]
        );
        std::fs::remove_file(&f).unwrap();
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn texts_are_found_in_their_order() {
        assert!(is_in_order("a b a c", &["a", "a", "c"]));
        assert!(!is_in_order("a b a c", &["a", "c", "a"]));
        assert!(!is_in_order("a b a c", &["a", "a", "a"]));
        assert!(!is_in_order("a", &[]));
    }
}
