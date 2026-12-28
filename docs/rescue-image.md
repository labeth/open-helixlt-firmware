# Rescue image: update service and diagnostics only

Status: **Design revision 4 was agreed by three AI agents that reviewed it; no person has. In the second review of the code two found the state before the last review ready and one did not; the findings are fixed
here, and nothing written since is reviewed. Built and tried in the simulator only; not installable.** Of the additions made while building, A1, A3, A5 to A11, A15 and A17
are accepted by the three reviewers as they were in that review. **A2, A4, A12, A13 and A14 were open with one of them and are changed; A16 is changed and A18 to A23 are new.** §10 describes them all. Revisions 1 to 3 were refused by all three
reviewers; §9 lists what changed. Statements about a real unit are UNVERIFIED unless a spec says otherwise.

## 1. Purpose

The first host image of ours meant for a real unit: serve the update service (spec 08 §7), answer read-only diagnostics, and otherwise
give the unit back to the vendor firmware. No audio, DSP, panel, display, presets or drive region.

## 2. Install and way back

- **Install: record 0 only.** Record 1 keeps the vendor host image for as long as this image is in use. Records 2-15 are untouched and all
  16 version fields stay equal. If the resident loader refuses our image and falls back, the unit runs vendor firmware.
- Before the install `hxupdate` can check record 1 only by header and version. Diagnostics check its full contents right after the install
  and after every later vendor run (whether the vendor firmware ever rewrites a host copy by itself is unknown).
- Mode for the install: vendor normal mode, ended with cmd 10.
- **Way back, three ways:** (a) `hxupdate` writes the vendor's record 0 through this image; the tool must really send it, although it
  equals the baseline; (b) the vendor firmware, started by this image (§3) in normal mode, takes an update from any vendor tool; (c) a recovery
  path that needs no firmware.
- A complete package goes records 2-15 first, then the host copy that cmd 4 allows (word 5 = 0) before the other. When both are allowed,
  record 0 goes first, then record 1. Cmd 4 is asked again after the first host copy.
- **If neither host copy can be read, the unit takes record 0 only after an unlock, and unlock and update must use one connection.** A program that
  connects may set the USB configuration again, and that ends the unlock; the update is then refused as before, and nothing is written. In the simulator
  `ohfw-diag --usbip ADDR unlock PACKAGE` does both. For real USB there is no such command yet, and two programs one after the other are not tried there.
- The first start after the install may be the vendor firmware, if the vendor's own reset was a watchdog reset. The tool asks for a power cycle before it
  judges the install.
- `docs/safety.md` of open-helixlt stands: a path of kind (c) must have been tried on the unit first. Going ahead without one is a waiver that the
  owner gives explicitly, knowing §6.

### Why copy 0 alone, and what would change that (A10)

The SDK proposes the opposite order for a first image that is not the maker's (ADR-SDK-HXU-COPY0-WAITS, proposed): copy 1 first, and copy 0
only after a start has shown that copy 1 runs. Both orders keep one copy of the maker's image until the new one has started. They differ in
what they need from the loader, which nobody has read (W1 in the SDK's `docs/unknown-on-a-unit.md`).

- This image never replaces both copies. It is not a step to a whole firmware but the way back from one, and step 1 of §3 starts the maker's
  image from the card: that needs one copy that stays the maker's.
- It must run at every power-on to be of use. Written to copy 1 alone, it runs only if the loader prefers copy 1. If the loader prefers
  copy 0, which the simulator's model assumes, a unit would go on with the maker's firmware and the image would never start.
- The price: if the loader prefers copy 0, accepts our image and the image does not start, there is no way back over USB. With copy 1 first
  that unit would still start the maker's copy 0. The hang of a start before the watchdog is on is the same case.

| answer from the unit | what it means here |
|---|---|
| copy 0 is started; copy 1 when copy 0 is damaged | as designed; a power cut during a write of record 0 is harmless |
| copy 0 is started; nothing when it is damaged | copy 0 stays the only place where this image runs, but every write of it can cost the unit: not without a tried way of kind (c) |
| copy 1 is started; copy 0 when copy 1 is damaged | the image has to go to copy 1 and the maker's image stays in copy 0: the table of §4, the source of the vendor start and the install change places. As designed it would never start, which does no harm |
| copy 1 is started; nothing when it is damaged | the same, and the same price as in the second row |
| the choice depends on something else (a version, a counter, the kind of reset) | the design has to be looked at again; the start after a watchdog reset must still find this image |
| the loader refuses an image that is not the maker's | no install in either order |

How to learn it without a write: a copy of the loader, read over the debug port (W1). A try with a damaged copy is a write and comes last
(`first-trials.md` §0). Until then neither order is chosen, and `hxupdate` refuses the install.

## 3. Start-up

One idea: **every way out is a watchdog reset, and the start after a watchdog reset starts the vendor firmware.** It then always starts from a freshly
reset chip, in thread mode, with nothing of ours running.

0. First instructions: save the CPU registers and the loader's SRAM hand-over area, then set up our stack, RAM and vector table. Until the
   watchdog is on or step 1 has decided for the vendor start, nothing but RAM and the watchdog's flag is read. (A1: the watchdog's clock.)
