#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Memory-safety check (docs/memory-safety.md): sir-bounds over the engine image's C, the SDK's
# DSP template (OHL host link) and the sounds kernels' C, and the NAM image tables against
# their arenas. Fails when a result differs from the
# accepted list next to each description (<name>.accepted: assumption uses and pending
# POSSIBLE-OUT-OF-BOUNDS accesses; the list may only shrink).
# sir-bounds: $SIR_BOUNDS, or $SHARC_TOOLCHAIN_BIN/sir-bounds, or a release build next to this
# checkout. Reports go to $OUT_DIR (default dsp/target/bounds).
set -eu
D=$(cd "$(dirname "$0")" && pwd)
BIN=${SIR_BOUNDS:-}
for c in "$BIN" "${SHARC_TOOLCHAIN_BIN:-}/sir-bounds" "$D/../../../../open-sharc-toolchain/target/release/sir-bounds"; do
    if [ -n "$c" ] && [ -x "$c" ]; then BIN=$c; break; fi
done
[ -x "$BIN" ] || { echo "check.sh: sir-bounds not found (set SIR_BOUNDS)" >&2; exit 2; }
OUT=${OUT_DIR:-$D/../../target/bounds}
mkdir -p "$OUT"
st=0
for cfg in engine sdk-ohl sounds; do
    r=ok
    "$BIN" "$D/$cfg.bounds" --baseline "$D/$cfg.accepted" > "$OUT/$cfg.txt" || r=FAILED
    # an entry without its access would hide the next one of that kind: the list falls with the code
    if grep -q '^baseline: notice' "$OUT/$cfg.txt"; then r=FAILED; fi
    # a check that stopped at its limit has proven nothing, whatever its status says
    if grep -q 'NOT CONVERGED' "$OUT/$cfg.txt"; then r=FAILED; fi
    [ "$r" = ok ] || st=1
    echo "bounds $cfg: $r ($(grep '^summary:' "$OUT/$cfg.txt" | sed 's/^summary: //'))"
    grep '^baseline:' "$OUT/$cfg.txt" | head -20
done
# the NAM image tables (relocations and initial words) against the arenas they patch: writes
# through table data the IR analysis cannot see (dsp/tools/nam_reloc_check.py)
if python3 -I "$D/../nam_reloc_check.py" "$D/../.." > "$OUT/nam_reloc.txt"; then r=ok; else r=FAILED; st=1; fi
echo "nam tables: $r"
grep -v '^nam_reloc_check' "$OUT/nam_reloc.txt" | head -20
exit $st
