#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the fuzzer of the module loader and the message parser for this computer (fuzz.h), with
# AddressSanitizer, UndefinedBehaviorSanitizer and the coverage hooks of gcc.
#   build.sh OUT heap|bump     then: OUT LIMIT SEED dsp/harness/fuzz/regressions/*.txt
# heap: each block of the engine's arenas is a heap block; bump: they are those of engine/mem.c.
set -euo pipefail
OUT=$(realpath -m "$1")
MEMORY=$2
cd "$(dirname "$0")/../.."
ABI=${SOUND_MODULE_ABI:-../../open-helixlt-sounds/crates/soundpack/abi}
FLAGS=(-std=c11 -O1 -g -DDSP_HOST=1 -fno-strict-aliasing -ffp-contract=off
    "-fsanitize=address,undefined" -fno-sanitize-recover=all -fno-omit-frame-pointer
    -fsanitize-coverage=trace-pc -I"$ABI" -Iinclude -Ilib -Iengine -Iblocks -Inam -Iharness/fuzz)
SOURCES=("harness/fuzz/$MEMORY.c")
for f in lib/*.c engine/*.c blocks/*.c nam/*.c harness/fuzz/*.c; do
    case "$f" in
        */hw_*|engine/mem.c|engine/platform.c) ;; # machine.c stands for platform.c
        */heap.c|*/bump.c|engine/call.c) ;;
        *) SOURCES+=("$f") ;;
    esac
done
# Compiles a file of the engine whose functions another file here stands in front of.
behind() { # FILE FUNCTION...
    local file=$1 object f renamed=()
    object=$OUT.$(basename "$file" .c).o
    shift
    for f in "$@"; do renamed+=("-D$f=real_$f"); done
    "${CC:-gcc}" "${FLAGS[@]}" "${renamed[@]}" -c "$file" -o "$object"
    SOURCES+=("$object")
}
behind engine/call.c call_init call_param call_ramps call_process call_event call_reset call_idle
if [ "$MEMORY" = bump ]; then
    behind engine/mem.c mem_reset mem_alloc mem_alloc_raw res_alloc res_bank_reset res_reset
fi
"${CC:-gcc}" "${FLAGS[@]}" "${SOURCES[@]}" -lm -o "$OUT"
