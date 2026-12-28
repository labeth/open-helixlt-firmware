// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! How long the unit waits for a memory that does not answer. The driver ends each access after a time of its
//! own, half a second or more. A pass of the main loop has several accesses, so without this a dead memory would
//! hold the player's controls for ever, and the watchdog would reset the unit again and again.
use core::cell::Cell;

/// An access that fails after so long has not been refused: there was no answer. Assumed: between the longest
/// refusal, some milliseconds, and the shortest limit of the driver.
const NO_ANSWER_US: u32 = 200_000;
/// The controller reports a block that never came after 2^24 cycles of the card's clock, 0.33 s at 51 MHz.
/// Assumed: between that and the shortest limit of the driver, after which the memory is taken for dead.
const MISSED_BLOCK_US: u32 = 400_000;
/// Then nothing is asked for so long, and the controls work meanwhile.
const REST_US: u32 = 5_000_000;

/// What to do after an access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// A fault that passes is gone at the second attempt.
    Again,
    GiveUp,
}

/// The times are those of a counter of microseconds that begins again at 0 after 2^32.
#[derive(Clone, Copy, Debug, Default)]
pub struct Patience {
    /// When the memory was taken for dead.
    gave_up: Option<u32>,
    /// When a block did not come and the access was made again.
    missed: Option<u32>,
}

impl Patience {
    /// Whether the memory may be asked at `now`.
    // TRLC-LINKS: REQ-FW-493
    pub fn may_ask(&mut self, now: u32) -> bool {
        for t in [&mut self.gave_up, &mut self.missed] {
            *t = t.filter(|t| now.wrapping_sub(*t) < REST_US);
        }
        self.gave_up.is_none()
    }

    /// An access that began at `begun` has failed at `now`. One block that did not come is asked for again;
    /// when a second one does not come within 5 s, the memory is taken for dead.
    // TRLC-LINKS: REQ-FW-493
    pub fn failed(&mut self, begun: u32, now: u32) -> Next {
        let took = now.wrapping_sub(begun);
        if took < NO_ANSWER_US {
            return Next::Again;
        }
        if took < MISSED_BLOCK_US && self.missed.is_none() {
            self.missed = Some(now);
            return Next::Again;
        }
        self.gave_up = Some(now);
        Next::GiveUp
    }
}

