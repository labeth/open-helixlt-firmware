#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# The pins that the DSPs drive (REQ-FW-340 to REQ-FW-343): starts the engine without the word `pins` in
# HELLO, with bits that mean nothing, and with each of its two bits, and compares every pin that the simulated
# DSPs drove since power-on, however short, with board/pins.txt and board/pins-guess.txt. The logs of
# link_check.sh in OUTDIR (link_*.log) are compared as well. Exit status 0 = pass.
# Usage: pins_check.sh OUTDIR. ENGINE_LDR and DSP_RENDER as for render_all.sh.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:?outdir}"
OUT=$(cd "$1" && pwd)
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
fail=0
start() { # NAME [OPTION...]: a start without a graph
    name=$1; shift
    "$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/link_idle.txt" --link-start 0 \
        --time 20ms "$@" > "$OUT/pins_$name.log" 2>&1 || true
}
start default
start unknown --pins 252
start usb --pins 1
start outputs --pins 2
pins() { # the pins of a list, as "dsp1 FLAG2"; of the guesses those of one bit
    awk -v bit="${2:-}" '/^dsp/ && !/[|] never/ && $0 ~ bit "$" { print $1, $3 }' "$1"
}
for log in "$OUT"/link_*.log "$OUT"/pins_*.log; do
    [ -e "$log" ] || continue
    name=$(basename "$log" .log)
    case $name in
        pins_usb) more=$(pins "$D/board/pins-guess.txt" "guess, bit 0") ;;
        pins_outputs) more=$(pins "$D/board/pins-guess.txt" "guess, bit 1") ;;
        *) more= ;;
    esac
    { pins "$D/board/pins.txt"; [ -z "$more" ] || echo "$more"; } | sort > "$OUT/$name.want"
    awk '/^DSP [12] drives:/ { for (i = 4; i <= NF; i++) print "dsp" $2, $i }' "$log" | sort > "$OUT/$name.drove"
    # FLAG2 goes high and never low, FLAG3 goes high and then low once
    if diff "$OUT/$name.want" "$OUT/$name.drove" > "$OUT/$name.diff" &&
        [ "$(grep -cx 'DSP [12] pins: FLAG2 high, FLAG3 high low' "$log")" = 2 ]; then
        echo "driven pins, $name: pass"
    else
        echo "driven pins, $name: FAIL (< missing, > not in the list)"
        cat "$OUT/$name.diff"; grep '^DSP [12] pins:' "$log" || tail -3 "$log"
        fail=1
    fi
done
exit $fail
