// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! One diagnostics stream: a request, then its reply.
use hxupdate::pipe::{out_transfers, split, Stream, StreamGuesses};
use hxupdate::transport::Transport;
use ohfw_rescue::diag::{Request, PORT, REPLY_HEAD};
use std::time::{Duration, Instant};

/// Our port: node 0x10 is the computer (spec 08 §6.1).
const LOCAL: u16 = 0x1031;

pub struct Client<T> {
    transport: T,
    stream: Stream,
    seq: u32,
    received: Vec<u8>,
    limit: Duration,
}

/// Word `k` of a reply; 0 beyond its end.
// TRLC-LINKS: REQ-FW-041
pub fn word(b: &[u8], k: usize) -> u32 {
    b.get(4 * k..4 * k + 4)
        .and_then(|w| w.try_into().ok())
        .map_or(0, u32::from_le_bytes)
}

impl<T: Transport> Client<T> {
    /// `limit`: the longest wait for one reply.
    // TRLC-LINKS: REQ-FW-041
    pub fn new(transport: T, limit: Duration) -> Self {
        Self {
            transport,
            stream: Stream::open(LOCAL, PORT, StreamGuesses::default()),
            seq: 0,
            received: Vec::new(),
            limit,
        }
    }

    // TRLC-LINKS: REQ-FW-043
    pub fn into_transport(self) -> T {
        self.transport
    }

    /// Ask, and return the status and the payload.
    // TRLC-LINKS: REQ-FW-041
    pub fn ask(&mut self, op: u32, args: [u32; 3]) -> Result<(u32, Vec<u8>), String> {
        self.seq += 1;
        let request = Request {
            op,
            seq: self.seq,
            args,
        };
        self.stream.write(&request.to_bytes());
        let start = Instant::now();
        loop {
            self.turn()?;
            if let Some(r) = self.reply(op)? {
                return Ok(r);
            }
            if !self.stream.is_live() {
                return Err(format!("the unit ended the stream {:?}", self.stream.error));
            }
            if start.elapsed() > self.limit {
                return Err("no reply in time".into());
            }
        }
    }

    // TRLC-LINKS: REQ-FW-041
    fn turn(&mut self) -> Result<(), String> {
        for t in out_transfers(&self.stream.pump()) {
            self.transport.send(&t).map_err(|e| e.to_string())?;
        }
        if let Some(t) = self.transport.recv().map_err(|e| e.to_string())? {
            for m in split(&t).0.iter().filter(|m| m.dst == LOCAL) {
                self.stream.on_message(m);
            }
            self.received.extend(self.stream.read());
        }
        Ok(())
    }

    // TRLC-LINKS: REQ-FW-041
    fn reply(&mut self, op: u32) -> Result<Option<(u32, Vec<u8>)>, String> {
        let b = &self.received;
        if b.len() < REPLY_HEAD || b.len() < REPLY_HEAD + word(b, 3) as usize {
            return Ok(None);
        }
        if (word(b, 0), word(b, 1)) != (op, self.seq) {
            return Err("a reply to another request".into());
        }
        let (status, len) = (word(b, 2), word(b, 3) as usize);
        let rest = self.received.split_off(REPLY_HEAD + len);
        let reply = std::mem::replace(&mut self.received, rest);
        // the acknowledgement, so that the unit can send the next reply
        for t in out_transfers(&self.stream.pump()) {
            self.transport.send(&t).map_err(|e| e.to_string())?;
        }
        Ok(Some((status, reply[REPLY_HEAD..].to_vec())))
    }
}
