# Architecture (first draft, to be refined by the firmware agents)

## Instruments and features

| mode | what |
|---|---|
| Guitar | input → gate → drive/amp (neural or algorithmic) → cab IR → effects (mod, delay, reverb) → outputs; snapshots per song |
| Bass | bass amp + DI blend, compressor, octaver, envelope filter, cab IR |
| Synth | MIDI keyboard (DIN or USB) → polyphonic voices (virtual analog, FM, wavetable) → filters → effects; velocity, pitch bend, mod wheel, sustain; expression pedal as a controller |
| Drums | synthesised kits (kick/snare/hat/toms/percussion), step sequencer driven from the footswitches, patterns and chains, swing, tempo; MIDI note input for pads |
| Layering | any combination at once, e.g. guitar + drums + synth bass, each with its own chain and mix |
| Always | tuner, metronome / tap tempo, looper, MIDI clock in/out, USB audio interface (8×8), MIDI routing between DIN and USB, preset/song library, the browser editor protocol |

## Parts

| part | runs on | language |
|---|---|---|
| `host/` | LPC4350 M4 (UI, panel link, presets in our own eMMC area, MIDI, DSP boot + link, sequencer clock) and M0 (USB audio/MIDI/editor pipe) | Rust (no_std, the SDK HALs) |
| `dsp/` | both ADSP-21469: audio engine, block graph split across the two DSPs, voices, effects, I/O | C + asm with our toolchain, blocks from `open-helixlt-sounds` |
| panel | the panel controller keeps the unit's own panel firmware at first (record 3 taken from the owner's update package at build time, never stored here): changing it is the riskiest step (spec 06) | — |

The host ↔ DSP protocol, the preset format and the editor protocol are our own designs,
documented in `docs/`.
