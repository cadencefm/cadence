//! Assemble a render from the authored project and publish a completed WAV as one musical edit.
use crate::document::ZoneIdentity;
use crate::generation::Generation;
use crate::*;
use cadence_core::assets::ensure_sample_bank_ready;
use cadence_core::domain::{NoteGate, Velocity};
use cadence_core::material;
use cadence_core::material::{ContextMode, Launchable, Node, NodeBody, NodeType, VoiceSlots};
use cadence_core::music::{note_name, EndRule, NoteEvent};
use cadence_core::params::{parse_midi_note, ParamRef};
use cadence_core::rack::{ModuleKind, RackPatch, RackZone, MAX_ZONES};
use cadence_core::sampler::SampleLoopMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BounceScope {
    Lane(Id),
    Node(Id),
    Range {
        /// 1-based inclusive start bar.
        start_bar: usize,
        /// 1-based inclusive end bar.
        end_bar: usize,
    },
}

/// Destination for a resampled WAV bounce.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BounceTarget {
    /// Create a brand-new Sampler Sound Rack (plus optional trigger Lane).
    #[default]
    NewSampler,
    /// The zone ID is local to this Sound Rack and survives changes in display order.
    ReplaceZone {
        rack: Id,
        zone_id: u16,
        zone_name: Option<String>,
    },
    NewZone {
        rack: Id,
        midi: u8,
        zone_name: Option<String>,
    },
}

/// Capture the lifetime of the requested destination, never its current row.
/// No public caller can substitute another target on a prepared request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SampleDestination {
    target: BounceTarget,
    owner: DestinationOwner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DestinationOwner {
    Project(Generation),
    Rack(Generation),
    Zone(ZoneIdentity),
}

impl SampleDestination {
    pub(crate) fn bind(target: BounceTarget, doc: &Document) -> Result<Self> {
        let owner = target.owner(doc)?;
        Ok(Self { target, owner })
    }

    pub(crate) fn target(&self) -> &BounceTarget {
        &self.target
    }

    fn check(&self, doc: &Document) -> Result<()> {
        ensure!(
            self.target.owner(doc)? == self.owner,
            "Target zone, rack or project was replaced"
        );
        Ok(())
    }
}

/// A zone index is valid only for the synchronous operation that resolved it.
enum ZoneSlot {
    Existing(usize),
    Append(u8),
}

struct ZoneLanding<'a> {
    rack: Id,
    slot: ZoneSlot,
    name: Option<&'a str>,
}

impl BounceTarget {
    fn owner(&self, doc: &Document) -> Result<DestinationOwner> {
        Ok(match *self {
            Self::NewSampler => DestinationOwner::Project(doc.generation()),
            Self::NewZone { rack, .. } => {
                // Check capacity before the host renders or the library registers a file.
                doc.zone_ids(rack)?.allocate()?;
                DestinationOwner::Rack(
                    doc.rack_generation(rack)
                        .context("Target Sound Rack missing")?,
                )
            }
            Self::ReplaceZone { rack, zone_id, .. } => DestinationOwner::Zone(
                doc.zone_identity(rack, zone_id)
                    .with_context(|| format!("Target zone #{zone_id} missing on rack #{rack}"))?,
            ),
        })
    }

    fn resolve(&self, project: &Project) -> Result<Option<ZoneLanding<'_>>> {
        let patch = |rack| {
            project
                .voice_patch(rack)
                .context("Target Sound Rack missing")
        };
        if let Self::ReplaceZone { zone_name, .. } | Self::NewZone { zone_name, .. } = self {
            if let Some(name) = zone_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                RackZone::validate_name(name)?;
            }
        }
        Ok(match self {
            Self::NewSampler => {
                let limit = cadence_core::mixer::MAX_VOICE_RACKS;
                ensure!(
                    project.voice_racks().count() < limit,
                    "Project already has the maximum {limit} Voice Racks"
                );
                None
            }
            Self::ReplaceZone {
                rack,
                zone_id,
                zone_name,
            } => {
                let index = patch(*rack)?
                    .zone_index(*zone_id)
                    .with_context(|| format!("Target zone #{zone_id} missing on rack #{rack}"))?;
                Some(ZoneLanding {
                    rack: *rack,
                    slot: ZoneSlot::Existing(index),
                    name: zone_name.as_deref(),
                })
            }
            Self::NewZone {
                rack,
                midi,
                zone_name,
            } => {
                RackZone::validate_midi_bounds(*midi, *midi, None)?;
                ensure!(
                    patch(*rack)?.zones.len() < MAX_ZONES,
                    "Rack #{rack} already has the maximum {MAX_ZONES} zones"
                );
                Some(ZoneLanding {
                    rack: *rack,
                    slot: ZoneSlot::Append(*midi),
                    name: zone_name.as_deref(),
                })
            }
        })
    }

    pub(crate) fn validate(&self, project: &Project) -> Result<()> {
        self.resolve(project).map(drop)
    }
}

