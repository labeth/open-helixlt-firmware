# First trials on a unit

What the simulator cannot show, in the order in which it can go wrong. Nothing here has been done yet.
Running on a unit is the owner's decision (ADR-FW-SIMULATOR-ONLY): this is the list for that day. A
line is done when its result stands beside it, with the firmware's commit. Loading and update come
before everything here and have their own rules (`publication-blockers.md`).

## 0. Before our host image is ever installed

**Our image is not installed on any unit until two things are known: which of the two host copies the loader starts,
also when one of them is damaged, and that the way back to the maker's firmware works, shown on that unit.** An update
writes both copies before the new image has started once. If that image does not start, there may be no way back over USB.

What `failed-starts.md` rests on. Each is measured with a small program over the debug port that writes nothing to the
eMMC, or read under the maker's firmware. Only the last one writes, and it comes last.

| check | why the simulator cannot tell | passes when |
|---|---|---|
| **CORE_RST stops the watchdog**: start it, write RESET_CTRL0 bit 0, read WDMOD and WDTV after the start | the simulator follows Table 166 of the manual; if a real chip does not, the maker's image would be reset every few seconds after our update mode, and that is the way back | WDEN is 0, and the maker's image runs for ten minutes after such a reset |
| The 64 backup registers under the maker's firmware, twice with a restart between, and after a minute without power | nobody knows whether the loader or the maker's firmware uses them | registers 62 and 63 hold the same after a start with other contents in them, and the maker's firmware starts and plays as before |
| An access to the backup registers with the 32 kHz oscillator as the loader leaves it | the manual says nothing | it ends |
| What a watchdog reset and CORE_RST leave: the flag WDTOF, the backup registers, local SRAM from 0x1008 0280 | the manual contradicts itself on the first two and says nothing about the third; the simulator takes what it is told | at least one of the three outlives each reset; write down which |
| The watchdog as the loader leaves it: WDMOD, WDTC | the loader is not public | WDEN and WDPROTECT are 0 |
| The start after a watchdog reset and after CORE_RST: the time until the first instruction of our image | the same | as after power-on |
| Which host copy the loader starts, and which one when record 0 has a wrong checksum | the same | written down |
| The way back: our image, started from memory over the debug port, reaches its update mode, and the maker's whole package is written from there | the simulator's loader and flash are our own guesses | the unit starts with the maker's firmware and plays as before |

## 1. Before sound

| check | why the simulator cannot tell | passes when |
|---|---|---|
| Pins that the engine drives by guess: P05, P08 and P20 of DSP 1 (USB audio) and P20 of DSP 2 (converter data), each only when the host names it in HELLO | their use on the board is not known (spec 05 §1.1); if the board drives one too, two outputs work against each other | **before the host names one**: with all four as inputs, none is driven by the board |
| Pins that the board drives (spec 05 §1.1: P01, P04, P07, P09 to P11, P16, P17 of each DSP): the engine and the SDK's template drive none of them | `dsp/board/pins.txt` names what the engine drives, and the simulator compares it; the template is not compared | **before anything of ours is loaded**: the check of driven pins shows none, on the very image that is loaded |
| The host pin PE_14 (GPIO7[14], at the MIDI port): what it does | nobody knows; it stays an input (spec 10 §2.1) | MIDI out works without it, or its use is measured |
| Every other pin that our software drives and whose origin is not recorded, on the host and both DSPs | a specification calls it an output, but nobody knows any more where that came from | **before anything of ours is loaded**: each one confirmed, pin by pin |
| DDR2 of both DSPs: every address and a pattern that finds swapped lines, cold and warm | the part is unknown, `dsp/board/ddr2.ext` holds placeholders; the size (32 MiB at least) is assumed | no error in ten passes |
| Clock of the DSPs: length of a block against the converter clock | the crystal (25 MHz) is assumed | 300 000 cycles a block |
| SDRAM of the host: length of a pass of the main loop | wait states are not modelled | no `DEADLINE`, few `OVERBUDGET` in ten minutes of use |
| FLAG2 and FLAG3 of each DSP, measured from power-on, before our program drives either | what FLAG2 does on the board is unknown; that the host reads FLAG3 is seen in the maker's firmware, in the simulator, not measured | FLAG2 stays high and FLAG3 falls once, when the DSP is ready; nothing else drives either pin. If not, our program is not loaded until `dsp/engine/board_dsp.h` agrees |
| Ready line of each DSP | the level before the program starts is not known | both DSPs start 50 times in a row at power-on |
| Order of switches, knobs, rings and pedals | the numbering is assumed (`controls.rs`) | each control does what its name says |

## 2. Inputs and outputs, at a low level and without a loudspeaker

