// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The shared block between the M4 (service) and the M0 (USB): one slot each way, handed over
//! by sequence numbers, so nothing can overflow (docs/rescue-image.md §7).
//!
//! Each word has one writer. A USB reset or a new configuration starts a new generation; a
//! transfer of an older generation is dropped by whoever finds it, and a slot goes back to its
//! owner only when the other core has let go of it.
use core::sync::atomic::{AtomicU32, Ordering};

/// Largest transfer of the message pipe, either way.
pub const TRANSFER_MAX: usize = 512;

/// A packet from the computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet {
    pub len: usize,
    /// It was a full packet of less than [`TRANSFER_MAX`]: the transfer may go on.
    pub more: bool,
}

/// The shared AHB SRAM: the [`Link`] words and the two transfer buffers. Both programs'
/// memory.x leave it free.
pub const ADDR: u32 = 0x2000_B000;
pub const RX: u32 = ADDR + 0x200;
pub const TX: u32 = ADDR + 0x400;
const _: () = assert!(size_of::<Link>() <= 0x200);

/// Written last by the M0 when it leaves a fault record.
const FAULT: u32 = 0x4D30_4654;

/// A slot from one core to the other. `seq` belongs to the giver, `done` to the taker.
#[derive(Debug, Default)]
#[repr(C)]
struct Slot {
    seq: AtomicU32,
    done: AtomicU32,
    len: AtomicU32,
    more: AtomicU32,
    generation: AtomicU32,
}

impl Slot {
    // TRLC-LINKS: REQ-FW-041
    fn is_free(&self) -> bool {
        self.seq.load(Ordering::Acquire) == self.done.load(Ordering::Acquire)
    }

    /// Giver, only while the slot is free: the buffer is filled.
    // TRLC-LINKS: REQ-FW-041
    fn give(&self, p: Packet, generation: u32) {
        let len = u32::try_from(p.len.min(TRANSFER_MAX)).unwrap_or(0);
        self.len.store(len, Ordering::Relaxed);
        self.more.store(u32::from(p.more), Ordering::Relaxed);
        self.generation.store(generation, Ordering::Relaxed);
        let next = self.seq.load(Ordering::Relaxed).wrapping_add(1);
        self.seq.store(next, Ordering::Release);
    }

    /// Taker: what waits, if it is of `generation`. An older one is let go.
    // TRLC-LINKS: REQ-FW-041
    fn waiting(&self, generation: u32) -> Option<Packet> {
        if self.is_free() {
            return None;
        }
        if self.generation.load(Ordering::Relaxed) != generation {
            self.release();
            return None;
        }
        let len = usize::try_from(self.len.load(Ordering::Relaxed)).ok()?;
        Some(Packet {
            len: len.min(TRANSFER_MAX),
            more: self.more.load(Ordering::Relaxed) != 0,
        })
    }

    /// Taker: done with the buffer.
    // TRLC-LINKS: REQ-FW-041
    fn release(&self) {
        let seq = self.seq.load(Ordering::Relaxed);
        self.done.store(seq, Ordering::Release);
    }
}

/// The shared words. All zero is the state before the M0 runs.
#[derive(Debug, Default)]
#[repr(C)]
pub struct Link {
    generation: AtomicU32,
    beat: AtomicU32,
    /// Packets from the computer.
    rx: Slot,
    /// Transfers to the computer.
    tx: Slot,
    fault: [AtomicU32; 4],
    /// The core clock in Hz, for the M0's time limits.
    core_hz: AtomicU32,
}