/// A sample key can be rebound while a request is queued. Retain the exact
/// decoded buffers that passed readiness checks with this score.
#[derive(Debug)]
struct BounceAudio {
    score: ScoreWindow,
    samples: SampleBank,
}

/// Immutable source, output and landing intent for a single bounce.
#[derive(Clone, Debug)]
pub struct BounceRequest {
    scope: BounceScope,
    destination: SampleDestination,
    audio: Arc<BounceAudio>,
    start_step: u64,
    steps: u64,
    sample_rate: u32,
    relative_path: String,
    output_path: PathBuf,
    rack_name: String,
    create_lane: bool,
}

impl BounceRequest {
    /// Check the output location immediately before rendering. The musical
    /// target is checked separately at landing so an expired target leaves a WAV.
    pub fn render_inputs(&self, app: &App) -> Result<(&ScoreWindow, SampleBank)> {
        app.durable_document()
            .check_generated_output(&self.output_path)?;
        Ok((&self.audio.score, self.audio.samples.clone()))
    }

    pub(super) fn message(&self) -> String {
        format!("Bouncing {} → {}…", self.rack_name, self.relative_path)
    }

    pub fn scope(&self) -> BounceScope {
        self.scope
    }

    pub fn target(&self) -> &BounceTarget {
        self.destination.target()
    }

    pub fn start_step(&self) -> u64 {
        self.start_step
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn relative_path(&self) -> &str {
        &self.relative_path
    }

    pub fn output_path(&self) -> &Path {
        &self.output_path
    }

    pub fn create_lane(&self) -> bool {
        self.create_lane
    }
}

/// Pure specification for landing a newly written stereo WAV (from bounce or live
/// audio recording) into a `Sampler` Rack, optional trigger `Node`/`Lane`, optional arranged
/// `Placement`, or target `RackZone` via ONE atomic `Document::commit`.
#[derive(Clone, Debug)]
pub(crate) struct SampleLandingSpec {
    pub destination: SampleDestination,
    pub relative_path: String,
    pub output_path: PathBuf,
    pub rack_name: String,
    pub steps: u64,
    pub create_lane: bool,
    /// When `Some(start_step)`, places the created trigger `Node` on the new lane at
    /// `start_step` with `length_steps = steps`, expanding `project.bars.get()` if needed.
    pub place_in_arrange_at: Option<u32>,
    pub status_summary: String,
}

pub(crate) fn parse_bar_range(args: &[String]) -> Result<(usize, usize, usize)> {
    ensure!(!args.is_empty(), "Bar range expects START..END (e.g. 1..2)");
    let token = args[0].trim();
    if let Some((a, b)) = token
        .split_once("..=")
        .or_else(|| token.split_once(".."))
        .or_else(|| token.split_once('-'))
    {
        let start_bar = a
            .trim()
            .parse::<usize>()
            .context("Start bar must be a positive integer")?;
        let end_bar = b
            .trim()
            .parse::<usize>()
            .context("End bar must be a positive integer")?;
        return Ok((start_bar, end_bar, 1));
    }
    let start_bar = token
        .parse::<usize>()
        .context("Bar range expects START..END (e.g. 1..2)")?;
    if let Some(second) = args.get(1).and_then(|s| s.parse::<usize>().ok()) {
        Ok((start_bar, second, 2))
    } else {
        Ok((start_bar, start_bar, 1))
    }
}

pub(crate) fn parse_zone_midi_token(token: &str) -> Option<u8> {
    parse_midi_note(token).ok()
}

fn configure_recorded_zone(zone: &mut RackZone, module: u16) {
    const ATTACK_MS: f32 = 0.5;
    if let Some(ModuleKind::Sampler(sampler)) = zone.module_mut(module).map(|m| &mut m.kind) {
        sampler.one_shot = true;
    }
    if let Some(env) = zone.modules.iter_mut().find_map(|m| match &mut m.kind {
        ModuleKind::Env(env) => Some(env),
        _ => None,
    }) {
        env.attack_ms = ATTACK_MS;
    }
}

impl Playback {
    /// Inclusive, one-based bar range intersected by the playing loop.
    pub(in crate::controller) fn loop_bars(&self) -> Option<(usize, usize)> {
        let (start, end) = self.playing_loop().filter(|(s, e)| e > s)?;
        let project = self.document().project();
        let map = project.bar_map();
        let first = map.bar_at_step(start.into()).bar + 1;
        let last = map
            .bars_covering(end.into())
            .max(first)
            .min(project.bars.get());
        (first <= last).then_some((first, last))
    }
}

impl workspace::Workspace {
    /// Default bounce/record destination for the current focus: active Sample deck zone when
    /// focused on `DeckKind::Sample`, active Rack zone when focused on a multi-zone Rack or
    /// the Rack `Zones` tab, otherwise a brand-new Sampler Rack.
    pub(crate) fn default_bounce_target(&self, project: &Project) -> Option<BounceTarget> {
        if self.sample_deck_focused() {
            if let Some((rack, zone_id, _)) = self.sample_target_at(project, None) {
                return Some(BounceTarget::ReplaceZone {
                    rack,
                    zone_id,
                    zone_name: None,
                });
            }
        }
        if self.focus() != Focus::Inspector {
            return None;
        }
        let Detail::Rack(RackRef::Rack(rack_id)) = self.detail() else {
            return None;
        };
        let patch = project.voice_patch(rack_id)?;
        if patch.zones.len() > 1 || self.rack_ui_for_rack(rack_id).tab == RackTab::Zones {
            Some(BounceTarget::ReplaceZone {
                rack: rack_id,
                zone_id: patch.zones.get(self.active_zone_index(rack_id, patch))?.id,
                zone_name: None,
            })
        } else {
            None
        }
    }

