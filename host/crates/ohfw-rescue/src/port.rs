// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The diagnostics stream beside the update service on the message pipe (docs/rescue-image.md
//! §5): messages to [`PORT`] stay here, all others go on to the update service unchanged.
use crate::diag::{Request, Status, PORT, REQUEST_LEN};
use crate::link::TRANSFER_MAX;
use alloc::vec::Vec;
use ohfw_update::pipe::{pack, Message, Stream, BULK_IN, HDR, HOST_NODE, T_OPEN};

/// One stream. A new open takes its place: the computer that asks last is there.
#[derive(Debug, Default)]
pub struct DiagPort {
    /// Start of a message whose rest is still to come (full speed).
    partial: Vec<u8>,
    stream: Option<Stream>,
    accepted: bool,
}

impl DiagPort {
    /// USB was reset or configured again.
    // TRLC-LINKS: REQ-FW-041
    pub fn usb_reset(&mut self) {
        self.partial.clear();
        self.stream = None;
    }

    /// Whether a diagnostics stream was ever accepted.
    // TRLC-LINKS: REQ-FW-040
    pub fn accepted(&self) -> bool {
        self.accepted
    }

    /// Take a packet from the computer; returns the bytes for the update service. `more`: the
    /// transfer may go on, so an incomplete message at its end is kept.
    // TRLC-LINKS: REQ-FW-041
    pub fn receive(&mut self, packet: &[u8], more: bool) -> Vec<u8> {
        self.partial.extend_from_slice(packet);
        let mut rest = Vec::new();
        while let Some((bytes, m)) = first_message(&self.partial) {
            if m.dst == PORT {
                self.deliver(&m);
            } else if let Some(b) = self.partial.get(..bytes) {
                rest.extend_from_slice(b);
            }
            self.partial.drain(..bytes);
        }
        if !more || self.partial.len() >= TRANSFER_MAX {
            // no whole message: the update service decides what an odd end means
            rest.append(&mut self.partial);
        }
        rest
    }

    // TRLC-LINKS: REQ-FW-041
    fn deliver(&mut self, m: &Message) {
        if m.src >> 8 != HOST_NODE {
            return;
        }
        if m.mtype == T_OPEN {
            self.stream = Stream::accept(PORT, m);
            self.accepted |= self.stream.is_some();
        } else if let Some(s) = self.stream.as_mut().filter(|s| s.remote() == m.src) {
            s.on_message(m);
        }
    }

    /// The next whole request, once the last reply is out.
    // TRLC-LINKS: REQ-FW-041
    pub fn request(&mut self) -> Option<Request> {
        let s = self.stream.as_mut().filter(|s| s.is_drained())?;
        let r = Request::parse(s.received().first_chunk::<REQUEST_LEN>()?);
        s.consume(REQUEST_LEN);
        Some(r)
    }

    /// Answer `r`; `payload` is a whole number of words.
    // TRLC-LINKS: REQ-FW-041
    pub fn reply(&mut self, r: &Request, status: Status, payload: &[u8]) {
        if let Some(s) = &mut self.stream {
            let len = u32::try_from(payload.len()).unwrap_or(0);
            s.write(&r.reply_head(status, len));
            s.write(payload);
        }
    }

    /// Transfers for the computer.
    // TRLC-LINKS: REQ-FW-041
    pub fn transmit(&mut self) -> Vec<Vec<u8>> {
        let Some(s) = &mut self.stream else {
            return Vec::new();
        };
        let out = pack(&s.pump(), BULK_IN);
        if !s.is_live() {
            self.stream = None;
        }
        out
    }
}

/// The message at the front of `b`, if it is whole, and its bytes.
// TRLC-LINKS: REQ-FW-041
fn first_message(b: &[u8]) -> Option<(usize, Message)> {
    let head = b.get(..HDR)?;
    let len = usize::from(u16::from_le_bytes([*head.first()?, *head.get(1)?]));
    let bytes = Message::wire_size(len);
    let m = ohfw_update::pipe::split(b.get(..bytes)?).0.pop()?;
    Some((bytes, m))
}
