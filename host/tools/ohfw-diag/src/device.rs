// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The message pipe of a rescue image on real USB. Its id 1209:0001 is a shared test id, so the
//! product string must match too.
use hxupdate::transport::{Target, Transport, TransportError};
use nusb::transfer::{Buffer, Bulk, In, Out, TransferError};
use nusb::MaybeFuture;
use ohfw_rescue::diag::PRODUCT;
use std::time::Duration;

const ID: (u16, u16) = (0x1209, 0x0001);
/// IN transfers kept queued, as host drivers do.
const IN_QUEUE: usize = 4;
const PACKET: usize = 512;

pub struct Device {
    to: nusb::Endpoint<Bulk, Out>,
    from: nusb::Endpoint<Bulk, In>,
}

impl Device {
    /// Open the only rescue image attached.
    // TRLC-LINKS: REQ-FW-041
    pub fn open() -> Result<Self, String> {
        let all = nusb::list_devices().wait().map_err(|e| e.to_string())?;
        let mut found = all.filter(|d| {
            (d.vendor_id(), d.product_id()) == ID && d.product_string() == Some(PRODUCT)
        });
        let info = match (found.next(), found.next()) {
            (Some(d), None) => d,
            (None, _) => return Err("no unit with the rescue image found".into()),
            _ => return Err("more than one unit with the rescue image found".into()),
        };
        let device = info.open().wait().map_err(|e| e.to_string())?;
        let pipe = device
            .claim_interface(0)
            .wait()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            to: pipe.endpoint(0x01).map_err(|e| e.to_string())?,
            from: pipe.endpoint(0x81).map_err(|e| e.to_string())?,
        })
    }

    // TRLC-LINKS: REQ-FW-041
    fn queue(&mut self) {
        while self.from.pending() < IN_QUEUE {
            self.from.submit(Buffer::new(PACKET));
        }
    }
}

// TRLC-LINKS: REQ-FW-041
fn error(e: TransferError) -> TransportError {
    match e {
        TransferError::Disconnected => TransportError::Disconnected,
        TransferError::Cancelled => TransportError::Timeout,
        other => TransportError::Other(other.to_string()),
    }
}

impl Transport for Device {
    // TRLC-LINKS: REQ-FW-041
    fn target(&self) -> Target {
        Target::Device
    }

    // TRLC-LINKS: REQ-FW-041
    fn send(&mut self, t: &[u8]) -> Result<(), TransportError> {
        self.queue();
        let done = self
            .to
            .transfer_blocking(t.to_vec().into(), Duration::from_secs(5));
        done.status.map_err(error)
    }

    // TRLC-LINKS: REQ-FW-041
    fn recv(&mut self) -> Result<Option<Vec<u8>>, TransportError> {
        self.queue();
        let Some(done) = self.from.wait_next_complete(Duration::from_millis(200)) else {
            return Ok(None);
        };
        done.status.map_err(error)?;
        let mut data = done.buffer.into_vec();
        data.truncate(done.actual_len);
        Ok(Some(data))
    }
}
