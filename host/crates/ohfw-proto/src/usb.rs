// ENGMODEL-OWNER-UNIT: FU-FW-HOST-M0
//! USB device of the open firmware (`docs/host-usb.md`): our own descriptor set and the
//! control-request state machine, independent of the controller driver (host-testable).
//!
//! Normal mode (high speed), one configuration, five interfaces:
//!
//! | IF | function | endpoints |
//! |---|---|---|
//! | 0 | UAC2 audio control (clock 0x10 fixed 48 kHz) | — |
//! | 1 | audio streaming OUT, 8 ch, 24 bit in 4-byte subslots | 0x03 iso async, 224 B |
//! | 2 | audio streaming IN, same format, implicit feedback | 0x83 iso async, 224 B |
//! | 3 | MIDI streaming (one cable) | 0x04 bulk OUT, 0x84 bulk IN |
//! | 4 | editor protocol, vendor class FF/48/01 (open-helixlt-sounds editor-protocol §2.1) | 0x05 bulk OUT, 0x85 bulk IN |
//!
//! An interface association groups IF 0–3 as one audio function. At full speed the audio
//! interfaces are left out (their microframe endpoints need high speed). Drive mode presents
//! one mass-storage interface (class 08/06/50, bulk 0x81/0x01). VID 0x1209 (pid.codes, open
//! source) with test PID 0x0001 until a PID is registered (owner decision, docs/host-usb.md).

pub const VID: u16 = 0x1209;
pub const PID: u16 = 0x0001;
/// bcdDevice: normal 1.00, drive mode 1.01 (so hosts do not mix up the cached interface sets).
pub const BCD_NORMAL: u16 = 0x0100;
pub const BCD_DRIVE: u16 = 0x0101;
/// bcdDevice in update mode.
pub const BCD_UPDATE: u16 = 0x0102;

/// Vendor and product ID in update mode (spec 08 §7.1). Our own test ID by default. With the
/// `update-stock-id` feature the IDs come from `OHFW_UPDATE_VID` / `OHFW_UPDATE_PID` (hex) at
/// build time, so that existing updater software finds the unit; whether to ship that is an
/// owner decision (docs/open-questions.md) and no such value is kept in the repository.
#[cfg(not(feature = "update-stock-id"))]
pub const UPDATE_ID: (u16, u16) = (VID, PID);
#[cfg(feature = "update-stock-id")]
pub const UPDATE_ID: (u16, u16) = (
    hex16(env!("OHFW_UPDATE_VID")),
    hex16(env!("OHFW_UPDATE_PID")),
);

/// Parse `0x1234` or `1234` (hex) at compile time; anything else stops the build.
// TRLC-LINKS: REQ-FW-041
pub const fn hex16(s: &str) -> u16 {
    let mut rest = match s.as_bytes() {
        [b'0', b'x' | b'X', r @ ..] => r,
        r => r,
    };
    assert!(!rest.is_empty(), "empty ID");
    let mut v: u16 = 0;
    while let [c, tail @ ..] = rest {
        let d = match *c {
            b'0'..=b'9' => c.wrapping_sub(b'0'),
            b'a'..=b'f' => c.wrapping_sub(b'a' - 10),
            b'A'..=b'F' => c.wrapping_sub(b'A' - 10),
            _ => panic!("ID must be hex"),
        };
        v = match v.checked_mul(16) {
            Some(x) => x | d as u16,
            None => panic!("ID beyond 16 bits"),
        };
        rest = tail;
    }
    v
}

pub const EP_AUDIO_OUT: u8 = 0x03;
pub const EP_AUDIO_IN: u8 = 0x83;
pub const EP_MIDI_OUT: u8 = 0x04;
pub const EP_MIDI_IN: u8 = 0x84;
pub const EP_EDITOR_OUT: u8 = 0x05;
pub const EP_EDITOR_IN: u8 = 0x85;
pub const EP_MSC_OUT: u8 = 0x01;
pub const EP_MSC_IN: u8 = 0x81;
/// Message pipe on interface 0 in update mode (spec 08 §4, §6).
pub const EP_PIPE_OUT: u8 = 0x01;
pub const EP_PIPE_IN: u8 = 0x81;
pub const AUDIO_MAX_PACKET: u16 = 224;
pub const CLOCK_ID: u8 = 0x10;
pub const SAMPLE_RATE: u32 = 48_000;
pub const IF_AUDIO_OUT: u8 = 1;
pub const IF_AUDIO_IN: u8 = 2;
pub const IF_MIDI: u8 = 3;
pub const IF_EDITOR: u8 = 4;
/// WebUSB and Microsoft OS 2.0 vendor request codes (BOS capabilities).
pub const VENDOR_WEBUSB: u8 = 1;
pub const VENDOR_MSOS: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Drive,
    /// Update mode (spec 08 §7.1): the message pipe on interface 0 only.
    Update,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speed {
    Full,
    High,
}

