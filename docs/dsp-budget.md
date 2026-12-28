# DSP budget

How much time and memory of the two ADSP-21469 the engine takes, and how much is left for sound
modules. **Every figure here comes from the simulator**; none has been measured on a real unit yet.

The figures that soundc, the host and Sound Studio use are in one file, open-helixlt-sounds
`crates/soundpack/abi/limits.toml`. This page says how they are measured. No other file has a figure or
a sum of its own (open-helixlt-sounds docs/sound-modules.md §6).

## Time

A block is 32 samples at 48 kHz: 300 000 cycles at 450 MHz. A DSP counts as full at 270 000 (90 %). The
engine and the modules are counted the same way: the most cycles measured under stress.

`dsp/tools/engine_cost.py OUTDIR` measures the engine image on both simulated DSPs and fails when a
figure is above its limit, a message takes effect late, or a block is left out. Its first lines say
what the stress is.

| what | measured (cycles) | limit |
|---|---|---|
| engine, DSP 1, its longest block | 19 725 | 32 000 |
| engine, DSP 2, its longest block | 28 646 | 32 000 |
| tuner, while open | 10 427 | 11 000 |
| looper, while in use | 12 242 | 13 000 |
| metronome, while on | 1 151 | 1 500 |
| strip | 906 | 1 300 |
| gain | 570 | 800 |
| gain2 | 687 | 900 |
| mono | 596 | 900 |
| the engine's work around a sound of two channels, its bypass ramp included | 1 293 | 1 500 |

Between two blocks the engine works in steps: a frame of the host's link, a message, a part of the check of a
module. A block that falls due waits for the end of the step. The longest step of all scenes is 14 070 cycles.
It is not in the engine's figures: it counts against the 30 000 cycles between full and a whole block, because a
block waits once, whatever plays in it (ADR-FW-BUDGET-WAIT). So the 32 000 cover the engine's longest block alone.
Until 2026-12-24 they were compared with the longest time that was seen, with the wait that happened to be in it
(31 209 on DSP 2): one moment, not the worst. The same time is 29 667 now and is printed without a limit. In place
of that figure, `engine_cost.py` holds block, step and margin together against a period, see below.
Not measured: many parameters in one message, the reset of a
node and a greeting, which the host does not send then; and the words that the link looks through one by one to
find the frames again after a disturbance.

The engine's figures contain the nodes that every graph has: the ways between the DSPs, to the outputs
and over USB, the three strips and, on DSP 2, the guard of the outputs while it turns the mix down. So 238 000 cycles are free for sounds on either DSP with tuner,
looper and metronome off. The targets were 230 000 on DSP 1 and 215 000 on DSP 2.

The last line changes by about 40 cycles from image to image with the same code for it (1 280 to 1 332 were
measured), probably with the place where the linker puts the code.

The last line contains the record of the call and the check of the stack after it (engine/call.c), about 80
cycles for each: here `process` and the ramps of the block, however many there are, which share one. It also
contains the check of the level of each output (engine/level.c), about 130 for two channels.

A bypass with trails costs more while it fades, because the input fades too: 1 424 cycles at the dearest of all
ways between the three modes, settled and turned round half-way (`sound_trails` in `engine_cost.py`, under the same
limit). Trails that only ring read the silent buffer, so nothing fades then. They stay on for as long as the player
leaves them, so what they cost counts in every block.

These figures hold while the host's messages are handled between two blocks. A DSP that is full, with sounds
that have idle work, has no time for all of them there: the rest is done at the start of the next block, which
then takes longer than the sum that the host counts. Eight sounds of 28 250 cycles, the limit of what the
engine does around them and the limit of the engine are 270 000 together. The hardest scene adds a snapshot
every 60 ms that moves all 40 controls of every sound, the most a sound can have. A block takes eight changes
(REQ-FW-218) and a control moves for 20 ms, so 240 of them move at once. The scene runs at twelve moments, which
differ in where the period, the frame of the link and the message meet. Together against the 300 000 of a period:

| | cycles |
|---|---|
| longest block of the full DSP, all scenes and moments | 275 666 |
| longest step before a block | 14 070 |
| margin: the most that the longest block differs between the twelve moments | 1 392 |
| sum | 291 128 |

What is left, 8 872 cycles or 3.0 percent of a period, is the reserve against a new compiler. Block and step
are added whether they met or not. Block and margin are figures from runs, not bounds: that no worse moment or
mix of messages exists is not shown. The longest time that was seen until the outputs were out is 258 138
cycles without the snapshots and 284 555 with them.

The hardest scenes leave nothing to spare in one place: a sound waits 16 blocks for a call of its idle work, which
is the limit.

`engine_cost.py` fails when the sum is above a period, a block or a message is late, or a DSP sends no report for 40 ms. It also
fails when a sound waits longer than 16 blocks for a call of its idle work. A call that is due after every other
block may reach 12 000 cycles into the next period (LOAD word 17), less than the longest step, and one of the
scenes has to show it; any other one starts only when
20 000 cycles are left.

