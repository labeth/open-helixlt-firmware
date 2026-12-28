// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M0
//! Rescue image, Cortex-M0APP side (docs/rescue-image.md §3 step 4, §7): the USB device with
//! the message pipe on interface 0 and nothing else. Packets go to the M4 and transfers come
//! back through the shared block (`ohfw_rescue::link`).
#![no_std]
#![no_main]
#![expect(
    clippy::deref_addrof,
    reason = "statics are reached through &raw mut, never through a &mut to a static mut"
)]

use cortex_m_rt::entry;
use lpc43xx_hal::time;
use lpc43xx_hal::usb::{Dir, Ep, EpConfig, Event, Usb0, UsbMem};
use lpc43xx_pac as _;
use ohfw_proto::usb::{Device, Mode, Reply, Setup, Speed, EP_PIPE_IN, W};
use ohfw_rescue::diag::PRODUCT;
use ohfw_rescue::link::{self, Link, Packet, TRANSFER_MAX};

const PIPE_OUT: Ep = Ep::new(1, Dir::Out);
const PIPE_IN: Ep = Ep::new(1, Dir::In);

static mut USB_MEM: UsbMem = UsbMem::new();

#[repr(C, align(32))]
struct Ep0([u8; 512]);
static mut EP0: Ep0 = Ep0([0; 512]);

// TRLC-LINKS: REQ-FW-041
fn shared() -> &'static Link {
    // SAFETY: the shared words are atomics at an aligned address that both programs leave free
    // (memory.x); every bit pattern is valid.
    unsafe { &*(link::ADDR as *const Link) }
}

struct Pipe {
    usb: Usb0,
    dev: Device,
    link: &'static Link,
    packet: usize,
    /// The endpoint waits for a packet.
    armed: bool,
    /// A transfer to the computer is under way.
    sending: bool,
}

impl Pipe {
    // TRLC-LINKS: REQ-FW-041
    fn setup(&mut self, raw: [u8; 8]) {
        let s = Setup::parse(&raw);
        // SAFETY: only this loop uses the buffer, and the controller only during a transfer
        // on endpoint 0, which a new SETUP has cancelled.
        let b = unsafe { &mut (*(&raw mut EP0)).0 };
        let addr = b.as_ptr() as u32;
        let reply = if (s.rt, s.req, s.value) == (0x80, 6, 0x0302) {
            Reply::Data(product(b).min(usize::from(s.length)))
        } else {
            self.dev.setup(&s, b)
        };
        match reply {
            Reply::Data(n) => {
                // a short answer that is a whole number of packets ends with an empty one
                self.usb.answer_with_empty_end(n < usize::from(s.length));
                self.start(Ep::new(0, Dir::In), addr, n);
                self.start(Ep::new(0, Dir::Out), addr, 0);
                return;
            }
            Reply::Stall | Reply::Receive(_) | Reply::DriveReset => {
                return self.usb.stall(0, Dir::In)
            }
            Reply::SetAddress(a) => self.usb.set_address(a),
            Reply::Configure(c) => self.configure(c),
            Reply::ClearHalt(ep) => self.clear_halt(ep),
            Reply::Ack | Reply::Interface { .. } => {}
        }
        self.usb.answer_with_empty_end(false);
        self.start(Ep::new(0, Dir::In), addr, 0);
    }

    /// Start a transfer; false: it did not start.
    // TRLC-LINKS: REQ-FW-041
    fn start(&mut self, at: Ep, addr: u32, len: usize) -> bool {
        self.usb.start(at, addr, len).is_ok()
    }

