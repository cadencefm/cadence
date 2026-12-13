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

pub(super) struct Choice<T> {
    pub(super) key: char,
    pub(super) label: &'static str,
    pub(super) detail: &'static str,
    pub(super) value: T,
}

impl<T> Choice<T> {
    const fn new(key: char, label: &'static str, detail: &'static str, value: T) -> Self {
        Self {
            key,
            label,
            detail,
            value,
        }
    }

    pub(super) fn candidate(&self) -> super::DraftCandidate {
        super::DraftCandidate {
            id: None,
            key: Some(self.key),
            label: self.label.into(),
            detail: self.detail.into(),
        }
    }
}

pub(super) type MaterialOption = Choice<MaterialChoice>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Creation {
    Source(NewKind),
    Derive,
    Workflow(super::WorkflowKind),
}

// The Kind field and the creation menu offer identical source choices.
// Keep each shortcut, description and payload together in both typed slices.
macro_rules! creation_catalog {
    ( $($key:literal, $label:literal, $detail:literal => $kind:ident;)+ ) => {
        const SOURCES: &[MaterialOption] = &[
            $(Choice::new($key, $label, $detail, MaterialChoice::Kind(NewKind::$kind)),)+
        ];
        pub(super) const CREATE_CHOICES: &[Choice<Creation>] = &[
            Choice::new('p', "Placed lane", "Notes + Sound Rack + lane + placement", Workflow(PlacedLane)),
            $(Choice::new($key, $label, $detail, Creation::Source(NewKind::$kind)),)+
            Choice::new('a', "Derive node", "All 18 transforms + Variation", Creation::Derive),
            Choice::new('i', "Sound Rack", "Synth, Sampler, Kit, or Modular Rack", Workflow(Rack)),
            Choice::new('l', "Lane", "Arrangement lane targeting a Sound Rack", Workflow(Lane)),
            Choice::new('o', "Placement", "Schedule a node on a lane", Workflow(Place)),
            Choice::new('t', "Section", "Named section for the Score and live launches", Workflow(Section)),
            Choice::new('c', "Bus / Return", "Stereo submix Bus or parallel FX Return Rack", Workflow(BusRack)),
            Choice::new('f', "Effect", "Add any of the 8 studio FX to a Rack chain", Workflow(Effect)),
            Choice::new('w', "Send", "Route Rack send to a Return Rack", Workflow(Send)),
            Choice::new('u', "Duck", "Lane-triggered sidechain duck envelope", Workflow(Duck)),
            Choice::new('y', "Modulation", "Modulate Rack, FX, Out, Macro, or Score", Workflow(Modulation)),
        ];
    };
}

use super::WorkflowKind::*;
use Creation::Workflow;
creation_catalog! {
    'n', "Notes", "Literal notes/chords; starts empty" => Notes;
    'r', "Rhythm", "Literal trigger steps; starts empty" => Rhythm;
    'd', "Degrees", "Held scale-degree offsets; starts at zero" => Degrees;
    'v', "Values", "Normalized 0–1 control points" => Values;
    's', "Seeded values", "Deterministic normalized values" => Seed;
    'g', "Seeded degrees", "Deterministic scale-degree offsets" => SeedDegrees;
    'e', "Euclidean", "Bjorklund rhythm E(pulses, steps, rot)" => Euclidean;
}

pub(crate) fn creation_hints() -> impl Iterator<Item = (char, &'static str)> {
    CREATE_CHOICES.iter().map(|entry| (entry.key, entry.label))
}

impl DraftField {
    pub(super) fn material_options(self) -> &'static [MaterialOption] {
        match self {
            Self::Kind => SOURCES,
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

#[cfg(test)]
mod tests {
    use super::CREATE_CHOICES;
    use cadence_core::material::Project;
    use std::collections::HashSet;
    #[test]
    fn creation_shortcuts_and_rows_open_the_same_draft() {
        use crate::{KeyCode, KeyEvent, KeyModifiers};
        const RESERVED: [char; 3] = ['j', 'k', '/'];
        let project = Project::demo();
        let mut menu = crate::drafts::PropertySheet::create(None);
        let mut seen = HashSet::new();
        for (index, choice) in CREATE_CHOICES.iter().enumerate() {
            let (key, label, detail) = (choice.key, choice.label, choice.detail);
            let lower = key.to_ascii_lowercase();
            assert_eq!(key, lower, "Create menu '{label}' key must be lowercase");
            assert!(
                !RESERVED.contains(&lower),
                "Create menu '{label}' key '{key}' collides with {RESERVED:?}"
            );
            assert!(
                seen.insert(lower),
                "Create menu has duplicate shortcut '{key}' on '{label}'"
            );
            assert!(
                !label.is_empty() && !detail.is_empty(),
                "Create menu entry '{key}' must have a non-empty label and description"
            );
            assert!(menu.select_candidate(&project, index));
            for code in [KeyCode::Enter, KeyCode::Char(key)] {
                let action = menu.handle_key(&project, KeyEvent::new(code, KeyModifiers::NONE));
                assert!(
                    matches!(action, crate::drafts::SheetAction::Create(selected) if selected == choice.value)
                );
            }
        }
        assert!(CREATE_CHOICES
            .iter()
            .any(|choice| choice.label == "Section"));
    }
}
