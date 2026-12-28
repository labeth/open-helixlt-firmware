# Host firmware: tests

Nothing is loaded onto a unit (ADR-FW-SIMULATOR-ONLY). Two levels:

## 1. Unit tests (PC, seconds)

`cd host && cargo test` runs every crate's tests. Those of `ohfw-app` drive the whole application
without its hardware (`bench::Unit`: the application, a library in memory with the sample modules, and
DSPs that take every message): pages and footswitch modes, presets and snapshots, loading and loading
ahead, placement and graphs, trouble with a DSP, the library and its checks (also damaged files cut at
every length), uploads, and every editor message with its errors. The other crates have tests for
drawing, USB descriptors and enumeration, mass storage, frames, the slot store (torn writes), the claim of
the drive region (power cut at every write), FAT32. Tests carry `TRLC-LINKS` to the requirements in
`model/`.

`cargo run -p ohfw-xtask -- rig PRESET SCRIPT MODULE...` plays a stored preset with the unit's
own code: every footswitch of the slots twice, then the pedal. It prints what is on and the load of both DSPs
after each step, writes the messages to the DSPs as a script for `dsp-render`, and fails when something of the
preset does not play.

`cargo run -p ohfw-xtask -- preview` draws every UI page on the PC into
`host/target/ohfw/preview/*.png` (the same drawing code as the unit). `OHFW_OUT` sets another directory
than `host/target/ohfw`. The test `every_page_looks_as_it_was_last_looked_at` compares a checksum of each
of these pictures with `ohfw-app/src/app/tests/pictures.txt`: after a wanted change look at the pictures,
then put the lines it prints into that file.

Three tables and a set of tests in `ohfw-app/src/app/tests/` say what the player is promised. They are
written by hand and are the first to change when a page changes:

| file | a line says | its test |
|---|---|---|
| `promises.json` | what a control does on a screen: preset, stored settings, place of the player, messages to the DSPs | `promises.rs` sends the panel's raw number of every switch and encoder on every screen, and pushes and turns each line of a list; a control without a line fails, and so does a line without use |
| `words.txt` | the texts and signs of a page in each state, with what their colour and ground say | `words.rs` reads them from the shapes that are drawn; a text that is not in the table fails |
| `pitch.rs` | what the tuner shows of silence, noise, hum, a stroke of each string and one that fades | readings of `dsp/blocks/tuner.c` for calculated signals |
| `shapes.rs` | places and sizes: the tuner's mark, faders, meters, the steps of the drums | itself |

## 2. Simulator scenarios

```sh
cd host
export HELIXLT_SIM=/path/to/helixlt-sim          # else built from ../../open-helixlt-sim
cargo run -p ohfw-xtask -- simtest [NAME…] [--dsp ENGINE.ldr] [--complete] [--without panel|dsp|sounds]
```

A scenario says with `#! needs` what not every computer has. When that is missing it is skipped, and the last
line of the run counts the skipped ones. With `--complete` a skipped scenario is an error; `--without`
leaves out on purpose what needs that thing. A run in which no scenario ran fails, as does a scenario
that expects nothing, and an expectation whose log or recording is missing or empty.

The stand-in for the panel's program (`host/fw/panel-stand-in`) is ours, written from our own reading of the
specification of the link (spec 06), as is the host's side. So it shows that both sides fit together. It
cannot show that the panel of a unit behaves like this. It is for the simulator only: it has a file of its own,
which only the simulator's option `--panel` gets, and the build refuses a host image or a package that contains
its mark. On a unit the panel keeps the program it has.

Each run builds both images (M0 embedded in the M4 image), the simulator package (records
0/1 our host image, 2 the DSP engine or a placeholder, 3 the panel firmware read from the
owner's update package at build time, only when `OHFW_VENDOR_HXF` names it — never stored in the repository; without it an
idle program,
4–15 hxpkg placeholders; the package is checked to fail hxpkg's device lint, so it can never
be written to a unit), and the eMMC fixture: `helixlt-sim mkemmc` of that package with the
USB-drive region claimed by the firmware's own claim code (`ohfw_store::drive::claim`) and the sample
library on the drive, or the `.ohx`, `.ohi` and `.ohm` files in `OHFW_SOUNDS`. The user has allowed these
sounds (REQ-FW-414). The sample modules have no real
code: with `--dsp`, give real ones. The
first-start claim in the simulator itself reads 258 MiB and takes about 20 minutes of wall
time; `run --fresh` does that.

