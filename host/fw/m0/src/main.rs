// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M0
//! Host firmware, Cortex-M0APP side: the USB device (spec 02 §5: the M0 runs USB).
//!
//! - Normal mode (`ohfw_proto::usb`): UAC2 8×8 audio (iso 0x03/0x83, I2S0 to DSP 1 per
//!   spec 05 §3), USB-MIDI (bulk 0x04/0x84, packets relayed to and from the M4), the editor
//!   interface (bulk 0x05/0x85: whole frames through the shared SDRAM buffers, handled by the
//!   M4).
//! - Update mode (spec 08 §7.1): only the message pipe on interface 0 (bulk 0x01/0x81); each
//!   transfer is relayed whole through `shared::PIPE_RX`/`PIPE_TX`, the M4 runs the pipe and
//!   the update service (`ohfw_update::pipe`).
//! - Drive mode: mass storage (BOT/SCSI, `ohfw_proto::msc`); sector reads and writes are done
//!   by the M4, which owns the eMMC, through the shared MSC buffer.
//!
//! The M0 enumerates only after the M4 sent the serial number (spec 08 §2).
#![no_std]
#![no_main]
#![allow(clippy::deref_addrof)]

use core::cell::RefCell;
use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use lpc43xx_hal::i2s::{FifoLevels, I2s};
use lpc43xx_hal::mailbox::{Dir as MbDir, Mailbox};
use lpc43xx_hal::usb::{max_transfer, Dir, Ep, EpConfig, EpType, Event, StartError, Usb0, UsbMem};
use lpc43xx_hal::{pac, reset};
use ohfw_proto::audio::{Bridge, FRAME_BYTES as AFRAME};
use ohfw_proto::mbox::{self, shared};
use ohfw_proto::msc::{self, Action, Msc, DRIVE_SECTORS};
use ohfw_proto::ohep;
use ohfw_proto::pipelink::{Action as PipeAction, M0Pipe, PAYLOAD_MAX};
use ohfw_proto::usb::{self, Device, Mode, Reply, Setup, Speed};
use pac::interrupt;

static mut USB_MEM: UsbMem = UsbMem::new();

// memory.x ends this image's RAM at 0x2000_F000 to leave the SDK mailbox block free: a change
// of the mailbox's place or size must update memory.x (and the M4 moves with the same SDK pin).
const _: () = assert!(
    lpc43xx_hal::mailbox::BASE == 0x2000_F000
        && lpc43xx_hal::mailbox::SIZE == 0x1000
        && lpc43xx_hal::mailbox::VERSION == 2,
    "SDK mailbox moved or changed layout: update host/fw/m0/memory.x (layout 2)"
);

/// The I2S0 ↔ USB audio bridge, shared with the I2S0 FIFO interrupt. I2S0 cannot use GPDMA on
/// this board (its request lines are shared with SSP0, the DSP 1 link: spec 05 §3.2), so the
/// interrupt drains the RX FIFO and answers every word in lock step; the main loop only moves
/// USB packets in and out, in short critical sections.
static AUDIO: Mutex<RefCell<Option<Audio>>> = Mutex::new(RefCell::new(None));

struct Audio(Bridge, I2s);
// SAFETY: single core; `I2s` is a handle to fixed MMIO, only used inside the mutex.
unsafe impl Send for Audio {}

/// RX FIFO level that raises the I2S0 interrupt (FIFO depth 8): every 4 words ≈ 10 µs.
const I2S_IRQ_DEPTH: u32 = 4;

// TRLC-LINKS: REQ-FW-006
fn audio<R>(f: impl FnOnce(&mut Bridge, &I2s) -> R) -> Option<R> {
    cortex_m::interrupt::free(|cs| {
        AUDIO
            .borrow(cs)
            .borrow_mut()
            .as_mut()
            .map(|a| f(&mut a.0, &a.1))
    })
}

/// The I2S0 RX FIFO level interrupt on or off (and its NVIC line).
// TRLC-LINKS: REQ-FW-006
fn i2s0_irq(on: bool) {
    if on {
        I2s::i2s0().enable_irq(FifoLevels {
            rx: true,
            tx: false,
            rx_depth: I2S_IRQ_DEPTH,
            tx_depth: 0,
        });
        // SAFETY: the handler only touches AUDIO through its mutex.
        unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::I2S0_OR_I2S1_OR_QEI) };
    } else {
        I2s::i2s0().disable_irq();
        cortex_m::peripheral::NVIC::mask(pac::Interrupt::I2S0_OR_I2S1_OR_QEI);
    }
}

