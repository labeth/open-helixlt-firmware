#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Host-link fault regression: runs renders/link_slip.txt with the host starting at both
# half-word offsets (--link-pad 0, 1) and slipping its word stream during the run, then
# checks that the link stayed healthy on both DSPs; then renders/link_idle.txt (2.5 s with no
# host traffic: the DSPs' frame count must keep moving), renders/link_build.txt (graph builds idle
# and while playing), renders/link_long.txt (an over-long message is dropped), and
# renders/faulty_build.txt (graphs that do not come about).
# Exit status 0 = pass.
# Usage: link_check.sh OUTDIR. ENGINE_LDR and DSP_RENDER as for render_all.sh.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "${1:?outdir}"
OUT=$(cd "$1" && pwd)
R=${DSP_RENDER:-$D/../../target-fw/release/dsp-render}
mkdir -p "$OUT/inputs"
[ -e "$OUT/inputs/guitar_di.wav" ] || python3 -I "$D/tools/gen_inputs.py" "$OUT/inputs"
sh "$D/renders/modules.sh" "$OUT/inputs"
fail=0
for pad in 0 1; do
    log=$OUT/link_slip_pad$pad.log
    "$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/link_slip.txt" \
        --link-pad $pad --in "dsp1:13:7=$OUT/inputs/guitar_di.wav" \
        --out "dsp2:18=$OUT/link_slip_pad$pad.wav:6,7" --time 500ms > "$log" 2>&1 || true
    # per DSP: at least 23 reports after t0 (load every 20 ms over 0.5 s), longest gap
    # under 30 ms, at most 2 frames resent, nothing refused or left queued
    if awk '
        /^DSP [12] reports after t0/ { n++; if ($6 + 0 < 23 || $9 + 0 >= 30) bad = 1 }
        /^DSP [12] host link \(OHL\)/ { l++; if ($(NF) + 0 > 2) bad = 1; if ($0 !~ /still queued 0,/) bad = 1 }
        /refused messages [1-9]/ { bad = 1 }
        END { exit (bad || n != 2 || l != 2) }' "$log"; then
        echo "link_slip pad $pad: pass"
    else
        echo "link_slip pad $pad: FAIL"; grep -E '^DSP|not up|self-test' "$log" || tail -3 "$log"
        fail=1
    fi
done
# idle: 2.5 s without host messages or reports; the DSPs keep sending fresh frames (OHL
# KEEPALIVE 20 ms, link-protocol.md §5) and take the message at the end
log=$OUT/link_idle.log
"$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/link_idle.txt" \
    --in "dsp1:13:7=$OUT/inputs/guitar_di.wav" --out "dsp2:18=$OUT/link_idle.wav:6,7" \
    --time 2.8s > "$log" 2>&1 || true
if awk '
    /^DSP [12] frame count: longest time without a new count/ { n++; if ($11 + 0 >= 20) bad = 1 }
    /^DSP [12] host link \(OHL\)/ { l++; if ($0 !~ /still queued 0,/) bad = 1 }
    /refused messages [1-9]/ { bad = 1 }
    END { exit (bad || n != 2 || l != 2) }' "$log"; then
    echo "link_idle: pass"
else
    echo "link_idle: FAIL"; grep -E '^DSP|not up|self-test' "$log" || tail -3 "$log"
    fail=1
fi
# graph builds: a heavy graph on DSP 2 built idle and rebuilt twice while playing; the frame
# count must keep moving and the engine's own longest gap between link services (LOAD
# word 4) stay under 10 ms (half the 20 ms keepalive)
log=$OUT/link_build.log
(cd "$OUT/inputs" && "$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/link_build.txt" \
    --in "dsp1:13:7=$OUT/inputs/guitar_arp.wav" --out "dsp2:18=$OUT/link_build.wav:6,7" \
    --time 2.4s) > "$log" 2>&1 || true
if awk '
    /^DSP [12] frame count: longest time without a new count/ { n++; if ($11 + 0 >= 10) bad = 1 }
    /^DSP [12] longest gap between link services/ { g++; if ($10 + 0 >= 10) bad = 1 }
    /refused messages [1-9]/ { bad = 1 }
    END { exit (bad || n != 2 || g != 2) }' "$log" &&
    # each of the two rebuilds fades the old graph out (no block from full level straight to
    # silence); the input has no rests, which would look like one
    python3 -I "$D/tools/fade_check.py" "$OUT/link_build.wav" > "$OUT/link_build.fade.txt" &&
    [ "$(wc -l < "$OUT/link_build.fade.txt")" -eq 2 ]; then
    echo "link_build: pass"; sed 's/^.*: switch/  switch/' "$OUT/link_build.fade.txt"
else
    echo "link_build: FAIL"; cat "$OUT/link_build.fade.txt" 2>/dev/null
    grep -E '^DSP|not up|self-test' "$log" || tail -3 "$log"
    fail=1
fi
# an over-long host message is dropped and counted; the link carries on (an ECHO after it
# is answered)
log=$OUT/link_long.log
"$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/link_long.txt" \
    --in "dsp1:13:7=$OUT/inputs/guitar_di.wav" --out "dsp2:18=$OUT/link_long.wav:6,7" \
    --log "$OUT/link_long.messages.txt" --time 600ms > "$log" 2>&1 || true
