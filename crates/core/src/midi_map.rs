//! Data-driven MIDI controller mapping, MIDI Learn targets, device profiles,
//! and semantic bi-directional hardware feedback (RGB pad LEDs, OLED display,
//! transport LEDs, and CC echo) for the unified musical graph. Zero hardware/IO dependencies.

use crate::graph::{NodeId, ParamTarget};
use crate::store::{read_bounded, write_atomic};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_MIDI_PROFILE_BYTES: u64 = 128 * 1024;
pub const MAX_MIDI_MACRO_SLOTS: u8 = 16;
pub const MAX_MIDI_BUS_SLOTS: u8 = 16;
pub const MAX_MIDI_CUE_SECTIONS: u8 = 64;

/// Incoming MIDI source selector for a [`MidiMapping`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MidiSource {
    /// Control Change (`channel: None` matches any MIDI channel `0..=15`).
    Cc {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
        cc: u8,
    },
    /// Note On/Off trigger (e.g. controller pad).
    Note {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
        note: u8,
    },
    /// 14-bit Pitch Bend wheel/strip.
    PitchBend {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
    },
}

impl MidiSource {
    pub fn matches_cc(self, ch: u8, controller: u8) -> bool {
        matches!(self, Self::Cc { channel, cc } if cc == controller && channel.is_none_or(|c| c == ch))
    }

    pub fn matches_note(self, ch: u8, n: u8) -> bool {
        matches!(self, Self::Note { channel, note } if note == n && channel.is_none_or(|c| c == ch))
    }

    pub fn matches_pitch_bend(self, ch: u8) -> bool {
        matches!(self, Self::PitchBend { channel } if channel.is_none_or(|c| c == ch))
    }

    pub fn short_badge(self) -> String {
        match self {
            Self::Cc { cc, .. } => format!("CC {cc}"),
            Self::Note { note, .. } => format!("N{note}"),
            Self::PitchBend { .. } => "BEND".into(),
        }
    }

    pub fn display_label(self) -> String {
        let ch_suffix = |c: Option<u8>| match c {
            Some(ch) => format!(" ch{}", ch + 1),
            None => " omni".into(),
        };
        match self {
            Self::Cc { channel, cc } => format!("CC {cc:3}{}", ch_suffix(channel)),
            Self::Note { channel, note } => format!(
                "Note {} ({note}){}",
                crate::music::note_name(note),
                ch_suffix(channel)
            ),
            Self::PitchBend { channel } => format!("PitchBend{}", ch_suffix(channel)),
        }
    }

    pub fn validate(self) -> Result<()> {
        match self {
            Self::Cc { channel, cc } => {
                ensure!(
                    channel.is_none_or(|c| c <= 15),
                    "MIDI channel must be 0..=15"
                );
                ensure!(cc <= 127, "MIDI CC number must be 0..=127, got {cc}");
            }
            Self::Note { channel, note } => {
                ensure!(
                    channel.is_none_or(|c| c <= 15),
                    "MIDI channel must be 0..=15"
                );
                ensure!(note <= 127, "MIDI note must be 0..=127, got {note}");
            }
            Self::PitchBend { channel } => {
                ensure!(
                    channel.is_none_or(|c| c <= 15),
                    "MIDI channel must be 0..=15"
                );
            }
        }
        Ok(())
    }
}

crate::define_choice_enum! {
    /// How raw incoming MIDI bytes (`0..=127`) translate into normalized changes or triggers.
    #[derive(Default)]
    pub enum MidiValueMode {
        /// Absolute `0..=127` mapped across `[min, max]` (supports soft pickup takeover).
        #[default]
        Absolute => ("absolute", "Abs", ["abs"]),
        /// Endless encoder twos-complement relative (`1..=63` = `+delta`, `65..=127` = `-(128 - v)`).
        RelativeSigned => ("relative_signed", "Rel±", ["rel", "relative"]),
        /// Endless encoder binary-offset relative (`64` = 0, `65..=127` = `+delta`, `1..=63` = `-delta`).
        RelativeOffset64 => ("relative_offset64", "Rel64", ["rel64"]),
        /// Fires once on press (`value > 0`).
        Trigger => ("trigger", "Trig", ["trig"]),
        /// Toggles state on press (`value > 0`).
        Toggle => ("toggle", "Tog", ["tog"]),
        /// Active while held (`value > 0`), inactive on release (`value == 0`).
        Momentary => ("momentary", "Mom", ["mom"]),
    }
}