Every scenario also compares the pins that each chip drives, from the first moment on, with `host/pins.txt` and the
lists in `dsp/board/`. It fails when a chip drives another pin, or when a chip that runs was not compared: the DSPs
count unless the scenario says `--no-dsp`, the panel only with its firmware. The pins of the idle program that stands
in for that firmware are not compared.

Scenario files `host/tests/sim/NAME.txt` are simulator input scripts (`board::script`) plus
directives:

```text
#! time 4s                       simulated time
#! args --no-dsp                 extra helixlt-sim arguments
#! expect console "text"         the console log contains the text (!console: must not)
#! expect led 0 off @1.5s        LED ring 0 dark (on: lit) at that time (--leds-out log)
#! expect midi-out f8            MIDI DIN out carried this byte (--midi-out log)
#! expect pixel NAME x y RRGGBB  screenshot NAME has this colour at (x, y), ±16 per channel
#! expect file NAME HEX          a `usb bulk-in` output starts with these bytes
#! expect text NAME "text"       a `usb enumerate` report contains the text
#! expect wav NAME 0.01          a recorded output (--audio-out) has at least this RMS
#! expect wav-most NAME CH A B MAX  at most this RMS between A and B seconds
#! expect wav-rise NAME CH A B MS  a sound that begins between A and B takes MS or more from 1 % to half its peak;
                                 A `start`: from the start of the recording
#! expect wav-gap NAME CH A B MS  no silence longer than MS between A and B seconds
#! expect wav-same NAME CH A B C D  as loud from A to B as from C to D seconds, within 6 dB
#! expect passes A B US          no pass of the main loop longer than US in the status lines between A and B
                                 seconds; each stands for the half second before it
#! expect wav-from NAME CH A MS   quiet just before A seconds, sound within MS after it
#! expect wav-to NAME CH A MS   sound just before A seconds, quiet from MS after it; also when the DSP
                                 transmits no more
#! panel KIND                    the panel's processor runs our stand-in: good, late, silent, garbage, restart
#! needs panel                   only with the panel firmware; also `dsp` (an engine with --dsp), `dsp NAME`
                                 (one that misbehaves), `sounds` (OHFW_SOUNDS)
#! drive-left KB                 all of the USB drive is taken but KB, which are at its end
#! guessed-pins CHIP PIN...      drives these pins of dsp/board/pins-guess.txt, and no others of them
#! stays-off CHIP...             this DSP does not start: it drives no pin until the end
#! save-emmc, #! emmc-from NAME   keep the eMMC image, or start from that of another scenario
```

The line `TIME editor REQUEST OUT` sends a request of the editor protocol over USB and keeps the answer
in `OUT`: `hello`, `library`, `space`, `presets`, `drive`, `live NAMES`, `put SLOT NAMES`, `upload NAME N`,
`allow NAME AGAIN`, `delete NAME`. NAMES are modules
of the fixture by the end of their name, separated by commas; `MODULE=ITEM` gives a module the impulse response
or model with that title, and `MODULE@12` turns the part of the module up by 12 dB. `upload NAME N` sends the module as the
Nth upload since the start: `NAME.ohx` from the folder `upload` in `OHFW_SOUNDS`, which is not on the drive of
the fixture, or else a sample module, signed.
An uploaded sound plays after `allow NAME 0`, as when the player has said yes in Sound Studio.
`begin NAME` only sends the first request of an upload, and `rest NAME N` with the same OUT does the rest, so
that a scenario can play in between.
The unit also sends messages by itself (0x8010, the library has changed). One that comes before the answer goes
into `OUT-events`, and the reading goes on; a missing answer stays an error. To wait for such a message, a scenario
reads it with `usb bulk-in 0x85 20480 FILE`.

