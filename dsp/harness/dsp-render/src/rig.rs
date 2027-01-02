// ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
//! The simulated board of `dsp-render`: two ADSP-21469 with the host stand-in, the DAI tap and
//! the USB loopback, wired as on the DSP-only board, and the debugging hooks the
//! `DSP_RENDER_*` environment variables turn on.

use crate::cli::{read_stream, Args};
use crate::host::{self, HostStub};
use board::audio::DaiTap;
use board::cosim::{Board, ChipId, NetKind, Port, PortKind, Pull};
use board::dsp::{self, DspChip};
use board::wiring::{DspClocks, DspPin};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// The last PCs of DSP 1 (`DSP_RENDER_TRACE`).
pub type Ring = Arc<Mutex<VecDeque<(u32, String)>>>;

pub struct Rig {
    pub b: Board,
    pub hs: ChipId,
    pub d1: ChipId,
    pub d2: ChipId,
    pub tap: ChipId,
}

/// The data pins of the converters, and the bit clocks from the frame sync to their first bit: as the engine sends and
/// expects them (AUDIO_PIN_* and AUDIO_MFD_* of engine/board_dsp.h). Nobody knows the format of the real ones; with
/// another one here, every input is doubled and every output halved. dsp-tests, hwconv, covers both.
const CONVERTER_PINS: [u8; 4] = [13, 18, 19, 20];
const CONVERTER_DELAY: u32 = 1;

// TRLC-LINKS: REQ-FW-050, REQ-FW-425
fn dsp_chip(name: &str, waits: bool) -> Box<DspChip> {
    // the board's clocks (DspChip::new starts without them)
    let mut chip = DspChip::new(name, adsp2146x::Config::default(), DspPin::Flag(3));
    chip.per.set_accelerator_waits(waits);
    chip.clocks = DspClocks {
        data_delay: CONVERTER_PINS.map(|pin| (pin, CONVERTER_DELAY)).to_vec(),
        ..DspClocks::default()
    };
    Box::new(chip)
}

/// The host stand-in for the boot streams of `a`.
// TRLC-LINKS: REQ-FW-050
fn host_stub(a: &Args) -> Result<HostStub, String> {
    let s1 = read_stream(&a.ldr[0])?;
    let s2 = match a.ldr.get(1) {
        Some(p) => read_stream(p)?,
        None => s1.clone(),
    };
    let mut stub = HostStub::new(&[s1, s2])?;
    for d in 0..2 {
        stub.set_pad(d, a.link_pad);
    }
    stub.set_link_start(a.link_start);
    Ok(stub)
}