1. **Was the last reset a watchdog reset?** Two signs, either is enough: the watchdog's time-out flag, and a marker of two fixed words with their
   complements in on-chip SRAM, outside every section, stack, start-up code and the hand-over area. The RTC block is not used anywhere in this image. If yes:
   clear both, read both back, leave the watchdog off, and start the vendor image from record 1 (below). If a sign cannot be cleared, or a clock, memory,
   card or image check fails, go on with step 2 and stay in the service without the 60 s limit. A fault or panic in this step clears the marker and
   resets the chip without the watchdog, so that the next start goes to step 2. (A5: the ways out after a failed vendor start.) The clock is measured first (A12, A19, A20, not reviewed).
2. **Watchdog on**, before any other peripheral is touched; then a snapshot of the clock, pin, EMC and SPIFI registers for diagnostics, each block only
   when its clock runs (A3; A11, interrupts that the loader left on; not reviewed: A2, a watchdog that already runs; A12, the measured clock; A19, the M0 and the sleep bits). A hang, fault, lockup, stalled bus or masked interrupt from here on ends in a watchdog reset, and so in the vendor firmware.
   Fault and panic handlers use the exit of step 5.
3. Pins: only outputs with a known safe level (DSP and panel resets held) and the footswitch select lines. Unknown pins, the SPIFI pins and
   GPIO0[11] stay as they are. `Board::take` is not used. Only the clocks needed are enabled.
4. USB, enumerated once, directly in update mode. (A18, not reviewed: the crystal.)
5. **Exit to the vendor firmware:** stop taking pipe traffic, USB off, M0 held, marker set, immediate watchdog reset. It runs when no stream has been accepted
   within 60 s (not reviewed: A4, when the marker is left out). Until a stream is accepted, and only after the first 5 s, footswitches 6 + 12 held in several equal scans do the same. The 5 s make sure that
   a false reading can never hide the service from a waiting tool.
6. eMMC is first touched in step 1 or when a client needs storage, never as a condition for USB. High speed at 8 bits first, then a slow
   fallback (1 bit, 12-20 MHz).
7. After a stream has been accepted, 10 minutes without traffic, with or without an open stream, lead to the exit of step 5.

**While record 0 is known to be open or not valid, nothing resets on purpose:** cmd 10 ends the session without a reply, steps 5 and 7 do not reset, and a failed
M0 is restarted by the M4. Only a hang or fault of the M4 itself still resets. A state that has not been read yet does not block the exit.

Every power-on therefore offers the service first, whatever the vendor start does afterwards. A normal vendor start costs 60 s while this image
is installed.

**Starting the vendor image** writes nothing. Read record 1 into SDRAM above all its section ranges, with that memory tested first; check
header, CRCs and sections there; reset the SD/MMC controller; run a small copier from the same region, outside every section; restore
the hand-over area and entry registers; jump as the loader does (spec 02 §4.2), with the M0 held, interrupts off and clear, MPU, SysTick and FPU state as at entry. Our
image leaves four things as the loader hands them over: the sleep bits of SCR (step 1 never writes them),
no interrupt line enabled or pending (all cleared here), PLL1 and the crystal running (step 1 writes neither). That the maker's firmware 3.80.0 needs them was learnt from it by
analysis; not verified on a unit. The entry block shows all four.
The memory layout is worked out from the owner's record 1 at packaging, which fails if there is no room, and checked again at run time. (A7: further
checks.)

