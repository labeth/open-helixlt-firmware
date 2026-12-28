// ENGMODEL-OWNER-UNIT: FU-FW-UI
//! Made-up module descriptions that use every control: for previews, tests and fixtures. They
//! describe no real sound.
use crate::ui::{F_INT, F_IR, F_MODEL, F_SMOOTH, F_TEMPO};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// One control: label, widget, range (min, max, default, step), unit, scale, choices, tooltip.
#[derive(Debug)]
pub struct Ctl {
    pub label: &'static str,
    pub widget: &'static str,
    pub range: [f32; 4],
    pub unit: &'static str,
    pub scale: &'static str,
    pub choices: &'static [&'static str],
    pub tip: &'static str,
}

#[derive(Debug)]
pub struct Sample {
    pub name: &'static str,
    pub module: &'static str,
    pub class: u32,
    pub class_name: &'static str,
    pub io: (u32, u32),
    pub cycles: u32,
    pub tempo: bool,
    pub pages: &'static [(&'static str, &'static [Ctl])],
}

// TRLC-LINKS: REQ-FW-258
const fn ctl(label: &'static str, widget: &'static str, tip: &'static str) -> Ctl {
    Ctl {
        label,
        widget,
        range: SW,
        unit: "",
        scale: "lin",
        choices: &[],
        tip,
    }
}

impl Ctl {
    // TRLC-LINKS: REQ-FW-258
    const fn range(self, range: [f32; 4], unit: &'static str) -> Ctl {
        Ctl {
            range,
            unit,
            ..self
        }
    }
    // TRLC-LINKS: REQ-FW-258
    const fn log(self) -> Ctl {
        Ctl {
            scale: "log",
            ..self
        }
    }
    // TRLC-LINKS: REQ-FW-258
    const fn list(self, choices: &'static [&'static str]) -> Ctl {
        Ctl {
            range: [0.0, choices.len() as f32 - 1.0, 0.0, 1.0],
            choices,
            ..self
        }
    }
}

const P: [f32; 4] = [0.0, 100.0, 50.0, 1.0];
const DB: [f32; 4] = [-24.0, 24.0, 0.0, 0.1];
const SW: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const SYNC: &[&str] = &[
    "Off", "1/16T", "1/32.", "1/16", "1/8T", "1/16.", "1/8", "1/4T", "1/8.", "1/4", "1/2T", "1/4.",
    "1/2", "1/1T", "1/2.", "1/1",
];

pub const DRIVE: Sample = Sample {
    name: "Green Drive",
    module: "org.openhelix.drive.green",
    class: 1,
    class_name: "drive",
    io: (1, 1),
    cycles: 9_600,
    tempo: false,
    pages: &[
        (
            "Main",
            &[
                ctl(
                    "Drive",
                    "knob",
                    "How hard the signal is pushed into the clipping stage",
                )
                .range([0.0, 100.0, 62.0, 1.0], "%"),
                ctl("Tone", "knob", "Cut-off of the tone filter")
                    .range([200.0, 8000.0, 1250.0, 1.0], "Hz")
                    .log(),
                ctl("Level", "knob", "Output level").range([-40.0, 12.0, -3.5, 0.1], "dB"),
                ctl("Clipping", "menu", "Shape of the clipping stage").list(&[
                    "Soft",
                    "Hard",
                    "Germanium",
                    "LED",
                    "Asymmetric",
                    "Fold",
                ]),
                ctl("Voice", "radio", "Bass before the clipping stage")
                    .list(&["Classic", "Open", "Tight"]),
                ctl("Boost", "switch", "12 dB more into the clipping stage")
                    .range([0.0, 1.0, 1.0, 1.0], ""),
            ],
        ),
        (
            "Mix",
            &[
                ctl("Dry", "slider", "Dry signal beside the drive").range(P, "%"),
                ctl(
                    "Bias",
                    "knob",
                    "Offset of the clipping stage: more even harmonics",
                )
                .range([-1.0, 1.0, -0.35, 0.01], ""),
                ctl("Kick", "button", "Hold for a push into the red"),
                ctl("Stages", "number", "Clipping stages in a row").range([1.0, 4.0, 2.0, 1.0], ""),
                ctl("Output", "meter", "Level after the drive")
                    .range([-60.0, 6.0, -60.0, 0.0], "dB"),
            ],
        ),
    ],
};