/// Descriptor writer over a fixed buffer.
#[derive(Debug)]
pub struct W<'a> {
    b: &'a mut [u8],
    n: usize,
}

impl<'a> W<'a> {
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn new(b: &'a mut [u8]) -> Self {
        W { b, n: 0 }
    }
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn put(&mut self, d: &[u8]) -> &mut Self {
        let e = (self.n + d.len()).min(self.b.len());
        self.b[self.n..e].copy_from_slice(&d[..e - self.n]);
        self.n += d.len();
        self
    }
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn len(&self) -> usize {
        self.n
    }
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn is_empty(&self) -> bool {
        self.n == 0
    }
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn patch16(&mut self, at: usize, v: u16) {
        if at + 2 <= self.b.len() {
            self.b[at..at + 2].copy_from_slice(&v.to_le_bytes());
        }
    }
}

// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
const fn lo(v: u16) -> u8 {
    v as u8
}
// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
const fn hi(v: u16) -> u8 {
    (v >> 8) as u8
}

/// bcdUSB: 2.10 announces the BOS descriptor, which update mode does not have.
// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
const fn bcd_usb(mode: Mode) -> u16 {
    match mode {
        Mode::Update => 0x0200,
        Mode::Normal | Mode::Drive => 0x0210,
    }
}

/// Class, subclass and protocol: several functions with interface associations, or what the one
/// interface says.
// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
fn class(mode: Mode) -> [u8; 3] {
    if mode == Mode::Normal {
        [0xEF, 0x02, 0x01]
    } else {
        [0; 3]
    }
}

// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
pub fn device(mode: Mode, out: &mut [u8]) -> usize {
    let bcd = match mode {
        Mode::Normal => BCD_NORMAL,
        Mode::Drive => BCD_DRIVE,
        Mode::Update => BCD_UPDATE,
    };
    let (vid, pid) = if mode == Mode::Update {
        UPDATE_ID
    } else {
        (VID, PID)
    };
    let [class, sub, proto] = class(mode);
    let d = [
        18,
        1,
        lo(bcd_usb(mode)),
        hi(bcd_usb(mode)),
        class,
        sub,
        proto,
        64,
        lo(vid),
        hi(vid),
        lo(pid),
        hi(pid),
        lo(bcd),
        hi(bcd),
        1,
        2,
        3,
        1,
    ];
    W::new(out).put(&d).len()
}

/// Device qualifier (the other speed).
// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
pub fn qualifier(mode: Mode, out: &mut [u8]) -> usize {
    let usb = bcd_usb(mode);
    let [class, sub, proto] = class(mode);
    W::new(out)
        .put(&[10, 6, lo(usb), hi(usb), class, sub, proto, 64, 1, 0])
        .len()
}

