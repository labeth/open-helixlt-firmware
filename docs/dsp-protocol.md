# Host ↔ DSP protocol

Our own protocol between the host firmware (LPC4350 M4, `host/`) and the DSP engine
(`dsp/`). Constants: `dsp/include/proto.h` (C) and
`dsp/harness/dsp-proto` (Rust); block types and parameters: `dsp/proto/blocks.toml`.

## 1. Transport

This document is the message layer. The link layer below it is OHL, the open-helixlt link
protocol (open-helixlt-sdk `docs/link-protocol.md`; DSP library `templates/dsp/ohl`, host
`helixlt_bsp::ohl::Endpoint`), written for the requirements of spec 03 §4: lost or corrupted
frames detected (CRC-32, frame count), flow control both ways (ack + window), a
host-recoverable DSP (restart epochs, fault frames, the host's count-progress watchdog), no
dependency on an update package's DSP protocol.

- **Mapping:** host → DSP, OHL message type `0x0100`, payload = one whole
  message of §2 verbatim (word 0 = op << 24 | N, target, tag, operands). DSP → host, type
  `0x8100`, payload = one report of §4 verbatim ({id, len, payload...}); a report is never split
  across OHL messages. One OHL message per message of ours. The SDK's own types
  (`0x0000-0x00FF`, `0x8000-0x80FF`, e.g. 0x8001 hello) are ignored by both sides; our HELLO
  is the one of §2/§4.
- **Flow control:** the engine moves messages from its OHL endpoint into queues of its own (§7); a
  full endpoint (2048 words) stops acknowledging and the host resends (OHL go-back-N). The DSP
  advertises a window of 8. It acknowledges a frame in the first empty frame that starts at least one frame
  after it came whole: 1.6 ms in the mean from the start of the one to the end of the other. A message that is
  never completed, or that the endpoint cannot hold, breaks the stream: the DSP sends fault frames until
  the host restarts the link.
- **Word mover (DSP):** chained DMA, SPI receives into a 16-frame ring and SPIB transmits a
  4-frame chain (docs/dsp-engine.md, "Host link"); frames are found by marker and CRC. The DSP's
  frames are not aligned with the host's; the host finds them in the word stream. A 32-bit word
  host → DSP arrives with its 16-bit halves exchanged (bits 15..0 first). The SPI port may be enabled while
  the host is between the two halves of a word; the DSP then finds the marker half a word
  into a received word and rebuilds each host word from two received words.
- **Keepalive:** every frame the host clocks out of the DSP is a fresh one (new `count`, an
  idle frame when there is nothing to send): the transmit chain is refilled on every pass of
  the main loop, at least once an audio block (0.67 ms), so the DSP is well inside OHL's
  KEEPALIVE of 20 ms (link-protocol.md draft 4 §5; host watchdog DEAD_MS 100 ms).
  `renders/link_check.sh` checks it with 2.5 s of no traffic (link_idle.txt: longest time
  without a new count 0.4 ms, one frame). The DMA index registers hold 19 bits (HWR 3-4):
  the engine masks every compare of IISPI / IISPIB (and the USB SPORT ones) with a buffer
  address to 19 bits; without that the refill stopped once the chain had gone round on
  silicon and on the simulator, and the frames went stale.
- Both DSPs run the same image. The host addresses each DSP over its own link.
- The host waits at least 1 ms after the ready line goes low before its first frame.
- Recovery: the host may reset and boot a DSP at any time (spec 03 §3.3) and restart the link
  with a new epoch; the engine keeps no state that the host cannot send again.
- Longer data travels in several messages (`RES_DATA` chunks of ≤ 240 words).

- **A host that stands still:** the host's hardware repeats its last frames by itself. When no frame with a new
  count has come for 1 s, both DSPs fade their outputs to silence, and back with the next new one (REQ-FW-426).

## 2. Message format

All words are 32-bit; floats are IEEE single.

Host → DSP (the layout the helixlt-bsp `dsp_link` encoder already writes):

| word | field |
|---|---|
| 0 | bits 31..24 op, bits 23..0 N = number of words after word 1 |
| 1 | target: slot number, or `0xFFFFFFFF` (none) |
| 2 | tag: bits 15..0 request tag, bit 16 = acknowledge wanted |
| 3 .. N+1 | operands |

DSP → host:

| word | field |
|---|---|
| 0 | message id |
| 1 | payload length in words |
| 2 .. | payload |

Every operation is acknowledged with `ACK {tag, op, status}` when bit 16 of its tag is set;
a failing operation is always answered (status ≠ 0), with or without the bit. A message of fewer than 3 words
has no tag and gets no answer.

## 3. Operations (host → DSP)

| op | name | target | operands |
|---|---|---|---|
| 0x01 | HELLO | — | DSP number (1, 2; any other or none is refused, and no audio starts), pins (a missing word is 0), output level (0x46554C4C: full level; anything else or none: 42 dB down, until the format of the converters was measured, REQ-FW-428). A DSP takes them at its start only: another HELLO with other words is refused (status 5), the same one is answered again. First message after boot; the DSP starts its audio I/O for that role. |
| 0x02 | GRAPH_BEGIN | — | — : fade out (4 ms), clear the graph and its memory. Messages after it wait until the fade is done. |
| 0x03 | GRAPH_END | — | — : fade in the new graph (4 ms). When it ends a graph that is being built it is answered with one GRAPH_LIVE. When it is refused (a wrong length) there is none: the graph stays built and silent until a GRAPH_END is taken. |
| 0x04 | NODE_ADD | slot | type, part, flags, n_in, n_out, n_in input buffer ids, n_out output buffer ids. Only between GRAPH_BEGIN and GRAPH_END, else refused (status 9) |
| 0x06 | PARAM_SET | slot | index, value f32, ramp ms f32 (smoothed parameters ramp linearly). Another model or impulse response for a node that plays is refused (status 8): a new graph chooses it; the one it has changes nothing |
| 0x07 | PARAM_SET_MANY | — | n, n × {slot, index, value f32} (20 ms ramps) |
| 0x08 | BYPASS | slot | mode: 0 active, 1 bypass (10 ms crossfade to dry), 2 bypass with trails |
| 0x09 | NODE_RESET | slot | — : clear the block's tails |
| 0x0A | VOLUME | — | factor f32, ramp ms f32 (20 without the word): the volume of all converter outputs of this DSP, linear, behind the graph and its guard. 0 after every start of the DSP, so it is silent until the host has sent it. A new one begins at the volume of that moment. A factor below 0, above 1 or that is no number is refused (status 5) and the old one stays. No graph, preset or failed load changes it. Not for USB nor the other DSP |
| 0x10 | NOTE_ON | — | part, note, velocity f32 (0..1; 0 = note off) |
| 0x11 | NOTE_OFF | — | part, note |
| 0x12 | PITCHBEND | — | part, semitones f32 (the host applies the bend range) |
| 0x13 | CONTROL | — | part, control id, value f32 0..1 |
| 0x14 | ALL_NOTES_OFF | — | part (or none = all) |
| 0x18 | TRANSPORT | — | flags (bit 0 play, bit 1 set position, bit 2 sync), bpm f32, swing f32 (0..0.5), position f32 in 16th steps (see §7, "Tempo source") |
| 0x19 | PATTERN_SET | slot | pattern id, steps, voices, velocities 0..127 packed 4 per word (byte 0 first), step-major |
| 0x1A | CHAIN_SET | slot | n, pattern ids |
| 0x1B | COMMAND | slot | command, operands (looper, tuner; §6) |
| 0x20 | RES_BEGIN | — | resource id, kind, words |
| 0x21 | RES_DATA | — | resource id, word offset, data words |
| 0x22 | RES_END | — | resource id |
| 0x23 | RES_FREE | — | resource id, or none = all |
| 0x28 | METER_SUB | — | period ms f32, n, buffer ids (≤ 24) |
| 0x29 | LOAD_SUB | — | period ms f32 (0 = off) |
| 0x2A | LEVELS | — | — : answered by NODE_LEVELS, each time and in every state |
| 0x7E | ECHO | — | anything: answered by ECHO with the same operands |

The word `pins` of HELLO names the pins whose use on the board nobody knows and which the DSP may drive all the
same. It counts at the start of a DSP; to change it, the host starts the DSPs again. Both DSPs may get the same
word, each looks at its own bit, and other bits mean nothing.

| bit | turns on | pins (`dsp/board/pins-guess.txt`) | while it is 0 | to measure on the board before it is set |
|---|---|---|---|---|
| 0 | USB audio | DSP 1 drives DAI P05 (data), P08 (word select), P20 (bit clock) | USB audio is silent in both directions | with these pins as inputs: that nothing on the board drives P05, P08 or P20 of DSP 1, and that they, and P06, lead to the I2S0 pins of the host |
| 1 | converter outputs 8 to 15 | DSP 2 drives DAI P20 | the headphones (8, 9) and S/PDIF (10, 11) are silent; 12 to 15 have no jack | with the pin as an input: that nothing on the board drives P20 of DSP 2, and that it leads to the data input of a converter |

Control ids (`CONTROL`): MIDI controller numbers where one exists: 1 mod wheel, 11
expression, 64 sustain, and any other below 120 as it comes; 128 channel aftertouch.

Resource ids and memory: id = 1 + slot + 32 x bank, slot 0..31, bank 0 or 1. The DSP keeps at
most 32 resources in each of two DDR2 banks of 512 Ki words. Words are not
cleared: RES_DATA fills them in order, a chunk starts at or before the words received so far, and a
node sees only the words received, never what an earlier resource left there. The words of a module
come once each. RES_FREE of an id frees it; when the last resource of a bank is freed, the bank's
memory comes back, so a host that alternates the banks between presets never runs out: before it
fills bank X for the next preset it frees bank X's ids, which belonged to the preset before the
playing one. A bank must stay until the next graph is live. RES_BEGIN answers no-memory when its
bank is full, and bad argument for a resource of 0 words; RES_FREE of none frees everything.

Resource kinds: 1 = impulse response, float32 samples at 48 kHz; 2 = neural amp model, an .ohm model
item exactly as the host has it (open-helixlt-sounds `docs/formats.md` §4), whose checksums the host
verifies before it sends it; 4 = sound module, a `DSPX` image (open-helixlt-sounds
`docs/sound-modules.md` §5).

A sound module is checked while the sounds play, between the audio blocks. RES_END of a module is
answered when the check is over, which may be some blocks later: with the tag it had, status 7
(bad module) if the image breaks a rule. Messages for the playing sounds go on meanwhile; the next
RES_BEGIN or RES_FREE and the next change of graph wait for the answer. The type of a module's node
is 0x4000 + the resource id. NODE_ADD sums the waiting image again and is refused with status 7 if the sum
has changed since the check (docs/memory-safety.md): it plays only after the host has sent it anew.

## 4. Messages (DSP → host)

| id | name | payload |
|---|---|---|
| 0x01 | HELLO | version (1), DSP number, block size (32), sample rate (48000), version of the module ABI, boot self-test results (0 = none; bit 0: the link CRC failed its known-answer check, CRC-32 of the 256 words i·0x01010101 = 0xE166BB93; bit 1: DDR2 smaller than the assumed 32 MiB, looper shortened; bit 2: no room for the loop arena, looper nodes refused; bit 3: DDR2 under the 8.5 MiB the engine needs), DDR2 MiB found by the boot probe, the call into a sound in which the DSP stopped before this start (function << 8 \| slot; 1 init, 2 param, 3 process, 4 event, 5 reset, 6 idle; 0: none is known). The last word comes once and is a hint: it lies in memory that a reset leaves alone in the simulator, which no unit has confirmed, and a reset from outside names the sound that was running; and 1 when the outputs are held 42 dB down, 0 at full level |
| 0x02 | ACK | tag, op, status (0 ok, 1 bad op, 2 bad slot, 3 bad type, 4 no memory, 5 bad argument, 6 bad parameter, 7 bad module, 8 another item for a node that plays, also one that came under the same number since, 9 a node for a graph that plays) |
| 0x03 | METERS | n, n × {buffer id, peak f32, rms f32} over the period |
| 0x04 | LOAD | average % f32 and peak % f32 over the period, overruns and blocks since the start of the DSP, longest gap between two host-link services in µs (the transmit refill: must stay well under OHL's 20 ms keepalive; 0 in the test image), host messages dropped since boot for being longer than the engine takes (512 words; RES_DATA chunks are at most 243), and how often a lane of the message queue or the ring of reports was emptied or a loop of the looper or a model of the neural amplifier given up, because a sound had written over it; then, since boot, the DSP 1 → DSP 2 block hand-off once the stream ran: blocks DSP 2 repeated, played as silence or skipped (a sequence gap; must stay 0; counted from 64 blocks after its start also when none has come yet), blocks DSP 1 waited for its previous transfer, longest such wait in cycles (bounded at half a block), graph activations after their due block (§7, must stay 0), blocks DSP 1 dropped (DSP 2 counts them as missed), messages applied after their due block (§7, must stay 0), audio periods whose block went out late while a graph played (an overrun, must stay 0), periods skipped while a graph was built (silence, §7); then over the period: the longest idle (set-up) pass in µs and the longest time from the start of a period until its outputs were out, in cycles (a block that waited for a message to be handled includes the wait; a period is 300 000 cycles), and the longest step of the work between blocks, in cycles (a frame, a message, a part of a module's check: a block that falls due waits for its end; not counted while a graph is built, nor idle work), and the longest time that a turn of idle work reached into the next period, in cycles (at most 12 000); and, since boot, the reports that found no room in the queue, answers among them (one that is tried again counts each time) |
| 0x05 | TUNER | Hz f32, cents f32, note, confidence f32, smoothed Hz f32, smoothed cents f32 (median of the last 5 readings of the same note; reset on a note change or no pitch) |
| 0x06 | STEP | step in pattern, pattern id, absolute step |
| 0x07 | LOOPER | state, position s f32, length s f32, capacity s f32 (64.2 mono / 32.1 stereo on a 32 MiB part), switches (bit 0: plays backwards, bit 1: at half speed) |
| 0x08 | LOG | code, a, b |
| 0x09 | GRAPH_LIVE | block the new graph went live in (blocks since the converters started), late (1 if after its due block), margin (blocks the build was done before it was due); §7 |
| 0x0A | NODE_METERS | slot, n, n × f32: the largest magnitudes of 50 ms |
| 0x0B | NODE_EVENT | slot, kind (1 note on, 2 note off, 3 pitch bend, 4 control, 5 all notes off), note or control or 0, value f32 |
| 0x0C | NODE_FAULT | slot, reason, value, tag of the GRAPH_BEGIN of its graph: the engine has bypassed this sound; BYPASS 0 resets it and plays it again. 1: its blocks took too long (cycles of one); 2: it gave out NaN or infinity (the output); 3: far too loud (its level); 4: its set-up did not end within two seconds, and the new graph goes live without it; 5, with slot 0xFFFFFFFF: no sound, something wrote over the volume (the value found): the converter outputs are silent until the next VOLUME; 6, with slot 0xFFFFFFFF: no sound, the converter port of this DSP lost its place in the frame (the value: how often before): it is silent, starts anew and comes in again by itself, and stays silent after the eighth time |
| 0x0D | GUARD | state, level of the mix: the state of the guard has changed (§6) |
| 0x0E | NODE_LEVELS | n, n × {slot, level now, level before}: every sound of the DSP in its order; before: 1 to 2 s ago, a negative number if the sound has not run for that long |
| 0x7E | ECHO | the operands of the ECHO operation |

A level is the mean square over 20 ms as f32, full scale 1: decibels are 10·log10 of it. That of a sound is
the sum over its outputs; that of the mix is the louder side. One that is no finite number means far too
loud. A bypassed sound shows what it passes on.

## 5. Graph model

- A DSP's graph is an ordered list of nodes; the DSP runs them in the order they were added
  (NODE_ADD appends). The host sorts. Inserting in the middle = rebuilding the graph
  (GRAPH_BEGIN … GRAPH_END); a preset load is always a rebuild, and no message takes a node away. A graph
  that plays takes no node (status 9): the set-up of one may last longer than the time between two blocks.
- Buffers: every buffer id holds one block (32 samples) of one mono channel.

| ids | buffers |
|---|---|
| 0 | zero (always silence) |
| 1 | null (write-only) |
| 2–17 | converter inputs 0–15 (DSP 1), spec 05 §2 graph order: 0 aux, 1 mic, 2–5 returns 1–4, 6 guitar low gain, 7 guitar high gain, 8–9 S/PDIF L/R |
| 18–33 | converter outputs 0–15 (DSP 2), spec 05 §2 link-channel order: 0–3 sends 1–4, 4–5 XLR L/R, 6–7 1/4" main L/R, 8–9 phones L/R, 10–11 S/PDIF L/R |
| 34–41 | USB playback channels 1–8 (host I2S0 → DSP 1) |
| 42–49 | USB record channels 1–8 (DSP 1 → host I2S0) |
| 50–65 | link inputs 0–15 (on DSP 2: what DSP 1 wrote to its link outputs) |
| 66–81 | link outputs 0–15 (on DSP 1: sent to DSP 2, one block later) |
| 82–191 | general |

- DSP 1 → DSP 2: DSP 1 writes link output k, DSP 2 reads link input k (same k, 16 channels,
  one block = 0.67 ms later).
- Mixing: a node with flag NF_ADD (1) adds its outputs into its output buffers, which the
  engine clears at the start of every block. A per-part mixer is a `strip` node (level, pan,
  mute) per part with NF_ADD onto a stereo mix bus (two general buffers) on DSP 2; a final
  `guard` (§6) reads the bus, and a `gain2` for each output pair (main, XLR, phones) copies what it gives out.
- Parts: 0 guitar/bass, 1 synth, 2 drums, 3 spare. Note and control events go to the nodes
  of their part; TRANSPORT goes to every node.
- The host decides what runs where, by the cycles of the modules and the room on each DSP
  (docs/dsp-budget.md).

## 6. Tuner, looper, metronome, drums

- Tuner: a `tuner` node (1 in, 0 out) reading the guitar or bass input on DSP 1, 30 Hz
  (5-string low B) to 1.9 kHz, within 1 cent on a steady note up to 1.4 kHz. Above 2 kHz, and when a string
  has faded, a report has 0 Hz: when its level is 50 dB under the peak of the stroke, or less than 6 dB above
  what sounded before the stroke. From 20 dB above that on, only the frequency goes on that the string had until
  then, within 20 cents from one report to the next. Without that the hum of the mains would be named, or a note
  that hum and string have in common, and as surely as the string. Before the first
  stroke after it is opened, the tuner names what rings, but nothing within 15 cents of 50 or 60 Hz or of their
  overtones up to the fifth, where hum has its pitch: a string that is tuned there is named once it is struck.
  Share of the time with a reading, calculated for bright strings with hum of 50 or 60 Hz and its overtones; the
  level is that of the hum under the string's first 0.2 s:

  | hum | low E, 0-2 s | 2-5 s | A, 0-2 s | 2-5 s | high E, 0-2 s | 2-5 s |
  |---|---|---|---|---|---|---|
  | 50 dB | 100 % | 100 % | 100 % | 100 % | 100 % | 33 % |
  | 40 dB | 100 % | 100 % | 100 % | 100 % | 100 % | 5 % |
  | 35 dB | 100 % | 100 % | 100 % | 65 % | 87 % | 0 % |
  | 30 dB | 100 % | 100 % | 100 % | 13 % | 66 % | 0 % |
  | 25 dB | 100 % | 80 % | 48 % | 0 % | 48 % | 0 % |

  No reading was wrong in this table. In 1110 other cases (low E of a bass and up, hum 20 to 40 dB under the string) 12 of
  48,571 reports were 25 to 30 cents sharp and none was further off, all of them on the lowest four half tones
  with the string 7 to 10 dB above the hum; twice two of them in a row agreed. (The old tuner had 60,160 wrong
  reports there, and 55,169 such pairs.) A single report an octave low was seen once. A host shows a note only
  after two reports that agree.

  Near the hum the tuner prefers silence to a wrong note, so in bends, on bass strings and on short notes it has
  fewer right readings than the old tuner, which always named something. The first 3 to 4 s of each note, a string that
  loses 8 dB a second, calculated for 30 to 330 Hz:

  | right / silent / wrong | no hum | 50 dB | 40 dB | 30 dB |
  |---|---|---|---|---|
  | another string, the one before stopped | 100 % / 0 % / 0 % | 100 % / 0 % / 0 % | 94 % / 6 % / 0 % | 70 % / 30 % / 0 % |
  | bends up to 300 cents | 100 % / 0 % / 0 % | 100 % / 0 % / 0 % | 95 % / 5 % / 0 % | 58 % / 42 % / 0 % |
  | bass strings, low B to G | 100 % / 0 % / 0 % | 100 % / 0 % / 0 % | 96 % / 4 % / 0 % | 74 % / 26 % / 0.7 % |
  | another string while the one before rings | 55 % / 0 % / 45 % | 55 % / 0 % / 45 % | 53 % / 3 % / 43 % | 42 % / 26 % / 32 % |

  With hum 30 dB under the string, the old tuner had 71 / 0 / 29 %, 76 / 0 / 24 %, 85 / 0 / 15 % and
  49 / 0 / 51 % in these four rows.

  Two strings that ring together repeat with a period that they have in common, a tone below both that nobody plays.
  The tuner names a frequency only if it sounds, or its second and third tone do, or three others in a row
  (tuner-two-strings.md). So while another
  string rings loudly, about half of the readings are missing: damp the other strings. 462 cases, calculated strings,
  not recordings: a guitar string struck 6 dB louder than one at most two strings away, as loud, or 6 dB softer,
  without hum and with hum 50, 40 and 30 dB under it:

  | another string rings | this tuner | the old tuner |
  |---|---|---|
  | right / silent / wrong | 45.1 % / 52.9 % / 2.0 % | 46.0 % / 0.2 % / 53.8 % |
  | two wrong reports in a row that agree | 448 | 12,314 |
  | the new string is never named by two reports in a row | 168 of 462 | 172 of 462 |
  | time until it is, median of the others | 0.19 s | 0.19 s |

  In none of the 462 cases are there more wrong reports, or more agreeing pairs of them, than with the old tuner.
  Two strings a fifth apart are an exception: the note an octave below the lower one can be shown.

  "Right" is within 50 cents in these two tables. While another string rings it is often not exact: 23 % of these
  reports are more than 10 cents off, 48 % more than 5 (the old tuner: 33 % and 53 %).

  All figures here are of calculated strings, not of recordings. While a peg is turned near the hum, the reading can follow the hum if that lies on the way: a wrong note in 8 of 210
  such cases. A string must be 20 dB above the hum when it is struck, or there is no reading; one only 12 dB
  above it may not be told from the hum. COMMAND
  `1 enable(0/1) [period_ms [mute(0/1)]]` starts TUNER reports (every 50 ms = 20 Hz by
  default); with mute (or parameter 3) the DSP's outputs fade to silence in ~5 ms while the
  tuner is enabled and fade back when it stops or the graph is rebuilt. On stiff (inharmonic)
  strings, partials f_n = n·f1·√(1+B·n²), the reading follows the strong low partials and is
  sharp of f1 by about 4800·B cents on average (B = 1e-4: +0.6, 3e-4: +1.8, 1e-3: +4.8
  cents for B0-A1 bass plucks; tools.rs tuner_inharmonic_strings_bias), as hardware tuners
  read on real strings. The reading starts sharper (up to ~13 cents at B = 1e-3, while the
  sharp upper partials are strong) and settles as they decay; from 0.5 s the smoothed value
  (median of 5) stays within 2.5 cents of the sustain's mean (+3.9 cents at B = 1e-3).
- Looper: a `looper` node (2 in, 2 out) where the host wants it (end of the guitar chain on
  DSP 2). Parameter 2 = channels: 1 mono (input 0, played on both outputs; 64.2 s) or 2
  stereo (32.1 s), taken at the first RECORD. COMMAND: 1 record, 2 overdub, 3 play, 4 stop,
  5 undo (the last overdub), 6 clear, 7 reverse (0/1; an overdub keeps its direction, and the report says so), 8 half speed (0/1),
  9 play once. No command stalls audio: UNDO clears the layer in the background (1536
  frames a block: 0.21 s for a loop of 10 s; an OVERDUB asked for meanwhile starts when it ends).
  The loop ends with the graph: a new one on the DSP starts with an empty looper. LOOPER
  messages report state changes (at the end of the block they happen in) and, while running, the position every 100 ms.
  Nothing clicks, by these rules. A fade is a straight line over 192 samples (4 ms); the length and the times of the
  loop never change by one, and a command takes effect at once, but for rule 3.
  1. **What stops, fades out where it is**: STOP, CLEAR, the end of ONCE, and the old place when ONCE jumps. The loop
     goes on there for 192 samples, past its end if need be. UNDO fades out the overdub alone.
  2. **What starts, fades in**, from the first sample on. The two lines of a change add up to one, so what is in both,
     such as the loop under an undone overdub, keeps its level.
  3. **The seam.** The end of the first take is the start of what was played next. The input of the 192 samples after
     the take is mixed into the first 192 frames of the loop: at frame 0 there is only that, at frame 192 only the
     take. So the last frame runs into what followed it, as it was played, and a tone that lasts over the seam gets
     neither a step nor a dip: the two parts add up to one. A loop shorter than that takes its whole length: the
     line then goes from nothing to the take over all of its frames. This
     goes by the clock of the input, whatever the loop does meanwhile; only CLEAR ends it. PLAY, ONCE and STOP that
     come in these 4 ms wait for its end, the last of them alone: any other command goes before.
  4. **An overdub** is recorded with a fade in over its first 192 frames and goes on for 192 frames after the command
     that ends it, while the input fades out. One that lasts exactly one round thus meets its own start, and by the
     same sum has no dip there. One shorter than 192 frames has not become loud when it ends, and fades out from
     there over as many frames as it had; in a loop shorter than 192 frames an end runs round and adds to what it
     has written. UNDO in that time drops it all; an OVERDUB asked for in that time starts after it.
     These are frames of the loop: 8 ms at half speed. What the loop plays in a block is read before an end is
     written into it.
  5. **A command within the fade of another one**: the sound that has faded longest is taken away, and the value that
     it left off at goes to 0 over 192 samples in its place; at the end of ONCE, from the next block on. RECORD after
     CLEAR does the same, for the frames are written over. So does what stops while the end of an overdub is still
     written at another place: a block has the time to read one place beside that of the loop. What fades out
     plays the loop as it is, with what an overdub has written until the block before; under UNDO, with the overdub
     that is undone.
  At half speed a place between two frames is the mean of the two, in both directions. An overdub is heard from the
  next time round on.
- Metronome: a `metronome` node (0 in, 2 out) with NF_ADD into the mix, following TRANSPORT.
- Guard: a `guard` node (2 in, 2 out) on DSP 2 between the mix and the outputs; the nodes behind it do not
  amplify. What a listener hears goes through it: main, XLR, phones, and S/PDIF if it is ever fed. It turns
  both sides down together so that no sample passes 95 % of full scale, and lets go with a time constant of
  100 ms. That limit is what protects the ears, at any level of the mix. The cut is a last resort against
  numbers that grow without end or are none: a mix 221 dB over full scale (its level), or one that is no
  number, fades out within 5 ms and stays silent until COMMAND 1 opens it or a new graph comes; it never
  opens by itself. A sound that grows slowly is not stopped early by any of this: until it is that far up,
  it sounds at the limit. The figures are in [guard] of limits.toml (open-helixlt-sounds).
  GUARD reports state 0 (quiet), 1 (turns the mix down; until 250 ms have passed without a peak above the
  limit) or 2 (shut). COMMAND 1 sets state 1 or 2 to 0 without a report: the limit starts anew and the mix
  fades in over 20 ms. The host sends it when it has bypassed the sound that was too loud; a guard that
  shuts again at once reports 2 again.
  A sound that writes past its own memory must not reach the guard, for it is there for just that sound. So
  its state is the engine's own and not among the states of the nodes, and is brought back into its range
  before each block. The gains behind it do have their state there; therefore the routine that writes the
  converters' words clips each sample at the same limit, with a constant, after every node. What is no number
  becomes -1 of 2^31 there. A mix that the guard lets through is below the limit and is not changed by this.
  Behind it comes the volume (VOLUME), a value of the engine and no node, 1 at most, then the clip and the level of
  HELLO. Behind the limit the guard takes away a constant level beyond 3 % of full scale (a slow mean, 1 Hz), and makes
  the mix as much smaller as this needs below the limit (REQ-FW-427). A tone from 64 Hz up passes bit for bit. A
  lopsided wave loses its constant part and gets quieter by it: 1.7 dB for a pulse that is up for a quarter of its time,
  6 dB at most.
  `dsp/tools/guard_check.py` lets a sound write over both places for two seconds, and tries the clip alone, in a
  graph without a guard, at all 16 outputs. Not held: a sound that
  writes over the code of the engine or into the converters' buffers themselves.
  **Not covered:** what goes to USB. A program on the computer that
  plays the recording input gets it as it is.
  The routine that writes its words saturates: nothing wraps, an infinity is full scale, and what is no number
  becomes -1 or -2 of 2^31, which is silence.
- A single sound 206 dB over full scale is bypassed on its DSP (NODE_FAULT 3), 20 dB above three equalisers,
  an amplifier and a cabinet of the library with every control at full. That is 15 dB below the cut of the
  mix (12 for the level of a part, 3 for a second part as loud): one sound out of control is bypassed before
  the whole mix falls silent. Two parts with the very same signal add 6 dB instead of 3 and can shut the mix first. The one that passes 206 dB first is bypassed and named, and that is not always
  the cause: a sound with gain behind one that grows gets there before it, and the one that grows follows when
  it is there itself. As with the other two reasons, the listener then hears what goes into the
  sound: silence for an instrument, the signal before it for an effect.
- Sequencer: patterns 0–15 per DSP, up to 32 steps × 8 lanes. Steps are 16th notes of TRANSPORT with
  swing on odd steps; each lane plays the note SEQ_NOTES gives it to the nodes of the drum part.
  STEP reports each step.

## 7. Timing

**Tempo source.** One transport per DSP drives the drum sequencer and metronome (sample-
accurate steps), tempo-synced delays (time from the bpm) and synced modulation (one period per
sync division). The library's synced effects take only the length of a division from the tempo: they do
not follow the position yet, so where in the beat they are depends on when they were loaded. The host is
the clock:
from MIDI clock or tap tempo it sends TRANSPORT with bit 2 (sync) and its own bpm and
position, e.g. once a beat, to both DSPs. While playing, a sync position within 2 steps of the
DSP's is followed smoothly: the difference is worked off over the next blocks at up to 1/64
of the tempo (no step skipped or played twice); a larger difference, or bit 1, is a jump. The
host sends the position for the moment it sends; the frame and block delay (under 1 ms) is a
constant lag, which the host may add in. Tests (tests/tempo.rs): over 60 s every step of the sequencer is
reported in the block that holds its sample, and with a host clock 0.05 % fast the steps follow the
host's to within 1 ms and a block at the end, none skipped or played twice.

**Block-accurate message timing.** The rendered audio does not depend on how many cycles
the DSPs spend (below overload): given the same inputs and the same host timing in samples,
the output is bit-identical (`renders/det_check.sh`). To that end:

- Every host message has an *arrival block* A: the audio period whose start (the converter
  interrupt, which snapshots the SPI receive DMA's word count) first saw the last word of
  the frame that carried the message's last word. It does not depend on when the main loop
  polled the link or parsed the message.
- A message takes effect at the start of block A + Kp, Kp = 1 (0.67 ms), or A + K for
  GRAPH_END (the graph activation), K = K_GRAPH blocks (engine/hw_main.c; docs/dsp-budget.md "Message
  timing"). Messages act in their order, each no earlier than the one before it (messages behind GRAPH_END act from
  the activation on). GRAPH_BEGIN's fade-out starts at its due block; the graph is cleared
  8 blocks later (6 of the fade and 2 of silence).
- Resource messages (RES_BEGIN to RES_FREE) have a queue of their own (engine/msgq.c), taken
  between the audio blocks, and the others pass them: a note acts at A + Kp, at most 1.4 ms after its
  last word came, while a module of any size arrives. Two things wait. A resource message waits
  for every earlier message, so a bank freed after a change of graph is freed when the new graph
  is live. GRAPH_BEGIN and NODE_ADD wait for the resource messages before them, and what follows
  waits behind them. So the host
  - sends a graph with new modules only when their RES_END is answered: until then the old sounds
    play on and notes act at once;
  - sends a PARAM_SET that names a resource (an impulse response, a model) only after that answer;
  - lets the messages for the sounds pass the resource messages in its own queue too, and hands
    the link one RES_DATA at a time: a note then comes two blocks later at worst (dsp/tools/arrive_check.py), most at the
    same block as without the module;
  - keeps at most 64 RES_DATA on their way without an answer. The queue holds 32768 words; when
    it is full the link stops, notes included.
- The messages that act at the start of one block are at most 40 words, eight PARAM_SET without a
  ramp or six with one (one longer message is taken whole); the rest act at the next block, in their order. So the changes that
  wait behind a new graph are spread over some blocks and do not hold the audio.
- Work whose effect is hidden is done as soon as a message is first in line: node set-up,
  and while a graph is being built the messages that only change that graph (parameters,
  bypass, patterns). A graph being built does not run, not even muted. Its nodes' slow
  set-up (idle work: tables, model loads) runs between audio blocks while it is built and
  must be finished before the graph goes live (its idle hooks report work left), so the
  nodes start at activation from a state that does not depend on how long the build took. A GRAPH_END that is first in line waits
  for the set-up 750 blocks (0.5 s) at most: the sounds that are not ready then are bypassed and
  reported (NODE_FAULT, reason 4), and the graph goes live without them. The limit is more than 40
  times the longest set-up in `dsp/tools/switch_check.py`. Reckoned from the measured work of each of the 234 sounds
  of the library, `reverb/irverb` needs 12 blocks and every other sound 5 at most; several sounds in a graph
  add up. While a graph is built, an item that is
  replaced between the choice of two items for one node is not noticed. For running nodes the idle
  work runs after the block's outputs, in turns, as long as time and work are left. A call may take 20 000 cycles
  (`BLK_IDLE_CYCLES`) and begins only if the next block is that far away. A DSP that is full by the unit's
  sum (270 000 of 300 000 cycles) has then room for one call or for the host's messages, so they take
  turns: after every other block a call comes first. Nodes without work cost no turn. So a node gets a call
  in 2 blocks for each node that has work, in 16 with eight of them (`dsp/tools/engine_cost.py`).
- If the build (with its set-up) is not done at A + K, the graph goes live at the next block
  boundary and
  LOAD word 9 (graph activations late) counts it; LOAD word 11 counts other messages applied
  after their due block, LOAD word 12 the periods whose block went out late while a graph
  played (an overrun). All three must be 0 (the render checks fail otherwise). Periods the
  main loop could not process while a graph was built (a long node set-up) are counted
  apart (word 13): silence goes out and the per-block state (transport, fades) is advanced
  for them, so they leave no trace; a fade-out for GRAPH_BEGIN keeps two silent blocks
  before the graph is cleared, so every output buffer holds silence by then. The DSP reports
  `GRAPH_LIVE {block, late, margin}` (0x09) when a graph goes live: the block number since
  the converters started, 1 if late, and the blocks the build was done before it was due.
- Both DSPs start their converter periods a fixed number of host-link words (512, 0.8 ms
  at 20.4 MHz) after the end of the frame that brought HELLO, so with both HELLOs sent
  together DSP 1 starts at the same converter frame each time. DSP 2 starts about 17 frames after a period of
  DSP 1, by the blocks that come over the link (engine/hw_main.c, lp_sync). It takes, at the start of
  its period n + 1 (in the converter interrupt), the block DSP 1 sent in period n: the link
  adds exactly one block, whatever either DSP's load.
- Under DSP_TEST (the dsp-tests image) messages act at once (K = Kp = 0).

Latency (renders/latency.sh, converter in to converter out over both DSPs): see
docs/dsp-budget.md "Message timing". The host sends the position of TRANSPORT for the moment
it sends; the frame delay and Kp (under 1.1 ms) are a constant lag, which the host may add in.
Sequencer steps and the metronome are sample-accurate against the DSP's own transport. The
remaining dependence on timing is the host's: a message's arrival block follows from when
its frame's last word reaches the DSP; a frame whose last word lands within the converter
interrupt's entry jitter (a few cycles) of a period start may be stamped either side.
