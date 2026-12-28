> **Do not load this firmware onto a unit.** The sound engine drives data pins for which it is not recorded how it is
> known that they are outputs on this board (DPI2 of both DSPs, DAI18 of DSP 2), and others by guess if the host asks
> for them. Two outputs that work against each other can damage the unit. This holds even if simulator tests pass.
>
> **WARNING: NOT TESTED ON REAL HARDWARE.** This firmware has been tested in a simulator only. Our
> records name no firmware or sound of this project that was loaded onto a real unit, and nothing here
> counts as tested on one. For one command to a real unit they do not say which program sent it. Loading
> it can make your unit unusable for good, and may damage it or what is connected to it; very loud sound
> can harm speakers and hearing. There may be no way back to the original firmware. Do not load it onto
> a unit you cannot afford to lose. You use it at your own risk.
>
> This is an independent, unofficial project for the Line 6 Helix LT. It is not affiliated with,
> endorsed by or approved by Line 6 or Yamaha Guitar Group. Line 6 and Helix are trademarks of their
> owners and are used here only to say which unit this is for. Everything here is delivered as is,
> without any warranty; see the LICENSE file. None of this firmware has ever run on a real unit. It may
> damage a unit, and sound can suddenly be very loud.

# open-helixlt-firmware

Open firmware for the Helix LT hardware: a multi-instrument audio workstation for guitar, bass,
MIDI-keyboard synths and drums. Built with `open-helixlt-sdk` and `open-sharc-toolchain`, sounds
from `open-helixlt-sounds`, developed and tested in `open-helixlt-sim` before it touches a unit.
See `docs/architecture.md`.

## Build and test

Clone the other repositories beside this one and install the tools, as
[getting started](https://github.com/labeth/open-helixlt/blob/main/docs/getting-started.md) says. Then, in this folder:

```sh
(cd ../open-helixlt-sdk && scripts/registers.sh)          # once: the register-access code
(cd ../open-sharc-toolchain && cargo build --release)     # the compiler of the DSPs
dsp/build.sh                                              # the engine of the DSPs, dsp/target/engine.ldr
(cd host && cargo test --workspace)                       # the tests of the host's program
(cd host && cargo run -p ohfw-xtask -- build)             # the images of the host, for the simulator
(cd host && cargo run -p ohfw-xtask -- simtest smoke)     # one scenario in the simulator
(cd dsp && cargo test --release --workspace)              # the tests of the engine: about an hour of processor
```

The image of the host, `host/target/ohfw/host.img`, contains the path of the folder it was built in and of the Cargo folder, for the
messages of a panic. Both can hold your user name: whoever passes on an image passes that on too. The image is the same, byte for byte,
only when it is built in a folder with the same full path; in another folder the names of the crates change too, and with them the
order of the code.

[docs/host-testing.md](docs/host-testing.md) says more about the scenarios, and [docs/ci.md](docs/ci.md) which tests are known to fail.

Licence: GPL-3.0-or-later for every file of our own but one: `dsp/engine/hw_crt0.s` is derived from the start-up
code of open-sharc-toolchain's run-time and stays under its licence, MIT ([LICENSES/MIT.txt](LICENSES/MIT.txt)). Third-party code and fonts keep their
licences (`docs/third-party.md`).

Nothing here is loaded onto a real unit without the owner's explicit decision.

The tests on GitHub are new and have not had a complete green run yet.
An earlier history of this repository exists and is kept private.
