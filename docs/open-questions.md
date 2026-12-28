# Open questions

## host

- Physical meaning of panel switch indices 0–19 and encoders 0–7 (spec 06 §5.1, §5.3) and
  LED ring ↔ footswitch order (spec 06 §6): our assignment is one table,
  `host/crates/ohfw-app/src/controls.rs`; check on a unit (photos of the panel PCB or a
  probe of the vendor UI) before any change.
- LED dimming: with the panel firmware's PWM set-up (MCR = 0, spec 06 §6) colour values do not
  dim in the simulator; the firmware uses full-on/off channels. Keeping
  the vendor panel firmware (owner decision) means no dimming unless the unit shows otherwise.
- Unit serial number location (spec 11 §2): the USB serial string carries 0 until it is known.
- Display backlight brightness control (spec 07 §1.4): not known; the setting is stored but
  has no effect.
- Encoder counts per detent: we assume one full quadrature cycle per detent (4 counts on
  encoders 0–5, spec 06 §5.3 "full").
- The vendor panel firmware reports a spurious encoder 5 event at start in the simulator
  (floating P5.2, panel-side warning); the host passes it on like any event.
- The 0.5 s wait after READY and the 0.45 s hold-off are enforced by the BSP's `PanelLink`;
  the 16-byte UART0 FIFO needs a poll at least every ~0.6 ms while a message arrives: the
  firmware polls from a 100 µs SysTick interrupt. An interrupt-driven UART0 receive in the
  BSP would be cleaner.
- GPDMA for I2S0 (USB audio ↔ DSP 1, spec 05 §3) on the M0 is not in the SDK yet.
- First-start claim of the USB-drive region reads 258 MiB; on a unit about 6 s (usb-drive.md
  UD-1), in the simulator ~20 min wall: scenarios start from a claimed fixture made by the same
  code.
- Physical control mapping (encoder/switch numbering), LED dimming (the panel firmware's PWM
  does not dim: colours are quantized to on/off) and the unit serial number's storage need a
  unit; see the items above.

- **Owner decision — USB identity in update mode.** The update service (spec 08 §7, crate
  `ohfw-update`) is compatible with the vendor's updater protocol. For the official tool to find
  the unit, update mode would have to enumerate with the stock device's VID/PID and strings (spec 08 §2,
  whose strings are also pending owner review). Planned: a compile-time option, off by default;
  the default identity is our own test ID (pid.codes 0x1209/0x0001, pending). `hxupdate --device`
  finds a unit only by the stock identity 0x0E41/0x424A. A unit that shows our test identity is not
  found, so there is today no way back with hxupdate from firmware that uses it. (With a simulator over
  USB/IP the identity plays no part, so runs there say nothing about `--device`.) Until the update service is
  complete the firmware is not installable (host/README.md).

- **A loud sound that ends by itself.** The unit opens the guard after a bypass, so the limiter starts afresh.
  When a sound far over full scale just ends, the limiter lets go by about 1 dB in 11.5 ms, which is silence
  for two seconds after 217 dB (`dsp-shut` measures it). Whether the limiter should start afresh there too is
  open: it must not open while the sound only pauses.

- **Time of a main-loop pass.** The limit is 10 ms (REQ-FW-351), and 2 ms while a client
  uploads a file (REQ-FW-350). A pass above 2 ms is logged as OVERBUDGET; a gap of 20 ms between two
  passes is logged as DEADLINE and fails a scenario. The DSPs make the
  sound, so it goes on in a long pass, but a note waits. The watchdog of the DSP link counts 20 ms at most for
  a pause of the host, so a long pass does not start a DSP again. In the simulator, with the 13 sample items:
  - drawing keeps to its share (below 1 ms);
  - whatever goes over the FAT or a folder of the drive moves 6 sectors in a pass at most (host test), also
    when the drive is full and a file lies in 512 pieces;
  - the change of a preset takes 3 to 6 ms, and 8.6 ms with a capture and a cabinet that were not loaded ahead;
  - reading the library at start and after the drive takes 1.4 to 1.7 ms of each pass for 2 KB of a file;
  - PRESET_LIVE and PRESET_PUT: one pass of about 4.5 ms, of which the JSON is 1.6 µs a byte. The parser
    (`soundpack::json`) works on the whole text; reading it in steps would need another one.

## dsp

- Board audio wiring (docs/dsp-io.md): ADC data pins (P13/P19 assumed, spec 05 §1.1 lists no
  receive port), the second DAC data pin (P20 assumed), TDM frame delay (MFD 1 both ways, chosen as the less harmful), clock edge, frame sync polarity
  and bit order (CKRE, LFS, LSBF 0 assumed), which
  converter slot carries which jack, the guitar low/high-gain pair and how to combine it.