pub const GATE: Sample = Sample {
    name: "Noise Gate",
    module: "org.openhelix.dynamics.gate",
    class: 4,
    class_name: "dynamics",
    io: (1, 1),
    cycles: 2_100,
    tempo: false,
    pages: &[(
        "Main",
        &[
            ctl("Threshold", "knob", "Below this level the gate closes")
                .range([-90.0, 0.0, -54.0, 0.5], "dB"),
            ctl("Release", "knob", "How fast the gate closes")
                .range([10.0, 2000.0, 180.0, 1.0], "ms")
                .log(),
            ctl("Range", "knob", "How much the closed gate takes away")
                .range([-90.0, 0.0, -60.0, 1.0], "dB"),
            ctl("Gain", "meter", "What the gate is doing").range([-60.0, 0.0, -60.0, 0.0], "dB"),
        ],
    )],
};

pub const AMP: Sample = Sample {
    name: "British Lead 50",
    module: "org.openhelix.amp.lead50",
    class: 2,
    class_name: "amp",
    io: (1, 1),
    cycles: 38_000,
    tempo: false,
    pages: &[
        (
            "Channel",
            &[
                ctl("Gain", "knob", "Preamplifier gain").range([0.0, 10.0, 6.4, 0.1], ""),
                ctl("Bass", "knob", "Low tone control").range([0.0, 10.0, 4.5, 0.1], ""),
                ctl("Middle", "knob", "Middle tone control").range([0.0, 10.0, 7.0, 0.1], ""),
                ctl("Treble", "knob", "High tone control").range([0.0, 10.0, 5.5, 0.1], ""),
                ctl("Presence", "knob", "Highs in the power stage")
                    .range([0.0, 10.0, 5.0, 0.1], ""),
                ctl("Master", "knob", "Level into the power stage")
                    .range([0.0, 10.0, 4.2, 0.1], ""),
            ],
        ),
        (
            "Power",
            &[
                ctl("Sag", "knob", "Give of the supply on loud notes").range(P, "%"),
                ctl("Bias", "knob", "Idle current of the power stage").range(P, "%"),
                ctl("Bright", "switch", "Bright capacitor"),
            ],
        ),
    ],
};

const ITEM: [f32; 4] = [0.0, 64.0, 0.0, 1.0];

pub const IRCAB: Sample = Sample {
    name: "IR Cabinet",
    module: "org.openhelix.cab.ir",
    class: 3,
    class_name: "cab",
    io: (1, 2),
    cycles: 21_000,
    tempo: false,
    pages: &[(
        "Cabinet",
        &[
            ctl("Response", "ir", "The cabinet's impulse response").range(ITEM, ""),
            ctl("Low Cut", "knob", "High-pass after the cabinet")
                .range([20.0, 500.0, 80.0, 1.0], "Hz")
                .log(),
            ctl("High Cut", "knob", "Low-pass after the cabinet")
                .range([1000.0, 20000.0, 8000.0, 10.0], "Hz")
                .log(),
            ctl("Mix", "knob", "Cabinet sound against the direct one").range(P, "%"),
            ctl("Level", "knob", "Output level").range(DB, "dB"),
        ],
    )],
};
pub const CAB: Sample = Sample {
    name: "4x12 Closed",
    module: "org.openhelix.cab.c412",
    class: 3,
    class_name: "cab",
    io: (1, 2),
    cycles: 38_000,
    tempo: false,
    pages: &[(
        "Microphone",
        &[
            ctl("Mic", "menu", "Microphone model").list(&[
                "Dynamic",
                "Ribbon",
                "Condenser",
                "Dynamic + Ribbon",
            ]),
            ctl(
                "Position",
                "slider",
                "From the centre of the cone to its edge",
            )
            .range(P, "%"),
            ctl("Distance", "knob", "Distance from the grille").range([1.0, 30.0, 4.0, 0.5], "cm"),
            ctl("Low Cut", "knob", "High-pass after the cabinet")
                .range([20.0, 500.0, 80.0, 1.0], "Hz")
                .log(),
            ctl("High Cut", "knob", "Low-pass after the cabinet")
                .range([1000.0, 20000.0, 8000.0, 10.0], "Hz")
                .log(),
            ctl("Level", "knob", "Output level").range(DB, "dB"),
        ],
    )],
};

pub const DELAY: Sample = Sample {
    name: "Tape Echo",
    module: "org.openhelix.delay.tape",
    class: 7,
    class_name: "delay",
    io: (2, 2),
    cycles: 16_500,
    tempo: true,
    pages: &[
        (
            "Echo",
            &[
                ctl(
                    "Time",
                    "knob",
                    "Distance between the heads, when Sync is off",
                )
                .range([20.0, 2000.0, 375.0, 1.0], "ms")
                .log(),
                ctl("Sync", "menu", "Note length of the time, from the tempo").list(SYNC),
                ctl("Feedback", "knob", "How much of the echo returns")
                    .range([0.0, 110.0, 38.0, 1.0], "%"),
                ctl("Mix", "knob", "Echo against the dry signal")
                    .range([0.0, 100.0, 28.0, 1.0], "%"),
                ctl("Wow", "knob", "Unsteady tape speed").range([0.0, 100.0, 20.0, 1.0], "%"),
                ctl("Spread", "knob", "Left and right echoes apart")
                    .range([-100.0, 100.0, 30.0, 1.0], "%"),
            ],
        ),
        (
            "Tape",
            &[
                ctl("Age", "knob", "Lost highs and more noise").range(P, "%"),
                ctl("Hold", "button", "Repeat the tape for ever while held"),
            ],
        ),
    ],
};

