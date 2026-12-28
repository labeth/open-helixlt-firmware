// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M0
//! The update pipe between the M0 (USB) and the M4 (service): message payloads and the M0's side.
//!
//! Two buffers are shared, one per direction. A USB reset or a new configuration takes both away
//! from whoever has them, so each such event starts a new generation:
//!
//! - the M0 stops the endpoints, counts the generation up and reports it (`USB_STATE`);
//! - the M4 drops its streams and transfers and answers `PIPE_RX_DONE` with the new generation
//!   once it no longer reads the buffer; only then the M0 arms bulk OUT;
//! - a message of an older generation is ignored on both sides.
//!
//! No message is lost: what the full mailbox does not take stays here and is offered again. There
//! is at most one of each kind, because the other side answers before the next.
use crate::mbox;

/// Largest payload of a pipe message.
pub const PAYLOAD_MAX: usize = 12;
/// `PIPE_RX` flag: the packet was full, so the rest of a message may follow in the next one.
pub const RX_MORE: u32 = 1;

/// A mailbox message: type and payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Msg {
    pub ty: u16,
    words: [u32; 3],
    n: usize,
}

impl Msg {
    // TRLC-LINKS: REQ-FW-041
    fn new<const N: usize>(ty: u16, w: [u32; N]) -> Self {
        let mut words = [0; 3];
        for (d, s) in words.iter_mut().zip(w) {
            *d = s;
        }
        Msg {
            ty,
            words,
            n: N.min(3),
        }
    }

