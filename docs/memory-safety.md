# Memory safety of the DSP code

## In plain words

Every time the DSP code reads or writes memory, it should touch only memory that belongs to
it: its own variables, a block's state, a delay line, the looper's buffer, a table, the
link's rings. A read or write outside that memory (one word past the end of a delay line, a
message count that makes a loop run too far) can corrupt other data or crash the DSP, and the
symptom often shows up far from the cause.

Three things guard this, and none of them alone is enough: a static check of the engine's code
(this page, "How it works"), fuzzing with damaged input ("Fuzzing"), and the checks that the
engine itself makes before it uses a sound module ("Modules from strangers"). **The code of a
sound module is guarded by none of them.**

A program called **sir-bounds** (in open-sharc-toolchain, `crates/sir-bounds`) checks this
for every read and write in the DSP's C code, without running it. It reads the code the way
our compiler sees it (its middle language, `sir`), works out the range of values every
integer and pointer can have, and for every memory access decides one of three things:

- **PROVEN-IN-BOUNDS**: the access stays inside the object it points to, whatever the
  inputs (messages from the host, parameters, audio), as far as the program can tell: see below.
- **NEEDS-ASSUMPTION**: it stays inside if a stated assumption holds (for example "the block
  runtime passes a process function its own state"). Every assumption is listed below and in
  the accepted lists next to the descriptions.
- **POSSIBLE-OUT-OF-BOUNDS**: the program could not prove it. The report gives the path (which
  entry point, which calls) and the range the pointer can take. Each such report is checked
  by hand: a real one is a bug (fixed by the owner of the code, with a reproducer), a false one
  is a limit of the analysis (improved, or listed as accepted with the reason).

**For now the word of sir-bounds counts for nothing by itself.** By December 2026, 26 ways are known in which it calls an
access proven that leaves its object, each shown by a small program. Thirteen were found on the side of its author and
thirteen by a reader who did not know of those; none was found by both, so there are probably more. It is being rebuilt round a small core that alone may say "proven"; everything else will be open. The numbers on this
page come from the old version.

**What carries the engine instead** is what each of these found or did not find; none of them proves anything:

- **the tests of the loader and of damaged memory** in the simulated DSP (`hostile.rs`, `guard.rs`, `modules.rs`, `nam.rs`,
  `queue.rs` in `dsp/harness/dsp-tests`);
- **the fuzzer** with its kept scripts, under the sanitizers ("Fuzzing");
- **reading by hand** of the places that a message, a file or a sound can reach ("Results", "What the engine reads from the
  memory of sounds").

**Which proven places of the engine rest on a broken rule** was read by hand, by an AI agent, once:

| what the checker gets wrong | where the engine has it | what the reading says |
|---|---|---|
| what a block's method writes into its state is not seen by the code around the call, and the arguments are not compared with the contract | the six calls in `call.c`, reached from `graph.c`, `run.c` and `route.c` | the engine reads no word of a state back. Every call gives `DSP_BLOCK`; a parameter's number is below `n_params`, or its ramp is running, which only such a number starts. Of the blocks with an event of their own, each tests the count of words before it reads them |
| a call through a pointer that has no known target makes the code behind it "unreachable" | `call_idle`: no built-in block has `idle`, so `idle_step`, and what follows it in `graph_idle` and `graph_prep_step`, was never judged | the only index is the node's number, taken modulo `graph_count` or below it; with no node there is no call |
| a value tested in an object written from outside is believed afterwards | the buffers of the converters, of USB and of the link between the DSPs | their words are copied as audio; the one word that is tested, the header of a block, is used for counting only |
| an object written by assembly through a table of addresses keeps its old values | `wl_reloc` in `nam.c` | no C code reads the banks that it changes |
| the write of an assembly function covers only one word when the object's size is unknown | `wl_load` and the three amplifier kernels | no C code reads the weights or the context as an index |
| code behind "was set before the call, is not set now" counts as unreachable | `dispatch` in `hw_main.c` | in bounds |

Chains of calls deeper than 48, pointers that wrap in hardware (`circptr`) and a DMA register chosen by a value that is not
known do not occur in the engine's C code. The other forms (converted results, differences of pointers, arguments of
another type, a word that an interrupt handler changes between a test and its use) were not looked for one by one.

CI runs the check (`dsp/tools/bounds/check.sh`) against the accepted lists
(`dsp/tools/bounds/*.accepted`). Each entry is a function, the kind of access and the
assumption or reason, with a count, and no line numbers, so code that moves does not change
it. CI fails on a new entry, on a count above the listed one, or on an entry dated after
the list's frozen date. It fails as well when an entry no longer matches an access, so that a
stale one cannot hide a new one: `sir-bounds --update-baseline` then lowers the list. The
numbers can only fall.

## What is checked

| target | description | what is analysed |
|---|---|---|
| engine image | `dsp/tools/bounds/engine.bounds` | every C file of the hardware image (`dsp/lib`, `dsp/engine`, `dsp/blocks`, `dsp/nam`, the toolchain's `rt.c`), compiled with the flags of `build.sh`: the module loader, the resource store, the arenas, the graph, the messages and the link, and the functions that modules call. Not the code of modules (A-MODULE) |
| SDK DSP template | `dsp/tools/bounds/sdk-ohl.bounds` | open-helixlt-sdk `templates/dsp` (the OHL host link and the template's main loop), against the interface contract of `ohl.h` |
| sounds kernels | `dsp/tools/bounds/sounds.bounds` | open-sharc-sounds `crates/sound-dsp/c` and the FIR accelerator driver they call, against their headers |

Results (numbers of accesses) are at the end of this page.

## How it works

1. **Whole program.** All C files are compiled with sharc-cc's frontend and middle-end (the
   same optimised `sir` the backend turns into machine code) and merged into one program.
2. **Values.** Every integer is tracked as a small exact set of values or an interval, plus
   simple relations ("i < n", "i <= taps - 1"); every pointer as "object + offset range".
   Loops are iterated until the ranges stop growing (widening: when exact sets get too big,
   bounds jump to the next constant of the code or the next 2^k - 1, so masks such as a delay
   line's `pos & mask` stay exact). Pointers stepped by the compiler's strength reduction
   (`p += 1` next to `i += 1`) are tied back to their counter.
3. **Calls.** A function is analysed separately for each distinct set of argument values (up
   to 12, then merged), so a block length of 32 or a fixed table size flows into the helpers
   it calls.
4. **Memory.** Each object is a region: globals with their initial values, stack slots,
   every allocation site (the arenas' `mem_alloc` with its requested size), the per-class
   block state, the I/O registers and the DDR2 arenas (absolute addresses, checked against
   the owned ranges of the memory map). What is stored in memory is remembered per word for
   the whole run (the join of everything ever stored there), so a pointer or a length loaded
   from a block's state has the values its `init` or `param` stored. Along one path, a word
   tested by a branch keeps the tested range until a store or a call may change it.
5. **Entry points.** `main`, the interrupt handlers (functions installed with
   `sharc_install_isr`), and every block class's methods with the contract the runtime gives
   them (A-BLOCK). Functions no entry reaches are analysed with unknown arguments: their
   accesses state the size they need.
6. **DMA.** For every DMA channel set up through registers (SPI, link ports) and every chain
   of transfer control blocks (converter TDM, USB I2S, SPI rings), the buffer address plus
   (count - 1) x modifier must lie inside the buffer's object (HWR chapters 2-3).
7. **Circular buffers.** A circular-buffer pointer (PGR 6-21) is in bounds when B..B+L lies in
   its object and every step is at most L (the hardware's wrap keeps it in [B, B+L)).

What it does not check: that the compiler's backend lowers `sir` correctly (the toolchain's
own tests do that), that the hardware matches the manuals, and timing or concurrency
properties beyond "an interrupt handler may run between any two instructions".

## Assembly

Hand-written assembly cannot be analysed this way. `sir-bounds --asm` lists every assembly
function with what it addresses (DAG accesses, the symbols it loads into index registers, the
circular buffers it sets up, the I/O registers it writes, its calls) next to its contract:

- **with a C reference** (`asm-ref` lines; A-ASMREF): the kernel's C reference of the same
  operation order (the host build's definition, compared bit for bit with the assembly by the
  simulator tests) is analysed in its place, so the kernel's accesses are those of the
  reference;
- **with an access contract** (`asm` lines; A-ASMC): the words it reads and writes, in terms
  of its arguments; checked at every call;
- **not modelled**: listed in the report as unmodelled calls (each one is a pending contract).

**Machine-level table check.** The NAM kernels are placed by C (`init_nz` triples
{bank, offset, value}) and relocated by the assembly `_wl_reloc` through table data, so no
IR analysis sees which words they write. `dsp/tools/nam_reloc_check.py` (run by `check.sh`)
checks every entry of each image: the patched word inside its arena bank or inside the
kernel symbol (sizes from the assembly's `.space` / `.word` data), the added base an
existing arena or symbol, and every `init_nz` offset inside its bank. The three images (nano,
feather and 4x7-2x3) pass.

The start-up code (`hw_crt0.s`), the interrupt vector and dispatch, and the DMA interrupt
handler (`hw_spi_dma_isr.s`, which only counts) are reviewed by hand; what they write outside
the C program is `volatile` or in the `havoc` list (A-HAVOC).

## Assumptions

Each accepted assumption has an id, the date it was accepted and its text in the
description files (`assume` lines); the accesses that use one are in the `*.accepted` lists.

| id | meaning |
|---|---|
| A-BLOCK | graph.c calls a block class's methods only with the state it allocated for that class, the channel arrays of n_in / n_out buffers of DSP_BLOCK words, n = DSP_BLOCK, parameter indices below n_params, and event words a[0..n-1] (counts per kind from proto.c) |
| A-MODULE | the code of a loaded module is not analysed, nor what the engine does with its class. `module.c` checks that the class, its functions and its parameter table lie inside the module, and the engine goes by a copy of the class that it makes before any code of the module runs. The numbers in the parameter table stay in the module's memory |
| A-CODE | the code arena is analysed as the build host has it, an array of data words; on the board `platform.c` gives the same words of the linker's region |
| A-IMPORT | a module calls the engine's functions with the arguments that `block.h` asks for |
| A-ALLOC | the arenas' allocators return null or a fresh block of at least the requested size inside their arena |
| A-NULL | a pointer read from zero-initialised state is set (by `init`) before the access that uses it |
| A-SIZE | an object reached through an unknown argument has at least the stated size |
| A-HAVOC | every object written by DMA or assembly outside C is `volatile` (the analysis then takes any value) or in the havoc list |
| A-DMA-CP | DMA chain pointers point only at the listed TCB arrays |
| A-ISR | the interrupt handlers are the address-taken functions without arguments and the listed assembly handlers |
| A-ASMREF | an assembly kernel accesses exactly what its C reference accesses |
| A-ASMC | an assembly function accesses only what its contract states |
| A-EXT | a function without definition or contract touches no memory of the program |
| A-OHL / A-SND | callers of the link library (the SDK's, and the engine's copy) and of the sounds kernels pass objects of the sizes in their headers |

## Results

Analyser: open-sharc-toolchain at `dsp/tools/bounds/TOOLCHAIN_PIN`, 2 January 2027.

| target | accesses | proven | with an assumption | possible out of bounds | the check |
|---|---|---|---|---|---|
| engine image | 4626 | 4284 | 97 | 245 | fails: 69 entries are not in the list, one counts more |
| SDK DSP template | 444 | 433 | 2 | 9 | passes |
| sounds kernels' C | 313 | 212 | 90 | 11 | passes |

**The check of the engine fails.** Its list was made for the engine of 24 December 2026, and the engine has changed since.
What is gone was taken from the list: 120 entries with 182 accesses are left of 277 with 486. What is new was not put on it.
An AI agent has read these 70 and found none that leaves its object; that is one reading, and no person has made it.
They are:

- the class of a node, which the checker takes for possibly not set (`call_*`, `graph_*`, `process`, `node_*` and others):
  a node is in the list only with its class. They stood in the list before as pointers of unknown origin;
- the looper, whose functions were split and whose places come from a number with a fraction;
- the parameter tables of the built-in blocks: the checker mixes the table of one block with the length of another;
- what only a module with its own items reaches, and the checker sees no module (`renew_items`, `has_item`, `node_apply`);
- the loader of modules (`table_ok`, `mod_sum`, `relocate`), the tables of the neural amplifier (`find_tables`,
  `sum_tables`), sums of the clock and the tuner, and rows of audio buffers.

**What the last column means.** The analysis could not prove these; an AI agent has read each, no person yet. No access
among them was found that a file or a message can bring out of its object. That is a reading, not a proof: the
reason stands beside each group in `dsp/tools/bounds/*.accepted`, so that it can be checked, and a new access is not
covered by it. Where a file or a message sets an index or a length, a second AI agent has read the entries without knowing
the first one's reasons: those are marked READ TWICE. The second reading found
fault 8 below, behind two reasons that were wrong; their entries were read twice again after the mend. Most have one of
three causes:

- a limit that one function tests and another relies on: the number of nodes, the operands of a message that
  `run_operation` has counted, the frame that `ohl_valid` has passed;
- the image of a module: `module.c` checks its words as they arrive and uses them later, so each access of the loader
  rests on a check made in an earlier call. Here the fuzzer matters most;
- tables made by a tool of ours, which a check of their own covers (`nam_reloc_check.py`).

Every way through the list of nodes asks `graph_count`, which never gives more than the 32 the list holds, although `graph_add`
keeps the count within them. The checker has fewer open places for it, and it contains one accident: a module that writes
over the count no longer makes the engine take what lies behind the list for a node.

**Faults found** by reading, fuzzing and this check in the engine that loads modules, all mended, each with a
regression test. Only the last let a malformed module past the checks:

1. a report of more than 256 words blocked the link for good, and the host stopped with an error (engine and host);
2. a message that never ends made a receiver deaf (the link's library);
3. an event sent outside a block was put down to the node that had run last, even when that node was gone;
4. sizes just below 2^32 wrapped when an arena rounded them up;
5. the end of a second module, sent while the first was still being checked, cost the first its answer;
6. the check went on reading a module whose memory had been freed;
7. the end of one module ended the check of another, and both were refused;
8. a resource of 0 words had the address of the next one, and the check knew its image by the address only. The end of an
   empty module stood for that of the one that was still arriving, whose last words nobody checked: a relocation among them
   wrote to any address. Only a host that sends two resources at the same time gets there; ours sends one after the other,
   so no sound file could do it alone. The check goes by the number of the resource now, and none may be empty.

Reading the new check of the levels found one more accident that the engine made worse. The class of a sound lies in the
sound's own memory, and the engine went on reading it there: the numbers of inputs, outputs and parameters, the size of
the state, the address of the parameter table and the functions. A sound that overran its data could so make the engine
itself read and write behind its lists, or give a second node of the sound too little memory, whose code then wrote over
its neighbour. More was read from such memory: where the FIR accelerator writes what it has computed, from where a buffer
is copied that moves to internal memory, through which address the neural amplifier runs its kernel, the addresses of the
outputs after a sound had run, and the sizes and offsets of a module that waited to be loaded, one changed word of which
let the loader write anywhere. The engine now keeps the first five itself, and sums a module again before it loads it.
The tempo, the events on their way, the tables of the neural amplifier and the state of the looper were found last, by
reading: the engine now keeps the first two itself, and tests the others before it uses them.

## What the engine reads from the memory of sounds

The arenas and the resource store are full of blocks that lie next to each other, and a sound that overruns its memory can
change what lies there. This is what the engine reads from there after a sound may have run.

**This list is not confirmed yet.** It was made by reading: every C file of the engine, against the linker's map. A
list of every such access from the checker is still missing. Open by name: the memory beside what sounds are given
(second table), and what the FIR accelerator still writes after it has been stopped (not known until it is measured on the unit;
the engine lets a run end, but waits no longer than about a block, and the longest run that sounds can ask for takes
more).

| what | made of it | why this is safe, or not |
|---|---|---|
| parameter table: limits, default (`graph.c`) | number | goes to the sound, perhaps as NaN; an item's number is tested before it is used |
| parameter table: flags (`graph.c`) | choice of a branch | every index is the engine's own in each branch |
| channel of the FIR accelerator (`acc.c`, `acc_add`) | addresses, lengths | copied, then checked: coefficients, input and output lie in the block arena; block length, steps and window are the engine's. The arena holds other sounds too, so a channel can still write into one of those |
| a buffer that moves (`mem.c`, `mem_promote`) | content only | the length and where it is copied from and to are the engine's; the new address is stored where the sound said when it asked for the buffer |
| events and meters (`route.c`) | numbers | the count is limited, the words are copied; who receives them is the engine's choice |
| audio buffers (`run.c`, `level.c`) | numbers | the engine works out where an output goes from its own numbers each time. The sound gets a list of these addresses and can change the list, but the engine does not read it back. soundc refuses a sound that writes there, through a cast too; a file from elsewhere may do it |
| the engine's own lists of nodes, meters and buffers to clear (`run.c`, `graph.c`, `route.c`, `engine.c`) | buffer numbers, counts | no sound is given an address in them, but a wrong one reaches them. A buffer's number is limited where it becomes an address (`buf_at`), a count before the loop. A wrong number inside the limit plays or meters another buffer. The class, the state and the functions of a node are used as they are |
| a model in the resource store (`nam.c`, `read_item`) | offsets, lengths | each is tested against the item's length when it is read, and no sound runs in between |
| a module in the resource store, before it is loaded (`module.c`, `mod_load`) | sizes, offsets, import numbers | it is loaded only if the sum of all its words is still the one that the engine kept when it had checked them. The sum finds every change of one word and the same value written over many; it does not stop anybody who chooses the words so that it stays the same. A node is added only while a graph is built, and then no sound runs between the sum and the loading |
| a module that is still arriving (`module.c`, `mod_check_step`) | sizes, offsets | the engine goes by its own copy of the header, and by the words of the class only to compare them; what changes later is found by the sum |
| the queue of messages (`msgq.c`) | lengths, block numbers, order | a check word covers them; when it is wrong, the lane is emptied and counted (LOAD word 5), and the DSP goes on with what comes next. The words of the message itself are not covered: they are judged like any message from the host |
| the ring of reports (`proto.c`) | lengths | every index is taken modulo the ring, and a report is at most as long as the place for it. A length that makes no sense empties the ring and is counted (LOAD word 5); a report with a changed content goes out as it is |
| the tempo (`transport.c`, `seq.c`, `blocks/metronome.c`) | count, index, numbers | the engine, its metronome and the drums go by their own (`g_clock`). Sounds get a copy (`g_tp`), made anew before and after every block; what a sound writes there reaches at most other sounds, until the next copy |
| events between sounds (`route.c`) | sender's place, count | every sound gets a copy of the event's words, on the stack. The list itself, with the senders, is not given to any |
| the state of the tuner (`blocks/tuner.c`) | indices, counts | brought inside before use. Wrong samples or lags give a wrong pitch for a moment; a NaN in its filters stays until the node is reset, and there is no pitch until then |
| the states of mixer and metronome (`blocks/`) | numbers | nothing else is in them |
| the state of the guard (`blocks/guard.c`) | numbers, counts | it lies apart from the states of sounds, and whatever a word of it holds, nothing passes the ceiling (tests in `guard.rs`); at worst it stays silent |
| the tables of the neural amplifier (`nam.c`: descriptors of the layers, context) | addresses, lengths | their sum is formed after the kernel ran, and compared before it runs again. The sum finds every change of one word; two changes can cancel each other, and two words that are exchanged leave it as it was. A word that changes while the kernel runs is not found, as the kernel moves its own places to write on there and the sum is formed anew behind it: no sound runs in that time, only an interrupt or a transfer could write. After a change that is found the model is gone: the input goes through, and it is counted (LOAD word 5), until a model is loaded again. The histories themselves are numbers |
| the state of the looper (`blocks/looper.c`) | indices, counts | tested before every block and command: what forms an address must lie in the loop. If not, the loop is given up and counted (LOAD word 5). The addresses of the buffers are not in the state. A loudness that is not a number stays until the host sets it again |
| the loop arena | numbers | the looper's samples |
| the code arena | instructions | the engine calls into it; when it loads a module it reads there only what it has just copied |

A sound that goes past the end of what it was given reaches first what the linker has put there. Most often that is
another sound's memory. At the ends it is the engine's own, and there **nothing is tested**, except the queue of messages:

| given to a sound | in front of it | behind it |
|---|---|---|
| internal arena (states) | the channels of the FIR accelerator and their count | the tables of the arenas: where each begins, its size, how much is used, the buffers that will move. With a wrong one the engine gives out memory that is not free, and clears it |
| external arena (delay lines) | nothing | the tables of the neural amplifier's images, its weights, then the queue of messages |
| resource store | the queue of messages | the looper's samples |
| audio buffers of the graph | counters of the engine | the state of the host link, with lengths by which it copies |
| audio buffers of a sound that is mixed or bypassed | the list of events | the drum patterns, with counts and a divisor |

What is still free in an arena lies between its last block and that end. An overrun by a few words reaches the tables behind
the internal arena only when the arena is full, and the host link only from the last of the 192 audio buffers.

`fir_f_run`, `mem_copy` and the other functions that a module calls are not in the list: they do what the sound asks for at
that moment, which it could do itself. Return addresses and saved registers on the stack are not either: the marks at the
end of the stack show only that a sound has gone past its part.

All of this helps against errors only: a module with bad intent can write anywhere without it.

## Fuzzing

What the static check assumes or cannot prove is attacked with changed inputs as well.

**The engine** (`scripts/engine-fuzz.sh [SECONDS [SEED]]`, `dsp/harness/fuzz/`). The C code of the loader, resource
store, graph, message queue and host link, built for the computer with AddressSanitizer and UndefinedBehaviorSanitizer. A
script is up to 64 actions: valid modules and models of the neural amplifier, changes of any word in them (a module's
size and checksum are repaired, so that it gets past the first checks), pieces that are lost, repeated or changed, messages of any operation, nodes, steps of the
check and audio blocks between them, and raw link frames. Up to three loads arrive among each other, in either bank or under
the same number: whole, empty, cut short or too large, with steps left out, and with a checksum that is right only
until the last words come. Nodes are added again and again, and modules as large as the format allows, until their memory is full. Scripts that reach new code are kept and changed further. Besides the
sanitizers it checks that a module which was taken has come whole, that a loaded class
points into its module, that a module changes no code but its own, that every report can be sent, and that every
RES_END is answered. Scripts that found a fault stay in `regressions/` and run with every push.

It is built twice. With `heap.c` every allocation is a block of its own, so that one word too far is seen. With `bump.c` the
arenas are those of `engine/mem.c`, where blocks lie next to each other and addresses come again: fault 8 needs that, and
the fuzzer had missed it because it had only the first kind, and because no change of a script made loads overlap.

The fuzzer is tested too: `scripts/engine-fuzz-selftest.sh` puts fault 8 back into a copy of the engine, and the fuzzer must
find it by itself, without the kept script, within 12 000 scripts from each of three seeds. A find counts only when it is
one that this fault can cause and its script passes on the engine as it is: once the fuzzer itself had been wrong. The
engine as it is must also refuse modules for want of room for their code, for their data and for the state of a node; each run
prints how often that was so.

What stands in for code of the engine: `heap.c` for `mem.c` in one of the two builds; `machine.c` for `platform.c` (code
memory, import table, copying) and for the code of modules; `script.c` for the main loop of `hw_main.c`. The converter, link and SPI
drivers, the assembly and the amplifier's kernels are not in it.

Two things it cannot show. A `uint32_t` has the size 4 here and 1 on the SHARC, so sizes wrap at other values: that is
tested in the simulator (`dsp-tests`, `hostile.rs`). And the code of a module is not run: stubs stand for it.

**The two readers.** The loader and soundpack's reader must agree about every image. `hostile.rs` gives both the same
20 000 damaged images with right checksums.

**The reader on the computer.** `fuzz/fuzz_targets/module.rs` in open-sharc-sounds changes a good `.ohx` file behind
its checksums. The reader must not panic, and what it takes must relocate inside the module and read back the same.

**Reports of a hostile DSP.** `fuzz/fuzz_targets/reports.rs` gives the host's application any reports in any order: wrong
lengths, kinds and node numbers, floods, silence, values that are not numbers, a DSP that takes data and does not answer, a DSP
that stops. The player changes presets and pages meanwhile, and an editor is connected. It must not panic, keep messages
without limit, write anything but the settings, or pass damaged values on over USB or MIDI. In the end both DSPs start again,
and the player's preset must play. The link below it has a target of its own (`ohl_stream` in open-helixlt-sdk): any
valid frames, after which a message must arrive or the stream must be reported as broken.

## Modules from strangers

A sound module (`.ohx`) is machine code for the DSP. The DSP has no memory protection: every
instruction can write every address. So the loader protects the unit from a **damaged or malformed file**, not from
a **hostile module**.

**What the checks stop.** Before any word of a module is used, the engine (`engine/module.c`) checks the magic, abi,
checksum, every size and their sum, every relocation (type, order, offset, target), every import id, and that the
functions and the parameter table of the class lie inside the module. A file that is cut off, changed or
built wrongly is refused with a status, and the engine goes on. The checksum stops accidents only: anybody can
compute the right one.

**What nothing stops.** A module that passes is run. Its code can then:

- write over the engine, other modules, the audio buffers and the I/O registers, by an address it computes;
- give out noise at full level;
- never return. The engine's watch acts between blocks, so it bypasses a module that is slow, not one that hangs;
- send the host any report, since it can write the link's memory. The host is built for that ("Fuzzing"): it must go on
  working and must not write a file because of a report;
- behave well for an hour first. No test run shows that a module is safe.

A programming error in an honest module can do the same by accident.

**What limits the damage.** After each call into a module the engine looks at four marks at the end of the stack, and
stops when one is damaged. The host starts a DSP again that stops, breaks the message stream of the link, or sends no
report for 0.6 s. A DSP is also started again when a sound that has run on it may no longer play (deleted, held back or
no longer allowed; REQ-FW-410), since the sound may have changed the engine. When it runs again the DSP names the sound it was in, and the host holds that one back; without a name, it
is the one that was added last. After the third stop within a minute without a suspect the unit goes on without sounds,
until the player turns them on. None of this holds against an attacker: a module can repair the marks and name another
sound, which is held back in its place. A DSP that still answers but whose memory is damaged is not noticed.

**What a file can do to the host.** It says names, titles, controls and ready-made settings, and the host keeps them in
memory. All of that has limits (REQ-FW-411), so that no collection of files stops the unit; and a safe start reads no
file at all (REQ-FW-412).

**What a check by the compiler is worth.** soundc builds a module only when sir-bounds finds that each of its memory
accesses stays inside its own memory, for any input, value and event (REQ-SND-074 in open-sharc-sounds; an array
overrun inside the module's own memory counts too). That finds errors of an honest author, not all of them: sir-bounds is
wrong in known ways ("In plain words"). It says something only about a
file that *this* soundc has built, on a computer one trusts. The file carries no proof: a stranger can use another
compiler, change the image afterwards, and compute the checksum again. So the unit asks the user before it uses a new sound, and says what a sound can do (REQ-FW-414, REQ-FW-415). That guards against
files, not against a computer that somebody else has taken over: a program on it can speak our protocol and allow a sound. A signature says who made a file, not that it is
safe. For a file from outside, the check is worth nothing unless it is repeated on one's own computer, from the source.

**What more would be possible** (proposals; none is built, the costs are rough):

| protection | stops | does not stop | cost |
|---|---|---|---|
| Build it again: the studio compiles the source in the file (`SRCF`) itself, with the memory check, and sends its own image | what the check finds; a changed image | modules without source; what the check cannot prove | small to medium: the compiler is in the studio already, the check is in soundc; needs a rule for files without source. Nothing on the unit |
| Read the machine code on the computer before it is sent: refuse writes to system registers and fixed addresses outside the module, and jumps out of it | many errors and simple attacks | addresses computed at run time, which is most of them | medium: the toolchain has a disassembler; the rules and their tests are new. Nothing on the unit |
| Guard words between the memory blocks and a checksum of the engine's code, checked a little in every block; a DSP that fails is started again | nothing, but damage is noticed | damage before the check, a module that repairs the guards | small to medium; some cycles in every block |
| Every write of a module goes through a masked address, and a checker on the host refuses code that does not | all writes outside | wrong sound, code that hangs | large: compiler, checker and all kernels; extra cycles for most writes |

The first gives the most for its price. Until one of them exists, the honest advice is: **load modules only from people you
trust, as you would a program for your computer.**
