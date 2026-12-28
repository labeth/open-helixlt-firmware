# Editor protocol: messages of the device

The device side of OHEP v1. Frames and transports are those of open-helixlt-sounds
`docs/editor-protocol.md` §1 and §2; the messages are those below. Code:
`host/crates/ohfw-proto/src/ohep.rs` (frames), `host/crates/ohfw-app/src/editor/` (messages),
`host/fw/m0/src/main.rs` (USB transport), `host/fw/m4/src/usbside.rs` (M4 glue).

## 1. Transport

USB vendor interface found by its class triple FF/48/01 (interface 4 at high speed, 1 at full
speed; `docs/host-usb.md`), bulk OUT 0x05 / IN 0x85, max packet 512 / 64. One frame per
transfer: the M0 arms one OUT transfer of 20 KiB into the shared SDRAM buffer `EDITOR_RX`; the
transfer ends with the frame's short packet (or ZLP), the M0 passes the length to the M4
(mailbox `EDITOR_RX`), and re-arms only after the M4's `EDITOR_RX_DONE`. Responses and events
go through `EDITOR_TX` the same way, and the M0 reports when the computer has taken one
(`EDITOR_TX_DONE`), so the M4 never writes into a frame that is still being sent.

**One request at a time.** UPLOAD_END, PRESET_PUT, PRESET_DELETE, PRESET_LIVE and PRESET_SELECT take more than one pass of the unit's main loop; the answer comes when the work is done, and events may come before it. A
client waits for the answer before the next request. Over USB a frame sent early stays in the transfer
buffer until then; where it does reach the editor it gets error 3.

Types: little-endian integers, `str` = u16 length + UTF-8, `bytes` = u32 length + bytes,
`list<T>` = u16 count + items, `id` = 16 bytes. `→` request, `←` response.

## 2. Connection

| type | name | payload |
|---|---|---|
| 0x0001 | HELLO | → `u16 version, u32 max_frame, str client` ← `u16 version, u32 max_frame, str device, str firmware, str serial, u32 capabilities, u8 dsp_count, u32 module_abi, u16 modules_max` |
| 0x0002 | PING | → `bytes` ← the same |
| 0x0060 | DRIVE_MODE | → `u8 enter` ← nothing; the unit then re-enumerates as mass storage |

`max_frame` = the client's value clamped to 4096 … 20 480. Capabilities: bit 0 presets, 1 live
parameters, 2 sound modules, 3 meters. Bit 4: safe start, no user
modules are loaded.

Errors: `u16 code, str message`: 1 unknown type, 2 bad payload, 3 busy, 4 no such item or slot,
5 storage full, 6 verification failed, 7 licence refused, 8 transfer error, 9 not supported
(an upload: a model that the unit cannot play),
10 DSP overload.

## 3. Library

The library holds sound modules (item kind 8, `.ohx`, folder `/SOUNDS`), impulse responses (2,
`.ohi`, `/IRS`) and neural models (1, `.ohm`, `/MODELS`), one file each and at most 256 together.

| type | name | payload |
|---|---|---|
| 0x0010 | LIBRARY_LIST | → `u16 first` ← `u16 total, list<item>`: as many from number `first` on as fit a frame |
| 0x0012 | ITEM_DELETE | → `id, u8 force` ← `u8 deleted, list<{u16 slot, str name}>`: with `force` 0 an item that presets use is not deleted (`deleted` 0) and the list says which; the preset being edited counts, as slot 0xFFFF when it is not stored with the item |
| 0x0013 | ITEM_READ | → `id, u32 offset, u32 length` ← `u32 size, bytes`: the file itself (at most 16 KiB a time) |
| 0x0014 | ITEM_ALLOW | → `id, u8 again` ← `u8 waits, u8 why`: use this one file (not the others of its maker). When it was held back, or has the name of a module that was, it goes on waiting (`waits` 1) unless `again` is 1: the user has read that and says yes. `why` tells both facts in any case: bit 0 this file was held back, bit 1 another one with its name was. Allowing twice is no error; without `again`: BAD_PAYLOAD; no room in the list: STORAGE_FULL. Deleting an item takes its allowance away |
| 0x0015 | LIBRARY_REFUSED | → nothing ← `list<{str file, str reason}>`: files on the drive that are not used, and why |
| 0x0016 | SPACE | → nothing ← `u32 free_bytes, u32 largest_file, u32 cluster_bytes, u16 items_free, u16 presets_free`: what the unit still takes |
| 0x8010 | LIBRARY_CHANGED (event) | nothing: list again (USB drive ejected, scan finished, uploaded item in the library, item deleted or preset saved on the unit, presets reset or put back from the backup) |

`item` = `id, u8 kind, u32 size, u16 flags, str name, str module, str version, u8 class,
u8 n_in, u8 n_out, u8 n_params, u16 events, u16 emits, u32 cycles, u32 code_words48, u32 state_int,
u32 state_ext, u16 uses`

- For impulse responses and models `module` and `version` are empty and the numbers after them 0,
  but for `cycles`: what the item adds to a module that plays it (`soundpack::limits`).
- `flags`: bit 0 may be redistributed, 1 experimental (`MXHD` flag bit 0), 2 signed and the signature
  is right, 3 the module is kept but not used until ITEM_ALLOW: it is not signed, its signing key is not known to
  this unit, or a module of its name is held back, 4 held back after a DSP stop, 5 the file carries its source (`SRCF`), 6 large: it needs
  a DSP to itself, 7 it needs the whole unit, 8 unfinished (`MXHD` flag bit 3), 9 it waits because a module of its
  name was held back.
- `cycles` is the larger of `cycles` and `cycles_bound` of `MXHD`, 0 when an experimental module gives
  no figure; `code_words48` is that of its larger image; `uses` counts stored presets and the one
  being edited.