/// An audio streaming interface: `[interface, terminal, endpoint, endpoint attributes]`.
// TRLC-LINKS: REQ-FW-006
fn audio_streaming(w: &mut W, [ifn, terminal, ep, attrs]: [u8; 4]) {
    w.put(&[9, 4, ifn, 0, 0, 1, 2, 0x20, 0]);
    w.put(&[9, 4, ifn, 1, 1, 1, 2, 0x20, 0]);
    // AS general: terminal link, format type I, PCM, 8 channels
    w.put(&[16, 0x24, 1, terminal, 0, 1, 1, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
    // format type I: 4-byte subslot, 24 valid bits
    w.put(&[6, 0x24, 2, 1, 4, 24]);
    w.put(&[
        7,
        5,
        ep,
        attrs,
        lo(AUDIO_MAX_PACKET),
        hi(AUDIO_MAX_PACKET),
        1,
    ]);
    w.put(&[8, 0x25, 1, 0, 0, 0, 0, 0]);
}

/// Configuration descriptor for a mode and speed.
// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
// ENGMODEL-LINKS: IF-FW-USB-AUDIO, IF-FW-USB-DRIVE, IF-FW-UPDATE-PROTOCOL
pub fn configuration(mode: Mode, speed: Speed, out: &mut [u8]) -> usize {
    let mps: u16 = if speed == Speed::High { 512 } else { 64 };
    let mut w = W::new(out);
    match mode {
        Mode::Drive => {
            w.put(&[9, 2, 0, 0, 1, 1, 0, 0xC0, 50]);
            w.put(&[9, 4, 0, 0, 2, 0x08, 0x06, 0x50, 8]);
            w.put(&[7, 5, EP_MSC_IN, 2, lo(mps), hi(mps), 0]);
            w.put(&[7, 5, EP_MSC_OUT, 2, lo(mps), hi(mps), 0]);
        }
        Mode::Update => {
            // spec 08 §4: interface 0, vendor class FF/00/00, IN before OUT
            w.put(&[9, 2, 0, 0, 1, 1, 0, 0xC0, 50]);
            w.put(&[9, 4, 0, 0, 2, 0xFF, 0, 0, 0]);
            w.put(&[7, 5, EP_PIPE_IN, 2, lo(mps), hi(mps), 0]);
            w.put(&[7, 5, EP_PIPE_OUT, 2, lo(mps), hi(mps), 0]);
        }
        Mode::Normal => normal_interfaces(&mut w, speed, mps),
    }
    let total = w.len() as u16;
    w.patch16(2, total);
    w.len()
}

/// The interfaces of normal mode: audio (high speed only), MIDI and the editor.
// TRLC-LINKS: REQ-FW-006, REQ-FW-012
fn normal_interfaces(w: &mut W, speed: Speed, mps: u16) {
    let high = speed == Speed::High;
    let n_if = if high { 5 } else { 2 };
    w.put(&[9, 2, 0, 0, n_if, 1, 0, 0xC0, 50]);
    if high {
        audio_interfaces(w);
    }
    midi_interface(w, if high { IF_MIDI } else { 0 }, mps);
    let ed_if = if high { IF_EDITOR } else { 1 };
    w.put(&[9, 4, ed_if, 0, 2, 0xFF, 0x48, 0x01, 7]);
    w.put(&[7, 5, EP_EDITOR_OUT, 2, lo(mps), hi(mps), 0]);
    w.put(&[7, 5, EP_EDITOR_IN, 2, lo(mps), hi(mps), 0]);
}

/// USB Audio 2.0: the interface association, audio control and both streaming interfaces.
// ENGMODEL-LINKS: IF-FW-USB-AUDIO
// TRLC-LINKS: REQ-FW-006
fn audio_interfaces(w: &mut W) {
    w.put(&[8, 0x0B, 0, 4, 1, 0, 0x20, 0]);
    w.put(&[9, 4, 0, 0, 0, 1, 1, 0x20, 5]);
    let hdr = w.len();
    w.put(&[9, 0x24, 1, 0, 2, 0x0A, 0, 0, 0]);
    // clock source: internal fixed, frequency read-only
    w.put(&[8, 0x24, 0x0A, CLOCK_ID, 1, 1, 0, 0]);
    // 1: USB streaming in (host → unit) → 2: line out
    w.put(&[
        17, 0x24, 2, 1, 0x01, 0x01, 0, CLOCK_ID, 8, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);
    w.put(&[12, 0x24, 3, 2, 0x03, 0x06, 0, 1, CLOCK_ID, 0, 0, 0]);
    // 3: line in → 4: USB streaming out (unit → host)
    w.put(&[
        17, 0x24, 2, 3, 0x03, 0x06, 0, CLOCK_ID, 8, 0, 0, 0, 0, 0, 0, 0, 0,
    ]);
    w.put(&[12, 0x24, 3, 4, 0x01, 0x01, 0, 3, CLOCK_ID, 0, 0, 0]);
    let total = (w.len() - hdr) as u16;
    w.patch16(hdr + 5, total);
    audio_streaming(w, [IF_AUDIO_OUT, 1, EP_AUDIO_OUT, 0x05]);
    audio_streaming(w, [IF_AUDIO_IN, 4, EP_AUDIO_IN, 0x25]);
}

/// MIDI streaming: one embedded/external jack pair each way.
// TRLC-LINKS: REQ-FW-006
fn midi_interface(w: &mut W, midi_if: u8, mps: u16) {
    w.put(&[9, 4, midi_if, 0, 2, 1, 3, 0, 6]);
    let ms = w.len();
    w.put(&[7, 0x24, 1, 0, 1, 0, 0]);
    w.put(&[6, 0x24, 2, 1, 1, 0]);
    w.put(&[6, 0x24, 2, 2, 2, 0]);
    w.put(&[9, 0x24, 3, 1, 3, 1, 2, 1, 0]);
    w.put(&[9, 0x24, 3, 2, 4, 1, 1, 1, 0]);
    w.put(&[9, 5, EP_MIDI_OUT, 2, lo(mps), hi(mps), 0, 0, 0]);
    w.put(&[5, 0x25, 1, 1, 1]);
    w.put(&[9, 5, EP_MIDI_IN, 2, lo(mps), hi(mps), 0, 0, 0]);
    w.put(&[5, 0x25, 1, 1, 3]);
    let mtotal = (w.len() - ms) as u16;
    w.patch16(ms + 5, mtotal);
}

/// Our own GUID for the editor interface (DeviceInterfaceGUIDs, MS OS 2.0).
pub const EDITOR_GUID: &str = "{8D6A3C2E-5B1F-4E77-9A0C-6F2E1D4B7A31}";

/// Microsoft OS 2.0 descriptor set: WINUSB on the editor interface.
// TRLC-LINKS: REQ-FW-012
pub fn msos20(speed: Speed, out: &mut [u8]) -> usize {
    let first_if = if speed == Speed::High { IF_EDITOR } else { 1 };
    let mut w = W::new(out);
    w.put(&[10, 0, 0, 0, 0, 0, 3, 6, 0, 0]);
    w.put(&[8, 0, 1, 0, 0, 0, 0, 0]);
    w.put(&[8, 0, 2, 0, first_if, 0, 0, 0]);
    w.put(&[20, 0, 3, 0]).put(b"WINUSB\0\0").put(&[0; 8]);
    let name = "DeviceInterfaceGUIDs";
    let name_len = (name.len() + 1) * 2;
    let data_len = (EDITOR_GUID.len() + 2) * 2;
    let len = 10 + name_len + data_len;
    w.put(&[
        lo(len as u16),
        hi(len as u16),
        4,
        0,
        7,
        0,
        lo(name_len as u16),
        hi(name_len as u16),
    ]);
    for c in name.bytes().chain([0]) {
        w.put(&[c, 0]);
    }
    w.put(&[lo(data_len as u16), hi(data_len as u16)]);
    for c in EDITOR_GUID.bytes().chain([0, 0]) {
        w.put(&[c, 0]);
    }
    let total = w.len() as u16;
    w.patch16(8, total);
    w.patch16(10 + 6, total - 10);
    w.patch16(18 + 6, total - 18);
    w.len()
}

/// BOS: WebUSB and Microsoft OS 2.0 platform capabilities.
// TRLC-LINKS: REQ-FW-012
pub fn bos(speed: Speed, out: &mut [u8]) -> usize {
    let mut tmp = [0u8; 256];
    let ms_len = msos20(speed, &mut tmp) as u16;
    let mut w = W::new(out);
    w.put(&[5, 0x0F, 57, 0, 2]);
    w.put(&[24, 0x10, 5, 0])
        .put(&[
            0x38, 0xB6, 0x08, 0x34, 0xA9, 0x09, 0xA0, 0x47, 0x8B, 0xFD, 0xA0, 0x76, 0x88, 0x15,
            0xB6, 0x65,
        ])
        .put(&[0x00, 0x01, VENDOR_WEBUSB, 0]);
    w.put(&[28, 0x10, 5, 0])
        .put(&[
            0xDF, 0x60, 0xDD, 0xD8, 0x89, 0x45, 0xC7, 0x4C, 0x9C, 0xD2, 0x65, 0x9D, 0x9E, 0x64,
            0x8A, 0x9F,
        ])
        .put(&[0, 0, 3, 6, lo(ms_len), hi(ms_len), VENDOR_MSOS, 0]);
    w.len()
}

pub const STRINGS: [&str; 9] = [
    "",
    "open helix project",
    "open helix LT",
    "", // serial number, built at run time
    "",
    "open helix audio",
    "open helix MIDI",
    "open helix editor",
    "open helix drive",
];

/// String descriptor `i` (UTF-16LE); `serial` is the unit serial (spec 11 §2), shown as 10
/// decimal digits with leading spaces like spec 08 §2's string 3 (our own choice of format).
// TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
pub fn string(i: u8, serial: u32, out: &mut [u8]) -> Option<usize> {
    let mut w = W::new(out);
    if i == 0 {
        return Some(w.put(&[4, 3, 0x09, 0x04]).len());
    }
    let mut digits = [b' '; 10];
    let mut s = serial;
    for k in (0..10).rev() {
        digits[k] = b'0' + (s % 10) as u8;
        s /= 10;
        if s == 0 {
            break;
        }
    }
    let text: &[u8] = match i {
        3 => &digits,
        1 | 2 | 5..=8 => STRINGS[i as usize].as_bytes(),
        _ => return None,
    };
    w.put(&[(2 + 2 * text.len()) as u8, 3]);
    for &c in text {
        w.put(&[c, 0]);
    }
    Some(w.len())
}

/// A SETUP packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setup {
    pub rt: u8,
    pub req: u8,
    pub value: u16,
    pub index: u16,
    pub length: u16,
}

impl Setup {
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn parse(b: &[u8; 8]) -> Self {
        Setup {
            rt: b[0],
            req: b[1],
            value: u16::from_le_bytes([b[2], b[3]]),
            index: u16::from_le_bytes([b[4], b[5]]),
            length: u16::from_le_bytes([b[6], b[7]]),
        }
    }
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn device_to_host(&self) -> bool {
        self.rt & 0x80 != 0
    }
    /// Send `len` bytes, clamped to wLength.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn data(&self, len: usize) -> Reply {
        Reply::Data(len.min(self.length as usize))
    }
}

/// What the driver must do for a SETUP.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Send `n` bytes of the buffer (already clamped to wLength), then the status stage.
    Data(usize),
    /// Zero-length status IN.
    Ack,
    SetAddress(u8),
    Configure(u8),
    Interface {
        interface: u8,
        alt: u8,
    },
    /// Clear the halt of an endpoint (address with direction bit) and ack.
    ClearHalt(u8),
    /// Bulk-Only Mass Storage Reset: forget the command under way and wait for the next one, then
    /// ack.
    DriveReset,
    /// Receive `n` bytes of OUT data (class requests with data), then ack.
    Receive(usize),
    Stall,
}

