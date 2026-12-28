# Preset, song and settings format, and where they are stored

Our own format for the open firmware (owner decision ADR-FW-OWN-PROTOCOLS). It is unrelated to
the original firmware's preset files (spec 09 §4): the open firmware never reads or writes the
original user volumes. Code: `host/crates/ohfw-app/src/{preset.rs,format,pjson}` (model, encoding, JSON),
`host/crates/ohfw-store/src/slots.rs` (slot store), `host/fw/m4/src/storage.rs` (eMMC windows).

## 1. Where

All storage lies inside the USB-drive region of open-helixlt-sounds `docs/usb-drive.md`
(`0x222000–0x2A2FFF`, the largest gap of the spec 09 map, claimed only after a uniformity check
of the whole region). Inside it:

| window (BSP `emmc_map::SectorWindow`) | sectors | use |
|---|---|---|
| `FW_STORE_B` `0x222001`, 0x7FF sectors | 2047 | area of the store |
| `USB_DRIVE` `0x222800`, 0x7F800 sectors | 522 240 | FAT32 volume of the USB drive mode (the library: `/SOUNDS`, `/IRS`, `/MODELS`) |
| `FW_STORE_C` `0x2A2000`, 0x7FF sectors | 2047 | area of the store |
| `FW_STORE_A` `0x2A2800`, 0x7FF sectors | 2047 | area of the store; the one that a new unit uses |

No area of the store is ever exposed over USB. Every access goes through `BoardEmmc::*_window`
with one of these named windows; the write policy is set to exactly that window for the
duration of each write (`storage::Win`). No firmware code path names a raw LBA. The area above
`0x3B7607` is not used (spec 11 §2 lists it as a candidate location of per-unit data).

First start: `drive::check` finds no valid drive descriptor, `drive::claim` reads all
0x81000 sectors and requires one fill value (0x00 or 0xFF), writes both descriptors and
formats the FAT32 volume (usb-drive.md §3–5). Any other content: nothing is written, the
firmware plays without a store (§2) and says so on the console. Then area A becomes an empty store.

## 2. Slot store

The three areas are equal: one holds the store (settings, presets, songs), one may hold a backup of it, one is
free (§2.1). Sector 0 of an area says what it is for, and sector 2041 says the same:

| offset | size | field |
|---|---|---|
| 0 | 8 | `"OHSTORE\0"` |
| 8 | 4 | layout version (3) |
| 12 | 4 | number: of two areas with the same role the one with the higher number counts |
| 16 | 4 | role: 0 the store, 1 the backup |
| 20 | 4 | slots in use when this was written |
| 24 | 4 | presets among them |
| 508 | 4 | CRC-32 (zlib) of bytes 0–507 |

Blocks of 8 sectors (4 KiB) follow sector 0, 255 of them for 163 slots. A block names the slot it belongs
to and is written in one multi-block write:

| offset | size | field |
|---|---|---|
| 0 | 4 | data length (1 … 4076) |
| 4 | 4 | sequence number |
| 8 | 4 | slot |
| 12 | 4 | CRC-32 of the data |
| 16 | 4 | CRC-32 of bytes 0–15 |
| 20 | ≤ 4076 | data |

Read: of the blocks of a slot that have valid CRCs, the one with the highest sequence number is the
content. Write: into a block that no slot needs, with a higher sequence number, so the previous file
stays until the new one is whole. A write torn by a power cut fails its CRCs and changes nothing.
Since the block written is another one each time, wear spreads over the window.

| slot | content |
|---|---|
| 0 | global settings (`OHGS`) |
| 1–128 | presets 1–128 (`OHPR`) |
| 129–160 | songs 1–32 (`OHSG`) |
| 161, 162 | the first 128 and the other sounds that the user has allowed (`OHAL`) |

Release of the drive region (usb-drive.md §4) erases both stores: offer an export first.

### 2.1 The backup

Settings → Back up copies the store into the free area as the new backup; "Restore the backup" copies the backup
into the free area as the new store. A copy (`ohfw_store::kept`) goes on in small steps while the unit plays: in a
pass of the main loop it writes one sector or reads one block.

1. Only for a restore: all blocks of the backup are read. What is damaged in it stays as it is in the store, and the
   message says how many slots that are. When nothing of it can be read, nothing happens but a message.
