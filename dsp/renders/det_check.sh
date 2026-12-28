#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Determinism regression (docs/dsp-protocol.md §7): the rendered audio must not depend on how
# many cycles the DSPs spend. Builds two more engine images: one with a large timing
# perturbation (DSP_PAD_CYCLES busy cycles in every audio block, DSP_PAD_MSG_CYCLES in every
# host message dispatch; below the overload point), one with a cycle-only compiler change
# (every C file built with -fno-fill-return-slot: the same results, other cycle counts and a
# different image). Renders looper and link_build with the normal and the padded
# image, looper with the recompiled one, and requires bit-identical WAV files from
# the first frame, no block missed between the DSPs and no late graph activation, message or
# period. Exit status 0 = pass. (Compiler work can use the renders as a bit-exact oracle.)
# Usage: det_check.sh OUTDIR. ENGINE_LDR and DSP_RENDER as for render_all.sh;
# SHARC_TOOLCHAIN_BIN as for build.sh. PAD_CYCLES / PAD_MSG_CYCLES override the perturbation.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:?outdir}"
OUT=$(cd "$1" && pwd)
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
mkdir -p "$OUT/inputs" "$OUT/pad"
[ -e "$OUT/inputs/guitar_di.wav" ] || python3 -I "$D/tools/gen_inputs.py" "$OUT/inputs"
sh "$D/renders/modules.sh" "$OUT/inputs"
L0=${ENGINE_LDR:-$D/target/engine.ldr}
DSP_PAD_CYCLES=${PAD_CYCLES:-90000} DSP_PAD_MSG_CYCLES=${PAD_MSG_CYCLES:-30000} OUT_DIR="$OUT/pad" \
    sh "$D/build.sh" > "$OUT/pad/build.log" 2>&1 || { echo "det_check: padded build failed"; tail -5 "$OUT/pad/build.log"; exit 1; }
SHARC_CFLAGS="${SHARC_CFLAGS--fegraph -fproven-peep} -fno-fill-return-slot" OUT_DIR="$OUT/cc" \
    sh "$D/build.sh" > "$OUT/cc.build.log" 2>&1 || { echo "det_check: recompiled build failed"; tail -5 "$OUT/cc.build.log"; exit 1; }
cmp -s "$L0" "$OUT/cc/engine.ldr" && { echo "det_check: the recompiled image is the same image"; exit 1; }
fail=0
render() { # name image tag time
    (cd "$OUT/inputs" && "$R" --ldr "$2" --script "$D/renders/$1.txt" --in "dsp1:13:7=$OUT/inputs/guitar_di.wav" \
        --out "dsp2:18=$OUT/$1_$3.wav:6,7" --time "$4") > "$OUT/$1_$3.log" 2>&1 || {
        echo "$1 $3: render failed"; tail -3 "$OUT/$1_$3.log"; fail=1; }
    sh "$D/renders/heard.sh" "$1 $3" "$OUT/$1_$3.log" "$OUT/$1_$3.wav" || fail=1
    grep -E '^DSP [12]: load|graph live|message timing|hand-off|^warning' "$OUT/$1_$3.log" | sed "s/^/  $3: /"
    if grep -qE '^DSP [12] link hand-off: missed [1-9]|late [1-9]|\(late\)|^warning' "$OUT/$1_$3.log"; then
        echo "$1 $3: FAIL (a block missed, a late effect, or host timing not fixed)"; fail=1
    fi
}
for s in looper:3s:pad,cc link_build:2.4s:pad; do
    n=${s%%:*}; r=${s#*:}; t=${r%%:*}; vs=${r#*:}
    echo "== $n"
    render "$n" "$L0" base "$t"
    for v in $(echo "$vs" | tr , ' '); do
    render "$n" "$OUT/$v/engine.ldr" "$v" "$t"
    if cmp -s "$OUT/${n}_base.wav" "$OUT/${n}_$v.wav"; then
        echo "$n: bit-identical with the $v image: pass"
    else
        echo "$n: FAIL (audio depends on processing cost: $v image)"; fail=1
        python3 -I - "$OUT/${n}_base.wav" "$OUT/${n}_$v.wav" <<'PY' || true
import sys, wave
a, b = (wave.open(p).readframes(1 << 30) for p in sys.argv[1:3])
w = 6  # 24-bit stereo frame
n = min(len(a), len(b)) // w
d = next((i for i in range(n) if a[i * w:(i + 1) * w] != b[i * w:(i + 1) * w]), None)
print(f"  lengths {len(a) // w} / {len(b) // w} frames, first difference at frame {d}")
PY
    fi
    done
done
exit $fail
