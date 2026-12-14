//! Core retained-material domain types, constants, and entity lookups.

use super::{BarMap, LiveTiming};
use crate::macros::MacroControl;
use crate::params::{AddressClass, ParamRef};
use crate::params::{ConductorSlotParam, NodeParam, VoiceSlotParam};
use anyhow::{bail, ensure, Result};
use cadence_music::event::{NoteEvent, StepChange};
use cadence_music::event::{NoteGate, Velocity};
use cadence_music::time::EndRule;
use cadence_music::time::TimeSignature;
use cadence_sound::mixer::ValueMode;
use cadence_sound::mixer::{
    Duck, EffectDevice, EffectKind, OutStrip, Rack, RackRef, RackRole, RackSend,
};
use cadence_sound::rack::{PanelPin, PatchCable, RackModule, RackPatch, RackZone};
use std::ops::RangeInclusive;


/// Schema of a native project, including a project embedded in a take.
pub const VERSION: u32 = 3;
/// Default tempo (BPM) for a new empty [`Project`] and [`ConductorSlotParam::Tempo`] reset.
pub const DEFAULT_PROJECT_BPM: f64 = 128.0;
pub const MAX_NAME_LEN: usize = 120;
pub const MAX_GLOBAL_MODULATIONS: usize = 256;
pub const MAX_TRANSACTION_EDITS: usize = 16_384;


pub type Id = u64;

#[derive(Clone, Debug, PartialEq)]
pub enum NodeValue {
    Notes(Vec<NoteEvent>),
    Rhythm(bool),
    Value(f32),
}

impl NodeValue {
    pub fn notes(&self) -> Option<&[NoteEvent]> {
        if let Self::Notes(events) = self {
            Some(events.as_slice())
        } else {
            None
        }
    }

    pub fn active(&self) -> bool {
        match self {
            Self::Notes(events) => !events.is_empty(),
            Self::Rhythm(active) => *active,
            Self::Value(_) => false,
        }
    }
}

