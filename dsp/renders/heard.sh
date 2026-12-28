#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Whether a render shows anything: both DSPs took every message, and the output has a sound in it.
# Two silent files of a refused chain are equal, too.
# Usage: heard.sh NAME LOG WAV, the log and a 24-bit file of dsp-render. Exit status 0 = yes.
set -eu
if [ "$(grep -c 'refused messages 0$' "$2")" != 2 ]; then
    echo "$1: FAIL (a DSP refused a message, or did not say)"
    exit 1
fi
python3 -I - "$1" "$3" <<'PY'
import sys, wave
w = wave.open(sys.argv[2])
b = w.readframes(w.getnframes())
loudest = max((abs(int.from_bytes(b[i:i + 3], "little", signed=True)) for i in range(0, len(b), 3)), default=0)
if loudest < 1 << 13:  # -60 dBFS
    sys.exit(f"{sys.argv[1]}: FAIL (nothing is heard)")
PY
