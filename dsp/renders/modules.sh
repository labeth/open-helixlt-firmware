#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the sound modules the scenes play (harness/dsp-tests/modules) into DIR.
# Usage: modules.sh DIR. SOUNDC names soundc, else a release build of open-helixlt-sounds.
set -eu
D=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$1"
for m in never shape tone; do
    [ -e "$1/$m.ohx" ] || "${SOUNDC:-$D/../../open-helixlt-sounds/target/release/soundc}" \
        build "$D/harness/dsp-tests/modules/$m.c" -o "$1/$m.ohx" > /dev/null
done
