# Tuner: when a second string rings

Way 1 is built (`dsp/blocks/tuner.c`, `tone_step`), way 2 is a proposal. The strings behind every figure are calculated, not
recorded.

## The fault

A player plucks a string while the one before still rings. The tuner looks for the shortest time after which the signal
repeats. Two strings together repeat too, after a time that suits both: an open A (110 Hz) and an open D (147 Hz) after three
periods of the one and four of the other. That is a tone of 37 Hz, which nobody plays, and the tuner is as sure of it as
of a string. Two such reports in a row agree, so the page shows it. In 462 cases (dsp-protocol.md, section 6) 44 % of
the reports were wrong, nearly all of them such a tone.

## Way 1: silence

**A string sounds at its own lowest partials. A common tone of two strings does not sound**: both strings lie at multiples
of it. The D and the A give 3, 4, 6, 8, 9, 12 times 37 Hz and nothing at 37 Hz.

Before a report the tuner looks for the frequency that it has found in the 85 ms of sound that it searched. It names it if
the frequency itself sounds, or both its second and its third tone, or three others in a row up to the seventh: some strings
hardly have a fundamental. Of two strings no three in a row sound, unless one of them is the second tone, for each string has
at most every third. Under 40 Hz a trace of the frequency itself, 0.1 % of the power, together with its second tone is enough:
there the overtones lie so near to each other that each turns the phase of the next. A tone counts when

- it has at least 0.3 % of the power, and
- it lies where it should, within 2 Hz or 1.5 %.

The second point decides for strings a minor seventh or a fourth apart, whose common tone lies 6 to 12 Hz beside one of the
strings. In 75 ms, the window of the sum, tones less than 20 Hz apart run into each other, so the share alone finds the string
beside it. But the phase of a tone that lies 6 Hz off turns by 23 degrees from a window to one 11 ms later.

| 462 cases | right | silent | wrong | agreeing wrong pairs | cases with more such pairs than the old tuner |
|---|---|---|---|---|---|
| without the check | 46.5 % | 9.3 % | 44.3 % | 10,628 | some, up to 35 pairs |
| share of the first tone alone | 46.5 % | 38 % | 15 % | 3,581 | not counted |
| share, first or second and third | 46.5 % | 37 % | 16.8 % | 3,794 | 18 |
| **share and place within 2 Hz or 1.5 %** | 45.1 % | 52.9 % | 2.0 % | 448 | **0** |
| share and place within 1.5 % | 43.9 % | 56.0 % | 0.1 % | 16 | 0 |

The share of the first tone alone loses strings with hardly any fundamental; the place within 1.5 % loses readings of single
low strings, where 1.5 % is half a Hertz. The line in bold, calculated with the code of the tuner itself, loses no single
steady note in eight shapes of string, no reading of bass strings and none after a string was stopped; of the readings during a
bend it loses 1.1 %, of those of a string that fades into the hum 0.4 %. In 2 of the 462 cases the new string is no longer named that was named without the check.

Three in a row were added when bright low strings, calculated as noise that runs round a string, were found silent for as long
as they rang: 2 of 40 at the low E of a bass, 1 of 40 at its A and D. With them all of 440 such strings between the low B
and the high E of a guitar are named at every reading, and the bold line stays as it is but for 0.1 % more right ones.

The trace under 40 Hz was added when the low B of a bass, plucked where its fundamental is weak, was found silent for 0.45 s
at a time while it rang, a quarter of all reports. Of 600 calculated plucks from this B to the one two octaves above, all but
0.03 % of the reports have the note now, and never two in a row are missing. With a fundamental of 2 to 4 % of the second tone,
up to a tenth are missing at some notes, and at most two in a row: 0.15 s from one reading to the next.

The check takes 2 to 14 blocks (1.3 to 9 ms), one sum a block. Frequencies above 400 Hz are not checked.

## Way 2: name the new string (proposal)

Way 1 leaves a player without a reading while a loud string rings on: in 168 of 462 cases two reports in a row never name the new
one. The two strings can be read off the multiples of the common tone: the lowest that sounds is the lower string, the next that
is no multiple of it the upper one. The string that was named before the stroke is the old one. The frequency of the new one
follows from the turn of its phase, not from the common tone, because the strings of a guitar are tuned a little beside
such ratios (G and B: 14 cents).

Calculated, with the share alone as the check: the new string is named in 66 instead of 46 % of the reports, and never in 71 of the
462 cases instead of 166. Its added readings are also more exact: 6 % are more than 5 cents off, of the present ones 50 %.
Cost, estimated: up to 20 sums more, 15 ms later, and about 250 words of program, for which there is no room at present.

## What neither way can do

- Two strings an octave apart, or on the same note: the common tone is the lower string itself.
- Two strings a fifth apart: their common tone is an octave below the lower one, whose first partial lies at the second tone and
  whose upper neighbour lies at the third. Both sound, so that tone is still named. No two neighbouring strings of a guitar or bass in
  the usual tuning are a fifth apart.
- A new string that is much softer than the old one, or hum at the common tone.
- Three strings were not calculated.
