# Continuous integration

`.github/workflows/ci.yml` runs on every push to `main` and on pull requests, with
`permissions: contents: read`. Jobs:

| job | what |
|---|---|
| `rust` | `cargo fmt --check` on this workspace's own packages (not the siblings' path dependencies), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` on Rust 1.94.0 (bump `RUST_VERSION` together with the local toolchain) |
| `deny` | `cargo deny check licenses bans sources` against `deny.toml` (this repository's licence allow-list) |
| `dsp-images` | builds the DSP engine image with `sharc-build` at the firmware's pinned toolchain commit (`dsp/TOOLCHAIN_PIN`); its whole-image hardware-loop check (PGR 4-54..4-74) fails the job on any violation |
| `memory-safety` | builds sir-bounds at `dsp/tools/bounds/TOOLCHAIN_PIN` and runs `dsp/tools/bounds/check.sh`: the bounds of every load and store of the engine image's C, the SDK DSP template and the sounds kernels' C against the accepted lists (`*.accepted`, which may only shrink); uploads the reports as `bounds-reports` (docs/memory-safety.md) |
| `model` | builds the engineering-model-go CLIs at a pinned commit (`EMG_COMMIT`), runs `scripts/quint.sh check` (the committed Quint modules of the behavior machines must match the model and every invariant must hold: `run` on each push, `both`, i.e. run and Apalache verify, weekly and on manual dispatch) and then `model/generate.sh` (validation at the model's tier, product) and uploads the rendered documentation as the artifact `model-docs` with the sibling models in a workspace file; then the code health at that tier: `enghealth scan --fail-on-error`, `enghealth baseline write --check` (model/health-baseline.json is exactly the current debt) and, on pull requests, `enghealth check` against the base branch (ADR-FW-HEALTH-BASELINE) |
| `kani` | weekly and manual only: `scripts/kani.sh --check`, the Kani proofs of the host's protocol code; the committed record `model/generated/kani/results.json` must be this run's (ADR-FW-KANI); `scripts/lint.sh kani` says in a second, before a commit, whether the record still fits the sources |
| `dsp-tests` | the DSP tests in their short set (`DSP_TESTS_QUICK=1`), the host link and playing while modules arrive (`scripts/dsp_checks.py run push`), and the simulator's fast tiers against its reference |
| `dsp-complete` | the DSP tests at full length and every check on the simulated board, and the tests with the engine's host build under the sanitizers; in five parts (the checks: `scripts/dsp_checks.py list`) |
| `lint` | the other steps of `scripts/lint.sh`, and the kept scripts and inputs of the fuzzers |
| `coverage` | line coverage of the host's crates; a report, not a gate |

`.github/workflows/simtest.yml` runs the host firmware in the simulator: every scenario but those that need the panel's
own firmware ([host-testing.md](host-testing.md), section 2), in four parts (`scripts/simtest_parts.py`).

This repository has no root Cargo workspace: the jobs run each Cargo package directory separately.

## Sibling repositories

The workspace and the model depend on the sibling repositories, which are public. The action
`.github/actions/neighbours` checks all of them out next to this one, for every job: the compiler at `dsp/TOOLCHAIN_PIN` (for the memory checks at `dsp/tools/bounds/TOOLCHAIN_PIN`), `open-helix-sim` and `open-helixlt-sdk` at their pinned commits, the public DSP simulator (for the compiler's own tests) at `dsp/SHARC_SIM_PIN`, and `open-sharc-sounds` and `open-sound-studio` at their newest main. It needs no key and no
token, and no job uses a secret, because anyone can open a pull request here. For the same reason every
action of others is named by its commit, with the version beside it, and each tool has a fixed version.

The SDK does not distribute the processor's register code: the action `.github/actions/registers` makes it with the
SDK's `scripts/registers.sh`, for the jobs that build the unit's programs or test `host/`. On your own computer, run
that script once in the SDK before the first build.

Cargo builds are cached with `Swatinem/rust-cache`.

## Known to fail

On 28 December 2026 these are red.

| Check | Where it runs | Why |
|---|---|---|
| `module_check`, `guard_check`, four of the five parts of `times_check` | weekly | they do not reckon with the one bit by which our words reach the converters later; at the right level they pass |
| `times_check`, fifth part | weekly | once in 437 blocks a piece of idle work waited, though by the test's reckoning it would have fitted, by 174 of 300,000 cycles |
| `switch_check` | weekly | in the two largest scenes 2 and 3 of 24 blocks are to spare when new sounds are ready, and our margin is 6; no block was late |
| `det_check` | weekly | its second engine, built with another setting of the compiler, does not fit into its memory |
| `memory-safety` | weekly | since 2 January 2027 the checker has a verdict on the engine and the link's code passes, but 70 entries of the engine go beyond its list: read, and none found wrong ([memory safety](memory-safety.md)) |
| the hand-off between the DSPs | by hand, with `library/test/rig_played.py` of the sounds | at the load of 4 of the 36 rigs (`harmony`, `modern`, `octavefuzz`, `slide`) DSP 2 counts 2 missed blocks while the new graphs go live; [the protocol](dsp-protocol.md) asks for 0. With `octavefuzz` it depends on the time of the start: sent 60 ms later there were none. The engine or the simulator's timing, not settled |
| the fuzz target `reports` | weekly | it does not know that the list of the allowed sounds is written, too |

What each of them means for a unit: [status](https://github.com/labeth/open-helixlt/blob/main/docs/status.md).

## Known debt

`model/health-baseline.json` lists 61 findings on code health in 24 files below the floor of 10.0, most of them in the rescue image and its tools. All were there before
28 December 2026. The project owner accepted on that day that they are listed openly as debt (ADR-FW-HEALTH-DEBT-RELEASE);
nobody has gone through the single findings. A new or worse finding fails the job `model`, and the list may only get shorter.

## When

Every push to `main` and every pull request: the short jobs. Weekly, by hand on a branch (`workflow_dispatch`)
and before a piece goes to main: all of them (ADR-FW-CI-MINUTES). These jobs are new on GitHub: until
the first complete green run there, a red one can be a fault of the workflow.

The long runs are divided among several machines. The last job of `simtest` fails unless every scenario has passed
in exactly one part, and a test of `scripts/dsp_checks.py` fails when a check of the engine is in no part.

The policy test `workflow_files_parse` fails if a workflow file is not valid YAML, because GitHub then runs nothing.