## 4. Writes

- Code, stacks, heap and USB buffers are in on-chip SRAM, with small fixed read pieces. SDRAM is used only to load the vendor image.
- **Writes are enabled only after the addressing is proven** (not reviewed: A13, A14, A2)**:** the card is at least as large as the map, and at least three of the
  headers of records 2-15 are found at their mapped sectors.
- Each host copy is classed after retries, a card re-initialisation and the slow mode: **valid** (storage header, storage CRC and
  the image checks of spec 02 §4.1), **invalid**, or **unreadable** (header or data).
- **A host copy T may be opened if the other copy is valid, or T is invalid.**
- **In addition, record 1 is refused while record 1 is valid and record 0 on the card carries our update-service tag** (this image or a newer one). An invalid or unreadable record 1 may be
  repaired whenever record 0 is valid; the tool accepts only the known vendor image for it.
- Both unreadable: refused, until the client sends an explicit unlock on the diagnostics port, which allows record 0 only and
  is for the next update session alone, until that ends or USB resets (A8). It never replaces the proof of addressing.

| record 0 / record 1 | open 0 | open 1 |
|---|---|---|
| valid, with our tag / valid | yes | no |
| valid, other image / valid | yes | yes |
| valid / invalid or unreadable | no | yes |
| invalid / valid | yes | no |
| invalid / invalid | yes | yes |
| invalid / unreadable | yes | no |
| unreadable / valid | yes | no |
| unreadable / invalid | no | yes |
| unreadable / unreadable | after unlock | no |

  (`invalid / valid` and `unreadable / valid`: record 0 is repaired first, then the rows above apply.)
- One writer only, with the spec 08 §7.8 order. The header sector is read back after it is zeroed and after it is written.
- Records 0/1: the image checks run before the header is written. On failure the header stays zero.
- An open needs an accepted select directly before it. The descriptor's word count is bounded by the partition.
- Cmd 4 never ends the session: an unreadable or invalid copy is reported as such, with the reason for a refusal in word 5.
- Every transfer error, including the one reported after the last byte, is an error. Every wait has a time limit well below the watchdog's.
- End of session: the reply is sent completely (bounded wait), then the exit of step 5; the marker is set only if record 0 on the card still carries our tag. (Not reviewed: A4. A6: an unreadable record 0.)
- Header word 0x18 and the other constants come from the owner's vendor image at packaging time; packaging refuses 0. The image carries the
  update-service tag that the tool's gate looks for.
- Build checks on both the M4 and M0 programs: no semihosting, a non-empty M0, no panel ISP, EEPROM, SPIFI or OTP write code by symbol, CMD6 arguments from a
  fixed list. Two small MPU regions make the SPIFI and the OTP registers read-only for the M4; they do not cover the M0 or DMA.

## 5. Diagnostics

One stream on a fixed port outside the dynamic range. Refused while a partition is open, not merely because an old session never ended. While record 0 is known not to be
valid, the boot pins and the resident loader are refused too (not reviewed: A15).
Requests are small and bounded in time.

Version and build; entry state from step 0; the 16 headers; CRC of a partition in slices; card registers as captured at initialisation;
whether records 0 and 1 are the expected images; live boot pins (not the latched straps); the resident loader through SPIFI, 256 bytes a
request, only if its clock, pins and memory mode are as needed, read twice and compared.

USB identity: our own ID (owner decision 2026-11-30), `bcdUSB` 2.00. `hxupdate` learns to find it and names it "rescue image". (A9: the
product string, the exact build and the clocks in the answers.)

## 6. What stays unknown

Not removed by any simulator test: whether the loader accepts an image other than the vendor's, and what it does after refusing one; whether
it falls back to record 1; what it checks. If it neither starts our image nor falls back, only §2(c) helps.

