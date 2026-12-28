#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Checks the graph switches in a rendered WAV (24-bit PCM, as dsp-render writes): every run
of digital silence of at least MIN_SILENT blocks (a graph switch: the old graph faded out,
the new one not live yet) must be entered by a fade-out, not a cut. A cut is a block whose
peak is above LOUD followed directly by a silent block. Prints each switch: the fade-out
(from the last block at >= half the level before it), the silence, the fade-in (to the first
block at >= half the level after it), in ms.

Usage: fade_check.py FILE.wav. Exit status 0 = no cut.
"""
import sys
import wave

BLOCK = 32
SILENT = 1e-5      # peak below -100 dBFS
LOUD = 0.05        # peak above -26 dBFS
MIN_SILENT = 4     # blocks


# TRLC-LINKS: REQ-FW-053
def sample(raw, o):
    v = raw[o] | raw[o + 1] << 8 | raw[o + 2] << 16
    return v - (1 << 24) if v & 0x800000 else v


# TRLC-LINKS: REQ-FW-053
def block_peak(raw, b, ch):
    step = ch * 3
    p = 0
    for i in range(b, b + BLOCK):
        p = max([p] + [abs(sample(raw, i * step + c * 3)) for c in range(ch)])
    return p


# TRLC-LINKS: REQ-FW-053
def peaks(path):
    w = wave.open(path)
    ch, sw, fs, n = w.getnchannels(), w.getsampwidth(), w.getframerate(), w.getnframes()
    if sw != 3:
        raise SystemExit("fade_check: %s: %d-byte samples, 3 expected" % (path, sw))
    raw = w.readframes(n)
    out = [block_peak(raw, b, ch) / float(1 << 23) for b in range(0, n - BLOCK + 1, BLOCK)]
    return out, fs


# TRLC-LINKS: REQ-FW-053
def silence_end(pk, k):
    e = k
    while e < len(pk) and pk[e] < SILENT:
        e += 1
    return e


class Trace:
    """The block peaks of a rendered file."""

    # TRLC-LINKS: REQ-FW-053
    def __init__(self, path):
        self.path = path
        self.pk, self.fs = peaks(path)

    # TRLC-LINKS: REQ-FW-053
    def ms(self, x):
        return x * BLOCK * 1000.0 / self.fs


# TRLC-LINKS: REQ-FW-053
def report(tr, k, e):
    """Print the switch whose silence is tr.pk[k:e]; True when it is entered by a cut."""
    pk, ms = tr.pk, tr.ms
    before = max(pk[max(0, k - 16):max(1, k - 8)])
    a = k - 1
    while a > 0 and pk[a] < before / 2:
        a -= 1
    after = max(pk[min(len(pk) - 1, e + 8):e + 16] or [0.0])
    f = e
    while f < len(pk) - 1 and pk[f] < after / 2:
        f += 1
    cut = pk[k - 1] > LOUD
    print("%s: switch at %.2f ms: fade-out %.2f ms, silence %.2f ms, fade-in %.2f ms,"
          " %.2f ms in all%s" % (tr.path, ms(a), ms(k - a), ms(e - k), ms(f - e),
                                 ms(f - a), " CUT (%.3f -> 0)" % pk[k - 1] if cut else ""))
    return cut


# TRLC-LINKS: REQ-FW-053
def switch_at(tr, k):
    """(end of the silence starting at block k, whether it is a switch entered by a cut)."""
    e = silence_end(tr.pk, k)
    if e - k >= MIN_SILENT and e < len(tr.pk):
        return e, report(tr, k, e)
    return e, False


# TRLC-LINKS: REQ-FW-053
def main():
    tr = Trace(sys.argv[1])
    pk = tr.pk
    bad = 0
    k = 1
    while k < len(pk):
        if pk[k] < SILENT and pk[k - 1] >= SILENT:
            k, cut = switch_at(tr, k)
            bad |= cut
        k += 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
