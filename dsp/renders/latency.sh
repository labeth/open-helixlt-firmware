#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Measures the end-to-end latency (input converter -> DSP 1 -> link -> DSP 2 -> output
# converter) and when a parameter takes effect: renders/latency.txt with impulses every 10 ms
# from 100 ms to 150 ms, then a constant level; reports the output's offset in samples and
# the input time from which the gain change sent at 200 ms acts. Fails when the latency is not the one
# that docs/dsp-engine.md names, or the change does not act.
# Usage: latency.sh OUTDIR. ENGINE_LDR and DSP_RENDER as for render_all.sh.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
OUT=${1:?outdir}
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
mkdir -p "$OUT"
python3 -I - "$OUT/impulses.wav" <<'PY'
import struct, sys
fs, n = 48000, 48000 * 4 // 10
s = [0] * n
for k in range(100 * 48, 150 * 48, 480):
    s[k] = 0x200000  # 0.25
for k in range(160 * 48, n):
    s[k] = 0x100000  # 0.125
d = b''.join(struct.pack('<i', v)[:3] for v in s)
with open(sys.argv[1], 'wb') as f:
    f.write(b'RIFF' + struct.pack('<I', 36 + len(d)) + b'WAVEfmt ' + struct.pack(
        '<IHHIIHH', 16, 1, 1, fs, fs * 3, 3, 24) + b'data' + struct.pack('<I', len(d)) + d)
PY
"$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/latency.txt" \
    --in "dsp1:13:7=$OUT/impulses.wav" --out "dsp2:18=$OUT/latency.wav:6" --time 400ms \
    > "$OUT/latency.log" 2>&1
python3 -I - "$OUT/latency.wav" "$D/../docs/dsp-engine.md" <<'PY'
import re, sys, wave
w = wave.open(sys.argv[1]); b = w.readframes(w.getnframes()); k = w.getsampwidth() * w.getnchannels()
v = [int.from_bytes(b[i:i + 3], 'little', signed=True) for i in range(0, len(b), k)]
hits = [(i, x) for i, x in enumerate(v) if abs(x) > 0x10000]
if not hits:
    sys.exit("latency: no impulse in the output")
first = hits[0][0]
lat = first - 100 * 48
print(f"latency: {lat} samples = {lat / 48:.3f} ms (input to output, both DSPs)")
ch = next((i for i in range(170 * 48 + lat, len(v)) if v[i] > 0x100000 * 3 // 2), None)
if ch is None:
    sys.exit("latency: the change of the gain is not heard")
t = (ch - lat) / 48
print(f"parameter: acts from input time {t:.3f} ms, {t - 200:.3f} ms after it was queued")
want = int(re.search(r"renders/latency\.sh, simulator\): (\d+) samples", open(sys.argv[2]).read())[1])
if lat != want:
    sys.exit(f"latency: {lat} samples, and docs/dsp-engine.md says {want}")
PY