impl MidiValueMode {
    /// Decode a relative encoder delta in ticks (`+1`, `-1`, etc.) for 7-bit relative modes.
    pub fn decode_relative_delta(self, raw: u8) -> Option<i16> {
        match self {
            Self::RelativeSigned => match raw {
                1..=63 => Some(i16::from(raw)),
                65..=127 => Some(i16::from(raw) - 128),
                _ => None,
            },
            Self::RelativeOffset64 => match raw {
                1..=63 | 65..=127 => Some(i16::from(raw) - 64),
                _ => None,
            },
            _ => None,
        }
    }
}

/// Graph-native transport & live-performance actions bindable to hardware buttons or pads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidiTransportAction {
    PlayPause,
    Stop,
    ToggleVamp,
    ToggleFollow,
    ToggleRecord,
    ToggleAudition,
    CueSection(u8),
}

impl MidiTransportAction {
    pub const BASE_ACTIONS: [Self; 6] = [
        Self::PlayPause,
        Self::Stop,
        Self::ToggleVamp,
        Self::ToggleFollow,
        Self::ToggleRecord,
        Self::ToggleAudition,
    ];

    pub fn label(self) -> String {
        match self {
            Self::PlayPause => "Play / Pause".into(),
            Self::Stop => "Stop".into(),
            Self::ToggleVamp => "Toggle Vamp".into(),
            Self::ToggleFollow => "Toggle Follow".into(),
            Self::ToggleRecord => "Toggle Record".into(),
            Self::ToggleAudition => "Toggle Audition".into(),
            Self::CueSection(idx) => format!("Cue Section {}", u16::from(idx) + 1),
        }
    }

    pub fn validate(self) -> Result<()> {
        if let Self::CueSection(idx) = self {
            ensure!(
                idx < MAX_MIDI_CUE_SECTIONS,
                "CueSection index must be 0..{}, got {idx}",
                MAX_MIDI_CUE_SECTIONS
            );
        }
        Ok(())
    }
}

/// Destination target inside the unified musical graph controlled by a [`MidiMapping`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MidiTarget {
    /// Explicit graph parameter (`ParamTarget::Node { node, param }` or `ParamTarget::Wire { wire, param }`).
    Param { target: ParamTarget },
    /// Auto-mapped macro/sculpt slot (`0..16`) tracking the focused node's parameters or `Group.macro_pins`.
    FocusedMacro { slot: u8 },
    /// Console bus gain fader slot (`0..16`, following `NodeBody::Bus` order).
    BusGain { slot: u8 },
    /// Singular Master bus gain fader.
    MasterGain,
    /// Toggle mute/bypass on a specific graph node.
    NodeMute { node: NodeId },
    /// Toggle solo on a specific graph node.
    NodeSolo { node: NodeId },
    /// Graph transport or section cue action.
    Transport { action: MidiTransportAction },
}

impl MidiTarget {
    #[inline]
    pub const fn param(target: ParamTarget) -> Self {
        Self::Param { target }
    }

    pub fn default_label(self) -> String {
        match self {
            Self::Param { target } => match target {
                ParamTarget::Node { node, param } => format!("Node #{node} · p{param}"),
                ParamTarget::Wire { wire, param } => format!("Wire #{wire} · p{param}"),
            },
            Self::FocusedMacro { slot } => format!("Focused Macro {}", u16::from(slot) + 1),
            Self::BusGain { slot } => format!("Bus {} Gain", u16::from(slot) + 1),
            Self::MasterGain => "Master Gain".into(),
            Self::NodeMute { node } => format!("Mute Node #{node}"),
            Self::NodeSolo { node } => format!("Solo Node #{node}"),
            Self::Transport { action } => format!("Transport · {}", action.label()),
        }
    }