pub const REVERB: Sample = Sample {
    name: "Large Hall",
    module: "org.openhelix.reverb.hall",
    class: 8,
    class_name: "reverb",
    io: (2, 2),
    cycles: 19_500,
    tempo: false,
    pages: &[(
        "Main",
        &[
            ctl("Decay", "knob", "Time to fall by 60 dB")
                .range([0.2, 20.0, 3.2, 0.1], "s")
                .log(),
            ctl("Pre-delay", "knob", "Before the first reflection")
                .range([0.0, 200.0, 24.0, 1.0], "ms"),
            ctl("Mix", "knob", "Reverb against the dry signal").range([0.0, 100.0, 25.0, 1.0], "%"),
            ctl("Damping", "knob", "Highs die away faster above this")
                .range([500.0, 16000.0, 6200.0, 10.0], "Hz")
                .log(),
            ctl("Size", "slider", "Size of the hall").range(P, "%"),
            ctl("Freeze", "button", "Hold the sound that is in the hall"),
        ],
    )],
};

pub const CHORUS: Sample = Sample {
    name: "Stereo Chorus",
    module: "org.openhelix.modulation.chorus",
    class: 6,
    class_name: "modulation",
    io: (1, 2),
    cycles: 6_800,
    tempo: true,
    pages: &[(
        "Main",
        &[
            ctl("Rate", "knob", "Speed, when Sync is off")
                .range([0.05, 10.0, 0.8, 0.01], "Hz")
                .log(),
            ctl("Sync", "menu", "Note length of one turn, from the tempo").list(SYNC),
            ctl("Depth", "knob", "Depth of the detuning").range(P, "%"),
            ctl("Mix", "knob", "Chorus against the dry signal").range(P, "%"),
        ],
    )],
};

pub const TRACKER: Sample = Sample {
    name: "Guitar to MIDI",
    module: "org.openhelix.midi.tracker",
    class: 14,
    class_name: "midi",
    io: (1, 1),
    cycles: 31_000,
    tempo: false,
    pages: &[(
        "Tracking",
        &[
            ctl("Sensitivity", "knob", "Quieter notes are played from here").range(P, "%"),
            ctl("Mode", "radio", "One note at a time or several").list(&["Single", "Chords"]),
            ctl("Lowest", "number", "Lowest note that is played")
                .range([28.0, 60.0, 40.0, 1.0], ""),
            ctl("Bend", "switch", "Follow string bends").range([0.0, 1.0, 1.0, 1.0], ""),
            ctl("Input", "meter", "Level into the tracker").range([-60.0, 0.0, -60.0, 0.0], "dB"),
        ],
    )],
};

pub const PIANO: Sample = Sample {
    name: "Electric Piano",
    module: "org.openhelix.keys.tines",
    class: 11,
    class_name: "keys",
    io: (0, 2),
    cycles: 24_000,
    tempo: false,
    pages: &[(
        "Tone",
        &[
            ctl("Tine", "knob", "The bell in the attack").range(P, "%"),
            ctl("Bark", "knob", "Growl of hard notes").range(P, "%"),
            ctl("Decay", "knob", "How long notes ring").range(P, "%"),
            ctl("Tremolo", "knob", "Left-right movement").range(P, "%"),
            ctl("Rate", "knob", "Speed of the tremolo")
                .range([0.5, 12.0, 5.2, 0.1], "Hz")
                .log(),
            ctl("Level", "slider", "Output level").range(DB, "dB"),
        ],
    )],
};

pub const DRUMS: Sample = Sample {
    name: "Studio Kit",
    module: "org.openhelix.drums.studio",
    class: 12,
    class_name: "drums",
    io: (0, 2),
    cycles: 17_500,
    tempo: false,
    pages: &[(
        "Levels",
        &[
            ctl("Kick", "slider", "Level of the kick").range(DB, "dB"),
            ctl("Snare", "slider", "Level of the snare").range(DB, "dB"),
            ctl("Hats", "slider", "Level of the hi-hats").range([-24.0, 24.0, -4.0, 0.1], "dB"),
            ctl("Toms", "slider", "Level of the toms").range(DB, "dB"),
            ctl("Room", "slider", "Room around the kit").range(P, "%"),
            ctl("Tune", "knob", "Pitch of the whole kit").range([-12.0, 12.0, 0.0, 1.0], "st"),
        ],
    )],
};

