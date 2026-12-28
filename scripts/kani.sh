#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Kani proofs of the host's pure protocol code, recorded as verification evidence of the engineering
# model (model/generated/kani/results.json, read by engtrace; engineering-model-go docs/kani-proofs.md).
#
#   scripts/kani.sh           run every crate's harnesses and rewrite the committed record
#   scripts/kani.sh --check   run them and fail when the committed record differs from this run
#   scripts/kani.sh --fits    run nothing: fail when a crate has changed since its record (before a commit; lint.sh)
#
# One cargo kani run per crate (the record holds whole crates); Kani runs the harnesses one at a time.
# Needs cargo-kani (cargo install --locked kani-verifier --version 0.68.0; cargo kani setup) and engkani
# (engineering-model-go cmd/engkani) on PATH. Only Rust is proved: the DSP engine is C and assembly.
# On a shared machine, run it under a memory cap, e.g. systemd-run --user --scope -p MemoryMax=4G
# -p MemorySwapMax=0 nice -n 10 scripts/kani.sh (each harness needs well under 1 GB).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
CRATES=(host/crates/ohfw-proto)
committed=model/generated/kani/results.json
# The sum of a crate's sources as engkani records it: every Cargo.toml, Cargo.lock and .rs file with its own sum.
source_sum() (
    cd "$1"
    find . \( -name target -o -name '.?*' \) -prune -o -type f \( -name '*.rs' -o -name Cargo.toml -o -name Cargo.lock \) \
        -printf '%P\n' | LC_ALL=C sort | while read -r f; do
        printf '%s\0%s\n' "$f" "$(sha256sum <"$f" | cut -c1-64)"
    done | sha256sum | cut -c1-64
)
if [ "${1:-}" = --fits ]; then
    for c in "${CRATES[@]}"; do
        sums=$(jq -r --arg d "../$c" '.harnesses[] | select(.crateDir == $d) | .sourceSha256' "$committed" | sort -u)
        if [ "$sums" != "$(source_sum "$c")" ]; then
            echo "kani: $c has changed since its record; run scripts/kani.sh and commit $committed" >&2
            exit 1
        fi
    done
    echo "kani: the record fits the sources of ${#CRATES[@]} crate(s)"
    exit 0
fi
results=$committed
if [ "${1:-}" = --check ]; then
    results=$(mktemp); trap 'rm -f "$results" "$results.log"' EXIT
    rm -f "$results"
fi
for c in "${CRATES[@]}"; do
    log=$(mktemp)
    # a failing harness still writes its row; engkani exits 1 for it below
    # -Z stubbing: the framing proofs replace the table CRC (reasons at each #[kani::stub])
    (cd "$c" && cargo kani -Z stubbing) >"$log" 2>&1 || true
    tail -n 3 "$log"
    engkani record --model model/engmod.yml --crate "$c" --log "$log" --results "$results"
    rm -f "$log"
done
if [ "${1:-}" = --check ]; then
    if ! diff -u "$committed" "$results"; then
        echo "kani: $committed is not the record of this run; run scripts/kani.sh and commit it" >&2
        exit 1
    fi
fi