    pub fn validate(self) -> Result<()> {
        match self {
            Self::Param { .. }
            | Self::MasterGain
            | Self::NodeMute { .. }
            | Self::NodeSolo { .. } => Ok(()),
            Self::FocusedMacro { slot } => {
                ensure!(
                    slot < MAX_MIDI_MACRO_SLOTS,
                    "FocusedMacro slot must be 0..{}, got {slot}",
                    MAX_MIDI_MACRO_SLOTS
                );
                Ok(())
            }
            Self::BusGain { slot } => {
                ensure!(
                    slot < MAX_MIDI_BUS_SLOTS,
                    "BusGain slot must be 0..{}, got {slot}",
                    MAX_MIDI_BUS_SLOTS
                );
                Ok(())
            }
            Self::Transport { action } => action.validate(),
        }
    }
}

fn default_one() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

/// One persisted MIDI controller binding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MidiMapping {
    pub id: u64,
    #[serde(default)]
    pub label: String,
    pub source: MidiSource,
    #[serde(default)]
    pub mode: MidiValueMode,
    pub target: MidiTarget,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "default_one")]
    pub max: f32,
    #[serde(default)]
    pub invert: bool,
    #[serde(default = "default_true")]
    pub pickup: bool,
}

impl MidiMapping {
    pub fn new(id: u64, source: MidiSource, mode: MidiValueMode, target: MidiTarget) -> Self {
        Self {
            id,
            label: target.default_label(),
            source,
            mode,
            target,
            min: 0.0,
            max: 1.0,
            invert: false,
            pickup: true,
        }
    }

    pub fn map_normalized(&self, raw_norm: f32) -> f32 {
        let min = if self.min.is_finite() {
            self.min.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let max = if self.max.is_finite() {
            self.max.clamp(min, 1.0)
        } else {
            1.0
        };
        let clean = if raw_norm.is_finite() {
            raw_norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = if self.invert { 1.0 - clean } else { clean };
        (min + t * (max - min)).clamp(0.0, 1.0)
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "MidiMapping id must be non-zero");
        ensure!(
            self.label.chars().count() <= 80 && !self.label.chars().any(char::is_control),
            "MidiMapping label must be <= 80 printable characters"
        );
        self.source.validate()?;
        self.target.validate()?;
        ensure!(
            self.min.is_finite()
                && self.max.is_finite()
                && (0.0..=1.0).contains(&self.min)
                && (0.0..=1.0).contains(&self.max)
                && self.min <= self.max,
            "MidiMapping range ({}, {}) must satisfy 0.0 <= min <= max <= 1.0",
            self.min,
            self.max
        );
        Ok(())
    }
}

crate::define_choice_enum! {
    /// How performance pads behave when not overridden by an explicit [`MidiMapping`].
    #[derive(Default)]
    pub enum MidiPadMode {
        /// Pads send standard notes (plays `Kit` / `Poly` groups directly with velocity).
        #[default]
        Notes => ("notes", "Notes / Kits", ["kits"]),
        /// Pads 1..8 cue Score Sections 1..8 with live RGB LED feedback.
        Sections => ("sections", "Cue Sections 1–8", ["sec"]),
        /// Pads 1..8 toggle Console Bus Mutes 1..8 with live RGB LED feedback.
        Mutes => ("mutes", "Bus Mutes 1–8", ["mute"]),
    }
}

/// Hardware feedback wire protocol selected by a [`MidiProfile`] (zero hardcoded UI logic).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackProtocol {
    /// Do not transmit MIDI feedback messages.
    #[default]
    None,
    /// Generic MIDI CC echo + NoteOn velocity (`0/64/127`) pad LED feedback.
    StandardCcNote,
    /// Arturia MiniLab 3 class-compliant DAW-mode SysEx (OLED 2-line display + RGB pad/transport LEDs).
    ArturiaDaw,
}