Assumed, and checked by the first diagnostics: 12 MHz crystal and 204 MHz clocks at entry; eMMC pins left set up; vendor record 1 valid.
Reported by diagnostics too: which of the two signs of step 1 (watchdog flag, SRAM marker) survives a
reset through the boot ROM and the loader. If neither does, the service comes back every 60 s, the vendor firmware is not started by us, way back (b) is
lost, and a hang of this image before USB would repeat at every start. Also unverified: that the boot ROM and the loader start normally after a watchdog
reset; if not, a power cycle is needed, after which the service returns.
Every write of record 0 has a time in which a power cut leaves the start to the loader's fallback. A tool cannot remove it.
Also assumed: the footswitch wiring; SDRAM above the vendor's own range; the vendor image started by us behaves as when started by the loader; audio outputs are quiet with the DSPs in reset
(nothing connected during the test).

## 7. Supervision

M0 heartbeat: its loss leads to the exit of step 5, except while record 0 is open or not valid, when the M0 is restarted. Mailbox slots
cannot overflow. A USB reset or new configuration starts a new generation: streams, outbox and buffer ownership are cleared, the partition
state is kept. Ports are reused, connections capped, frame lengths limited.

## 8. Tests

Quick, before the reviews: unit tests for every finding; every row of the §4 table; in the simulator: start with and without a client;
vendor start after the 60 s, by footswitches, after a fault, a lockup, a hang with interrupts masked and a stalled access; each sign of step 1
alone and none; a client that opens at the last moment; card absent, stuck busy, with the other addressing mode, CRC error at the zeroing and at the final
header write; M0 fault and hang, with record 0 open too; unplug and bus reset at each protocol step; a bad image with a good storage CRC;
open without select; a fault inside the vendor start; random RAM at power-on; a quick off and on between marker and reset; a newer rescue image in record 0
and then a write to record 1; the complete package from rows 3 and 8 of the table; the unlock; 200 streams; an idle session; full speed; the tool's gate in both directions through the real device filter.

**Gate:** the three reviewers agree on the same frozen commit. Any later change to the image needs all three again.

Full, after the gate, exact timing: install through the vendor firmware; way back (a) and (b); a power cut during (b); the complete vendor package; power cuts
over the record 0 write in both directions, with the loader model falling back, and without a fallback to record exactly which cuts then need §2(c); vendor
firmware running past the watchdog time after every way back; records 1-15 and user data unchanged.

## 9. Changes

Revision 2: one host copy replaced instead of two; vendor start by this image; on-chip RAM only; display, panel and reset counter removed; `Board::take` not
used; end-of-transfer errors checked; time limits; M0 supervised; USB reset handled; tool changes named; docs/safety.md no longer weakened.

Revision 3: vendor start through a watchdog reset instead of a timer interrupt, and the watchdog on from the start; the service always comes
first; write rules as a table without dead ends; record 1 can be repaired; addressing proven before any write; no deliberate reset while record 0 is not valid;
write order and cmd 4 defined; two MPU regions; idle limit.

Revision 4: the second sign in on-chip SRAM instead of the RTC block; one defined exit; faults during the vendor start go back to the service; package order follows cmd 4;
record 1 protected by tag; unlock lifetime; more tests.

## 10. Additions made while building

Each fills a gap of revision 4 or goes further than its text. "Accepted": by all three reviewers, in the first review of the code or, where it says so, the second. In the second two of them accepted A1 to A17, and the
third all but A2, A4, A12, A13 and A14 ("open"). "Changed since": the text and the program are newer than that and not reviewed.

