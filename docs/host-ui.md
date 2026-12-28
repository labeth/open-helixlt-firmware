# Host firmware: user interface

What the controls do on each page. Code: `host/crates/ohfw-app/src/{app,ui,controls.rs}` (what the
controls do, which page is drawn) and `host/crates/ohfw-screen` (how a sound module looks).
Previews of every page: `cargo run -p ohfw-xtask -- preview` (`docs/host-testing.md`).

## 1. How the unit draws a sound module

A module's page comes from its own description alone: the chunks `UIJS` and `PARM`
(open-helixlt-sounds `docs/sound-modules.md` §2, §4). `ohfw_screen::render` draws it, on the unit and,
as WebAssembly, in Sound Studio. These are the rules:

**Pages.**

1. Each entry of `pages` in `UIJS` (soundc makes one for each top-level group of the Faust source) is a
   page of its own with its `title`. Groups are never put together on one page.
2. The controls of a page keep their order. The first is above knob 1, the sixth above knob 6. A page
   with more than six is split after every sixth; the further ones are called "TITLE 2", "TITLE 3".
3. A meter takes no place. Meters are taken out of their page before rule 2 counts, and all meters of
   the module (at most four, by their number `p`) stand in the header of every page. A group with
   nothing but meters gives no page.
4. The hidden tempo parameter (`PARM` flag bit 2) takes no place either; it is never shown, stored or
   sent.
5. So the first six controls of the first group are the six knobs of page 1, and of the home page.

**Controls.** `knob`, `slider`, `menu`, `radio`, `switch`, `button` (on while held) and `number`; an
unknown name is a knob, and a `menu` or `radio` without choices too. A `radio` with more than five
choices rolls like a `menu`. A parameter with flag bit 3 or 4 is always a chooser of an impulse response
or a model.

| widget | turning the knob | pushing it |
|---|---|---|
| knob, slider | 1/100 of the scale (`lin`, `log`, `exp`) a detent, at least one step | – |
| number, whole-number knob | one step | – |
| menu, radio | the next choice | the next choice, and round again |
| switch | on or off | the other way |
| button | – | on while it is held, also when the page changes meanwhile; the preset does not count as changed |
| chooser | the next item | the list of items |

Texts are cut: title and label 24 characters, unit 8, tip 160. Values have at most three figures; 1000
Hz and more are shown in kHz, 1000 ms and more in s. The tip of the control touched last is in the line
at the bottom.

**Colour and sign.** `look.color` and `look.icon`, else those of the class. The sign and the name of
the class always go with the colour.

| id | class | name | colour |
|---|---|---|---|
| 1 | drive | Drive | `#E4572E` |
| 2 | amp | Amp | `#D98E04` |
| 3 | cab | Cab | `#A8773A` |
| 4 | dynamics | Dynamics | `#4C9F70` |
| 5 | eq | EQ & Filter | `#2FA3A0` |
| 6 | modulation | Modulation | `#5B7FDE` |
| 7 | delay | Delay | `#3BA7DB` |
| 8 | reverb | Reverb | `#8A6FE0` |
| 9 | pitch | Pitch | `#C65BCF` |
| 10 | synth | Synth | `#E0559A` |
| 11 | keys | Keys | `#C9B458` |
| 12 | drums | Drums | `#E07A5F` |
| 13 | utility | Utility | `#8C96A0` |
| 14 | midi | MIDI Source | `#6BBF3F` |

On a dark ground the colour is lightened until its contrast is 4 or more. A bypassed sound has no
colour. The footswitch rings show the strongest one or two of red, green and blue of the colour.

**Size.** Picker and library show what a sound takes: per cent of the time that a DSP has for sounds
(the DSP with the most room, as in Sound Studio), "Own processor" (`size` large), "Whole unit" (`size`
unit) or "Load unknown" (experimental and not measured).

**Marks.** "unfinished" (it passed every check, but does not reach its goals yet) and "experimental" (built
without one of the checks) follow the class in the lists and at the top of the sound's page. Such a sound
plays like any other.

## 2. Controls of the unit

The physical assignment of panel indices is UNVERIFIED in spec 06 §5; it lives only in
`controls.rs`:

