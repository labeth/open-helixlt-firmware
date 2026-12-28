// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M4
//! The M4's side of the USB functions that the M0 carries: MIDI, editor frames
//! (`ohfw_app::editor`), and the drive (usb-drive.md §2, §4), whose sectors belong to the
//! computer while it has the drive.
use crate::log;
use crate::storage::{self, Files};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use helixlt_bsp::emmc_map::SectorWindow;
use lpc43xx_hal::mailbox::{Dir as MbDir, Mailbox};
use lpc43xx_hal::reset;
use ohfw_app::app::App;
use ohfw_app::editor::{Editor, Identity};
use ohfw_proto::mbox::{self, shared};
use ohfw_store::{BlockDev, Error};

/// Frames that wait for the computer beyond which no request is answered.
const MAX_WAITING: usize = 4;

/// A sector request of the drive: `count` sectors at `lba` of the volume.
#[derive(Clone, Copy, Debug)]
pub struct Sectors {
    pub write: bool,
    pub lba: u32,
    pub count: u32,
}

pub struct UsbSide {
    editor: Editor,
    is_connected: bool,
    /// Length of a request that waits in `shared::EDITOR_RX`.
    request: Option<usize>,
    /// Frames for the editor; the first one is on its way when `sending`.
    out: VecDeque<Vec<u8>>,
    sending: bool,
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-083
// ENGMODEL-LINKS: IF-FW-MAILBOX, DO-FW-MAILBOX-MESSAGE
fn send(mb: &Mailbox, ty: u16, p: &[u8]) {
    for _ in 0..1000 {
        if mb.send(MbDir::M4ToM0, ty, p).is_ok() {
            reset::signal_other_core();
            return;
        }
    }
    log!("mailbox full, message {ty:#x} dropped");
}

/// USB MIDI event packets, at most 32; false when the mailbox has no room for them.
// TRLC-LINKS: REQ-FW-006, REQ-FW-077, REQ-FW-078, REQ-FW-468
// ENGMODEL-LINKS: IF-FW-MAILBOX
pub fn send_midi(mb: &Mailbox, packets: &[[u8; 4]]) -> bool {
    let bytes = packets.as_flattened();
    let is_sent = mb.send(MbDir::M4ToM0, mbox::MIDI_OUT, bytes).is_ok();
    if is_sent {
        reset::signal_other_core();
    }
    is_sent
}

// TRLC-LINKS: REQ-FW-012, REQ-FW-083
fn shared_mut(addr: u32, len: usize) -> &'static mut [u8] {
    // SAFETY: the shared SDRAM buffers (ohfw_proto::mbox::shared) are reserved by memory.x;
    // the mailbox protocol hands each buffer to one core at a time.
    unsafe { core::slice::from_raw_parts_mut(addr as *mut u8, len) }
}

impl UsbSide {
    // TRLC-LINKS: REQ-FW-012
    pub fn new(serial: u32) -> Self {
        let firmware = env!("CARGO_PKG_VERSION");
        UsbSide {
            editor: Editor::new(Identity { firmware, serial }),
            is_connected: false,
            request: None,
            out: VecDeque::new(),
            sending: false,
        }
    }

    /// The USB state changed: what was on its way is lost.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-494
    pub fn state(&mut self, mb: &Mailbox, (state, app): (u8, &App)) {
        log!("usb state {state}");
        self.is_connected = state == mbox::usb_state::CONFIGURED;
        self.sending = false;
        self.out.clear();
        // the M0 receives nothing before it has its buffer back
        if self.request.take().is_some() {
            send(mb, mbox::EDITOR_RX_DONE, &[]);
        }
        self.editor.connected(app);
    }

    /// A request of `len` bytes waits.
    // TRLC-LINKS: REQ-FW-012
    // ENGMODEL-LINKS: IF-FW-EDITOR-PROTOCOL, DO-FW-EDITOR-MESSAGE
    pub fn received(&mut self, len: usize) {
        self.request = Some(len.min(shared::EDITOR_MAX));
    }
    /// The computer has the frame sent last.
    // TRLC-LINKS: REQ-FW-012
    pub fn sent(&mut self) {
        self.sending = false;
    }