2. Both marks of the free area are emptied, then its blocks, then every slot in use is copied.
3. All of the copy is read back: each block has to name its slot, its number and the checksum of its data as they were
   written. That the eMMC says "written" is not enough.
4. The mark is written into sector 0, with a number higher than any before, and read back. This one sector switches
   over: until it is whole, the store and the previous backup are what they were. Sector 2041 follows.
5. The area that the copy replaces, the store or the backup of before, is emptied: its marks, then its blocks. Saves
   are taken again from step 4 on, and another copy may begin; it empties its area itself.

A copy that is cut therefore changes nothing, and the next start has nothing to do. The same holds when a read fails, when something reads back as something else, or when eight writes in a row are refused: the copy ends, and the unit says that nothing has changed. While the backup is
put back, nothing is saved, and a save says so.

A backup holds what was stored when it began. What is saved, or stored and deleted by a computer, while it is written
goes to the store alone: the content of a slot from before is kept in memory until it is copied. A reset waits until
the copy has ended, and so does a second copy; the unit says so. When the unit has fewer presets than the backup
that a new one would replace, it asks first and names both numbers.

At the start:

- Of two areas marked as the store, the higher number counts, and with the same number the first one (A, B, C).
- When none is marked as the store, an area without a mark that holds slots is used, the one with the most, and of two
  with the same number the first; the unit says so. Another one that holds slots becomes the backup when there is
  none, so that it is not written over. When neither copy of a mark can be read, nothing is made anew.
- A block that cannot be read is left out and never written over. The unit says which preset or song is missing or
  old, when at least the first sector of the block can be read, and otherwise that one may be.
- An area whose mark is whole but has another layout version is never written. The unit starts with an empty store in
  a free area and says so; a backup then has no room. "Reset" gives these areas free.
- Without a store (the eMMC has not started, the region holds other content, neither a mark nor any block can be read)
  the unit plays, refuses each save, and its title bar says "Nothing is stored".
- Only when no area holds slots without a mark, a free area becomes an empty store. When there is a backup, the unit
  does not write its first preset but offers to put the backup back.

An access that the eMMC refuses is tried once more, and so is one whose block did not come: the controller reports that
after 0.33 s. A write is then made again with the same data at the same place, so a power cut between the two leaves the
old or the new preset. When a second block does not come within 5 s, or an access fails only after 0.4 s or more, the
eMMC has no answer: every access is refused for 5 s then, so that the controls work and the watchdog does not reset the
unit. The eMMC holds one pass for 2.4 s at most; the watchdog waits 4 s, and 5.5 s in a step of the start. After 1 s without
the main loop the DSPs fade to silence. When there is no answer at the start, the unit plays without a store until the
next one, as nobody knows what it has not read. The times are assumed (`ohfw_store::patience`).

A save that the eMMC refuses stays in the queue and is tried again. Until it is through, every other save is refused
with "Save failed". A computer that stores or deletes a preset gets its answer when the eMMC has the change.

A preset that is damaged, or of another format version, keeps its place: the list shows "(cannot be read)", and the
first SAVE there only asks. Settings that cannot be read start anew, with a message. A computer that stores a preset in
such a place replaces it: its program has to ask.

## 3. What a preset is

Three parts play at once and are mixed: **guitar** (0), **keys** (1) and **drums** (2). Each part
is a row of blocks (limits below); a block is one
sound module (open-helixlt-sounds `docs/sound-modules.md`) with its values. The first block of the
keys and drums parts is the instrument, the rest are effects. A part without blocks is silent and
costs nothing. The user never chooses a DSP: the host places the blocks from the modules' measured
cycles and code size.

A block refers to its module by **item id, module name and version**. When the id is not in the
library, or the block has none (all zero), the block is bypassed, shown as missing, and its values are
kept. Any file can claim the name of a module, so no other one takes its place by itself: the unit offers the
modules with the same name and major version, of each maker the newest, and the user chooses.

Limits: 12 blocks in guitar, 5 in keys, 5 in drums; 40 values per block; 8 snapshots with
together 96 values; 8 patterns of 32 steps and 8 lanes. Not all of that
fits a slot at once: 22 sounds with 12 values each, all snapshot values and eight full patterns do not. The
unit says so at the change that is too much ("Too large to save: remove a sound or a drum pattern"), and stores
no such preset, from SAVE or from the editor.

