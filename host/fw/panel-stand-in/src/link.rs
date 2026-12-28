// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The panel's end of the link to the host (spec 06 §3, §4): each side inverts its ready line when it may
//! be sent one more message.
use crate::pin;
use helixlt_bsp::panel_link::{Handshake, Message, Receiver, HEADER_LEN, MAX_PAYLOAD};
use helixlt_bsp::panel_pins::{HOST_READY, PANEL_READY};
use lpc40xx_hal::gpio::Pin;
use lpc40xx_hal::pac;
use lpc40xx_hal::uart::{Divisor, Uart0};

/// A message that has begun is given up after this time without a byte.
const TIMEOUT_US: u32 = 50_000;
/// Bytes that wait to be sent, a message each.
const QUEUE: usize = 32;

/// A message as it goes out: its bytes and how many they are.
type Bytes = ([u8; HEADER_LEN + MAX_PAYLOAD], usize);

/// Messages in the form of the link that mean nothing: a type that does not exist, a switch value that does
/// not exist, a text that is not READY, more bytes than a message may have, none at all.
const NONSENSE: [(u32, u32, u8); 5] = [
    (8, 7, 0x55),
    (8, 1, 0xFF),
    (9, 0, b'X'),
    (200, 1, 1),
    (0, 1, 0),
];
/// Bytes that come without permission and are no message.
const NOISE: [u8; 13] = [0xFF; 13];

pub struct Link {
    uart: Uart0,
    ready: Pin,
    host_ready: Pin,
    sending: Handshake,
    receiving: Handshake,
    receiver: Receiver,
    last_byte: u32,
    queue: [Bytes; QUEUE],
    first: usize,
    len: usize,
    /// Bytes of the first message that have gone out.
    sent: usize,
    noise: usize,
}

// TRLC-LINKS: REQ-FW-024, REQ-FW-067
fn nonsense((len, ty, fill): (u32, u32, u8)) -> Bytes {
    let mut b = [fill; HEADER_LEN + MAX_PAYLOAD];
    b[..4].copy_from_slice(&len.to_le_bytes());
    b[4..8].copy_from_slice(&ty.to_le_bytes());
    (b, HEADER_LEN + (len as usize).min(MAX_PAYLOAD))
}

impl Link {
    /// The host may send one message from now on.
    // TRLC-LINKS: REQ-FW-024
    pub fn start(uart: pac::Uart0) -> Link {
        let mut receiving = Handshake::new();
        Link {
            uart: Uart0::new(uart, Divisor::PANEL_LINK_96MHZ),
            ready: pin(PANEL_READY).into_output(receiving.begin_receive()),
            host_ready: pin(HOST_READY).into_input(),
            sending: Handshake::new(),
            receiving,
            receiver: Receiver::new(),
            last_byte: 0,
            queue: [([0; HEADER_LEN + MAX_PAYLOAD], 0); QUEUE],
            first: 0,
            len: 0,
            sent: 0,
            noise: 0,
        }
    }

    // TRLC-LINKS: REQ-FW-024
    pub fn send(&mut self, m: Message) {
        let mut b = [0; HEADER_LEN + MAX_PAYLOAD];
        let n = m.encode(&mut b);
        self.push((b, n));
    }

    /// What is too much is lost.
    // TRLC-LINKS: REQ-FW-024
    fn push(&mut self, b: Bytes) {
        if self.len < QUEUE {
            self.queue[(self.first + self.len) % QUEUE] = b;
            self.len += 1;
        }
    }

    /// Send what means nothing.
    // TRLC-LINKS: REQ-FW-024, REQ-FW-067
    pub fn spoil(&mut self) {
        NONSENSE
            .map(nonsense)
            .into_iter()
            .for_each(|b| self.push(b));
        self.noise = NOISE.len();
    }

    /// Put bytes of the first message out, as far as there is room.
    // TRLC-LINKS: REQ-FW-024
    pub fn run(&mut self) {
        if self.len == 0 {
            return self.make_noise();
        }
        let (bytes, n) = &self.queue[self.first];
        if self.sent == 0 && !self.sending.may_send(self.host_ready.read()) {
            return;
        }
        while self.sent < *n && self.uart.try_write(bytes[self.sent]) {
            self.sent += 1;
        }
        if self.sent == *n {
            self.sending.sent();
            self.sent = 0;
            self.first = (self.first + 1) % QUEUE;
            self.len -= 1;
        }
    }

    /// Without asking the host.
    // TRLC-LINKS: REQ-FW-024, REQ-FW-067
    fn make_noise(&mut self) {
        while self.noise > 0 && self.uart.try_write(NOISE[self.noise - 1]) {
            self.noise -= 1;
        }
    }

    /// A message of the host that is complete.
    // TRLC-LINKS: REQ-FW-024
    pub fn receive(&mut self, now: u32) -> Option<Message> {
        while let Some(b) = self.uart.try_read() {
            self.last_byte = now;
            if let Some(f) = self.receiver.push(b) {
                let m = Message::decode(f.ty, f.payload);
                self.ready.write(self.receiving.begin_receive());
                return m.ok();
            }
        }
        if self.receiver.in_frame() && now.wrapping_sub(self.last_byte) > TIMEOUT_US {
            self.receiver.timeout();
        }
        None
    }
}
