// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! M4↔M0 messages on the SDK mailbox (`lpc43xx_hal::mailbox`, 4 KiB at 0x2000_F000), our own
//! numbering (`docs/host-architecture.md` §3). Large payloads (editor frames, MSC sectors) go
//! through the shared SDRAM buffers of [`shared`]; the mailbox message carries offset and length.

/// M0 → M4: the M0 runs (payload: text).
pub const HELLO: u16 = 0x0001;
/// M4 → M0: unit serial number, u32 LE (spec 08 §2: no enumeration before it is known).
pub const SERIAL: u16 = 0x0010;
/// M0 → M4: USB state, one byte ([`usb_state`]); in update mode with the generation, which counts
/// the connections ([`crate::pipelink`]).
pub const USB_STATE: u16 = 0x0011;
/// M4 → M0: USB mode, one byte ([`usb_mode`]); the M0 re-enumerates.
pub const USB_MODE: u16 = 0x0012;
/// M0 → M4: USB-MIDI event packets received (n × 4 bytes).
pub const MIDI_IN: u16 = 0x0020;
/// M4 → M0: USB-MIDI event packets to send (n × 4 bytes).
pub const MIDI_OUT: u16 = 0x0021;
/// M0 → M4: an editor-protocol frame arrived in `shared::EDITOR_RX` (u32 length).
pub const EDITOR_RX: u16 = 0x0030;
/// M4 → M0: send the frame in `shared::EDITOR_TX` (u32 length).
pub const EDITOR_TX: u16 = 0x0031;
/// M4 → M0: `EDITOR_RX` is free again.
pub const EDITOR_RX_DONE: u16 = 0x0032;
/// M0 → M4: the frame went out; `EDITOR_TX` is free.
pub const EDITOR_TX_DONE: u16 = 0x0033;
/// M0 → M4: MSC read request {u32 lba, u32 count} (volume-relative, ≤ `MSC_MAX_SECTORS`).
pub const MSC_READ: u16 = 0x0040;
/// M0 → M4: MSC write request {u32 lba, u32 count}; data in `shared::MSC`.
pub const MSC_WRITE: u16 = 0x0041;
/// M4 → M0: request done {u32 status (0 ok, 1 range, 2 I/O)}; read data in `shared::MSC`.
pub const MSC_DONE: u16 = 0x0042;
/// M0 → M4: the computer ejected the disk (SCSI START STOP UNIT with LoEj) or USB went away.
pub const MSC_EJECT: u16 = 0x0043;
// The update pipe's messages (payloads: `crate::pipelink`). Each carries the generation of the USB
// connection it belongs to; one of an older generation is ignored.
/// M0 → M4 (update mode): bulk OUT data of interface 0 arrived in `shared::PIPE_RX`. The M0 arms
/// the endpoint again on `PIPE_RX_DONE`.
pub const PIPE_RX: u16 = 0x0050;
/// M4 → M0: send the transfer in `shared::PIPE_TX` on bulk IN 0x81 (≤ 512 bytes).
pub const PIPE_TX: u16 = 0x0051;
/// M4 → M0: `PIPE_RX` is free (again): also the M4's answer to a new generation.
pub const PIPE_RX_DONE: u16 = 0x0052;
/// M0 → M4: the `PIPE_TX` transfer went out, or its connection has ended; the buffer is free. Each
/// `PIPE_TX` gets one.
pub const PIPE_TX_DONE: u16 = 0x0053;

pub mod usb_state {
    pub const DETACHED: u8 = 0;
    pub const RESET: u8 = 1;
    pub const CONFIGURED: u8 = 2;
    pub const SUSPENDED: u8 = 3;
}

pub mod usb_mode {
    /// UAC2 + MIDI + editor interface.
    pub const NORMAL: u8 = 0;
    /// Mass storage only (USB drive mode).
    pub const DRIVE: u8 = 1;
    /// Message pipe on interface 0 only (update mode, spec 08 §7.1).
    pub const UPDATE: u8 = 2;
}

/// Shared SDRAM buffers (both cores reach SDRAM; M4 memory.x reserves 0x2878_0000).
pub mod shared {
    pub const BASE: u32 = 0x2878_0000;
    pub const EDITOR_RX: u32 = BASE;
    pub const EDITOR_TX: u32 = BASE + 0x1_0000;
    pub const EDITOR_MAX: usize = 0x1_0000;
    pub const MSC: u32 = BASE + 0x2_0000;
    /// Sectors of one request: 16 KiB, what the chip's manual recommends for one USB transfer
    /// (UM10503 Table 503; more than 20 KiB does not fit in one). The drive splits longer ones.
    pub const MSC_MAX_SECTORS: u32 = 32;
    /// Update mode uses the editor buffers (the modes never run together).
    pub const PIPE_RX: u32 = EDITOR_RX;
    pub const PIPE_TX: u32 = EDITOR_TX;
    pub const PIPE_MAX: usize = 512;
    /// M0 fault record (written by the M0's fault handlers, read and cleared by the M4): words
    /// {FAULT_MAGIC, kind, pc, lr, xpsr}. Not a mailbox message: the mailbox may be what faulted.
    pub const M0_FAULT: u32 = BASE + 0x7_FF00;
    pub const FAULT_MAGIC: u32 = 0x4D30_4654; // "TF0M"
    pub const FAULT_HARD: u32 = 1;
    pub const FAULT_PANIC: u32 = 2;
}
