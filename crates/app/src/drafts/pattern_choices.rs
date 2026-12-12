//! Material authoring choices and their typed payloads.
use super::form::DraftField;
use super::pattern::{Draft, NewKind, Operation};
use cadence_core::material::ArpMode;
use cadence_core::params::ValueMode;

/// Typed payload shared by the shortcut, pointer selection and field summary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum MaterialChoice {
    Kind(NewKind),
    Operation(Operation),
    Interpolation(ValueMode),
    ArpMode(ArpMode),
}

impl MaterialChoice {
    pub(super) fn selected_in(self, draft: &Draft) -> bool {
        match self {
            Self::Kind(kind) => draft.generator.kind == kind,
            Self::Operation(op) => draft.transform.operation == op,
            Self::Interpolation(mode) => draft.generator.interpolation == mode,
            Self::ArpMode(mode) => draft.transform.arp_mode == mode,
        }
    }
}

pub(super) struct MaterialOption {
    pub(super) key: char,
    pub(super) label: &'static str,
    pub(super) detail: &'static str,
    pub(super) value: MaterialChoice,
}

impl MaterialOption {
    const fn new(
        key: char,
        label: &'static str,
        detail: &'static str,
        value: MaterialChoice,
    ) -> Self {
        Self {
            key,
            label,
            detail,
            value,
        }
    }
}