- SPACE: `free_bytes` is what is free on the USB-drive volume, wherever it lies: a file may lie in pieces.
  `largest_file` is the largest file that the unit would take now, 1 MiB at most, and 0 when no item is free.
  A file takes whole clusters of `cluster_bytes`. The items of all kinds share 256 places. A stored preset takes
  one of 128 places and nothing from the volume.
- A set of files fits when the sizes, each rounded up to whole clusters, are together at most `free_bytes`
  less 3 clusters (each of the three folders may grow by one), the items that the unit does not have yet are at
  most `items_free`, and the presets for free places at most `presets_free`. It is a forecast: the computer may
  write to the drive in between.
- SPACE reads the whole FAT, 4 sectors a pass, which takes about half a second. Error 3 while the computer owns the
  drive or the library is being read.
- What a module looks like (`UIJS`, `PARM`) and who signed it (`SIGN`) is in the file: ITEM_READ.

## 4. Uploads

| type | name | payload |
|---|---|---|
| 0x0020 | UPLOAD_BEGIN | → `u8 kind, u32 size, u8[32] sha256, str filename` ← `u32 transfer, u32 chunk` (16 KiB) |
| 0x0021 | UPLOAD_DATA | → `u32 transfer, u32 offset, bytes data` ← `u32 next_offset` |
| 0x0022 | UPLOAD_END | → `u32 transfer` ← `u16 flags, id`: the new item and its flags (§3) |
| 0x0023 | UPLOAD_ABORT | → `u32 transfer` ← nothing |

- At most 1 MiB a file. The device looks for free clusters on the USB-drive volume, which need not
  follow each other, and writes the data there without allocating them: until UPLOAD_END nothing on the
  volume changes, so a power cut or an abandoned upload leaves the volume as it was.
- UPLOAD_BEGIN is answered when there is space. The search reads the FAT, 4 sectors a pass: about half a
  second when the free clusters are at the end of the drive. While a deleted file still takes space it waits,
  and then begins anew.
- Offsets must be contiguous. A chunk the device already has is answered with the next expected
  offset and otherwise ignored; a gap or an offset past the size is error 8.
- Resume: UPLOAD_BEGIN with the same size and SHA-256 while that transfer is open answers the same
  transfer id; an empty UPLOAD_DATA at offset 0 returns the next offset.
- UPLOAD_END: the device reads the file back in 2 KiB pieces, one a pass, and checks the SHA-256, the
  container (directory, every chunk's CRC, sizes), `MXHD` against `PARM`, `UIJS` and the `DSPX`
  headers, the abi and the signature (error 6), and the licence rule (error 7). The message says what
  is wrong. Then it writes the FAT chain, a sector a pass, and the directory entry last.
  A folder that is full grows by a cluster, up to 64; without one the answer is error 5, and nothing was changed.
  On a damaged drive, where the folder has no cluster of the drive or its chain has no end, the answer is error 8.
  Both answers come only here, after the whole upload: its data lies in free clusters, where it does no harm.
  An item that is already there is answered with its id and stored once.
- UPLOAD_DATA is answered when the piece is written, 1 KiB a pass, so that notes and switches do not wait.
- A deleted file is gone at once, and its clusters become free in the passes after it. The drive goes to the
  computer when that is done.
- One upload at a time: another UPLOAD_BEGIN gives the open one up. Error 3 while the computer owns the
  drive or the library is being read, 5 when the library or the drive is full.

## 5. Presets

| type | name | payload |
|---|---|---|
| 0x0030 | PRESET_LIST | → nothing ← `u16 current, u8 edited, list<{u16 slot, str name}>` |
| 0x0031 | PRESET_GET | → `u16 slot` (0xFFFF: the one being edited) ← `str json` |
| 0x0032 | PRESET_PUT | → `u16 slot, str json` ← `load` |
| 0x0033 | PRESET_SELECT | → `u16 slot` ← `load` |
| 0x0034 | PARAM_SET | → `u8 part, u8 block, u8 param, f32 value` ← `f32 value` as set (clamped). Error 4 for a tempo parameter and for one that chooses an item: that travels in the preset |
| 0x0035 | PRESET_LIVE | → `str json` ← `load`: plays and edits it, without storing |
| 0x0036 | BLOCK_SET | → `u8 part, u8 block, u8 on` ← nothing |
| 0x0037 | PRESET_DELETE | → `u16 slot` ← nothing. Like PRESET_PUT it is answered when the eMMC has the change, and with BUSY while the unit puts its backup back |

The JSON is that of `docs/preset-format.md` §5. `load` = `u16 permille[2], list<str>`: the
estimated load of each DSP and what is wrong with the preset in words (missing modules, too much
for the DSPs), empty when all is well. A preset that does not fit the DSPs is stored, but it
does not play: PRESET_LIVE and PRESET_SELECT of one answer error 10 and what played before goes on.
PRESET_LIVE and PRESET_SELECT are answered when the modules are read and the DSPs get them; the sound
changes a few milliseconds later.

## 6. Meters and trouble

| type | name | payload |
|---|---|---|
| 0x0050 | METER_SUBSCRIBE | → `u16 interval_ms` (0 = stop, at least 50) ← nothing |
| 0x8050 | METER (event) | `2 × {u16 load permille, u16 peak permille}, list<{u8 part, u8 block, u8 meter, f32 value}>`; `meter` is the number of the meter in the module's `UIJS` |
| 0x8051 | TROUBLE (event) | `u8 what, u8 part, u8 block, str message`: 1 a module overran or gave no numbers and is bypassed, 2 a module was refused by the DSP (a whole-unit sound then gives way to the preset before it), 3 a DSP stopped and was restarted without a module, 4 a module became too loud and is bypassed |
