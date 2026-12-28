// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The M4's side of the update pipe between the cores ([`ohfw_proto::pipelink`]): bulk transfers
//! to and from the message pipe, over mailbox messages that the mailbox may not take at once.
use crate::pipe::{Device, Outbox};
use crate::store::PartStore;
use ohfw_proto::mbox::{self, usb_state};
use ohfw_proto::pipelink::{word, Msg, RX_MORE};

/// The way to the M0.
pub trait ToM0 {
    /// Put a message in the mailbox; false: it is full, nothing was sent.
    fn send(&mut self, m: &Msg) -> bool;
    /// Copy a bulk IN transfer to the shared buffer.
    fn put_in(&mut self, transfer: &[u8]);
}

/// The pipe of one update-mode run and its bulk transfer state.
#[derive(Debug, Default)]
// ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL
pub struct Link {
    pub dev: Device,
    /// IN transfers wait here in order, never replaced or dropped; while it is full the OUT
    /// buffer is not handed back, so the host's OUT stalls (NAK).
    out: Outbox,
    gen: u32,
    configured: bool,
    /// The OUT buffer is ours, to be handed back.
    rx_held: bool,
    /// The IN buffer is the M0's.
    tx_busy: bool,
}

impl Link {
    // TRLC-LINKS: REQ-FW-041
    pub fn new(dev: Device) -> Self {
        Link {
            dev,
            ..Self::default()
        }
    }

    /// A mailbox message from the M0; `rx` is the shared OUT buffer.
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: DO-FW-UPDATE-REQUEST
    pub fn message<S: PartStore>(&mut self, store: &mut S, (ty, p): (u16, &[u8]), rx: &[u8]) {
        match ty {
            mbox::USB_STATE => {
                if let (Some(state), Some(gen)) = (word(p, 0), word(p, 1)) {
                    self.generation(gen, state == u32::from(usb_state::CONFIGURED));
                }
            }
            mbox::PIPE_RX if self.current(p, 1) => {
                let len = word(p, 0).map_or(0, |n| n as usize).min(rx.len());
                let more = word(p, 2).is_some_and(|f| f & RX_MORE != 0);
                let part = rx.get(..len).unwrap_or_default();
                self.dev.receive_part(store, part, more);
                self.rx_held = true;
            }
            mbox::PIPE_TX_DONE if self.current(p, 0) => self.tx_busy = false,
            _ => {}
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn current(&self, p: &[u8], i: usize) -> bool {
        self.configured && word(p, i) == Some(self.gen)
    }

    /// USB was reset or configured: both buffers are free and no stream is left. The partition
    /// state stays.
    // TRLC-LINKS: REQ-FW-041, REQ-FW-042
    fn generation(&mut self, gen: u32, configured: bool) {
        self.dev.usb_reset();
        self.out.clear();
        self.gen = gen;
        self.configured = configured;
        self.tx_busy = false;
        self.rx_held = configured;
    }

    /// Send what is due: the next IN transfer once the last one is out, and the OUT buffer
    /// back once the outbox has room.
    // TRLC-LINKS: REQ-FW-041
    pub fn pump(&mut self, m0: &mut impl ToM0) {
        self.out.collect(&mut self.dev);
        if !self.configured {
            return;
        }
        if let (false, Some(t)) = (self.tx_busy, self.out.front()) {
            m0.put_in(t);
            if m0.send(&Msg::tx(t.len(), self.gen)) {
                self.out.pop();
                self.tx_busy = true;
            }
        }
        if self.rx_held && !self.out.full() && m0.send(&Msg::rx_done(self.gen)) {
            self.rx_held = false;
        }
    }

    /// A cmd 10 was accepted and its reply has left the USB device (or USB is gone): the chip can
    /// be reset.
    // TRLC-LINKS: REQ-FW-041
    pub fn reset_ready(&self) -> bool {
        self.dev.reset && self.dev.drained() && self.out.is_empty() && !self.tx_busy
    }
}
