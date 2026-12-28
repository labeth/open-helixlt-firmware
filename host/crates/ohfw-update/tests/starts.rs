//! The rule for failed starts on a model of the chip and of images that are broken in one place, with
//! every choice of what a reset loses: no unit may stay without a way in, and none may end up without a
//! normal start.
use ohfw_update::starts::{
    has_hung_at_registers, may_reach_registers, Do, Kept, Path, Watch, Why, FINISHED_MS, LIMIT,
    TRYING, WAIT_MS,
};

/// What a reset by the watchdog clears; the manual contradicts itself on the first two and is silent on
/// the third.
#[derive(Clone, Copy, Debug, Default)]
struct Loses {
    flag: bool,
    registers: bool,
    sram: bool,
}

/// Where an image is broken.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Broken {
    Nowhere,
    /// In what only the normal start does.
    Normal,
    /// The main loop hangs after so many ms.
    Loop(u64),
    /// In what only the short path does.
    Rescue,
    /// An access to the backup registers never ends.
    Registers,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    /// The main loop runs and goes on running.
    Plays,
    /// Update mode was there for its whole time.
    WayIn,
    Hangs,
}

const LOST: [u32; 6] = [0xA5A5_A5A5; 6];

struct Unit {
    registers: [u32; 2],
    sram: [u32; 6],
    is_flag_set: bool,
    loses: Loses,
    broken: Broken,
    paths: Vec<Path>,
}

const FOREIGN: [[u32; 2]; 4] = [
    [0, 0],
    [!0, !0],
    [0x1234_5678, 0x9ABC_DEF0],
    [0x4F48_5303, 7],
];

impl Unit {
    fn new(foreign: [u32; 2], broken: Broken, loses: Loses) -> Self {
        Unit {
            registers: foreign,
            sram: LOST,
            is_flag_set: false,
            loses,
            broken,
            paths: Vec::new(),
        }
    }

    /// What the firmware reads (`start.rs`). None: the access to the registers hangs.
    fn read(&mut self, is_watchdog: bool) -> Option<Kept> {
        let is_open = may_reach_registers(&self.sram, is_watchdog);
        self.sram[5] = TRYING;
        if is_open {
            if self.broken == Broken::Registers {
                return None;
            }
            self.sram[5] = 0;
        }
        let [a, b, c, d, e, _] = self.sram;
        Some(Kept {
            registers: is_open.then_some(self.registers),
            sram: [a, b, c, d, e],
        })
    }

    fn write(&mut self, k: Kept) {
        self.sram[..5].copy_from_slice(&k.sram);
        self.registers = k.registers.unwrap_or(self.registers);
    }

    /// None: it hangs.
    fn begin(&mut self) -> Option<Path> {
        let is_watchdog = std::mem::take(&mut self.is_flag_set);
        let is_explained = has_hung_at_registers(&self.sram);
        let mut k = self.read(is_watchdog)?;
        let path = k.begin(is_watchdog && !is_explained);
        self.write(k);
        Some(path)
    }

    /// False: it hangs.
    fn finish(&mut self) -> bool {
        let Some(mut k) = self.read(false) else {
            return false;
        };
        k.finish();
        self.write(k);
        true
    }

    /// The watchdog's reset, or ours at the end of update mode, which sets no flag.
    fn reset(&mut self, is_watchdog: bool) {
        self.is_flag_set = is_watchdog && !self.loses.flag;
        if self.loses.registers {
            self.registers = [0, 0];
        }
        if self.loses.sram {
            self.sram = LOST;
        }
    }

    /// Run the loop of this start until it hangs, restarts or has nothing more to do.
    fn run(&mut self, path: Path, hangs_at: u64) -> End {
        let mut w = Watch::new(path);
        for ms in (0..200_000).step_by(100) {
            if ms >= hangs_at {
                self.reset(true);
                return End::Hangs;
            }
            match w.pass(ms, false) {
                Do::Nothing => {}
                Do::Finish => assert!(self.finish()),
                Do::Restart => {
                    assert!(self.finish());
                    self.reset(false);
                    return End::WayIn;
                }
            }
        }
        End::Plays
    }

    fn start(&mut self) -> End {
        let Some(path) = self.begin() else {
            self.reset(true);
            return End::Hangs;
        };
        self.paths.push(path);
        let hangs_at = match (self.broken, path) {
            (Broken::Normal, Path::Normal) | (Broken::Rescue, Path::Rescue(_)) => 0,
            (Broken::Loop(ms), Path::Normal) => ms,
            _ => u64::MAX,
        };
        self.run(path, hangs_at)
    }