The lines `TIME drive write LBA BYTES OUT` and `TIME drive read LBA BYTES OUT` carry out one command of the USB
drive, as a computer does for a file of BYTES bytes. What was sent or read is in `OUT` and the status in `OUT.csw`;
`#! expect same A B` compares two such files. `drive cut LBA BYTES OUT N` announces BYTES and sends N of them,
`drive release out` clears the halt after an error of a write, `drive release in OUT` that of a read and fetches the
status, and `drive reset` resets the drive.

`tests/sim/sounds` has sounds for scenarios: `hang.c` stops its DSP on purpose, after a time, `loud.c`
becomes louder until its DSP bypasses it, `swell.c` and `thump.c` are too loud only together, `tame.c`
changes nothing, `ping.c` plays from a note's begin to its end, `big.c` has a large image, and `late.c` is the same under another name for the folder
`upload`. Build them with `soundc build FILE
--experimental`; `middle` and `tight` of `switch` and `load-times` are `library/drive` of the sounds
repository. For `load-items` and `full-responses`, `responses.py` writes the impulse responses; convert each
with `soundconv ir NAME.wav --name NAME --title NAME --no-tail-trim --max-samples 144000 --licence
GPL-3.0-or-later`. NanoA, NanoB and FeatherA are `light-amp-nano`, `bass-amp-nano` and `bass-amp-feather` of
`crates/sound-bench/models` there, converted with `soundconv model` and these titles.

The line `TIME update pull N OUT` sends the first N requests of a session with the update service (1 opens the
stream, 10 ends the session), does not read the last answer, pulls the cable and plugs it in again;
`TIME update whole OUT` is the session to its end. It writes one small record of the simulated unit.
`TIME update host FILE OUT` writes the host image FILE to both of its records.