    fn focused_lane_id(&self, project: &Project) -> Option<Id> {
        self.selection()
            .lane()
            .filter(|id| project.lane(*id).is_some())
    }

    pub(crate) fn default_bounce_scope(&self, playback: &Playback) -> Result<BounceScope> {
        let project = playback.document().project();
        if let Some((start_bar, end_bar)) = playback.loop_bars() {
            return Ok(BounceScope::Range { start_bar, end_bar });
        }
        let bar_map = project.bar_map();
        if self.focus() == Focus::Inspector {
            if let Some(lane_id) = self.focused_lane_id(project) {
                return Ok(BounceScope::Lane(lane_id));
            }
        }
        match self.workspace() {
            Workspace::Pattern => {
                if let Some(node_id) = self.selection().node() {
                    if project
                        .node_type(node_id)
                        .is_ok_and(|t| t == NodeType::Notes)
                    {
                        return Ok(BounceScope::Node(node_id));
                    }
                }
            }
            Workspace::Arrange => {
                if let Some(lane_id) = self.focused_lane_id(project) {
                    return Ok(BounceScope::Lane(lane_id));
                }
                let bar = (bar_map.bar_at_step(u64::from(self.arrange().step)).bar + 1)
                    .clamp(1, project.bars.get());
                return Ok(BounceScope::Range {
                    start_bar: bar,
                    end_bar: bar,
                });
            }
            Workspace::Mixer => {}
        }
        if let Some(lane_id) = self.focused_lane_id(project) {
            return Ok(BounceScope::Lane(lane_id));
        }
        if let Some(node_id) = self.selection().node() {
            if project
                .node_type(node_id)
                .is_ok_and(|t| t == NodeType::Notes)
            {
                return Ok(BounceScope::Node(node_id));
            }
        }
        Ok(BounceScope::Range {
            start_bar: 1,
            end_bar: project.bars.get(),
        })
    }

