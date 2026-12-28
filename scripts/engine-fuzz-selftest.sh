#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Whether the fuzzer finds by itself a fault that the loader once had (docs/memory-safety.md, fault 8). In a
# copy of the engine that takes resources without words, and knows the image under check by its address, it
# must find a module that never came whole: within RUNS new scripts, from three seeds, without the kept
# script of that fault. A find counts when it is one that the fault can cause, and its script passes on the
# engine as it is. There the fuzzer must also reach every way in which a module finds no room.
#   scripts/engine-fuzz-selftest.sh [RUNS]
set -euo pipefail
RUNS=${1:-12000}
DSP=$(cd "$(dirname "$0")/../dsp" && pwd)
export SOUND_MODULE_ABI=${SOUND_MODULE_ABI:-$DSP/../../open-helixlt-sounds/crates/soundpack/abi}
DIR=$(mktemp -d)
trap 'rm -rf "$DIR"' EXIT
mkdir "$DIR/harness"
cp -R "$DSP"/{include,lib,engine,blocks,nam} "$DIR"
cp -R "$DSP/harness/fuzz" "$DIR/harness"
cd "$DIR"
harness/fuzz/build.sh healthy bump
rm harness/fuzz/regressions/empty-resource.txt

# Puts TO in the place of the only FROM of a file.
put_back() { # FILE FROM TO
    [ "$(grep -cF -- "$2" "$1")" = 1 ] || { echo "engine-fuzz-selftest: $1 has no single '$2'" >&2; exit 2; }
    python3 -I -c 'import sys
name, old, new = sys.argv[1:]
text = open(name).read()
open(name, "w").write(text.replace(old, new))' "$1" "$2" "$3"
}
put_back engine/res.c ' || words == 0u' ''
put_back engine/res.c '!mod_check_end(id)' '!mod_check_end(r->data)'
put_back engine/module.h 'int mod_check_end(uint32_t id);' 'int mod_check_end(const uint32_t *w);'
put_back engine/module.c 'int mod_check_end(uint32_t id)' 'int mod_check_end(const uint32_t *w)'
put_back engine/module.c 'chk.id != id || chk.seen != chk.words' 'chk.id == 0u || chk.w != w'

harness/fuzz/build.sh faulty bump

# What the fault can cause: a module that was not checked to its end is taken, or its class is read before all of
# it has come, or leads out of it.
CAUSED='engine-fuzz: a module that never came whole is taken|#0 .* in class_ok |engine-fuzz: the parameters of a class lie'
fail() {
    echo "engine-fuzz-selftest: $1" >&2
    cat log >&2
    exit 1
}
for seed in 1 2 3; do
    if ./faulty "$RUNS" "$seed" harness/fuzz/regressions/*.txt > log 2>&1; then
        fail "seed $seed does not find the fault in $RUNS scripts"
    fi
    grep -qE "$CAUSED" log || fail "seed $seed found something else"
    echo "seed $seed: $(grep -o 'after [0-9]* runs' log), $(grep -oE "$CAUSED" log | head -1)"
    ./healthy 0 1 "engine-fuzz-$seed.txt" > log 2>&1 || fail "seed $seed found something else: its script fails without the fault too"
done
./healthy "$((RUNS / 4))" 1 > log 2>&1 || fail "the engine as it is fails"
grep 'no room' log
if grep -q 'no room.* 0[, ]' log; then fail "a way in which a module finds no room is not reached"; fi
