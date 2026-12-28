#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# A unit that is never switched off (REQ-FW-421): the counts of blocks and of the host link's words pass 2^31 after
# 16.6 days, 2^32 after 33. Builds two engine images whose counts begin 256 blocks below these limits, renders a scene
# with each, and requires the audio of the normal image bit for bit, no block missed between the DSPs and
# no late graph activation, message or period. Exit status 0 = pass.
# Usage: age_check.sh OUTDIR. ENGINE_LDR and DSP_RENDER as for render_all.sh; SHARC_TOOLCHAIN_BIN as for build.sh.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:?outdir}"
OUT=$(cd "$1" && pwd)
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
mkdir -p "$OUT/inputs"
[ -e "$OUT/inputs/guitar_di.wav" ] || python3 -I "$D/tools/gen_inputs.py" "$OUT/inputs"
sh "$D/renders/modules.sh" "$OUT/inputs"
fail=0
render() { # image tag
    (cd "$OUT/inputs" && "$R" --ldr "$1" --script "$D/renders/link_build.txt" --in "dsp1:13:7=$OUT/inputs/guitar_di.wav" \
        --out "dsp2:18=$OUT/$2.wav:6,7" --time 2.4s) > "$OUT/$2.log" 2>&1 || {
        echo "$2: render failed"; tail -3 "$OUT/$2.log"; fail=1; }
    if grep -E '^DSP [12] link hand-off: missed [1-9]|late [1-9]|\(late\)|^warning' "$OUT/$2.log"; then
        echo "$2: FAIL (a block missed, or something late)"; fail=1
    fi
}
render "${ENGINE_LDR:-$D/target/engine.ldr}" young
for age in 0x7FFFFF00 0xFFFFFF00; do
    DSP_FIRST_BLOCK=$age OUT_DIR="$OUT/$age" sh "$D/build.sh" > "$OUT/$age.build.log" 2>&1 || {
        echo "age_check: build for $age failed"; tail -5 "$OUT/$age.build.log"; exit 1; }
    render "$OUT/$age/engine.ldr" "$age"
    if [ -s "$OUT/young.wav" ] && cmp "$OUT/young.wav" "$OUT/$age.wav"; then
        echo "from block $age on: bit-identical: pass"
    else
        echo "from block $age on: FAIL (the age of the unit is heard)"; fail=1
    fi
done
exit $fail
