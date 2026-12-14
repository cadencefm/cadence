//! A zone: the notes it answers to, how it turns them into voices, how loud it is, and
//! the graph that sounds.

use super::graph::{self, Graph};
use super::modules::{ModuleKind, SamplerModule};
use super::range::{ChokeGroup, KeyRange, VelocityRange, TOP_KEY};
use super::voice::{PitchTracking, VoiceMode, VoiceSettings};
use super::{PartName, ZoneParam};
use cadence_notation::spec::Refusal;

/// One zone of an instrument.
///
/// It answers to a range of keys and a range of velocities, may choke with others,
/// has a root key its graph is tuned against, a gain and a pan, and a graph of modules
/// and cables that sounds. It is whole: its gain, pan and root are values their
/// parameters accept, and each of its parts keeps itself whole. Which zone it is, its
/// instrument knows; a zone does not hold its own identity.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    name: PartName,
    keys: KeyRange,
    root_midi: u8,
    velocities: VelocityRange,
    gain_db: f32,
    pan: f32,
    choke_group: Option<ChokeGroup>,
    muted: bool,
    solo: bool,
    voice: VoiceSettings,
    graph: Graph,
}

impl Zone {
    /// A zone sounding `graph`: answering to every key and velocity, rooted at middle
    /// C, at unity and centred, choking with nothing.
    pub fn new(name: PartName, graph: Graph) -> Self {
        Self {
            name,
            keys: KeyRange::ALL,
            root_midi: 60,
            velocities: VelocityRange::ALL,
            gain_db: 0.0,
            pan: 0.0,
            choke_group: None,
            muted: false,
            solo: false,
            voice: VoiceSettings::default(),
            graph,
        }
    }

    /// A zone that plays a sample and nothing else: a sampler, with no sample yet,
    /// cabled to the output.
    pub fn sample_player(name: PartName) -> Self {
        Self::new(name, Graph::sample_player())
    }

    /// A pad: a zone that plays the sample at `path` when `key` is struck, at the
    /// pitch it was recorded. A key past the top one is the top one. Refused when the
    /// path is none a sampler takes.
    pub fn sample_pad(
        name: PartName,
        key: u8,
        path: impl Into<String>,
    ) -> Result<Self, graph::Refused> {
        let mut zone = Self::sample_player(name);
        let sampler = SamplerModule {
            path: Some(path.into()),
            ..SamplerModule::default()
        };
        zone.graph
            .set_settings(Graph::SAMPLER, ModuleKind::Sampler(sampler))?;
        zone.keys = KeyRange::nearest(key);
        zone.move_root(zone.keys.low());
        Ok(zone)
    }

    #[inline]
    pub fn name(&self) -> &PartName {
        &self.name
    }

    /// The keys it answers to.
    #[inline]
    pub const fn keys(&self) -> KeyRange {
        self.keys
    }

    /// The key its graph is tuned against.
    #[inline]
    pub const fn root_midi(&self) -> u8 {
        self.root_midi
    }

    /// The velocities it answers to.
    #[inline]
    pub const fn velocities(&self) -> VelocityRange {
        self.velocities
    }

    #[inline]
    pub const fn gain_db(&self) -> f32 {
        self.gain_db
    }

    #[inline]
    pub const fn pan(&self) -> f32 {
        self.pan
    }

    /// The group it chokes with, if any.
    #[inline]
    pub const fn choke_group(&self) -> Option<ChokeGroup> {
        self.choke_group
    }

    #[inline]
    pub const fn muted(&self) -> bool {
        self.muted
    }

    #[inline]
    pub const fn solo(&self) -> bool {
        self.solo
    }

    /// How it turns notes into voices.
    #[inline]
    pub const fn voice(&self) -> VoiceSettings {
        self.voice
    }

    /// What sounds: its modules and the cables between them.
    #[inline]
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// Its graph, to change. A graph keeps itself whole, and a zone is whole with any
    /// graph.
    #[inline]
    pub fn graph_mut(&mut self) -> &mut Graph {
        &mut self.graph
    }

    /// Whether a note on `key` struck at `velocity` plays this zone.
    pub fn matches(&self, key: u8, velocity: f32) -> bool {
        self.keys.contains(key) && self.velocities.contains(velocity)
    }

    pub fn set_name(&mut self, name: PartName) {
        self.name = name;
    }

    /// Has the zone answer to `keys`.
    pub fn set_keys(&mut self, keys: KeyRange) {
        self.keys = keys;
    }

    /// Has the zone answer to `velocities`.
    pub fn set_velocities(&mut self, velocities: VelocityRange) {
        self.velocities = velocities;
    }

    /// Puts the zone in a choke group, or in none.
    pub fn set_choke_group(&mut self, group: Option<ChokeGroup>) {
        self.choke_group = group;
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    pub fn set_solo(&mut self, solo: bool) {
        self.solo = solo;
    }

    pub fn set_voice(&mut self, voice: VoiceSettings) {
        self.voice = voice;
    }

    /// Moves the zone's root to `key`, no further than the top key, and the root of
    /// every sampler in it by as much, so that each sample still sounds at the pitch
    /// it did against the zone. This is what setting the Root parameter does.
    pub fn move_root(&mut self, key: u8) {
        let key = key.min(TOP_KEY);
        let by = i16::from(key) - i16::from(self.root_midi);
        self.root_midi = key;
        if by != 0 {
            self.graph.move_sampler_roots(by);
        }
    }

    /// The value of one of the zone's parameters.
    pub fn param(&self, param: ZoneParam) -> f32 {
        match param {
            ZoneParam::Gain => self.gain_db,
            ZoneParam::Pan => self.pan,
            ZoneParam::VoiceMode => self.voice.voice_mode.to_index() as f32,
            ZoneParam::Legato => f32::from(u8::from(self.voice.legato)),
            ZoneParam::Glide => self.voice.glide_ms(),
            ZoneParam::PitchTracking => self.voice.pitch_tracking.to_index() as f32,
            ZoneParam::PhaseReset => f32::from(u8::from(self.voice.phase_reset)),
            ZoneParam::RootMidi => f32::from(self.root_midi),
        }
    }

    /// Sets one of the zone's parameters to a value its specification accepts.
    pub fn set_param(&mut self, param: ZoneParam, value: f32) -> Result<(), Refusal> {
        param.spec().check(value)?;
        self.store(param, value);
        Ok(())
    }

    /// Moves one of the zone's parameters to a place along its dial, from `0.0` to
    /// `1.0`. Nothing is allocated.
    pub fn set_position(&mut self, param: ZoneParam, position: f32) {
        self.store(param, param.spec().denormalize(position));
    }

    /// Stores a value that the parameter's specification has accepted.
    pub(super) fn store(&mut self, param: ZoneParam, value: f32) {
        let index = value.round().max(0.0) as usize;
        match param {
            ZoneParam::Gain => self.gain_db = value,
            ZoneParam::Pan => self.pan = value,
            ZoneParam::VoiceMode => self.voice.voice_mode = VoiceMode::from_index(index),
            ZoneParam::Legato => self.voice.legato = value >= 0.5,
            ZoneParam::Glide => self.voice.store_glide_ms(value),
            ZoneParam::PitchTracking => {
                self.voice.pitch_tracking = PitchTracking::from_index(index);
            }
            ZoneParam::PhaseReset => self.voice.phase_reset = value >= 0.5,
            ZoneParam::RootMidi => self.move_root(value.round() as u8),
        }
    }
}
