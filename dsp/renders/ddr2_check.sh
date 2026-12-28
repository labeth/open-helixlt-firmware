#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# DDR2 part size regression: boots the engine on simulated 8, 16 and 32 MiB DDR2 parts
# (dsp-render --ddr2-mib: addresses alias above the size) and checks what the boot probe
# reports (HELLO: self-test bits, MiB) and the looper's capacity (LOOPER word 3).
# Usage: ddr2_check.sh OUTDIR. ENGINE_LDR and DSP_RENDER as for render_all.sh.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
OUT=${1:?outdir}
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
mkdir -p "$OUT"
fail=0
# MiB  self-test  capacity s (mono) or "refused"
for c in "8 0xe refused" "16 0x2 20.5" "32 0x0 64.2"; do
    set -- $c
    log=$OUT/ddr2_$1.log
    "$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/ddr2_probe.txt" \
        --ddr2-mib "$1" --out "dsp2:18=$OUT/ddr2_$1.wav:6,7" --log "$OUT/ddr2_$1.messages.txt" \
        --time 200ms > "$log" 2>&1 || true
    ok=1
    for d in 1 2; do
        grep -q "^DSP $d HELLO: self-test $2, DDR2 $1 MiB" "$log" || ok=0
    done
    # LOOPER (0x07): state, position, length, capacity s (f32); a refused node: ACK error
    cap=$(awk '$2 == "dsp2" && $3 == "00000007" { print $8; exit }' "$OUT/ddr2_$1.messages.txt")
    if [ "$3" = refused ]; then
        [ -z "$cap" ] || ok=0
        grep -q 'refused messages [1-9]' "$log" || ok=0
    else
        got=$(python3 -c "import struct,sys; print(round(struct.unpack('<f', struct.pack('<I', int('$cap', 16)))[0], 1))" 2>/dev/null || echo none)
        [ "$got" = "$3" ] || ok=0
    fi
    if [ $ok = 1 ]; then
        echo "ddr2 $1 MiB: pass (self-test $2, looper $3)"
    else
        echo "ddr2 $1 MiB: FAIL"; grep -E 'HELLO|^DSP 2:' "$log"; fail=1
    fi
done
exit $fail
