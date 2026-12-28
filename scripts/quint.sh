#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Quint checks of the engineering model's state machines (model/behavior.yml, behavior.machines):
# engineering-model-go's engquint projects each machine to a Quint module and checks its invariants.
#
#   scripts/quint.sh generate          rewrite model/generated/quint/*.qnt from the machines
#   scripts/quint.sh check [MODE]      MODE run (default, every push), verify or both (weekly):
#                                      fails on a stale module, a violated invariant or a tool error;
#                                      rewrites model/generated/quint/results.json and the evidence
#                                      model/test-results/quint-formal.json (read by engtrace)
#   scripts/quint.sh check MODE --record-check
#                                      as check, then fail when the committed record differs
#
# Needs engquint (engineering-model-go cmd/engquint, the version of EMG_COMMIT in ci.yml) on PATH, the
# pinned Quint in ENGMOD_QUINT and, for verify, Apalache in QUINT_HOME with Java 21
# (engineering-model-go scripts/install-quint-toolchain.sh: Quint 0.33.1, Apalache 0.62.4).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
cmd=${1:-}
mode=${2:-run}
record_check=${3:-}
case "$cmd" in generate|check) ;; *) echo "usage: scripts/quint.sh generate | check [run|verify|both] [--record-check]" >&2; exit 2 ;; esac
out=model/generated/quint
evidence=model/test-results/quint-formal.json
if [ "$cmd" = generate ]; then
    rm -f "$out"/*.qnt
    engquint generate --model model/engmod.yml --out "$out"
    exit 0
fi
rc=0
export JVM_ARGS="${JVM_ARGS:--Xmx2G}" # Apalache takes 4 to 8 GB otherwise
# QUINT_CHECK_ARGS: extra engquint check flags (bounds such as --max-samples N, --timeout D), recorded in results.json
# shellcheck disable=SC2086
engquint check --model model/engmod.yml --mode "$mode" --out "$out" --evidence "$evidence" ${QUINT_CHECK_ARGS:-} || rc=$?
if [ "$record_check" = --record-check ]; then
    git diff --exit-code -- "$out/results.json" "$evidence" ||
        { echo "quint: the committed record is not that of this run; run scripts/quint.sh check $mode and commit it" >&2; rc=1; }
fi
exit $rc
