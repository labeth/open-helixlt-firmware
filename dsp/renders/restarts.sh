#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The converter port of DSP 2 after a start (REQ-FW-434): one reset of DSP 2 while DSP 1 plays, then an engine whose
# port goes off and on at 64 places of a frame. Every time the tone has to be in its slots, and nothing in the others.
# Exit status 0 = pass.
# Usage: restarts.sh OUTDIR. ENGINE_LDR and DSP_RENDER as for render_all.sh, SHARC_TOOLCHAIN_BIN as for build.sh.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:?outdir}/pad"
OUT=$(cd "$1" && pwd)
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
fail=0

# scene NAME IMAGE RESETS SOUNDS MS
scene() {
    python3 -I "$D/renders/restarts.py" script "$3" > "$OUT/$1.txt"
    if "$R" --ldr "$2" --script "$OUT/$1.txt" --in "dsp1:13:7=$OUT/tone.wav" --out "dsp2:18=$OUT/$1.wav" \
        --time "$5ms" > "$OUT/$1.log" 2>&1 && python3 -I "$D/renders/restarts.py" check "$4" "$OUT/$1.wav"; then
        echo "$1: pass"
    else
        echo "$1: FAIL"
        tail -3 "$OUT/$1.log"
        fail=1
    fi
}

python3 -I "$D/renders/restarts.py" tone 2 "$OUT/tone.wav"
scene reset "${ENGINE_LDR:-$D/target/engine.ldr}" 1 2 560
# 64 times 147 cycles: the 9,375 of a frame
DSP_PAD_START_CYCLES=147 OUT_DIR="$OUT/pad" sh "$D/build.sh" > "$OUT/pad/build.log" 2>&1 || {
    echo "restarts: the padded build failed"
    tail -5 "$OUT/pad/build.log"
    exit 1
}
scene places "$OUT/pad/engine.ldr" 0 65 760
exit $fail