| input | index | control |
|---|---|---|
| switches 0–5 | panel | push of knobs 1–6 |
| switch 6 | panel | joystick push |
| switches 8–11 | panel | joystick up, down, left, right (they inhibit encoder 7, spec 06 §4.2) |
| switches 12–19 | panel | HOME, MENU, SAVE, ACTION, BYPASS, PRESET, PAGE ◀, PAGE ▶ |
| 20–31 | panel touch | touch on footswitch 1–12 |
| 32–43 | host | footswitches 1–12 |
| 44 | host | toe switch |
| encoders 0–5 | panel | knobs 1–6 (4 counts per detent) |
| encoder 7 | panel | joystick rotation |
| ADC0 7, 2, 5 | host | treadle, EXP 2, EXP 3 (spec 10 §3) |

LED ring i = footswitch i + 1 (UNVERIFIED). LED colours are full on or off per channel, because the
panel firmware does not dim.

| control | on every page |
|---|---|
| HOME | home |
| MENU | menu, and home again |
| PRESET | preset list; SAVE there saves into the selected place |
| SAVE | save the preset in its place |
| ACTION | on home and on a sound: what can be done with it; elsewhere back |
| BYPASS | the selected sound on or off (sequencer: play, stop) |
| PAGE | pages of controls; picker: class; lists: six lines |
| joystick | turn or up and down: select; push: choose; left: back |
| FS12 | tap tempo; hold: tuner |
| FS6 | next footswitch mode; hold: looper mode |
| toe switch | the sound that pedal 1 moves on or off; without one, the tuner |

## 3. Home

One row for each part: guitar, keys, drums. A tile is a sound, the last place is free. The joystick
selects (up and down: the part), push opens the sound's page, or on a free place the picker. The six
knobs are the selected sound's controls. The two lines at the bottom name the footswitches. A knob at the end of its scale changes nothing. A sound
that is missing, held back, not allowed or bypassed by the unit says so in words.

**Picker**: the sounds that may go in this place, by class (knob 1, joystick left and right, PAGE) and
by first letter (knob 2). **Actions**: for a missing sound the others of its name in the library, each with its maker, replace, move, footswitch, pedal for the control
touched last, ready-made settings of the sound, remove. A preset with a whole-unit sound takes no other sound, and
says so.

## 4. Footswitches

| mode | FS1–5, FS7–11 |
|---|---|
| Stomp | what the preset assigns (first: the sounds in their order); a touch selects the sound |
| Snapshot | snapshots 1–8 |
| Preset | FS1 bank up, FS7 bank down, the others the presets of the bank; in a song, its steps: always also the one before and the one after |
| Looper | record and overdub, play and stop, once, undo, reverse, half speed (both lit while they are on), clear (forwards and at full speed again) |
| Sequencer (with drums) | FS1–4 and FS7–10 eight steps, FS5 next lane (hold: previous), FS11 play (hold: the other steps) |

The pedals keep their place: after another preset, another snapshot, the tuner or a turn at the mixer, what a
pedal moves is where the pedal stands. The knob of a button switches it on while it is held; the preset does not change.

## 5. Library

All items with their size; then the files on the drive that cannot be used, with the reason. A push
opens an item: who signed it, the presets that use it, allow, delete. Deleting
asks first and says how many presets will miss it. So do
"Reset", "Restore the backup" and, on a unit without presets, "Back up" in the settings; the first
answer keeps everything.

**Allowing a sound.** A sound is a program that can do anything on the unit. So a new one plays nothing until
the user has allowed it: one that is not signed, one of a maker who is not trusted, one that was held back after it
stopped a DSP, and any file with the name of a sound that is held back (letters and figures count, not spaces,
dashes and case). It waits, and says so; the other sounds of the preset play. The question comes from the picker,
the library and the actions of the sound; it says what a sound is, that it can be very loud, and when another
sound of the same maker was held back. The answers are "Keep it off", "Allow this sound", which counts for this
file only, and for a signed one "Allow all sounds of its maker". When several wait, the library begins with their
number: one yes allows them all, but for those that were held back or have such a name.

A sound that Sound Studio sends is allowed by the studio when the player has said yes there (or made the sound).
Everything else asks here: files from the USB drive and uploads of other programs. **This guards against files, not
against a computer that somebody else has taken over:** a program on it that speaks our protocol can allow a sound
too. A sound that is allowed stays under the guards of the outputs and of the engine as before.

