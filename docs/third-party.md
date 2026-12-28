# Third-party code and formats

## host/ (Rust crates from crates.io, linked, not vendored)

| crate | version | licence | use |
|---|---|---|---|
| cortex-m | 0.7 | MIT OR Apache-2.0 | M4/M0 core access, critical sections |
| cortex-m-rt | 0.7 | MIT OR Apache-2.0 | start-up, vector table, exceptions |
| embedded-alloc | 0.6 | MIT OR Apache-2.0 | heap allocator on the M4 |
| `ed25519-compact` | 2.6 | MIT, "Copyright (c) 2020-2026 Frank Denis" | signatures of sound modules, M4 |
| object | 0.39 | MIT OR Apache-2.0 | ELF reading in the build tool (PC) |

From the sibling open-helixlt-sounds (GPL-3.0-or-later): `soundpack` (content verification on
import, M4). From the sibling open-helixlt-sdk (GPL-3.0-or-later): `lpc43xx-hal`, `lpc43xx-pac`, `helixlt-bsp` (firmware),
`hxpkg` (build tool). Algorithms cited in code: CRC-32
(IEEE 802.3/zlib), USB MIDI 1.0, UAC2, USB MSC BOT 1.0 and SPC/SBC, Microsoft
FAT specification v1.03, Microsoft OS 2.0 descriptors, WebUSB, RFC 8259 (JSON).

## host/crates/ohfw-gfx/fonts (screen fonts)

| piece | version | licence | origin | files |
|---|---|---|---|---|
| Open Sans Semibold and Bold | 1.10 (Debian/Ubuntu package fonts-open-sans 1.11-2) | Apache-2.0, "Digitized data copyright (c) 2010-2011, Google Corporation." | https://www.opensans.com/, designed by Steve Matteson | `s.bin`, `m.bin`, `l.bin`, `xl.bin`, `xxl.bin`: rasterised to 4-bit coverage at fixed sizes by `generate.py` (a modification); licence text in `LICENSE-Apache-2.0` |

Apache-2.0 may be combined with GPL-3.0. The icons (`icons*.bin`) are our own drawings, in
`generate.py`. Pillow (HPND) runs the generator on the PC and is not in the firmware.

## dsp/

