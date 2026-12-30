//! Data-driven MIDI controller mapping, MIDI Learn targets, device profiles,
//! and semantic bi-directional hardware feedback (RGB pad LEDs, OLED display,
//! transport LEDs, and CC echo). Zero hardware/IO dependencies.
use crate::material::{MAX_LANES, MAX_LANE_LAUNCHABLES, MAX_SECTIONS};
use crate::params::ParamRef;
use anyhow::{ensure, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const MAX_MIDI_PROFILE_BYTES: u64 = 128 * 1024;

/// Incoming MIDI source selector for a `MidiMapping`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MidiSource {
    /// Control Change (`channel: None` matches any MIDI channel 0..15).
    Cc { channel: Option<u8>, cc: u8 },
    /// Note On/Off trigger (e.g. controller pad).
    Note { channel: Option<u8>, note: u8 },
    /// 14-bit Pitch Bend wheel/strip.
    PitchBend { channel: Option<u8> },
}

impl MidiSource {
    pub fn validate(&self) -> Result<()> {
        match *self {
            Self::Cc { channel, cc } => {
                ensure!(
                    channel.is_none_or(|c| c <= 15),
                    "MIDI CC channel must be 0..=15"
                );
                ensure!(cc <= 127, "MIDI CC number {cc} must be 0..=127");
            }
            Self::Note { channel, note } => {
                ensure!(
                    channel.is_none_or(|c| c <= 15),
                    "MIDI note channel must be 0..=15"
                );
                ensure!(note <= 127, "MIDI note number {note} must be 0..=127");
            }
            Self::PitchBend { channel } => {
                ensure!(
                    channel.is_none_or(|c| c <= 15),
                    "MIDI pitch bend channel must be 0..=15"
                );
            }
        }
        Ok(())
    }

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
        /// Endless encoder binary-offset relative that never sends `63`, as on the MiniLab 3's
        /// main encoder (`64` = 0, `65..=127` = `+1` and up, `62` and below = `-1` and down).
        RelativeSkip63 => ("relative_skip63", "Rel62", ["rel62"]),
        /// Fires once on press (`value > 0`).
        Trigger => ("trigger", "Trig", ["trig"]),
        /// Toggles state on press (`value > 0`).
        Toggle => ("toggle", "Tog", ["tog"]),
        /// Active while held (`value > 0`), inactive on release (`value == 0`).
        Momentary => ("momentary", "Mom", ["mom"]),
    }
}

impl MidiValueMode {
    /// How far an endless encoder turned, in clicks. Zero is no movement, and `None` means that
    /// this mode isn't for encoders.
    pub fn decode_relative_delta(self, raw: u8) -> Option<i16> {
        let value = i16::from(raw);
        match self {
            Self::RelativeSigned => Some(match raw {
                1..=63 => value,
                65..=127 => value - 128,
                _ => 0,
            }),
            Self::RelativeOffset64 => Some(value - 64),
            Self::RelativeSkip63 => Some(match raw {
                1..=63 => (value - 63).min(-1),
                65..=127 => value - 64,
                _ => 0,
            }),
            Self::Absolute | Self::Trigger | Self::Toggle | Self::Momentary => None,
        }
    }
}

/// Transport & navigation actions bindable to hardware buttons or encoders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MidiTransportAction {
    PlayPause,
    Stop,
    PauseAndFade,
    Record,
    LoopToggle,
    TapTempo,
    PrevSection,
    NextSection,
    NavigateControl,
    ConfirmControl,
    KeepLive,
}

impl MidiTransportAction {
    pub const ALL: [Self; 11] = [
        Self::PlayPause,
        Self::Stop,
        Self::PauseAndFade,
        Self::Record,
        Self::LoopToggle,
        Self::TapTempo,
        Self::PrevSection,
        Self::NextSection,
        Self::NavigateControl,
        Self::ConfirmControl,
        Self::KeepLive,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PlayPause => "Play / Pause",
            Self::Stop => "Stop",
            Self::PauseAndFade => "Pause & Fade",
            Self::Record => "MIDI Record",
            Self::LoopToggle => "Loop Toggle",
            Self::TapTempo => "Tap Tempo",
            Self::PrevSection => "Prev Section",
            Self::NextSection => "Next Section",
            Self::NavigateControl => "Scroll Control",
            Self::ConfirmControl => "Confirm / Trigger",
            Self::KeepLive => "Keep Live Overrides",
        }
    }
}

