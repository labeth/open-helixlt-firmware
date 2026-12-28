// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The count of starts that did not finish, and what follows from it (docs/failed-starts.md).
//!
//! A start is written down before anything else is done and struck out once it has finished, so what a
//! start finds is the number of starts before it that hung, stopped with an error or were cut short.
//! The record is kept twice: in two of the chip's backup registers and in local SRAM. The manual is not
//! clear about what a reset leaves of either, so each copy says itself whether it is whole, and a watchdog
//! reset without any copy counts as a failed start of its own.

/// Failed starts in a row after which update mode has its turn, and after which the normal start has it
/// again.
pub const LIMIT: u8 = 3;
/// How long the main loop has to run until a start has finished, ms.
pub const FINISHED_MS: u64 = 30_000;
/// How long update mode waits for a session after a failed start before the normal start is tried, ms.
pub const WAIT_MS: u64 = 60_000;

const MARK: u32 = 0x4F48_5300;
/// What the check word of the former contents is made with.
const FORMER: u32 = 0x5A3C_96E1;

/// The sixth word in local SRAM while the backup registers are accessed, and for as long as they are to be
/// left alone. The manual asks for the 32 kHz oscillator for their neighbours, the clock and the alarm timer
/// (UM10503 rev. 1.7, p. 1063, 1066), and says nothing about it for them: an access may hang.
pub const TRYING: u32 = 0x5452_5921;

/// Whether this start may access the backup registers: none has hung there, as far as it can be known. With
/// `sram` as it is found after a reset, by the watchdog or not.
// TRLC-LINKS: REQ-FW-382, REQ-FW-386
pub fn may_reach_registers(sram: &[u32; 6], is_watchdog: bool) -> bool {
    let has_copy = count(&[sram[0], sram[1]]).is_some();
    sram[5] != TRYING && (has_copy || !is_watchdog)
}

/// Whether the last start hung at its first access to the registers: that is no reason for update mode, as
/// this one leaves them alone.
// TRLC-LINKS: REQ-FW-382, REQ-FW-386
pub fn has_hung_at_registers(sram: &[u32; 6]) -> bool {
    sram[5] == TRYING && count(&[sram[0], sram[1]]).is_none()
}

/// What outlives a reset, as it is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The backup registers 62 and 63; none when they are left alone.
    pub registers: Option<[u32; 2]>,
    /// The copy in local SRAM, and what the registers held before, with its check word.
    pub sram: [u32; 5],
}

/// Why update mode has its turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// [`LIMIT`] starts in a row did not finish.
    Failed,
    /// The watchdog has reset the unit, and no record is left.
    Lost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Normal,
    /// Update mode on the short path.
    Rescue(Why),
}

// TRLC-LINKS: REQ-FW-382
fn record(count: u8) -> [u32; 2] {
    let w = MARK | u32::from(count);
    [w, !w]
}

/// The count in a whole record.
// TRLC-LINKS: REQ-FW-382
fn count(w: &[u32; 2]) -> Option<u8> {
    (w[0] & !0xFF == MARK && w[1] == !w[0]).then_some(w[0] as u8)
}

impl Kept {
    // TRLC-LINKS: REQ-FW-382
    fn copy(&self) -> [u32; 2] {
        [self.sram[0], self.sram[1]]
    }

    /// What the registers held before the first start of ours; zero, their value after a reset, when that
    /// is not known any more.
    // TRLC-LINKS: REQ-FW-384
    fn former(&self) -> [u32; 2] {
        if let Some(r) = self.registers.filter(|r| count(r).is_none()) {
            return r;
        }
        let [_, _, a, b, check] = self.sram;
        if a ^ b ^ FORMER == check {
            [a, b]
        } else {
            [0, 0]
        }
    }

    // TRLC-LINKS: REQ-FW-382, REQ-FW-384
    fn write(&mut self, count: u8, former: [u32; 2]) {
        let ([w, not_w], [a, b]) = (record(count), former);
        self.sram = [w, not_w, a, b, a ^ b ^ FORMER];
        self.put([w, not_w]);
    }

    // TRLC-LINKS: REQ-FW-384
    fn put(&mut self, words: [u32; 2]) {
        self.registers = self.registers.map(|_| words);
    }

    /// A start: which path it takes, with itself written down as not finished.
    // TRLC-LINKS: REQ-FW-382, REQ-FW-386
    // ENGMODEL-LINKS: EVT-FAILED-STARTS, TR-UPD-START-RESCUE
    pub fn begin(&mut self, is_watchdog: bool) -> Path {
        let former = self.former();
        let found = count(&self.copy()).or(self.registers.as_ref().and_then(count));
        let (before, why) = match found {
            Some(n) => (n % (2 * LIMIT), Why::Failed),
            None if is_watchdog => (LIMIT, Why::Lost),
            None => (0, Why::Failed),
        };
        self.write(before + 1, former);
        if before < LIMIT {
            Path::Normal
        } else {
            Path::Rescue(why)
        }
    }

    /// The start has finished: no failed ones are left, and the registers are as they were.
    // TRLC-LINKS: REQ-FW-382, REQ-FW-384
    pub fn finish(&mut self) {
        let former = self.former();
        self.write(0, former);
        self.put(former);
    }
}

/// What the running unit has to do about its start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    /// [`Kept::finish`].
    Finish,
    /// [`Kept::finish`], then a reset, for a normal start.
    Restart,
}

/// The clock of a start, asked in every pass of the loop that runs.
#[derive(Clone, Copy, Debug)]
pub struct Watch {
    is_rescue: bool,
    is_finished: bool,
}

impl Watch {
    // TRLC-LINKS: REQ-FW-382, REQ-FW-383
    pub fn new(path: Path) -> Self {
        Watch {
            is_rescue: path != Path::Normal,
            is_finished: false,
        }
    }

    /// `ms` since the loop began to run; whether an update session has begun.
    // TRLC-LINKS: REQ-FW-382, REQ-FW-383
    // ENGMODEL-LINKS: EVT-NO-SESSION, TR-UPD-RESCUE-BACK
    pub fn pass(&mut self, ms: u64, has_session: bool) -> Do {
        if self.is_finished {
            return Do::Nothing;
        }
        let next = match self.is_rescue {
            _ if has_session => Do::Finish,
            true if ms >= WAIT_MS => Do::Restart,
            false if ms >= FINISHED_MS => Do::Finish,
            _ => Do::Nothing,
        };
        self.is_finished = next != Do::Nothing;
        next
    }

    /// Whole seconds until the normal start is tried; none when no session has to come for that.
    // TRLC-LINKS: REQ-FW-383
    pub fn left(&self, ms: u64) -> Option<u64> {
        let is_waiting = self.is_rescue && !self.is_finished;
        is_waiting.then(|| WAIT_MS.saturating_sub(ms).div_ceil(1000))
    }
}