    fn lane_for_node(&self, project: &Project, node_id: Id) -> Option<Id> {
        if let Some(sel) = self.selection().lane() {
            if project
                .lanes
                .iter()
                .any(|l| l.id == sel && project.lane_nodes(l).any(|n| n == node_id))
            {
                return Some(sel);
            }
        }
        project
            .lanes
            .iter()
            .find(|l| project.lane_nodes(l).any(|n| n == node_id))
            .map(|l| l.id)
            .or(self.selection().lane())
    }
}

impl Document {
    /// Collect every existing top-level entity name in `project` so newly bounced/recorded
    /// racks, nodes, and lanes get collision-free names via `crate::unique_name_in`.
    pub(crate) fn existing_entity_names(&self) -> Vec<&str> {
        let project = self.authored_project();
        project
            .racks
            .iter()
            .map(|r| r.name.as_str())
            .chain(project.nodes.iter().filter_map(|n| n.name_str()))
            .chain(project.lanes.iter().map(|l| l.name.as_str()))
            .collect()
    }

    pub(crate) fn sample_destination_names(
        &self,
        target: &BounceTarget,
        requested: &str,
    ) -> Result<(String, String)> {
        let Some(zone) = target.resolve(self.authored_project())? else {
            let unique = crate::unique_name_in(requested, self.existing_entity_names());
            return Ok((unique.clone(), unique));
        };
        let rack = self
            .authored_project()
            .voice_rack(zone.rack)
            .context("Target Sound Rack missing")?;
        let label = match zone.slot {
            ZoneSlot::Existing(index) => rack
                .voice_patch()
                .and_then(|p| p.zones.get(index))
                .context("Target zone missing")?
                .name
                .clone(),
            ZoneSlot::Append(midi) => zone.name.map_or_else(|| note_name(midi), str::to_owned),
        };
        Ok((
            format!("{} [{label}]", rack.name),
            format!("{}-{label}-{requested}", rack.name),
        ))
    }
}
pub(super) struct BouncePlan {
    pub(super) scope: Option<BounceScope>,
    pub(super) name: Option<String>,
    pub(super) create_lane: bool,
    pub(super) target: Option<BounceTarget>,
}

impl DurableDocument<'_> {
    pub(super) fn prepare_bounce(
        &self,
        plan: BouncePlan,
        playback: &Playback,
        workspace: &workspace::Workspace,
        sample_rate: u32,
    ) -> Result<BounceRequest> {
        let BouncePlan {
            scope,
            name,
            create_lane,
            target,
        } = plan;
        let project = self.project();
        let target = target.unwrap_or_default();
        let scope = match scope {
            Some(s) => s,
            None => workspace.default_bounce_scope(playback)?,
        };
        let (score, start_step, steps, default_name) = match scope {
            BounceScope::Lane(lane_id) => {
                let lane = project.lane(lane_id).context("Lane missing")?;
                let sheets = project.sheets();
                let plays: Vec<_> = sheets
                    .lane(lane_id)
                    .iter()
                    .filter(|p| p.as_play().is_some())
                    .collect();
                let mut isolated = project.clone();
                isolated.ducks.retain(|d| d.source_lane == lane_id);
                isolated.modulations.retain(
                    |m| !matches!(m.target, ParamRef::Lane { lane: l, .. } if l != lane_id),
                );
                for sec in &mut isolated.sections {
                    sec.items.retain(|item| item.lane() == lane_id);
                    sec.values.retain(|(addr, _)| {
                        !matches!(addr, ParamRef::Lane { lane: l, .. } if *l != lane_id)
                    });
                }
                for inst in &mut isolated.instances {
                    inst.overrides.retain(|item| item.lane() == lane_id);
                    inst.values.retain(|(addr, _)| {
                        !matches!(addr, ParamRef::Lane { lane: l, .. } if *l != lane_id)
                    });
                }
                if !plays.is_empty() {
                    let from = plays.iter().map(|p| p.from).min().unwrap_or(0);
                    let until = plays
                        .iter()
                        .map(|p| p.until)
                        .max()
                        .unwrap_or(from + 16)
                        .max(from + 1);
                    let steps = u64::from(until - from).min(material::MAX_LITERAL_STEPS as u64);
                    isolated.end = EndRule::Stop;
                    isolated.lanes = vec![lane.clone()];
                    let score = isolated.compile_with_grooves(
                        &LiveFlags::default(),
                        &[],
                        self.document().filter_grooves_bank(),
                    )?;
                    (
                        score,
                        u64::from(from),
                        steps,
                        format!("{} Bounce", lane.name),
                    )
                } else if let Some(entry) = lane.launch.first() {
                    let period = project
                        .node_period(entry.node)?
                        .clamp(1, material::MAX_LITERAL_STEPS as u64)
                        as u32;
                    let next_id = self.document().transaction_ids().allocate()?;
                    let spb = isolated.time_signature.steps_per_bar();
                    isolated.bars = (period as usize).div_ceil(spb).max(1).try_into()?;
                    isolated.end = EndRule::Stop;
                    isolated.sections.clear();
                    isolated.instances.clear();
                    isolated
                        .modulations
                        .retain(|m| !matches!(m.target, ParamRef::Section { .. }));
                    isolated.lanes = vec![Lane {
                        id: lane.id,
                        name: lane.name.clone(),
                        rack: lane.rack,
                        voice: lane.voice,
                        launch: Vec::new(),
                        placements: vec![Placement {
                            id: next_id,
                            node: entry.node,
                            start_step: 0,
                            length_steps: period,
                            phase: PhaseMode::Restart,
                            offset_steps: 0,
                            context: ContextMode::Follow,
                            voice: VoiceSlots::default(),
                            exceptions: Vec::new(),
                        }],
                    }];
                    let score = isolated.compile_with_grooves(
                        &LiveFlags::default(),
                        &[],
                        self.document().filter_grooves_bank(),
                    )?;
                    (
                        score,
                        0u64,
                        u64::from(period),
                        format!("{} Bounce", lane.name),
                    )
                } else {
                    bail!(
                        "Lane '{}' has no placements or launch slots to bounce",
                        lane.name
                    );
                }
            }
            BounceScope::Node(node_id) => {
                let node = project.node(node_id).context("Node missing")?;
                ensure!(
                    project.node_type(node_id)? == NodeType::Notes,
                    "Node '{}' does not produce notes to bounce",
                    node.display_name()
                );
                let period = project
                    .node_period(node_id)?
                    .clamp(1, material::MAX_LITERAL_STEPS as u64)
                    as u32;
                let mut isolated = project.clone();
                let mut ids = self.document().transaction_ids();
                let matching_lane = workspace
                    .lane_for_node(project, node_id)
                    .and_then(|id| project.lane(id))
                    .filter(|l| project.lane_nodes(l).any(|n| n == node_id));
                let (rack_id, voice) = if let Some(lane) = matching_lane {
                    (lane.rack, lane.voice)
                } else {
                    let rack_id = workspace
                        .active_voice_rack(project)
                        .filter(|id| project.voice_rack(*id).is_some())
                        .or_else(|| project.voice_racks().next().map(|r| r.id));
                    let rack_id = if let Some(id) = rack_id {
                        id
                    } else {
                        let synth_id = ids.allocate()?;
                        isolated.racks.push(Rack::voice(
                            synth_id,
                            "Bounce Preview",
                            playback.preview_patch(),
                        ));
                        synth_id
                    };
                    (rack_id, VoiceSlots::default())
                };
                let lane_id = ids.allocate()?;
                let placement_id = ids.allocate()?;
                let spb = isolated.time_signature.steps_per_bar();
                isolated.bars = (period as usize).div_ceil(spb).max(1).try_into()?;
                isolated.end = EndRule::Stop;
                isolated.sections.clear();
                isolated.instances.clear();
                isolated.ducks.clear();
                isolated.modulations.retain(|m| {
                    !matches!(m.target, ParamRef::Lane { .. } | ParamRef::Section { .. })
                });
                isolated.lanes = vec![Lane {
                    id: lane_id,
                    name: "Bounce".into(),
                    rack: rack_id,
                    voice,
                    launch: Vec::new(),
                    placements: vec![Placement {
                        id: placement_id,
                        node: node_id,
                        start_step: 0,
                        length_steps: period,
                        phase: PhaseMode::Restart,
                        offset_steps: 0,
                        context: ContextMode::Follow,
                        voice: VoiceSlots::default(),
                        exceptions: Vec::new(),
                    }],
                }];
                let score = isolated.compile_with_grooves(
                    &LiveFlags::default(),
                    &[],
                    self.document().filter_grooves_bank(),
                )?;
                (
                    score,
                    0u64,
                    u64::from(period),
                    format!("{} Bounce", node.display_name()),
                )
            }
            BounceScope::Range { start_bar, end_bar } => {
                ensure!(
                    start_bar >= 1 && start_bar <= end_bar,
                    "Bounce bar range must satisfy 1 <= start <= end"
                );
                ensure!(
                    end_bar <= project.bars.get(),
                    "Bounce bar range {start_bar}..{end_bar} exceeds project length ({} bars)",
                    project.bars.get()
                );
                let bar_map = project.bar_map();
                let start_step = bar_map.bar_start(start_bar - 1);
                let steps = bar_map.bar_start(end_bar).saturating_sub(start_step).max(1);
                let default_name = if start_bar == end_bar {
                    format!("Bar {start_bar} Bounce")
                } else {
                    format!("Bars {start_bar}-{end_bar} Bounce")
                };
                (self.score().clone(), start_step, steps, default_name)
            }
        };

        let samples = self.sample_bank();
        ensure_sample_bank_ready(&score, &samples)?;

        let requested_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or(default_name);
        let (rack_name, file_slug_base) = self
            .document()
            .sample_destination_names(&target, &requested_name)?;
        let (relative_path, output_path) =
            self.unique_sample_paths("samples", &file_slug_base, "bounce")?;

        Ok(BounceRequest {
            scope,
            destination: SampleDestination::bind(target, self.document())?,
            audio: Arc::new(BounceAudio { score, samples }),
            start_step,
            steps,
            sample_rate,
            relative_path,
            output_path,
            rack_name,
            create_lane,
        })
    }
}