A **block address** is `part × 16 + place`.

## 4. File encoding

```text
magic[4]  u16 version (2)  u16 0  u32 body length  body  u32 CRC-32 of everything before it
body = { u8 tag, u16 length, length bytes }*
```

Little-endian integers, IEEE-754 binary32 floats; `str` = u8 length + UTF-8. Readers skip unknown
tags; every value is clamped to its range on load.

### 4.1 Preset (`OHPR`)

| tag | content |
|---|---|
| 0x01 | str name (≤ 24 characters) |
| 0x02 | f32 tempo BPM, u8 current snapshot |
| 0x03 (repeated) | module: 16-byte item id, str module name, u16 major, u16 minor, u16 patch. Blocks count these records from 0; a module used twice is stored once |
| 0x04 (repeated, in order) | block: u8 part, u8 module record, u8 flags (bit 0 on, bit 1 stereo), u8 n, n × f32 value by parameter index, u8 m, m × {u8 parameter, 16-byte item id, str name}: the impulse responses and models chosen |
| 0x05 | mixer: per part f32 level dB (−60…12), f32 pan (−1…1), u8 mute |
| 0x06 | keys: i8 octave (−3…3), u8 velocity curve (0 linear, 1 soft, 2 hard, 0x80\|v fixed v), u8 bend range (1…24 semitones) |
| 0x07 | MIDI source: u8 plays (0 nothing, 1 keys, 2 drums), u8 MIDI out channel (0 off, 1–16) |
| 0x08 (8) | snapshot: str name, 3 × u16 blocks that are on (bit = place), f32 tempo (0 = keep), u8 n, n × {u8 block address, u8 parameter, f32 value} |
| 0x09 | footswitches: 12 × {u8 function, u8 a, u8 b, u8 c}: 0 none, 1 toggle block (part a, place b), 2 hold parameter c of block (a, b), 3 snapshot a, 4 looper command a, 5 CC a on b off c, 6 EXT AMP contacts a, 7 tap, 8 tuner, 9 preset up, 10 preset down, 11 play / stop |
| 0x0A | pedals: 2 × {u8 kind (0 none, 1 parameter, 2 keys modulation, 3 part level), u8 part, u8 place, u8 parameter, f32 heel, f32 toe} |
| 0x0B | sequencer: u8 swing %, 8 × u8 note of each lane, u8 n, n × pattern number (the chain) |
| 0x0C (≤ 8) | pattern: u8 steps (1–32), u8 lanes used (bits), per lane used: u32 steps that sound, then one velocity (1–127) for each |

The lanes play General MIDI percussion notes until the player changes them: 36 kick, 38 snare, 42
closed hat, 46 open hat, 45 low tom, 50 high tom, 39 clap, 37 rim.

Snapshot values only list what differs from the block's own values: editing a parameter in one
snapshot freezes the previous value in the other snapshots (`Preset::set_value`).

The hidden tempo parameter of a module (flag bit 2 of `PARM`) keeps its place among the values but
is stored as 0 and never read: the engine writes it.

### 4.2 Song (`OHSG`)

| tag | content |
|---|---|
| 0x01 | str name |
| 0x02 | f32 tempo |
| 0x03 (≤ 64) | str label, u16 preset, u8 snapshot |

### 4.3 Settings (`OHGS`)

| tag | content |
|---|---|
| 0x02 routing | u8 flags (bit 0 DIN thru, 1 DIN→USB, 2 USB→DIN, 3 program change in, 4 clock in, 5 clock out), u8 control channel, u8 keys channel, u8 drum channel (0–15, 0xFF omni) |
| 0x03 pedals | 3 × {u8 input 0 to 2, u16 raw at the heel, u16 raw at the toe} (spec 10 §3.2) for pedal 1, pedal 2 and the volume knob, as the player found them; input 0xFF: not found |
| 0x04 ui | u8 brightness %, u16 last preset, u8 velocity curve, u8 metronome level %, u8 EXT AMP jack (1: amplifier, else pedal), u8 volume of the unit in dB below 0 (0 to 60, else never set), u8 output level (1: full, else held low). A backup that is put back changes neither of the last two |
| 0x05 (≤ 32) | 32-byte Ed25519 public key of a maker whose modules may be used |
| 0x06 (≤ 32) | a module that is held back because it stopped a DSP: 16-byte item id, u32 mark of its title, u32 mark of its module's name, first 8 bytes of its maker's key (zero: not signed). A mark is the CRC-32 of the letters and figures of the name in lower case, 0 when there are none |
| 0x07 (≤ 32) | u32 CRC-32 of the item ids of the sounds of a preset that kept stopping the DSPs |


