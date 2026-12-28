// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The raw update protocol (spec 08 §7.3, §7.4): requests as little-endian u32 words parsed
//! incrementally from the stream, replies encoded as bytes.
use alloc::vec::Vec;

pub const CMD_HELLO: u8 = 1;
pub const CMD_BEGIN: u8 = 2;
pub const CMD_INFO: u8 = 3;
pub const CMD_PARTITION_INFO: u8 = 4;
pub const CMD_SELECT: u8 = 5;
pub const CMD_OPEN: u8 = 6;
pub const CMD_CHUNK: u8 = 7;
pub const CMD_ABORT: u8 = 8;
pub const CMD_FINISH: u8 = 9;
pub const CMD_END: u8 = 10;
pub const CMD_PROGRESS: u8 = 13;

/// Hello reply `01 04 04 04`.
pub const PROTOCOL_ID: [u8; 4] = [1, 4, 4, 4];
/// Info reply (spec 08 §7.4, cmd 3).
pub const INFO_BLOCK: [u32; 9] = [16, 3, 1, 0, 2, 0, 3, 1, 0];
/// Accepted-select reply after the leading 1.
pub const SELECT_TABLE: [u32; 14] = [0x1000, 4, 1, 1, 10_000, 2, 1, 10_000, 3, 1, 5_000, 4, 2, 1];

pub const ST_OK: u32 = 0;
pub const ST_BAD_SEQUENCE: u32 = 0xFFFF_FFFE;
pub const ST_BAD_CHECKSUM: u32 = 0xFFFF_FFFD;
pub const ST_WRITE_ERROR: u32 = 0xFFFF_FFFC;
pub const ST_VERIFY_FAILED: u32 = 0xFFFF_FFFB;

/// Partition statuses of cmd 4 (word 0) that the service gives itself (see also
/// [`crate::store::Header::status`]).
pub const ST_PART_OK: u32 = 1;
pub const ST_PART_INVALID: u32 = 4;

/// Largest chunk / progress payload in words: 16 KiB. The accepted select announces 0x1000
/// (kept as the unit sends it), but existing host software sends 16384-byte chunks and a unit
/// accepts them (spec 08 §7.7); a longer request ends the session.
pub const MAX_WORDS: usize = 4096;
/// Room for the longest request and one more transfer behind it.
const PARSER_ROOM: usize = 4 * (5 + MAX_WORDS) + crate::pipe::BULK_HS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Hello,
    Begin,
    Info,
    PartitionInfo(u32),
    Select([u32; 7]),
    Open,
    /// Chunk number, Fletcher A, B, the bytes of the words.
    Chunk(u32, u32, u32, &'a [u8]),
    Abort,
    Finish,
    End,
    Progress,
    /// Any other command: the session ends without a reply.
    Unknown(u8),
}

/// Incremental parser: feed stream bytes, take complete requests.
#[derive(Debug, Default)]
// ENGMODEL-LINKS: IF-FW-UPDATE-PROTOCOL
pub struct Parser {
    buf: Vec<u8>,
}

impl Parser {
    // TRLC-LINKS: REQ-FW-041
    pub fn feed(&mut self, b: &[u8]) {
        // once and for all: a buffer that grows step by step needs three times the memory
        if self.buf.capacity() == 0 {
            self.buf.reserve_exact(PARSER_ROOM);
        }
        self.buf.extend_from_slice(b);
    }

    /// Forget everything buffered.
    // TRLC-LINKS: REQ-FW-041
    pub fn clear(&mut self) {
        self.buf.clear();
    }