/// Control-request handling of the device.
#[derive(Debug)]
pub struct Device {
    pub mode: Mode,
    pub speed: Speed,
    pub config: u8,
    pub alt: [u8; 5],
    pub serial: u32,
    pub address: u8,
}

impl Device {
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn new(mode: Mode, serial: u32) -> Self {
        Device {
            mode,
            speed: Speed::High,
            config: 0,
            alt: [0; 5],
            serial,
            address: 0,
        }
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn reset(&mut self, speed: Speed) {
        self.speed = speed;
        self.config = 0;
        self.alt = [0; 5];
        self.address = 0;
    }

    /// Interfaces of the current configuration.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn interfaces(&self) -> u8 {
        match (self.mode, self.speed) {
            (Mode::Drive | Mode::Update, _) => 1,
            (Mode::Normal, Speed::High) => 5,
            (Mode::Normal, Speed::Full) => 2,
        }
    }

    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    pub fn setup(&mut self, s: &Setup, buf: &mut [u8]) -> Reply {
        let r = match s.rt {
            0x80..=0x82 => self.standard_in(s, buf),
            0x00..=0x02 => self.standard_out(s),
            0x21 | 0xA1 => self.class(s, buf),
            0xC0 => self.vendor(s, buf),
            _ => None,
        };
        r.unwrap_or(Reply::Stall)
    }