"Trusted makers" in the settings lists the makers. A push takes one off the list, "Trust no maker" all of them, and
"Forget the allowed sounds" the sounds that were allowed one by one; nothing else changes. The unit remembers 32
makers and 32 sounds that are held back, and has room for as many allowed sounds as the library has. Deleting a sound
takes its allowance away. When there is no room, the unit says so and does not forget another one.

Files come in through Sound Studio or the USB drive page.

"The library cannot be read: check the drive with a computer" means that the drive has no volume that the unit
knows: it is damaged, or a computer has formatted it in another way. The unit never formats it by itself, and never
writes to a drive that it cannot read. The USB drive page still gives it to a computer, which can save the files,
repair the volume, or format it as FAT32 (with the folders SOUNDS, IRS and MODELS). Presets are not on the drive
and stay in use. Only a lost first sector is mended, from its copy, and a format that a power cut ended at the
very first start is done again.

## 6. Tuner, looper, metronome

Tuner: note, octave, pitch and a mark on a scale of 50 cents to each side, for one string at a time, up to
about the 24th fret. In tune (3 cents) is a colour and a word. The unit is silent meanwhile; any footswitch leaves it, and does nothing else with that press.

- **A note begins** with two readings in a row that agree within 25 cents, each with a confidence of 0.93 or
  more. That is about 190 ms after the stroke. Until then the page says "Play a string".
- **It goes on** from 0.85, within 50 cents of what is shown: the mean of the last four readings.
- **It fades** with any other reading, or without one for 200 ms. Its name stays dimmed for 1 s; the word, the mark, the
  pitch and the lights go at once.
- **Hum is no note:** none begins within 20 cents of 30, 50, 60, 100, 120, 150 or 180 Hz, because hum of the mains
  looks like a string there. No half tone is so near; a string that is so far out of tune appears after a small turn
  of its peg, and one already shown can be turned through.

**Damp the other strings before you pluck the one you tune.** When a second string rings, the reading is often wrong,
mostly a note below both strings, and two such readings in a row often agree, so the page shows it.

These figures come from calculated strings, noise and hum through `dsp/blocks/tuner.c`, not from a guitar
(`first-trials.md` §2). Known gaps: hum of a rectifier with a weak first harmonic still shows
a note after 5 to 6 s, and a noisy pickup shortens the reading: a string that is not 20 dB above the hum when it is
struck gets none, and the high strings lose theirs first. The table for each string and level of hum is in
`dsp-protocol.md` §6.

These three take time of a DSP only while they are in use. When the looper or the metronome does not
fit beside the sounds, it does not start: "No processor time for the looper: remove a sound". A preset
that leaves no time for a running metronome stops it with the same message. The tuner always starts:
when there is no time for both, the sounds on its DSP rest until it is left, and then each is on or off as
the player last wanted it.

## 7. Mixer, keys, sequencer, guitar to MIDI, tempo

These pages look and turn like the page of a sound.

- Mixer: knobs 1–3 levels, 4–6 pan; a push mutes the part.
- Keys: octave, velocity curve, bend range.
- Sequencer: tempo (one BPM a detent), swing, pattern (push: add it to the order; without an order the pattern on
  the page plays), steps (push: forget the order), lane,
  the note of the lane. Joystick: step and lane, push sets a step.
- Guitar to MIDI: "Guitar plays" nothing, keys or drums, and the MIDI channel on which the notes go to
  DIN and USB. It needs a MIDI source in the guitar's row.
- Tempo: tempo, metronome, click level.

## 8. MIDI

Page MIDI: control, keys and drum channel, program change in, clock in and out, DIN thru, DIN to USB,
USB to DIN. On the control channel (default 16) a program change loads a preset; CC 1–3 pedals; CC 49–53
and 54–58 footswitches; CC 59 toe switch; CC 60 looper overdub (below 64) or record, 61 stop or play, 62 once,
63 undo, 64 tap, 65 forwards or backwards, 66 full or half speed; CC 67 looper mode; CC 68 tuner;
CC 69 snapshot (0–7, 8 next, 9 previous); CC 71 footswitch mode (the published map of spec 10 §2.2). The
keys channel takes notes, bend, pressure, CC 1, 11, 64 and 123. A sustain pedal that stays down holds what is
played after a change of the preset or the octave too.