impl BounceRequest {
    pub(super) fn landing(&self, duration_sec: f64) -> SampleLandingSpec {
        let status_summary = match self.target() {
            BounceTarget::ReplaceZone { .. } | BounceTarget::NewZone { .. } => format!(
                "Bounced → {} ({}, {duration_sec:.2}s)",
                self.rack_name, self.relative_path
            ),
            BounceTarget::NewSampler => format!(
                "Bounced {} → {} ({duration_sec:.2}s)",
                self.rack_name, self.relative_path
            ),
        };
        SampleLandingSpec {
            destination: self.destination.clone(),
            relative_path: self.relative_path.clone(),
            output_path: self.output_path.clone(),
            rack_name: self.rack_name.clone(),
            steps: self.steps,
            create_lane: self.create_lane,
            place_in_arrange_at: None,
            status_summary,
        }
    }
}

impl DurableDocument<'_> {
    pub(super) fn plan_landing(&self, spec: SampleLandingSpec) -> Result<document::SongEdit> {
        spec.destination.check(self.document())?;
        ensure!(
            self.document().asset_base().join(&spec.relative_path) == spec.output_path,
            "Project directory changed. WAV saved at {}",
            spec.output_path.display()
        );
        let landing = spec
            .destination
            .target()
            .resolve(self.document().project())?;
        let generated = self.prepare_generated_wav(&spec.output_path, &spec.relative_path)?;
        let sample = generated.decoded();
        let frames = sample.frames;

        if let Some(ZoneLanding {
            rack: rack_id,
            slot,
            name: zone_name,
        }) = landing
        {
            let r = self
                .document()
                .project()
                .voice_rack(rack_id)
                .context("Target Sound Rack missing")?;
            let mut voice = r
                .voice_patch()
                .context("Target Sound Rack missing voice")?
                .clone();
            let (z_idx, mod_id) = match slot {
                ZoneSlot::Existing(idx) => {
                    let mid =
                        AssetCatalogs::ensure_zone_sampler_module(&mut voice.zones[idx], None)?;
                    let fallback = voice.zones[idx].root_midi;
                    voice.zones[idx].apply_sample_metadata(
                        Some(mid),
                        spec.relative_path.clone(),
                        &sample.meta,
                        sample.frames,
                        fallback,
                    );
                    if let Some(custom) = zone_name.filter(|s| !s.trim().is_empty()) {
                        voice.zones[idx].set_name(custom)?;
                    }
                    (idx, mid)
                }
                ZoneSlot::Append(note) => {
                    let zname = zone_name
                        .map_or_else(|| format!("Take {}", note_name(note)), str::to_owned);
                    let zid = self.document().zone_ids(rack_id)?.allocate()?;
                    let mut zone = RackZone::from_sample_metadata(
                        zid,
                        zname,
                        spec.relative_path.clone(),
                        &sample.meta,
                        sample.frames,
                        note,
                    );
                    zone.low_midi = note;
                    zone.high_midi = note;
                    zone.root_midi = note;
                    let mid = AssetCatalogs::ensure_zone_sampler_module(&mut zone, None)?;
                    voice.zones.push(zone);
                    (voice.zones.len() - 1, mid)
                }
            };
            let zone = &mut voice.zones[z_idx];
            configure_recorded_zone(zone, mod_id);
            let z_id = zone.id;
            let focus = workspace::SampleFocus {
                key: module_sample_key(rack_id, z_id, mod_id),
                frames,
                trigger: None,
            };
            return Ok(document::SongEdit::new(
                vec![Edit::UpdateRackVoice { id: rack_id, voice }],
                spec.status_summary,
            )
            .generated(generated)
            .focus(workspace::EditFocus::Sample(focus)));
        }

        let mut voice = RackPatch::default_sampler();
        let (z_id, mod_id) = {
            let zone = voice
                .zones
                .first_mut()
                .context("Sampler rack has no zone")?;
            zone.root_midi = 60;
            let mid = AssetCatalogs::ensure_zone_sampler_module(zone, None)?;
            if let Some(m) = zone.module_mut(mid) {
                if let ModuleKind::Sampler(s) = &mut m.kind {
                    s.path = Some(spec.relative_path.clone());
                    s.sample_start = 0;
                    s.sample_end = sample.frames;
                    s.loop_mode = SampleLoopMode::Off;
                    s.loop_start = 0;
                    s.loop_end = sample.frames;
                }
            }
            configure_recorded_zone(zone, mid);
            (zone.id, mid)
        };

        let want_lane = spec.create_lane || spec.place_in_arrange_at.is_some();
        ensure!(
            !want_lane || self.project().lanes.len() < material::MAX_LANES,
            "No free lane for the generated sample"
        );
        let want_placement = want_lane && spec.place_in_arrange_at.is_some();
        let mut ids = self.document().transaction_ids();
        let rack_id = ids.allocate()?;

        let mut edits = Vec::new();
        let length_steps = (spec.steps.max(1)).min(material::MAX_LITERAL_STEPS as u64) as u32;
        if let Some(start_step) = spec.place_in_arrange_at.filter(|_| want_placement) {
            let needed_bars = self
                .document()
                .project()
                .bar_map()
                .bars_covering(u64::from(start_step) + u64::from(length_steps))
                .min(material::MAX_BARS);
            if needed_bars > self.document().project().bars.get() {
                edits.push(Edit::SetBars { bars: needed_bars });
            }
        }

        edits.push(Edit::CreateRack {
            rack: Rack::voice(rack_id, spec.rack_name.clone(), voice),
        });

        let trigger = if want_lane {
            let node_id = ids.allocate()?;
            let lane_id = ids.allocate()?;
            let placement_id = want_placement.then(|| ids.allocate()).transpose()?;
            // The bounce plays back at its recorded pitch whatever the key becomes.
            let mut trig = NoteEvent::midi(0, 60);
            trig.velocity = Velocity::MAX;
            trig.gate = NoteGate::clamped((length_steps as f32).max(1.0));
            edits.push(Edit::PutNode {
                node: Node::named(
                    node_id,
                    format!("{} Trig", spec.rack_name),
                    NodeBody::Notes {
                        length_steps,
                        events: vec![trig],
                    },
                ),
            });
            let launch_entry = Launchable {
                node: node_id,
                phase: PhaseMode::Restart,
                offset_steps: 0,
            };
            let placement =
                spec.place_in_arrange_at
                    .zip(placement_id)
                    .map(|(start_step, placement_id)| Placement {
                        id: placement_id,
                        node: node_id,
                        start_step: start_step as i32,
                        length_steps,
                        phase: PhaseMode::Restart,
                        offset_steps: 0,
                        context: ContextMode::Follow,
                        voice: VoiceSlots::default(),
                        exceptions: Vec::new(),
                    });
            edits.push(Edit::PutLane {
                lane: Lane {
                    id: lane_id,
                    name: spec.rack_name.clone(),
                    rack: rack_id,
                    voice: VoiceSlots::default(),
                    launch: vec![launch_entry],
                    placements: placement.into_iter().collect(),
                },
            });
            Some(workspace::SampleTrigger {
                node: node_id,
                lane: lane_id,
                placement: placement_id,
            })
        } else {
            None
        };
        let focus = workspace::SampleFocus {
            key: module_sample_key(rack_id, z_id, mod_id),
            frames,
            trigger,
        };
        Ok(document::SongEdit::new(edits, spec.status_summary)
            .generated(generated)
            .focus(workspace::EditFocus::Sample(focus)))
    }
}

#[cfg(test)]
mod tests;