### 4.4 Allowed sounds (`OHAL`)

One record 0x01: the item ids of the modules that the user has allowed, 16 bytes each. There are 256 at most, as
many as the library has. A file that is damaged allows nothing: its sounds wait for the user again.

## 5. Preset JSON

The form in which presets travel over the editor protocol and are shared. It holds the whole
preset; writing it back changes nothing.

```json
{"v":1,"name":"Clean Room","tempo":120,"snapshot":0,
 "parts":{
  "guitar":{"level":0,"pan":0,"mute":false,"blocks":[
    {"module":"org.openhelix.drive.green","version":"1.2.0","item":"<32 hex digits>",
     "on":true,"values":[62,1250,-3.5,0,0,1],
     "data":[{"param":4,"item":"<32 hex digits>","name":"Bright 2x12"}]}]},
  "keys":{"level":-3,"pan":0,"mute":false,"octave":0,"bend":2,"velocity":"linear","blocks":[]},
  "drums":{"level":0,"pan":0,"mute":false,"swing":0,"chain":[0],
    "notes":[36,38,42,46,45,50,39,37],
    "patterns":[{"steps":4,"lanes":[[100,0,0,0],[0,0,90,0],[],[],[],[],[],[]]}],"blocks":[]}},
 "midi_source":{"plays":"keys","channel":0},
 "snapshots":[{"name":"Verse","on":[["guitar",0]],"tempo":0,"values":[["guitar",0,2,-6]]}],
 "footswitches":[{"do":"block","at":["guitar",0]},{"do":"hold","at":["keys",1],"param":7}],
 "pedals":[{"do":"param","at":["guitar",0],"param":2,"heel":0,"toe":1}]}
```

- `values` are by parameter index (the order of `PARM`), in the parameter's own unit; `null` at a
  tempo parameter. Missing values at the end take their defaults.
- `stereo`, `true` in a block: a drive or an amplifier runs for each side of a stereo signal and not on
  their mean. It is left out when it is false, and kept where it has no effect.
- `item` says which module plays. Without it the block stays without a sound until the user chooses one of that name.
- `velocity`: `linear`, `soft`, `hard` or a number 1–127 (fixed).
- `data` are the impulse responses and models chosen, by parameter (flag bits 3 and 4 of `PARM`);
  `name` is shown while the item is missing.
- `notes` is the note of each of the eight lanes; `lanes` hold a velocity per step, 0 = rest, and an
  empty list for a silent lane.
- `midi_source.plays`: `null`, `"keys"` or `"drums"`; `channel` 0 = not sent out, else 1–16.
- A snapshot lists the blocks that are on; without `snapshots`, all eight equal the stored state.
- Snapshots with together more than 96 `values` of controls that are there are refused, with the reason.
- `footswitches` (by number, up to 12; FS6 and FS12 are the unit's own) `do`: `none`, `block`,
  `hold`, `snapshot` (`n`), `looper` (`n`), `cc` (`cc`, `on`, `off`), `tap`, `tuner`,
  `preset_up`, `preset_down`, `ext_amp` (`n`, 1 tip, 2 ring, 3 both), `play`. Without the list the unit assigns the first
  ten blocks.
- `pedals`: `none`, `param`, `keys_mod`, `level` (`part`); `heel` and `toe` are positions 0–1 on the
  control's scale.
- Unknown keys are ignored. Only `v` and `parts` are required; a part left out is empty.

A module may bring presets of its own (chunk `PRES`, the same JSON as `name.presets.json` in
open-helixlt-sounds). The unit offers them in the module's screen; one sets the values of that block
only.

## 6. First start

The firmware holds no sounds. A new store gets one preset without sounds, with two drum patterns to
start from, and one song. Presets for the sound library travel with it as preset JSON.
