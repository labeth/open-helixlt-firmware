// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! Messages that wait for a way out that is slower than what makes them: the MIDI socket, or USB.
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// The parts of messages, in their order: bytes for the socket, packets for USB. A message goes in as a
/// whole or not at all, so that no message comes out with a hole.
#[derive(Debug)]
pub struct Outbox<T> {
    parts: VecDeque<T>,
    most: usize,
}

impl<T: Copy> Outbox<T> {
    /// With room for `most` parts.
    // TRLC-LINKS: REQ-FW-468
    pub fn new(most: usize) -> Self {
        Outbox {
            parts: VecDeque::new(),
            most,
        }
    }
    // TRLC-LINKS: REQ-FW-468
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
    /// Add a whole message; false when there is no room for it.
    // TRLC-LINKS: REQ-FW-468
    pub fn put(&mut self, message: &[T]) -> bool {
        let fits = self.parts.len() + message.len() <= self.most;
        if fits {
            self.parts.extend(message);
        }
        fits
    }
    /// Offer the next `n` parts to `take`; what it does not take stays. True when some went.
    // TRLC-LINKS: REQ-FW-468
    pub fn give(&mut self, n: usize, take: impl FnOnce(&[T]) -> bool) -> bool {
        let next: Vec<T> = self.parts.iter().take(n).copied().collect();
        let went = !next.is_empty() && take(&next);
        if went {
            self.parts.drain(..next.len());
        }
        went
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::{usb, Msg, Parser};

    /// All of `b`, or nothing when there is no room for it.
    // TRLC-LINKS: REQ-FW-468
    fn put_in(ring: &mut VecDeque<u8>, b: &[u8]) -> bool {
        let fits = ring.len() + b.len() <= 510;
        ring.extend(b.iter().filter(|_| fits));
        fits
    }

    /// A way out like the ring of the MIDI socket: room for 510 bytes, of which 96 leave in each pass.
    // TRLC-LINKS: REQ-FW-468
    fn through(messages: &[Msg]) -> Vec<Msg> {
        let mut out = Outbox::new(8192);
        for m in messages {
            let mut b = Vec::new();
            m.encode(&mut b);
            assert!(out.put(&b));
        }
        let (mut ring, mut parser) = (VecDeque::new(), Parser::new());
        let mut came = Vec::new();
        while !out.is_empty() || !ring.is_empty() {
            while out.give(32, |b| put_in(&mut ring, b)) {}
            let line = ring.drain(..ring.len().min(96));
            came.extend(line.filter_map(|b| parser.push(b)));
        }
        came
    }

    #[test]
    // TRLC-LINKS: REQ-FW-468
    fn a_long_sysex_comes_out_whole_and_in_its_place() {
        let note = |note| Msg::NoteOn {
            ch: 0,
            note,
            vel: 1,
        };
        let long = Msg::SysEx((0..4000).map(|n| n as u8 & 0x7F).collect());
        let all = [note(1), long, note(2)];
        assert_eq!(through(&all), all);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-468
    fn a_message_without_room_is_left_out_as_a_whole() {
        let mut packets = Vec::new();
        usb::encode(&Msg::SysEx(alloc::vec![1; 100]), &mut packets);
        let mut out = Outbox::new(packets.len() + 1);
        assert!(out.put(&packets) && !out.put(&packets));
        assert!(!out.give(32, |_| false), "it stays");
        let mut got = Vec::new();
        while out.give(32, |p| {
            got.extend_from_slice(p);
            true
        }) {}
        assert_eq!(got, packets);
    }
}
