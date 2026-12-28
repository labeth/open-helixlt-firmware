Machine-readable protocol tables (docs/dsp-protocol.md is the prose):

- `blocks.toml`: every node type of the engine itself with its parameters (index = order in the file), checked
  against the C class tables by `harness/dsp-tests/tests/table.rs`.

Row format:

    [[block]]
    type = 9
    name = "metronome"
    inputs = 0
    outputs = 2
    [[block.param]]
    name = "cutoff"
    min = 20.0
    max = 20000.0
    default = 2000.0
    unit = "Hz"          # dB, Hz, ms, s, %, semitones, "" ...
    smooth = true        # PF_SMOOTH
    int = false          # PF_INT (enumerations: add `values = ["saw", "square"]`)