impl DraftField {
    pub(super) fn material_options(self) -> &'static [MaterialOption] {
        match self {
            Self::Kind => {
                const {
                    &[
                        MaterialOption::new(
                            'n',
                            "Notes",
                            "Literal notes/chords; starts empty",
                            MaterialChoice::Kind(NewKind::Notes),
                        ),
                        MaterialOption::new(
                            'r',
                            "Rhythm",
                            "Literal trigger steps; starts empty",
                            MaterialChoice::Kind(NewKind::Rhythm),
                        ),
                        MaterialOption::new(
                            'd',
                            "Degrees",
                            "Held scale-degree offsets; starts at zero",
                            MaterialChoice::Kind(NewKind::Degrees),
                        ),
                        MaterialOption::new(
                            'v',
                            "Values",
                            "Normalized 0–1 control points",
                            MaterialChoice::Kind(NewKind::Values),
                        ),
                        MaterialOption::new(
                            's',
                            "Seeded values",
                            "Deterministic normalized values",
                            MaterialChoice::Kind(NewKind::Seed),
                        ),
                        MaterialOption::new(
                            'g',
                            "Seeded degrees",
                            "Deterministic scale-degree offsets",
                            MaterialChoice::Kind(NewKind::SeedDegrees),
                        ),
                        MaterialOption::new(
                            'e',
                            "Euclidean",
                            "Bjorklund rhythm E(pulses, steps, rot)",
                            MaterialChoice::Kind(NewKind::Euclidean),
                        ),
                    ]
                }
            }
            Self::Operation => {
                const {
                    &[
                        MaterialOption::new(
                            'l',
                            "Follow",
                            "Notes shifted by a degree curve (replaces inherited harmony)",
                            MaterialChoice::Operation(Operation::Follow),
                        ),
                        MaterialOption::new(
                            'm',
                            "Mask",
                            "Notes gated by Rhythm or Notes onsets",
                            MaterialChoice::Operation(Operation::Mask),
                        ),
                        MaterialOption::new(
                            't',
                            "Transpose",
                            "Degree notes shifted in semitones",
                            MaterialChoice::Operation(Operation::Transpose),
                        ),
                        MaterialOption::new(
                            'y',
                            "Velocity",
                            "Multiply note velocities by 0–200%",
                            MaterialChoice::Operation(Operation::Velocity),
                        ),
                        MaterialOption::new(
                            'g',
                            "Shape",
                            "Envelope Notes velocity (and optional gate)",
                            MaterialChoice::Operation(Operation::Shape),
                        ),
                        MaterialOption::new(
                            'u',
                            "Control",
                            "Per-note Rack parameter lock from a normalized curve",
                            MaterialChoice::Operation(Operation::Control),
                        ),
                        MaterialOption::new(
                            'f',
                            "Notes from values",
                            "Degree values played on a trigger source",
                            MaterialChoice::Operation(Operation::From),
                        ),
                        MaterialOption::new(
                            'x',
                            "Time scale",
                            "Fast/slow ratio num/den on any node",
                            MaterialChoice::Operation(Operation::TimeScale),
                        ),
                        MaterialOption::new(
                            'w',
                            "Swing",
                            "Sub-step 16th-note swing delay (0–45%)",
                            MaterialChoice::Operation(Operation::Swing),
                        ),
                        MaterialOption::new(
                            'r',
                            "Ratchet",
                            "Subdivide each active hit into 1–8 retriggers",
                            MaterialChoice::Operation(Operation::Ratchet),
                        ),
                        MaterialOption::new(
                            'h',
                            "Shift",
                            "Rotate any node in time by signed steps",
                            MaterialChoice::Operation(Operation::Shift),
                        ),
                        MaterialOption::new(
                            'v',
                            "Reverse",
                            "Play any node backwards over its period",
                            MaterialChoice::Operation(Operation::Reverse),
                        ),
                        MaterialOption::new(
                            'c',
                            "Chance",
                            "Deterministic per-hit probability gate",
                            MaterialChoice::Operation(Operation::Chance),
                        ),
                        MaterialOption::new(
                            'e',
                            "Every",
                            "Switch to alt node every Nth cycle",
                            MaterialChoice::Operation(Operation::Every),
                        ),
                        MaterialOption::new(
                            'p',
                            "Arp",
                            "Arpeggiate held chord tones (up/down/ud/rand)",
                            MaterialChoice::Operation(Operation::Arp),
                        ),
                        MaterialOption::new(
                            'o',
                            "Range fold",
                            "Octave-fold notes into [low, high] MIDI",
                            MaterialChoice::Operation(Operation::RangeFold),
                        ),
                        MaterialOption::new(
                            'n',
                            "Concat",
                            "Sequence 2–16 same-type nodes end-to-end",
                            MaterialChoice::Operation(Operation::Concat),
                        ),
                        MaterialOption::new(
                            's',
                            "Stack",
                            "Layer 2–16 Notes or Rhythm nodes together",
                            MaterialChoice::Operation(Operation::Stack),
                        ),
                        MaterialOption::new(
                            'a',
                            "Variation",
                            "Sparse per-step override following a base Notes node",
                            MaterialChoice::Operation(Operation::Variation),
                        ),
                    ]
                }
            }
            Self::Interpolation => {
                const {
                    &[
                        MaterialOption::new(
                            'h',
                            "Hold",
                            "Keep each point until the next point",
                            MaterialChoice::Interpolation(ValueMode::Hold),
                        ),
                        MaterialOption::new(
                            'r',
                            "Ramp",
                            "Interpolate continuously between points",
                            MaterialChoice::Interpolation(ValueMode::Ramp),
                        ),
                    ]
                }
            }
            Self::ValueUnit => {
                const {
                    &[
                        MaterialOption::new(
                            'n',
                            "Normalized",
                            "Scalar values in 0.0–1.0",
                            MaterialChoice::Kind(NewKind::Seed),
                        ),
                        MaterialOption::new(
                            'd',
                            "Degrees",
                            "Integer scale-degree offsets (-63..63)",
                            MaterialChoice::Kind(NewKind::SeedDegrees),
                        ),
                    ]
                }
            }
            Self::ArpMode => {
                const {
                    &[
                        MaterialOption::new(
                            'u',
                            "Up",
                            "Ascending chord order",
                            MaterialChoice::ArpMode(ArpMode::Up),
                        ),
                        MaterialOption::new(
                            'd',
                            "Down",
                            "Descending chord order",
                            MaterialChoice::ArpMode(ArpMode::Down),
                        ),
                        MaterialOption::new(
                            'p',
                            "Up-Down",
                            "Ping-pong ascending then descending",
                            MaterialChoice::ArpMode(ArpMode::UpDown),
                        ),
                        MaterialOption::new(
                            'r',
                            "Random",
                            "Deterministic pseudo-random chord tone",
                            MaterialChoice::ArpMode(ArpMode::Random),
                        ),
                    ]
                }
            }
            _ => &[],
        }
    }

    pub(super) fn is_choice(self) -> bool {
        !self.material_options().is_empty()
    }
}