    /// Standard requests with an IN data stage (None: not one we know).
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn standard_in(&mut self, s: &Setup, buf: &mut [u8]) -> Option<Reply> {
        match (s.rt, s.req) {
            // GET_STATUS (device, interface, endpoint)
            (0x80..=0x82, 0) => {
                buf[0] = u8::from(s.rt == 0x80); // self-powered
                buf[1] = 0;
                Some(s.data(2))
            }
            (0x80, 6) => Some(self.descriptor(s, buf)),
            (0x80, 8) => {
                buf[0] = self.config;
                Some(s.data(1))
            }
            (0x81, 10) => Some(self.get_interface(s, buf)),
            _ => None,
        }
    }

    /// Standard requests without a data stage (None: not one we know).
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn standard_out(&mut self, s: &Setup) -> Option<Reply> {
        match (s.rt, s.req) {
            (0x02, 1) if s.value == 0 => Some(Reply::ClearHalt(s.index as u8)),
            (0x00, 1) | (0x00, 3) | (0x02, 3) => Some(Reply::Ack),
            (0x00, 5) => {
                self.address = (s.value & 0x7F) as u8;
                Some(Reply::SetAddress(self.address))
            }
            (0x00, 9) => Some(self.set_configuration(s)),
            (0x01, 11) => Some(self.set_interface(s)),
            _ => None,
        }
    }