/// Make the access `f`, and once more when it may pass; `now` reads the counter. The second attempt is the same
/// access: the memory may have carried out the first one. The error is that of the first attempt, with what was
/// done about it, or of the second.
// TRLC-LINKS: REQ-FW-493
pub fn access<E>(
    patience: &Cell<Patience>,
    now: impl Fn() -> u32,
    mut f: impl FnMut() -> Result<(), E>,
) -> Result<(), (E, Next)> {
    let mut go = || {
        let begun = now();
        f().map_err(|e| {
            let mut p = patience.get();
            let next = p.failed(begun, now());
            patience.set(p);
            (e, next)
        })
    };
    match go() {
        Err((_, Next::Again)) => go(),
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{slots::Store, BlockDev, Error, RamDev};

    #[test]
    // TRLC-LINKS: REQ-FW-493
    fn after_an_access_without_an_answer_there_is_a_rest() {
        // also while the counter begins again
        for begun in [0, 7_000_000, u32::MAX - 100_000, u32::MAX - 600_000] {
            let mut p = Patience::default();
            assert!(p.may_ask(begun));
            let gave_up = begun.wrapping_add(500_000);
            assert_eq!(p.failed(begun, gave_up), Next::GiveUp);
            let asks = [0, 1, 4_999_999, 5_000_000].map(|us| p.may_ask(gave_up.wrapping_add(us)));
            assert_eq!(asks, [false, false, false, true], "{begun}");
            // and the rest is over for good, whatever the counter says later
            assert!(p.may_ask(gave_up.wrapping_add(1)));
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-493
    fn an_access_that_is_refused_is_tried_again() {
        let mut p = Patience::default();
        assert_eq!(p.failed(10, 200_009), Next::Again);
        assert!(p.may_ask(200_010));
        assert_eq!(p.missed, None);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-493
    fn one_block_that_does_not_come_is_asked_for_again() {
        for took in [NO_ANSWER_US, 329_000, 399_999] {
            let mut p = Patience::default();
            assert_eq!(p.failed(0, took), Next::Again);
            assert!(p.may_ask(took));
            let second = 2 * took;
            assert_eq!(p.failed(took, second), Next::GiveUp);
            assert!(!p.may_ask(second));
            let later = second + REST_US;
            assert!(p.may_ask(later));
            assert_eq!(p.failed(later, later + took), Next::Again);
        }
        let mut p = Patience::default();
        assert_eq!(p.failed(0, MISSED_BLOCK_US), Next::GiveUp);
    }

    /// The longest time that failures may take in one pass of the main loop or one step of the start: a block
    /// that does not come, and then an access that ends at the driver's last limits, 1.5 s and 0.5 s
    /// (`limit::OP` and `limit::ABORT` in `lpc43xx-hal`). The watchdog waits 4 s in a pass, 5.5 s in a step.
    const LONGEST_US: u32 = MISSED_BLOCK_US + 2_000_000;

    #[test]
    // TRLC-LINKS: REQ-FW-493
    fn a_dead_memory_holds_little_of_the_time() {
        // no answer, at the driver's shortest and its last limits; and no block of any read
        for (takes, longest, share) in [
            (500_000, 500_000, 10),
            (2_000_000, 2_000_000, 34),
            (329_000, 658_000, 13),
        ] {
            let (held, one) = a_minute(&[takes]);
            assert_eq!(one, longest);
            assert!(held <= 600_000 * share, "{takes}: {held}");
        }
        // each access has its answer at the second attempt; and the worst that can come after a missed block
        assert!(a_minute(&[329_000, 0]).1 <= 658_000);
        assert!(a_minute(&[399_999, 2_000_000]).1 < LONGEST_US);
    }

    /// A minute of passes with 20 accesses each. The attempts take `takes` in turn and fail, those of 0 succeed.
    /// The time that failures took, and the most in one pass.
    fn a_minute(takes: &[u32]) -> (u32, u32) {
        let (p, now) = (Cell::default(), Cell::new(0u32));
        let mut turn = takes.iter().cycle();
        let mut attempt = || {
            let t = *turn.next().unwrap();
            now.set(now.get().wrapping_add(t));
            if t == 0 {
                Ok(())
            } else {
                Err(())
            }
        };
        let mut pass = || {
            let begun = now.get();
            for _ in 0..20 {
                let mut q: Patience = p.get();
                let may_ask = q.may_ask(now.get());
                p.set(q);
                let _ = may_ask.then(|| access(&p, || now.get(), &mut attempt));
            }
            let took = now.get().wrapping_sub(begun);
            now.set(now.get().wrapping_add(1_000));
            (now.get() < 60_000_000).then_some(took)
        };
        let took: alloc::vec::Vec<u32> = core::iter::from_fn(&mut pass).collect();
        (took.iter().sum(), took.into_iter().max().unwrap())
    }

    /// What the memory has done of a write whose first attempt failed.
    #[derive(Clone, Copy, PartialEq)]
    enum First {
        Nothing,
        Half,
        All,
    }

    /// Every write is made twice, as [`access`] does; the power goes after `left` more attempts.
    struct Twice {
        dev: RamDev,
        first: First,
        left: u32,
        /// Where the attempts went and what they wrote.
        log: alloc::vec::Vec<(u32, alloc::vec::Vec<u8>)>,
    }

    impl BlockDev for Twice {
        // TRLC-LINKS: REQ-FW-493
        fn sectors(&self) -> u32 {
            self.dev.sectors()
        }
        // TRLC-LINKS: REQ-FW-493
        fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error> {
            self.dev.read(lba, buf)
        }
        // TRLC-LINKS: REQ-FW-493
        fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error> {
            let mut is_first = true;
            let attempt = || {
                self.left = self.left.checked_sub(1).ok_or(Error::Io)?;
                self.log.push((lba, buf.to_vec()));
                if !core::mem::take(&mut is_first) {
                    return self.dev.write(lba, buf);
                }
                let mut now = alloc::vec![0; buf.len()];
                self.dev.read(lba, &mut now)?;
                let n = match self.first {
                    First::Nothing => 0,
                    First::Half => buf.len() / 2,
                    First::All => buf.len(),
                };
                now[..n].copy_from_slice(&buf[..n]);
                self.dev.write(lba, &now)?;
                Err(Error::Io)
            };
            access(&Cell::default(), || 0, attempt).map_err(|(e, _)| e)
        }
    }

    /// The memory may have carried out all of the first attempt, half of it or nothing. Whenever the power goes,
    /// also between the two, the slot holds the old or the new file whole.
    #[test]
    // TRLC-LINKS: REQ-FW-493, REQ-FW-080
    fn a_write_made_twice_leaves_the_old_or_the_new_file() {
        let mut old = Store::format(RamDev::new(4096, 0)).unwrap();
        old.write(3, &OLD).unwrap();
        let start = old.into_dev();
        for first in [First::Nothing, First::Half, First::All] {
            let is_new = after_each_cut(&start, first);
            assert!(is_new.len() > 2 && !is_new[0] && is_new.ends_with(&[true]));
        }
    }

    /// Whether the slot holds the new file, for a cut after each number of attempts until the write is through.
    fn after_each_cut(start: &RamDev, first: First) -> alloc::vec::Vec<bool> {
        let mut is_new = alloc::vec::Vec::new();
        for cut in 0.. {
            let (is_done, found) = written(start, first, cut);
            assert!(found == OLD || found == NEW, "cut after {cut} attempts");
            is_new.push(found == NEW);
            if is_done {
                break;
            }
        }
        is_new
    }

    const OLD: [u8; 700] = [1; 700];
    const NEW: [u8; 900] = [2; 900];

    /// Write the new file and cut the power after `cut` attempts: whether it was through before, and what the
    /// slot holds at the next start.
    fn written(start: &RamDev, first: First, cut: u32) -> (bool, alloc::vec::Vec<u8>) {
        let mut s = Store::open(Twice {
            dev: start.clone(),
            first,
            left: cut,
            log: Default::default(),
        })
        .unwrap();
        let is_done = s.write(3, &NEW).is_ok();
        let t = s.into_dev();
        for two in t.log.chunks_exact(2) {
            assert!(two[0] == two[1], "the same data at the same place");
        }
        (
            is_done,
            Store::open(t.dev).unwrap().read(3).unwrap().unwrap(),
        )
    }
}