    fn starts(&mut self, n: usize) -> Vec<End> {
        (0..n).map(|_| self.start()).collect()
    }
}

fn all_losses() -> impl Iterator<Item = Loses> {
    (0..8).map(|n| Loses {
        flag: n & 1 != 0,
        registers: n & 2 != 0,
        sram: n & 4 != 0,
    })
}

/// Every loss with every content of the registers.
fn all_units() -> impl Iterator<Item = (Loses, [u32; 2])> {
    all_losses().flat_map(|l| FOREIGN.map(|f| (l, f)))
}

/// Update mode comes within four starts, and again in every round after it. Only a chip that loses all
/// three things leaves no trace of a start, and that is what docs/failed-starts.md says.
fn has_a_way_in(loses: Loses, foreign: [u32; 2], broken: Broken) {
    let mut u = Unit::new(foreign, broken, loses);
    let ends = u.starts(12);
    let is_blind = loses.flag && loses.registers && loses.sram;
    let has_way = |round: &[End]| round.contains(&End::WayIn) != is_blind;
    assert!(ends.chunks(4).all(has_way), "{broken:?} {loses:?} {ends:?}");
    assert!(u.paths[1..].contains(&Path::Normal), "{:?}", u.paths);
}

#[test]
// TRLC-LINKS: REQ-FW-382, REQ-FW-383, REQ-FW-386
fn a_broken_image_always_leaves_a_way_in() {
    for (loses, foreign) in all_units() {
        has_a_way_in(loses, foreign, Broken::Normal);
        has_a_way_in(loses, foreign, Broken::Loop(0));
        has_a_way_in(loses, foreign, Broken::Loop(FINISHED_MS - 100));
    }
}

/// An image that hangs in the short way gets back to the normal start. A sound one plays at once, and
/// also after the power was cut in six starts, one after the other.
fn plays(loses: Loses, foreign: [u32; 2], broken: Broken) {
    let mut u = Unit::new(foreign, broken, loses);
    assert_eq!(u.start(), End::Plays, "{loses:?}");
    assert_eq!(u.registers, foreign, "given back");
    for _ in 0..2 * LIMIT {
        u.begin();
        u.reset(false);
    }
    let ends = u.starts(2 * usize::from(LIMIT) + 1);
    assert!(ends.contains(&End::Plays), "{broken:?} {loses:?} {ends:?}");
}

#[test]
// TRLC-LINKS: REQ-FW-382, REQ-FW-383
fn a_unit_that_can_play_plays() {
    for (loses, foreign) in all_units() {
        plays(loses, foreign, Broken::Nowhere);
        plays(loses, foreign, Broken::Rescue);
    }
}

/// Three starts in a row, not two; then update mode; then a normal start again.
#[test]
// TRLC-LINKS: REQ-FW-382, REQ-FW-383
fn update_mode_comes_after_three_failed_starts() {
    let mut u = Unit::new(FOREIGN[2], Broken::Normal, Loses::default());
    let ends = u.starts(8);
    let (n, r) = (Path::Normal, Path::Rescue(Why::Failed));
    assert_eq!(u.paths, [n, n, n, r, n, n, n, r]);
    assert_eq!(ends[3], End::WayIn);
    // a hang in update mode too: three more, then the normal start has its turn
    u.finish();
    let mut k = u.read(false).unwrap();
    let paths: Vec<_> = (0..8).map(|_| k.begin(true)).collect();
    assert_eq!(paths, [n, n, n, r, r, r, n, n]);
}

/// A main loop that hangs after its start has finished: the unit plays again at once.
#[test]
// TRLC-LINKS: REQ-FW-382
fn a_hang_long_after_the_start_is_no_failed_start() {
    let mut u = Unit::new(
        FOREIGN[1],
        Broken::Loop(FINISHED_MS + 100),
        Loses::default(),
    );
    u.starts(10);
    assert!(u.paths.iter().all(|p| *p == Path::Normal), "{:?}", u.paths);
}

