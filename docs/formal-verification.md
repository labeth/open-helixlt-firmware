# Formal verification

Quint specifications of the firmware's engine control, under `formal/`, checked by
`formal/check.sh` (CI: `.github/workflows/formal.yml`). Set-up, tool pinning, how to run single
commands and how to add a specification: open-helixlt-sdk `docs/formal-verification.md` (the
same tooling: `formal/tools/setup.sh`, `formal/tools/versions.env`).

    formal/tools/setup.sh && formal/check.sh        # ci level; `full` for more traces

| spec | models | properties | instances |
|---|---|---|---|
| `formal/engine/looper.qnt` | dsp/blocks/looper.c: record, overdub (lazy fold), play, reverse, half speed, undo with the background sweep, deferred overdub, clear; commands and the sweep at block starts | `audibleIsExpected`: what plays equals the loop the user expects (first take, each overdub's take on the frames it passed, UNDO = the loop before the last overdub), at every sample, during the sweep and across folds; `positionInLoop` | `looperCode` (before the fixes: fails), `looperEmptyTakeFix`, `looperOddBlock` (an odd block size), `looperFixed` |
| `formal/engine/tempo.qnt` | dsp/engine/graph.c transport_set / prepare / advance: step triggers with swing, the sync correction (docs/dsp-protocol.md §7) | `noSkipOrDouble`: no step skipped or played twice except at a jump; `slewBounded`: the correction stays within 2 steps and only shrinks between syncs | `tempoCode` (swing read at trigger time: fails), `tempoSwingLatch` |

Regressions from the counterexamples: `dsp/harness/dsp-tests/tests/formal_regressions.rs`
(a swing change while playing, an empty first take).

Not modelled: the time of a change of graph. The main loop handles at most about 100K cycles of
messages a pass (checked before each message); a block is lost only if that pass and the previous
block together exceed a block period. This is a matter of measured worst cases
(`dsp/tools/engine_cost.py`, docs/dsp-budget.md), not of the control logic.
