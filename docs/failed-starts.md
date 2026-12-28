# Failed starts

How a host image that hangs or stops at its start leaves a way in, without the footswitches. Built for the
simulator. **Nothing of it runs on a unit before the facts of §4 marked "first" are measured.** The code:
`host/crates/ohfw-update/src/starts.rs` (the rule, tested on a PC), `host/fw/m4/src/start.rs` and
`rescue.rs`. Requirements REQ-FW-381 to 386.

## 1. What happens

1. The first instructions of the image, in local SRAM and before anything touches SDRAM, start the watchdog
   with 5.5 s: they set its time and mode, wait 2 us until the watchdog has taken them over, and feed it. From then
   on a start that hangs or stops with an error ends in a reset.
2. Each start writes down at once that it has not finished: a number goes up by one. When its loop has run for
   30 s, it strikes this out.
3. After three starts that did not finish, update mode has its turn on a short way: memory, clocks, console,
   USB core, storage, and the update service. The display comes after 5 s, as it may be what hangs; there is no
   panel, no switches, no drive, no sounds and no DSP, which stay in reset.
4. The display says "Update mode: the last start failed" and "Normal start in .. s, or switch off and on".
5. When a computer has chosen the update service, there is no time limit any more. Without that, after 60 s,
   the unit tries a normal start, with the count at zero. A unit whose image is broken goes round between three
   starts and this wait until somebody updates it or turns it off.
6. Update mode that hangs too, three times, gives the turn back to the normal start.
7. At the end of update mode the whole chip is reset (CORE_RST), so the image that starts next does not get our
   watchdog.

A start that hangs between 1 and 2, while the memory is set up, is reset but not counted. A unit that hangs there
at every start starts again every 5.5 s and does not reach update mode; only the maker's way in is left then. One
that hangs at the backup registers plays at the next start, which leaves them alone (§2).

Update mode by footswitches 6 and 12, or because a partition is not valid, has no time limit. When it cannot run,
the unit says why and halts, as before; that is a finished start.

Turning the unit off within 30 s counts as a failed start if the chip keeps the record without power, which is not
known. Three times in a row then lead to update mode, which says how long it lasts.

## 2. Where the number is

Two words with a mark of ours and their complement, kept twice:

- in the backup registers 62 and 63. What they held is put back when a start finishes. It is kept in SRAM
  meanwhile, so a power cut during a start loses it; the registers then hold zero.
- in local SRAM bank 2, at 0x1008 0280, the same address in every image, with the former contents and a check word.

A watchdog reset without a whole copy counts as failed at once. An access to the registers might hang, as the manual
asks for the 32 kHz oscillator for their neighbours: SRAM says while it lasts that one is being tried, and a start
that finds this leaves them alone.

| a reset loses | update mode comes |
|---|---|
| nothing, or the flag, or the registers, or both | after three failed starts |
| the SRAM; the SRAM and the registers | after one failed start |
| the SRAM and the flag | after three failed starts |
| all three | **never**: such a start leaves no trace |
| the SRAM, and an access to the registers hangs | at every start; the normal start never has its turn |
| the SRAM and the flag, and an access to the registers hangs | **never** |

## 3. What can still lock a unit

What both ways share: a fault there stops update mode too. After a change to one of these, `cargo run -p
ohfw-xtask -- starts` runs every image that hangs; when all pass it writes the digest that belongs into
`host/tests/starts.digest`, and a policy test compares it. In parts side by side: `starts --part K/N`, each with
an `OHFW_OUT` of its own, then `starts --join` with these folders. The weekly workflow `simtest` runs them too. The list is `host/tests/starts-shared.txt`:

- `host/fw/m4/memory.x`, `host/fw/m4/src/main.rs` (`main` alone), `host/fw/m4/src/start.rs`: entry, count, memory, clocks
- `host/fw/m4/src/rescue.rs`, `host/fw/m4/src/update.rs`, `host/crates/ohfw-update/src/starts.rs`,
  `host/crates/ohfw-update/src/link.rs`: the way itself and its service
- `host/fw/m4/src/m0.rs`, `host/fw/m4/src/console.rs`, `host/fw/m4/src/storage.rs` (`start`),
  `host/fw/m4/src/dsp.rs` (`hold`): what it stands on

Not in the digest, though a fault there can do the same: the M0's image (`host/fw/m0`), which the scenarios of
update mode try, and the board support of the SDK. An image that the loader does not start at all, or whose first
instructions are wrong, is out of reach of all this; which of the two host copies the loader then takes is not known.

An M0 that hangs in a normal start is not seen: the unit plays, without USB.

## 4. What it rests on

UM10503 rev. 1.7 (17 October 2013), and what happens if it is not so. "First": before this runs on a unit. The
measurements are in `first-trials.md` §0.

| | fact | page | if it is wrong |
|---|---|---|---|
| a, first | CORE_RST resets the watchdog too | 204, 206, 210 | the next image, also the maker's, is reset every 4 s: no way back |
| b, first | the watchdog's flag is still set after its reset. Table 902 says that only an external reset clears it, the text on the same page that a watchdog reset does too | 1080, 1082 | the count alone decides (§2) |
| c, first | the backup registers keep their contents over a reset of the chip. Note 1 on page 206 and page 1068 say so, Table 165 lists them among what CORE_RST clears | 204, 206, 1068 | the copy in SRAM decides (§2) |
| d, first | an access to them ends without the 32 kHz oscillator | nothing is said | one start is lost to the watchdog, then they are left alone |
| e, first | the loader and the maker's firmware do not need registers 62 and 63 | not in the manual | what they lose there during a failed start is not known |
| f | local SRAM keeps its contents over a reset, and the loader leaves 0x1008 0280 to 0x1008 0297 alone | nothing is said | the registers decide (§2) |
| g | the watchdog runs from the chip's own 12 MHz oscillator, divided by 4, 24 bits, at most 5.59 s | 1079 to 1083 | another time; far shorter, no image starts |
| h, first | the loader does not start the watchdog itself or protect its time | not in the manual | with WDPROTECT set we only feed it, and its time is the loader's |
| i, first | the loader starts an image after a watchdog reset and after CORE_RST as after power-on | not in the manual | the unit stays dark until it is turned off |