/// The record is gone after a reset by the watchdog: update mode at once, then a normal start.
#[test]
// TRLC-LINKS: REQ-FW-386
fn a_watchdog_reset_without_a_record_leads_to_update_mode() {
    let loses = Loses {
        flag: false,
        registers: true,
        sram: true,
    };
    let mut u = Unit::new(FOREIGN[0], Broken::Normal, loses);
    u.starts(4);
    let (n, r) = (Path::Normal, Path::Rescue(Why::Lost));
    assert_eq!(u.paths, [n, r, n, r]);
}

/// The registers come back whole after any number of failed starts, as long as the SRAM keeps its copy;
/// otherwise they are zero, as after a reset, and never our record once a start could reach them.
fn registers_after(failed: u32, foreign: [u32; 2], keeps_sram: bool) -> [u32; 2] {
    let mut u = Unit::new(foreign, Broken::Nowhere, Loses::default());
    for _ in 0..failed {
        u.begin();
        assert_ne!(u.registers, foreign);
        u.reset(true);
    }
    if !keeps_sram {
        u.sram = LOST;
    }
    // the power is turned off and on
    u.is_flag_set = false;
    u.begin();
    u.finish();
    u.registers
}

#[test]
// TRLC-LINKS: REQ-FW-384
fn the_registers_are_given_back() {
    for foreign in FOREIGN {
        assert_eq!(registers_after(0, foreign, false), foreign);
        for failed in 1..10 {
            assert_eq!(registers_after(failed, foreign, true), foreign, "{failed}");
            assert_eq!(registers_after(failed, foreign, false), [0, 0], "{failed}");
        }
    }
}

/// A damaged bit anywhere in both copies is no record.
#[test]
// TRLC-LINKS: REQ-FW-382, REQ-FW-386
fn a_damaged_record_is_none() {
    for bit in 0..64 {
        let mut u = Unit::new(FOREIGN[0], Broken::Nowhere, Loses::default());
        for _ in 0..3 {
            u.begin();
        }
        u.registers[bit / 32] ^= 1 << (bit % 32);
        u.sram[bit / 32] ^= 1 << (bit % 32);
        assert_eq!(u.begin(), Some(Path::Normal), "bit {bit}");
    }
}

/// An access to the registers that never ends: the unit plays from the second start on. Without the copy
/// in SRAM it has update mode at every other start, and without the flag too it has nothing.
#[test]
// TRLC-LINKS: REQ-FW-382, REQ-FW-386
fn registers_that_hang_are_left_alone() {
    for loses in all_losses().filter(|l| !l.registers) {
        let mut u = Unit::new(FOREIGN[0], Broken::Registers, loses);
        let ends = u.starts(6);
        let next = match (loses.sram, loses.flag) {
            (false, _) => End::Plays,
            (true, false) => End::WayIn,
            (true, true) => End::Hangs,
        };
        assert_eq!(ends[..2], [End::Hangs, next], "{loses:?}");
        assert!(ends[1..].contains(&next));
    }
}

/// What [`Watch`] says at these times, in ms, with a session or without one.
fn passes<const N: usize>(path: Path, at: [(u64, bool); N]) -> [Do; N] {
    let mut w = Watch::new(path);
    at.map(|(ms, has_session)| w.pass(ms, has_session))
}

/// A session ends the waiting, for as long as it takes.
#[test]
// TRLC-LINKS: REQ-FW-382, REQ-FW-383
fn a_start_finishes_once() {
    let rescue = Path::Rescue(Why::Failed);
    let last = WAIT_MS - 1;
    let with = passes(rescue, [(last, false), (last, true), (10 * WAIT_MS, false)]);
    assert_eq!(with, [Do::Nothing, Do::Finish, Do::Nothing]);
    let without = passes(rescue, [(last, false), (WAIT_MS, false)]);
    assert_eq!(without, [Do::Nothing, Do::Restart]);
    let normal = [
        (FINISHED_MS - 1, false),
        (FINISHED_MS, false),
        (WAIT_MS, false),
    ];
    let normal = passes(Path::Normal, normal);
    assert_eq!(normal, [Do::Nothing, Do::Finish, Do::Nothing]);
}

/// The display counts whole seconds down until there is a session.
#[test]
// TRLC-LINKS: REQ-FW-383
fn the_seconds_until_the_normal_start() {
    let mut w = Watch::new(Path::Rescue(Why::Failed));
    assert_eq!((w.left(0), w.left(59_001)), (Some(60), Some(1)));
    w.pass(100, true);
    assert_eq!(w.left(200), None);
    assert_eq!(Watch::new(Path::Normal).left(0), None);
}