    /// A new configuration starts the pipe afresh.
    // TRLC-LINKS: REQ-FW-041
    fn configure(&mut self, c: u8) {
        self.forget();
        for ep in [PIPE_OUT, PIPE_IN] {
            self.usb.disable_ep(ep.num, ep.dir);
        }
        if c == 1 {
            self.packet = if self.dev.speed == Speed::High {
                512
            } else {
                64
            };
            self.enable(PIPE_OUT);
            self.enable(PIPE_IN);
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn enable(&mut self, ep: Ep) {
        let cfg = EpConfig {
            empty_end: true,
            ..EpConfig::bulk(self.packet as u16)
        };
        self.usb.configure_ep(ep, cfg);
    }

    /// The computer starts the data toggle again: so does the endpoint. What is under way on it goes
    /// on.
    // TRLC-LINKS: REQ-FW-041
    fn clear_halt(&mut self, address: u8) {
        if self.dev.config != 1 || address & 0x7F != 1 {
            return;
        }
        let ep = if address == EP_PIPE_IN {
            PIPE_IN
        } else {
            PIPE_OUT
        };
        self.usb.clear_halt(ep);
    }

    /// New generation: no transfer of before counts any more.
    // TRLC-LINKS: REQ-FW-041
    fn forget(&mut self) {
        self.link.new_generation();
        (self.armed, self.sending) = (false, false);
    }

    /// Start what can be started. A buffer that belongs to the M4 is not touched.
    // TRLC-LINKS: REQ-FW-041
    fn start_transfers(&mut self) {
        if self.dev.config != 1 {
            return;
        }
        if !self.armed && self.link.may_receive() {
            self.armed = self.start(PIPE_OUT, link::RX, self.packet);
        }
        if !self.sending {
            if let Some(n) = self.link.to_send() {
                self.sending = self.start(PIPE_IN, link::TX, n);
            }
        }
    }

    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL, FLOW-FW-UPDATE
    fn complete(&mut self, bits: u32) {
        // a transfer that is still active did not complete: the event is of one before a flush
        let ended = |ep: Ep| !self.usb.busy(ep.num, ep.dir);
        let (received, sent) = (ended(PIPE_OUT), ended(PIPE_IN));
        if bits & 1 << 1 != 0 && self.armed && received {
            self.armed = false;
            self.packet_received();
        }
        if bits & 1 << 17 != 0 && self.sending && sent {
            self.sending = false;
            self.link.sent();
            cortex_m::asm::sev();
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn packet_received(&mut self) {
        let (left, error) = self.usb.remaining(PIPE_OUT.num, PIPE_OUT.dir);
        if error != 0 {
            return;
        }
        let len = self.packet.saturating_sub(left);
        self.link.deliver(Packet {
            len,
            more: len == self.packet && len < TRANSFER_MAX,
        });
        cortex_m::asm::sev();
    }

    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: FLOW-FW-USB
    fn poll(&mut self) {
        match self.usb.poll() {
            Event::Reset => {
                // the speed is known after the port change that follows the reset
                self.dev.reset(Speed::Full);
                self.forget();
            }
            Event::PortChange { high_speed } => {
                self.dev.speed = if high_speed { Speed::High } else { Speed::Full };
            }
            Event::Setup(raw) => self.setup(raw),
            Event::Complete(bits) => self.complete(bits),
            Event::Suspend | Event::None => {}
        }
        self.start_transfers();
    }
}

/// The product string descriptor; its length.
// TRLC-LINKS: REQ-FW-041
fn product(out: &mut [u8]) -> usize {
    let mut w = W::new(out);
    w.put(&[(2 + 2 * PRODUCT.len()) as u8, 3]);
    for c in PRODUCT.bytes() {
        w.put(&[c, 0]);
    }
    w.len()
}

#[entry]
// TRLC-LINKS: REQ-FW-041, REQ-FW-045
fn main() -> ! {
    quiet();
    time::set_core_hz(shared().core_hz());
    // SAFETY: the only use of the static.
    let mem = unsafe { &mut *(&raw mut USB_MEM) };
    let Ok(mut usb) = Usb0::try_new(mem) else {
        stop([0; 3]);
    };
    usb.connect(false);
    let mut p = Pipe {
        usb,
        dev: Device::new(Mode::Update, 0),
        link: shared(),
        packet: 64,
        armed: false,
        sending: false,
    };
    loop {
        p.link.beat();
        p.poll();
    }
}

/// This program uses no interrupt: all off and forgotten, whatever ran on this core before.
// TRLC-LINKS: REQ-FW-045
fn quiet() {
    const PENDSTCLR: u32 = 1 << 25;
    const PENDSVCLR: u32 = 1 << 27;
    // SAFETY: nothing uses these registers yet.
    unsafe {
        (*cortex_m::peripheral::SYST::PTR).csr.write(0);
        let nvic = &*cortex_m::peripheral::NVIC::PTR;
        nvic.icer[0].write(u32::MAX);
        nvic.icpr[0].write(u32::MAX);
        let scb = &*cortex_m::peripheral::SCB::PTR;
        scb.icsr.write(PENDSTCLR | PENDSVCLR);
    }
}

/// Leave a record and stop: without the heartbeat the M4 takes over.
// TRLC-LINKS: REQ-FW-045
fn stop(regs: [u32; 3]) -> ! {
    shared().report_fault(regs);
    loop {
        cortex_m::asm::wfe();
    }
}
// TRLC-LINKS: REQ-FW-045
#[cortex_m_rt::exception]
unsafe fn HardFault(ef: &cortex_m_rt::ExceptionFrame) -> ! {
    stop([ef.pc(), ef.lr(), ef.xpsr()])
}
// TRLC-LINKS: REQ-FW-045
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    stop([0; 3])
}