/// The M4's side.
impl Link {
    /// Before the M0 is released: everything back to the start, with a generation that no
    /// transfer of the time before has.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-045
    pub fn reset(&self, core_hz: u32) {
        self.core_hz.store(core_hz, Ordering::Relaxed);
        let next = self.generation().wrapping_add(1);
        for s in [&self.rx, &self.tx] {
            s.release();
        }
        self.fault[0].store(0, Ordering::Relaxed);
        self.generation.store(next, Ordering::Release);
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn generation(&self) -> u32 {
        self.generation.load(Ordering::Acquire)
    }

    // TRLC-LINKS: REQ-FW-045
    pub fn heartbeat(&self) -> u32 {
        self.beat.load(Ordering::Relaxed)
    }

    /// A packet from the computer that waits in the receive buffer.
    // TRLC-LINKS: REQ-FW-041
    pub fn received(&self) -> Option<Packet> {
        self.rx.waiting(self.generation())
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn release_received(&self) {
        self.rx.release();
    }

    /// Whether the send buffer belongs to the M4.
    // TRLC-LINKS: REQ-FW-041
    pub fn may_send(&self) -> bool {
        self.tx.is_free()
    }

    /// The send buffer holds `len` bytes made for `generation`.
    // TRLC-LINKS: REQ-FW-041
    pub fn send(&self, len: usize, generation: u32) {
        self.tx.give(Packet { len, more: false }, generation);
    }

    /// The M0's fault record: program counter, link register, status.
    // TRLC-LINKS: REQ-FW-045
    pub fn fault(&self) -> Option<[u32; 3]> {
        let [magic, regs @ ..] = &self.fault;
        (magic.load(Ordering::Acquire) == FAULT).then(|| {
            let mut out = [0; 3];
            for (d, s) in out.iter_mut().zip(regs) {
                *d = s.load(Ordering::Relaxed);
            }
            out
        })
    }
}

/// The M0's side.
impl Link {
    // TRLC-LINKS: REQ-FW-045
    pub fn core_hz(&self) -> u32 {
        self.core_hz.load(Ordering::Relaxed)
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn new_generation(&self) {
        let next = self.generation.load(Ordering::Relaxed).wrapping_add(1);
        self.generation.store(next, Ordering::Release);
    }

    // TRLC-LINKS: REQ-FW-045
    pub fn beat(&self) {
        let next = self.beat.load(Ordering::Relaxed).wrapping_add(1);
        self.beat.store(next, Ordering::Relaxed);
    }

    /// Whether the receive buffer belongs to the M0.
    // TRLC-LINKS: REQ-FW-041
    pub fn may_receive(&self) -> bool {
        self.rx.is_free()
    }

    /// The receive buffer holds a packet.
    // TRLC-LINKS: REQ-FW-041
    pub fn deliver(&self, p: Packet) {
        self.rx.give(p, self.generation());
    }

    /// The length of a transfer that waits in the send buffer.
    // TRLC-LINKS: REQ-FW-041
    pub fn to_send(&self) -> Option<usize> {
        self.tx.waiting(self.generation()).map(|p| p.len)
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn sent(&self) {
        self.tx.release();
    }

    // TRLC-LINKS: REQ-FW-045
    pub fn report_fault(&self, regs: [u32; 3]) {
        let [magic, words @ ..] = &self.fault;
        for (d, s) in words.iter().zip(regs) {
            d.store(s, Ordering::Relaxed);
        }
        magic.store(FAULT, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn packet(len: usize) -> Packet {
        Packet { len, more: true }
    }

    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn one_slot_each_way() {
        let l = Link::default();
        l.reset(12_000_000);
        assert_eq!(l.core_hz(), 12_000_000);
        assert!(l.may_receive() && l.may_send());
        assert_eq!((l.received(), l.to_send()), (None, None));
        l.deliver(packet(40));
        assert!(!l.may_receive(), "until the M4 has taken it");
        assert_eq!(l.received(), Some(packet(40)));
        assert_eq!(l.received(), Some(packet(40)), "stays until released");
        l.release_received();
        assert!(l.may_receive());
        assert_eq!(l.received(), None);
        l.send(TRANSFER_MAX + 1, l.generation());
        assert!(!l.may_send());
        assert_eq!(l.to_send(), Some(TRANSFER_MAX));
        l.sent();
        assert!(l.may_send());
    }

    /// A USB reset at every point of a hand-over: nothing old gets through, no slot is lost,
    /// and no buffer is taken from a core that still uses it.
    // TRLC-LINKS: REQ-FW-041
    #[test]
    fn new_generation() {
        let l = Link::default();
        l.deliver(packet(8));
        assert_eq!(l.received(), Some(packet(8)));
        l.new_generation();
        assert!(!l.may_receive(), "the M4 still works on it");
        l.release_received();
        assert!(l.may_receive());
        l.deliver(packet(9));
        l.new_generation();
        assert_eq!(l.received(), None, "too old");
        assert!(l.may_receive());
        let old = l.generation();
        l.send(10, old);
        l.new_generation();
        assert_eq!(l.to_send(), None);
        assert!(l.may_send());
        l.send(11, old);
        assert_eq!(l.to_send(), None, "made for the generation before");
        assert!(l.may_send());
        l.send(12, l.generation());
        assert_eq!(l.to_send(), Some(12));
    }

    // TRLC-LINKS: REQ-FW-045
    #[test]
    fn restart_of_the_m0() {
        let l = Link::default();
        l.beat();
        assert_eq!(l.heartbeat(), 1);
        l.deliver(packet(5));
        l.send(5, l.generation());
        assert_eq!(l.fault(), None);
        l.report_fault([1, 2, 3]);
        assert_eq!(l.fault(), Some([1, 2, 3]));
        let old = l.generation();
        l.reset(12_000_000);
        assert_eq!(l.fault(), None);
        assert!(l.may_receive() && l.may_send());
        assert_ne!(l.generation(), old);
    }
}
