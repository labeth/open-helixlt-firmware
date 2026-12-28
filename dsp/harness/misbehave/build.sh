#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# An engine image that misbehaves (link.c), for the simulator only:
#
#   dsp/harness/misbehave/build.sh long-message|no-reports|lost-link|never-live|refuse-once|refuse-always|
#                                  refuse-sounds|refuse-all
#
# It is the engine of this checkout with a part of link.c in it. The path of the image is printed.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
D=$(cd "$HERE/../.." && pwd)
case "${1:-}" in
    long-message) n=1 ;;
    no-reports) n=2 ;;
    lost-link) n=3 ;;
    never-live) n=4 ;;
    refuse-once) n=5 ;;
    refuse-always) n=6 ;;
    refuse-sounds) n=7 ;;
    refuse-all) n=8 ;;
    *) sed -n '3,8s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
OUT=$D/target/misbehave/$1
SRC=$OUT/src
rm -rf "$OUT"
mkdir -p "$SRC/harness/dsp-tests"
for d in asm blocks board engine include lib nam tools build.sh; do cp -R "$D/$d" "$SRC/"; done
cp -R "$D/harness/dsp-tests/c" "$SRC/harness/dsp-tests/"
change() { # FILE DECLARATION SED: change one line of FILE so that it uses this function of link.c
    sed "$3" "$D/engine/$1" > "$OUT/$1"
    if [ "$(diff "$D/engine/$1" "$OUT/$1" | grep -c '^<')" != 1 ]; then
        echo "build.sh: $1 does not have exactly one line for: $2" >&2
        exit 1
    fi
    { echo '#include <stdint.h>'; echo "$2;"; cat "$OUT/$1"; } > "$SRC/engine/$1"
}
case "$n" in
3)
    change hw_main.c 'extern uint32_t first_words(uint32_t all)' 's/^    lp_arm(lp_buf\[0\], 0);/    lp_dma(LINK_RX_LCTL, LINK_RX_II, LINK_RX_IM, LINK_RX_C, lp_buf[0], first_words(LP_WORDS), 0);\
    lp_armed = 1;/'
    ;;
4)
    change hw_main.c 'extern int is_never_live(uint32_t op)' 's/return !end_waits();/return !(end_waits() || is_never_live(msg_op()));/'
    ;;
5 | 6 | 7 | 8)
    change hw_main.c 'extern uint32_t words_too_many(uint32_t op, uint32_t *was)' 's/(!proto_rx(pend->w, pend->n))/(!proto_rx(pend->w, pend->n + words_too_many(op, \&was)))/'
    ;;
*) change ohl.c 'struct ohl' 's/^int ohl_send(/int send_well(/' ;;
esac
cp "$HERE/link.c" "$SRC/engine/"

SIBLINGS=$D/../..
export HELIXLT_SDK="${HELIXLT_SDK:-$SIBLINGS/open-helixlt-sdk}"
export SHARC_TOOLCHAIN_SRC="${SHARC_TOOLCHAIN_SRC:-$SIBLINGS/open-sharc-toolchain}"
export SHARC_TOOLCHAIN_BIN="${SHARC_TOOLCHAIN_BIN:-$SIBLINGS/open-sharc-toolchain/target/release}"
export SOUND_MODULE_ABI="${SOUND_MODULE_ABI:-$SIBLINGS/open-helixlt-sounds/crates/soundpack/abi}"
export SHARC_CFLAGS="${SHARC_CFLAGS--fegraph -fproven-peep} -DMISBEHAVIOUR=$n"
if ! OUT_DIR=$OUT sh "$SRC/build.sh" > "$OUT/build.log" 2>&1; then
    cat "$OUT/build.log" >&2
    exit 1
fi
sha256sum "$OUT/engine.ldr" >&2
echo "$OUT/engine.ldr"
