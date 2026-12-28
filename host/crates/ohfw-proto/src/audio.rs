// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M0
//! USB audio ↔ I2S0 bridge of the M0 (spec 05 §3.3, spec 08-style UAC2 format of
//! `docs/host-usb.md` §2): 8 channels each way, one I2S word per channel and sample period.
//!
//! I2S0 is a slave clocked by the DSP; the host writes one transmit word for every word it
//! receives (lock step). Received slot 0 carries bit 0 = 1 (the marker), the other slots 0; the
//! bridge finds slot 0 by the marker and re-synchronises when it is missing. Samples are 24 bit
//! in bits 31..8 of the I2S word, which is also the UAC2 4-byte subslot read as i32 LE.
//!
//! Playback (USB OUT → DSP) and capture (DSP → USB IN) go through rings of whole frames. The IN
//! endpoint is the implicit-feedback reference: it sends 6 frames per microframe, 7 when the
//! capture ring runs full and 5 when it runs low, so the computer follows the DSP's clock.

pub const CHANNELS: usize = 8;
pub const FRAME_BYTES: usize = 4 * CHANNELS;
/// Ring capacity in frames (power of two).
pub const RING: usize = 64;

#[derive(Clone, Copy, Debug)]
struct Ring {
    f: [[u32; CHANNELS]; RING],
    head: usize,
    tail: usize,
}

impl Ring {
    // TRLC-LINKS: REQ-FW-006
    const fn new() -> Self {
        Ring {
            f: [[0; CHANNELS]; RING],
            head: 0,
            tail: 0,
        }
    }
    // TRLC-LINKS: REQ-FW-006
    fn len(&self) -> usize {
        self.head.wrapping_sub(self.tail) % (2 * RING)
    }
    // TRLC-LINKS: REQ-FW-006
    fn push(&mut self, fr: [u32; CHANNELS]) -> bool {
        if self.len() >= RING {
            return false;
        }
        self.f[self.head % RING] = fr;
        self.head = (self.head + 1) % (2 * RING);
        true
    }
    // TRLC-LINKS: REQ-FW-006
    fn pop(&mut self) -> Option<[u32; CHANNELS]> {
        if self.len() == 0 {
            return None;
        }
        let fr = self.f[self.tail % RING];
        self.tail = (self.tail + 1) % (2 * RING);
        Some(fr)
    }
}

// ENGMODEL-LINKS: IF-FW-USB-AUDIO
#[derive(Debug)]
pub struct Bridge {
    play: Ring,
    cap: Ring,
    slot: Option<usize>,
    rx: [u32; CHANNELS],
    tx: [u32; CHANNELS],
    pub resyncs: u32,
    pub play_underruns: u32,
    pub play_overruns: u32,
    pub cap_overruns: u32,
}

impl Default for Bridge {
    // TRLC-LINKS: REQ-FW-006
    fn default() -> Self {
        Self::new()
    }
}

impl Bridge {
    // TRLC-LINKS: REQ-FW-006
    pub const fn new() -> Self {
        Bridge {
            play: Ring::new(),
            cap: Ring::new(),
            slot: None,
            rx: [0; CHANNELS],
            tx: [0; CHANNELS],
            resyncs: 0,
            play_underruns: 0,
            play_overruns: 0,
            cap_overruns: 0,
        }
    }

    /// One received I2S word; returns the word to transmit with it.
    // TRLC-LINKS: REQ-FW-006
    pub fn word(&mut self, w: u32) -> u32 {
        let Some(slot) = self.next_slot(w & 1 != 0) else {
            return 0;
        };
        if slot == 0 {
            self.load_tx();
        }
        self.rx[slot] = w & !0xFF;
        let out = self.tx[slot] & !0xFF;
        self.end_slot(slot);
        out
    }

    /// The slot of the word just received (`marker`: its marker bit), None while not
    /// aligned (a missing marker at slot 0 loses the alignment).
    #[inline]
    // TRLC-LINKS: REQ-FW-006
    fn next_slot(&mut self, marker: bool) -> Option<usize> {
        match (self.slot, marker) {
            (_, true) => Some(0),
            (Some(s), false) if s != 0 => Some(s),
            (Some(_), false) => {
                // slot 0 expected but no marker: lost alignment
                self.resyncs += 1;
                self.slot = None;
                None
            }
            (None, false) => None,
        }
    }

    /// Start of a frame: the next playback frame to transmit, silence on an underrun.
    #[inline]
    // TRLC-LINKS: REQ-FW-006
    fn load_tx(&mut self) {
        self.tx = match self.play.pop() {
            Some(f) => f,
            None => {
                self.play_underruns += 1;
                [0; CHANNELS]
            }
        };
    }

    /// After the word of `slot`: a complete frame goes to the capture ring.
    #[inline]
    // TRLC-LINKS: REQ-FW-006
    fn end_slot(&mut self, slot: usize) {
        if slot + 1 == CHANNELS {
            if !self.cap.push(self.rx) {
                self.cap_overruns += 1;
            }
            self.slot = Some(0);
        } else {
            self.slot = Some(slot + 1);
        }
    }

