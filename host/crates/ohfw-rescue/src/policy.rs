// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The write rules of docs/rescue-image.md §4: the update service's own rules, all switched on,
//! and the proof that the card is addressed as the map expects.
use helixlt_bsp::emmc_map::{PartitionHeader, MIN_SECTORS, PARTITIONS};

/// The rules of the update service in this image.
#[cfg(feature = "service")]
pub const RULES: ohfw_update::service::Policy = ohfw_update::service::Policy {
    keep_twin: true,
    prove_addressing: true,
    unlock: true,
    stay: true,
};

/// Different headers of records 2-15 that must stand at their sectors before the first write.
pub const PROOF_HEADERS: usize = 3;

/// Whether the map fits the card: it is large enough, and enough different valid headers of
/// records 2-15 are at their sectors. A card addressed in the wrong unit, or one that returns
/// the same sector for every address, does not pass. `header` reads the header of a record, `None`
/// where the sector cannot be read; it is asked for no more of them than are needed.
// TRLC-LINKS: REQ-FW-044
pub fn addressing_proven(
    card_sectors: u32,
    mut header: impl FnMut(u32) -> Option<PartitionHeader>,
) -> bool {
    let mut found = [None; PROOF_HEADERS];
    card_sectors >= MIN_SECTORS
        && PARTITIONS.iter().filter(|p| p.record >= 2).any(|p| {
            let h = header(u32::from(p.record)).filter(|h| h.is_valid(p));
            if h.is_some() && !found.contains(&h) {
                if let Some(free) = found.iter_mut().find(|f| f.is_none()) {
                    *free = h;
                }
            }
            found.iter().all(Option::is_some)
        })
}

/// The proof of the addressing, for as long as the card is as it was then: `T` is what its bring-up
/// said. A bring-up that failed, or another answer, ends it.
#[derive(Debug)]
pub struct Proof<T>(Option<T>);

impl<T> Default for Proof<T> {
    // TRLC-LINKS: REQ-FW-044
    fn default() -> Self {
        Self(None)
    }
}

impl<T: PartialEq> Proof<T> {
    /// Proven for `card`; `None` proves nothing.
    // TRLC-LINKS: REQ-FW-044
    pub fn of(card: Option<T>) -> Self {
        Self(card)
    }

    // TRLC-LINKS: REQ-FW-044
    pub fn holds(&self, card: Option<&T>) -> bool {
        card.is_some() && self.0.as_ref() == card
    }
}

/// Whether the exit sets the marker: not if record 0 is known to hold an image without our tag, which
/// does not know the marker.
// TRLC-LINKS: REQ-FW-040
pub fn marker_wanted(ours: Option<bool>) -> bool {
    ours != Some(false)
}

/// The time that failed reads of the card may take in one request, so that the answer comes before the
/// computer gives up (30 s). It is time, not a number of failures: a sector that cannot be read must
/// not keep the others from being read, or the repair of a host copy could never begin.
#[derive(Debug, Default)]
pub struct Failures {
    ms: u32,
    /// Time beyond [`Self::LIMIT_MS`].
    more: u32,
}

impl Failures {
    /// Tries of one read.
    pub const TRIES: usize = 3;
    const LIMIT_MS: u32 = 4_000;
    /// What the proof of the addressing gets, whatever was lost before it: a sector that does not
    /// answer takes up to 2 s, and three of them must not end it.
    const PROOF_MS: u32 = 6_000;

    /// Whether another try may begin.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    pub fn may_try(&self) -> bool {
        self.ms < Self::LIMIT_MS + self.more
    }

    /// A read failed after `ms`.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    pub fn add(&mut self, ms: u32) {
        self.ms = self.ms.saturating_add(ms);
    }

    // TRLC-LINKS: REQ-FW-044
    pub const fn of_the_proof() -> Self {
        Self {
            ms: 0,
            more: Self::PROOF_MS - Self::LIMIT_MS,
        }
    }
}

/// Whether a feed is inside the watchdog's window: an earlier one resets the chip. `count` is read
/// before the feed and only goes down.
// TRLC-LINKS: REQ-FW-045
pub fn may_feed(count: u32, window: u32) -> bool {
    count <= window
}

/// Longest time between two feeds of the watchdog, in its counts of 3 MHz: a transfer of the card with
/// its recovery takes up to 2 s, and half as much again is kept free.
const WATCHDOG_COUNTS: u32 = 9_000_000;

/// Whether a watchdog that counts `time` and may be fed below `window` leaves time for every access to
/// the card. One whose time was protected before this image started may not: then nothing is written.
// TRLC-LINKS: REQ-FW-044, REQ-FW-045
pub fn watchdog_is_long(time: u32, window: u32) -> bool {
    time.min(window) >= WATCHDOG_COUNTS
}