impl Rig {
    /// The board of `a`, wired, with its debugging hooks, not yet powered.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    pub fn new(a: &Args) -> Result<Rig, String> {
        let mut b = Board::new();
        let hs = b.add(Box::new(host_stub(a)?));
        let waits = !a.no_accelerator_waits;
        let d1 = b.add(dsp_chip("dsp1", waits));
        let d2 = b.add(dsp_chip("dsp2", waits));
        let tap = b.add(Box::new(DaiTap::default()));
        let mut r = Rig { b, hs, d1, d2, tap };
        r.usb_audio();
        for (k, d) in [d1, d2].into_iter().enumerate() {
            r.connect_dsp(k, d);
        }
        r.connect_links();
        r.ddr2_size(a.ddr2_mib);
        r.debug_logs();
        Ok(r)
    }

    // TRLC-LINKS: REQ-FW-010
    pub fn host(&self) -> &HostStub {
        self.b.get::<HostStub>(self.hs).unwrap()
    }

    // TRLC-LINKS: REQ-FW-010
    pub fn host_mut(&mut self) -> &mut HostStub {
        self.b.get_mut::<HostStub>(self.hs).unwrap()
    }

    // TRLC-LINKS: REQ-FW-050
    pub fn dsp(&self, id: ChipId) -> &DspChip {
        self.b.get::<DspChip>(id).unwrap()
    }

    // TRLC-LINKS: REQ-FW-050
    pub fn dsp_mut(&mut self, id: ChipId) -> &mut DspChip {
        self.b.get_mut::<DspChip>(id).unwrap()
    }

    /// USB audio (spec 05 §3) on DSP 1's DAI P05 (DSP -> host) / P06 (host -> DSP), with a
    /// loopback as the host end (host::UsbLoop)
    // TRLC-LINKS: REQ-FW-006
    fn usb_audio(&mut self) {
        {
            let t = self.b.get_mut::<DaiTap>(self.tap).unwrap();
            t.i2s0.dsp = 1;
            t.i2s0.tx_pin = Some(5);
            t.i2s0.rx_pin = Some(6);
        }
        let usb = self.b.add(Box::new(host::UsbLoop::new()));
        self.b.connect(
            "i2s0",
            NetKind::Channel,
            &[
                (usb, Port::new(PortKind::Audio, 0)),
                (self.tap, board::audio::I2S0_PORT),
            ],
        );
    }

    /// The host's SPI and GPIOs to DSP `k` (0-based), and the DSP's DAI pins to the tap.
    // TRLC-LINKS: REQ-FW-050, REQ-FW-010
    fn connect_dsp(&mut self, k: usize, d: ChipId) {
        let (hs, b) = (self.hs, &mut self.b);
        let n = k + 1;
        b.connect(
            &format!("spi{n}"),
            NetKind::Channel,
            &[(hs, host::spi_port(k)), (d, dsp::P_SPI)],
        );
        b.connect(
            &format!("reset{n}"),
            NetKind::Wire(Pull::Down),
            &[(hs, host::reset_port(k)), (d, dsp::P_RESET)],
        );
        b.connect(
            &format!("cs{n}"),
            NetKind::Wire(Pull::Up),
            &[(hs, host::cs_port(k)), (d, dsp::P_SPIDS)],
        );
        b.connect(
            &format!("ready{n}"),
            NetKind::Wire(Pull::Up),
            &[(hs, host::ready_port(k)), (d, dsp::P_READY)],
        );
        for pin in 1..=20u8 {
            b.connect(
                &format!("dsp{n}_dai{pin}"),
                NetKind::Channel,
                &[
                    (d, dsp::dai_port(pin)),
                    (self.tap, DaiTap::port(n as u8, pin)),
                ],
            );
        }
    }

    /// spec 03 §5: LP1 transmits, LP0 receives on each DSP
    // TRLC-LINKS: REQ-FW-056
    fn connect_links(&mut self) {
        let (d1, d2) = (self.d1, self.d2);
        self.b.connect(
            "lp_1to2",
            NetKind::Channel,
            &[(d1, dsp::link_port(1)), (d2, dsp::link_port(0))],
        );
        self.b.connect(
            "lp_2to1",
            NetKind::Channel,
            &[(d2, dsp::link_port(1)), (d1, dsp::link_port(0))],
        );
    }

    /// `--ddr2-mib N`: a smaller DDR2 part on both DSPs (0: the full one).
    // TRLC-LINKS: REQ-FW-057
    fn ddr2_size(&mut self, mib: u32) {
        if mib == 0 {
            return;
        }
        for id in [self.d1, self.d2] {
            self.dsp_mut(id).sharc.side.ext = Some(Box::new(crate::ddr2size::SizedDdr2::new(mib)));
        }
    }

    /// `DSP_RENDER_SPI`: DSP 1's SPI log; `DSP_RENDER_ECHO`: both DSPs' peripheral echo log.
    fn debug_logs(&mut self) {
        if std::env::var("DSP_RENDER_SPI").is_ok() {
            self.dsp_mut(self.d1).spi_log_from = Some(0);
        }
        if std::env::var("DSP_RENDER_ECHO").is_ok() {
            for id in [self.d1, self.d2] {
                self.dsp_mut(id).per.echo_log = true;
            }
        }
    }

    /// DSP_RENDER_TRACE: keep the last 256 PCs of DSP 1 (crash hunting)
    pub fn trace_ring(&mut self) -> Ring {
        let ring = Arc::new(Mutex::new(VecDeque::new()));
        if std::env::var("DSP_RENDER_TRACE").is_ok() {
            let mut hook = TraceRing {
                ring: ring.clone(),
                stop: stop_pc(),
                frozen: false,
            };
            self.dsp_mut(self.d1).sharc.trace =
                Some(Box::new(move |e: &sharc::TraceEvent| hook.event(e)));
        }
        ring
    }

    /// Prints the trace ring (`DSP_RENDER_TRACE`).
    pub fn print_ring(ring: &Ring) {
        for (pc, i) in ring.lock().unwrap().iter() {
            eprintln!("  trace {pc:#07x} {i}");
        }
    }
}

/// DSP_RENDER_STOP_PC=LO[-HI] (hex): freeze the ring at the first PC in that range
fn stop_pc() -> Option<(u32, u32)> {
    let hex = |v: &str| u32::from_str_radix(v.trim().trim_start_matches("0x"), 16).ok();
    let v = std::env::var("DSP_RENDER_STOP_PC").ok()?;
    let mut it = v.split('-');
    let lo = hex(it.next()?)?;
    let hi = it.next().and_then(hex).unwrap_or(lo);
    Some((lo, hi))
}

/// The trace hook of [`Rig::trace_ring`].
struct TraceRing {
    ring: Ring,
    stop: Option<(u32, u32)>,
    frozen: bool,
}

impl TraceRing {
    fn event(&mut self, e: &sharc::TraceEvent) {
        let sharc::TraceEvent::Insn { pc, insn, .. } = e else {
            return;
        };
        if self.frozen {
            return;
        }
        if self.stop.is_some_and(|(lo, hi)| (lo..=hi).contains(pc)) {
            self.frozen = true;
        }
        let mut q = self.ring.lock().unwrap();
        if q.len() == 256 {
            q.pop_front();
        }
        q.push_back((*pc, format!("{insn}")));
    }
}
