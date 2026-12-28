// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! When the frames of a recording were transmitted. A DSP in reset transmits nothing, and the file does not show
//! it: a recording can end before the run does, or have a pause in it. Only the simulator knows the times.

/// Frames per second of every recording.
const RATE: f64 = 48_000.0;

/// Frames that follow each other without a pause: when the first one was transmitted, in seconds, and how many
/// there are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub from: f64,
    pub frames: usize,
}

/// The pieces of the recording `file`, as the simulator's own output has them: `FILE: frames from S s: N`.
// TRLC-LINKS: REQ-FW-024
pub fn pieces(sim_log: &str, file: &str) -> Vec<Piece> {
    let piece = |l: &str| {
        let l = l.strip_prefix(file)?.strip_prefix(": frames from ")?;
        let (from, frames) = l.split_once(" s: ")?;
        Some(Piece {
            from: from.parse().ok()?,
            frames: frames.parse().ok()?,
        })
    };
    sim_log.lines().filter_map(piece).collect()
}

/// When the frame `n` of a recording was transmitted, in seconds; not a number when nobody said so.
// TRLC-LINKS: REQ-FW-497
pub fn time_of(pieces: &[Piece], mut n: usize) -> f64 {
    for p in pieces {
        if n < p.frames {
            return p.from + n as f64 / RATE;
        }
        n -= p.frames;
    }
    f64::NAN
}

/// A channel of a recording in the time of the run, from its first frame to the end of the run. The converters get
/// no sound while the DSP transmits nothing: zeros stand there.
pub struct Timeline {
    start: f64,
    x: Vec<f64>,
    /// The places in `x` that have frames, as (first, end).
    heard: Vec<(usize, usize)>,
}

impl Timeline {
    /// The channel `x` of a recording with these pieces, in a run that ended at `end`; None when the times of its
    /// frames are not known.
    // TRLC-LINKS: REQ-FW-024
    pub fn new(x: &[f64], pieces: &[Piece], end: f64) -> Option<Self> {
        let start = pieces.first()?.from;
        let place = |time: f64| ((time - start) * RATE).round() as usize;
        let ends = |p: &Piece| (place(p.from), place(p.from) + p.frames);
        let heard: Vec<_> = pieces.iter().map(ends).collect();
        let frames: usize = pieces.iter().map(|p| p.frames).sum();
        let is_in_order = heard.windows(2).all(|w| w[0].1 <= w[1].0);
        if frames != x.len() || !is_in_order || !end.is_finite() {
            return None;
        }
        let mut all = vec![0.0; place(end).max(heard.last()?.1)];
        let mut rest = x;
        for (from, to) in &heard {
            let (piece, after) = rest.split_at(to - from);
            all[*from..*to].copy_from_slice(piece);
            rest = after;
        }
        Some(Timeline {
            start,
            x: all,
            heard,
        })
    }

    /// When the first frame was transmitted, in seconds.
    // TRLC-LINKS: REQ-FW-497
    pub fn start(&self) -> f64 {
        self.start
    }

    /// The part between two times of the run, in seconds, with or without frames in it; None when the run or the
    /// recording does not have all of it.
    // TRLC-LINKS: REQ-FW-024
    pub fn part(&self, (from, to): (f64, f64)) -> Option<&[f64]> {
        let (from, to) = self.places((from, to))?;
        self.x.get(from..to).filter(|x| !x.is_empty())
    }

    /// The same, but only a part in which the DSP transmitted.
    // TRLC-LINKS: REQ-FW-024
    pub fn sounding(&self, time: (f64, f64)) -> Option<&[f64]> {
        let (from, to) = self.places(time)?;
        let is_heard = self.heard.iter().any(|h| h.0 < to && from < h.1);
        self.part(time).filter(|_| is_heard)
    }

    /// The last second of the run, or all of a shorter recording.
    // TRLC-LINKS: REQ-FW-024
    pub fn last_second(&self) -> &[f64] {
        &self.x[self.x.len().saturating_sub(RATE as usize)..]
    }