- DSP 1 → DSP 2 link-port pairing (DSP 1 LP1 → DSP 2 LP0 assumed: spec 03 §5 calls it
  the most likely one, unverified).
- DDR2 part, size and timing: `dsp/board/ddr2.ext` holds placeholders from the toolchain's
  boot test; the engine assumes ≥ 32 MiB and uses all of it (delay arena 4 MiB, DDR2 code/data 2 MiB, looper 24 MiB); a smaller part would halve the looper first.
- Host I2S0 (USB audio) on the DSP side: which DSP and which pins is not known. The engine uses pins of our own
  choice on DSP 1 and, only when the host asks for it in HELLO (dsp/board/pins.txt), **drives three of them**
  (P05, P08, P20); spec 05 §1.1 knows no use for these, and calls P06,
  where the engine listens, an output for S/PDIF. DSP 2 drives P20 as second converter data, also a
  guess and only when the host asks for it. If the board drives such a pin too, two outputs work against each other: `first-trials.md`, section 1.
- SPI slave transmit timing: the TIMOD=01 request rises when TXSPI enters the shift register
  (as open-helixlt-sim models it, HWR 16-21); a word written in the interrupt goes out two
  slots after the word just received, as the SDK template assumed (engine/hw_spi_isr.s).
  UNVERIFIED on hardware: a one-slot difference shows as the control word sent twice.
- Ready line at start-up (resolved 2026-11-29): the "SPI slave active only ~95 µs after
  the ready line" seen earlier was the line going low at the start of main, not a late slave.
  `ready_init` set FLG2 and then FLG2O in two bit operations; while FLG2O = 0 a FLAGS read
  gives the pin level, so the second read-modify-write wrote the low pin level back as the
  value and the pin drove low right away (PGR A-5, 4-90). The line then fell before the link
  was set up (by ~95 µs then, ~30 ms once the start-up tables came), and a host clocking
  2 ms after it got DSP 2's frames off its receive slots. `ready_init` now writes the value
  from a register before setting the select; dsp-render's host waits for the high-then-low,
  as the BSP does, and link_check's link_boot clocks 1 ms after it and requires the first
  frame on the host's first slot. A long spin taking less simulated time than its cycle
  count after the clock change was reported to the simulator. Hosts still
  wait ≥ 1 ms after ready before the first frame.
- FLAG2 of each DSP: its purpose on the board is unknown, and so is whether the host reads FLAG3 (spec 03 §2
  names both). The engine holds FLAG2 high and reports ready on FLAG3 alone, as the maker's
  firmware does in the simulator (open-helixlt-sim docs/open-questions.md, board 2; not measured on a unit).
  At the first contact with a unit both pins of both DSPs are measured before our program drives either (docs/first-trials.md).
- Link port between the DSPs: `dsp/board/pins.txt` cannot be compared for its pins, because the simulator carries
  whole words from port to port and has no levels of the single pins. That DSP 1 transmits on LP1 and DSP 2
  receives on LP0 comes from spec 03 §5, origin not recorded. Only a measurement on a unit shows that nothing else
  drives these pins; like the other pins of the list they must be measured before the first load.
- Ready line level before the application drives it (spec 03 §2): reads low in the simulator
  from reset; a host should not take a low level before the boot stream ends as "ready".
- Host link under load: the main loop can be busy for several milliseconds (graph builds that
  clear DDR2 delay lines, synth envelope set-up), longer than the 8-frame receive ring
  (3.2 ms); frames that would overwrite an unread buffer are dropped and the host must resend
  them (docs/dsp-protocol.md §1). A DMA-driven receive or a cheaper
  graph build would make drops rare.

## dsp link hand-off

- **Blocks repeated or skipped between the DSPs while DSP 2 builds a graph: resolved.**
  DSP 1 starts every link transfer from its converter interrupt, DSP 2 takes the block in its
  own (two receive buffers swapped there) and starts its periods about half a block after DSP
  1's, aligned at start-up to DSP 1's link blocks; host messages act at fixed blocks after
  their arrival, and a graph being built does not run (docs/dsp-protocol.md §7).
  The build-time exception is gone: any miss (LOAD word 6) fails render_all.sh, link_check.sh
  and det_check.sh. Left: the phase alignment and the arrival stamps rest on the converter
  interrupt's entry time; a host word or start target that falls within its entry jitter (a
  few cycles) of a period start can land either side (on the unit the host's clock and the
  converters' are not locked anyway, so this only matters for reproducible simulations).