**A MIDI clock that comes in** gives the tempo alone: the knob and taps say so, and the tempos of presets,
snapshots and songs wait. The tempo in use stays the same while the clock is within 0.3 % of it, takes a
change that lasts for two beats, and a jump of more than 3 % within two beats (`follow.rs`). The place in
the clock's song goes to the DSPs once a beat, so patterns do not drift from the clock while the tempo is
held. Start is place 0, Continue goes on where Stop was. A player who starts the drums joins that song, or
begins one when the clock has sent neither Start nor Continue.

## 9. Messages, loading and safe start

A message stands over the page for 2.5 s. "Loading" is shown only when it takes long enough to notice.
A preset that does not fit is refused and what played before goes on. The message says what is enough:
"set Barking's input to Mono", "move Chorus behind Amplifier", or else "remove a sound".

**Outputs that are off.** The headphones, S/PDIF and USB audio stay off until their pins have been measured on
a board (`dsp-protocol.md` §3). The settings list each of them with "Off" and "Not yet measured on a real
unit". Nothing on the unit or in the editor protocol turns them on.

**Sounds that are too loud.** Whatever a preset does, the outputs never get above 95 % of full scale. A
preset that is only turned up very far is limited without a message: while its peaks are pressed down by
more than 6 dB, LIMIT stands beside the tempo and on the sound that adds most to the level.

A sound can get out of control, such as a delay whose repeats grow without end. Far above every level that
a preset needs the unit bypasses this sound, says "NAME became too loud: bypassed", and the rest is at its
level again within about 0.1 s. One sound alone never silences the rest, because it is muted at once. Only
several that are very loud together can get the whole mix out of control: the outputs then go silent for as
long as it takes to find and bypass one of them. Below these levels a sound is only limited.

A sound that grows slowly is found by its growth. While the guard holds the output down, the unit compares the
loudest moments of sections of two seconds: a sound that is more than 18 dB over full scale and has gained at
least 0.5 dB in each of eight steps in a row, without what its input gained, and gains in the later four at
least 90 % of what it gained in the first four, is bypassed. That takes 18 s or more. One that levels off is
left alone, and so is one whose freeze or hold switch is on (`[hold:1]` in its source). The numbers come from 63
levels of loops, delays and a reverb that were measured on the simulated DSP.

A loud sound that ends by itself is not bypassed, and the limiter then lets go slowly, by about 1 dB in
11.5 ms. After 20 dB too much the rest is back after half a second. After a sound at the edge of a bypass it is
silent for more than two seconds.

The sound that is named is not always the cause. One with much gain behind the sound that grows gets too
loud first and is bypassed first; the other follows when it gets there itself.

A bypassed sound has a warning sign in the chain, and the light of its footswitch is off. The player gets it
back by turning it on, with the footswitch or in the menu: it starts afresh, with nothing left of what rang
in it. If it makes trouble again, choosing the preset again loads it anew. When the outputs have shut again
after three openings in a row, less than 10 s each, they stay silent; the message for this stays until
another preset plays, or the same one is chosen again.

Footswitch 1 held at power-on starts without the library: no file of it is read, so that neither a sound nor
a file that stops the unit can do it again. "Turn the sounds on", in the menu and on the library's page,
reads it. Otherwise the file can be deleted with a computer, over the USB drive.

A sound that a processor refuses is left out, and the rest of the preset plays. The sound stays in the preset,
its place says "A sound processor refused it", and it is tried again when a preset is chosen or with
"Try this sound again" among its actions.

A processor that fails its self-test, for its link or for too little memory, gets nothing to play: "No sound:
processor 1 failed its self-test" stays on the page of the preset. Too little memory for the looper alone is a
message only. An engine image with a wrong checksum is not started.

