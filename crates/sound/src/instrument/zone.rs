//! A zone: the notes it answers to, how it turns them into voices, how loud it is, and
//! the graph that sounds.

use super::graph::{self, Graph};
use super::modules::{ModuleKind, SamplerModule};
use super::range::{ChokeGroup, KeyRange, VelocityRange, TOP_KEY};
use super::voice::{Playing, VoiceSettings};
use super::{PartName, ZoneParam};
use cadence_id::ModuleId;
use cadence_notation::spec::{Refusal, Span};

/// One zone of an instrument.
///
/// It answers to a range of keys and a range of velocities, may choke with others,
/// has a root key its graph is tuned against, a gain and a pan, and a graph of modules
/// and cables that sounds. It is whole: its gain, pan and root are values their
/// parameters accept, and each of its parts keeps itself whole. Which zone it is, its
/// instrument knows; a zone does not hold its own identity.
///
/// Its root moves its samplers' roots with it, so it goes only where every one of them
/// can follow: wherever it is moved to and back, each sampler is where it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    name: PartName,
    keys: KeyRange,
    velocities: VelocityRange,
    choke_group: Option<ChokeGroup>,
    muted: bool,
    solo: bool,
    playing: Playing,
    graph: Graph,
}

impl Zone {
    /// A zone sounding `graph`: answering to every key and velocity, rooted at middle
    /// C, at unity and centred, choking with nothing.
    pub fn new(name: PartName, graph: Graph) -> Self {
        Self {
            name,
            keys: KeyRange::ALL,
            velocities: VelocityRange::ALL,
            choke_group: None,
            muted: false,
            solo: false,
            playing: Playing::default(),
            graph,
        }
    }

    /// A zone sounding `graph` and played as `playing` says, answering to every key
    /// and velocity and choking with nothing. Nothing in `graph` is moved to fit: its
    /// samplers keep the roots they have beside the zone's own.
    pub fn played(name: PartName, graph: Graph, playing: Playing) -> Self {
        Self {
            playing,
            ..Self::new(name, graph)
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

    /// The velocities it answers to.
    #[inline]
    pub const fn velocities(&self) -> VelocityRange {
        self.velocities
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

    /// How it plays a note: its level and pan, its root, and how it turns notes into
    /// voices. Everything a [`ZoneParam`] names.
    #[inline]
    pub const fn playing(&self) -> Playing {
        self.playing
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
        self.playing.set_voice(voice);
    }

    /// Moves the zone's root towards `key` and the root of every sampler in it by as
    /// much, so that each sample still sounds at the pitch it did against the zone. It
    /// stops where a sampler's root would pass the lowest or the top key. This is what
    /// moving the Root parameter's dial does.
    pub fn move_root(&mut self, key: u8) {
        self.store(ZoneParam::RootMidi, f32::from(key));
    }

    /// Moves the zone's root towards `key` as [`Self::move_root`] does, with the root
    /// of the sampler `leader` left where it is: the zone is following the sample that
    /// sampler holds, whose root is the sample's own and says nothing of how far the
    /// zone can go.
    pub(super) fn follow_root(&mut self, leader: ModuleId, key: u8) {
        self.shift_root(f32::from(key), Some(leader));
    }

    /// The keys its root may be moved to: as far as every sampler's root can follow.
    pub fn root_reach(&self) -> Span {
        self.reach(None)
    }

    /// [`Self::root_reach`] with the sampler `but` not asked to follow.
    fn reach(&self, but: Option<ModuleId>) -> Span {
        let root = self.playing.root_midi();
        let (low, high) = match self.graph.sampler_roots(but) {
            Some((lowest, highest)) => (
                root.saturating_sub(lowest),
                root.saturating_add(TOP_KEY - highest).min(TOP_KEY),
            ),
            None => (0, TOP_KEY),
        };
        Span::new(f32::from(low), f32::from(high))
    }

    /// The value of one of the zone's parameters.
    pub fn param(&self, param: ZoneParam) -> f32 {
        self.playing.param(param)
    }

    /// The value one of the zone's parameters holds for `value`, or why it holds none:
    /// the value its specification holds, where a root is one its samplers' roots can
    /// follow it to.
    pub fn check(&self, param: ZoneParam, value: f32) -> Result<f32, Refusal> {
        let held = param.spec().check(value)?;
        let reach = self.root_reach();
        if param == ZoneParam::RootMidi && !reach.contains(held) {
            return Err(Refusal::OutOfRange(reach));
        }
        Ok(held)
    }

    /// Sets one of the zone's parameters to the value it [holds](Self::check) for
    /// `value`.
    pub fn set_param(&mut self, param: ZoneParam, value: f32) -> Result<(), Refusal> {
        let held = self.check(param, value)?;
        self.store(param, held);
        Ok(())
    }

    /// Moves one of the zone's parameters to a place along its dial, from `0.0` to
    /// `1.0`. A root stops where its samplers' roots stop. Nothing is allocated.
    pub fn set_position(&mut self, param: ZoneParam, position: f32) {
        self.store(param, param.spec().denormalize(position));
    }

    /// Stores a value that the parameter's specification has accepted. A root that
    /// moves takes the samplers' roots with it, and goes no further than they can.
    pub(super) fn store(&mut self, param: ZoneParam, value: f32) {
        if param != ZoneParam::RootMidi {
            self.playing.store(param, value);
            return;
        }
        self.shift_root(value, None);
    }

    /// Moves the root towards `value` and every sampler's root other than `but` by as
    /// much, no further than those can follow.
    fn shift_root(&mut self, value: f32, but: Option<ModuleId>) {
        let root = self.playing.root_midi();
        let reached = self.reach(but).clamp(value);
        self.playing.store(ZoneParam::RootMidi, reached);
        let by = i16::from(self.playing.root_midi()) - i16::from(root);
        if by != 0 {
            self.graph.move_sampler_roots(by, but);
        }
    }
}
