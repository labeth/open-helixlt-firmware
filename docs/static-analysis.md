# Static analysis

Every check below runs in CI and locally with one command. Run it before merging to `main`:

    scripts/lint.sh               # everything
    scripts/lint.sh clippy ratchet   # only some steps

A tool that is not installed is skipped locally with a note; CI (`LINT_STRICT=1`) treats a missing
tool as an error. Install the tools once:

    cargo install --locked cargo-deny cargo-machete@0.9.1 typos-cli@1.40.0 cargo-llvm-cov cargo-fuzz
    pip install --user ruff
    go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.7
    rustup toolchain install nightly-2026-11-26 -c miri,rust-src,llvm-tools-preview

(typos-cli and cargo-machete are pinned to the last releases that build with the project's Rust
1.94.)

## What runs

| Step (`lint.sh`) | Tool | Gate | Configuration |
|---|---|---|---|
| `fmt` | rustfmt | yes | defaults |
| `clippy` | clippy, `-D warnings`, all targets | yes | `[workspace.lints]` in `Cargo.toml`, `clippy.toml` |
| `nostd` | clippy for the embedded targets (`thumbv7em-none-eabihf`, `thumbv6m-none-eabi`) | yes | `NOSTD` in `scripts/lint.sh` |
| `ratchet` | clippy with the lints main is not yet clean for, counted per crate | counts may not rise | `lint-ratchet.toml` |
| `deny` | cargo-deny: advisories, licences, bans, sources | yes | `deny.toml` |
| `machete` | cargo-machete: unused dependencies | yes | `machete-allow.txt` |
| `typos` | typos: spelling in code, comments and docs | yes | `typos.toml` |
| `shell` | shellcheck `--severity=warning` on tracked `*.sh` | yes | |
| `python` | ruff on tracked `*.py` | yes | `ruff.toml` |
| `actions` | actionlint on `.github/workflows` | yes | |
| `c` | C: host compile with `-Wall -Wextra -Wconversion -Werror`, clang-tidy, cppcheck | yes | `scripts/c-check.sh`, `.clang-tidy` |

CI also runs the kept inputs of the fuzz targets with every push (`scripts/fuzz.sh kept`), and in
jobs of their own, weekly: new inputs for the fuzz targets
(`scripts/fuzz.sh`, nightly, docs/memory-safety.md) and a coverage report (`cargo llvm-cov`, report
only, not a gate). Miri runs in the SDK and the simulator only. Not every repository has every step; the section at the end lists what applies
here.

### Rust lints

`[workspace.lints]` in the root `Cargo.toml` holds the enforced set; every member crate opts in
with `[lints] workspace = true` (generated crates such as the PACs do not). The set:

- `unsafe_op_in_unsafe_fn` (deny), `clippy::missing_safety_doc` (deny), and the raw-pointer cast
  lints (`ptr_as_ptr`, `ptr_cast_constness`, `borrow_as_ptr`, `as_ptr_cast_mut`,
  `transmute_ptr_to_ptr`), `mem_forget`: unsafe hygiene.
- `unused_qualifications`, `dbg_macro`, `todo`: leftovers.
- A pedantic subset chosen for likely bugs and costly copies, not style: `checked_conversions`,
  `invalid_upcast_comparisons`, `mut_mut`, `ref_option_ref`, `same_functions_in_if_condition`,
  `trait_duplication_in_bounds`, `zero_sized_map_values`, `copy_iterator`,
  `no_effect_underscore_binding`, `implicit_clone`, `inconsistent_struct_constructor`,
  `large_stack_arrays`, `large_types_passed_by_value`, `manual_assert`.

Blanket `clippy::pedantic` is not enabled: most of its lints are style and would bury the useful
ones.

### The ratchet

`lint-ratchet.toml` lists lints we want but main is not yet clean for (for example
`clippy::undocumented_unsafe_blocks`, `missing_debug_implementations`, the truncating-cast lints in
register models, `indexing_slicing` / `arithmetic_side_effects` in parsers of outside input), each
with the date it was added, the reason, the crates it applies to, and the number of findings per
crate. `scripts/lint-ratchet.py` fails when a count rises, or a crate without a baseline gets a
finding. When you fix findings, lower the baselines:

    python3 scripts/lint-ratchet.py --update     # then commit lint-ratchet.toml

A lint whose counts all reach zero moves into `[workspace.lints]` and out of the ratchet.

## Suppressing a finding

Fix the finding if you can. If it is a false positive or the code is right as written, suppress it
at the smallest scope, always with a reason:

- Rust: `#[expect(clippy::cast_possible_truncation, reason = "the field is 12 bits wide (PGR 9-12)")]`
  on the item or statement. Prefer `expect` to `allow`: it warns when the suppression is no longer
  needed.
- `unsafe`: write `// SAFETY: ...` above the block, saying why every requirement of the operation
  holds.
- cargo-deny: an `ignore` entry in `deny.toml` with `reason` (and the date).
- cargo-machete: a line `crate dependency  # reason, date` in `machete-allow.txt` (for example
  a dependency used only through a feature, or whose library name differs from the package name).
- typos: a word in `typos.toml` `[default.extend-words]` (register names, identifiers).
- shellcheck: `# shellcheck disable=SC2086 # reason` on the line before.
- ruff: `# noqa: S108  reason` on the line.
- C (clang-tidy): `// NOLINT(check-name): reason` on the line, or `NOLINTNEXTLINE`.
- C (cppcheck): `// cppcheck-suppress checkId ; reason` on the line before.

Never suppress a whole crate or file to get CI green: add the lint to the ratchet instead.

## In this repository

- Workspaces: `policy/`, `host/` (the host-testable firmware crates and `ohfw-xtask`), `dsp/` (the
  DSP engine's test harness: the portable engine C built for the host, and the same sources built
  by `sharc-cc` and run in the simulator). The embedded images `host/fw/` (`ohfw-m4`, `ohfw-m0`)
  build only for their targets: `nostd` checks them, and the `no_std` host crates, with clippy for
  `thumbv7em-none-eabihf` / `thumbv6m-none-eabi`; deny and machete check them too.
- The `dsp/` tests run in release (job `dsp-tests`), with `DSP_TESTS_QUICK=1` on every push and
  the full set weekly and by hand (job `dsp-complete`). They need `sharc-cc`: CI builds it from the open-sharc-toolchain checkout and sets
  `SHARC_TOOLCHAIN_BIN`; locally set it (or `SHARC_CC`) to a release build.
- Ratchet: `dsp/` entered CI on 2026-11-27 (its default-lint findings were fixed the same day).
  `host/` also enforces `undocumented_unsafe_blocks` and `missing_debug_implementations`. Counted: the latter in `dsp/`, and
  `indexing_slicing` / `arithmetic_side_effects` in the decoders of outside data (`ohfw-proto`,
  `ohfw-store`).
- C (`scripts/c-check.sh`): the DSP engine, blocks and libraries compiled for the host with
  `-Wall -Wextra -Wconversion -Werror` (`DSP_HOST`), clang-tidy and cppcheck.
- Assembly: `dsp/build.sh` runs the whole-image hardware-loop check (job `dsp-images`).