/// Global value-curve modulation driving any automatable [`ParamRef`].
#[derive(Clone, Debug, PartialEq)]
pub struct Modulation {
    pub id: Id,
    pub name: String,
    pub target: ParamRef,
    pub node: Id,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewStep {
    pub time: i64,
    pub value: NodeValue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Consumer {
    pub kind: String,
    pub id: Id,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacementSample {
    pub lane: Id,
    pub placement: Id,
    pub node: Id,
    pub rack: Id,
    pub song_step: u32,
    pub pattern_time: i64,
    pub events: Vec<NoteEvent>,
    pub eligible: bool,
    pub local_exception: bool,
}

/// Persistent edits only. Platform IO and transport remain application actions.
/// IDs are supplied by the session allocator and never recycle through undo.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Add a new output to the shared graph. All existing listeners of its
    /// main input receive the processed stream. The original node and its
    /// parameter bindings retain their identity.
    InsertStage {
        node: Node,
    },
    PutNode {
        node: Node,
    },
    RemoveNode {
        id: Id,
    },
    RenameNode {
        id: Id,
        name: Option<String>,
    },
    SetNote {
        node: Id,
        step: u32,
        events: Vec<NoteEvent>,
    },
    SetRhythm {
        node: Id,
        step: usize,
        active: bool,
    },
    SetValue {
        node: Id,
        step: u32,
        value: Option<f32>,
    },
    ResizeNode {
        node: Id,
        length: usize,
    },
    ForkNode {
        source: Id,
        id: Id,
        name: Option<String>,
    },
    SetVariationStep {
        node: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    },
    SetNodeBypass {
        node: Id,
        bypassed: bool,
    },
    CreateRack {
        rack: Rack,
    },
    UpdateRackMeta {
        id: Id,
        name: Option<String>,
        output: Option<RackRef>,
        sends: Option<Vec<RackSend>>,
    },
    /// Edit a voice in place. Surviving zone IDs keep their identity.
    UpdateRackVoice {
        id: Id,
        voice: RackPatch,
    },
    /// Instantiate another patch whose local IDs belong to a new set of zones.
    ReplaceRackVoice {
        id: Id,
        voice: RackPatch,
    },
    AddRackZone {
        rack: Id,
        zone: RackZone,
        index: Option<usize>,
    },
    RemoveRackZone {
        rack: Id,
        zone: u16,
    },
    ReorderRackZone {
        rack: Id,
        zone: u16,
        target_index: usize,
    },
    AddRackModule {
        rack: Id,
        zone: u16,
        module: RackModule,
    },
    RemoveRackModule {
        rack: Id,
        zone: u16,
        module: u16,
    },
    RenameRackModule {
        rack: Id,
        zone: u16,
        module: u16,
        name: String,
    },
    SetRackModuleBypass {
        rack: Id,
        zone: u16,
        module: u16,
        bypassed: bool,
    },
    SetRackZoneMuted {
        rack: Id,
        zone: u16,
        muted: bool,
    },
    SetRackZoneSolo {
        rack: Id,
        zone: u16,
        solo: bool,
    },
    ConnectCable {
        rack: Id,
        zone: u16,
        cable: PatchCable,
    },
    DisconnectCable {
        rack: Id,
        zone: u16,
        cable: u16,
    },
    PinPanelControl {
        rack: Id,
        pin: PanelPin,
        index: Option<usize>,
    },
    UnpinPanelControl {
        rack: Id,
        index: usize,
    },
    RemoveRack {
        id: Id,
    },
    PutLane {
        lane: Lane,
    },
    RemoveLane {
        id: Id,
    },
    ReorderLane {
        lane: Id,
        target_index: usize,
    },
    AddLaunchable {
        lane: Id,
        entry: Launchable,
    },
    DropLaunchable {
        lane: Id,
        node: Id,
    },
    PutPlacement {
        lane: Id,
        placement: Placement,
    },
    RemovePlacement {
        id: Id,
    },
    SetException {
        placement: Id,
        step: u32,
        events: Option<Vec<NoteEvent>>,
    },
    PutSection {
        section: Section,
    },
    /// Remove a section and every instance of it.
    RemoveSection {
        id: Id,
    },
    /// Place a section on the song, or move/update an instance.
    PutInstance {
        instance: SectionInstance,
    },
    RemoveInstance {
        id: Id,
    },
    SetSectionValue {
        section: Id,
        address: ParamRef,
        value: Option<f32>,
    },
    SetInstanceValue {
        instance: Id,
        address: ParamRef,
        value: Option<f32>,
    },
    /// Substitute `target` with `replacement` across every visit of `section` (`None` clears).
    SetSectionNodeOverride {
        section: Id,
        target: Id,
        replacement: Option<Id>,
    },
    /// Substitute `target` with `replacement` inside one visit `instance` (`None` clears).
    SetInstanceNodeOverride {
        instance: Id,
        target: Id,
        replacement: Option<Id>,
    },
    AddEffect {
        rack: RackRef,
        device: EffectDevice,
        index: Option<usize>,
    },
    RemoveEffect {
        device: Id,
    },
    MoveEffect {
        device: Id,
        target_rack: RackRef,
        target_slot: Option<usize>,
    },
    UpdateEffect {
        device: Id,
        name: Option<String>,
        bypassed: Option<bool>,
        kind: Option<EffectKind>,
    },
    AddRackModulator {
        rack: RackRef,
        modulator: cadence_sound::mixer::RackModulator,
    },
    RemoveRackModulator {
        rack: RackRef,
        modulator: u16,
    },
    UpdateRackModulator {
        rack: RackRef,
        modulator: u16,
        name: Option<String>,
        bypassed: Option<bool>,
        trigger_lane: Option<Option<Id>>,
    },
    AddRackModLink {
        rack: RackRef,
        link: cadence_sound::mixer::RackModLink,
    },
    RemoveRackModLink {
        rack: RackRef,
        link: u16,
    },
    SetParam {
        address: ParamRef,
        value: f32,
    },
    PutModulation {
        modulation: Modulation,
    },
    RemoveModulation {
        id: Id,
    },
    PutDuck {
        duck: Duck,
    },
    RemoveDuck {
        id: Id,
    },
    SetTempo {
        bpm: f64,
    },
    SetTimeSignature {
        time_signature: TimeSignature,
    },
    SetKey {
        root_midi: u8,
        scale: Vec<i8>,
    },
    /// Set or clear the harmony every lane follows.
    SetHarmony {
        node: Option<Id>,
    },
    /// Set or clear the feel every lane plays with.
    SetFeel {
        amount: Option<f32>,
    },
    SetEndRule {
        end: EndRule,
    },
    SetBars {
        bars: usize,
    },
    RenameProject {
        title: String,
    },
    SetLiveTiming {
        timing: LiveTiming,
    },
    SetMacroValue {
        index: u8,
        value: f32,
    },
    PutMacro {
        macro_control: MacroControl,
    },
    RemoveMacro {
        index: u8,
    },
}

impl Project {
    /// Smallest arrangement step horizon required to keep all existing placements, sections,
    /// and placed section instances in bounds.
    pub fn minimum_occupied_steps(&self) -> u64 {
        let mut max_end = 0u64;
        for lane in &self.lanes {
            for place in &lane.placements {
                let end =
                    (i64::from(place.start_step) + i64::from(place.length_steps)).max(0) as u64;
                max_end = max_end.max(end);
            }
        }
        for section in &self.sections {
            max_end = max_end.max(u64::from(section.length_steps));
        }
        for inst in &self.instances {
            if let Some(sec) = self.section(inst.section) {
                max_end = max_end.max(u64::from(inst.start_step) + u64::from(sec.length_steps));
            }
        }
        max_end
    }

    /// Sorted unique external filter groove slot IDs (`0..=127`) referenced by Filter devices
    /// without a bound project `Node` (or by section/instance `EnvPattern` overrides).
    pub fn used_filter_groove_slots(&self) -> Vec<u8> {
        let mut slots = Vec::new();
        for dev in self.all_effects() {
            if let EffectKind::Filter(fp) = dev.kind {
                if fp.env_node_id.is_none() {
                    slots.push(fp.env_pattern);
                }
            }
        }
        let max_slot = (cadence_sound::filter_patterns::FILTER_ENV_PATTERN_COUNT - 1) as f32;
        for (addr, value) in self
            .sections
            .iter()
            .flat_map(|s| s.values.iter())
            .chain(self.instances.iter().flat_map(|i| i.values.iter()))
        {
            if matches!(
                addr,
                ParamRef::Effect {
                    param: cadence_sound::mixer::EffectParam::EnvPattern,
                    ..
                }
            ) && value.is_finite()
            {
                slots.push(value.round().clamp(0.0, max_slot) as u8);
            }
        }
        slots.sort_unstable();
        slots.dedup();
        slots
    }

    pub fn macro_control(&self, index: u8) -> Option<&MacroControl> {
        self.macros.iter().find(|m| m.index == index)
    }

    pub fn macro_control_mut(&mut self, index: u8) -> Option<&mut MacroControl> {
        self.macros.iter_mut().find(|m| m.index == index)
    }

    /// Effective dispatch class of `address` in this project.
    /// A `ParamRef::Macro` classifies as `Score` if any of its bindings targets a
    /// `Score` address, and `Sound` otherwise.
    pub fn address_class(&self, address: ParamRef) -> AddressClass {
        if let ParamRef::Macro { index } = address {
            if let Some(mac) = self.macro_control(index) {
                if mac
                    .bindings
                    .iter()
                    .any(|b| b.target.static_class() == AddressClass::Score)
                {
                    return AddressClass::Score;
                }
            }
            return AddressClass::Sound;
        }
        address.static_class()
    }
}

/// A unit-range amount as a whole percentage.
#[cfg(test)]
mod tests {
    use super::*;
    use cadence_music::event::Pitch;

    #[test]
    fn item_placed_and_from_placed_preserve_context_voice_and_exceptions() {
        let mut p = Placement::in_section(10, 5, -4, 20);
        p.voice = VoiceSlots {
            transpose: Some(-12),
            dynamics: Some(0.8),
            feel: Some(0.0),
        };
        p.exceptions = vec![StepChange::events(
            2,
            vec![NoteEvent::note(2, Pitch::degree(5))],
        )];
        let item = Item::Play {
            lane: 1,
            placement: p.clone(),
        };
        let laid = item.placed(64).unwrap();
        assert_eq!(laid.start_step, 60);
        assert_eq!(laid.node, 5);
        assert_eq!(laid.context, ContextMode::Own);
        assert_eq!(laid.voice, p.voice);
        assert_eq!(laid.exceptions, p.exceptions);

        let roundtripped = Item::from_placed(1, &laid, 64);
        assert_eq!(roundtripped, item);

        let trimmed = laid.trimmed(2, 10);
        assert_eq!(trimmed.start_step, 62);
        assert_eq!(trimmed.length_steps, 10);
        assert_eq!(trimmed.context, ContextMode::Own);
        assert_eq!(trimmed.voice, p.voice);
        assert_eq!(trimmed.exceptions.len(), 1);
        assert_eq!(trimmed.exceptions[0].step, 0);
        assert_eq!(trimmed.exceptions[0].events[0].step, 0);
    }

    #[test]
    fn node_conductor_voice_section_and_edit_roundtrip_json() {
        let node = Node::new(
            7,
            NodeBody::Apply {
                op: TransformOp::Control {
                    target: "cutoff".into(),
                },
                bypassed: false,
                main: 1,
                side: vec![2],
            },
        );
        assert!(!node.is_named());
        assert_eq!(node.display_name(), "Control cutoff");

        let mut sec = Section::new(30, "Chorus", 64);
        sec.conductor.tempo = Some(128.0);
        sec.conductor.feel = Some(0.0);
        sec.values.push((
            ParamRef::Node {
                node: 7,
                param: NodeParam::ArpRate,
            },
            2.0,
        ));
        assert_eq!(sec.values.len(), 1);

        let edit = Edit::SetSectionValue {
            section: 30,
            address: ParamRef::Lane {
                lane: 3,
                slot: VoiceSlotParam::Dynamics,
            },
            value: Some(0.75),
        };
        assert!(matches!(edit, Edit::SetSectionValue { section: 30, .. }));
    }
}

/// A name as it is stored: trimmed, and absent when nothing is left.
pub(crate) fn normalized_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