    // TRLC-LINKS: REQ-FW-024
    fn places(&self, (from, to): (f64, f64)) -> Option<(usize, usize)> {
        let at = |t: f64| {
            let k = ((t - self.start) * RATE).round();
            (k >= 0.0).then_some(k as usize)
        };
        Some((at(from)?, at(to)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "/o/a.wav: dsp2 DAI18, 8 channels, 72000 frames\n\
                       /o/a.wav: frames from 1.250000 s: 48000\n\
                       /o/a.wav: frames from 3.000000 s: 24000\n\
                       /o/b.wav: frames from 1.000000 s: 7\n";

    /// The recording `a.wav` of the log: each sample is its own number, from 1 on. The run ends at 4 s.
    // TRLC-LINKS: REQ-FW-024
    fn counted() -> Timeline {
        let x: Vec<f64> = (1..=72_000).map(f64::from).collect();
        Timeline::new(&x, &pieces(LOG, "/o/a.wav"), 4.0).unwrap()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn the_pieces_of_a_recording_are_read_from_the_log() {
        let piece = |from, frames| Piece { from, frames };
        let of_a = pieces(LOG, "/o/a.wav");
        assert_eq!(of_a, [piece(1.25, 48_000), piece(3.0, 24_000)]);
        assert_eq!(pieces(LOG, "/o/b.wav"), [piece(1.0, 7)]);
        assert_eq!(pieces(LOG, "a.wav"), []);
        let times = [0, 48_000, 60_000].map(|n| time_of(&of_a, n));
        assert_eq!(times, [1.25, 3.0, 3.25]);
        assert!(time_of(&of_a, 72_000).is_nan() && time_of(&[], 0).is_nan());
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_part_has_the_times_of_the_run() {
        let t = counted();
        let ends = |from, to| t.part((from, to)).map(|w| (w[0], w[w.len() - 1]));
        assert_eq!(ends(1.25, 2.25), Some((1.0, 48_000.0)));
        assert_eq!(ends(3.0, 3.5), Some((48_001.0, 72_000.0)));
        assert_eq!(ends(2.0, 3.25), Some((36_001.0, 60_000.0)));
        let wrong = [(1.2, 2.0), (3.0, 4.1), (2.0, 2.0), (3.0, 2.0)];
        assert_eq!(wrong.map(|(from, to)| ends(from, to)), [None; 4]);
        assert!(t.part((f64::NAN, 2.0)).is_none() && t.part((2.0, f64::NAN)).is_none());
        assert_eq!(t.start(), 1.25);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn nothing_is_heard_while_the_dsp_is_in_reset() {
        let t = counted();
        let is_silent = |time| t.part(time).unwrap().iter().all(|v| *v == 0.0);
        assert!(is_silent((2.25, 3.0)) && is_silent((3.5, 4.0)));
        let pauses = [(2.25, 3.0), (3.5, 4.0)];
        assert!(pauses.iter().all(|p| t.sounding(*p).is_none()));
        assert!(t.sounding((2.0, 4.0)).is_some());
        let last = t.last_second();
        assert_eq!((last.len(), last[0], last[47_999]), (48_000, 48_001.0, 0.0));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-024
    fn a_recording_without_its_times_shows_nothing() {
        let is_known = |frames: usize, log: &str, end: f64| {
            Timeline::new(&vec![0.5; frames], &pieces(log, "/o/a.wav"), end).is_some()
        };
        assert!(is_known(72_000, LOG, 4.0));
        assert!(!is_known(72_000, "", 4.0));
        assert!(!is_known(71_999, LOG, 4.0));
        assert!(!is_known(72_000, LOG, f64::NAN));
        let back = "/o/a.wav: frames from 2.0 s: 48000\n/o/a.wav: frames from 1.0 s: 24000\n";
        assert!(!is_known(72_000, back, 4.0));
    }
}