/// Destination target inside Cadence controlled by a `MidiMapping`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MidiTarget {
    /// Fixed explicit parameter address (Rack, Zone, Module, Cable, Channel, Send, Effect,
    /// Macro, Node, Lane, Song, or Section).
    Param { address: ParamRef },
    /// Smart auto-mapped macro slot (`0..=7`) tracking the currently focused instrument/effect/channel
    /// (or Project Macro 1–8 when configured and not focused in an object deck).
    FocusedMacro { slot: usize },
    /// Explicit assignable Project Macro slot (`0..=7`, M1..M8).
    ProjectMacro { slot: usize },
    /// Channel strip gain for lane index `0..=15` (following arrangement lane order).
    LaneGain { lane_index: usize },
    /// Transport / live-performance action.
    Transport { action: MidiTransportAction },
    /// Jump to arrangement section index (`0..=9`).
    LaunchSection { index: usize },
    /// Launch node slot `slot_index` on lane `lane_index`.
    LaunchLaneSlot {
        lane_index: usize,
        slot_index: usize,
    },
    /// Toggle mute on arrangement lane `lane_index`.
    MuteLane { lane_index: usize },
    /// Toggle solo on arrangement lane `lane_index`.
    SoloLane { lane_index: usize },
}

impl MidiTarget {
    fn validate(self) -> Result<()> {
        let within = |what: &str, index: usize, count: usize| {
            ensure!(
                index < count,
                "MIDI mapping {what} {index} must be within 0..={}, since counting starts at 0",
                count - 1
            );
            Ok(())
        };
        match self {
            Self::FocusedMacro { slot } | Self::ProjectMacro { slot } => {
                within("macro slot", slot, crate::macros::MAX_PROJECT_MACROS)
            }
            Self::LaneGain { lane_index }
            | Self::MuteLane { lane_index }
            | Self::SoloLane { lane_index } => within("lane", lane_index, MAX_LANES),
            Self::LaunchLaneSlot {
                lane_index,
                slot_index,
            } => {
                within("lane", lane_index, MAX_LANES)?;
                within("lane slot", slot_index, MAX_LANE_LAUNCHABLES)
            }
            Self::LaunchSection { index } => within("section", index, MAX_SECTIONS),
            Self::Param { .. } | Self::Transport { .. } => Ok(()),
        }
    }

    pub fn default_label(self) -> String {
        let nth = |index: usize| index.saturating_add(1);
        match self {
            Self::Param { address } => match address {
                ParamRef::Rack { param, .. } => format!("Rack · {}", param.label()),
                ParamRef::Zone { zone, param, .. } => {
                    format!("Zone z{zone} · {}", param.label())
                }
                ParamRef::Module {
                    zone,
                    module,
                    param,
                    ..
                } => {
                    format!("z{zone}.m{module} · {}", param.label())
                }
                ParamRef::Cable { zone, cable, .. } => {
                    format!("z{zone}.c{cable} · Cable Amt")
                }
                ParamRef::Out { rack, param } => {
                    format!("{rack} · {}", param.label())
                }
                ParamRef::Send { rack, target } => format!("{rack} → rack:{target}"),
                ParamRef::Effect { param, .. } => format!("FX · {}", param.label()),
                ParamRef::RackMod {
                    rack,
                    modulator,
                    param,
                } => format!("{rack}.mod{modulator} · {}", param.label()),
                ParamRef::RackModLink { rack, link } => {
                    format!("{rack}.link{link} · Depth")
                }
                ParamRef::Macro { index } => format!("Macro {}", usize::from(index) + 1),
                ParamRef::Node { node, param } => format!("Node #{node} · {}", param.label()),
                ParamRef::Lane { lane, slot } => format!("Lane #{lane} · {}", slot.label()),
                ParamRef::Placement { placement, slot } => {
                    format!("Placement #{placement} · {}", slot.label())
                }
                ParamRef::Song { slot } => format!("Song · {}", slot.label()),
                ParamRef::Section { section, slot } => {
                    format!("Section #{section} · {}", slot.label())
                }
            },
            Self::FocusedMacro { slot } => format!("Focused Macro {}", nth(slot)),
            Self::ProjectMacro { slot } => format!("Project Macro {}", nth(slot)),
            Self::LaneGain { lane_index } => format!("Lane {} Gain", nth(lane_index)),
            Self::Transport { action } => format!("Transport · {}", action.label()),
            Self::LaunchSection { index } => format!("Section {}", nth(index)),
            Self::LaunchLaneSlot {
                lane_index,
                slot_index,
            } => format!("Lane {} · Slot {}", nth(lane_index), nth(slot_index)),
            Self::MuteLane { lane_index } => format!("Mute Lane {}", nth(lane_index)),
            Self::SoloLane { lane_index } => format!("Solo Lane {}", nth(lane_index)),
        }
    }
}