/// I2S0 FIFO interrupt.
#[interrupt]
// TRLC-LINKS: REQ-FW-006
// ENGMODEL-LINKS: IF-FW-USB-AUDIO, DO-FW-USB-STREAM
fn I2S0_OR_I2S1_OR_QEI() {
    // exchange every word the FIFO holds (lock step: I2S0 sends on the clocks it receives, spec 05 §3.2)
    audio(|b, i| {
        while i.rx_level() > 0 {
            let w = i.read();
            i.write(b.word(w));
        }
    });
}

#[repr(C, align(32))]
struct Buf<const N: usize>([u8; N]);
static mut EP0: Buf<512> = Buf([0; 512]);
static mut MIDI_RX: Buf<512> = Buf([0; 512]);
static mut MIDI_TX: Buf<512> = Buf([0; 512]);
static mut AUDIO_RX: Buf<256> = Buf([0; 256]);
static mut AUDIO_TX: Buf<256> = Buf([0; 256]);
static mut CBW: Buf<64> = Buf([0; 64]);
static mut RESP: Buf<64> = Buf([0; 64]);

// TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083
fn buf<const N: usize>(b: *mut Buf<N>) -> &'static mut [u8; N] {
    // SAFETY: each buffer belongs to one endpoint of this single-threaded loop.
    unsafe { &mut (*b).0 }
}

/// Editor frames up to this size are received in one transfer (editor-protocol §1).
const EDITOR_RX_MAX: usize = 20 * 1024;

