# Diagnostics of the rescue image

Read-only information over the message pipe (bulk 0x01 / 0x81, spec 08 §6), beside the update service. Reader:
`cargo run -p ohfw-diag -- [--usbip ADDR] COMMAND` in `host/`; this public version opens no unit on real USB and stops
without `--usbip` (`OPENS_A_UNIT` in `host/tools/ohfw-diag/src/main.rs`). Code:
`host/crates/ohfw-rescue/src/diag.rs` (requests, checks), `port.rs` (stream), `host/fw/rescue-m4/src/diagnostics.rs` (answers).

## Which firmware

The rescue image has the USB id 1209:0001 and bcdDevice 1.02 of the update mode of our other firmware, but the product string
**`open helix LT rescue image`** (`diag::PRODUCT`) instead of `open helix LT`. The exact build is in operation 1.

## Stream

Open a stream to device port **0x03F8**. There is no service selection: request and reply bytes follow at once. There is one stream; a new open
takes its place. Accepting it ends the 60 s limit of the image like any other stream.

All words are little-endian, 32 bits. One request at a time: the next is read when the reply is out.

| request | |
|---|---|
| word 0 | operation |
| word 1 | sequence number, returned |
| words 2-4 | arguments a, b, c; unused ones 0 |

| reply | |
|---|---|
| word 0, 1 | operation and sequence number of the request |
| word 2 | status |
| word 3 | bytes of the payload that follows |

Status: 0 ok, 1 unknown operation, 2 bad argument, 3 refused: a partition is open for writing (every operation), or record 0 is
known not to be valid (operations 7 and 8, which read outside RAM and the card), 4 the card cannot be brought up or read,
5 the loader's flash cannot be read without changing a register, 6 two reads of the loader's flash differ. The payload is empty unless the status is 0.

## Operations

| op | arguments | payload (words) |
|---|---|---|
| 1 hello | | protocol version 2; signs of the last reset (bit 0 watchdog flag, bit 1 SRAM marker); vendor start: 0 not tried, 0x100 a sign could not be cleared, else the reason below; ms since the start; starts of the M0; M0 fault: 1 if recorded, then PC, LR, status; 64 bytes build text: `rescue`, the whole commit, `+` if files were changed; 32 bytes SHA-256 of the image as built, before packaging writes the vendor's constants into it (`ohfw-xtask rescue` prints it), zeros if not packaged; the core clock in Hz; 1 if it was measured, 0 if the measurement gave nothing possible and 204 MHz were assumed |
| 2 entry | a byte offset, a multiple of 256 below 4096 | 256 bytes of the entry block |
| 3 headers | | per record 0-15: 1 if readable, magic, version, CRC-32, size |
| 4 crc | a record, b byte offset (multiple of 512), c CRC-32 so far (0 at first) | bytes covered (at most 512 KiB), CRC-32 so far, size and CRC-32 of the storage header |
| 5 card | | OCR, CID (4), CSD (4), addressing, sectors, as read when the card was brought up |
| 6 copies | | records 0 and 1: state (0 valid, 1 invalid, 2 unreadable) and why a write is refused; 1 if record 0 carries our tag; 1 if record 1 is the vendor image this image was packaged with; 1 if the addressing is proven |
| 7 pins | | P1_1, P1_2, P2_8, P2_9: pin register, level now (no level while the pin's input buffer, bit 6, is off) |
| 8 loader | a flash offset, a multiple of 256 | 256 bytes, read twice and compared |
| 9 unlock | a = 0x4B4C4E55 | none |

Refusal of a write (also word 5 of command 4 of the update service): 0 none, 1 the other copy is not valid, 2 record 1 is kept as the way back, 3 no host
copy can be read, 4 the addressing is not proven, or the watchdog's time is protected and too short for the card.

Operation 9 is the only one that changes anything: in the next update session record 0 may be written although no host copy can be read. A session that is
there already, operation 6 before the next one, and the time after it or after a reset of USB still get refusal 3. It does not replace the proof of the addressing. A new SET_CONFIGURATION counts as a reset: the USB/IP client of `hxupdate`
sends one when it connects, so there the unlock and the update must share one connection: `ohfw-diag --usbip ADDR unlock PACKAGE`.

Operations 3 to 6 bring the card up if nothing has yet. Operation 6 reads both host copies completely and can take some seconds.

Reasons of a failed vendor start: 1 not packaged, 2 clock, 3 SDRAM, 4 card, 5 storage header, 6 storage CRC, 7 image header, 8 image CRC, 9 section
chain, 10 section address, 11 sections overlap, 12 entry, 13 an image of ours, 14 no room to stage it.

## Entry block

State saved by the first instructions, 1024 words: 0-11 R0-R11 (R12 is not kept), 13 LR, 14 xPSR, 15 PRIMASK, 16 BASEPRI, 17 FAULTMASK, 18 CONTROL, 19 MSP,
20 PSP, 21 VTOR, 22 CPACR, 23 CCR, 24 SHCSR, 25 MPU_CTRL, 26 SYST_CSR, 27 DEMCR, 28 DWT_CTRL, 29 the watchdog's MOD, 30-33 the marker words, 34 the clocks that ran
at the snapshot (bit 0 always set, 1 CREG, 2 SCU, 3 GPIO, 4 EMC, 5 SPIFI),
35-36 and 37-38 the enabled and the pending interrupt lines, 39 ICSR, 40-41 the watchdog's time and count (3 MHz), 42 is 1 if the MPU protects the flash interface and the OTP,
43 SCR, 44 RESET_ACTIVE_STATUS1 (bit 24 is 0 if the M0 was held);
64-223 the loader's hand-over area 0x10080000-0x1008027F; from 224 on the registers of `diag::SNAPSHOT`, read when the service started. A block whose clock was
off is not accessed: its words are zeros and the bit of its clock is 0.
