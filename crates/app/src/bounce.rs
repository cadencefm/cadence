//! Pure resampling / bounce-to-sampler orchestration (`tb` / `BounceRequest`).
//!
//! `cadence-app` stays strictly pure (no `cadence-engine` dependency): `prepare_bounce`
//! compiles the isolated or range `ScoreWindow` into a `BounceRequest` on `Outcome`,
//! the host renders WAV audio via `cadence_engine::audio::render::render_bounce_wav`,
//! and `App::complete_bounce` ingests the rendered file as a playable `Sampler`.
use super::*;
use crate::document::ZoneIdentity;
use crate::generation::Generation;
use cadence_core::assets::ensure_sample_bank_ready;
use cadence_core::domain::{NoteGate, Velocity};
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
        app.check_generated_output(&self.output_path)?;
        Ok((&self.audio.score, self.audio.samples.clone()))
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

impl App {
    /// Default bounce/record destination for the current focus: active Sample deck zone when
    /// focused on `DeckKind::Sample`, active Rack zone when focused on a multi-zone Rack or
    /// the Rack `Zones` tab, otherwise a brand-new Sampler Rack.
    pub(crate) fn default_bounce_target(&self) -> Option<BounceTarget> {
        if self.sample_deck_focused() {
            if let Some((rack, zone_id, _)) = self.focused_sample_target() {
                return Some(BounceTarget::ReplaceZone {
                    rack,
                    zone_id,
                    zone_name: None,
                });
            }
        }
        if !self.deck_focused() {
            return None;
        }
        let Detail::Rack(RackRef::Rack(rack_id)) = self.detail() else {
            return None;
        };
        let patch = self.voice_patch(rack_id)?;
        if patch.zones.len() > 1 || self.rack_ui_for(rack_id).tab == RackTab::Zones {
            Some(BounceTarget::ReplaceZone {
                rack: rack_id,
                zone_id: patch.zones.get(self.active_zone_index(rack_id, patch))?.id,
                zone_name: None,
            })
        } else {
            None
        }
    }

    /// Open the pre-filled `WorkflowKind::Bounce` dialog (`tb`). Pressing `Enter` immediately
    /// commits with the smart defaults (`tb → Enter` = 2 keys).
    pub(crate) fn open_bounce_dialog(&mut self) -> Result<Outcome> {
        let scope = self.default_bounce_scope()?;
        let target = self.default_bounce_target().unwrap_or_default();
        self.clear_entry_state();
        let origin = Some(self.navigation());
        let ctx = self.workflow_context();
        let draft =
            drafts::WorkflowDraft::bounce(self.project(), ctx, scope, target, self.presets());
        self.open_workflow_draft(draft, origin);
        Ok(self.release_held())
    }

    /// Intelligently bounce the currently focused Lane, Node, or Arrangement loop/bar range.
    /// When a multi-zone Rack or the Rack Zones tab has focus, targets its active zone directly.
    pub fn bounce_selection(&mut self) -> Result<Outcome> {
        let res = self.on_authored_song(|app| {
            app.build_bounce(None, None, false, app.default_bounce_target())
        });
        self.sync_viewports();
        res
    }

    fn focused_lane_id(&self) -> Option<Id> {
        self.selected_lane().filter(|id| self.lane(*id).is_some())
    }

