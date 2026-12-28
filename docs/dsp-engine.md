# DSP engine

The audio engine of the two ADSP-21469 DSPs: `dsp/` (C and SHARC assembly, built with
open-sharc-toolchain). It holds no sounds: effects and instruments are sound modules, which the host
loads while others play (open-helixlt-sounds `docs/sound-modules.md`). Protocol:
`docs/dsp-protocol.md`. Pins and board assumptions: `docs/dsp-io.md`. Loads: `docs/dsp-budget.md`.

## Layout

| path | what |
|---|---|
| `dsp/include/` | `dsp.h` (rate, buffer map), `proto.h` (protocol constants), `arena.h` (sizes of the memories). The interface of modules, `block.h`, is in open-helixlt-sounds `crates/soundpack/abi` |
| `dsp/lib/` | math (`dmath`), filters (`filt`), the FIR kernel |
| `dsp/engine/` | the graph (`graph.c`), one node for one block (`run.c`), every call into a sound (`call.c`: which sound a stop was in, and the marks at the end of the stack), the module loader (`module.c`), the resource store (`res.c`), notes and controls to parts (`route.c`), sequencer (`seq.c`), transport, load meter (`watch.c`), how loud each sound is (`level.c`), the volume of the converter outputs (`volume.c`), dispatcher (`proto.c`), the queue of host messages (`msgq.c`), arenas (`mem.c`), link layer (`ohl.c`, OHL from the SDK); hardware: `hw_*`, `acc.c` (FIR accelerator), `board_dsp.h` |
| `dsp/blocks/` | what the engine has itself: mixer (gains, pan, strip), tuner, looper, metronome, the guard of the outputs |
| `dsp/nam/` | the neural amp, a service for modules |
| `dsp/asm/` | hand-written and generated kernels (sharc-cc ABI) |
| `dsp/board/` | memory map (`engine21469.mem`), DDR2 set-up for the loader, `hot_files.txt` (files compiled for speed), `sections.txt` (where their sections go) |
| `dsp/proto/` | `blocks.toml`: the engine's own block types and parameters |
| `dsp/harness/` | Rust: `dsp-tests` (simulator tests), `dsp-proto`, `dsp-render` (DSP-only board, renders WAV), `dsp-native` |
| `dsp/tools/` | checks on the simulated board: sounds (`module_check.py`), changes of sounds (`switch_check.py`), playing while a module arrives (`arrive_check.py`), the engine's limits in time from both sides (`times_check.py`), the cost of the engine (`engine_cost.py`) and of models and impulse responses (`item_cost.py`); `library-cost` in `dsp/harness/dsp-tests` compares sounds on the engine's code with what `soundc` measured |
| `dsp/build.sh` | builds `dsp/target/engine.ldr` |

Everything outside `engine/hw_*` and `asm/` is plain C that also compiles on the build host:
the tests run it in the simulated SHARC and on the host and compare.

## Boot and clocks

The host boots both DSPs with the same stream (spec 03 §3). `sharc-ldr --ext-init` puts the
DDR2 controller set-up at the start of the stream (`board/ddr2.ext`; the board's DDR2 part is
unknown, so the values are placeholders). `main` then programs the PLL to 450 MHz from the
25 MHz CLKIN (PLLM 18, PLLD /2, HWR 23-4 sequence), DDR2 at CCLK/2, link ports at CCLK/3,
starts the host link and drives the ready line low (FLAG3; FLAG2 stays high, docs/dsp-io.md).

Until the host's `HELLO` tells a DSP its number, only the host link runs. Then:

- DSP 1: SPORT1 receives the converter TDM (chained DMA, two blocks), runs its graph, sends
  16 link channels to DSP 2 on link port 1.
- DSP 2: receives the 16 channels on link port 0, runs its graph, SPORT1 transmits the
  converter TDM.

Both are clock slaves of the converter frame clock, so their blocks are locked to the same
48 kHz; there is no drift between them.

The channels of the port go on after its buffers are full, as the manual asks (HWR 11-60, 11-61), and it begins
at an edge of the frame sync. A port that has sent a word too much stays a slot off, and what comes behind a word
that is not whole can be near full scale, behind the guard and the volume. So every period looks at the error bits
of the port, and whether its DMA is still as many words ahead of the slot as after the start (`tdm_watch`). If not,
the data pins go low, the host is told (`NODE_FAULT`, reason 6), and the port starts anew with three silent blocks;
then the volume comes in again from 0. At most one block goes out before that. After the eighth time the port stays
silent until the DSP is reset. The link between the DSPs has its own check, the header of each block; USB audio has a
mark in slot 0, by which the host finds the slots.

## Block size

32 samples (0.667 ms at 48 kHz), `DSP_BLOCK` in `dsp.h`.

- Latency, converter in to converter out: the input DMA fills one block (0.67 ms), DSP 1
  processes it during the next block period and its audio interrupt sends it to DSP 2 at the
  start of the period after; DSP 2's periods start 17 frames later (aligned at start-up to
  DSP 1's link blocks), it processes the block in its next period and its output DMA sends it
  during the one after. Measured (renders/latency.sh, simulator): 117 samples = 2.438 ms
  (one of them lets the low bits of a word know the word after it, hw_line.h),
  plus the converters' own filter delay (typically 0.3-0.5 ms each way).
  With 16 samples it would be 1.33 ms; with 64, 5.3 ms.
- Efficiency: the engine takes at most 32 000 of the 300 000 cycles of a block under stress
  (docs/dsp-budget.md), most of it whatever the length of the block. The convolution partition of open-helixlt-sounds' UPOLS kernel is the block
  size; its cost per sample falls with larger partitions, 32 is their measured sweet spot for
  cab IRs.