impl FeedbackProtocol {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Off",
            Self::StandardCcNote => "Standard CC/Note",
            Self::ArturiaDaw => "Arturia DAW SysEx",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportLedKind {
    Loop,
    Stop,
    Play,
    Record,
    Tap,
}

/// Pure semantic hardware feedback event emitted by `cadence-app` and serialized
/// by `cadence-engine::midi` according to the active [`FeedbackProtocol`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MidiFeedback {
    /// Enable/disable controller DAW integration mode (e.g., on connect/disconnect).
    InitDawMode(bool),
    /// Push two lines of ASCII text (+ optional `0..=127` bar value) to the controller OLED/LCD.
    Display {
        line1: String,
        line2: String,
        value_bar: Option<u8>,
    },
    /// Set RGB LED color (`0..=127` per channel) for performance pad `0..=7`.
    PadRgb { index: u8, r: u8, g: u8, b: u8 },
    /// Set illuminated state of a hardware transport button LED.
    TransportLed {
        kind: TransportLedKind,
        active: bool,
    },
    /// Echo a normalized CC value back to a motorized fader / LED ring.
    CcValue { channel: u8, cc: u8, value: u8 },
}

/// Reusable, serializable controller device profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MidiProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub feedback: FeedbackProtocol,
    #[serde(default)]
    pub pad_channel: Option<u8>,
    #[serde(default = "default_pad_notes")]
    pub pad_notes: [u8; 8],
    #[serde(default)]
    pub mappings: Vec<MidiMapping>,
}

fn default_pad_notes() -> [u8; 8] {
    [36, 37, 38, 39, 40, 41, 42, 43]
}

impl MidiProfile {
    pub const BUILTIN_IDS: [&'static str; 3] = ["generic", "standard_cc", "minilab3_daw"];

    pub fn by_id(id: &str) -> Self {
        match id.trim().to_ascii_lowercase().as_str() {
            "standard_cc" | "standard" => Self::standard_cc(),
            "minilab3" | "minilab3_daw" | "minilab_3" | "arturia_minilab3" => Self::minilab3_daw(),
            _ => Self::generic(),
        }
    }

    pub fn cycle_builtin_id(current: &str, dir: isize) -> &'static str {
        let idx = Self::BUILTIN_IDS
            .iter()
            .position(|&p| p == current)
            .unwrap_or(0) as isize;
        let len = Self::BUILTIN_IDS.len() as isize;
        Self::BUILTIN_IDS[(idx + dir).rem_euclid(len) as usize]
    }

    /// Minimal generic profile: clean canvas for MIDI Learn + universal MMC transport.
    pub fn generic() -> Self {
        Self {
            id: "generic".into(),
            name: "Generic MIDI".into(),
            feedback: FeedbackProtocol::StandardCcNote,
            pad_channel: Some(9),
            pad_notes: default_pad_notes(),
            mappings: Vec::new(),
        }
    }

