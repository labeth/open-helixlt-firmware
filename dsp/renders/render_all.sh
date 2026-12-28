#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Renders every scene through the engine image on the simulated DSPs (dsp-render).
# Usage: render_all.sh OUTDIR [scene...]. Inputs come from tools/gen_inputs.py and
# modules.sh. A scene passes when both DSPs took every message and something is heard.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:?outdir}"
OUT=$(cd "$1" && pwd); shift || true
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
mkdir -p "$OUT/inputs"
[ -e "$OUT/inputs/lead.mid" ] || python3 -I "$D/tools/gen_inputs.py" "$OUT/inputs"
I=$OUT/inputs
fail=0
run() {
    name=$1; shift
    echo "== $name"
    # RENDER_TIME=1.5s: every scene that long instead (a quicker set; the last --time wins)
    [ -z "${RENDER_TIME:-}" ] || set -- "$@" --time "$RENDER_TIME"
    "$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/$name.txt" \
        --out "dsp2:18=$OUT/$name.wav:6,7" --log "$OUT/$name.messages.txt" -v "$@" \
        > "$OUT/$name.log" 2>&1 || { echo "$name: FAIL (the render ended with an error)"; tail -3 "$OUT/$name.log"; fail=1; }
    grep -E '^DSP|wrote|simulated' "$OUT/$name.log" || true
    sh "$D/renders/heard.sh" "$name" "$OUT/$name.log" "$OUT/$name.wav" || fail=1
    # a block repeated or dropped between the DSPs makes the audio depend on timing
    if grep -qE '^DSP [12] link hand-off: missed [1-9]' "$OUT/$name.log"; then
        echo "$name: FAIL (link hand-off missed a block)"
        fail=1
    fi
    # an effect after its due block (a graph build not done in time) depends on timing too
    if grep -qE '^DSP [12] message timing: .*late [1-9]' "$OUT/$name.log"; then
        echo "$name: FAIL (a graph activation or message after its due block)"
        fail=1
    fi
}
ALL="$*"
sh "$D/renders/modules.sh" "$I"
# the scenes name their modules without a directory
cd "$I"
for p in tuner looper tempo; do
    [ -z "$ALL" ] || echo " $ALL " | grep -q " $p " || continue
    case $p in
        tuner) run $p --in "dsp1:13:7=$I/bass_di.wav" --time 4.5s ;;
        looper) run $p --in "dsp1:13:7=$I/guitar_di.wav" --time 7s ;;
        tempo) run $p --time 6s ;;
    esac
done
exit $fail