    /// GET_DESCRIPTOR.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn descriptor(&self, s: &Setup, buf: &mut [u8]) -> Reply {
        let len = match (s.value >> 8) as u8 {
            1 => Some(device(self.mode, buf)),
            2 => Some(configuration(self.mode, self.speed, buf)),
            3 => string(s.value as u8, self.serial, buf),
            6 => Some(qualifier(self.mode, buf)),
            7 => Some(self.other_speed_configuration(buf)),
            15 if self.mode == Mode::Normal => Some(bos(self.speed, buf)),
            _ => None,
        };
        len.map_or(Reply::Stall, |l| s.data(l))
    }

    /// The configuration descriptor of the other speed, as type 7.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn other_speed_configuration(&self, buf: &mut [u8]) -> usize {
        let other = if self.speed == Speed::High {
            Speed::Full
        } else {
            Speed::High
        };
        let l = configuration(self.mode, other, buf);
        buf[1] = 7;
        l
    }

    /// SET_CONFIGURATION.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn set_configuration(&mut self, s: &Setup) -> Reply {
        match s.value {
            0 | 1 => {
                self.config = s.value as u8;
                self.alt = [0; 5];
                Reply::Configure(self.config)
            }
            _ => Reply::Stall,
        }
    }

    /// GET_INTERFACE.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn get_interface(&self, s: &Setup, buf: &mut [u8]) -> Reply {
        match self.alt.get(s.index as usize) {
            Some(&a) if (s.index as u8) < self.interfaces() => {
                buf[0] = a;
                s.data(1)
            }
            _ => Reply::Stall,
        }
    }

    /// SET_INTERFACE.
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn set_interface(&mut self, s: &Setup) -> Reply {
        let (i, a) = (s.index as u8, s.value as u8);
        if !(self.config == 1 && i < self.interfaces() && self.alt_exists(i, a)) {
            return Reply::Stall;
        }
        self.alt[i as usize] = a;
        Reply::Interface {
            interface: i,
            alt: a,
        }
    }

    /// Whether interface `i` has alternate setting `a` (the audio streaming interfaces have
    /// 0 and 1, every other only 0).
    // TRLC-LINKS: REQ-FW-006
    fn alt_exists(&self, i: u8, a: u8) -> bool {
        match (self.mode, self.speed) {
            (Mode::Normal, Speed::High) if i == IF_AUDIO_OUT || i == IF_AUDIO_IN => a <= 1,
            _ => a == 0,
        }
    }

    /// Class requests (None: not one we know).
    // TRLC-LINKS: REQ-FW-006, REQ-FW-083
    fn class(&mut self, s: &Setup, buf: &mut [u8]) -> Option<Reply> {
        match (s.rt, s.req) {
            // UAC2 class requests to the clock source (entity 0x10 on interface 0)
            (0xA1, 0x01) | (0xA1, 0x02) if self.to_clock(s) => Some(clock_get(s, buf)),
            // SET CUR sample frequency: only 48 kHz exists; accept the data and keep it.
            (0x21, 0x01) if self.to_clock(s) => Some(Reply::Receive(s.length as usize)),
            // Mass storage: Get Max LUN, Bulk-Only Reset
            (0xA1, 0xFE) if self.mode == Mode::Drive => {
                buf[0] = 0;
                Some(s.data(1))
            }
            (0x21, 0xFF) if self.mode == Mode::Drive => Some(Reply::DriveReset),
            _ => None,
        }
    }

    /// Whether `s` is addressed to the audio clock source.
    // TRLC-LINKS: REQ-FW-006
    fn to_clock(&self, s: &Setup) -> bool {
        self.mode == Mode::Normal && (s.index >> 8) as u8 == CLOCK_ID
    }

    /// Vendor requests (None: not one we know).
    // TRLC-LINKS: REQ-FW-012
    fn vendor(&mut self, s: &Setup, buf: &mut [u8]) -> Option<Reply> {
        match s.req {
            // WebUSB GET_URL: no landing page
            VENDOR_WEBUSB => Some(Reply::Stall),
            // Microsoft OS 2.0 descriptor set
            VENDOR_MSOS if s.index == 7 && self.mode == Mode::Normal => {
                Some(s.data(msos20(self.speed, buf)))
            }
            _ => None,
        }
    }
}

