# Host firmware: USB device (M0)

Code: `host/crates/ohfw-proto/src/{usb,msc}.rs` (descriptors, control requests, mass storage),
`host/fw/m0/src/main.rs` (device), `host/fw/m4/src/usbside.rs` (M4 side).

## 1. Identity

VID 0x1209 (pid.codes, for open-source projects) with test PID 0x0001 until the project
registers its own (the owner decides). The test PID is for
private tests only: an ID of its own has to be there before any image is handed out. bcdDevice 1.00 normal, 1.01 drive
mode. Strings: "open helix project", "open helix LT", serial as 10 characters (spec 08 §2
style; 0 until the serial's location is known, spec 11 §2). The firmware does not present the
vendor's 0e41:424a: its host software would talk to interfaces that are not there.

## 2. Normal mode (high speed)

| IF | function | endpoints |
|---|---|---|
| — | IAD: IF 0–3 one audio function (UAC2) | |
| 0 | audio control: clock 0x10 internal fixed 48 kHz (CUR/RANGE/VALID answered), USB-streaming in → line out, line in → USB-streaming out, 8 channels each | |
| 1 | audio streaming OUT, alt 1: PCM 8 ch, 4-byte subslots, 24 bit | 0x03 iso async 224 B every microframe |
| 2 | audio streaming IN, same format, implicit feedback for 0x03 | 0x83 iso async 224 B |
| 3 | MIDI streaming, one cable (embedded/external jacks each way) | 0x04 bulk OUT, 0x84 bulk IN |
| 4 | editor protocol, vendor FF/48/01 | 0x05 bulk OUT, 0x85 bulk IN |

BOS: WebUSB platform capability (vendor code 1, no landing page) and Microsoft OS 2.0 (vendor
code 2: WINUSB on interface 4 with our DeviceInterfaceGUID), so browsers can claim the editor
interface without a driver. Full speed: MIDI (IF 0) and editor (IF 1) only.

Audio channels: playback 1–2 monitor input, 3–8 reamp/aux; capture 1–2 main mix,
3–4 dry DI, 5–8 stems. The M0 moves iso packets between USB and I2S0 (spec 05 §3) — the I2S0
side is not modelled in the simulator yet (its net ends on no model), so capture sends
silence and playback is discarded until it is; descriptors, alternate settings and the iso
endpoint cycle are in place.

USB MIDI: packets from 0x04 go to the M4 (mailbox MIDI_IN) and through the same parser and
router as DIN; packets for the computer come from the M4 (MIDI_OUT) and leave on 0x84. A
message goes out whole or not at all: what is longer than the queue of the M0 or the ring of the DIN socket waits
on the M4 (`ohfw_app::outbox`), and clock messages pass it.

## 3. Drive mode

Entered from the USB drive page or OHEP DRIVE_MODE: the M4 stops using the volume, the M0
disconnects and re-enumerates with one interface (class 08/06/50, bulk 0x81/0x01). SCSI:
INQUIRY, TEST UNIT READY, REQUEST SENSE, READ CAPACITY(10), READ/WRITE(10), MODE SENSE(6),
READ FORMAT CAPACITIES, START STOP UNIT, PREVENT ALLOW MEDIUM REMOVAL, SYNCHRONIZE CACHE,
VERIFY. Every READ/WRITE is bounds-checked on the M0 (`lba < sectors`, `count ≤ sectors −
lba`, 64-bit) and again by the BSP window (`USB_DRIVE`) on the M4, which does the eMMC access
(≤ 64 sectors per request through shared SDRAM).

## 4. Leaving drive mode, import

On START STOP UNIT with LoEj (eject) the M0 reports MSC_EJECT; the M4 re-enumerates normal
USB, mounts the volume and reads `/SOUNDS` (`.OHX`), `/IRS` (`.OHI`) and `/MODELS` (`.OHM`) again. Each file
goes through the check of an upload (`docs/editor-protocol-impl.md` §4): directory, CRC of every chunk,
header against parameters and code, signature, licence rule, at most 1 MiB. What passes is in the
library; the rest is listed on the library page and in LIBRARY_REFUSED with the reason, and never used.
The same happens at start. The check takes a piece of a file in each pass of the main loop, so the
unit can be played meanwhile; the sound is made by the DSPs and does not depend on it.

The computer sees the volume only (`USB_DRIVE`), never the stores or the firmware partitions.
