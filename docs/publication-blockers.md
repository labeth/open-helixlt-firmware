# Publication blockers

This repository is public since 28 December 2026. Here stands what had to be settled before, and what comes up later. An
entry closes only by the owner's ruling, which is noted here with its date.

## Before anything is installed

**Our image is not installed on any unit until two things are known: which of the two host copies the loader starts,
also when one of them is damaged, and that the way back to the maker's firmware works, shown on that unit.** An update
writes both copies before the new image has started once. If that image does not start, there may be no way back over USB.

**Do not load this firmware onto a unit.** Since 24 December 2026 the engine starts with every audio pin as an input and
drives none that the board drives by our specification; `dsp/renders/pins_check.sh` shows it in the simulator. But for
the data pins DPI2 of both DSPs and DAI18 of DSP 2 it is not recorded how it is known that they are outputs on this board
(`dsp/board/pins.txt`), and P05, P08 and P20 of DSP 1 and P20 of DSP 2 are guesses, driven only when the host names them
(`dsp/board/pins-guess.txt`). Two outputs that work against each other can damage the unit. This holds even if simulator
tests pass, and until each pin has a known source.

The repository is published with this warning. The owner said in conversation that the repositories may be public if they
are clear about the risk to the hardware and that nothing is tested; an AI agent applied that to this point on
28 December 2026.

## Open

None.

## Closed

- **Publication.** The owner's answer (28 December 2026, in conversation; an AI agent wrote it down): this repository
  becomes public. What was reviewed before that stands in the project's
  [contributing](https://github.com/labeth/open-helixlt/blob/main/docs/contributing.md#provenance); no person has gone
  through the whole tree.
- **Origins.** Some facts here were learnt from the maker's own firmware, update package or editor. The
  owner's answer (28 December 2026, in conversation; an AI agent wrote it down): the facts may be public where they say
  where they came from; where that is not known any more, the text says so. Before December 2026 some places here named no
  origin; they were corrected as far as the origins are known, and an earlier private history of this repository exists.
- **Name and address.** The owner's answer (28 December 2026, in conversation; an AI agent wrote it down): the commits and the copyright notices carry the name "labeth".
- **Real units.** The owner's answer (28 December 2026, in conversation; an AI agent wrote it down): none of our own firmware has ever run on a real unit.