if grep -q '^DSP 1 host messages dropped as too long: 1$' "$log" &&
    grep -q 'dsp1 00000002 00000003 00000007 0000007e 00000000' "$OUT/link_long.messages.txt"; then
    echo "link_long: pass"
else
    echo "link_long: FAIL"; grep -E '^DSP|not up' "$log" || tail -3 "$log"
    fail=1
fi
# a GRAPH_END that is refused starts no graph, and a sound that never gets ready holds nothing up. Its report ends with
# the tag of its graph, 0 here
log=$OUT/faulty_build.log
(cd "$OUT/inputs" && "$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/faulty_build.txt" \
    --in "dsp1:13:7=$OUT/inputs/guitar_di.wav" --out "dsp2:18=$OUT/faulty_build.wav:6,7" \
    --log "$OUT/faulty_build.messages.txt" --time 1200ms) > "$log" 2>&1 || true
if [ "$(grep -c '^DSP 1 graph live' "$log")" = 3 ] &&
    grep -q 'dsp1 00000002 00000003 00000000 00000003 00000005' "$OUT/faulty_build.messages.txt" &&
    grep -q 'dsp1 0000000c 00000004 00000003 00000004 00000000 00000000' "$OUT/faulty_build.messages.txt" &&
    grep -q 'dsp1 00000002 00000003 00000007 0000007e 00000000' "$OUT/faulty_build.messages.txt"; then
    echo "faulty_build: pass"
else
    echo "faulty_build: FAIL"; grep -E '^DSP|not up' "$log" || tail -3 "$log"
    fail=1
fi
# boot: the host clocks the link 1 ms after the ready line goes low (the BSP host: 2 ms after
# the second DSP's); every frame must line up with the host's receive slots from the first
# exchange on, so the engine may drive the line low only once its link transmit chain runs
log=$OUT/link_boot.log
"$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/link_idle.txt" \
    --link-start 0 --in "dsp1:13:7=$OUT/inputs/guitar_di.wav" --out "dsp2:18=$OUT/link_boot.wav:6,7" \
    --time 400ms > "$log" 2>&1 || true
if [ "$(grep -cE '^DSP [12] host link: invalid frames 0 .* stream shifts 0, first frame at halfword Some\(0\)' "$log")" = 2 ]; then
    echo "link_boot: pass"
else
    echo "link_boot: FAIL"; grep -E '^DSP [12] host link:|not up|warning' "$log" || tail -3 "$log"
    fail=1
fi
# REQ-FW-426: the host's program stands still from 0.5 to 2.0 s: sound until 1.5 s, silence from then on, and sound
# again. The figures are the peaks of 1.3-1.45, 1.55-1.95 and 2.1-2.3 s
log=$OUT/host_stands.log
"$R" --ldr "${ENGINE_LDR:-$D/target/engine.ldr}" --script "$D/renders/host_stands.txt" \
    --in "dsp1:13:7=$OUT/inputs/guitar_arp.wav" --out "dsp2:18=$OUT/host_stands.wav:6,7" \
    --time 2.4s > "$log" 2>&1 || true
if python3 -I - "$OUT/host_stands.wav" <<'PY'
import sys
import wave

with wave.open(sys.argv[1]) as w:
    rate, data = w.getframerate(), w.readframes(w.getnframes())
samples = [int.from_bytes(data[k : k + 3], "little", signed=True) / 2**23 for k in range(0, len(data), 6)]
peaks = [max(abs(v) for v in samples[int(a * rate) : int(b * rate)]) for a, b in ((1.3, 1.45), (1.55, 1.95), (2.1, 2.3))]
print("  peaks", *(f"{p:.4f}" for p in peaks))
sys.exit(not (peaks[0] > 0.01 and peaks[1] == 0 and peaks[2] > 0.01))
PY
then
    echo "host_stands: pass"
else
    echo "host_stands: FAIL"; grep -E '^DSP|not up' "$log" || tail -3 "$log"
    fail=1
fi
# REQ-FW-340 to REQ-FW-343: the pins that the DSPs drove, in these runs and in the starts of pins_check
sh "$D/renders/pins_check.sh" "$OUT" || fail=1
# no DSP frame may fail the host's frame check, nor the DSP's frame stream shift, in any
# scenario (a BSP host counts invalid frames until it realigns)
if grep -lE '^DSP [12] host link: invalid frames [1-9]|^DSP [12] host link: .*stream shifts [1-9]' "$OUT"/link_*.log; then
    echo "host link frames: FAIL (invalid frames or a shifted frame stream)"
    fail=1
else
    echo "host link frames: pass"
fi
# no scenario may repeat or drop a block between the DSPs once the stream runs (LOAD words
# 6 and 10), graph builds included, nor apply a message after its due block (words 9, 11)
if grep -lE '^DSP [12] link hand-off: missed [1-9]' "$OUT"/link_*.log; then
    echo "link hand-off: FAIL (a block repeated or dropped)"
    fail=1
else
    echo "link hand-off: pass"
fi
if grep -lE '^DSP [12] message timing: .*late [1-9]' "$OUT"/link_*.log; then
    echo "message timing: FAIL (a graph activation or message after its due block)"
    fail=1
else
    echo "message timing: pass"
fi
exit $fail