Firmware (C and assembly, runs on the DSPs): our own code, except
`dsp/engine/ohl.{c,h}`, open-helixlt-sdk `templates/dsp/ohl/ohl.{c,h}` (OHL link protocol:
constant CRC table, a repeated RESTART of an adopted epoch no longer resets the receiver, a message that cannot arrive breaks the stream at once, straight copies into and out of the ring; vendored without its links to requirements, and with one CRC table of the SDK's four: 768 words less. Its `ohl_rx_push` frame finder is not used: `hw_spi_dma.c` scans its DMA ring once per frame at both half-word phases), `dsp/engine/adsp2146x_dma.h` (open-helixlt-sdk crates/adsp2146x-defs, the DMA index-register compare helpers, vendored unchanged), and `dsp/engine/hw_spi_dma.{c,h}`,
derived from the SDK template's `link_dma.{c,h}` (chained-DMA driver). All of these are our own, GPL-3.0-or-later. Build-time: open-sharc-toolchain (GPL-3.0-or-later) compiles and links, its `libsharc-rt` (MIT, [LICENSES/MIT.txt](../LICENSES/MIT.txt))
is linked into the image (run-time helpers; `dsp/engine/hw_crt0.s` is its crt0 with one
vector changed, and with a dispatcher from the toolchain's dispatcher, shortened for this engine: the head of
the file names the registers that it does not save, and `dsp/tools/isr_check.py` holds that on the image; MIT).
`dsp/asm/snd_nam_nano.s` (`sound_dsp::wavenet::generate_shared` for the nano preset plus
`wload::load_asm` and `reloc_asm`) and `dsp/nam/nam_nano_img.inc` (`wload::c_source`,
packed by `dsp/tools/nam_pack.py`) are generated from open-helixlt-sounds (GPL-3.0-or-later)
by its generator at the time, and likewise `snd_nam_feather.s` / `nam_feather_img.inc` (feather preset) and
`snd_nam_n4x7_2x3.s` / `nam_n4x7_2x3_img.inc` (the architecture of
`crates/sound-bench/models/clean-amp-4x7-2x3.nam`).
Algorithms are cited in the sources (RBJ biquad cookbook, YIN, ...).

Host-side tools in `dsp/harness/` (PC only, never in the firmware image), crates.io:

| crate | version | licence | use |
|---|---|---|---|
| cc | 1.11 | MIT OR Apache-2.0 | builds the engine's portable C for the build host (test reference) |
| toml | 0.8 | MIT OR Apache-2.0 | reads `dsp/proto/blocks.toml` in a test |

Path dependencies: open-helixlt-sim (GPL-3.0-or-later: `sharc`, `adsp2146x`, `board`, `sim-core`),
open-sharc-toolchain (GPL-3.0-or-later: `sharc-as`, `sharc-ld`), open-helixlt-sdk (GPL-3.0-or-later: `helixlt-bsp`),
open-helixlt-sounds (GPL-3.0-or-later: `sound-bench`, `sound-ref`). The other crates in
`dsp/Cargo.lock` (adler2, block-buffer, cfg-if, const-oid, crc32fast, crypto-common, digest,
equivalent, find-msvc-tools, flate2, hashbrown, hybrid-array, indexmap, itoa, md-5, memchr,
miniz_oxide, proc-macro2, quote, serde, serde_core, serde_derive, serde_json, serde_spanned,
shlex, simd-adler32, syn, toml_datetime, toml_edit, toml_write, typenum, unicode-ident, winnow,
zlib-rs, zmij) come in through those path dependencies and are recorded in their repositories'
third-party lists; all are MIT, Apache-2.0, Zlib or BSD style.

<!-- dependency table: generated from Cargo.lock, do not edit below -->

## Rust dependencies (dsp/Cargo.lock)

| crate | version | licence | source |
|---|---|---|---|
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| `allocator-api2` | 0.2.22 | MIT OR Apache-2.0 | https://github.com/zakarumych/allocator-api2 |
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 | https://github.com/dtolnay/anyhow |
| `arbitrary` | 1.5.0 | MIT OR Apache-2.0 | https://github.com/rust-fuzz/arbitrary/ |
| `bare-metal` | 0.2.5 | MIT OR Apache-2.0 | https://github.com/japaric/bare-metal |
| `bitfield` | 0.13.2 | MIT OR Apache-2.0 | https://github.com/dzamlo/rust-bitfield |
| `bitflags` | 1.3.2 | MIT/Apache-2.0 | https://github.com/bitflags/bitflags |
| `block-buffer` | 0.12.1 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| `bumpalo` | 3.20.4 | MIT OR Apache-2.0 | https://github.com/fitzgen/bumpalo |
| `cadical` | 0.1.16 | MIT | https://github.com/mmaroti/cadical-rs/ |
| `cc` | 1.11.3 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| `const-oid` | 0.10.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats |
| `cortex-m` | 0.7.10 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-macros` | 0.7.8 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-rt` | 0.7.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-rt-macros` | 0.7.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cranelift-assembler-x64` | 0.134.4 | Apache-2.0 WITH LLVM-exception |  |
| `cranelift-assembler-x64-meta` | 0.134.4 | Apache-2.0 WITH LLVM-exception |  |
| `cranelift-bforest` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-bitset` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-codegen` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-codegen-meta` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-codegen-shared` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-control` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-entity` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-frontend` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-isle` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime/tree/main/cranelift/isle |
| `cranelift-jit` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-module` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-native` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `cranelift-srcgen` | 0.134.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| `critical-section` | 1.2.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/critical-section |
| `crypto-common` | 0.2.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| `digest` | 0.11.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| `embedded-hal` | 0.2.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `embedded-hal` | 1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `embedded-io` | 0.6.1 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| `find-msvc-tools` | 0.1.15 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| `fnv` | 1.0.7 | Apache-2.0 / MIT | https://github.com/servo/rust-fnv |
| `foldhash` | 0.2.0 | Zlib | https://github.com/orlp/foldhash |
| `getrandom` | 0.4.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| `gimli` | 0.33.0 | MIT OR Apache-2.0 | https://github.com/gimli-rs/gimli |
| `hashbrown` | 0.16.1 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| `hashbrown` | 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| `heck` | 0.5.0 | MIT OR Apache-2.0 | https://github.com/withoutboats/heck |
| `hybrid-array` | 0.4.15 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array |
| `indexmap` | 2.14.2 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| `itoa` | 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| `jobserver` | 0.1.36 | MIT OR Apache-2.0 | https://github.com/rust-lang/jobserver-rs |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| `libm` | 0.2.16 | MIT | https://github.com/rust-lang/compiler-builtins |
| `log` | 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| `mach2` | 0.4.3 | BSD-2-Clause OR MIT OR Apache-2.0 | https://github.com/JohnTitor/mach2 |
| `md-5` | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| `memchr` | 2.8.3 | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| `memmap2` | 0.9.12 | MIT OR Apache-2.0 | https://github.com/RazrFalcon/memmap2-rs |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `nb` | 0.1.3 | MIT OR Apache-2.0 | https://github.com/rust-embedded/nb |
| `nb` | 1.1.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/nb |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| `r-efi` | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi |
| `regalloc2` | 0.15.3 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/regalloc2 |
| `region` | 3.0.2 | MIT | https://github.com/darfink/region-rs |
| `rustc-hash` | 2.1.3 | Apache-2.0 OR MIT | https://github.com/rust-lang/rustc-hash |
| `rustc_version` | 0.2.3 | MIT/Apache-2.0 | https://github.com/Kimundi/rustc-version-rs |
| `semver` | 0.9.0 | MIT/Apache-2.0 | https://github.com/steveklabnik/semver |
| `semver-parser` | 0.7.0 | MIT/Apache-2.0 | https://github.com/steveklabnik/semver-parser |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_core` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_derive` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_json` | 1.0.157 | MIT OR Apache-2.0 | https://github.com/serde-rs/json |
| `serde_spanned` | 0.6.9 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | https://github.com/comex/rust-shlex |
| `simd-adler32` | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 |
| `smallvec` | 1.16.6 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec |
| `stable_deref_trait` | 1.2.1 | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `target-lexicon` | 0.13.6 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/target-lexicon |
| `toml` | 0.8.23 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_datetime` | 0.6.11 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_edit` | 0.22.27 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_write` | 0.1.2 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `typenum` | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| `vcell` | 0.1.3 | MIT OR Apache-2.0 | https://github.com/japaric/vcell |
| `void` | 1.0.2 | MIT | https://github.com/reem/rust-void.git |
| `volatile-register` | 0.2.2 | MIT OR Apache-2.0 | https://github.com/rust-embedded/volatile-register |
| `wasmtime-internal-core` | 47.0.4 | Apache-2.0 WITH LLVM-exception |  |
| `wasmtime-internal-jit-icache-coherence` | 47.0.4 | Apache-2.0 WITH LLVM-exception | https://github.com/bytecodealliance/wasmtime |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-sys` | 0.52.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-targets` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_aarch64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_aarch64_msvc` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_i686_gnu` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_i686_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_i686_msvc` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnu` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnullvm` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows_x86_64_msvc` | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `winnow` | 0.7.15 | MIT | https://github.com/winnow-rs/winnow |
| `zlib-rs` | 0.6.9 | Zlib | https://github.com/trifectatechfoundation/zlib-rs |
| `zmij` | 1.0.23 | MIT | https://github.com/dtolnay/zmij |

## Rust dependencies (fuzz/Cargo.lock)

| crate | version | licence | source |
|---|---|---|---|
| `arbitrary` | 1.5.0 | MIT OR Apache-2.0 | https://github.com/rust-fuzz/arbitrary/ |
| `cc` | 1.12.0 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| `ed25519-compact` | 2.6.1 | MIT | https://github.com/jedisct1/rust-ed25519-compact |
| `find-msvc-tools` | 0.1.16 | MIT OR Apache-2.0 | https://github.com/rust-lang/cc-rs |
| `getrandom` | 0.4.3 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| `jobserver` | 0.1.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/jobserver-rs |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| `libfuzzer-sys` | 0.4.13 | (MIT OR Apache-2.0) AND NCSA | https://github.com/rust-fuzz/libfuzzer |
| `r-efi` | 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi |
| `shlex` | 2.0.1 | MIT OR Apache-2.0 | https://github.com/comex/rust-shlex |

## Rust dependencies (host/Cargo.lock)

| crate | version | licence | source |
|---|---|---|---|
| `adler2` | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| `anstream` | 1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| `anstyle` | 1.0.14 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| `anstyle-parse` | 1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| `anstyle-query` | 1.1.5 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| `anstyle-wincon` | 3.0.11 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| `bare-metal` | 0.2.5 | MIT OR Apache-2.0 | https://github.com/japaric/bare-metal |
| `bitfield` | 0.13.2 | MIT OR Apache-2.0 | https://github.com/dzamlo/rust-bitfield |
| `bitflags` | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| `block-buffer` | 0.10.4 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| `bumpalo` | 3.20.4 | MIT OR Apache-2.0 | https://github.com/fitzgen/bumpalo |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| `clap` | 4.6.10 | MIT OR Apache-2.0 | https://github.com/clap-rs/clap |
| `clap_builder` | 4.6.10 | MIT OR Apache-2.0 | https://github.com/clap-rs/clap |
| `clap_derive` | 4.6.9 | MIT OR Apache-2.0 | https://github.com/clap-rs/clap |
| `clap_lex` | 1.1.2 | MIT OR Apache-2.0 | https://github.com/clap-rs/clap |
| `colorchoice` | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-cli/anstyle.git |
| `core-foundation` | 0.10.1 | MIT OR Apache-2.0 | https://github.com/servo/core-foundation-rs |
| `core-foundation-sys` | 0.8.7 | MIT OR Apache-2.0 | https://github.com/servo/core-foundation-rs |
| `cortex-m` | 0.7.10 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-macros` | 0.7.8 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-rt` | 0.7.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-rt-macros` | 0.7.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cpufeatures` | 0.2.17 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| `crc32fast` | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| `critical-section` | 1.2.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/critical-section |
| `crypto-common` | 0.1.7 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| `digest` | 0.10.7 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| `ed25519-compact` | 2.6.1 | MIT | https://github.com/jedisct1/rust-ed25519-compact |
| `embedded-hal` | 0.2.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `embedded-hal` | 1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `embedded-io` | 0.6.1 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `equivalent` | 1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| `errno` | 0.3.15 | MIT OR Apache-2.0 | https://github.com/lambda-fairy/rust-errno |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| `futures-core` | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| `futures-task` | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| `futures-util` | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| `generic-array` | 0.14.7 | MIT | https://github.com/fizyk20/generic-array.git |
| `hashbrown` | 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| `heck` | 0.5.0 | MIT OR Apache-2.0 | https://github.com/withoutboats/heck |
| `indexmap` | 2.14.2 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| `io-kit-sys` | 0.5.0 | MIT OR Apache-2.0 | https://github.com/jtakakura/io-kit-rs |
| `is_terminal_polyfill` | 1.70.2 | MIT OR Apache-2.0 | https://github.com/polyfill-rs/is_terminal_polyfill |
| `js-sys` | 0.3.107 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| `linked_list_allocator` | 0.10.6 | Apache-2.0/MIT | https://github.com/phil-opp/linked-list-allocator |
| `linux-raw-sys` | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| `log` | 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| `mach2` | 0.5.0 | BSD-2-Clause OR MIT OR Apache-2.0 | https://github.com/JohnTitor/mach2 |
| `md-5` | 0.10.6 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| `memchr` | 2.8.3 | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `nb` | 0.1.3 | MIT OR Apache-2.0 | https://github.com/rust-embedded/nb |
| `nb` | 1.1.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/nb |
| `nusb` | 0.2.9 | Apache-2.0 OR MIT | https://github.com/kevinmehall/nusb |
| `object` | 0.39.1 | Apache-2.0 OR MIT | https://github.com/gimli-rs/object |
| `once_cell` | 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| `once_cell_polyfill` | 1.70.2 | MIT OR Apache-2.0 | https://github.com/polyfill-rs/once_cell_polyfill |
| `pin-project-lite` | 0.2.19 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| `rustc_version` | 0.2.3 | MIT/Apache-2.0 | https://github.com/Kimundi/rustc-version-rs |
| `rustix` | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| `rustversion` | 1.0.23 | MIT OR Apache-2.0 | https://github.com/dtolnay/rustversion |
| `semver` | 0.9.0 | MIT/Apache-2.0 | https://github.com/steveklabnik/semver |
| `semver-parser` | 0.7.0 | MIT/Apache-2.0 | https://github.com/steveklabnik/semver-parser |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_core` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_derive` | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| `serde_spanned` | 0.6.9 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `sha2` | 0.10.9 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| `simd-adler32` | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 |
| `slab` | 0.4.12 | MIT | https://github.com/tokio-rs/slab |
| `strsim` | 0.11.1 | MIT | https://github.com/rapidfuzz/strsim-rs |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `tokio` | 1.54.1 | MIT | https://github.com/tokio-rs/tokio |
| `toml` | 0.8.23 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_datetime` | 0.6.11 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_edit` | 0.22.27 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `toml_write` | 0.1.2 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| `typenum` | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| `utf8parse` | 0.2.2 | Apache-2.0 OR MIT | https://github.com/alacritty/vte |
| `vcell` | 0.1.3 | MIT OR Apache-2.0 | https://github.com/japaric/vcell |
| `version_check` | 0.9.5 | MIT/Apache-2.0 | https://github.com/SergioBenitez/version_check |
| `void` | 1.0.2 | MIT | https://github.com/reem/rust-void.git |
| `volatile-register` | 0.2.2 | MIT OR Apache-2.0 | https://github.com/rust-embedded/volatile-register |
| `wasm-bindgen` | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen |
| `wasm-bindgen-futures` | 0.4.80 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures |
| `wasm-bindgen-macro` | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| `wasm-bindgen-macro-support` | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| `wasm-bindgen-shared` | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| `web-sys` | 0.3.107 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys |
| `windows-link` | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| `winnow` | 0.7.15 | MIT | https://github.com/winnow-rs/winnow |
| `zlib-rs` | 0.6.9 | Zlib | https://github.com/trifectatechfoundation/zlib-rs |

## Rust dependencies (host/fw/Cargo.lock)

| crate | version | licence | source |
|---|---|---|---|
| `bare-metal` | 0.2.5 | MIT OR Apache-2.0 | https://github.com/japaric/bare-metal |
| `bitfield` | 0.13.2 | MIT OR Apache-2.0 | https://github.com/dzamlo/rust-bitfield |
| `cfg-if` | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| `const-default` | 1.0.0 | MIT | https://github.com/AerialX/const-default.rs |
| `cortex-m` | 0.7.10 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-macros` | 0.7.8 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-rt` | 0.7.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `cortex-m-rt-macros` | 0.7.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/cortex-m |
| `critical-section` | 1.2.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/critical-section |
| `ed25519-compact` | 2.6.1 | MIT | https://github.com/jedisct1/rust-ed25519-compact |
| `embedded-alloc` | 0.6.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-alloc |
| `embedded-hal` | 0.2.7 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `embedded-hal` | 1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `embedded-hal-nb` | 1.0.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `embedded-io` | 0.6.1 | MIT OR Apache-2.0 | https://github.com/rust-embedded/embedded-hal |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| `linked_list_allocator` | 0.10.6 | Apache-2.0/MIT | https://github.com/phil-opp/linked-list-allocator |
| `nb` | 0.1.3 | MIT OR Apache-2.0 | https://github.com/rust-embedded/nb |
| `nb` | 1.1.0 | MIT OR Apache-2.0 | https://github.com/rust-embedded/nb |
| `proc-macro2` | 1.0.107 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| `quote` | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| `rlsf` | 0.2.3 | MIT/Apache-2.0 | https://github.com/yvt/rlsf |
| `rustc_version` | 0.2.3 | MIT/Apache-2.0 | https://github.com/Kimundi/rustc-version-rs |
| `rustversion` | 1.0.23 | MIT OR Apache-2.0 | https://github.com/dtolnay/rustversion |
| `semver` | 0.9.0 | MIT/Apache-2.0 | https://github.com/steveklabnik/semver |
| `semver-parser` | 0.7.0 | MIT/Apache-2.0 | https://github.com/steveklabnik/semver-parser |
| `syn` | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `syn` | 3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| `unicode-ident` | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| `vcell` | 0.1.3 | MIT OR Apache-2.0 | https://github.com/japaric/vcell |
| `void` | 1.0.2 | MIT | https://github.com/reem/rust-void.git |
| `volatile-register` | 0.2.2 | MIT OR Apache-2.0 | https://github.com/rust-embedded/volatile-register |

## Rust dependencies (host/tools/ohfw-ux/Cargo.lock)

| crate | version | licence | source |
|---|---|---|---|
| `ed25519-compact` | 2.6.1 | MIT | https://github.com/jedisct1/rust-ed25519-compact |

## Rust dependencies (policy/Cargo.lock)

| crate | version | licence | source |
|---|---|---|---|
| `arraydeque` | 0.5.1 | MIT/Apache-2.0 | https://github.com/andylokandy/arraydeque |
| `foldhash` | 0.1.5 | Zlib | https://github.com/orlp/foldhash |
| `hashbrown` | 0.15.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| `hashlink` | 0.10.0 | MIT OR Apache-2.0 | https://github.com/kyren/hashlink |
| `yaml-rust2` | 0.10.4 | MIT OR Apache-2.0 | https://github.com/Ethiraric/yaml-rust2 |