**How loud the unit is.** Nobody has measured the outputs of a real unit yet. So two things keep it quiet, and
only the player changes them: no preset, no MIDI controller, no file and no command of a computer does.
- The *volume* is the first line of the menu (knob 6, 1 dB a click, −60 to 0 dB; −60 is silence). It is a factor
  of 0 to 1 behind the output guard, so it can only turn down, and what a sound does before it changes nothing.
  It belongs to no preset: loading one, also one that fails, leaves it. While it has never been set, it is −30 dB with full level at the outputs, which is a choice and no
  measurement, and 0 dB with the outputs held low.
- The *output level* in the settings: a DSP holds its outputs 42 dB low until it is told otherwise at its
  start. **It is locked for now**: "Full" says "Full level is locked: a known fault can
  make a loud crackle", and a stored "full" has no effect. After a start of DSP 2 its output can be one word off,
  with samples near full scale behind the guard and the volume (seen in the simulator). Only a build for the
  simulator can open the lock. Without the lock: "Full" asks first. Then the volume goes to −30 dB if it is above, and only after that the DSPs start again with
  full level.
After each start of DSP 2 the sound comes in within a second. Until then the DSP is silent, and also when it finds
that something wrote over the volume: "A sound has damaged the volume: it comes in again". When its port to the converters lost its place: "The outputs were out of step: the sound comes in again",
and after eight new starts, when it stays silent: "The outputs do not stay in step: switch the unit off and on". The title bar says "Output held low", or the
volume when it is below −20 dB, so that nobody looks for a broken cable. A reset makes the unit quiet again.

**Finding the pedals.** Which input of the converter belongs to which pedal is not measured, and nothing is
assumed: at first no pedal does anything. Settings, "Pedals", "Find pedal 1": leave the pedal alone for a second,
then move it from heel to toe and leave it there. The input that moved is taken, with the direction and the range.
Refused with a reason: nothing moved within 20 s, two inputs moved, the pedal went back, the input belongs to another
pedal. An input that jumps although nobody touches it is not used. The volume knob is found in the same way; it
moves the volume only after it has come by the present value, or when it is turned down below it, so that the
volume never jumps up. The menu, full level and a backup that is put back take the volume from the knob again.
The unit stores where the knob has left it a second after it is still. The page shows the raw
readings for a measurement.

**The EXT AMP jack.** The jack is an input for a pedal or two contacts for an amplifier, and the unit cannot
tell what is plugged in. At first it is a pedal's: a footswitch with the function "Ext amp" closes nothing and says
so. "EXT AMP jack" on the page of the pedals makes it an amplifier's; back at "Pedal" both contacts open.

**A sound that may no longer play.** When a sound is deleted or held back, or it is taken back that it is
allowed, the processors that have run it since their last start are started again, also when another preset
plays: a sound can have changed what stays in their memory. That is up to 0.7 s of silence. A sound that
has not run there costs nothing.

**Limits of the library.** Titles are cut to 48 characters. A file with more than 24 KiB for its controls is
not used. A file that would take the list of the library over 512 KiB of memory is not used, and the library
says so. A sound has at most 128 ready-made settings: with more it says "The sound has too many ready-made
settings", and a file with more than 24 KiB of them is refused, by the studio and the tools too. A preset
whose sounds need more than 96 KiB for their controls is refused: "The sounds have too many controls".

When a processor stops, it is started again and the preset comes back by itself. The processor says after
its start in which sound it stopped: that sound is held back, and the message names it. When it does not
know, the sound that was added last is held back.

**A preset that keeps failing.** When a processor stops three times within a minute with the same preset and
no single sound is to blame, this preset plays without its effects: the guitar is heard as it is, and
"'NAME' keeps failing and plays without effects" stands on the screen for 10 s. For so long footswitch 1 is
"Try again"; later the menu has "Try the effects again". When that fails too, the preset stays without
effects until its sounds change or the unit is started again. After a new start one stop is enough. All
other presets keep their effects.

When the three stops came with several presets, the sounds are off for all: the title says "Sounds off", and
footswitch 1 or "Turn the sounds on" in the menu brings the sounds back, also after a start without them.
The sounds that played at all three stops stay out until the player allows them in the library; the message
names them.

When a processor fails without any effects too, the unit does not start it for ever: it says that no sound
is possible and waits. The next preset that the player chooses is one more try.

A sound that the unit has and leaves out keeps its place and its sign, grey and with the word "off". A
question mark is only for a sound that is not on the unit.