    /// The editor's share of a pass: one request, or one step of its own work.
    // TRLC-LINKS: REQ-FW-012, REQ-FW-087
    // ENGMODEL-LINKS: IF-FW-EDITOR-PROTOCOL, FLOW-FW-USB
    pub fn service(&mut self, mb: &Mailbox, (app, files): (&mut App, &mut Files)) {
        if !self.is_connected {
            return;
        }
        if self.out.len() < MAX_WAITING {
            let frame = match self.request {
                Some(n) if !self.editor.is_busy() => {
                    self.request = None;
                    let rx = shared_mut(shared::EDITOR_RX, n);
                    let a = self.editor.handle(rx, (app, files));
                    send(mb, mbox::EDITOR_RX_DONE, &[]);
                    a
                }
                _ => self.editor.service((app, files)),
            };
            self.out.extend(frame);
        }
        self.transmit(mb);
    }

    // TRLC-LINKS: REQ-FW-012
    // ENGMODEL-LINKS: DO-FW-EDITOR-MESSAGE
    fn transmit(&mut self, mb: &Mailbox) {
        if self.sending {
            return;
        }
        if let Some(f) = self.out.pop_front() {
            shared_mut(shared::EDITOR_TX, f.len()).copy_from_slice(&f);
            send(mb, mbox::EDITOR_TX, &(f.len() as u32).to_le_bytes());
            self.sending = true;
        }
    }

    /// Read or write sectors of the drive for the computer. The window is the volume alone, so
    /// no address reaches another part of the storage; and none is served while the unit has
    /// the volume.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-084
    // ENGMODEL-LINKS: IF-FW-USB-DRIVE, DO-FW-DRIVE-SECTOR, FLOW-FW-DRIVE, TR-USB-COMPUTER-WRITE, EVT-COMPUTER-WRITE
    pub fn sectors(&self, req: Sectors, (mb, files): (&Mailbox, &Files)) {
        let ok = files.is_away && req.count <= shared::MSC_MAX_SECTORS;
        let r = match ok {
            true => serve(req),
            false => Err(Error::Io),
        };
        let status = match r {
            Ok(()) => 0u32,
            Err(Error::Range) => 1,
            Err(_) => 2,
        };
        send(mb, mbox::MSC_DONE, &status.to_le_bytes());
    }

    /// Give the drive to the computer, or take it back: the M0 becomes another USB device.
    // TRLC-LINKS: REQ-FW-083, REQ-FW-084, REQ-FW-085, REQ-FW-251
    // ENGMODEL-LINKS: TR-USB-DRIVE, EVT-DRIVE-REQUEST, STATE-USB-DRIVE, FLOW-FW-DRIVE, TR-USB-EJECT, EVT-DRIVE-EJECT, STATE-USB-NORMAL
    pub fn drive(&mut self, mb: &Mailbox, (app, files, on): (&mut App, &mut Files, bool)) {
        log!("drive {}", if on { "to the computer" } else { "back" });
        self.state(mb, (mbox::usb_state::DETACHED, app));
        app.drive_mode = on;
        app.out.redraw = true;
        let mode = if on {
            self.editor.drive_taken();
            app.library.clear();
            files.is_away = true;
            mbox::usb_mode::DRIVE
        } else {
            files.is_away = false;
            app.rescan();
            mbox::usb_mode::NORMAL
        };
        send(mb, mbox::USB_MODE, &[mode]);
    }
}

// TRLC-LINKS: REQ-FW-083, REQ-FW-084
fn serve(req: Sectors) -> Result<(), Error> {
    let mut w = storage::Win::new(SectorWindow::USB_DRIVE);
    let buf = shared_mut(shared::MSC, req.count as usize * ohfw_store::SECTOR);
    if req.write {
        w.write(req.lba, buf)
    } else {
        w.read(req.lba, buf)
    }
}