- 32 keeps every kernel's SIMD pairs (even sizes) and fits the TDM DMA buffers
  (32 × 8 slots = 256 words per channel and block).

## Graph runtime

Nodes run in the order the host added them. Each node has a class (block type), state in the
internal arena (long delay lines and loops in DDR2), input and output buffer ids, a part, and parameters:

- Parameters are clamped to their range; smoothed parameters ramp linearly at block rate
  over the requested time (20 ms default) and the class recomputes its coefficients each
  block of the ramp. Gains additionally interpolate per sample inside the block.
- Bypass: a 10 ms crossfade between processed and dry output; when fully bypassed the block
  is not run (its tails are cleared when it is re-engaged). Trails bypass fades the block's
  input instead and keeps its output, so delay and reverb tails ring out, and go on when the block
  comes back. Input, output and dry signal each go in a straight line from where they are to where
  the new mode wants them, so a change of mode at any moment makes no step.
- NF_ADD nodes add into their output buffers, which the engine clears before each block:
  mix buses without a mixer block.
- A new graph (preset) fades the DSP's outputs out over 4 ms; the dispatcher holds further
  messages until the fade is done, then clears the graph and frees the arena; GRAPH_END fades
  the new graph in.
- Meters (peak, RMS) on any buffer, the transport (16th steps, swing, sample-accurate step
  triggers computed once per block before the nodes run), and the load meter (EMUCLK cycles
  per block against the 300K available) are reported to the host.

## Host link

The link layer is OHL (`engine/ohl.c`, vendored from the SDK's `templates/dsp/ohl`; see
docs/dsp-protocol.md §1), its endpoint in `engine/host_link.c` (block 2).
The words move by chained DMA (`engine/hw_spi_dma.c`, derived from an earlier link_dma.c of the SDK):
the SPI port receives into a ring of 16 frame buffers (6.4 ms at 20.4 MHz) and the SPIB port,
routed by SRU2 onto the same DPI pins (MOSI P01, MISO P02 driven by SPIB, SCK P03, SPIDS P04),
sends four frames in a circular chain. There is no per-word interrupt; the receive chain
raises one interrupt per completed buffer, which only counts it, so the main loop can tell
how far behind it is. The main loop finds frames in the word stream by the marker of OHL
(the DMA may start anywhere in a host frame) and the CRC, hands them to the link layer, and refills the
transmit frames that have gone out. If it falls a whole ring behind (a long graph build), the
overwritten frames are dropped and the host resends them (docs/dsp-protocol.md §1).
The DSP's frames are therefore not aligned with the host's: the host finds the DSP's marker
at 16-bit granularity. SPI chains take their first block from IISPI/IMSPI/CSPI, not from a TCB
(HWR 3-35, 16-26): the driver writes buffer 0 there and points CP at TCB 1. Left as the boot
left them, IISPI points into program memory.

## Main loop

    forever:
        take link frames, put their messages into the two queues (engine/msgq.c)
        until an audio block is pending: messages for the sounds that are due, else a piece of a
            resource, else a step of the check of a module or of a node's set-up; send reports
        when an audio block is pending: the messages due by it, input -> engine_block -> output

## Tests

`cargo test --release` in `dsp/` (needs the toolchain's `sharc-cc`: `SHARC_TOOLCHAIN_BIN`):
the engine's own blocks in the simulator against their host build, the module loader with good and
bad images, graph runtime and protocol tests. `dsp-render` runs the real image on two simulated DSPs (board model of
open-helixlt-sim) with a host stand-in and renders WAV files.

`dsp-native` (harness) builds the same portable C for the PC as a shared library with the
hardware's memory sizes (not the test image's `DSP_TEST` sizes) and runs two instances like the
two DSPs, DSP 1's link-out buffers becoming DSP 2's link-in buffers in the same block: the
real-time engine behind the UX mode (docs/host-testing.md §2a). Not cycle-exact, no link
latency; `GRAPH_LIVE` and `LOAD` come from `hw_main.c` and are not reported there.

## Renders

`dsp/renders/render_all.sh OUTDIR [scene...]` runs the scenes of `dsp/renders/*.txt` through
`dsp-render` (inputs from `dsp/tools/gen_inputs.py`, modules from `modules.sh`): tuner, looper, tempo
and link. Each run writes the WAV of the 1/4" outputs, the message log and the load summary.

## Interrupts and SIMD kernels

Assembly kernels run with
MODE1.PEYEN (SIMD) and sometimes broadcast or circular modes. Every interrupt entry clears
these modes, the secondary-register selects, ALUSAT and TRUNC (mask 0x00E0A4FF) right after
PUSH STS and before its first store (engine/hw_crt0.s from libsharc-rt, engine/hw_spi_dma_isr.s);
otherwise a store in SIMD mode also writes the secondary register into the next stack word
and corrupts the interrupted frame.

An interrupt gives every register back in its whole width (REQ-FW-366). Code computes with all 40 bits of a data
register and a store keeps 32, so both routes take them through PX in two words. The dispatcher of
`engine/hw_crt0.s` saves R0 to R15, PX, the products and what compiled code may change. It does not save the
registers of the second half (S), the B registers, USTAT1 to 4 and the sticky flags: no handler of the engine uses
them, and `dsp/tools/isr_check.py` looks for them in every image, in all that the handlers reach. So a handler
must not call through a pointer, run a SIMD kernel or set up a ring; the build then stops and names the place.
