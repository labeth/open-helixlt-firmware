// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The diagnostics protocol (docs/rescue-diagnostics.md): fixed-size requests on one stream,
//! each answered once. Everything is read-only but [`Op::Unlock`].
use crate::word;

/// Device port of the diagnostics stream: outside the dynamic ports and the known fixed ones.
pub const PORT: u16 = 0x03F8;
pub const VERSION: u32 = 2;
/// Product string on USB, by which a computer tells this image from the other firmware.
pub const PRODUCT: &str = "open helix LT rescue image";
/// Bytes of the build text and of the image's hash in the first reply; then the core clock and whether it
/// was measured.
pub const BUILD_LEN: usize = 64;
pub const HASH_LEN: usize = 32;
pub const REQUEST_LEN: usize = 20;
pub const REPLY_HEAD: usize = 16;
/// Largest piece of the entry block or the loader in one reply.
pub const PIECE: u32 = 256;
/// Partition bytes under one CRC request, for a bounded answer time on the slow bus too.
pub const CRC_SLICE: u32 = 512 * 1024;
/// Argument of [`Op::Unlock`]: "UNLK".
pub const UNLOCK_WORD: u32 = 0x4B4C_4E55;
/// Bytes of the resident loader's flash that can be read.
const LOADER_MAX: u32 = 16 << 20;
/// Bytes of the entry block.
pub const ENTRY_LEN: u32 = 0x1000;

/// Word positions in the entry block. R0 to R11 are the first twelve; R12 is not kept.
pub mod entry {
    pub const LR: usize = 13;
    pub const XPSR: usize = 14;
    pub const PRIMASK: usize = 15;
    pub const BASEPRI: usize = 16;
    pub const FAULTMASK: usize = 17;
    pub const CONTROL: usize = 18;
    pub const MSP: usize = 19;
    pub const PSP: usize = 20;
    pub const VTOR: usize = 21;
    pub const CPACR: usize = 22;
    pub const CCR: usize = 23;
    pub const SHCSR: usize = 24;
    pub const MPU_CTRL: usize = 25;
    pub const SYST_CSR: usize = 26;
    pub const DEMCR: usize = 27;
    pub const DWT_CTRL: usize = 28;
    /// The watchdog's mode register and the four marker words, as found.
    pub const WDMOD: usize = 29;
    pub const MARKER: usize = 30;
    /// The clocks that ran at the snapshot: bit [`super::Clock`]. The blocks of the others were
    /// not touched and read as zeros.
    pub const CLOCKS: usize = 34;
    /// The interrupt controller as found: enabled lines, pending lines (two words each), and ICSR.
    pub const ISER: usize = 35;
    pub const ISPR: usize = 37;
    pub const ICSR: usize = 39;
    /// The watchdog as found: its time and its counter, in counts of 3 MHz.
    pub const WDTC: usize = 40;
    pub const WDTV: usize = 41;
    /// 1: the flash interface and the OTP are read-only for the M4, as read back from its MPU.
    pub const PROTECTED: usize = 42;
    /// The system control register as found (bit 1 SLEEPONEXIT, bit 2 SLEEPDEEP).
    pub const SCR: usize = 43;
    /// RESET_ACTIVE_STATUS1 as found; bit 24 is 0 while the M0 is held.
    pub const RESETS: usize = 44;
    /// The loader's hand-over area.
    pub const HAND_OVER: usize = 64;
    pub const HAND_OVER_WORDS: usize = 0x280 / 4;
    /// The registers of [`super::SNAPSHOT`], one block after the other.
    pub const SNAPSHOT: usize = HAND_OVER + HAND_OVER_WORDS;
}

/// Clock a register block needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Clock {
    Always,
    Creg,
    Scu,
    Gpio,
    Emc,
    Spifi,
}

impl Clock {
    /// Its bit in [`entry::CLOCKS`].
    // TRLC-LINKS: REQ-FW-041
    pub const fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Registers copied into the entry block at the start of the service: `words` from `base` on.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub name: &'static str,
    pub clock: Clock,
    pub base: u32,
    pub words: u32,
}
// TRLC-LINKS: REQ-FW-041
const fn block(name: &'static str, clock: Clock, base: u32, words: u32) -> Block {
    Block {
        name,
        clock,
        base,
        words,
    }
}

