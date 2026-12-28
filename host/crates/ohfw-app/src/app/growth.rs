// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Finds a sound that grows by itself, such as a delay whose repeats become louder. Every chord moves its
//! level by more than that, so the loudest moments of whole sections are compared, and what its input
//! gained is taken off. A loop that levels off grows too, but by less and less; one that is out of control
//! goes on. The rule and its measurements are docs/host-ui.md §9.
use crate::preset::At;
use alloc::collections::{BTreeMap, VecDeque};

/// Readings in a section of 2 s; one comes every half second.
const READINGS: usize = 4;
/// Steps from one section to the next that all have to count.
const STEPS: usize = 8;
/// What the rule looks at: the sections on both sides of each step.
const ALL: usize = READINGS * (STEPS + 1);
/// The least step that counts, in dB.
const STEP: f32 = 0.5;
/// In a section below this level, in dB over full scale, a step does not count.
const LOUD: f32 = 18.0;
/// The later steps make at least this share of the earlier ones, or the sound levels off.
const GOES_ON: f32 = 0.9;
/// Silence, and what is no number, count as these levels.
const LEVELS: [f32; 2] = [-200.0, 400.0];

/// The last levels of a sound, in dB over full scale: what goes in, and what comes out.
#[derive(Clone, Debug, Default)]
pub struct Growth(VecDeque<[f32; 2]>);

impl Growth {
    /// The next reading; whether the sound grows by itself. Each reading ends a section, so sections that
    /// begin with any of the four readings are looked at.
    // TRLC-LINKS: REQ-FW-499
    pub fn add(&mut self, levels: [f32; 2]) -> bool {
        if self.0.len() == ALL {
            self.0.pop_front();
        }
        let [least, most] = LEVELS;
        self.0.push_back(levels.map(|l| l.max(least).min(most)));
        self.0.len() == ALL && goes_on(self.0.make_contiguous())
    }
}

/// The levels of all sounds that are watched.
#[derive(Clone, Debug, Default)]
pub struct Watch(BTreeMap<At, Growth>);

impl Watch {
    /// The next levels of the sounds; the first one that grows by itself. A sound that is not among them
    /// begins anew when it comes again.
    // TRLC-LINKS: REQ-FW-499
    pub fn add(&mut self, sounds: &[(At, [f32; 2])]) -> Option<At> {
        self.0.retain(|at, _| sounds.iter().any(|s| s.0 == *at));
        let mut grows = None;
        for (at, levels) in sounds {
            if self.0.entry(*at).or_default().add(*levels) {
                grows = grows.or(Some(*at));
            }
        }
        grows
    }
}

// TRLC-LINKS: REQ-FW-499
fn goes_on(levels: &[[f32; 2]]) -> bool {
    let mut tops = levels.chunks(READINGS).map(top);
    let mut before = tops.next().unwrap_or_default();
    let mut halves = [0.0; 2];
    for (n, now) in tops.enumerate() {
        let step = now[1] - before[1] - (now[0] - before[0]).max(0.0);
        if step < STEP || now[1] <= LOUD {
            return false;
        }
        halves[n * 2 / STEPS] += step;
        before = now;
    }
    halves[1] >= GOES_ON * halves[0]
}

/// The loudest reading of a section, in and out.
// TRLC-LINKS: REQ-FW-499
fn top(section: &[[f32; 2]]) -> [f32; 2] {
    let louder = |a: [f32; 2], b: &[f32; 2]| [a[0].max(b[0]), a[1].max(b[1])];
    section.iter().fold([LEVELS[0]; 2], louder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const MEASURED: &str = include_str!("tests/growth.txt");

    /// The first reading of `levels` at which the sound grows, of those that end a section when the
    /// sections begin with reading `from`.
    // TRLC-LINKS: REQ-FW-499
    fn found(levels: impl IntoIterator<Item = [f32; 2]>, from: Option<usize>) -> Option<usize> {
        let mut g = Growth::default();
        let grown = levels.into_iter().map(|l| g.add(l));
        let all: Vec<bool> = grown.collect();
        let ends = |n: usize| from.is_none_or(|f| n % READINGS == f % READINGS);
        (1..=all.len()).find(|n| all[n - 1] && ends(*n))
    }

    #[test]
    // TRLC-LINKS: REQ-FW-499
    fn measured_sounds_get_their_verdict() {
        let mut stops = 0;
        for sound in MEASURED.split("\n= ").skip(1) {
            let mut lines = sound.lines();
            let (name, verdict) = lines.next().unwrap().split_once(' ').unwrap();
            let level = |l: &str| l.trim().parse::<f32>().unwrap();
            let levels: Vec<[f32; 2]> = lines
                .map(|l| l.split_once(',').unwrap())
                .map(|(i, o)| [level(i), level(o)])
                .collect();
            assert!(levels.len() >= ALL, "{name} is too short");
            let want = verdict.parse().ok();
            assert_eq!(found(levels.iter().copied(), Some(0)), want, "{name}");
            stops += want.is_some() as u32;
        }
        assert_eq!(stops, 25);
    }

    /// Twenty sections with these levels, by the number of the section.
    // TRLC-LINKS: REQ-FW-499
    fn at(level: fn(f32) -> [f32; 2]) -> impl Iterator<Item = [f32; 2]> {
        (0..20 * READINGS).map(move |n| level((n / READINGS) as f32))
    }

    #[test]
    // TRLC-LINKS: REQ-FW-499
    fn growth_is_found_after_eighteen_seconds() {
        let grows: [fn(f32) -> [f32; 2]; 3] = [
            |s| [0.0, 20.0 + s],
            |s| [0.0, 20.0 + 0.5 * s],
            |s| [-s, 20.0 + s],
        ];
        assert_eq!(grows.map(|g| found(at(g), None)), [Some(36); 3]);
        let does_not: [fn(f32) -> [f32; 2]; 3] = [
            |s| [0.0, 20.0 + 0.49 * s],
            |s| [s, 20.0 + s],
            |s| [-s, 20.0],
        ];
        assert_eq!(does_not.map(|g| found(at(g), None)), [None; 3]);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-499
    fn what_was_before_the_growth_does_not_count() {
        // it stays at 20 dB for nine readings: the second section ends with the tenth
        let late = [[0.0, 20.0]; 5].into_iter().chain(at(|s| [0.0, 20.0 + s]));
        assert_eq!(found(late, None), Some(38));
        // 19 dB in reading 45 are the first above 18: the second section ends with it
        assert_eq!(found(at(|s| [0.0, 8.0 + s]), None), Some(45 + 4 * 7));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-499
    fn a_sound_that_levels_off_is_not_found() {
        let steps = |later: f32| {
            let level = move |s: usize| 20.0 + s.min(4) as f32 + later * s.saturating_sub(4) as f32;
            (0..ALL).map(move |n| [0.0, level(n / READINGS)])
        };
        assert_eq!(found(steps(0.91), None), Some(36));
        assert_eq!(found(steps(0.89), None), None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-499
    fn silence_and_what_is_no_number_do_not_grow() {
        for odd in [f32::NEG_INFINITY, f32::INFINITY, f32::NAN] {
            assert_eq!(found([[odd; 2]; 80], None), None);
            assert_eq!(found([[0.0, odd]; 80], None), None);
        }
    }
}