/// One persisted MIDI controller binding.
#[derive(Clone, Debug, PartialEq)]
pub struct MidiMapping {
    pub id: u64,
    pub label: String,
    pub source: MidiSource,
    pub mode: MidiValueMode,
    pub target: MidiTarget,
    pub min: f32,
    pub max: f32,
    pub invert: bool,
    pub pickup: bool,
}

impl MidiMapping {
    /// Learned mappings count up from here, clear of the numbers a profile gives its own.
    pub const FIRST_LEARNED_ID: u64 = 1001;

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

    pub fn validate(&self) -> Result<()> {
        ensure!(self.id > 0, "MIDI mapping ID must be nonzero");
        ensure!(
            self.label.chars().count() <= 80 && !self.label.chars().any(char::is_control),
            "MIDI mapping label must be <= 80 printable characters"
        );
        self.source.validate()?;
        self.target.validate()?;
        ensure!(
            self.min.is_finite() && (0.0..=1.0).contains(&self.min),
            "MIDI mapping min {} must be finite and within 0..=1",
            self.min
        );
        ensure!(
            self.max.is_finite() && (0.0..=1.0).contains(&self.max),
            "MIDI mapping max {} must be finite and within 0..=1",
            self.max
        );
        ensure!(
            self.min <= self.max,
            "MIDI mapping min {} exceeds max {}",
            self.min,
            self.max
        );
        Ok(())
    }