| check | why the simulator cannot tell | passes when |
|---|---|---|
| Which jack is which converter slot; both guitar gains | the wiring is assumed (`dsp-io.md`) | each input and output alone, by name |
| Format of the converters: frame delay, clock edge, polarity, bit order | none is known (`dsp-io.md`). We send so that both common frame delays do no harm: one gives half the level. **A wrong clock edge or a wrong input format can still give noise of full scale** | a sine is a sine, at the right level; first 40 dB below full scale, then slowly up |
| Noise, hum and level of the dry guitar | the converters are ideal in the simulator | compared with a cable |
| P05, P08, P20 and P06 of DSP 1 (USB audio) and P20 of DSP 2 (converter outputs 8 to 15), **measured as inputs** | nobody has measured them; our program keeps them as inputs, so the headphones, S/PDIF and USB audio are off | nothing on the board drives P05, P08 and P20 of DSP 1 or P20 of DSP 2, and they lead where `dsp-protocol.md` §3 says. Then each pin moves to `dsp/board/pins.txt` with this source, and its bit is set in `DRIVEN` (`host/crates/ohfw-app/src/engine/pins.rs`) |
| Every output while DSP 2 is held in reset, then DSP 1, then both, and at the moment when each goes into reset and comes out of it. **Before the first tone, with nothing connected to the outputs but the meter** | no pin or register that mutes the outputs is known, so the silence of a DSP that has stopped or was given up (REQ-FW-339, REQ-FW-370) rests on the reset alone. In reset DSP 2 sends the converters no data; what they make of that is not known | no tone, no noise, no steady voltage and no loud click at any output |
| Tuner: each open string struck and left to fade; nothing played, with single coils near a transformer | its limits come from calculated strings and hum (`host-ui.md` §6) | the right note within half a second, never another one while it fades; "Play a string" with hum alone |
| USB audio in both directions, after its pins are on | the simulator has no wire from the host to DSP 1 for it | 440 Hz stays 440 Hz for ten minutes |

## 3. Links

| check | why the simulator cannot tell | passes when |
|---|---|---|
| Link between the DSPs: start each DSP again while a tone plays, 20 times at least for each, at any moment | the line's electrical behaviour and the pairing of the ports are assumed. In the simulator the output once stayed silent for good after such a start (REQ-FW-233) | the tone is back within 1 s every time |
| The same link for an hour with a full preset | bit errors are not modelled | no block missed: LOAD word 6 of DSP 2 stays 0 |
| Host links at full speed: load the largest presets 200 times | the word that a slave sends first may come one slot later; bit errors are not modelled | no refusal, few frames sent again |
| Switches of presets with models and responses, by ear and recorded | the length holds for the simulator's clocks only | 20 ms without sound at most, no click |

## 4. When something stops

| check | why the simulator cannot tell | passes when |
|---|---|---|
| A sound that stops its DSP (`host/tests/sim/sounds/hang.c`), on DSP 1 and on DSP 2 | the reset and the start take the real parts' time | sound within 1 s, without that sound; the display names it |
| The same sound in a stored preset, added long ago | whether the internal memory keeps a word over the reset is not known (REQ-FW-311) | the sound is named after the first stop; if not, the unit works as before |
| Three stops of one preset, then footswitch 1 | the same | the guitar is heard dry and the display names the preset; footswitch 1 plays it once more |
| Whether the input converter also reaches DSP 2, or an output without a DSP (a relay, the converter's own path) | nothing about it is known; the data pins of the inputs are assumptions (`dsp-io.md`) | known: the guitar could then be passed on while DSP 1 is down |
| Safe start with footswitch 1 held at power-on | the numbering of the switches is assumed | the title says "Sounds off" |
| Power cut while a preset is saved, 20 times | the flash memory's own behaviour is not modelled | the old or the new preset, whole |
| Power cut while a backup is written, and while it is put back, 20 times each | the same | the presets and the previous backup as they were |
| How long a write of a sector takes, on average and at most, also with the drive nearly full | about 1 ms in the simulator, made up of assumed times | a note rings on and answers at once while a backup is written |

## 5. In use

| check | why the simulator cannot tell | passes when |
|---|---|---|
| The screen in a dark and in a light room, colours and tearing | only the pixels are checked | read by a person from standing height |
| Lights: colours, order, dimming | the panel's firmware does not dim in the simulator | each colour as in `host-ui.md` |
| Pedals and volume knob | which input belongs to which is not known: the player finds them ("Pedals" in the settings) | the readings on that page follow each pedal over the whole range, without noise at rest; note input and range |
| EXT AMP | in no scenario | each contact closes for its footswitch only |
| Two hours of playing with a full preset | heat and long times are not simulated | no stop, no missed block |
| Feel: delay from string to loudspeaker, turning of the knobs | a number is not a feeling | judged by the owner |