    /// Standard class-compliant CC profile (Knobs CC 74/71/72/93/73/75/79/78, Faders CC 22..25,
    /// Transport CC 105..109).
    pub fn standard_cc() -> Self {
        let mut id = 1u64;
        let mut next = || {
            let v = id;
            id += 1;
            v
        };
        let mut mappings = Vec::new();
        for (slot, cc) in [74, 71, 72, 93, 73, 75, 79, 78].into_iter().enumerate() {
            mappings.push(MidiMapping::new(
                next(),
                MidiSource::Cc { channel: None, cc },
                MidiValueMode::Absolute,
                MidiTarget::FocusedMacro { slot: slot as u8 },
            ));
        }
        for (slot, cc) in [22, 23, 24].into_iter().enumerate() {
            mappings.push(MidiMapping::new(
                next(),
                MidiSource::Cc { channel: None, cc },
                MidiValueMode::Absolute,
                MidiTarget::BusGain { slot: slot as u8 },
            ));
        }
        mappings.push(MidiMapping::new(
            next(),
            MidiSource::Cc {
                channel: None,
                cc: 25,
            },
            MidiValueMode::Absolute,
            MidiTarget::MasterGain,
        ));
        for (cc, action) in [
            (105, MidiTransportAction::ToggleVamp),
            (106, MidiTransportAction::Stop),
            (107, MidiTransportAction::PlayPause),
            (108, MidiTransportAction::ToggleRecord),
            (109, MidiTransportAction::ToggleAudition),
        ] {
            mappings.push(MidiMapping::new(
                next(),
                MidiSource::Cc { channel: None, cc },
                MidiValueMode::Trigger,
                MidiTarget::Transport { action },
            ));
        }
        Self {
            id: "standard_cc".into(),
            name: "Standard CC".into(),
            feedback: FeedbackProtocol::StandardCcNote,
            pad_channel: Some(9),
            pad_notes: default_pad_notes(),
            mappings,
        }
    }

