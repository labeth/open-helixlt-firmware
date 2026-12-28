#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Test input material for the renders, generated here (no recordings, no third-party
content): plucked-string guitar and bass phrases (Karplus-Strong, Karplus & Strong 1983,
"Digital synthesis of plucked-string and drum timbres"), and standard MIDI files for the
synth parts. Usage: gen_inputs.py OUTDIR. Deterministic."""
import os
import random
import struct
import sys

FS = 48000

# TRLC-LINKS: REQ-FW-001
def wav(path, x):
    d = b''.join(struct.pack('<i', int(max(-1, min(1, v)) * 8388607) << 8)[1:] for v in x)
    h = b'RIFF' + struct.pack('<I', 36 + len(d)) + b'WAVEfmt ' + struct.pack(
        '<IHHIIHH', 16, 1, 1, FS, FS * 3, 3, 24) + b'data' + struct.pack('<I', len(d))
    open(path, 'wb').write(h + d)

class Tone:
    """A string's sound: pick position (brightness), the loop's decay, and the random source
    of its excitation."""

    # TRLC-LINKS: REQ-FW-001
    def __init__(self, rng, bright=0.5, decay=0.996):
        self.rng, self.bright, self.decay = rng, bright, decay


# TRLC-LINKS: REQ-FW-001
def pluck(note, tone):
    """note: (hz, dur, amp)."""
    hz, dur, amp = note
    n = int(dur * FS)
    p = max(2, int(round(FS / hz)))
    buf = [tone.rng.uniform(-1, 1) for _ in range(p)]
    # pick-position comb: brighter or darker attack
    out = []
    lp = 0.0
    for i in range(n):
        a = buf[i % p]
        b = buf[(i + 1) % p]
        v = tone.decay * (tone.bright * a + (1 - tone.bright) * 0.5 * (a + b))
        buf[i % p] = v
        lp += 0.5 * (a - lp)
        out.append(amp * lp)
    return out

# TRLC-LINKS: REQ-FW-001
def phrase(notes, total, tone):
    x = [0.0] * int(total * FS)
    for t, midi, dur, amp in notes:
        y = pluck((440 * 2 ** ((midi - 69) / 12), dur, amp), tone)
        s = int(t * FS)
        for i, v in enumerate(y[:max(0, len(x) - s)]):
            x[s + i] += v
    return x

# TRLC-LINKS: REQ-FW-002
def vlq(n):
    b = [n & 0x7F]
    n >>= 7
    while n:
        b.append(0x80 | (n & 0x7F))
        n >>= 7
    return bytes(reversed(b))

BPM, TPQ = 120, 480

# TRLC-LINKS: REQ-FW-002
def midi(path, events):
    """events: (beat, kind, note, vel) kind 'on'/'off'."""
    ev = sorted(events, key=lambda e: (e[0], e[1] == 'on'))
    trk = vlq(0) + b'\xff\x51\x03' + struct.pack('>I', int(60e6 / BPM))[1:]
    last = 0
    for beat, kind, note, vel in ev:
        t = int(round(beat * TPQ))
        trk += vlq(t - last) + bytes([0x90 if kind == 'on' else 0x80, note, vel if kind == 'on' else 0])
        last = t
    trk += vlq(0) + b'\xff\x2f\x00'
    open(path, 'wb').write(b'MThd' + struct.pack('>IHHH', 6, 0, 1, TPQ) + b'MTrk' +
                           struct.pack('>I', len(trk)) + trk)

# TRLC-LINKS: REQ-FW-001
def strings(out, rng):
    # guitar: E power chords and a single-note line, 4 s
    g = []
    t = 0.0
    for root in [40, 40, 43, 45, 40, 40, 38, 40]:
        g += [(t, m, 0.45, 0.25) for m in (root, root + 7, root + 12)]
        t += 0.5
    wav(os.path.join(out, 'guitar_di.wav'), phrase(g, 4.5, Tone(rng, bright=0.6, decay=0.997)))
    # guitar clean arpeggio
    a = []
    t = 0.0
    for chord in [(52, 56, 59, 64), (57, 60, 64, 69), (50, 54, 57, 62), (55, 59, 62, 67)]:
        for m in chord:
            a.append((t, m, 1.2, 0.3))
            t += 0.25
    wav(os.path.join(out, 'guitar_arp.wav'), phrase(a, 4.8, Tone(rng, bright=0.4, decay=0.998)))
    # bass line, 4 s
    b = [(i * 0.25, m, 0.24, 0.5) for i, m in enumerate([28, 28, 31, 33, 28, 35, 33, 31] * 2)]
    wav(os.path.join(out, 'bass_di.wav'), phrase(b, 4.5, Tone(rng, bright=0.3, decay=0.998)))

# TRLC-LINKS: REQ-FW-002
def synths(out):
    # synth: chord pad and a bass/lead line at 120 bpm
    ev = []
    for i, ch in enumerate([(57, 60, 64), (53, 57, 60), (55, 59, 62), (52, 55, 59)]):
        for n in ch:
            ev += [(i * 2.0, 'on', n, 90), (i * 2.0 + 1.9, 'off', n, 0)]
    midi(os.path.join(out, 'pad.mid'), ev)
    ev = []
    line = [69, 72, 76, 74, 72, 69, 67, 64, 65, 67, 69, 72, 71, 67, 64, 62]
    for i, n in enumerate(line):
        ev += [(i * 0.5, 'on', n, 100 if i % 2 == 0 else 70), (i * 0.5 + 0.4, 'off', n, 0)]
    midi(os.path.join(out, 'lead.mid'), ev)
    ev = []
    for i, n in enumerate([33, 33, 45, 33, 29, 29, 41, 29, 31, 31, 43, 31, 28, 28, 40, 28]):
        ev += [(i * 0.5, 'on', n, 110), (i * 0.5 + 0.3, 'off', n, 0)]
    midi(os.path.join(out, 'synthbass.mid'), ev)

# TRLC-LINKS: REQ-FW-001, REQ-FW-002
def main(out):
    os.makedirs(out, exist_ok=True)
    rng = random.Random(1234)
    strings(out, rng)
    synths(out)

if __name__ == '__main__':
    main(sys.argv[1] if len(sys.argv) > 1 else 'inputs')