    // TRLC-LINKS: REQ-FW-041
    fn word(&self, i: usize) -> Option<u32> {
        let o = 4 * i;
        self.buf
            .get(o..o + 4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
    }

    /// Words still buffered (a wrong chunk number leaves the chunk's words in the stream,
    /// spec 08 §7.4: they are then taken as requests).
    // TRLC-LINKS: REQ-FW-041
    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    /// The next complete request, if the buffer holds one, and the bytes it uses there
    /// ([`Self::consume`]). A chunk with a wrong number is
    /// reported by the service after only its first four words are consumed: see
    /// [`Parser::take_chunk_head`].
    // TRLC-LINKS: REQ-FW-041
    // ENGMODEL-LINKS: DO-FW-UPDATE-REQUEST
    pub fn next_request(&self) -> Option<(Request<'_>, usize)> {
        let w0 = self.word(0)?;
        let cmd = (w0 >> 24) as u8;
        let (req, words) = match one_word(cmd) {
            Some(r) => (r, 1),
            None => self.take_long(cmd)?,
        };
        Some((req, 4 * words))
    }

    // TRLC-LINKS: REQ-FW-041
    pub fn consume(&mut self, bytes: usize) {
        self.buf.drain(..bytes.min(self.buf.len()));
    }

    /// A request with operands: (request, words it used). A request that ends the session
    /// before its words are known uses none.
    // TRLC-LINKS: REQ-FW-041
    fn take_long(&self, cmd: u8) -> Option<(Request<'_>, usize)> {
        match cmd {
            CMD_PARTITION_INFO => Some((Request::PartitionInfo(self.word(1)?), 2)),
            CMD_SELECT => self.take_select(),
            CMD_CHUNK => self.take_chunk(),
            CMD_END => self.take_end(),
            CMD_PROGRESS => self.take_progress(),
            other => Some((Request::Unknown(other), 1)),
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn take_select(&self) -> Option<(Request<'_>, usize)> {
        let mut d = [0u32; 7];
        for (k, x) in d.iter_mut().enumerate() {
            *x = self.word(1 + k)?;
        }
        Some((Request::Select(d), 8))
    }

    // TRLC-LINKS: REQ-FW-041
    fn take_chunk(&self) -> Option<(Request<'_>, usize)> {
        let n = self.word(4)? as usize;
        if n > MAX_WORDS {
            // longer than announced (spec 08 §7.7); ends the session here
            return Some((Request::Unknown(CMD_CHUNK), 0));
        }
        let ws = self.buf.get(20..20 + 4 * n)?;
        Some((
            Request::Chunk(self.word(1)?, self.word(2)?, self.word(3)?, ws),
            5 + n,
        ))
    }

    // TRLC-LINKS: REQ-FW-041
    fn take_end(&self) -> Option<(Request<'_>, usize)> {
        let f = self.word(1)?;
        if f != 0 {
            self.word(2)?;
            Some((Request::End, 3))
        } else {
            Some((Request::End, 2))
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn take_progress(&self) -> Option<(Request<'_>, usize)> {
        let n = self.word(4)? as usize;
        if n > MAX_WORDS {
            return Some((Request::Unknown(CMD_PROGRESS), 0));
        }
        self.word(4 + n)?;
        Some((Request::Progress, 5 + n))
    }

    /// Peek a chunk's number without consuming it (the service decides how much to take).
    // TRLC-LINKS: REQ-FW-041
    pub fn chunk_number(&self) -> Option<u32> {
        let w0 = self.word(0)?;
        if (w0 >> 24) as u8 == CMD_CHUNK {
            self.word(1)
        } else {
            None
        }
    }

    /// A chunk with a wrong number: consume only the command word, k, A and B; n and the
    /// words stay in the stream (spec 08 §7.4).
    // TRLC-LINKS: REQ-FW-041
    pub fn take_chunk_head(&mut self) {
        self.consume(16);
    }
}

/// The requests of one command word.
// TRLC-LINKS: REQ-FW-041
fn one_word(cmd: u8) -> Option<Request<'static>> {
    match cmd {
        CMD_HELLO => Some(Request::Hello),
        CMD_BEGIN => Some(Request::Begin),
        CMD_INFO => Some(Request::Info),
        CMD_OPEN => Some(Request::Open),
        CMD_ABORT => Some(Request::Abort),
        CMD_FINISH => Some(Request::Finish),
        _ => None,
    }
}

// TRLC-LINKS: REQ-FW-041
pub fn words(ws: &[u32]) -> Vec<u8> {
    ws.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(ws: &[u32]) -> Vec<u8> {
        words(ws)
    }

    /// Whether the next request is `want`; it is consumed.
    fn takes(p: &mut Parser, want: Option<Request>) -> bool {
        let r = p.next_request();
        let same = r.as_ref().map(|r| &r.0) == want.as_ref();
        let used = r.map_or(0, |r| r.1);
        p.consume(used);
        same
    }

    #[test]
    // TRLC-LINKS: REQ-FW-041
    fn parses_across_feeds() {
        let mut p = Parser::default();
        let mut s = enc(&[0x0100_00AA, 0x0400_00AA, 3]);
        s.extend(enc(&[0x0700_00AA, 0, 6, 10, 3, 1, 2, 3]));
        for b in s.chunks(5) {
            p.feed(b);
        }
        assert!(takes(&mut p, Some(Request::Hello)));
        assert!(takes(&mut p, Some(Request::PartitionInfo(3))));
        let ws = enc(&[1, 2, 3]);
        assert!(takes(&mut p, Some(Request::Chunk(0, 6, 10, &ws))));
        assert!(takes(&mut p, None));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-041
    fn a_16_kib_chunk_is_taken_and_a_longer_one_ends_the_session() {
        let ws: Vec<u32> = (0..MAX_WORDS as u32).collect();
        let mut q = alloc::vec![0x0700_00AA, 0, 1, 2, MAX_WORDS as u32];
        q.extend(&ws);
        let mut p = Parser::default();
        for b in enc(&q).chunks(500) {
            p.feed(b);
        }
        assert!(takes(&mut p, Some(Request::Chunk(0, 1, 2, &enc(&ws)))));
        assert_eq!(p.buf.capacity(), PARSER_ROOM, "one allocation");
        assert_eq!(p.pending(), 0);
        p.feed(&enc(&[0x0700_00AA, 0, 1, 2, MAX_WORDS as u32 + 1]));
        assert!(takes(&mut p, Some(Request::Unknown(CMD_CHUNK))));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-041
    fn end_with_flag_takes_one_more_word() {
        let mut p = Parser::default();
        p.feed(&enc(&[0x0A00_00AA, 1]));
        assert!(takes(&mut p, None), "waits for the extra word");
        p.feed(&enc(&[7]));
        assert!(takes(&mut p, Some(Request::End)));
    }
}