With eight sounds, all three tools and the stress at once the longest block is 45 384 cycles on DSP 1
and 50 366 on DSP 2, under the sum of the limits (71 268).

### What the host counts for a sound, and what it costs

`soundc` measures a sound in its own simulator, without the engine. What the engine's services take (an
item of the library, events, meters, reports) is added there as fixed figures, `RESOURCE_CYCLES` and its
neighbours in `crates/soundc/c/bench_rt.c` of the sounds repository. The test
`soundc_counts_the_services_of_the_engine` calls each service on the engine and fails when it costs more.

`library-cost BLOCKS FILE.ohx ...` plays a sound on the engine's code and in `soundc`'s simulator, block by
block with the same input, notes, settings and response, and fails when the longest block of the engine is
above what the host counts. It runs without the board's interrupts and DMA. A sound with a period longer
than a block needs as many blocks as its period: a 3 s response is read for 3 649 blocks by `reverb/irverb`.

### Neural models and impulse responses

`limits.toml` says what an item of the library adds to what `soundc` measured for the sound that plays
it: a model by its shape, an impulse response one figure for all lengths. The host adds the two.
`dsp/tools/item_cost.py OUTDIR` measures the figures on the engine image with `amp/capture` and with each
C module that plays a response, from the start of the graph on, while the other controls move. The arrival of
the item before that is the engine's, and in its figure above. The figures of this section are of 2026-12-27.

| item | measured (cycles) | limit |
|---|---|---|
| WaveNet with 4x7 and 2x3 layers | 25 200 | 26 000 |
| WaveNet "nano" | 37 289 | 38 000 |
| WaveNet "feather" | 117 822 | 122 000 |
| impulse response of any length, without the wait for the accelerator | 3 535 | 5 500 |
| the wait for the accelerator, for each response | 5 439 | 7 800 |

The length of a response makes no difference, because the module bounds the work of a block: `cab/ircab`
plays at most 1 920 samples on the FIR kernel and the accelerator (3 535 cycles more than its own voice,
with 64 as with 144 000 samples), and the reverb with your own room divides the work evenly (64 cycles more
than its built-in hall). `soundc` holds every
module to that: it measures a module that takes responses once without one and once with the longest it plays
in each of its controls. The figure without counts for the module. If the other one is above it by more than
5 500 for each response, `soundc` refuses the module.

A model also takes internal memory from the 26 000 words of the modules: 5 950 words for 4x7 and 2x3, 10 870
for a nano, 21 290 for a feather (`wavenet_*_words`; dsp-tests, `a_model_gets_the_memory_of_the_limits`).

Two limits do not show in the cycles.

One node on a DSP plays a model, so the unit plays two. The kernels read the weights over the second data
bus, so these lie in internal block 2, where `dsp/nam/nam.c` has one area of the size a feather needs (3 046
words; a nano needs 852, 4x7 and 2x3 632). For more, `nam.c` could divide the area in two halves that small
models take one each and a feather both: the memory of the modules and the time have room for two nanos
(21 740 words, 76 000 cycles). The host would then count "two small ones or one feather". It is not built,
because two models on the unit are enough for now.

The FIR accelerator works beside the processor. Five nodes with a response fit on a DSP, and the host refuses a
sixth (`ir_nodes` in limits.toml): with five the last one sounds, bit for bit, as if it played alone. The
processor waits for memory that the accelerator uses at the same moment. The simulator shows that too, but a
measured block has only what happens to meet in it. So `ir` is measured without this wait, and `ir_wait` adds the
most that it can be for each response, reckoned from the manual.

`item_cost.py` plays each scene with the wait and without it, while the host sends another response, and holds the
difference of the longest blocks to `ir_wait` for each response that plays:

| at once | the wait adds (cycles) | reckoned |
|---|---|---|
| one `cab/ircab` | 5 439 | 7 800 |
| two | 5 657 | 15 600 |
| five | 6 193 | 39 000 |
| one `reverb/irverb` | 2 511 | 7 800 |

`reverb/irverb` as a whole, with a response of 3 s and the wait, took 65 756 cycles at most in 3 700 blocks, of the
66 000 that it may take: 244 are left. A new compiler, a change of the engine or of this sound is measured with it first. The
host counts the wait for it twice, 80 165 in all, so it refuses a little too early and never too late.

Five wait hardly longer than one, because the accelerator works on one channel after the other. That is what these
scenes show and no bound, so the limits do not count with it. With one `cab/ircab` and its response the longest block
of the DSP has 19 291 cycles, with five 50 876. That is the first block of the graph: a sound sets all its
filters there. It counts like any other.

What keeps the longest block short:

- The messages of a block are at most 40 words, eight changes of a parameter without a ramp or six
  with one; the rest follow in the next blocks (engine/hw_main.c, `BLOCK_MSG_WORDS`).
- The pieces of a resource and the set-up of nodes run between the blocks, never in one.
- The check of a module that arrives runs in steps of 32 words between the blocks.
- A change of a parameter does not look at the pieces of a sound that wait beside it: only the start of a graph
  and its nodes do (engine/msgq.c). To fetch one takes some 5 000 cycles.
- The DSP has no instruction for a division: a remainder takes some 280 to 560 cycles, so no loop over the nodes has one.
- The tuner compares four lags of the signal a block; its longest block is the fine step, which must
  see the signal of one moment. The looper clears 1 536 frames of an undone layer a block.

## Memory

| what | words | measured by |
|---|---|---|
| code of the modules of a DSP | 24 576 instructions | dsp-tests, `modules_get_the_code_memory_of_the_limits` |
| state and data of the modules of a DSP, internal memory | 26 000 (26 174 free) | dsp-tests, `a_module_gets_the_memory_of_the_limits` |

The engine's own code and data are beside this, in memory that no module uses: 34 079 of 35 264 instructions
and 8 115 of 8 152 words of data in block 1 (board/engine21469.mem; `build.sh` prints what is left).
1 109 instructions are free in block 1, and `build.sh` refuses an image that leaves fewer than 1 000 there (`dsp/tools/room_check.py`), so
that a mend finds room.

The nodes of the engine have their state in the same internal memory (28 672 words); the free part is
what remains beside the largest graph the host builds. Delay lines and tables above that are in DDR2.

## DDR2 layout

Data addresses of 32-bit words: 1 MiB is 0x40000 words. All code is in internal memory.

| range (words) | MiB | what |
|---|---|---|
| 0x200000-0x2FFFFF | 4 | delay lines and other external state of the modules (`EXT_ARENA`) |
| 0x300000-0x30FFFF | 0.25 | data of the engine that is seldom used |
| 0x310000-0x31FFFF | 0.25 | host messages that wait for their block (`MSGQ_ARENA`) |
| 0x320000-0x41FFFF | 4 | resources, modules among them, in two banks (`RES_ARENA`) |
| 0x420000-0x9FFFFF | 23.5 | the loop (`LOOP_ARENA`) |

`dsp/tools/ddr2_check.py` runs after every link: it reads the sections from engine.map and the arenas from
engine/board_dsp.h, and fails the build unless they are disjoint and fit.

The size of the part is not known (docs/open-questions.md), so the engine measures it at boot
(`ddr2_probe`, engine/hw_main.c) and HELLO reports it. The loop's arena ends with the part; on a small one
the looper is refused. `dsp/renders/ddr2_check.sh` boots on simulated parts of 8, 16 and 32 MiB.

The controller interleaves pages (DDR2ADDRMODE 0): consecutive pages of 128 words are in consecutive
banks. Buffers that are walked together are placed `DDR2_BANK_APART` words apart (include/dsp.h), so each
keeps its row open. The other mode needs the number of rows of the part, which is not known.

## Message timing

A message takes effect at a fixed block after it arrived, not when the main loop gets to it
(docs/dsp-protocol.md §7): at arrival block A + 1 (`K_PARAM`), a new graph at A + 24 (`K_GRAPH`,
16 ms). So the sound does not depend on how long the DSP takes. `dsp/renders/det_check.sh` renders with
the normal image and with one that wastes cycles in every block and message, and compares them bit by bit.

`K_GRAPH` covers the fade-out of the old graph (6 blocks and 2 silent ones) and the set-up of the new
nodes, their modules' loading among it. GRAPH_LIVE reports how many blocks were to spare. The silence
of a change (target 20 ms, checked by `dsp/tools/switch_check.py`) is 12.3 to 14.6 ms with the whole unit
in the simulator, over 31 changes.

A room of 3 s that is sent first plays 0.48 s after its preset is chosen (the whole unit in the
simulator). If that has to be shorter: a response goes over the link as 32-bit floats; as 24-bit
numbers with one scale it would be a quarter less, with an error about 150 dB under the peak, for some
work of the DSP while the words arrive. It is not built, because the limit is 0.5 s.

Notes, pedals, parameters and bypass act on time while a module arrives (`dsp/tools/arrive_check.py`):
at the same block as without it, from the time on the link.

The way from the converter's input to its output takes 116 samples, 2.4 ms
(`dsp/tools/module_check.py`).

## Static bounds

`sharc-wcet` of open-sharc-toolchain proves an upper bound for a function from its machine code. The
bounds are a check that finds loops without an end; they are not the budget, since the bound of a function
that uses DDR2 is several times what it ever takes. `LOOP_MAX(n)` (include/dsp.h) before a loop gives the
analysis the most passes where it cannot find them. A module has the same check in soundc (`-fwcet-safe`).