    pub fn map_normalized(&self, raw_norm: f32) -> f32 {
        let clean = if raw_norm.is_finite() {
            raw_norm.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let t = if self.invert { 1.0 - clean } else { clean };
        let lo = if self.min.is_finite() {
            self.min.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let hi = if self.max.is_finite() {
            self.max.clamp(0.0, 1.0)
        } else {
            1.0
        };
        (lo + t * (hi - lo)).clamp(0.0, 1.0)
    }
}

crate::define_choice_enum! {
    /// How the controller's performance pads behave when not overridden by an explicit `MidiMapping`.
    #[derive(Default)]
    pub enum MidiPadMode {
        /// Pads send standard notes (plays Rack kits / instruments directly with velocity).
        #[default]
        Notes => ("notes", "Notes / Kits", ["kits"]),
        /// Pads 1..8 jump directly to Song Sections 1..8 with live RGB LED feedback.
        Sections => ("sections", "Sections 1–8", ["sec"]),
        /// Pads 1..8 toggle Lane Mutes 1..8 with live RGB LED feedback.
        Mutes => ("mutes", "Lane Mutes 1–8", ["mute"]),
    }
}

/// Hardware feedback wire protocol selected by a `MidiProfile` (zero hardcoded UI logic).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FeedbackProtocol {
    /// Do not transmit MIDI feedback messages.
    #[default]
    None,
    /// CC echo + NoteOn velocity (`0/64/127`) pad LED feedback, for a custom profile whose
    /// controller is known to light its pads from notes.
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
/// by `cadence-engine::midi` according to the active `FeedbackProtocol`.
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
#[derive(Clone, Debug, PartialEq)]
pub struct MidiProfile {
    pub id: String,
    pub name: String,
    pub feedback: FeedbackProtocol,
    pub pad_channel: Option<u8>,
    pub pad_notes: [u8; 8],
    pub mappings: Vec<MidiMapping>,
}

/// General MIDI drums on channel 10.
pub const DEFAULT_PAD_NOTES: [u8; 8] = [36, 37, 38, 39, 40, 41, 42, 43];

/// What applies when no profile file does: a clean canvas for MIDI Learn + universal MMC transport.
///
/// The device behind it is unknown. A synth would play pad feedback as drums, and a loopback
/// port would return it as playing, so nothing is sent.
impl Default for MidiProfile {
    fn default() -> Self {
        Self {
            id: Self::GENERIC_ID.into(),
            name: "Generic MIDI".into(),
            feedback: FeedbackProtocol::None,
            pad_channel: Some(9),
            pad_notes: DEFAULT_PAD_NOTES,
            mappings: Vec::new(),
        }
    }
}

impl MidiProfile {
    pub const GENERIC_ID: &'static str = "generic";
    pub const MAX_MAPPINGS: usize = 256;

    /// A profile is known by its file: `studio.midi.json` holds the profile `studio`.
    pub fn id_for_file(path: &Path) -> String {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let without = |name: &str, end: &str| -> Option<String> {
            let (stem, tail) = name.split_at_checked(name.len().checked_sub(end.len())?)?;
            tail.eq_ignore_ascii_case(end).then(|| stem.to_owned())
        };
        let stem = without(&name, ".json").unwrap_or_else(|| name.into_owned());
        without(&stem, ".midi").unwrap_or(stem)
    }

    /// Whether `other` is this profile under another file name.
    pub fn does_the_same_as(&self, other: &Self) -> bool {
        let renamed = Self {
            id: other.id.clone(),
            ..self.clone()
        };
        renamed == *other
    }

    /// Hold these mappings instead, numbered in order from 1.
    pub fn set_mappings(&mut self, mappings: impl IntoIterator<Item = MidiMapping>) {
        self.mappings = (1..)
            .zip(mappings)
            .map(|(id, mapping)| MidiMapping { id, ..mapping })
            .collect();
    }

    pub fn validate(&self) -> Result<()> {
        crate::params::validate_entity_name(&self.id, 64, "MIDI profile id")?;
        crate::params::validate_entity_name(&self.name, 80, "MIDI profile")?;
        ensure!(
            self.pad_channel.is_none_or(|c| c <= 15),
            "MIDI profile pad_channel must be 0..=15"
        );
        ensure!(
            self.pad_notes.iter().all(|&n| n <= 127),
            "MIDI profile pad_notes must be 0..=127"
        );
        ensure!(
            self.mappings.len() <= Self::MAX_MAPPINGS,
            "MIDI profile supports at most {} mappings",
            Self::MAX_MAPPINGS
        );
        let mut ids = HashSet::with_capacity(self.mappings.len());
        for mapping in &self.mappings {
            mapping.validate()?;
            ensure!(
                ids.insert(mapping.id),
                "Duplicate MIDI mapping ID {} in profile '{}'",
                mapping.id,
                self.name
            );
        }
        Ok(())
    }
}

/// One thing found in a `controllers` folder.
#[derive(Clone, Debug)]
pub enum MidiProfileFind {
    Profile {
        file: PathBuf,
        profile: MidiProfile,
    },
    UnreadableFile {
        file: PathBuf,
        reason: String,
    },
    UnreadableFolder {
        folder: PathBuf,
        reason: String,
    },
    /// A file that is left out, and what to do about it.
    Skipped(String),
}

/// The controller profiles on offer, each with an ID of its own. Generic MIDI is always among
/// them and comes first.
#[derive(Clone, Debug)]
pub struct MidiProfileCatalog {
    /// The musician's own folder. Its files go ahead of those that ship with Cadence.
    own: Option<PathBuf>,
    listed: Vec<ListedProfile>,
    unreadable: Vec<Unreadable>,
    skipped: Vec<String>,
}

#[derive(Clone, Debug)]
struct ListedProfile {
    profile: MidiProfile,
    /// Generic MIDI has none until the musician saves their own.
    file: Option<PathBuf>,
    /// The file is no longer there.
    gone: bool,
}

#[derive(Clone, Debug)]
struct Unreadable {
    path: PathBuf,
    /// The one profile in a file. A folder could hold any.
    profile: Option<String>,
    reason: String,
}

impl Default for MidiProfileCatalog {
    fn default() -> Self {
        Self::new(None, [])
    }
}

impl MidiProfileCatalog {
    /// Where two files have the same name, the first one found is listed, so look in the
    /// musician's `own` folder first.
    pub fn new(own: Option<PathBuf>, finds: impl IntoIterator<Item = MidiProfileFind>) -> Self {
        let mut catalog = Self {
            own,
            listed: vec![ListedProfile {
                profile: MidiProfile::default(),
                file: None,
                gone: false,
            }],
            unreadable: Vec::new(),
            skipped: Vec::new(),
        };
        for find in finds {
            catalog.add(find);
        }
        catalog
    }

    fn add(&mut self, find: MidiProfileFind) {
        match find {
            MidiProfileFind::Profile { file, mut profile } => {
                profile.id = MidiProfile::id_for_file(&file);
                if let Err(err) = profile.validate() {
                    let reason = format!("Cannot use controller {}: {err:#}", file.display());
                    return self.add(MidiProfileFind::UnreadableFile { file, reason });
                }
                let found = ListedProfile {
                    profile,
                    file: Some(file),
                    gone: false,
                };
                match self.position(&found.profile.id) {
                    Some(at) if self.listed[at].file.is_some() => {}
                    Some(at) => self.listed[at] = found,
                    None => self.listed.push(found),
                }
            }
            MidiProfileFind::UnreadableFile { file, reason } => self.unreadable.push(Unreadable {
                profile: Some(MidiProfile::id_for_file(&file)),
                path: file,
                reason,
            }),
            MidiProfileFind::UnreadableFolder { folder, reason } => {
                self.unreadable.push(Unreadable {
                    path: folder,
                    profile: None,
                    reason,
                });
            }
            MidiProfileFind::Skipped(text) => self.skipped.push(text),
        }
    }

    /// Where a file or its folder can no longer be read, keep what it last held. A slip while
    /// editing one then costs nothing that was working. The profile `in_use` stays even once its
    /// file has gone, unless the musician has it in another. One that came with Cadence under the
    /// same name waits until they choose something else, or takes over at once if it is the same.
    #[must_use]
    pub fn keeping(mut self, last: &Self, in_use: Option<&str>) -> Self {
        let used = in_use.and_then(|id| Some((id, last.file(id)?)));
        let gone = used.filter(|(id, path)| {
            let file = self.file(id);
            let same = self.find(id) == last.find(id);
            file != Some(path) && !self.is_own(file) && !self.is_unreadable(path) && !same
        });
        if let Some((id, path)) = gone {
            self.unreadable.push(Unreadable {
                path: path.to_owned(),
                profile: Some(id.to_owned()),
                reason: format!("{} is gone. Save the profile to keep it.", path.display()),
            });
        }
        for kept in &last.listed {
            let Some(file) = &kept.file else { continue };
            if !self.is_unreadable(file) {
                continue;
            }
            let kept = ListedProfile {
                gone: gone.is_some_and(|(_, path)| path == file),
                ..kept.clone()
            };
            match self.position(&kept.profile.id) {
                Some(at) if self.is_own(self.listed[at].file.as_deref()) => {}
                Some(at) => self.listed[at] = kept,
                None => self.listed.push(kept),
            }
        }
        self
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.listed.iter().position(|l| l.profile.id == id)
    }

    fn is_unreadable(&self, file: &Path) -> bool {
        self.unreadable.iter().any(|u| file.starts_with(&u.path))
    }

    fn is_own(&self, file: Option<&Path>) -> bool {
        let own = self.own.as_deref();
        file.is_some_and(|file| own.is_some_and(|own| file.starts_with(own)))
    }

    pub fn profiles(&self) -> impl ExactSizeIterator<Item = &MidiProfile> {
        self.listed.iter().map(|listed| &listed.profile)
    }

    pub fn find(&self, id: &str) -> Option<&MidiProfile> {
        self.profiles().find(|profile| profile.id == id)
    }

    pub fn generic(&self) -> &MidiProfile {
        &self.listed[0].profile
    }

    /// The file that the listed profile `id` came from.
    pub fn file(&self, id: &str) -> Option<&Path> {
        self.listed[self.position(id)?].file.as_deref()
    }

    /// Whether the file of the listed profile `id` is no longer there.
    pub fn is_gone(&self, id: &str) -> bool {
        self.position(id).is_some_and(|at| self.listed[at].gone)
    }

    /// Whether a file that can be read holds the same as `profile`, under whatever name.
    pub fn holds(&self, profile: &MidiProfile) -> bool {
        self.listed.iter().any(|listed| {
            let file = listed.file.as_deref();
            file.is_some_and(|file| !self.is_unreadable(file))
                && listed.profile.does_the_same_as(profile)
        })
    }

    /// The file for the musician's own version of the profile `id`, there already or not.
    pub fn own_file(&self, id: &str) -> Option<PathBuf> {
        match self.file(id) {
            Some(file) if self.is_own(Some(file)) => Some(file.to_owned()),
            _ => Some(self.own.as_ref()?.join(format!("{id}.midi.json"))),
        }
    }

    /// Everything found that isn't on offer, and why.
    pub fn warnings(&self) -> impl Iterator<Item = &str> {
        let unreadable = self.unreadable.iter().map(|u| &*u.reason);
        unreadable.chain(self.skipped.iter().map(|text| &**text))
    }

    /// Why the profile `id` is missing, or may not be what the musician's own file holds.
    pub fn problem(&self, id: &str) -> Option<&str> {
        let listed = self.find(id).is_some();
        let file = self.file(id);
        let unreadable = self.unreadable.iter().find(|u| {
            let kept = file.is_some_and(|file| file.starts_with(&u.path));
            let could_hold = u.profile.as_deref().is_none_or(|held| held == id);
            // A shipped profile stands in for the musician's own.
            let stands_in = self.is_own(Some(&u.path)) && !self.is_own(file);
            kept || (could_hold && (stands_in || !listed))
        });
        unreadable.map(|u| &*u.reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "own/controllers";
    const SHIPPED: &str = "shipped/controllers";

    fn holds(folder: &str, id: &str, name: &str) -> MidiProfileFind {
        MidiProfileFind::Profile {
            file: Path::new(folder).join(format!("{id}.midi.json")),
            profile: MidiProfile {
                name: name.into(),
                ..MidiProfile::default()
            },
        }
    }

    fn broken(folder: &str, id: &str) -> MidiProfileFind {
        MidiProfileFind::UnreadableFile {
            file: Path::new(folder).join(format!("{id}.midi.json")),
            reason: format!("Cannot read {id} in {folder}"),
        }
    }

    fn catalog(finds: impl IntoIterator<Item = MidiProfileFind>) -> MidiProfileCatalog {
        MidiProfileCatalog::new(Some(OWN.into()), finds)
    }

    fn names(catalog: &MidiProfileCatalog) -> Vec<&str> {
        catalog.profiles().map(|p| &*p.name).collect()
    }

    #[test]
    fn a_catalog_offers_generic_first_and_one_profile_for_each_file_name() {
        assert_eq!(names(&MidiProfileCatalog::default()), ["Generic MIDI"]);
        let catalog = catalog([
            holds(OWN, "keys", "My keys"),
            holds(OWN, "generic", "My start"),
            holds(OWN, "pads", ""),
            holds(SHIPPED, "keys", "Shipped keys"),
            holds(SHIPPED, "faders", "Shipped faders"),
        ]);
        assert_eq!(names(&catalog), ["My start", "My keys", "Shipped faders"]);
        assert_eq!(catalog.generic().name, "My start");
        assert_eq!(catalog.warnings().count(), 1);
        assert!(catalog.problem("pads").is_some() && catalog.problem("keys").is_none());

        // Saving never writes over a file that ships with Cadence.
        for id in ["keys", "faders", "new"] {
            let own = Path::new(OWN).join(format!("{id}.midi.json"));
            assert_eq!(catalog.own_file(id), Some(own));
        }
    }

    #[test]
    fn a_file_that_stops_reading_keeps_what_it_last_held() {
        let last = catalog([
            holds(OWN, "keys", "My keys"),
            holds(OWN, "pads", "My pads"),
            holds(OWN, "old", "Old"),
            holds(SHIPPED, "keys", "Shipped keys"),
        ]);
        let next = catalog([
            broken(OWN, "keys"),
            broken(OWN, "pads"),
            broken(OWN, "new"),
            holds(SHIPPED, "keys", "Shipped keys"),
        ]);
        // On a first look there is nothing to keep, so the shipped one stands in.
        assert_eq!(next.find("keys").unwrap().name, "Shipped keys");
        assert!(next.problem("keys").is_some());

        let next = next.keeping(&last, None);
        assert_eq!(names(&next), ["Generic MIDI", "My keys", "My pads"]);
        for id in ["keys", "pads", "new"] {
            assert_eq!(
                next.problem(id),
                Some(&*format!("Cannot read {id} in {OWN}"))
            );
        }
        // Taken away on purpose.
        assert!(next.problem("old").is_none());

        let edited = holds(OWN, "keys", "My new keys");
        let next =
            catalog([edited, holds(SHIPPED, "keys", "Shipped keys")]).keeping(&next, Some("keys"));
        assert_eq!(names(&next), ["Generic MIDI", "My new keys"]);
        assert!(next.problem("keys").is_none());
    }

    #[test]
    fn a_folder_that_stops_reading_keeps_what_it_last_held() {
        let shipped = || holds(SHIPPED, "faders", "Shipped faders");
        let last = catalog([holds(OWN, "solo", "My solo"), shipped()]);
        let gone = MidiProfileFind::UnreadableFolder {
            folder: OWN.into(),
            reason: "Permission denied".into(),
        };
        let next = catalog([gone, shipped()]);
        assert_eq!(next.problem("solo"), Some("Permission denied"));
        let next = next.keeping(&last, Some("solo"));
        assert_eq!(next.find("solo").unwrap().name, "My solo");
        assert_eq!(next.problem("solo"), Some("Permission denied"));
        assert!(!next.is_gone("solo"));
        // The musician's own version, if there is one, is in the folder that can't be read.
        assert_eq!(next.problem("faders"), Some("Permission denied"));
    }

    #[test]
    fn a_profile_whose_file_has_gone_is_kept_only_while_it_is_in_use() {
        let shipped = || holds(SHIPPED, "keys", "Shipped keys");
        let last = catalog([
            holds(OWN, "solo", "My solo"),
            holds(OWN, "keys", "My keys"),
            shipped(),
        ]);
        let used = catalog([shipped()]).keeping(&last, Some("solo"));
        assert_eq!(used.find("solo").unwrap().name, "My solo");
        assert!(used.problem("solo").unwrap().contains("solo.midi.json"));
        // It is still there on the next look, whatever else is wrong, until the musician picks
        // another.
        let closed = MidiProfileFind::UnreadableFolder {
            folder: Path::new(OWN).join("stage"),
            reason: "Permission denied".into(),
        };
        let used = catalog([shipped(), closed]).keeping(&used, Some("solo"));
        assert!(used.problem("solo").unwrap().contains("solo.midi.json"));
        let solo = used.find("solo").unwrap();
        assert!(used.is_gone("solo") && !used.holds(solo) && !used.is_gone("keys"));
        // Renamed, it is still in a file.
        let renamed = holds(OWN, "encore", "My solo");
        let used = catalog([renamed, shipped()]).keeping(&used, Some("solo"));
        assert!(used.is_gone("solo") && used.holds(used.find("solo").unwrap()));
        let left = catalog([shipped()]).keeping(&used, Some("keys"));
        assert!(left.find("solo").is_none());

        // Your own version of one that came with Cadence is no different.
        let used = catalog([shipped()]).keeping(&last, Some("keys"));
        assert_eq!(used.find("keys").unwrap().name, "My keys");
        let left = catalog([shipped()]).keeping(&used, Some("generic"));
        assert_eq!(left.find("keys").unwrap().name, "Shipped keys");
        assert_eq!(left.problem("keys"), None);

        // Unless it never differed, so there is nothing to keep.
        let copied = catalog([holds(OWN, "keys", "Shipped keys"), shipped()]);
        let used = catalog([shipped()]).keeping(&copied, Some("keys"));
        assert!(!used.is_gone("keys") && used.problem("keys").is_none());

        // Moved within your own folder, it carries on from there.
        let moved = holds(&format!("{OWN}/stage"), "keys", "Moved keys");
        let used = catalog([moved, shipped()]).keeping(&last, Some("keys"));
        assert_eq!(used.find("keys").unwrap().name, "Moved keys");
        assert_eq!(used.problem("keys"), None);
    }

    #[test]
    fn a_damaged_shipped_file_never_holds_back_the_musicians_own() {
        let last = catalog([
            holds(OWN, "keys", "My keys"),
            holds(SHIPPED, "keys", "Shipped keys"),
        ]);
        let edited = holds(OWN, "keys", "My new keys");
        let next = catalog([edited, broken(SHIPPED, "keys")]).keeping(&last, None);
        assert_eq!(next.find("keys").unwrap().name, "My new keys");
        assert_eq!(next.problem("keys"), None);
    }

    #[test]
    fn a_profile_is_known_by_its_file_name_in_any_letter_case() {
        for (file, id) in [
            ("controllers/studio.midi.json", "studio"),
            ("Caps.MIDI.JSON", "Caps"),
            ("plain.json", "plain"),
            ("clavinet-é.midi.json", "clavinet-é"),
            ("é", "é"),
        ] {
            assert_eq!(MidiProfile::id_for_file(Path::new(file)), id);
        }
    }

    #[test]
    fn relative_modes_decode_a_click_each_way() {
        for (mode, right, left, still) in [
            (MidiValueMode::RelativeSigned, 1, 127, 64),
            (MidiValueMode::RelativeOffset64, 65, 63, 64),
            (MidiValueMode::RelativeSkip63, 65, 62, 64),
        ] {
            for (raw, clicks) in [(right, 1), (left, -1), (still, 0)] {
                assert_eq!(
                    mode.decode_relative_delta(raw),
                    Some(clicks),
                    "{mode:?} {raw}"
                );
            }
        }
        assert_eq!(MidiValueMode::Absolute.decode_relative_delta(65), None);
    }

    #[test]
    fn a_number_past_the_last_slot_is_named_as_the_mistake_it_is() {
        let source = MidiSource::Cc {
            channel: None,
            cc: 74,
        };
        let check =
            |target| MidiMapping::new(1, source, MidiValueMode::Absolute, target).validate();
        assert!(check(MidiTarget::FocusedMacro { slot: 7 }).is_ok());
        for target in [
            MidiTarget::FocusedMacro { slot: 8 },
            MidiTarget::ProjectMacro { slot: usize::MAX },
        ] {
            let mistake = check(target).unwrap_err().to_string();
            assert!(mistake.contains("0..=7"), "{mistake}");
        }
        for (lane_index, slot_index) in [(MAX_LANES, 0), (0, MAX_LANE_LAUNCHABLES)] {
            let target = MidiTarget::LaunchLaneSlot {
                lane_index,
                slot_index,
            };
            assert!(check(target).is_err(), "{target:?}");
        }
    }

    #[test]
    fn validation_rejects_bad_mappings_and_nan() {
        let mut mapping = MidiMapping {
            id: 1,
            source: MidiSource::Cc {
                channel: None,
                cc: 74,
            },
            target: MidiTarget::FocusedMacro { slot: 0 },
            mode: MidiValueMode::Absolute,
            pickup: false,
            min: 0.1,
            max: 0.9,
            invert: false,
            label: "Cutoff".into(),
        };
        mapping.validate().unwrap();
        assert!(mapping.map_normalized(f32::NAN).is_finite());

        mapping.source = MidiSource::Cc {
            channel: Some(16),
            cc: 74,
        };
        assert!(mapping.validate().is_err());

        mapping.source = MidiSource::Cc {
            channel: Some(0),
            cc: 128,
        };
        assert!(mapping.validate().is_err());

        mapping.source = MidiSource::Cc {
            channel: Some(0),
            cc: 74,
        };
        mapping.min = f32::NAN;
        assert!(mapping.validate().is_err());

        let mut cfg = crate::config::UserConfig::default();
        cfg.midi_mappings.push(mapping);
        assert!(cfg.validate().is_err());

        let padded_id = MidiProfile {
            id: format!("{}{}", " ".repeat(80), "valid"),
            ..MidiProfile::default()
        };
        assert!(padded_id.validate().is_err());

        let padded_name = MidiProfile {
            name: format!("{}{}", " ".repeat(100), "Valid Name"),
            ..MidiProfile::default()
        };
        assert!(padded_name.validate().is_err());
    }
}