    /// A playback packet from the computer (whole frames of 4-byte subslots).
    // TRLC-LINKS: REQ-FW-006
    // ENGMODEL-LINKS: DO-FW-USB-STREAM
    pub fn usb_out(&mut self, data: &[u8]) {
        for fr in data.chunks_exact(FRAME_BYTES) {
            let mut f = [0u32; CHANNELS];
            for (c, s) in f.iter_mut().zip(fr.chunks_exact(4)) {
                *c = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            }
            if !self.play.push(f) {
                self.play_overruns += 1;
            }
        }
    }

    /// Fill one capture packet; returns its length in bytes (5, 6 or 7 frames, or fewer when
    /// the ring is short).
    // TRLC-LINKS: REQ-FW-006
    // ENGMODEL-LINKS: DO-FW-USB-STREAM
    pub fn usb_in(&mut self, out: &mut [u8]) -> usize {
        let have = self.cap.len();
        let want = if have > RING * 3 / 4 {
            7
        } else if have < RING / 4 {
            5
        } else {
            6
        };
        let n = want.min(have).min(out.len() / FRAME_BYTES);
        for k in 0..n {
            let f = self.cap.pop().unwrap_or([0; CHANNELS]);
            for (c, v) in f.iter().enumerate() {
                out[k * FRAME_BYTES + 4 * c..k * FRAME_BYTES + 4 * c + 4]
                    .copy_from_slice(&v.to_le_bytes());
            }
        }
        n * FRAME_BYTES
    }

    // TRLC-LINKS: REQ-FW-006
    pub fn capture_frames(&self) -> usize {
        self.cap.len()
    }
    // TRLC-LINKS: REQ-FW-006
    pub fn playback_frames(&self) -> usize {
        self.play.len()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    /// One DSP frame on the wire: slot n carries (n + 1) << 8, slot 0 with the marker.
    fn dsp_frame(k: u32) -> [u32; 8] {
        let mut f = [0u32; 8];
        for (n, w) in f.iter_mut().enumerate() {
            *w = ((k * 8 + n as u32 + 1) << 8) | (n == 0) as u32;
        }
        f
    }

    /// Three DSP frames through the bridge: the words transmitted with them.
    fn three_dsp_frames(b: &mut Bridge) -> std::vec::Vec<u32> {
        (0..3).flat_map(dsp_frame).map(|w| b.word(w)).collect()
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006
    fn frames_that_find_no_room_are_counted() {
        let mut b = Bridge::new();
        let frame = [7u8; FRAME_BYTES];
        (0..RING + 3).for_each(|_| b.usb_out(&frame));
        assert_eq!(b.play_overruns, 3);
    }

    fn check_capture(b: &mut Bridge) {
        assert_eq!(b.capture_frames(), 3);
        let mut out = [0u8; 224];
        let n = b.usb_in(&mut out);
        assert_eq!(n, 3 * FRAME_BYTES);
        assert_eq!(
            u32::from_le_bytes(out[..4].try_into().unwrap()),
            1 << 8,
            "marker bit removed"
        );
    }

    fn check_resync(b: &mut Bridge) {
        // a frame without the marker at slot 0 forces a resync
        for w in dsp_frame(3) {
            b.word(w);
        }
        assert_eq!(b.word(9 << 8), 0);
        assert_eq!(b.resyncs, 1);
        // unmarked words while unsynchronised are ignored until the next marker
        for _ in 0..7 {
            assert_eq!(b.word(9 << 8), 0);
        }
        assert_eq!(b.resyncs, 1);
        b.word(dsp_frame(4)[0]);
        assert_eq!(b.capture_frames(), 1);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006
    fn lock_step_marker_and_rings() {
        let mut b = Bridge::new();
        // playback: two frames from USB, channel c of frame k = (k * 100 + c + 1) << 8
        let mut pkt = [0u8; 2 * FRAME_BYTES];
        for k in 0..2 {
            for c in 0..8 {
                let v = (((k * 100 + c + 1) as u32) << 8).to_le_bytes();
                pkt[k * 32 + 4 * c..k * 32 + 4 * c + 4].copy_from_slice(&v);
            }
        }
        b.usb_out(&pkt);
        // start mid-frame: words before the first marker are ignored, answered with 0
        assert_eq!(b.word(0x500), 0);
        let tx = three_dsp_frames(&mut b);
        let first: std::vec::Vec<u32> = (1..=8).map(|c| c << 8).collect();
        assert_eq!(&tx[..8], &first[..]);
        assert_eq!(tx[8], 101 << 8);
        assert_eq!(&tx[16..], &[0; 8], "third frame: playback ran dry");
        assert_eq!(b.play_underruns, 1);
        check_capture(&mut b);
        check_resync(&mut b);
    }
}