/// A store for the tests of this crate.
#[cfg(test)]
pub(crate) mod testing {
    use ohfw_update::store::{CopyState, PartStore, Partition, StoreError};

    /// Host copies in given states.
    pub struct Hosts {
        pub copies: [CopyState; 2],
        pub ours: bool,
        pub proven: bool,
    }

    impl Hosts {
        pub fn unreadable() -> Self {
            Self {
                copies: [CopyState::Unreadable; 2],
                ours: false,
                proven: true,
            }
        }
    }

    impl PartStore for Hosts {
        fn partition(&self, record: u32) -> Option<Partition> {
            (record < 16).then_some(Partition {
                record,
                header_lba: 0,
                capacity: 1,
            })
        }
        fn header(&mut self, _: u32) -> Result<[u8; 16], StoreError> {
            Err(StoreError::Read)
        }
        fn copy_state(&mut self, record: u32) -> CopyState {
            self.copies[record as usize]
        }
        fn keeps_twin(&mut self, record: u32) -> bool {
            assert_eq!((record, self.copies[0]), (0, CopyState::Valid));
            self.ours
        }
        fn addressing_proven(&mut self) -> bool {
            self.proven
        }
        fn open(&mut self, _: u32) -> Result<(), StoreError> {
            Ok(())
        }
        fn write(&mut self, _: u32, _: u64, _: &[u8]) -> Result<(), StoreError> {
            Ok(())
        }
        fn read(&mut self, _: u32, _: u64, _: &mut [u8]) -> Result<(), StoreError> {
            Err(StoreError::Read)
        }
        fn commit_header(&mut self, _: u32, _: &[u8; 16]) -> Result<(), StoreError> {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Hosts;
    use super::*;
    use helixlt_bsp::emmc_map::{HEADER_MAGIC, SECTOR};
    use ohfw_update::service::{refusal, Service};
    use ohfw_update::store::CopyState;
    use CopyState::{Invalid, Unreadable, Valid};

    /// The refusals of records 0 and 1.
    fn refusals(copies: [CopyState; 2], ours: bool, unlocked: bool) -> [u32; 2] {
        let mut s = Service::with_policy(RULES);
        if unlocked {
            s.unlock();
            s.new_session();
        }
        let mut hosts = Hosts {
            copies,
            ours,
            proven: true,
        };
        [0, 1].map(|r| s.refusal(&mut hosts, r))
    }

    /// Every row of the table of docs/rescue-image.md §4, with and without the unlock.
    // TRLC-LINKS: REQ-FW-043
    #[test]
    fn table() {
        use refusal::{KEPT, NONE, TWIN, UNREADABLE};
        let rows = [
            ([Valid, Valid], true, [NONE, KEPT]),
            ([Valid, Valid], false, [NONE, NONE]),
            ([Valid, Invalid], true, [TWIN, NONE]),
            ([Valid, Invalid], false, [TWIN, NONE]),
            ([Valid, Unreadable], true, [TWIN, NONE]),
            ([Valid, Unreadable], false, [TWIN, NONE]),
            ([Invalid, Valid], false, [NONE, TWIN]),
            ([Invalid, Invalid], false, [NONE, NONE]),
            ([Invalid, Unreadable], false, [NONE, TWIN]),
            ([Unreadable, Valid], false, [NONE, TWIN]),
            ([Unreadable, Invalid], false, [TWIN, NONE]),
        ];
        for (copies, ours, want) in rows {
            for unlocked in [false, true] {
                let got = refusals(copies, ours, unlocked);
                assert_eq!(got, want, "{copies:?} {ours} {unlocked}");
            }
        }
        let none = [Unreadable, Unreadable];
        assert_eq!(refusals(none, false, false), [UNREADABLE; 2]);
        let unlocked = refusals(none, false, true);
        assert_eq!(unlocked[0], NONE);
        assert_ne!(unlocked[1], NONE, "record 0 only");
    }

    /// The unlock lasts until the next session ends and never replaces the proof of addressing.
    // TRLC-LINKS: REQ-FW-043, REQ-FW-044
    #[test]
    fn limits_of_the_unlock() {
        let mut s = Service::with_policy(RULES);
        let mut h = Hosts {
            proven: false,
            ..Hosts::unreadable()
        };
        s.unlock();
        for r in 0..16 {
            assert_eq!(s.refusal(&mut h, r), refusal::ADDRESSING);
        }
        h.proven = true;
        assert_eq!(s.refusal(&mut h, 0), refusal::UNREADABLE, "no session yet");
        s.new_session();
        assert_eq!(s.refusal(&mut h, 0), refusal::NONE);
        s.end_session();
        assert_eq!(s.refusal(&mut h, 0), refusal::UNREADABLE);
    }

    fn header(crc32: u32) -> Option<PartitionHeader> {
        Some(PartitionHeader {
            magic: HEADER_MAGIC,
            version: 1,
            crc32,
            size: 512,
        })
    }

    // TRLC-LINKS: REQ-FW-044
    #[test]
    fn a_proof_ends_with_the_bring_up() {
        let p = Proof::of(Some(7));
        assert!(p.holds(Some(&7)));
        assert!(!p.holds(None), "the card is not up");
        assert!(!p.holds(Some(&8)), "another card or addressing");
        assert!(!Proof::of(None).holds(None::<&u32>));
        assert!(!Proof::default().holds(Some(&7)));
    }

    // TRLC-LINKS: REQ-FW-040, REQ-FW-044, REQ-FW-045
    #[test]
    fn marker_and_watchdog() {
        assert!(marker_wanted(None), "not known");
        assert!(marker_wanted(Some(true)));
        assert!(!marker_wanted(Some(false)));
        assert!(watchdog_is_long(12_000_000, 0xFF_FFFF), "our own 4 s");
        assert!(!watchdog_is_long(3_000_000, 0xFF_FFFF));
        assert!(!watchdog_is_long(12_000_000, 3_000_000));
        assert!(may_feed(5, 5) && !may_feed(6, 5));
    }

    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    #[test]
    fn failures_are_limited_by_their_time() {
        let mut f = Failures::default();
        (0..100).for_each(|_| f.add(0));
        assert!(f.may_try(), "bad sectors that answer at once");
        f.add(2_000);
        assert!(f.may_try());
        f.add(2_000);
        assert!(!f.may_try(), "a card that does not answer");
        let mut p = Failures::of_the_proof();
        for _ in 0..3 {
            assert!(p.may_try(), "three sectors that do not answer");
            p.add(2_000);
        }
        assert!(!p.may_try());
    }

    // TRLC-LINKS: REQ-FW-044
    #[test]
    fn addressing_proof() {
        let ask = |sectors: u32, h: &[Option<PartitionHeader>; 16]| {
            let mut asked = Vec::new();
            let ok = addressing_proven(sectors, |r| {
                asked.push(r);
                h[r as usize]
            });
            (ok, asked)
        };
        let proven = |h: &[_; 16]| ask(MIN_SECTORS, h).0;
        let mut h = [None; 16];
        for (n, crc) in [(0, 10), (1, 11), (2, 1), (3, 2)] {
            h[n] = header(crc);
        }
        assert!(!proven(&h), "records 0 and 1 do not count");
        h[4] = header(2);
        assert!(!proven(&h), "a repeated header does not count");
        h[5] = header(3);
        assert!(proven(&h));
        assert!(!ask(MIN_SECTORS - 1, &h).0, "card too small");
        h[5] = header(3).map(|h| PartitionHeader { size: 0, ..h });
        assert!(!proven(&h), "an invalid header does not count");
    }

    /// Every record is held against its own partition, not the one of its number on the card: an image
    /// that fills its partition is valid there and in no smaller one.
    // TRLC-LINKS: REQ-FW-044
    #[test]
    fn each_header_is_held_against_its_own_partition() {
        for p in PARTITIONS.iter().filter(|p| p.record >= 2) {
            let full = |crc| {
                let size = p.capacity * SECTOR as u32;
                header(crc).map(|h| PartitionHeader { size, ..h })
            };
            let others: Vec<_> = PARTITIONS
                .iter()
                .filter(|q| q.record >= 2 && q.record != p.record)
                .take(2)
                .map(|q| u32::from(q.record))
                .collect();
            let mut asked = 0;
            assert!(addressing_proven(MIN_SECTORS, |r| {
                asked += 1;
                if r == u32::from(p.record) {
                    full(9)
                } else {
                    header(r).filter(|_| others.contains(&r))
                }
            }));
            assert!(asked <= 14, "record {}", p.record);
        }
    }

    // TRLC-LINKS: REQ-FW-044
    #[test]
    fn the_proof_asks_for_no_more_than_it_needs() {
        let mut asked = 0;
        assert!(addressing_proven(MIN_SECTORS, |r| {
            asked += 1;
            header(r).filter(|_| asked > 2)
        }));
        assert_eq!(asked, 2 + PROOF_HEADERS);
    }
}