/// GET CUR / GET RANGE of the clock source: sample frequency and validity.
// TRLC-LINKS: REQ-FW-006
fn clock_get(s: &Setup, buf: &mut [u8]) -> Reply {
    let cs = (s.value >> 8) as u8;
    match (s.req, cs) {
        (0x01, 1) => {
            buf[..4].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
            s.data(4)
        }
        (0x01, 2) => {
            buf[0] = 1;
            s.data(1)
        }
        (0x02, 1) => {
            buf[..2].copy_from_slice(&1u16.to_le_bytes());
            for k in 0..2 {
                buf[2 + 4 * k..6 + 4 * k].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
            }
            buf[10..14].fill(0);
            s.data(14)
        }
        _ => Reply::Stall,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // TRLC-LINKS: REQ-FW-006
    fn a_length_is_put_in_up_to_the_last_byte() {
        let mut b = [0; 4];
        let mut w = W::new(&mut b);
        w.patch16(2, 0x1234);
        w.patch16(3, 0xFFFF);
        assert_eq!(b, [0, 0, 0x34, 0x12]);
    }

    /// Walk a configuration and check every descriptor's length fits and the totals match.
    fn walk(c: &[u8]) -> (usize, usize, usize) {
        let mut i = 0;
        let (mut ifs, mut eps) = (0, 0);
        while i < c.len() {
            let l = c[i] as usize;
            assert!(l >= 2 && i + l <= c.len(), "bad descriptor at {i}");
            match c[i + 1] {
                4 => ifs += 1,
                5 => eps += 1,
                _ => {}
            }
            i += l;
        }
        (i, ifs, eps)
    }

    #[test]
    // TRLC-LINKS: REQ-FW-041
    fn update_mode_is_the_message_pipe_on_interface_0() {
        let mut b = [0u8; 64];
        let n = configuration(Mode::Update, Speed::High, &mut b);
        assert_eq!(walk(&b[..n]), (n, 1, 2));
        assert_eq!(u16::from_le_bytes([b[2], b[3]]) as usize, n);
        // spec 08 §4: interface 0 vendor class, EP 0x81 then 0x01, bulk 512
        assert_eq!(&b[9..17], &[9, 4, 0, 0, 2, 0xFF, 0, 0]);
        assert_eq!(
            &b[18..32],
            &[7, 5, 0x81, 2, 0, 2, 0, 7, 5, 0x01, 2, 0, 2, 0]
        );
        let n = device(Mode::Update, &mut b);
        assert_eq!(b[2..4], [0x00, 0x02], "no BOS descriptor: USB 2.00");
        assert_eq!(n, 18);
        assert_eq!(
            &b[8..12],
            &[0x09, 0x12, 0x01, 0x00],
            "our test ID by default"
        );
        assert_eq!(u16::from_le_bytes([b[12], b[13]]), BCD_UPDATE);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-041
    fn hex16_reads_both_spellings() {
        assert_eq!(hex16("0x12aB"), 0x12AB);
        assert_eq!(hex16("cdef"), 0xCDEF);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012
    fn high_speed_configuration() {
        let mut b = [0u8; 512];
        let n = configuration(Mode::Normal, Speed::High, &mut b);
        let c = &b[..n];
        assert_eq!(u16::from_le_bytes([c[2], c[3]]) as usize, n);
        assert_eq!(c[4], 5);
        let (len, ifs, eps) = walk(c);
        assert_eq!(len, n);
        // IF0, IF1 alt 0/1, IF2 alt 0/1, IF3, IF4
        assert_eq!(ifs, 7);
        assert_eq!(eps, 6);
        // UAC2 AC header total
        let ac = c.windows(3).position(|w| w == [9, 0x24, 1]).unwrap();
        let total = u16::from_le_bytes([c[ac + 5], c[ac + 6]]);
        assert_eq!(total, 9 + 8 + 17 + 12 + 17 + 12);
        // vendor interface triple
        assert!(c
            .windows(9)
            .any(|w| w == [9, 4, 4, 0, 2, 0xFF, 0x48, 0x01, 7]));
        // MS header total covers jacks and endpoints
        let ms = c.windows(4).position(|w| w == [7, 0x24, 1, 0]).unwrap();
        assert_eq!(u16::from_le_bytes([c[ms + 5], c[ms + 6]]), 65);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-083
    fn other_configs_and_bos() {
        let mut b = [0u8; 512];
        let n = configuration(Mode::Normal, Speed::Full, &mut b);
        assert_eq!(walk(&b[..n]), (n, 2, 4));
        let n = configuration(Mode::Drive, Speed::High, &mut b);
        assert_eq!(walk(&b[..n]), (n, 1, 2));
        assert!(b[..n].windows(4).any(|w| w == [0x08, 0x06, 0x50, 8]));
        let n = bos(Speed::High, &mut b);
        assert_eq!(n, 57);
        let m = msos20(Speed::High, &mut [0u8; 256]);
        assert_eq!(
            u16::from_le_bytes([b[5 + 24 + 24], b[5 + 24 + 25]]) as usize,
            m
        );
        assert_eq!(m, 10 + 8 + 8 + 20 + 10 + 42 + 80);
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012, REQ-FW-041, REQ-FW-083
    fn only_the_normal_device_has_associated_interfaces() {
        let mut b = [0u8; 32];
        for (mode, class) in [
            (Mode::Normal, [0xEF, 2, 1]),
            (Mode::Drive, [0; 3]),
            (Mode::Update, [0; 3]),
        ] {
            assert_eq!(device(mode, &mut b), 18);
            assert_eq!(b[4..7], class);
            assert_eq!(qualifier(mode, &mut b), 10);
            assert_eq!(b[4..7], class);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006
    fn the_configuration_of_the_other_speed_has_its_own_type() {
        for (speed, other) in [(Speed::High, Speed::Full), (Speed::Full, Speed::High)] {
            let mut d = Device::new(Mode::Normal, 1);
            d.speed = speed;
            let (mut b, mut c) = ([0u8; 512], [0u8; 512]);
            let n = configuration(Mode::Normal, other, &mut c);
            c[1] = 7;
            let all = su([0x80, 6], [0x0700, 0, 512]);
            assert_eq!(d.setup(&all, &mut b), Reply::Data(n));
            assert_eq!(b[..n], c[..n]);
        }
    }

    #[test]
    // TRLC-LINKS: REQ-FW-012
    fn the_driver_is_asked_for_the_editor_interface() {
        for speed in [Speed::High, Speed::Full] {
            let (mut c, mut m) = ([0u8; 512], [0u8; 256]);
            let n = configuration(Mode::Normal, speed, &mut c);
            let is_editor = |w: &&[u8]| matches!(w, [9, 4, _, 0, 2, 0xFF, ..]);
            let editor = c[..n].windows(9).find(is_editor).unwrap();
            msos20(speed, &mut m);
            assert_eq!(m[18..23], [8, 0, 2, 0, editor[2]]);
            // the length of the whole set, and of its two subsets
            assert_eq!([m[8], m[16], m[24]], [178, 168, 160]);
        }
    }

    /// A SETUP packet from `[bmRequestType, bRequest]` and `[wValue, wIndex, wLength]`.
    fn su([rt, req]: [u8; 2], [value, index, length]: [u16; 3]) -> Setup {
        Setup {
            rt,
            req,
            value,
            index,
            length,
        }
    }

    /// GET_DESCRIPTOR `[wValue, wLength]`.
    fn get(d: &mut Device, b: &mut [u8], [v, len]: [u16; 2]) -> Reply {
        d.setup(&su([0x80, 6], [v, 0, len]), b)
    }

    fn device_then_address(d: &mut Device, b: &mut [u8]) {
        assert_eq!(get(d, b, [0x0100, 64]), Reply::Data(18));
        assert_eq!(&b[8..12], &[0x09, 0x12, 0x01, 0x00]);
        assert_eq!(d.setup(&su([0, 5], [7, 0, 0]), b), Reply::SetAddress(7));
        assert_eq!(get(d, b, [0x0200, 9]), Reply::Data(9));
    }

    fn serial_string(d: &mut Device, b: &mut [u8]) {
        assert_eq!(get(d, b, [0x0303, 255]), Reply::Data(22));
        assert_eq!(&b[2..8], &[b' ', 0, b' ', 0, b' ', 0]);
        assert_eq!(b[20], b'7');
        assert_eq!(get(d, b, [0x0309, 255]), Reply::Stall);
    }

    fn configure_and_alternates(d: &mut Device, b: &mut [u8]) {
        assert_eq!(d.setup(&su([0, 9], [1, 0, 0]), b), Reply::Configure(1));
        let alt =
            |d: &mut Device, b: &mut [u8], [i, a]: [u16; 2]| d.setup(&su([1, 11], [a, i, 0]), b);
        assert_eq!(
            alt(d, b, [1, 1]),
            Reply::Interface {
                interface: 1,
                alt: 1
            }
        );
        assert_eq!(alt(d, b, [3, 1]), Reply::Stall);
    }

    fn clock_and_msos(d: &mut Device, b: &mut [u8]) {
        // UAC2 clock: CUR and RANGE
        let r = d.setup(&su([0xA1, 1], [0x0100, 0x1000, 4]), b);
        assert_eq!(r, Reply::Data(4));
        assert_eq!(u32::from_le_bytes(b[..4].try_into().unwrap()), 48_000);
        let r = d.setup(&su([0xA1, 2], [0x0100, 0x1000, 14]), b);
        assert_eq!(r, Reply::Data(14));
        // MS OS 2.0 set
        assert!(matches!(
            d.setup(&su([0xC0, 2], [0, 7, 512]), b),
            Reply::Data(178)
        ));
    }

    #[test]
    // TRLC-LINKS: REQ-FW-006, REQ-FW-012
    fn enumeration_sequence() {
        let mut d = Device::new(Mode::Normal, 1234567);
        let mut b = [0u8; 512];
        device_then_address(&mut d, &mut b);
        serial_string(&mut d, &mut b);
        configure_and_alternates(&mut d, &mut b);
        clock_and_msos(&mut d, &mut b);
    }
}