`cargo run -p ohfw-xtask -- starts [NAME…]` makes scenarios of its own, 55 in all: a start that hangs with and without
interrupts, or stops with a panic, after each of its steps; every combination of what a reset may clear; several contents
of the backup registers; update mode that hangs too; a whole image
written over a broken one, and one that knows nothing of our watchdog (`failed-starts.md`).
Each is red when the loader refuses a copy (`loader: ` in the simulator's output); `start-no-copy`, an update that
leaves none to start, expects just that.
Each goes twice around where there is a way in. With NAME only those whose names contain it.

Generated inputs: `JACK=tone:HZ`, `JACK=pluck[:SEMITONES]`, `JACK=strings` (hum and two strokes, for the tuner), `JACK=tdm8:SLOT:SPEC` (an 8-slot
TDM file for `--dai-in dspN:PIN=…`). `#! expect wav FILE MIN CH` checks one channel. `OHFW_OUT=DIR` gives a run its
own output directory (package, fixture, logs), so runs can go in parallel.

Screenshots named in the script land in `host/target/ohfw/sim/NAME-FILE.png`; the report is
`host/target/ohfw/sim/report.txt`. The console lines starting with `ohfw:` are a stable log
for these checks (inputs, presets, LEDs, MIDI, DSP, storage, USB).

| scenario | covers |
|---|---|
| `smoke` | fixture boot, store, library, a preset over the editor protocol, a footswitch, home |
| `panel` | (with the panel firmware, which is in no repository) panel READY, knob, joystick, LED rings. **Never run so far:** it runs in no complete run and proves nothing there |
| `panel-stand-in` | our stand-in for the panel's program: it is ready, a knob and the joystick reach the application, the lights of the footswitches come on |
| `panel-stand-in-late` | the panel is ready after two seconds only: the unit works until then, and has knobs and lights afterwards |
| `panel-stand-in-silent` | the panel never says anything: the status lines report it, presets and footswitches work |
| `panel-stand-in-garbage` | messages that mean nothing, one too long, an empty one, bytes without permission: knobs and lights go on |
| `panel-stand-in-restart` | the panel starts again by itself, twice: lights and knobs come back |
| `tour` | MIDI program change on the control channel, notes, FS12 hold → tuner, sequencer step on a footswitch, play, MIDI clock out and Start |
| `usb` | enumeration with our descriptors, USB MIDI in, OHEP HELLO, PRESET_LIST and DRIVE_MODE, mass storage READ CAPACITY and READ of the FAT32 boot sector, eject, back to normal USB |
| `upload` | a signed module over the editor protocol: UPLOAD_BEGIN, DATA, END, the check, the file on the drive, LIBRARY_LIST, library page |
| `safe-start` | footswitch 1 held at power-on: the library is read, but no sound of it is used |
| `dsp-boot` | (with `--dsp`) both DSPs booted from record 2, HELLO from both, first graph; one block of the image is left out and asked for again |
| `dsp-tuner` | (with `--dsp`) hum all the time, four bright strings one after the other: the tuner names each of them in its octave and no other note |
| `dsp-long-message`, `dsp-no-reports` | (with `--dsp`, an engine from `dsp/harness/misbehave/build.sh`) DSPs that announce a message that never arrives, or that fall silent: both start again and the preset plays |
| `load-times`, `load-items` | (with `--dsp` and `OHFW_SOUNDS`) the same for modules of all sizes on one and both DSPs, and for models and impulse responses of up to 3 s, cold and loaded ahead |
| `full-responses` | (with `--dsp` and `OHFW_SOUNDS`) the fullest preset with impulse responses that the unit lets through is never late, and one response too many is refused with the reason |
| `dsp-stop` | (with `--dsp` and `OHFW_SOUNDS`) a sound that the player adds stops DSP 1: started again, the preset back without it, silence, the length of a pass meanwhile; footswitches pressed while the DSPs start at power-on |
| `dsp-stop-stored` | the same for a sound of a stored preset on DSP 2: held back after the first stop, because the DSP says in which sound it stopped |
| `dsp-never-live` | (with `--dsp`, the engine `never-live` of `dsp/harness/misbehave/build.sh`) DSP 1 never says that a new graph plays: it is started again after three seconds, and the preset plays |
| `dsp-refuse-once`, `dsp-refuse-always` | (with `--dsp`, the engines of these names) DSP 1 refuses the end of a graph: the unit sends it once more; when it is refused again it starts the DSP again |
| `dsp-refuse-sounds`, `dsp-refuse-all` | (with `--dsp`, the engines of these names, and `OHFW_SOUNDS`) DSP 1 refuses in every start the graphs with a sound of the library, or all: three restarts, then the preset plays without its sounds and is named; or the unit gives up and says so until the player chooses a preset |
| `first-start` | (with `--dsp`) the volume of a unit that was never set: silent at first, then slowly up to its value; then full level in the menu |
| `host-panic`, `host-fault` | (with `--dsp`; hooks of the simulator build) the host panics, or its processor faults, while a tone plays: the output is silent 20 ms later |
| `dsp-half-start` | (with `--dsp`; a hook of the simulator build) DSP 2 does not start while DSP 1 did: silence, a message, and the main loop goes on |
| `no-dsps` | the DSPs never get ready: three attempts take longer than the time of the watchdog, which does not reset the unit; it says that there is no audio, and a preset change works |
| `emmc-silent` | one block that the eMMC leaves out is asked for again and nobody notices it; then the eMMC is busy for 3 s after a write: one wait of about 1.1 s, a preset change meanwhile, and later a save that works |
| `emmc-silent-start` | the first block of the store is left out at the start (image of `cut-save`): the unit starts with its presets |
| `emmc-dead-start` | no block of the store ever comes: the unit starts without a store and says so, long before the time of the watchdog |
| `dsp-loud`, `dsp-loud-second` | (with `--dsp` and `OHFW_SOUNDS`) a sound that becomes louder and louder, on DSP 1 and on DSP 2: the DSP bypasses it, the unit opens the guard, and the guitar is at its level again |
| `dsp-growth` | (with `--dsp` and `OHFW_SOUNDS`) a loud sound becomes louder by 1.5 dB a second: the guard holds the output, the unit bypasses the sound after about 18 s, and the guitar is as loud as before |
| `dsp-shut` | (with `--dsp` and `OHFW_SOUNDS`) two instruments that together are out of control, though each is below the level for a bypass: the guard shuts, the unit bypasses one and opens the guard |
| `dsp-link` | (with `--dsp`, the engine `lost-link` of `dsp/harness/misbehave/build.sh`) DSP 2 does not get the blocks of DSP 1 after two starts: the unit sees it and starts it again until the guitar is heard |
| `switch` | (with `--dsp` and `OHFW_SOUNDS`) a tone plays while MIDI program changes switch between presets of real modules: time to load, and how long the sound is away |
| `metronome` | (with `--dsp`) the sequencer runs without drums and with the metronome off: nothing is heard |
| `midi-flood` | DIN MIDI at full line rate for ~3 s (notes, controllers, clock, long SysEx): no ring overrun, footswitch still handled |
| `cut-save`, `cut-save-reboot` | power cut 2 blocks into a preset save (`emmc cut-after-writes`, image saved with `#! save-emmc`); the reboot (`#! emmc-from cut-save`) opens the store with the old preset intact |
| `restore-cut`, `restore-cut-reboot` | power cut 280 writes into putting the backup back; the reboot opens the store as it was before, and the backup can still be put back |
| `dsp-backup` | (with `--dsp` and `OHFW_SOUNDS`) a backup is written and put back while a note rings, on a drive with 2 MB left: no gap, no pass above 10 ms |
| `dsp-cut`, `dsp-cut-reboot` | (with `--dsp` and `OHFW_SOUNDS`) the same with both DSPs running: the tone sounds until the cut, and after the reboot through the preset as it was before |
| `dsp-upload` | (with `--dsp` and `OHFW_SOUNDS`) a sound of 64 KB is uploaded while a tone plays: no gap, no late block, no long pass of the main loop, and the sound plays afterwards |
| `dsp-full-drive` | (with `--dsp` and `OHFW_SOUNDS`) an upload begins on a drive with 2 MB left, all at its end: notes sound within 20 ms, a footswitch turns the sound off within 40 ms, its fade of 10 ms included, no pass above 2 ms, and the sound arrives; then the same while it is deleted |
| `strangers` | (with `--dsp` and `OHFW_SOUNDS`) three sounds come over USB, the same as in the test of Sound Studio with this application: the library's noise gate and one that the player has said yes to play; one that came without a yes waits, says so on the page of the preset and in the library, and plays after the yes |
| `dsp-pause` | (with `--dsp` and `OHFW_SOUNDS`) the main loop stands still for 104, 240 and 1000 ms while a note rings: the note goes on, no DSP is started again |
| `claim-cut`, `claim-cut-reboot` | power cut 300 blocks into the first-start drive-region claim (`--fresh --emmc-cut-after-writes 300@1s`); the reboot completes the claim (or reformats the torn volume) and runs normally |
| `drive-sizes`, `drive-errors`, `drive-short` | the computer writes and reads the drive: files of 1 byte to 1 MiB in one command each; card errors that pass and that last, in the middle and in the last block, and a reset of the drive; a command whose data ends early |
| `midi-replug` | MIDI to the computer goes on after the cable was pulled while nobody read it |
| `emmc-errors` | data CRC errors on every eMMC block write during a save: "Save failed" shown; after the fault clears the next save succeeds (HAL aborts with CMD12/CMD13, firmware retries once) |
| `usb-unplug` | cable pulled and re-plugged in normal and in drive (MSC) mode; leaving drive mode on the unit rechecks the volume as after an eject |
| `update-entry`, `update-idle` | update mode by footswitches 6 and 12; the update service with a computer that is silent for longer than the watchdog's time |
| `update-pull`, `update-pull-end` | update mode: the cable pulled after each of the ten requests of a session, before its answer is read: the next session starts afresh, and a unit that was asked to reset does |
| `usb-dsp` | (USB audio is off on a unit; a hook of the simulator build turns it on; with `--dsp`, an engine with USB audio, `--i2s0-pins 5,6`) a 440 Hz tone on USB playback 1 in 50 ms chunks → M0 bridge → I2S0 → DSP 1 → link → DSP 2 bus → main L; checks the output frequency (`wav-hz`), level to the end (`wav-tail`) and that capture was written. The pins are our own choice on both sides, so it does not show how a unit is wired |
| `usb-record` | (as `usb-dsp`) a 330 Hz tone at the guitar input is captured on USB record channel 1, and nothing on channels 2, 3 and 8 |
| `usb-audio` | UAC2 alternate settings and iso streams (capture at 6 frames per microframe) |

A new unit is quiet (`host-ui.md`). A scenario that checks how loud something is therefore begins with a hook
of the simulator build, `midi bf 74 01`: full level at the outputs, volume 0 dB.

Every scenario that needs `dsp` records both lines of DSP 2 to the converters and fails, without a line of its own,
when a sample is above the ceiling or a slot carries sound where none belongs: only XLR and main (slots 4 to 7 of
P18) may, the headphones and S/PDIF (P20) must be silent. The report gives the largest sample of each slot.
`cargo run -p ohfw-xtask -- outputs FILE...` checks recordings of P18 that are there already.

Audio checks: `wav` (RMS), `wav-live` (not one replayed block), `noclip` (≤ 0.1 % at full scale),
`wav-window` (sound between two times of the run), `wav-gap`, `wav-same` (a preset
sounds the same each time), `wav-tail` (sound in the last second), `wav-hz`
(frequency ±5 %). A file that ends with `.bin` is a stream captured from USB: 8 channels of 32 bits.

Speed: about 0.14× real time with the Arm cores only (`--no-dsp`), much slower with the DSP
models running.

## 2a. UX mode: the UI in real time in a web page (not cycle-exact)

For trying the user experience, not for evidence: `host/tools/ohfw-ux` runs our host application
(`ohfw-app`, the code the M4 runs) in real time behind the simulator's web page (open-helixlt-sim
`crates/webui`). The page draws the front panel with every input, shows the LCD and LED rings, and has
Web MIDI. There is no sound: sound modules are machine code of the DSPs. Sound Studio plays them in the
browser from their source.