    /// The payload bytes in `buf`.
    // TRLC-LINKS: REQ-FW-041
    pub fn payload<'a>(&self, buf: &'a mut [u8; PAYLOAD_MAX]) -> &'a [u8] {
        let (whole, _) = buf.as_chunks_mut::<4>();
        for (d, w) in whole.iter_mut().zip(self.words) {
            *d = w.to_le_bytes();
        }
        buf.get(..self.n.saturating_mul(4)).unwrap_or_default()
    }

    /// USB is in `state` ([`mbox::usb_state`]).
    // TRLC-LINKS: REQ-FW-041
    pub fn usb_state(state: u8, gen: u32) -> Self {
        Self::new(mbox::USB_STATE, [u32::from(state), gen])
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn rx(len: usize, gen: u32, flags: u32) -> Self {
        Self::new(mbox::PIPE_RX, [len as u32, gen, flags])
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn tx(len: usize, gen: u32) -> Self {
        Self::new(mbox::PIPE_TX, [len as u32, gen])
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn rx_done(gen: u32) -> Self {
        Self::new(mbox::PIPE_RX_DONE, [gen])
    }
    // TRLC-LINKS: REQ-FW-041
    pub fn tx_done(gen: u32) -> Self {
        Self::new(mbox::PIPE_TX_DONE, [gen])
    }
}

/// Word `i` of a payload.
// TRLC-LINKS: REQ-FW-041
pub fn word(p: &[u8], i: usize) -> Option<u32> {
    let (whole, _) = p.as_chunks::<4>();
    whole.get(i).map(|w| u32::from_le_bytes(*w))
}

/// What the M0 does with its endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Arm bulk OUT with the whole of `PIPE_RX`.
    ArmOut,
    /// Send this many bytes of `PIPE_TX` on bulk IN.
    SendIn(usize),
}

/// The M0's side. The generation outlives a change of the USB mode.
#[derive(Clone, Copy, Debug, Default)]
pub struct M0Pipe {
    gen: u32,
    configured: bool,
    /// Bulk OUT is armed, or its data are with the M4.
    out_taken: bool,
    in_busy: bool,
    state_msg: Option<Msg>,
    rx_msg: Option<Msg>,
    tx_msg: Option<Msg>,
}

impl M0Pipe {
    /// USB reset (`configured` false) or SET_CONFIGURATION, after the endpoints were stopped.
    // TRLC-LINKS: REQ-FW-041
    pub fn usb_event(&mut self, configured: bool) {
        let gen = self.gen.wrapping_add(1);
        let state = if configured {
            mbox::usb_state::CONFIGURED
        } else {
            mbox::usb_state::RESET
        };
        *self = M0Pipe {
            gen,
            configured,
            state_msg: Some(Msg::usb_state(state, gen)),
            ..M0Pipe::default()
        };
    }

    /// Bulk OUT finished with `len` bytes; `more`: the last packet was full and the buffer is not.
    // TRLC-LINKS: REQ-FW-041
    pub fn out_done(&mut self, ok: bool, len: usize, more: bool) -> Action {
        if !self.configured || !self.out_taken {
            return Action::None;
        }
        if !ok {
            return Action::ArmOut;
        }
        self.rx_msg = Some(Msg::rx(len, self.gen, if more { RX_MORE } else { 0 }));
        Action::None
    }

    /// Bulk IN finished.
    // TRLC-LINKS: REQ-FW-041
    pub fn in_done(&mut self) {
        if core::mem::take(&mut self.in_busy) {
            self.tx_msg = Some(Msg::tx_done(self.gen));
        }
    }

    /// A message from the M4.
    // TRLC-LINKS: REQ-FW-041
    pub fn on_message(&mut self, ty: u16, p: &[u8]) -> Action {
        let current = |i| self.configured && word(p, i) == Some(self.gen);
        match ty {
            mbox::PIPE_RX_DONE if current(0) && self.rx_msg.is_none() => {
                self.out_taken = true;
                Action::ArmOut
            }
            mbox::PIPE_TX if current(1) && !self.in_busy => {
                self.in_busy = true;
                let len = word(p, 0).map_or(0, |n| n as usize);
                Action::SendIn(len.min(mbox::shared::PIPE_MAX))
            }
            _ => Action::None,
        }
    }

    /// The next message for the M4; the state first, so that the M4 knows the generation of the
    /// others. Take it off with [`Self::sent`] once the mailbox has it.
    // TRLC-LINKS: REQ-FW-041
    pub fn next(&self) -> Option<Msg> {
        self.state_msg.or(self.rx_msg).or(self.tx_msg)
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn sent(&mut self) {
        let slots = [&mut self.state_msg, &mut self.rx_msg, &mut self.tx_msg];
        if let Some(s) = slots.into_iter().find(|s| s.is_some()) {
            *s = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every message kind goes out once, the state first; a full mailbox loses none.
    #[test]
    // TRLC-LINKS: REQ-FW-041
    fn messages_wait_until_they_are_sent() {
        let mut m = M0Pipe::default();
        assert!(m.next().is_none());
        m.usb_event(true);
        let done = Msg::rx_done(1);
        let mut buf = [0; PAYLOAD_MAX];
        assert_eq!(
            m.on_message(done.ty, done.payload(&mut buf)),
            Action::ArmOut
        );
        assert_eq!(m.out_done(true, 64, true), Action::None);
        let tx = Msg::tx(600, 1);
        let send = m.on_message(tx.ty, tx.payload(&mut buf));
        assert_eq!(send, Action::SendIn(mbox::shared::PIPE_MAX), "bounded");
        m.in_done();
        let want = [
            Msg::usb_state(mbox::usb_state::CONFIGURED, 1),
            Msg::rx(64, 1, RX_MORE),
            Msg::tx_done(1),
        ];
        for w in want {
            assert_eq!((m.next(), m.next()), (Some(w), Some(w)));
            m.sent();
        }
        assert!(m.next().is_none());
    }

    /// A new generation drops what belonged to the old one; nothing is armed before the M4 answers.
    #[test]
    // TRLC-LINKS: REQ-FW-041
    fn a_new_generation_drops_the_old_messages() {
        let mut m = M0Pipe::default();
        let mut buf = [0; PAYLOAD_MAX];
        m.usb_event(true);
        m.on_message(mbox::PIPE_RX_DONE, Msg::rx_done(1).payload(&mut buf));
        m.out_done(true, 8, false);
        m.usb_event(false);
        assert_eq!(m.next(), Some(Msg::usb_state(mbox::usb_state::RESET, 2)));
        m.sent();
        assert!(m.next().is_none());
        assert_eq!(m.out_done(true, 8, false), Action::None, "late completion");
        for (gen, want) in [(1, Action::None), (3, Action::ArmOut)] {
            m.usb_event(true);
            m.gen = 3;
            let p = Msg::rx_done(gen);
            assert_eq!(m.on_message(p.ty, p.payload(&mut buf)), want);
        }
    }
}