    /// Data-driven profile for Arturia MiniLab 3 in DAW mode:
    /// 8 encoders -> Focused Macros 1–8, 4 faders -> Buses 1–3 + Master,
    /// Shift+Pads 4–8 -> Transport, plus OLED & RGB pad/transport LED feedback.
    pub fn minilab3_daw() -> Self {
        let mut id = 1u64;
        let mut next = || {
            let v = id;
            id += 1;
            v
        };
        let mut mappings = Vec::new();
        for (slot, cc) in [86, 87, 89, 90, 110, 111, 116, 117].into_iter().enumerate() {
            mappings.push(MidiMapping::new(
                next(),
                MidiSource::Cc {
                    channel: Some(0),
                    cc,
                },
                MidiValueMode::Absolute,
                MidiTarget::FocusedMacro { slot: slot as u8 },
            ));
        }
        for (slot, cc) in [14, 15, 30].into_iter().enumerate() {
            mappings.push(MidiMapping::new(
                next(),
                MidiSource::Cc {
                    channel: Some(0),
                    cc,
                },
                MidiValueMode::Absolute,
                MidiTarget::BusGain { slot: slot as u8 },
            ));
        }
        mappings.push(MidiMapping::new(
            next(),
            MidiSource::Cc {
                channel: Some(0),
                cc: 31,
            },
            MidiValueMode::Absolute,
            MidiTarget::MasterGain,
        ));
        for (cc, action) in [
            (105, MidiTransportAction::ToggleVamp),
            (106, MidiTransportAction::Stop),
            (107, MidiTransportAction::PlayPause),
            (108, MidiTransportAction::ToggleRecord),
            (109, MidiTransportAction::ToggleFollow),
        ] {
            mappings.push(MidiMapping::new(
                next(),
                MidiSource::Cc { channel: None, cc },
                MidiValueMode::Trigger,
                MidiTarget::Transport { action },
            ));
        }
        Self {
            id: "minilab3_daw".into(),
            name: "Arturia MiniLab 3 (DAW)".into(),
            feedback: FeedbackProtocol::ArturiaDaw,
            pad_channel: Some(9),
            pad_notes: default_pad_notes(),
            mappings,
        }
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.id.trim().is_empty()
                && self.id.chars().count() <= 48
                && !self.id.chars().any(char::is_control),
            "MidiProfile id must be 1..=48 printable characters"
        );
        ensure!(
            !self.name.trim().is_empty()
                && self.name.chars().count() <= 80
                && !self.name.chars().any(char::is_control),
            "MidiProfile name must be 1..=80 printable characters"
        );
        ensure!(
            self.pad_channel.is_none_or(|c| c <= 15),
            "MidiProfile pad_channel must be 0..=15"
        );
        ensure!(
            self.pad_notes.iter().all(|&n| n <= 127),
            "MidiProfile pad_notes must be 0..=127"
        );
        ensure!(
            self.mappings.len() <= 512,
            "MidiProfile exceeds 512 mappings"
        );
        for mapping in &self.mappings {
            mapping.validate()?;
        }
        Ok(())
    }

    pub fn to_json_bytes(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let mut bytes = serde_json::to_vec_pretty(self).context("Serializing MidiProfile")?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self> {
        let profile: Self = serde_json::from_slice(bytes).context("Parsing MIDI profile JSON")?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        let bytes = self.to_json_bytes()?;
        write_atomic(path, MAX_MIDI_PROFILE_BYTES, |buf| {
            buf.extend_from_slice(&bytes);
            Ok(())
        })
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let bytes = read_bounded(path, MAX_MIDI_PROFILE_BYTES)
            .with_context(|| format!("Reading MIDI profile {}", path.display()))?;
        Self::from_json_bytes(&bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{ParamId, WireId};

    #[test]
    fn builtin_profiles_and_graph_targets_roundtrip_and_validate() {
        for id in MidiProfile::BUILTIN_IDS {
            let prof = MidiProfile::by_id(id);
            prof.validate().unwrap();
            let bytes = prof.to_json_bytes().unwrap();
            let parsed = MidiProfile::from_json_bytes(&bytes).unwrap();
            assert_eq!(prof, parsed);
        }

        let nid = NodeId::new(7).unwrap();
        let wid = WireId::new(11).unwrap();
        let mappings = [
            MidiMapping::new(
                1,
                MidiSource::Cc {
                    channel: Some(0),
                    cc: 74,
                },
                MidiValueMode::Absolute,
                MidiTarget::param(ParamTarget::node(nid, ParamId::new(1))),
            ),
            MidiMapping::new(
                2,
                MidiSource::Cc {
                    channel: None,
                    cc: 1,
                },
                MidiValueMode::Absolute,
                MidiTarget::param(ParamTarget::wire(wid, ParamId::new(0))),
            ),
            MidiMapping::new(
                3,
                MidiSource::Note {
                    channel: Some(9),
                    note: 36,
                },
                MidiValueMode::Trigger,
                MidiTarget::Transport {
                    action: MidiTransportAction::CueSection(2),
                },
            ),
        ];
        for m in &mappings {
            m.validate().unwrap();
            let json = serde_json::to_string(m).unwrap();
            let decoded: MidiMapping = serde_json::from_str(&json).unwrap();
            assert_eq!(&decoded, m);
        }

        assert_eq!(
            MidiValueMode::RelativeSigned.decode_relative_delta(1),
            Some(1)
        );
        assert_eq!(
            MidiValueMode::RelativeSigned.decode_relative_delta(127),
            Some(-1)
        );
        assert_eq!(MidiValueMode::RelativeSigned.decode_relative_delta(0), None);
        assert_eq!(
            MidiValueMode::RelativeSigned.decode_relative_delta(64),
            None
        );
        assert_eq!(
            MidiValueMode::RelativeSigned.decode_relative_delta(128),
            None
        );
        assert_eq!(
            MidiValueMode::RelativeOffset64.decode_relative_delta(65),
            Some(1)
        );
        assert_eq!(
            MidiValueMode::RelativeOffset64.decode_relative_delta(63),
            Some(-1)
        );
        assert_eq!(
            MidiValueMode::RelativeOffset64.decode_relative_delta(64),
            None
        );
        assert_eq!(
            MidiValueMode::RelativeOffset64.decode_relative_delta(0),
            None
        );

        let m = &mappings[0];
        assert_eq!(m.map_normalized(f32::NAN), 0.0);

        let dir = tempfile::tempdir().unwrap();
        let huge = dir.path().join("oversized_profile.json");
        std::fs::write(&huge, vec![b' '; (MAX_MIDI_PROFILE_BYTES + 1) as usize]).unwrap();
        assert!(MidiProfile::load_from(&huge).is_err());
    }
}