    pub(crate) fn default_bounce_scope(&self) -> Result<BounceScope> {
        let project = self.project();
        // Always honor an active Arrange loop range before focused deck/lane context so
        // bouncing from `gi → Zones` (or any other deck) respects the user's loop selection.
        let bar_map = project.bar_map();
        if let Some((start_step, end_step)) = self.playing_loop() {
            if end_step > start_step {
                let start_bar = bar_map.bar_at_step(u64::from(start_step)).bar + 1;
                let end_bar = bar_map
                    .bars_covering(u64::from(end_step))
                    .max(start_bar)
                    .min(project.bars.get());
                return Ok(BounceScope::Range { start_bar, end_bar });
            }
        }
        if self.deck_focused() {
            if let Some(lane_id) = self.focused_lane_id() {
                return Ok(BounceScope::Lane(lane_id));
            }
        }
        match self.workspace() {
            Workspace::Pattern => {
                if let Some(node_id) = self.selected_node() {
                    if project
                        .node_type(node_id)
                        .is_ok_and(|t| t == NodeType::Notes)
                    {
                        return Ok(BounceScope::Node(node_id));
                    }
                }
            }
            Workspace::Arrange => {
                if let Some(lane_id) = self.focused_lane_id() {
                    return Ok(BounceScope::Lane(lane_id));
                }
                let bar = (bar_map.bar_at_step(u64::from(self.arrange_ui().step)).bar + 1)
                    .clamp(1, project.bars.get());
                return Ok(BounceScope::Range {
                    start_bar: bar,
                    end_bar: bar,
                });
            }
            Workspace::Mixer => {}
        }
        if let Some(lane_id) = self.focused_lane_id() {
            return Ok(BounceScope::Lane(lane_id));
        }
        if let Some(node_id) = self.selected_node() {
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

    fn lane_for_node(&self, node_id: Id) -> Option<Id> {
        let project = self.project();
        if let Some(sel) = self.selected_lane() {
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
            .or(self.selected_lane())
    }

    /// Collect every existing top-level entity name in `project` so newly bounced/recorded
    /// racks, nodes, and lanes get collision-free names via `crate::unique_name_in`.
    pub(crate) fn existing_entity_names(&self) -> Vec<&str> {
        let project = self.project();
        project
            .racks
            .iter()
            .map(|r| r.name.as_str())
            .chain(project.nodes.iter().filter_map(|n| n.name_str()))
            .chain(project.lanes.iter().map(|l| l.name.as_str()))
            .collect()
    }

    pub(crate) fn unique_sample_paths(
        &self,
        subdir: &str,
        rack_name: &str,
        fallback_slug: &str,
    ) -> Result<(String, PathBuf)> {
        let slug = crate::slugify(rack_name, fallback_slug, Some(48));
        let base = self.document().asset_base();
        let project = self.project();
        for suffix in 0usize..10_000 {
            let rel = if suffix == 0 {
                format!("{subdir}/{slug}.wav")
            } else {
                format!("{subdir}/{slug}-{}.wav", suffix + 1)
            };
            let abs = base.join(&rel);
            if !self.host_io().exists(&abs) && !project.references_sample(&rel) {
                self.check_generated_output(&abs)?;
                return Ok((rel, abs));
            }
        }
        bail!("No unused WAV filename for {slug} in {subdir}")
    }

    pub(crate) fn sample_destination_names(
        &self,
        target: &BounceTarget,
        requested: &str,
    ) -> Result<(String, String)> {
        let Some(zone) = target.resolve(self.project())? else {
            let unique = crate::unique_name_in(requested, self.existing_entity_names());
            return Ok((unique.clone(), unique));
        };
        let rack = self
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

    /// Build a pure `BounceRequest` on `Outcome` without touching audio rendering crates.
    pub(super) fn prepare_bounce(
        &mut self,
        scope: Option<BounceScope>,
        name: Option<String>,
        create_lane: bool,
        target: Option<BounceTarget>,
    ) -> Result<Outcome> {
        self.on_authored_song(|app| app.build_bounce(scope, name, create_lane, target))
    }

    fn build_bounce(
        &mut self,
        scope: Option<BounceScope>,
        name: Option<String>,
        create_lane: bool,
        target: Option<BounceTarget>,
    ) -> Result<Outcome> {
        let project = self.project();
        let target = target.unwrap_or_default();
        let scope = match scope {
            Some(s) => s,
            None => self.default_bounce_scope()?,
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
                        self.filter_grooves().compiled_bank(),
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
                        self.filter_grooves().compiled_bank(),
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
                let matching_lane = self
                    .lane_for_node(node_id)
                    .and_then(|id| project.lane(id))
                    .filter(|l| project.lane_nodes(l).any(|n| n == node_id));
                let (rack_id, voice) = if let Some(lane) = matching_lane {
                    (lane.rack, lane.voice)
                } else {
                    let rack_id = self
                        .active_voice_rack_id()
                        .filter(|id| project.voice_rack(*id).is_some())
                        .or_else(|| project.voice_racks().next().map(|r| r.id));
                    let rack_id = if let Some(id) = rack_id {
                        id
                    } else {
                        let synth_id = ids.allocate()?;
                        isolated.racks.push(Rack::voice(
                            synth_id,
                            "Bounce Preview",
                            self.session().preview_patch(),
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
                    self.filter_grooves().compiled_bank(),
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
                (
                    self.document().compiled().clone(),
                    start_step,
                    steps,
                    default_name,
                )
            }
        };

        let samples = self.sample_bank();
        ensure_sample_bank_ready(&score, &samples)?;

        let requested_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or(default_name);
        let (rack_name, file_slug_base) =
            self.sample_destination_names(&target, &requested_name)?;
        let (relative_path, output_path) =
            self.unique_sample_paths("samples", &file_slug_base, "bounce")?;

        let request = BounceRequest {
            scope,
            destination: SampleDestination::bind(target, self.document())?,
            audio: Arc::new(BounceAudio { score, samples }),
            start_step,
            steps,
            sample_rate: self.effective_audio_sample_rate(0),
            relative_path,
            output_path,
            rack_name,
            create_lane,
        };
        self.set_status(format!(
            "Bouncing {} → {}…",
            request.rack_name, request.relative_path
        ));
        Ok(Outcome {
            bounce: Some(request),
            ..Outcome::default()
        })
    }

    /// Complete a rendered bounce: incrementally register ONLY the newly written WAV (no full
    /// library rescan), create a playable `Sampler` OR load directly into the target
    /// Rack zone (pushing onto Undo), open it in the Instrument deck, and signal audio sync.
    pub fn complete_bounce(
        &mut self,
        request: &BounceRequest,
        duration_sec: f64,
    ) -> Result<Outcome> {
        let status_summary = match request.target() {
            BounceTarget::ReplaceZone { .. } | BounceTarget::NewZone { .. } => format!(
                "Bounced → {} ({}, {duration_sec:.2}s)",
                request.rack_name, request.relative_path
            ),
            BounceTarget::NewSampler => format!(
                "Bounced {} → {} ({duration_sec:.2}s)",
                request.rack_name, request.relative_path
            ),
        };
        self.land_recorded_sample(SampleLandingSpec {
            destination: request.destination.clone(),
            relative_path: request.relative_path.clone(),
            output_path: request.output_path.clone(),
            rack_name: request.rack_name.clone(),
            steps: request.steps,
            create_lane: request.create_lane,
            place_in_arrange_at: None,
            status_summary,
        })
    }

    /// Single Point of Truth for landing a newly written stereo WAV (from bounce or live
    /// audio recording) into a target `RackZone` or a brand-new `Sampler` Rack + optional
    /// trigger `Node`/`Lane` + optional arranged `Placement` in ONE atomic undoable commit.
    pub(crate) fn land_recorded_sample(&mut self, spec: SampleLandingSpec) -> Result<Outcome> {
        spec.destination.check(self.document())?;
        ensure!(
            self.document().asset_base().join(&spec.relative_path) == spec.output_path,
            "Project directory changed. WAV saved at {}",
            spec.output_path.display()
        );
        self.on_authored_song(|app| app.install_recorded_sample(spec))
    }

    fn install_recorded_sample(&mut self, spec: SampleLandingSpec) -> Result<Outcome> {
        let landing = spec.destination.target().resolve(self.project())?;
        let stay_on_sample_deck = self.sample_deck_focused();
        let generated = self.prepare_generated_wav(&spec.output_path, &spec.relative_path)?;
        let sample = generated.decoded();

        if let Some(ZoneLanding {
            rack: rack_id,
            slot,
            name: zone_name,
        }) = landing
        {
            let r = self
                .voice_rack(rack_id)
                .context("Target Sound Rack missing")?;
            let mut voice = r
                .voice_patch()
                .context("Target Sound Rack missing voice")?
                .clone();
            let (z_idx, mod_id) = match slot {
                ZoneSlot::Existing(idx) => {
                    let mid = Self::ensure_zone_sampler_module(&mut voice.zones[idx], None)?;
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
                    let mid = Self::ensure_zone_sampler_module(&mut zone, None)?;
                    voice.zones.push(zone);
                    (voice.zones.len() - 1, mid)
                }
            };
            let zone = &mut voice.zones[z_idx];
            configure_recorded_zone(zone, mod_id);
            let z_id = zone.id;
            let out = self.apply(Write::Generated(
                vec![Edit::UpdateRackVoice { id: rack_id, voice }],
                spec.status_summary.clone(),
                generated,
            ))?;

            self.reveal_landing(
                rack_id,
                z_id,
                mod_id,
                stay_on_sample_deck,
                Some(z_idx),
                spec.status_summary,
            );
            return Ok(out);
        }

        let mut voice = RackPatch::default_sampler();
        let (z_id, mod_id) = {
            let zone = voice
                .zones
                .first_mut()
                .context("Sampler rack has no zone")?;
            zone.root_midi = 60;
            let mid = Self::ensure_zone_sampler_module(zone, None)?;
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

        let want_lane = (spec.create_lane || spec.place_in_arrange_at.is_some())
            && self.project().lanes.len() < material::MAX_LANES;
        let want_placement = want_lane && spec.place_in_arrange_at.is_some();
        let id_count = 1
            + if want_lane { 2 } else { 0 } // trigger node + dedicated lane
            + usize::from(want_placement);
        let ids = self.document().fresh_ids(id_count)?;
        let rack_id = ids[0];

        let mut edits = Vec::new();
        let length_steps = (spec.steps.max(1)).min(material::MAX_LITERAL_STEPS as u64) as u32;
        if let Some(start_step) = spec.place_in_arrange_at.filter(|_| want_placement) {
            let needed_bars = self
                .project()
                .bar_map()
                .bars_covering(u64::from(start_step) + u64::from(length_steps))
                .min(material::MAX_BARS);
            if needed_bars > self.project().bars.get() {
                edits.push(Edit::SetBars { bars: needed_bars });
            }
        }

        edits.push(Edit::CreateRack {
            rack: Rack::voice(rack_id, spec.rack_name.clone(), voice),
        });

        let mut created_node: Option<Id> = None;
        let mut created_lane: Option<Id> = None;
        let mut created_placement: Option<Id> = None;
        if want_lane {
            let mut cursor = 1usize;
            let node_id = ids[cursor];
            cursor += 1;
            let lane_id = ids[cursor];
            cursor += 1;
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
            let placement = spec.place_in_arrange_at.map(|start_step| {
                let placement_id = ids[cursor];
                created_placement = Some(placement_id);
                Placement {
                    id: placement_id,
                    node: node_id,
                    start_step: start_step as i32,
                    length_steps,
                    phase: PhaseMode::Restart,
                    offset_steps: 0,
                    context: ContextMode::Follow,
                    voice: VoiceSlots::default(),
                    exceptions: Vec::new(),
                }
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
            created_node = Some(node_id);
            created_lane = Some(lane_id);
        }

        let out = self.apply(Write::Generated(
            edits,
            spec.status_summary.clone(),
            generated,
        ))?;
        if let Some(node_id) = created_node {
            self.choose_node(Some(node_id));
        }
        if let Some(lane_id) = created_lane {
            self.select_lane(Some(lane_id));
        }
        if let Some(placement_id) = created_placement {
            self.set_selected_placement(Some(placement_id));
        }
        self.reveal_landing(
            rack_id,
            z_id,
            mod_id,
            stay_on_sample_deck,
            None,
            spec.status_summary,
        );
        Ok(out)
    }

    fn reveal_landing(
        &mut self,
        rack: Id,
        zone: u16,
        module: u16,
        sample: bool,
        zone_index: Option<usize>,
        summary: String,
    ) {
        if sample {
            if let Err(error) = self.open_sample_deck_for(rack, zone, module) {
                self.set_status(format!("{summary} · could not open lens · {error:#}"));
                return;
            }
            self.restart_sample_viewport();
        } else if self.reveal_after_edit(StudioCommand::OpenRack(RackRef::Rack(rack))) {
            if let Some(index) = zone_index {
                self.select_zone_index(rack, index, None);
            }
        } else {
            return;
        }
        self.set_status(summary);
    }
}

#[cfg(test)]
mod tests;
