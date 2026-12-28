# Host firmware architecture (LPC4350: Cortex-M4 + Cortex-M0APP)

`host/` is the host-controller firmware, in Rust (`no_std`) on the SDK's `lpc43xx-hal` and
`helixlt-bsp` (open-helixlt-sdk). It is developed and tested only in the simulator
(open-helixlt-sim); nothing is loaded onto a unit (ADR-FW-SIMULATOR-ONLY).

## 1. Layout

| path | what | target |
|---|---|---|
| `crates/ohfw-gfx` | drawing into the frame buffer (spec 07 x1555, 800×480) from a list of shapes, in bands of which only the changed ones are drawn; antialiased fonts and signs | any (tested on the PC) |
| `crates/ohfw-screen` | how a sound module looks, from its `UIJS` and `PARM` alone (`docs/host-ui.md` §1); also in Sound Studio | any, wasm32 |
| `crates/ohfw-proto` | wire formats: CRC-32, M4↔M0 mailbox map, USB descriptors and control requests, MSC BOT/SCSI, OHEP frames | any |
| `crates/ohfw-app` | everything that decides behaviour: `app` (state and pages), `ui` (the unit's own pages), `library` and `module` (items and their checks), `engine` (placement, graphs, resources, messages to the DSPs), `editor` (OHEP requests), `format` and `pjson` (files and JSON), MIDI, tempo | any |
| `crates/ohfw-store` | slot store with torn-write safety, backup copy, drive-region claim and release, FAT32 | any |
| `crates/ohfw-update` | update service (spec 08 §7) | any |
| `fw/m4` | M4 image: start-up, main loop (`pass`), and the glue to the hardware (`display`, `inputs`, `storage`, `dsp`, `usbside`, `m0`, `svc`, `start`, `rescue`, `update`, `console`) | thumbv7em-none-eabihf |
| `fw/m0` | M0 image: USB device | thumbv6m-none-eabi |
| `tools/ohfw-xtask` | build, package, eMMC fixture, simulator runs, PC previews | PC |
| `tools/ohfw-ux` | the unit's screens and controls in a web page | PC |

All behaviour is in the host-testable crates; `fw/` only connects them to the hardware.

## 2. M4

Start-up (`fw/m4/src/start.rs`, then `main.rs`). Before step 1 the entry starts the watchdog and the start is written
down as not finished; after three such starts `rescue.rs` runs update mode instead (`failed-starts.md`):

1. `Board::take` (the BSP's start state, not checked on a unit: DSP resets held, I2S muted, EXT AMP open, display off, panel
   in reset), heap in SDRAM, console USART2.
2. Splash in frame buffer 0, LCD on (spec 07).
3. M0 released with the mailbox initialised; serial number sent (spec 08 §2; 0 until spec 11
   §2 tells where the serial is stored).
4. eMMC bring-up (BSP, spec 09 §1 incl. the addressing rule), drive-region check/claim, the store
   (`docs/preset-format.md`).
5. `App::new`: settings, preset names, songs, last preset (an empty preset on an empty store).
   Footswitch 1 held: safe start, no file of the library is read and no sound of it is used.
6. Panel normal start (spec 06 §2.3; the BSP holds messages back for the 0.45 s hold-off and
   the 0.5 s after READY). The panel firmware is never reprogrammed: a version mismatch or a
   silent panel is reported and the firmware continues without it (ADR-FW-PANEL-KEEPS-UNIT-
   FIRMWARE; spec 06 §2's reprogramming rule is deliberately not implemented).
7. DSP boot of record 2 when it holds an engine image (spec 03 §3.3 via the BSP, our stream
   words = the stored bytes read as u32 LE, tag-3 order "as stored"; the BSP waits per DSP for
   the application's ready high-then-low, since the line reads low from reset), then both
   run-time links (buffers in local SRAM bank 2) and HELLO, which also names the pins of unknown use that
   the DSPs may drive: none (`engine/pins.rs`). The main loop runs meanwhile, about every other
   millisecond (`boot.rs`), so the unit shows its pages, reads the library and takes footswitches and
   MIDI. The image is read in pieces of 8 KiB and stays in RAM for the next start of a DSP.
8. Service interrupt: SysTick every 100 µs polls the panel UART and MIDI DIN into queues
   (`svc.rs`): their 16-byte FIFOs would overflow during a screen redraw. The same interrupt
   services both DSP links (`dsp::service_isr`): a link frame takes about 400 µs at 20.4 MHz and
   its completion flag is a single latch, so polling from the main loop (which may redraw the
   LCD for tens of ms) loses frames. The main loop only queues commands and takes events.

Main loop, one pass (`pass.rs`): panel messages and host-read switches → `App::switch` and
`encoder`; pedals every 20 ms (spec 10 §3); MIDI from DIN and USB → `App::midi_in`; reports of the DSPs →
`App::report`; `App::tick` and one step of the work that takes longer (`App::service`: read the library,
check an upload, open a module, load ahead); one frame of the editor; messages to the DSPs; the effects
(`Out`: MIDI, drive mode, one changed LED ring); then the display list is
compared with the one on the screen, and changed bands are drawn into the hidden frame buffer until the
time for drawing is used up. The buffers are swapped at the next LNBU (spec 07 §1.3) when all bands are
done. The measured times are in `docs/open-questions.md`.

A DSP lets its outputs fade out when it gets no new frame of the main loop for 1 s. No pass takes so long in
normal work: the longest that was measured in the simulator is 8.6 ms, the change to a preset whose capture and
cabinet were not loaded ahead. The store and the drive are checked and formatted before the main loop runs. Two
things may take longer, and the sound goes away for that time:

- "Back up" and "Restore the backup" copy up to 161 places in one pass. How long that takes on a real eMMC is not
  measured.
- An eMMC that does not answer holds the pass until the limit of the driver, twice for one access.

Memory (`fw/m4/memory.x`): code and read-only data in SDRAM from 0x2800_0000 (the header entry
is a trampoline in local SRAM, spec 02 §4.3), data/stack in local SRAM bank 1, heap 4 MiB at
0x2820_0000, frame buffers at 0x2860_0000, M4↔M0 bulk buffers at 0x2878_0000.

## 3. M0 and the mailbox

The M0 runs only the USB device (`docs/host-usb.md`). It and the M4 talk through the SDK
mailbox (4 KiB at 0x2000_F000) with our message numbers (`ohfw-proto::mbox`): HELLO, SERIAL,
USB_STATE, USB_MODE, MIDI_IN/OUT (USB-MIDI event packets), EDITOR_RX/TX/RX_DONE (frames in
shared SDRAM), MSC_READ/WRITE/DONE/EJECT (sectors in shared SDRAM, ≤ 64 per request). The M4
owns the eMMC; the M0 never touches it.

## 4. Library

The items are files in three folders of the USB-drive volume (`/SOUNDS`, `/IRS`, `/MODELS`). The M4 has
little memory to spare, so it never holds a file as a whole: a check (`module::Check`) reads it in pieces
of 2 KiB, one a pass, and keeps the header, where each chunk is, and the SHA-256, whose first 16 bytes
are the item's id. Files from the drive and from an upload go through the same check. At most 256
items are kept in the index; the files beyond that are listed with the reason.

What a preset uses is opened (`library::Shelf`): `UIJS`, `PARM` and the module's presets are parsed,
one module in a pass. The machine code (`DSPX`) goes from the eMMC to the DSP in the pieces of the
`RES_DATA` messages. While nothing else is to be done, the next preset in the direction last moved, or
the one selected in the list, is opened and its code sent ahead (`loader.rs`). When another preset is
chosen, what it does not want of that is given up. Reading the library waits while a chosen preset is
sent.

## 5. DSPs

Protocol: `docs/dsp-protocol.md`. The host decides the placement (`engine/place.rs`) from the figures in
the module headers and the room of each DSP (`soundpack::limits`, from its `abi/limits.toml`): every way to cut the three chains is tried and the one
with the lowest worst load is taken. A model or an impulse response that a block uses adds the cycles
and the internal memory of its shape, and each DSP takes a limited number of nodes with one (`limits::MODEL_NODES`, `limits::IR_NODES`). A DSP takes 32 nodes
in all, 4 and 10 of which are the engine's own (`place::NODES`). A file
whose shape has no figure is refused when it is checked. DSP 1 runs the tuner on the guitar input and the first blocks of
the chains, then the link (one crossing); DSP 2 runs the rest, the looper, the metronome, a strip for
each part that has sounds onto a stereo bus, the output guard, and its copies to the main, XLR and phones outputs. The volume of the unit is no node: the engine puts it on the outputs (VOLUME), and the host sends it ahead of all that waits. A
large module has its DSP to itself. A whole-unit module has one part on each DSP; both get the same
messages in the same order, and when one is refused the preset before it plays on.

From the moment a preset is chosen until its graph is built, nothing of it goes to the graph that plays: no
control, strip, pattern (`Engine::awaits`), and its tempo waits until it plays (`Loader::tempo`). All of it is in the
new graph. What the player had is kept (`InUse`: preset with snapshot, tempo, pattern page), so a preset that is
refused leaves no trace. After a load, taken or refused, the pedals, the tuner, the metronome and the sustain pedal
are put into the graph that plays (`App::restore_tools`).

A preset load first sends the code and data that a DSP does not have yet, while the old graph plays.
Each resource asks for an acknowledgement at its end, which the DSP gives after it has checked it. Every
32nd piece of data asks for one too: no more than 64 pieces are on the way beyond the last answer, so the
DSP has room for notes. What is played meanwhile is for the old graph and has a queue of its own that goes
first (`resources::Port`), with what had been sent for its nodes just before, such as a button that is let go; the
end of a note is never dropped. The new preset begins with the last value of each
bend, controller and knob, and with nothing else that was played before. When
neither DSP lacks anything, both graphs (GRAPH_BEGIN … GRAPH_END) go out together. The unit is silent from
GRAPH_BEGIN until both play, so the main loop leaves its library and screen work until all of it is sent
(`Engine::is_switching`, 10 ms at most). If a DSP takes nothing
for 2 s, or refuses a part of a whole-unit sound, the new graphs are dropped unsent: the old preset plays
on with its edits and its loop, and a message says so. Parameters, bypass, notes, transport,
patterns, mixer, tuner and looper commands are live messages. A mono module on a stereo signal runs as
two nodes. A module with one input and two outputs, one that takes a neural model, and a drive or an
amplifier get a mono-sum node on a stereo signal instead; for a drive or an amplifier without a model the
player can choose two nodes (`engine::plan::input` decides for the graph, the load and the display).

TRANSPORT gets its tempo and place when it is handed to the link, so that a place never comes late; one that waits
is enough. When a DSP has started again it jumps to the place of the song, and the other one works off what it is
away from there. A DSP answers for each graph once, in their order, with GRAPH_LIVE or the refusal of its end: the
host counts these answers, and frees nothing before the last graph plays. The notes of a MIDI source that sound on
MIDI out end when the source says so, when its graph or its DSP is gone, and when the channel changes.

Tuner, looper and metronome are in every graph but take time only while they are in use; the host
counts them then (`Engine::has_room`). The graph brings the state of the metronome, which is on in a new node. When the tuner does not fit, the sounds with a node on DSP 1 are
bypassed, and the tuner starts 20 ms after that message has gone (the engine fades for 10 ms). What the
player, a snapshot, MIDI or a fault wants of a block meanwhile is kept and sent when the tuner stops.

A DSP has stopped when its link says so, when it reports a fault of its link, or when its engine, which
reports its load four times a second, has reported nothing for 0.6 s, or has a graph for 3 s that it
does not play, or refuses a graph twice in a row: the first time the unit sends it once more. Both
within a second are one stop. The unit starts the DSP again in the main loop, as at power-on
(`Main::restart_dsps`), and sends it everything anew. When that fails the DSP stays down, a message says
so, and it is tried again after a pause that grows from 5 s to 30 s; the other DSP plays on.

Which sound is to blame is decided when the DSP runs again (`app/stops.rs`, `docs/host-ui.md` §9), in this order:

1. The sound that the DSP names in word 7 of its first message is held back. It is believed only after a
   stop that the unit did not cause. The DSP finds it in a word that lasts over the reset in the
   simulator; whether it does on a unit is not known.
2. The module that was added last is held back when it can have run on that DSP.
3. Three stops within a minute with one preset: this preset plays without its sounds (`app/failing.rs`).
4. Three with several presets: the sounds that played at each of them are the suspects.
5. A stop without any sound, less than a minute after another one: the DSPs get no graph any more until the
   player does something. One that stops once more stays in reset until then; the other one is left running.

Both DSPs can run while the guitar does not get from DSP 1 to DSP 2. Only DSP 2 sees that, and its load
report counts the blocks it missed. A report counts when DSP 1 has played a graph since the one before. When
more than half of the blocks are missing in two reports in a row, DSP 2 is started again, and no sound is
suspected. After five such starts without success the unit says that
the guitar is not heard and leaves it at that (`app/link.rs`).

A model or an impulse response is chosen with a new graph, never with a change of the graph that plays,
also from a pedal, a footswitch, a snapshot or the editor. While the player turns the knob through a list
nothing is loaded until it rests for 0.4 s or is pushed (`loader.rest`).

## 6. Decisions

The architecture decisions are in `model/decisions.yml`; these are the smaller ones.

| decision | alternatives | reason |
|---|---|---|
| All behaviour in host-testable crates, `fw/` thin | logic in the firmware binaries | testable on the PC in milliseconds; the simulator runs only integration scenarios |
| Code in SDRAM, trampoline entry in local SRAM | everything in 128 KiB local SRAM | the UI, fonts and protocols exceed 128 KiB; spec 02 §4.3 asks for a local-SRAM entry |
| A list of shapes for each frame, compared band by band, changed bands drawn into a back buffer | drawing changed parts from the page code | pages stay simple functions of the state, and the time of a pass is bounded |
| SysTick 100 µs service for panel/MIDI UARTs and the DSP links | per-peripheral interrupts | one place, bounded latency; READY (17 bytes) exceeds the 16-byte FIFO; a link frame is ~400 µs |
| Store inside the USB-drive region's reserved runs | above 0x3B7607; small spec 09 gaps | spec 11 §2 (per-unit data candidates); covered by the drive claim's uniformity check |
| Own USB identity 1209:0001, own interface set | spec 08's 0e41:424a descriptors | the vendor's host software must not talk to our interfaces |
| LED colours quantized to full channels | colour mixing | it is open whether the panel firmware's PWM dims (spec 06 §6) |
| Control channel default 16 | channel 1 | keyboards send on 1; CC 64 must be sustain, not tap |