/// Only documented registers without read side effects: a read of a reserved address may fault.
pub const SNAPSHOT: [Block; 40] = [
    block("cgu.xtal", Clock::Always, 0x4005_0018, 1),
    block("cgu.pll0usb", Clock::Always, 0x4005_001C, 4),
    block("cgu.pll1", Clock::Always, 0x4005_0040, 2),
    block("cgu.idiv", Clock::Always, 0x4005_0048, 5),
    block("cgu.base", Clock::Always, 0x4005_005C, 12),
    block("cgu.base_sdio", Clock::Always, 0x4005_0090, 8),
    block("cgu.base_audio", Clock::Always, 0x4005_00C0, 3),
    block("rgu.status", Clock::Always, 0x4005_3110, 4),
    block("rgu.active", Clock::Always, 0x4005_3150, 2),
    block("creg.m4memmap", Clock::Creg, 0x4004_3100, 1),
    block("creg.creg5", Clock::Creg, 0x4004_3118, 2),
    block("creg.creg6", Clock::Creg, 0x4004_312C, 1),
    block("creg.m0appmemmap", Clock::Creg, 0x4004_3404, 1),
    block("scu.p0", Clock::Scu, 0x4008_6000, 2),
    block("scu.p1", Clock::Scu, 0x4008_6080, 21),
    block("scu.p2", Clock::Scu, 0x4008_6100, 14),
    block("scu.p3", Clock::Scu, 0x4008_6180, 9),
    block("scu.p4", Clock::Scu, 0x4008_6200, 11),
    block("scu.p5", Clock::Scu, 0x4008_6280, 8),
    block("scu.p6", Clock::Scu, 0x4008_6300, 13),
    block("scu.p7", Clock::Scu, 0x4008_6380, 8),
    block("scu.p8", Clock::Scu, 0x4008_6400, 9),
    block("scu.p9", Clock::Scu, 0x4008_6480, 7),
    block("scu.pa", Clock::Scu, 0x4008_6500, 5),
    block("scu.pb", Clock::Scu, 0x4008_6580, 7),
    block("scu.pc", Clock::Scu, 0x4008_6600, 15),
    block("scu.pd", Clock::Scu, 0x4008_6680, 17),
    block("scu.pe", Clock::Scu, 0x4008_6700, 16),
    block("scu.pf", Clock::Scu, 0x4008_6780, 12),
    block("scu.clk", Clock::Scu, 0x4008_6C00, 4),
    block("gpio.dir", Clock::Gpio, 0x400F_6000, 8),
    block("gpio.pin", Clock::Gpio, 0x400F_6100, 8),
    block("emc.control", Clock::Emc, 0x4000_5000, 3),
    block("emc.dynamic", Clock::Emc, 0x4000_5020, 3),
    block("emc.timing", Clock::Emc, 0x4000_5030, 11),
    block("emc.config0", Clock::Emc, 0x4000_5100, 2),
    block("spifi.ctrl", Clock::Spifi, 0x4000_3000, 1),
    block("spifi.limit", Clock::Spifi, 0x4000_3010, 1),
    block("spifi.mcmd", Clock::Spifi, 0x4000_3018, 2),
    block("scu.sddelay", Clock::Scu, 0x4008_6D80, 1),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Status {
    Ok = 0,
    UnknownOp = 1,
    BadArgument = 2,
    /// Refused while a partition is open for writing, or while record 0 is known not to be valid.
    Busy = 3,
    /// The card cannot be brought up or read.
    Card = 4,
    /// The resident loader cannot be read: clock, pins or memory mode are not as needed.
    NotAvailable = 5,
    /// Two reads of the loader differ.
    Unstable = 6,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub op: u32,
    pub seq: u32,
    pub args: [u32; 3],
}

/// A checked request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Version, build, start result.
    Hello,
    /// A piece of the entry block at a byte offset.
    Entry(u32),
    /// The 16 partition headers.
    Headers,
    /// Running CRC-32 over the next slice of a partition's data.
    Crc { record: u8, offset: u32, crc: u32 },
    /// Card registers as captured at the bring-up.
    Card,
    /// What records 0 and 1 are worth, and what may be opened.
    Copies,
    /// The boot pins as they are now.
    BootPins,
    /// A piece of the resident loader at a flash offset.
    Loader(u32),
    /// Allow a write of record 0 when no host copy can be read.
    Unlock,
}