| | section | review | what the program does | why |
|---|---|---|---|---|
| A1 | §3 step 0 | accepted | writes one register before the watchdog's flag is read: the watchdog's clock is switched on | without its clock the read might never end, and nothing would end the hang |
| A2 | §3 step 2 | **open; changed since, not reviewed** | the watchdog is always switched on with its reset, and its window opened wide, whatever the loader left. WDPROTECT locks the time alone (UM10503 Table 902): a protected time stays, otherwise it is 4 s. The first feed waits 10 us or more, until the new values have reached the counter. It is only fed when the count is inside the window, also before step 2. With a protected time, or a window, under 3 s nothing is written: refusal 4 | without the reset a hang would never end; a feed outside the window or a write to a protected time resets the chip; one access to the card can take 2 s; new values take three cycles of 12 MHz to count (UM10503 §37.6), and a feed before that is judged by the loader's window |
| A3 | §3 step 2, §5 | accepted | the snapshot leaves out a block whose clock is off and records which clocks ran. Of the flash interface it reads four registers | a bare read could hang the core, and zeros would look like values |
| A4 | §3 step 5, §4 | **open; changed since, not reviewed** | the marker is left out at an exit if record 0 is known to hold an image without our tag. **After each complete write of record 0 it is read again for the tag,** with time for errors of its own. Never read, or not readable: the marker is set. A fault always sets it | revision 4 sets it only with our tag present; a state that nobody has read would then lose the second sign. A marker left for another image could make a later rescue image skip its service once |
| A5 | §3 steps 1 and 5 | accepted | after a failed vendor start the 60 s limit is off, but footswitches 6 + 12 and the idle limit still leave the service | revision 4 names the 60 s only |
| A6 | §3, §4 | accepted | a record 0 that was read and is unreadable blocks the resets on purpose, as an invalid one does | revision 4 names "open or not valid" |
| A7 | §3, vendor start | accepted | refuses record 1 if it carries our own tag; follows the whole chain of sections and refuses overlaps. The SRAM where the loader's hand-over area is may not be a target. R12 is not kept at step 0 and not restored | our own image in record 1 would lead back here for ever; the start-up code needs one register |
| A8 | §4 | accepted; the program now does it | the unlock is for the next session that begins after it and ends with that session or with a USB reset; a session that was open before cannot use it, and does not take it away when it ends | the end of an older session would have ended the unlock before its use |
| A9 | §5 | accepted | product string "open helix LT rescue image", serial number "0"; the answers carry the commit and the hash of the build; protocol version 2 | the tool has to tell this image from our whole firmware, and one build from another |
| A10 | §2 | accepted | no change of the design: the reasons for copy 0 alone, and which answers of a unit would change it | the SDK proposes the opposite order |
| A11 | §3 step 2 | accepted (second review) | before our own interrupts are allowed: SysTick off, every line of the interrupt controller off and no longer pending, PendSV and SysTick no longer pending; the same on the M0. What was found is in the entry block | a line that the loader left enabled or pending would end in the fault handler at every start, and the service would never appear |
| A12 | §3 steps 1 and 2 | **open; changed since, not reviewed** | the core clock is measured against the 12 MHz oscillator of the chip (UM10503 §12.6.1) before the card is used; every time limit on both cores and the tick follow it. The vendor start no longer asks for 204 MHz, only for a running card clock and SDRAM controller. Only 10 to 210 MHz are believed; without that 204 MHz are assumed, the fastest there is, so that a wait is never shorter and the card never faster than asked. The first answer has the clock and whether it was measured. The card gets the divider of its own measured clock | at a slower clock a limit of 2 s would last longer than the watchdog's 4 s, and at an unexpected one the way back over step 1 would be lost |
| A13 | §4 | **open; changed since, not reviewed** | failed reads are limited by the time they take in one request, 4 s, not by their number. The proof of the addressing reads headers of records 2 to 15 once each until three are found, holds each against the partition of its own record, and has 6 s of its own. The list of headers also tries each once | three failed tries of one bad sector used up the tries of the whole request: a record 0 that cannot be read made the proof fail, and so its own repair impossible. One sector that does not answer takes up to 2 s |
| A14 | §4 | **open; changed since, not reviewed** | after a bring-up of the card that failed, the proof and an open partition are forgotten, and the driver starts no transfer until a bring-up succeeds. The fast bus counts as working only if a sector can be read on it (after a copy that cannot be read: A21) | the driver went on with the addressing of a sector card. On a card that works on one data line only, one unreadable copy made every repair impossible |
| A15 | §5 | accepted (second review) | while record 0 is known not to be valid, the boot pins and the resident loader are not read; what is in RAM or on the card still is | a read that hangs ends in a reset, and record 0 could not be started then |
| A16 | §3 steps 1 and 2 | accepted (second review); **the feed is new, not reviewed** | the watchdog's flag is read back up to 64 times, at least 64 core cycles apart; if it is still there after half of them, the watchdog is fed once | a write to its register takes three cycles of its own 12 MHz clock (UM10503 §37.6). The manual does not say when the flag reads as cleared, and says elsewhere that a change of the register needs a feed (§37.7.1) |
| A17 | §4 | accepted (second review) | the flash interface's and the OTP's protection is read back from the MPU; the result is in the entry block | a protection that is not there would go unnoticed |
| A18 | §3 step 4 | **not reviewed** | the M0 switches the 12 MHz crystal on if it is off, waits 250 us, and sets the bit OT of OTGSC | the USB clock comes from the crystal, which a reset leaves off; the manual asks for OT in device mode (UM10503 Table 487) |
| A19 | §3 steps 0 and 2 | **not reviewed** | the M0 is held right after the start, before the card and the memory test; before the service waits for an event, SLEEPDEEP and SLEEPONEXIT are cleared and SEVONPEND is set. The bits and the state of the M0 are in the entry block as found, and the vendor image gets the sleep bits as the loader left them | a program that the loader left on the M0 could use the same memory; a wait in deep sleep would stop the clocks ; without it an event of the M0 is a latched interrupt only, and the service would see it at the next tick |
| A20 | §3, vendor start | **not reviewed** | a watchdog that already runs is fed before each piece of the card, every 64 KiB of the memory test and the CRC, and last before the copier | the loader's watchdog could end each vendor start |
| A21 | §4 | **not reviewed** | after a host copy that cannot be read the card stays on the slow bus (one data line, 12 MHz) until the unit is started again. Cost: a complete package has about 88 MB, about 1 min for each time the data cross the bus at 1.5 MB/s, so at least 2 min more for the write and the read-back (calculated, not measured). An install of record 0 alone: well under a second | the slow bus is the only one that is known to work then. Trying the fast one again can lose a card that works, and with it the repair |
| A22 | §3 step 1 | **not reviewed** | no change of the program, but its end in one case: the loader leaves a protected watchdog with its reset on, a window that forbids a feed for longer than step 1 takes, and the flag set. If the flag is cleared by a feed alone (UM10503 §37.7.1), it stays, and the service runs instead of the vendor firmware, without the 60 s limit and with nothing written. It can be used and updated. Footswitches 6 + 12 or the idle limit lead to a reset, and the next start ends the same way | the case is thought not to exist: with such a loader the maker's firmware 3.80.0 would be reset too (learnt from it by analysis; not verified on a unit). Waiting for the window would add a wait of seconds before the watchdog is ours |
| A23 | §3, vendor start | **not reviewed** | a fault in the copier feeds the watchdog once after it has cleared the flag, if the count is inside the window. The next start is the service, as before | the flag was cleared at step 1 already; a watchdog of the loader that runs without its reset can set it again, and it may need a feed to be cleared |