/// Every transfer fits in one descriptor of the controller; [`State::start`] would refuse it.
const _: () = {
    assert!((shared::MSC_MAX_SECTORS * msc::SECTOR) as usize <= max_transfer(shared::MSC));
    assert!(EDITOR_RX_MAX <= max_transfer(shared::EDITOR_RX));
    assert!(ohep::MAX_FRAME <= max_transfer(shared::EDITOR_TX));
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum MscPhase {
    Idle,
    DataIn,
    Reading {
        lba: u32,
        left: u32,
        waiting: bool,
    },
    Writing {
        lba: u32,
        left: u32,
        chunk: u32,
        waiting: bool,
    },
    Status,
    /// The command was none: both endpoints stay stalled until the computer resets the drive (BOT
    /// §6.6.1).
    Broken,
}

struct State {
    usb: Usb0,
    dev: Device,
    mps: u16,
    editor_busy: bool,
    midi_tx_busy: bool,
    midi_queue: [u8; 256],
    midi_len: usize,
    audio_out_on: bool,
    audio_in_on: bool,
    in_phase: u32,
    /// I2S0 interrupt currently enabled (USB audio streaming in either direction).
    i2s_on: bool,
    msc: Msc,
    msc_phase: MscPhase,
    /// The M4 has a sector request, and with it the buffer `shared::MSC`.
    msc_asked: bool,
    msc_tag: u32,
    msc_residue: u32,
    csw: [u8; msc::CSW_LEN],
    /// The computer ejected the medium: tell the M4 once the CSW has gone out (it then
    /// re-enumerates, which would otherwise cut the status phase).
    eject_pending: bool,
    /// The update pipe's state; it outlives a change of the mode.
    pipe: M0Pipe,
}

// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
// ENGMODEL-LINKS: IF-FW-MAILBOX, DO-FW-MAILBOX-MESSAGE
fn send(mb: &Mailbox, ty: u16, p: &[u8]) {
    for _ in 0..10_000 {
        if mb.send(MbDir::M0ToM4, ty, p).is_ok() {
            break;
        }
    }
    reset::signal_other_core();
}

impl State {
    // TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083, REQ-FW-084
    fn new(mode: Mode, serial: u32, pipe: M0Pipe) -> Self {
        // SAFETY: USB_MEM is handed to the driver once.
        let mem = unsafe { &mut *(&raw mut USB_MEM) };
        let mut u = Usb0::new(mem);
        u.connect(false);
        State {
            usb: u,
            dev: Device::new(mode, serial),
            mps: 512,
            editor_busy: false,
            midi_tx_busy: false,
            midi_queue: [0; 256],
            midi_len: 0,
            audio_out_on: false,
            audio_in_on: false,
            in_phase: 0,
            i2s_on: false,
            msc: Msc::new(DRIVE_SECTORS),
            msc_phase: MscPhase::Idle,
            msc_asked: false,
            msc_tag: 0,
            msc_residue: 0,
            csw: [0; msc::CSW_LEN],
            eject_pending: false,
            pipe,
        }
    }

    /// Start a transfer. One longer than the controller can carry stalls the endpoint: the computer then
    /// reports an error, instead of taking wrong data for good.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-469
    fn start(&mut self, at: Ep, addr: u32, len: usize) {
        if self.usb.start(at, addr, len) == Err(StartError::TooLong) {
            self.usb.stall(at.num, at.dir);
        }
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083
    fn setup(&mut self, raw: [u8; 8], mb: &Mailbox) {
        let s = Setup::parse(&raw);
        let b = buf(&raw mut EP0);
        let addr = b.as_ptr() as u32;
        match self.dev.setup(&s, b) {
            Reply::Data(n) => {
                self.start(Ep::new(0, Dir::In), addr, n);
                self.start(Ep::new(0, Dir::Out), addr, 0);
            }
            Reply::Receive(n) => {
                self.start(Ep::new(0, Dir::Out), addr, n);
                self.start(Ep::new(0, Dir::In), addr, 0);
            }
            Reply::Stall => self.usb.stall(0, Dir::In),
            r => {
                self.apply(r, mb);
                self.start(Ep::new(0, Dir::In), addr, 0);
            }
        }
    }

    /// The effect of a request answered with a zero-length status IN, before that status.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083
    fn apply(&mut self, r: Reply, mb: &Mailbox) {
        match r {
            Reply::SetAddress(a) => self.usb.set_address(a),
            Reply::Configure(c) => self.configure(c, mb),
            Reply::Interface { interface, alt } => self.interface(interface, alt),
            Reply::ClearHalt(ep) => self.clear_halt(ep),
            Reply::DriveReset => self.drive_reset(),
            _ => {} // Ack
        }
    }

    /// The computer releases the endpoint with address `ep`.
    // TRLC-LINKS: REQ-FW-471
    fn clear_halt(&mut self, ep: u8) {
        let dir = if ep & 0x80 != 0 { Dir::In } else { Dir::Out };
        let num = ep & 0x0F;
        if (1..6).contains(&num) && self.msc_phase != MscPhase::Broken {
            self.usb.clear_halt(Ep::new(num, dir));
        }
    }

    /// Bulk-Only Mass Storage Reset: the next transfer is a command, whatever was under way.
    // TRLC-LINKS: REQ-FW-471
    fn drive_reset(&mut self) {
        self.usb.disable_ep(1, Dir::Out);
        self.usb.disable_ep(1, Dir::In);
        self.open_drive();
    }

    // TRLC-LINKS: REQ-FW-083, REQ-FW-471
    fn open_drive(&mut self) {
        self.msc_phase = MscPhase::Idle;
        self.bulk_pair(1, false);
        // the M4 may still read the buffer for a command that ended here: then its answer arms
        if !self.msc_asked {
            self.arm_cbw();
        }
    }

    /// Enable bulk endpoint `ep` in both directions (OUT first) at the current max packet size;
    /// `empty_end`: see [`EpConfig`].
    // TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083
    fn bulk_pair(&mut self, ep: u8, empty_end: bool) {
        for dir in [Dir::Out, Dir::In] {
            let c = EpConfig::bulk(self.mps);
            self.usb
                .configure_ep(Ep::new(ep, dir), EpConfig { empty_end, ..c });
        }
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083, REQ-FW-472
    fn configure(&mut self, c: u8, mb: &Mailbox) {
        let hs = self.dev.speed == Speed::High;
        self.mps = if hs { 512 } else { 64 };
        // what was on its way never ends: nobody else says that these are free again
        self.midi_tx_busy = false;
        self.midi_len = 0;
        (self.audio_out_on, self.audio_in_on) = (false, false);
        for ep in 1..6 {
            self.usb.disable_ep(ep, Dir::Out);
            self.usb.disable_ep(ep, Dir::In);
        }
        if self.dev.mode == Mode::Update {
            if c == 1 {
                self.bulk_pair(1, true);
            }
            self.pipe.usb_event(c == 1);
            return;
        }
        if c != 1 {
            return;
        }
        match self.dev.mode {
            Mode::Normal => {
                self.bulk_pair(4, false);
                // a frame of whole packets ends with an empty one (editor-protocol §2.1)
                self.bulk_pair(5, true);
                self.arm_midi();
                self.arm_editor();
            }
            Mode::Drive => {
                self.open_drive();
            }
            Mode::Update => {}
        }
        send(mb, mbox::USB_STATE, &[mbox::usb_state::CONFIGURED]);
    }

    // TRLC-LINKS: REQ-FW-006
    // ENGMODEL-LINKS: IF-FW-USB-AUDIO
    fn interface(&mut self, i: u8, alt: u8) {
        if self.dev.mode != Mode::Normal {
            return;
        }
        let (ep, dir) = match i {
            usb::IF_AUDIO_OUT => (3, Dir::Out),
            usb::IF_AUDIO_IN => (3, Dir::In),
            _ => return,
        };
        if alt == 1 {
            self.usb.configure_ep(
                Ep::new(ep, dir),
                EpConfig {
                    ty: EpType::Iso,
                    mult: 1,
                    ..EpConfig::bulk(usb::AUDIO_MAX_PACKET)
                },
            );
        } else {
            self.usb.disable_ep(ep, dir);
        }
        self.stream(dir, alt == 1);
    }

    /// Audio streaming in direction `dir` started (`on`) or stopped.
    // TRLC-LINKS: REQ-FW-006
    fn stream(&mut self, dir: Dir, on: bool) {
        match dir {
            Dir::Out => {
                self.audio_out_on = on;
                if on {
                    self.arm_audio_out();
                }
            }
            Dir::In => {
                self.audio_in_on = on;
                if on {
                    self.send_audio_in();
                }
            }
        }
    }

    // TRLC-LINKS: REQ-FW-006
    fn arm_midi(&mut self) {
        let b = buf(&raw mut MIDI_RX);
        self.start(Ep::new(4, Dir::Out), b.as_ptr() as u32, self.mps as usize);
    }

    /// Bytes of one bulk OUT of the update pipe: a whole transfer at high speed. At full speed
    /// one packet, because a transfer that fills its last 64-byte packet does not end the wait
    /// for more; the M4 puts the packets together.
    // TRLC-LINKS: REQ-FW-041
    fn pipe_out_len(&self) -> usize {
        shared::PIPE_MAX.min(self.mps as usize)
    }

    /// What the update pipe wants of its endpoints.
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL
    fn pipe_act(&mut self, a: PipeAction) {
        match a {
            PipeAction::ArmOut => {
                let n = self.pipe_out_len();
                self.start(Ep::new(1, Dir::Out), shared::PIPE_RX, n);
            }
            PipeAction::SendIn(n) => {
                self.start(Ep::new(1, Dir::In), shared::PIPE_TX, n);
            }
            PipeAction::None => {}
        }
    }

    /// Hand the update pipe's messages to the mailbox as far as it takes them; the rest stays for
    /// the next pass.
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: IF-FW-MAILBOX
    fn pipe_mail(&mut self, mb: &Mailbox) {
        while let Some(m) = self.pipe.next() {
            let p = &mut [0; PAYLOAD_MAX];
            if mb.send(MbDir::M0ToM4, m.ty, m.payload(p)).is_err() {
                return;
            }
            self.pipe.sent();
            reset::signal_other_core();
        }
    }

    /// The next editor frame, unless the M4 still reads the last one: then `EDITOR_RX_DONE` arms it.
    // TRLC-LINKS: REQ-FW-012
    // ENGMODEL-LINKS: IF-FW-EDITOR-PROTOCOL
    fn arm_editor(&mut self) {
        if self.editor_busy {
            return;
        }
        self.start(Ep::new(5, Dir::Out), shared::EDITOR_RX, EDITOR_RX_MAX);
    }

    // TRLC-LINKS: REQ-FW-006
    fn arm_audio_out(&mut self) {
        let b = buf(&raw mut AUDIO_RX);
        self.start(
            Ep::new(3, Dir::Out),
            b.as_ptr() as u32,
            usb::AUDIO_MAX_PACKET as usize,
        );
    }

    /// One microframe of capture: 6 frames, with a 7th every so often would follow the
    /// converter clock; the DSP-side clock is the reference (UAC2 asynchronous), here the
    /// nominal 48 kHz exactly (6 frames per 125 µs).
    // TRLC-LINKS: REQ-FW-006
    // ENGMODEL-LINKS: IF-FW-USB-AUDIO, DO-FW-USB-STREAM
    fn send_audio_in(&mut self) {
        let b = buf(&raw mut AUDIO_TX);
        let mut n = audio(|br, _| br.usb_in(&mut b[..usb::AUDIO_MAX_PACKET as usize])).unwrap_or(0);
        if n == 0 {
            // no capture from the DSP (I2S0 idle): keep the implicit-feedback stream running
            // at the nominal rate with silence
            n = 6 * AFRAME;
            b[..n].fill(0);
        }
        self.in_phase = self.in_phase.wrapping_add(1);
        self.start(Ep::new(3, Dir::In), b.as_ptr() as u32, n);
    }

    /// The I2S0 interrupt runs while USB audio streams in either direction.
    // TRLC-LINKS: REQ-FW-006
    fn update_i2s(&mut self) {
        let on = self.audio_out_on || self.audio_in_on;
        if on != self.i2s_on {
            self.i2s_on = on;
            i2s0_irq(on);
        }
    }

    // TRLC-LINKS: REQ-FW-006
    fn flush_midi(&mut self) {
        if self.midi_tx_busy || self.midi_len == 0 || self.dev.config != 1 {
            return;
        }
        let b = buf(&raw mut MIDI_TX);
        let n = self.midi_len.min(self.mps as usize) & !3;
        b[..n].copy_from_slice(&self.midi_queue[..n]);
        self.midi_queue.copy_within(n..self.midi_len, 0);
        self.midi_len -= n;
        self.midi_tx_busy = true;
        self.start(Ep::new(4, Dir::In), b.as_ptr() as u32, n);
    }

    // ---- mass storage

    // TRLC-LINKS: REQ-FW-083
    fn arm_cbw(&mut self) {
        let b = buf(&raw mut CBW);
        self.start(Ep::new(1, Dir::Out), b.as_ptr() as u32, msc::CBW_LEN);
    }

    // TRLC-LINKS: REQ-FW-083
    fn send_csw(&mut self) {
        self.csw = msc::csw(self.msc_tag, self.msc_residue, self.msc.status);
        self.msc_phase = MscPhase::Status;
        let a = self.csw.as_ptr() as u32;
        self.start(Ep::new(1, Dir::In), a, msc::CSW_LEN);
    }

    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    // ENGMODEL-LINKS: IF-FW-USB-DRIVE
    fn msc_cbw(&mut self, mb: &Mailbox) {
        let (rem, _) = self.usb.remaining(1, Dir::Out);
        let n = msc::CBW_LEN.saturating_sub(rem);
        match msc::Cbw::parse(&buf(&raw mut CBW)[..n]) {
            Some(c) => self.msc_command(&c, mb),
            None => {
                self.msc_phase = MscPhase::Broken;
                self.usb.stall(1, Dir::In);
                self.usb.stall(1, Dir::Out);
            }
        }
    }

    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    // ENGMODEL-LINKS: IF-FW-USB-DRIVE
    fn msc_command(&mut self, c: &msc::Cbw, mb: &Mailbox) {
        self.msc_tag = c.tag;
        self.msc_residue = 0;
        let r = buf(&raw mut RESP);
        match self.msc.command(c, r) {
            Action::DataIn(n) => {
                self.msc_residue = c.length.saturating_sub(n as u32);
                self.msc_phase = MscPhase::DataIn;
                self.start(Ep::new(1, Dir::In), r.as_ptr() as u32, n);
            }
            Action::Status => self.msc_status(c),
            Action::Read { lba, count } => {
                self.msc_phase = MscPhase::Reading {
                    lba,
                    left: count,
                    waiting: false,
                };
                self.msc_read_next(mb);
            }
            Action::Write { lba, count } => {
                let chunk = count.min(shared::MSC_MAX_SECTORS);
                self.msc_phase = MscPhase::Writing {
                    lba,
                    left: count,
                    chunk,
                    waiting: false,
                };
                self.start(
                    Ep::new(1, Dir::Out),
                    shared::MSC,
                    (chunk * msc::SECTOR) as usize,
                );
            }
        }
    }

    /// A command that moves no data.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    fn msc_status(&mut self, c: &msc::Cbw) {
        self.msc_residue = c.length;
        self.eject_pending |= self.msc.ejected;
        if c.length > 0 {
            // the data that the computer waits for, or sends, does not come (BOT §6.7)
            self.usb.stall(1, if c.dir_in { Dir::In } else { Dir::Out });
        }
        self.send_csw();
    }

    // TRLC-LINKS: REQ-FW-083
    // ENGMODEL-LINKS: DO-FW-DRIVE-SECTOR
    fn msc_read_next(&mut self, mb: &Mailbox) {
        if let MscPhase::Reading { lba, left, .. } = self.msc_phase {
            if left == 0 {
                self.send_csw();
                return;
            }
            let n = left.min(shared::MSC_MAX_SECTORS);
            let mut p = [0u8; 8];
            p[..4].copy_from_slice(&lba.to_le_bytes());
            p[4..].copy_from_slice(&n.to_le_bytes());
            self.msc_asked = true;
            send(mb, mbox::MSC_READ, &p);
            self.msc_phase = MscPhase::Reading {
                lba,
                left,
                waiting: true,
            };
        }
    }

    /// The M4 finished a sector request.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-471
    fn msc_done(&mut self, status: u32) {
        self.msc_asked = false;
        match self.msc_phase {
            MscPhase::Reading {
                lba,
                left,
                waiting: true,
            } => self.msc_read_done(status, (lba, left)),
            MscPhase::Writing {
                lba,
                left,
                chunk,
                waiting: true,
            } => self.msc_write_done(status, (lba, left, chunk)),
            MscPhase::Idle if self.dev.config == 1 => self.arm_cbw(),
            _ => {}
        }
    }

    /// Sectors `(lba, left)` (at most one chunk of them) read by the M4: send them.
    // TRLC-LINKS: REQ-FW-083
    // ENGMODEL-LINKS: DO-FW-DRIVE-SECTOR
    fn msc_read_done(&mut self, status: u32, (lba, left): (u32, u32)) {
        let n = left.min(shared::MSC_MAX_SECTORS);
        if status != 0 {
            self.msc.status = 1;
            self.msc.sense = msc::Sense::READ_ERROR;
            self.msc_residue = left * msc::SECTOR;
            // send what the host expects as zeros is not allowed: stall IN; the CSW waits until the
            // host releases it
            self.usb.stall(1, Dir::In);
            self.send_csw();
            return;
        }
        self.msc_phase = MscPhase::Reading {
            lba: lba + n,
            left: left - n,
            waiting: false,
        };
        self.start(Ep::new(1, Dir::In), shared::MSC, (n * msc::SECTOR) as usize);
    }

    /// The chunk of `(lba, left, chunk)` written by the M4: receive the next one, or the CSW.
    // TRLC-LINKS: REQ-FW-083
    // ENGMODEL-LINKS: DO-FW-DRIVE-SECTOR
    fn msc_write_done(&mut self, status: u32, (lba, left, chunk): (u32, u32, u32)) {
        if status != 0 {
            if left > chunk {
                // the computer still sends: stop it, or it waits for ever
                self.usb.stall(1, Dir::Out);
            }
            self.msc_write_failed(left);
            return;
        }
        let (lba, left) = (lba + chunk, left - chunk);
        if left == 0 {
            self.send_csw();
        } else {
            let chunk = left.min(shared::MSC_MAX_SECTORS);
            self.msc_phase = MscPhase::Writing {
                lba,
                left,
                chunk,
                waiting: false,
            };
            self.start(
                Ep::new(1, Dir::Out),
                shared::MSC,
                (chunk * msc::SECTOR) as usize,
            );
        }
    }

    /// End a write whose last `left` sectors are not on the card.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-470, REQ-FW-471
    fn msc_write_failed(&mut self, left: u32) {
        self.msc.status = 1;
        self.msc.sense = msc::Sense::WRITE_FAULT;
        self.msc_residue = left * msc::SECTOR;
        self.send_csw();
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn complete(&mut self, bits: u32, mb: &Mailbox) {
        let d = Done(bits);
        match self.dev.mode {
            Mode::Normal => self.complete_normal(d, mb),
            Mode::Drive => self.complete_drive(d, mb),
            Mode::Update => self.complete_update(d),
        }
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-012
    fn complete_normal(&mut self, d: Done, mb: &Mailbox) {
        if d.out(4) {
            self.midi_received(mb);
        }
        if d.inn(4) {
            self.midi_tx_busy = false;
            self.flush_midi();
        }
        if d.out(5) {
            self.editor_received(mb);
        }
        if d.inn(5) {
            send(mb, mbox::EDITOR_TX_DONE, &[]);
        }
        self.complete_audio(d);
    }

    // TRLC-LINKS: REQ-FW-006
    fn midi_received(&mut self, mb: &Mailbox) {
        let (rem, err) = self.usb.remaining(4, Dir::Out);
        let n = (self.mps as usize).saturating_sub(rem) & !3;
        if err == 0 && n > 0 {
            send(mb, mbox::MIDI_IN, &buf(&raw mut MIDI_RX)[..n]);
        }
        self.arm_midi();
    }

    // TRLC-LINKS: REQ-FW-012
    // ENGMODEL-LINKS: IF-FW-EDITOR-PROTOCOL
    fn editor_received(&mut self, mb: &Mailbox) {
        let (rem, err) = self.usb.remaining(5, Dir::Out);
        let n = EDITOR_RX_MAX.saturating_sub(rem);
        if err == 0 && n >= 20 {
            // the M4 answers EDITOR_RX_DONE when the buffer is free again
            self.editor_busy = true;
            send(mb, mbox::EDITOR_RX, &(n as u32).to_le_bytes());
        } else {
            self.arm_editor();
        }
    }

    // TRLC-LINKS: REQ-FW-006
    // ENGMODEL-LINKS: IF-FW-USB-AUDIO, DO-FW-USB-STREAM, FLOW-FW-USB
    fn complete_audio(&mut self, d: Done) {
        if d.out(3) && self.audio_out_on {
            let (rem, err) = self.usb.remaining(3, Dir::Out);
            let n = (usb::AUDIO_MAX_PACKET as usize).saturating_sub(rem);
            if err == 0 {
                let pkt = &buf(&raw mut AUDIO_RX)[..n];
                audio(|br, _| br.usb_out(pkt));
            }
            self.arm_audio_out();
        }
        if d.inn(3) && self.audio_in_on {
            self.send_audio_in();
        }
    }

    // TRLC-LINKS: REQ-FW-083
    fn complete_drive(&mut self, d: Done, mb: &Mailbox) {
        if d.out(1) {
            self.msc_out_done(mb);
        }
        if d.inn(1) {
            self.msc_in_done(mb);
        }
    }

    /// Bulk OUT done: a chunk of write data (hand it to the M4) or a CBW. A chunk that did not arrive
    /// whole is not written: the rest of the buffer holds the data of an earlier one.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-470
    // ENGMODEL-LINKS: DO-FW-DRIVE-SECTOR
    fn msc_out_done(&mut self, mb: &Mailbox) {
        match self.msc_phase {
            MscPhase::Writing {
                lba,
                left,
                chunk,
                waiting: false,
            } => {
                if self.usb.remaining(1, Dir::Out) != (0, 0) {
                    self.msc_write_failed(left);
                    return;
                }
                let mut p = [0u8; 8];
                p[..4].copy_from_slice(&lba.to_le_bytes());
                p[4..].copy_from_slice(&chunk.to_le_bytes());
                self.msc_asked = true;
                send(mb, mbox::MSC_WRITE, &p);
                self.msc_phase = MscPhase::Writing {
                    lba,
                    left,
                    chunk,
                    waiting: true,
                };
            }
            _ => self.msc_cbw(mb),
        }
    }

    /// Bulk IN done: response data, read data or the CSW.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-085
    fn msc_in_done(&mut self, mb: &Mailbox) {
        match self.msc_phase {
            MscPhase::DataIn => self.send_csw(),
            MscPhase::Reading { waiting: false, .. } => self.msc_read_next(mb),
            MscPhase::Status => {
                self.msc_phase = MscPhase::Idle;
                if self.eject_pending {
                    self.eject_pending = false;
                    send(mb, mbox::MSC_EJECT, &[]);
                } else {
                    self.arm_cbw();
                }
            }
            _ => {}
        }
    }

    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL, FLOW-FW-UPDATE
    fn complete_update(&mut self, d: Done) {
        // a transfer that is still active did not complete: the event is of one before a flush
        if d.out(1) && !self.usb.busy(1, Dir::Out) {
            let (rem, err) = self.usb.remaining(1, Dir::Out);
            let armed = self.pipe_out_len();
            let n = armed.saturating_sub(rem);
            let more = n == armed && armed < shared::PIPE_MAX;
            let a = self.pipe.out_done(err == 0, n, more);
            self.pipe_act(a);
        }
        if d.inn(1) && !self.usb.busy(1, Dir::In) {
            self.pipe.in_done();
        }
    }

    /// A mailbox message from the M4 to a running USB device.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    // ENGMODEL-LINKS: IF-FW-MAILBOX, DO-FW-MAILBOX-MESSAGE
    fn message(&mut self, ty: u16, d: &[u8]) {
        match ty {
            mbox::MIDI_OUT => self.queue_midi(d),
            mbox::EDITOR_TX | mbox::MSC_DONE if d.len() == 4 => self.word_message(ty, le32(d)),
            mbox::PIPE_RX_DONE | mbox::PIPE_TX if self.dev.mode == Mode::Update => {
                let a = self.pipe.on_message(ty, d);
                self.pipe_act(a);
            }
            mbox::EDITOR_RX_DONE => self.editor_returned(),
            _ => {}
        }
    }

    /// The M4 has read what an editor sent.
    // TRLC-LINKS: REQ-FW-012
    fn editor_returned(&mut self) {
        let was_busy = core::mem::take(&mut self.editor_busy);
        if was_busy && self.dev.mode == Mode::Normal && self.dev.config == 1 {
            self.arm_editor();
        }
    }

    /// The messages whose payload is one word `w`.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn word_message(&mut self, ty: u16, w: u32) {
        match ty {
            mbox::EDITOR_TX => self.start(Ep::new(5, Dir::In), shared::EDITOR_TX, w as usize),
            _ => self.msc_done(w),
        }
    }

    /// MIDI from the M4: queue what fits (whole 4-byte events) and send.
    // TRLC-LINKS: REQ-FW-006
    fn queue_midi(&mut self, d: &[u8]) {
        let room = self.midi_queue.len() - self.midi_len;
        let k = (d.len() & !3).min(room & !3);
        self.midi_queue[self.midi_len..self.midi_len + k].copy_from_slice(&d[..k]);
        self.midi_len += k;
        self.flush_midi();
    }

    /// One pass of the USB driver.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083, REQ-FW-012
    // ENGMODEL-LINKS: FLOW-FW-USB
    fn poll(&mut self, mb: &Mailbox) {
        self.update_i2s();
        match self.usb.poll() {
            Event::Reset => {
                // speed is known after the port change that follows the reset
                self.dev.reset(Speed::Full);
                if self.dev.mode == Mode::Update {
                    self.pipe.usb_event(false);
                } else {
                    send(mb, mbox::USB_STATE, &[mbox::usb_state::RESET]);
                }
            }
            Event::PortChange { high_speed } => {
                self.dev.speed = if high_speed { Speed::High } else { Speed::Full };
            }
            Event::Setup(raw) => self.setup(raw, mb),
            Event::Complete(bits) => self.complete(bits, mb),
            Event::Suspend => {}
            Event::None => {}
        }
        self.pipe_mail(mb);
    }
}

/// The endpoints of a transfer-complete event: OUT endpoints in bits 0–15, IN in 16–31.
#[derive(Clone, Copy)]
struct Done(u32);

impl Done {
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn out(self, ep: u8) -> bool {
        self.0 & (1 << ep) != 0
    }
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn inn(self, ep: u8) -> bool {
        self.0 & (1 << (16 + ep)) != 0
    }
}

/// The little-endian word at the start of a message.
// TRLC-LINKS: REQ-FW-012, REQ-FW-041, REQ-FW-083
fn le32(d: &[u8]) -> u32 {
    u32::from_le_bytes([d[0], d[1], d[2], d[3]])
}

/// The M0 side: the USB device once the M4 has sent the serial number.
struct M0 {
    st: Option<State>,
    serial: u32,
}

impl M0 {
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    // ENGMODEL-LINKS: IF-FW-MAILBOX
    fn on_message(&mut self, ty: u16, d: &[u8]) {
        match ty {
            mbox::SERIAL if d.len() == 4 && self.st.is_none() => {
                self.serial = le32(d);
                self.st = Some(State::new(Mode::Normal, self.serial, M0Pipe::default()));
            }
            mbox::USB_MODE if d.len() == 1 => self.switch_mode(d[0]),
            _ => {
                if let Some(s) = self.st.as_mut() {
                    s.message(ty, d);
                }
            }
        }
    }

    /// Re-enumerate in another mode: disconnect, wait, start again.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-041, REQ-FW-083
    fn switch_mode(&mut self, m: u8) {
        let mode = match m {
            mbox::usb_mode::DRIVE => Mode::Drive,
            mbox::usb_mode::UPDATE => Mode::Update,
            _ => Mode::Normal,
        };
        let mut pipe = M0Pipe::default();
        if let Some(mut s) = self.st.take() {
            s.usb.disconnect();
            pipe = s.pipe;
        }
        for _ in 0..200_000 {
            cortex_m::asm::nop();
        }
        self.st = Some(State::new(mode, self.serial, pipe));
    }
}

#[entry]
// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
fn main() -> ! {
    // SAFETY: both images leave the top 4 KiB of AHB SRAM to the mailbox.
    let mb = unsafe { Mailbox::at_base() };
    // SAFETY: fixed MMIO block; the M0 clears only its own event latch.
    let creg = unsafe { &*pac::Creg::ptr() };
    while !mb.is_initialised() {}
    send(&mb, mbox::HELLO, b"ohfw-m0");
    let mut rx = [0u8; 256];
    let mut m0 = M0 {
        st: None,
        serial: 0,
    };
    cortex_m::interrupt::free(|cs| {
        AUDIO
            .borrow(cs)
            .replace(Some(Audio(Bridge::new(), I2s::i2s0())))
    });
    loop {
        reset::m0_clear_m4_event(creg);
        mb.beat();
        let mut any = false;
        while let Ok(Some((ty, n))) = mb.recv(MbDir::M4ToM0, &mut rx) {
            any = true;
            let n = n.min(rx.len());
            m0.on_message(ty, &rx[..n]);
        }
        if let Some(s) = m0.st.as_mut() {
            s.poll(&mb);
            any = true;
        }
        if !any {
            cortex_m::asm::wfe();
        }
    }
}

/// Leave a fault record for the M4 (`shared::M0_FAULT`; the M4 logs it and counts it in its
/// status line) instead of going silent. Shared SDRAM, not the mailbox: the mailbox may be what
/// faulted.
/// `regs`: pc, lr and xPSR of the fault.
fn report_fault(kind: u32, [pc, lr, xpsr]: [u32; 3]) {
    let w = shared::M0_FAULT as *mut u32;
    for (i, v) in [kind, pc, lr, xpsr].into_iter().enumerate() {
        // SAFETY: the fault record words in the shared SDRAM area, owned by this core while
        // the magic is not set; the M4 reads them only after it sees the magic.
        unsafe { core::ptr::write_volatile(w.add(1 + i), v) };
    }
    cortex_m::asm::dmb();
    // SAFETY: as above; the magic is written last.
    unsafe { core::ptr::write_volatile(w, shared::FAULT_MAGIC) };
    reset::signal_other_core();
}

#[cortex_m_rt::exception]
unsafe fn HardFault(ef: &cortex_m_rt::ExceptionFrame) -> ! {
    report_fault(shared::FAULT_HARD, [ef.pc(), ef.lr(), ef.xpsr()]);
    loop {
        cortex_m::asm::wfe();
    }
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    report_fault(shared::FAULT_PANIC, [0, 0, 0]);
    loop {
        cortex_m::asm::wfe();
    }
}
