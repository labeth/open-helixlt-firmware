# host/ — host-controller firmware (LPC4350 M4 + M0)

Rust (`no_std`) on open-helixlt-sdk's `lpc43xx-hal` and `helixlt-bsp`. GPL-3.0-or-later.
Runs only in the simulator (open-helixlt-sim); nothing here is loaded onto a unit.

> **Not installable.** This firmware replaces host records 0/1, which is where the unit's update
> mode lives (spec 08 §7.1; the resident loader in SPIFI flash is never written). Its
> update service (spec 08 §7, `crates/ohfw-update`) does not have all §7.8 guarantees yet, so a unit running it
> could only be updated or recovered through the debug port. The package builder refuses to
> write a unit-ready package (`ohfw-xtask` `simulator_only`). See
> `../docs/open-questions.md`.

| | |
|---|---|
| architecture | `../docs/host-architecture.md` |
| screens, controls and pages | `../docs/host-ui.md` |
| USB device | `../docs/host-usb.md` |
| presets: files and JSON | `../docs/preset-format.md` |
| editor protocol (device) | `../docs/editor-protocol-impl.md` |
| tests | `../docs/host-testing.md` |
| open points | `../docs/open-questions.md` |

```sh
cargo test                                   # all host-testable crates
cargo run -p ohfw-xtask -- preview           # UI pages as PNG (PC)
cargo run -p ohfw-xtask -- build             # images into target/ohfw/
cargo run -p ohfw-xtask -- simtest           # scenarios in the simulator
cargo run -p ohfw-xtask -- run --script F --time 3s [-- helixlt-sim args]
```

Needs the sibling checkouts `../../open-helixlt-sdk` and `../../open-helixlt-sim`, the Rust
targets `thumbv7em-none-eabihf` and `thumbv6m-none-eabi`, and `../../open-helixlt-sounds` for the
format of sound modules. The owner's own update package (`OHFW_VENDOR_HXF`), if there is one, gives the
unchanged panel firmware.