### The SRAM above the hand-over area

Word 0x18 of a host image's header is an address in local SRAM bank 2 (spec 02 §4.1, meaning UNVERIFIED). If it names a place where the loader leaves data for the image, that data can lie above
0x10080280, where our heap is (up to 0x10090000).

- **The vendor start of step 1 is not affected:** the heap is set up in step 2 only. Of the SRAM above 0x10080280, step 1 writes nothing but the 16 bytes of the marker at 0x10090800; then the
  copier writes the sections of the vendor image itself.
- The service overwrites the area, but leaves only through a reset, after which the loader runs again.
- The marker is the one thing that could destroy such data. This image cannot detect it: nothing says how long the data would be. The area is not in the
  entry block; only 0x10080000 to 0x1008027F is.

### Known limits of the build

- The question for the host copies can take 20 s and more on a card that answers badly (the watchdog is fed before each transfer).
- Our heap lies over the place where our whole firmware keeps its record of failed starts, 0x10080280 to 0x10080297 (`failed-starts.md`).
- A watchdog that the loader left running with less time than step 1 needs for one access to the card resets the chip there. Its flag is a sign of step 1 again, so that this would repeat; a
  power cycle does not help if the loader does it at each start. Nothing is written then.
- The unlock ends with a new SET_CONFIGURATION. The USB/IP client sends one when it connects, so that in the simulator `ohfw-diag unlock PACKAGE` does the unlock and the update
  on one connection. What the update tool does on real USB between two programs is not tried.
- Not modelled by the simulator, and so not tried: the feed of A16; interrupts left on for the M0 (its reset clears them).