impl Request {
    // TRLC-LINKS: REQ-FW-041
    pub fn parse(b: &[u8; REQUEST_LEN]) -> Self {
        let w = |k: usize| word(b, 4 * k).unwrap_or(0);
        Self {
            op: w(0),
            seq: w(1),
            args: [w(2), w(3), w(4)],
        }
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn to_bytes(self) -> [u8; REQUEST_LEN] {
        let [a, b, c] = self.args;
        let mut out = [0; REQUEST_LEN];
        let words = [self.op, self.seq, a, b, c];
        for (d, s) in out
            .iter_mut()
            .zip(words.iter().flat_map(|w| w.to_le_bytes()))
        {
            *d = s;
        }
        out
    }

    /// The operation, or why it is not done. `open`: a partition is open for writing. `stay`: record 0
    /// is known not to be valid, so that a hang and its reset could cost the unit: then nothing is
    /// read but RAM and the card.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-044
    pub fn check(&self, (open, stay): (bool, bool)) -> Result<Op, Status> {
        let [a, b, c] = self.args;
        let piece = |max: u32| {
            if a.is_multiple_of(PIECE) && a < max {
                Ok(a)
            } else {
                Err(Status::BadArgument)
            }
        };
        let op = match self.op {
            1 => Op::Hello,
            2 => Op::Entry(piece(ENTRY_LEN)?),
            3 => Op::Headers,
            4 => Op::Crc {
                record: u8::try_from(a)
                    .ok()
                    .filter(|&r| r < 16 && b.is_multiple_of(512))
                    .ok_or(Status::BadArgument)?,
                offset: b,
                crc: c,
            },
            5 => Op::Card,
            6 => Op::Copies,
            7 => Op::BootPins,
            8 => Op::Loader(piece(LOADER_MAX)?),
            9 if a == UNLOCK_WORD => Op::Unlock,
            9 => return Err(Status::BadArgument),
            _ => return Err(Status::UnknownOp),
        };
        if open || stay && matches!(op, Op::BootPins | Op::Loader(_)) {
            return Err(Status::Busy);
        }
        Ok(op)
    }

    /// The head of the reply; `len` payload bytes follow, a whole number of words.
    // TRLC-LINKS: REQ-FW-041
    pub fn reply_head(&self, status: Status, len: u32) -> [u8; REPLY_HEAD] {
        let mut out = [0; REPLY_HEAD];
        let words = [self.op, self.seq, status as u32, len];
        for (d, s) in out
            .iter_mut()
            .zip(words.iter().flat_map(|w| w.to_le_bytes()))
        {
            *d = s;
        }
        out
    }
}

/// The bytes of a partition the next CRC slice covers, `size` being its data length.
// TRLC-LINKS: REQ-FW-041
pub fn crc_slice(offset: u32, size: u32) -> Result<u32, Status> {
    match size.checked_sub(offset) {
        Some(left) if left > 0 => Ok(left.min(CRC_SLICE)),
        _ => Err(Status::BadArgument),
    }
}

/// The flash interface as found, before anything is read through it.
#[derive(Clone, Copy, Debug)]
pub struct FlashState {
    /// Both clocks of the block run.
    pub clocked: bool,
    /// Pin registers of P3_3 to P3_8: clock, data 3, data 2, data 1, data 0, chip select.
    pub pins: [u32; 6],
    /// SPIFI STAT and MCMD.
    pub stat: u32,
    pub mcmd: u32,
}

impl FlashState {
    /// Whether the flash can be read as memory without changing any register: memory mode, no
    /// command running, a read command, and every pin it uses connected. A read in any other
    /// state could stall the bus.
    // TRLC-LINKS: REQ-FW-041
    pub fn readable(&self) -> bool {
        let connected = |k: usize| self.pins.get(k).is_some_and(|p| p & 7 == 3);
        let input = |k: usize| connected(k) && self.pins.get(k).is_some_and(|p| p & 1 << 6 != 0);
        let wide = self.mcmd >> 19 & 3 != 0;
        let used = connected(0)
            && input(3)
            && connected(4)
            && connected(5)
            && (!wide || (input(1) && input(2) && input(4)));
        let reads = self.mcmd & 1 << 15 == 0 && self.mcmd >> 21 & 7 >= 2;
        self.clocked && self.stat & 3 == 1 && reads && used
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(op: u32, args: [u32; 3]) -> Result<Op, Status> {
        Request { op, seq: 1, args }.check((false, false))
    }

    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn requests() {
        let r = Request {
            op: 4,
            seq: 77,
            args: [3, 1024, 5],
        };
        assert_eq!(Request::parse(&r.to_bytes()), r);
        let crc = Op::Crc {
            record: 3,
            offset: 1024,
            crc: 5,
        };
        assert_eq!(r.check((false, false)), Ok(crc));
        let head = r.reply_head(Status::Card, 12);
        let words: Vec<_> = (0..4).map(|k| word(&head, 4 * k).unwrap()).collect();
        assert_eq!(words, [4, 77, 4, 12]);
        for (op, want) in [
            (1, Op::Hello),
            (3, Op::Headers),
            (5, Op::Card),
            (6, Op::Copies),
            (7, Op::BootPins),
        ] {
            assert_eq!(check(op, [0; 3]), Ok(want));
        }
    }

    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn snapshot_fits_the_entry_block() {
        let words: u32 = SNAPSHOT.iter().map(|b| b.words).sum();
        assert!(entry::SNAPSHOT * 4 + words as usize * 4 <= ENTRY_LEN as usize);
        const { assert!(entry::MARKER + 4 <= entry::CLOCKS && entry::PROTECTED < entry::HAND_OVER) };
        for w in SNAPSHOT.windows(2) {
            let same = w[0].base >> 12 == w[1].base >> 12;
            assert!(!same || w[0].base + 4 * w[0].words <= w[1].base, "{w:?}");
        }
    }

    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn bounds() {
        let bad = Err(Status::BadArgument);
        assert_eq!(check(2, [ENTRY_LEN - PIECE, 0, 0]), Ok(Op::Entry(0xF00)));
        assert_eq!(check(2, [ENTRY_LEN, 0, 0]), bad);
        assert_eq!(check(2, [4, 0, 0]), bad);
        assert_eq!(check(8, [0xFF_FF00, 0, 0]), Ok(Op::Loader(0xFF_FF00)));
        assert_eq!(check(8, [LOADER_MAX, 0, 0]), bad);
        assert_eq!(check(4, [16, 0, 0]), bad);
        assert_eq!(check(4, [256, 0, 0]), bad);
        assert_eq!(check(4, [0, 1, 0]), bad);
        assert_eq!(check(9, [UNLOCK_WORD, 0, 0]), Ok(Op::Unlock));
        assert_eq!(check(9, [0; 3]), bad);
        for op in [0, 10, u32::MAX] {
            assert_eq!(check(op, [0; 3]), Err(Status::UnknownOp));
        }
        assert_eq!(crc_slice(0, CRC_SLICE + 1), Ok(CRC_SLICE));
        assert_eq!(crc_slice(CRC_SLICE, CRC_SLICE + 1), Ok(1));
        assert_eq!(crc_slice(5, 5), Err(Status::BadArgument));
        assert_eq!(crc_slice(6, 5), Err(Status::BadArgument));
    }

    // TRLC-LINKS: REQ-FW-044
    #[test]
    fn nothing_while_a_partition_is_open() {
        for op in 1..=9 {
            let args = [if op == 9 { UNLOCK_WORD } else { 0 }, 0, 0];
            let r = Request { op, seq: 0, args };
            assert!(r.check((false, false)).is_ok(), "{op}");
            assert_eq!(r.check((true, false)), Err(Status::Busy), "{op}");
            // record 0 is known not to be valid: only what cannot hang
            let is_safe = !matches!(op, 7 | 8);
            assert_eq!(r.check((false, true)).is_ok(), is_safe, "{op}");
        }
    }

    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn flash_state() {
        const SPIFI: u32 = 0x43;
        let good = FlashState {
            clocked: true,
            pins: [SPIFI; 6],
            stat: 0x0200_0001,
            mcmd: 0xEB80_0000 | 2 << 19,
        };
        assert!(good.readable());
        let off = FlashState {
            clocked: false,
            ..good
        };
        assert!(!off.readable());
        for stat in [0, 2, 3] {
            assert!(!FlashState { stat, ..good }.readable(), "status {stat}");
        }
        for mcmd in [0, good.mcmd | 1 << 15] {
            assert!(!FlashState { mcmd, ..good }.readable(), "command {mcmd:#x}");
        }
        let serial = FlashState {
            mcmd: 0x0380_0000,
            ..good
        };
        for k in 0..6 {
            let mut pins = good.pins;
            pins[k] = 0x42;
            assert!(!FlashState { pins, ..good }.readable(), "wide, pin {k}");
            let needed = k != 1 && k != 2;
            assert_eq!(FlashState { pins, ..serial }.readable(), !needed, "pin {k}");
        }
    }
}
