#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Run the fuzz targets in fuzz/ (docs/static-analysis.md).
#
#   scripts/fuzz.sh kept          only the kept inputs, once (stable compiler; every push)
#   scripts/fuzz.sh               every target for 60 s (cargo-fuzz, nightly)
#   scripts/fuzz.sh 3600 reports  one target for an hour (a longer local run)
#
# The corpus grows in fuzz/corpus/<target> (not committed); fuzz/seeds.txt names the kept inputs of
# a target ("target dir"), fuzz/options.txt its own libFuzzer options. A crash is saved in
# fuzz/artifacts/<target>/; reproduce it with `cargo +nightly fuzz run --fuzz-dir . <target> <file>`, then add
# it to the kept inputs and fix it.
set -eu
cd "$(dirname "$0")/../fuzz"
if [ "${1:-}" = kept ]; then
    while read -r t dir; do
        echo "==> $t (kept inputs)"
        cargo run --locked --release --quiet --bin "$t" -- -timeout=20 "../$dir"/*
    done < seeds.txt
    exit
fi
SECS=${1:-60}
[ $# -gt 0 ] && shift
TC=${FUZZ_TOOLCHAIN:-nightly}
# --fuzz-dir: without it cargo-fuzz looks for a Cargo.toml above this directory, and there is none
TARGETS=${*:-$(cargo "+$TC" fuzz list --fuzz-dir .)}
# The host triple, explicitly: a cargo-fuzz binary built for musl (as installed in CI) would
# otherwise default to the musl target, where the sanitizers do not work.
HOST=$(rustc "+$TC" -vV | sed -n 's/^host: //p')
fail=""
for t in $TARGETS; do
    mkdir -p "corpus/$t"
    seeds=$(awk -v t="$t" '$1 == t { print "../" $2 }' seeds.txt)
    opts=$(awk -v t="$t" '$1 == t { $1 = ""; print }' options.txt)
    echo "==> $t (${SECS}s)"
    # shellcheck disable=SC2086 # seed directories and options, one word each
    if ! nice cargo "+$TC" fuzz run --fuzz-dir . -O --target "$HOST" "$t" "corpus/$t" $seeds -- \
        -max_total_time="$SECS" -max_len=4096 -rss_limit_mb=2048 -timeout=10 -print_final_stats=1 $opts; then
        fail="$fail $t"
    fi
done
if [ -n "$fail" ]; then
    echo "fuzz: crashes in:$fail (see fuzz/artifacts/)"
    exit 1
fi
echo "fuzz: no crashes"