/// One control of each kind, on the middle one of three pages: what each of them does when it is
/// touched. It is not among [`ALL`].
pub const BOX: Sample = Sample {
    name: "Test Box",
    module: "org.openhelix.drive.box",
    class: 1,
    class_name: "drive",
    io: (1, 1),
    cycles: 5_000,
    tempo: false,
    pages: &[
        (
            "One",
            &[ctl("Low", "knob", "Bass").range([0.0, 10.0, 5.0, 0.1], "")],
        ),
        (
            "Two",
            &[
                ctl("Gain", "knob", "A knob").range([0.0, 10.0, 5.0, 0.1], "dB"),
                ctl("Shape", "menu", "A list")
                    .list(&["Round", "Square", "Saw"])
                    .range([0.0, 2.0, 1.0, 1.0], ""),
                ctl("Bright", "switch", "A switch"),
                ctl("Kick", "button", "A button"),
                ctl("Stages", "number", "A number").range([1.0, 4.0, 2.0, 1.0], ""),
                ctl("Blend", "slider", "A fader").range(P, "%"),
            ],
        ),
        (
            "Three",
            &[
                ctl("Room", "ir", "An impulse response").range(ITEM, ""),
                ctl("Side", "radio", "A few choices")
                    .list(&["Left", "Middle", "Right"])
                    .range([0.0, 2.0, 1.0, 1.0], ""),
            ],
        ),
    ],
};

pub const ALL: [&Sample; 11] = [
    &GATE, &DRIVE, &AMP, &CAB, &IRCAB, &CHORUS, &DELAY, &REVERB, &TRACKER, &PIANO, &DRUMS,
];

impl Sample {
    /// Controls that are parameters (meters are not), in order.
    // TRLC-LINKS: REQ-FW-258
    pub fn params(&self) -> impl Iterator<Item = &'static Ctl> {
        self.pages
            .iter()
            .flat_map(|(_, c)| *c)
            .filter(|c| c.widget != "meter")
    }

    /// The `PARM` chunk.
    // TRLC-LINKS: REQ-FW-258
    pub fn parm(&self) -> Vec<u8> {
        let mut entries: Vec<_> = self.params().map(|c| (c.range, c.flags())).collect();
        if self.tempo {
            entries.push(([20.0, 300.0, 120.0, 0.1], F_TEMPO));
        }
        let words = entries
            .into_iter()
            .flat_map(|(r, flags)| r.map(f32::to_bits).into_iter().chain([flags]));
        words.flat_map(u32::to_le_bytes).collect()
    }

    /// The `UIJS` chunk.
    // TRLC-LINKS: REQ-FW-258
    pub fn uijs(&self) -> String {
        // meters are numbered on their own
        let mut next = [0, 0];
        let mut one = |c: &Ctl| {
            let n = &mut next[(c.widget == "meter") as usize];
            *n += 1;
            c.json(*n - 1)
        };
        let mut page = |(title, ctls): &(&str, &[Ctl])| {
            let items: Vec<_> = ctls.iter().map(&mut one).collect();
            format!(r#"{{"title":"{title}","items":[{}]}}"#, items.join(","))
        };
        let pages: Vec<_> = self.pages.iter().map(&mut page).collect();
        format!(
            r#"{{"v":1,"name":"{}","class":"{}","pages":[{}]}}"#,
            self.name,
            self.class_name,
            pages.join(",")
        )
    }
}

impl Ctl {
    /// Flags of the control's `PARM` entry.
    // TRLC-LINKS: REQ-FW-258
    fn flags(&self) -> u32 {
        match self.widget {
            "ir" => F_IR | F_INT,
            "model" => F_MODEL | F_INT,
            "switch" | "button" | "number" => F_INT,
            _ if !self.choices.is_empty() => F_INT,
            _ => F_SMOOTH,
        }
    }
    // TRLC-LINKS: REQ-FW-258
    fn json(&self, p: i32) -> String {
        let ch: Vec<String> = self
            .choices
            .iter()
            .enumerate()
            .map(|(i, c)| format!(r#"["{c}",{i}]"#))
            .collect();
        let range = if self.widget == "meter" {
            format!(r#""min":{},"max":{},"#, self.range[0], self.range[1])
        } else {
            String::new()
        };
        format!(
            r#"{{"p":{p},"label":"{}","widget":"{}","unit":"{}","scale":"{}",{range}"choices":[{}],"tip":"{}"}}"#,
            self.label,
            self.widget,
            self.unit,
            self.scale,
            ch.join(","),
            self.tip
        )
    }
}