```sh
cd host/tools/ohfw-ux && cargo run --release -- [--web ADDR] [--state DIR] [--sounds DIR]
```

`--state` keeps presets and settings in a directory; `--sounds` takes the library from a directory of
`.ohx`, `.ohi` and `.ohm` files, else it holds the sample modules. Not there: the M0 (USB), the panel's
processor, eMMC and drive, the DSPs. It is its own Cargo workspace because it builds against the
simulator's `webui`.

## 3. Robustness (unit tests)

Power cut at every write of the drive-region claim (sweep; the claim resumes or reformats);
power cut during a preset save (the previous preset stays valid); storage write errors ("Save
failed", the unit keeps running); MIDI garbage (200 000 random bytes) and floods (bounded
output, still responsive); unterminated SysEx; torn slot writes. The scenarios above add power cuts, eMMC write
errors and a pulled USB cable to the real images.

## 4. Not covered yet

Pedals and EXT AMP are in no scenario. The scenarios with both DSPs running play stored presets, store new ones,
change them by MIDI and footswitch, take a sound over USB, lose the power while a preset is stored, and use
MIDI and audio over USB. These run without the DSPs only:

- storage: a fault of the eMMC while a preset is stored, and the claim of the drive region;
- USB: drive mode, and the cable pulled and plugged in again;
- the front panel's own processor (`panel`), which also needs a firmware that is in no repository.

Update mode starts no DSP, so its scenarios lack nothing. Nothing has run on a unit (ADR-FW-SIMULATOR-ONLY);
`first-trials.md` lists what only a unit can show.
