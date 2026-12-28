#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The module loader and the message parser under the sanitizers (docs/memory-safety.md): the kept
# scripts, then new ones for a time, with each of the fuzzer's two kinds of memory.
#   scripts/engine-fuzz.sh [SECONDS [SEED]]     0 seconds (the default): only the kept ones
# A script that breaks something is saved as engine-fuzz-SEED.txt in the current directory.
set -euo pipefail
FUZZ=$(cd "$(dirname "$0")/../dsp/harness/fuzz" && pwd)
OUT=$FUZZ/../../target
mkdir -p "$OUT"
for memory in bump heap; do
    "$FUZZ/build.sh" "$OUT/engine-fuzz-$memory" "$memory"
    echo "$memory:"
    "$OUT/engine-fuzz-$memory" "$((${1:-0} / 2))s" "${2:-1}" "$FUZZ"/regressions/*.txt
done
