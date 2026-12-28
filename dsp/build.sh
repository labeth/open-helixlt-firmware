#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the engine image target/engine.ldr (one SPI-slave boot stream for both DSPs, spec 03
# section 3.1) with open-sharc-toolchain. C is compiled to assembly first and its sections are
# renamed as board/sections.txt says.
# Toolchain: $SHARC_TOOLCHAIN_BIN, or a release build next to this checkout.
set -eu
D=$(cd "$(dirname "$0")" && pwd)
BIN=${SHARC_TOOLCHAIN_BIN:-}
for c in "$BIN" "$D/../../target-tc/release" "$D/../../open-sharc-toolchain/target/release"; do
    if [ -n "$c" ] && [ -x "$c/sharc-build" ]; then BIN=$c; break; fi
done
[ -x "$BIN/sharc-build" ] || { echo "build.sh: sharc-build not found (set SHARC_TOOLCHAIN_BIN)" >&2; exit 1; }
SDK=${HELIXLT_SDK:-$D/../../open-helixlt-sdk}
RT=${SHARC_TOOLCHAIN_SRC:-$D/../../open-sharc-toolchain}/crates/libsharc-rt/src
# block.h and the import table of sound modules
ABI=${SOUND_MODULE_ABI:-$D/../../open-helixlt-sounds/crates/soundpack/abi}
OUT=${OUT_DIR:-$D/target}
GEN=$OUT/gen
INC="-I $ABI -I $D/include -I $D/lib -I $D/engine -I $D/blocks -I $D/nam -I $SDK/crates/adsp2146x-defs/include"
CFLAGS=${SHARC_CFLAGS--fegraph -fproven-peep}
# the C library's mathematics, which modules import (with the compiler's helpers, rt.c)
LIBM="fabsf fround fexp fmodf fminmax sqrtf exp log trig atan hyp pow"
# timing perturbation for the determinism checks (renders/det_check.sh): busy cycles per
# audio block (DSP_PAD_CYCLES) and per dispatched host message (DSP_PAD_MSG_CYCLES), new starts of the converter
# port, each so much later in the frame (DSP_PAD_START_CYCLES), in
# engine/hw_main.c; never in a normal build
# the count of blocks, and with it that of the host link's words, begins here and not at 0
# (renders/age_check.sh); never in a normal build either
PAD="${DSP_FIRST_BLOCK:+-DFIRST_BLOCK=${DSP_FIRST_BLOCK}u} ${DSP_PAD_CYCLES:+-DPAD_CYCLES=${DSP_PAD_CYCLES}u} ${DSP_PAD_MSG_CYCLES:+-DPAD_MSG_CYCLES=${DSP_PAD_MSG_CYCLES}u} ${DSP_PAD_START_CYCLES:+-DPAD_START_CYCLES=${DSP_PAD_START_CYCLES}u}"

rm -rf "$GEN"; mkdir -p "$GEN"

# section FILE FROM TO: renames a section
section() { sed -i "s/^\( *\)\.section \.$2;/\1.section .$3;/" "$1"; }

grep -v "^#" "$D/board/sections.txt" > "$GEN/sections.txt"
SRCS=""
# shellcheck disable=SC2086
for f in "$D"/lib/*.c "$D"/engine/*.c "$D"/blocks/*.c "$D"/nam/*.c "$RT/rt.c" $(for m in $LIBM; do echo "$RT/libm/$m.c"; done); do
    n=$(basename "$(dirname "$f")")-$(basename "$f" .c)
    s=$GEN/$n.s
    if grep -qx "$n" "$D/board/hot_files.txt"; then opt=-O2; else opt=-Os; fi
    # shellcheck disable=SC2086 # the flags are lists
    "$BIN/sharc-cc" -S $INC $opt $CFLAGS $PAD "$f" -o "$s"
    # the compiler makes this of a loop it takes for endless: it would halt the DSP
    if grep -q '^ *IDLE;' "$s"; then
        echo "build.sh: $n: compiled to IDLE" >&2
        exit 1
    fi
    placed=" "
    while read -r file from to; do
        case "$placed" in *" $from "*) continue ;; esac
        # shellcheck disable=SC2254 # a pattern
        case "$n" in $file) section "$s" "$from" "$to"; placed="$placed$from " ;; esac
    done < "$GEN/sections.txt"
    SRCS="$SRCS $s"
done
# the tables of the neural amp's images write inside their arenas only
if ! python3 -I "$D/tools/nam_reloc_check.py" "$D" > "$GEN/nam_reloc.txt"; then
    cat "$GEN/nam_reloc.txt" >&2
    echo "build.sh: an image in nam/ writes outside its arena" >&2
    exit 1
fi
# the count of the host link's buffers is read before and after the address it guards
python3 -I "$D/tools/read_order_check.py" "$GEN/engine-hw_spi_dma.s"
python3 -I "$D/tools/gen_imports.py" "$ABI/imports.txt" "$GEN/imports.s"
# hw_crt0.s is our own start-up (the SPI vector goes straight to the assembly handler)
# shellcheck disable=SC2086
"$BIN/sharc-build" -o "$OUT/engine.ldr" -T "$D/board/engine21469.mem" $INC --nostdlib \
    --ext-init "$D/board/ddr2.ext" "$D/engine/hw_crt0.s" $SRCS "$GEN/imports.s" \
    "$D/engine/hw_spi_dma_isr.s" "$D/engine/hw_tdm.s" "$D/engine/hw_asm.s" "$D"/asm/*.s
# the update tool recognises our programs by a mark in the image
python3 -I "$D/tools/own_mark.py" "$OUT/engine.ldr"
# DDR2 layout: sections and arenas disjoint
python3 "$D/tools/ddr2_check.py" "$OUT/engine.map" "$D/engine/board_dsp.h"
# a mend of the engine finds room for its code
python3 -I "$D/tools/room_check.py" "$OUT/engine.map" 1000
# the engine leaves the sounds their part of the stack
# shellcheck disable=SC2086
python3 -I "$D/tools/stack_check.py" $SRCS "$GEN/imports.s" "$D"/engine/hw_*.s "$D"/asm/*.s
# the interrupt handlers leave alone what the dispatcher does not save
"$BIN/sharc-objdump" -d "$OUT/engine.elf" > "$GEN/engine.dis"
python3 -I "$D/tools/isr_check.py" "$GEN/engine.dis"
# DMA index registers are compared with buffer addresses only through adsp2146x_dma.h
# (dma_index_of / dma_index_eq): their upper address bits are not kept (HWR 3-4)
if grep -nE 'REG\((II[A-Z0-9]*|ii_reg)\) *([-+^&<>]|==|!=)|([-+^&<>]|==|!=) *REG\((II[A-Z0-9]*|ii_reg)\)' "$D"/engine/*.c; then
    echo "build.sh: index register compared without dma_index_of/dma_index_eq" >&2
    exit 1
fi
# every memory's use (16-bit units) and free whole 48-bit / 32-bit words
sed -n '/^## Blocks/,/^## Sections/{/^[A-Z]/p}' "$OUT/engine.map"
