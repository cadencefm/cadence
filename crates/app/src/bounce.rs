//! Pure resampling / bounce-to-sampler orchestration (`tb` / `BounceRequest`).
//!
//! `cadence-app` stays strictly pure (no `cadence-engine` dependency): `prepare_bounce`
//! compiles the isolated or range `ScoreWindow` into a `BounceRequest` on `Outcome`,
//! the host renders WAV audio via `cadence_engine::audio::render::render_bounce_wav`,
//! and `App::complete_bounce` ingests the rendered file as a playable `Sampler`.
use super::*;
use cadence_core::assets::ensure_sample_bank_ready;
use cadence_core::material::{ContextMode, Launchable, Node, NodeBody, NodeType, VoiceSlots};
use cadence_core::music::{note_name, parse_root_midi, EndRule, NoteEvent};
use cadence_core::params::ParamAddress;
use cadence_core::rack::{module_sample_key, ModuleKind, RackPatch, RackZone, MAX_ZONES};
use cadence_core::sampler::SampleLoopMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BounceTarget {
    /// Create a brand-new Sampler Rack instrument (plus optional Audio channel / trigger Lane).
    #[default]
    NewSampler,
    /// Load the bounced WAV directly into an existing or newly created Rack zone's Sampler module.
    RackZone {
        instrument: Id,
        #[serde(default)]
        zone_index: Option<usize>,
        #[serde(default)]
        midi: Option<u8>,
        #[serde(default)]
        zone_name: Option<String>,
    },
}

/// Pure render request emitted on `Outcome::bounce` for the host to render off-crate.
#[derive(Clone, Debug)]
pub struct BounceRequest {
    pub scope: BounceScope,
    pub target: BounceTarget,
    pub score: ScoreWindow,
    pub start_step: u64,
    pub steps: u64,
    pub sample_rate: u32,
    /// Portable project-relative path stored on the Sampler module (e.g. `"samples/lead-bounce.wav"`).
    pub relative_path: String,
    /// Absolute disk path where the host writes the stereo WAV.
    pub output_path: PathBuf,
    pub instrument_name: String,
    pub create_lane: bool,
}

/// Pure specification for landing a newly written stereo WAV (from bounce or live
/// audio recording) into a `Sampler` Rack, optional trigger `Node`/`Lane`, optional arranged
/// `Placement`, or target `RackZone` via ONE atomic `Document::commit`.
#[derive(Clone, Debug)]
pub(crate) struct SampleLandingSpec {
    pub target: BounceTarget,
    pub relative_path: String,
    pub output_path: PathBuf,
    pub instrument_name: String,
    pub steps: u64,
    pub create_lane: bool,
    /// When `Some(start_step)`, places the created trigger `Node` on the new lane at
    /// `start_step` with `length_steps = steps`, expanding `project.bars` if needed.
    pub place_in_arrange_at: Option<u32>,
    pub status_summary: String,
}

pub(crate) fn slugify_bounce(name: &str) -> String {
    crate::slugify(name, "bounce", Some(48))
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

fn project_references_sample_path(project: &Project, rel: &str) -> bool {
    project.instruments.iter().any(|inst| {
        inst.rack
            .sampler_modules()
            .any(|(_, _, _, s)| s.path.as_deref() == Some(rel))
    })
}

pub(crate) fn parse_zone_midi_token(token: &str) -> Option<u8> {
    let trimmed = token.trim();
    if let Ok(n) = trimmed.parse::<u8>() {
        if n <= 127 {
            return Some(n);
        }
    }
    parse_root_midi(trimmed)
}

impl App {
    /// Default bounce/record destination for the current focus: active Sample deck zone when
    /// focused on `DeckKind::Sample`, active Rack zone when focused on a multi-zone Rack or
    /// the Rack `Zones` tab, otherwise a brand-new Sampler Rack.
    pub(crate) fn default_bounce_target(&self) -> Option<BounceTarget> {
        if self.sample_deck_focused() {
            if let Some((inst_id, zone_id, _)) = self.focused_sample_target() {
                if let Some(inst) = self.instrument(inst_id) {
                    if let Some(z_idx) = inst.rack.zones.iter().position(|z| z.id == zone_id) {
                        return Some(BounceTarget::RackZone {
                            instrument: inst_id,
                            zone_index: Some(z_idx),
                            midi: None,
                            zone_name: None,
                        });
                    }
                }
            }
        }
        if !self.deck_focused() {
            return None;
        }
        let Detail::Instrument(inst_id) = self.detail else {
            return None;
        };
        let inst = self.instrument(inst_id)?;
        if inst.rack.zones.len() > 1 || self.rack_ui.tab == RackTab::Zones {
            Some(BounceTarget::RackZone {
                instrument: inst_id,
                zone_index: Some(inst.rack.clamp_zone_index(self.rack_ui.zone_cursor)),
                midi: None,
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
        let draft = drafts::WorkflowDraft::bounce(
            self.doc.project(),
            ctx,
            scope,
            target,
            &self.assets.presets,
        );
        self.open_workflow_draft(draft, origin);
        Ok(self.release_held())
    }

    /// Intelligently bounce the currently focused Lane, Node, or Arrangement loop/bar range.
    /// When a multi-zone Rack or the Rack Zones tab has focus, targets its active zone directly.
    pub fn bounce_selection(&mut self) -> Result<Outcome> {
        let target = self.default_bounce_target();
        self.apply(Action::Bounce {
            scope: None,
            name: None,
            create_lane: false,
            target,
        })
    }

    fn focused_lane_id(&self) -> Option<Id> {
        match self.detail {
            Detail::Lane(id) if self.lane(id).is_some() => Some(id),
            Detail::Placement(pid) => self.placement(pid).map(|(l, _)| l.id),
            _ => self.selected_lane.filter(|id| self.lane(*id).is_some()),
        }
    }

    pub(crate) fn default_bounce_scope(&self) -> Result<BounceScope> {
        let project = self.doc.project();
        // Always honor an active Arrange loop range before focused deck/lane context so
        // bouncing from `gi → Zones` (or any other deck) respects the user's loop selection.
        let bar_map = project.bar_map();
        if let Some((start_step, end_step)) = self.playing_loop() {
            if end_step > start_step {
                let start_bar = bar_map.bar_at_step(u64::from(start_step)).bar + 1;
                let end_bar = bar_map
                    .bars_covering(u64::from(end_step))
                    .max(start_bar)
                    .min(project.bars.max(1));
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
                if let Some(node_id) = self.selected_node {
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
                let bar = (bar_map.bar_at_step(u64::from(self.arrange_ui.step)).bar + 1)
                    .clamp(1, project.bars.max(1));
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
        if let Some(node_id) = self.selected_node {
            if project
                .node_type(node_id)
                .is_ok_and(|t| t == NodeType::Notes)
            {
                return Ok(BounceScope::Node(node_id));
            }
        }
        Ok(BounceScope::Range {
            start_bar: 1,
            end_bar: project.bars.max(1),
        })
    }

    fn lane_for_node(&self, node_id: Id) -> Option<Id> {
        let project = self.doc.project();
        if let Some(sel) = self.selected_lane {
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
            .or(self.selected_lane)
    }

    /// Collect every existing top-level entity name in `project` so newly bounced/recorded
    /// channels, instruments, nodes, and lanes get collision-free names via `crate::unique_name_in`.
    pub(crate) fn existing_entity_names(&self) -> Vec<&str> {
        let project = self.doc.project();
        project
            .instruments
            .iter()
            .map(|i| i.name.as_str())
            .chain(project.mixer.channels.iter().map(|c| c.name.as_str()))
            .chain(project.nodes.iter().filter_map(|n| n.name_str()))
            .chain(project.lanes.iter().map(|l| l.name.as_str()))
            .collect()
    }

    pub(crate) fn unique_sample_paths(
        &self,
        subdir: &str,
        instrument_name: &str,
        fallback_slug: &str,
    ) -> (String, PathBuf) {
        let slug = crate::slugify(instrument_name, fallback_slug, Some(48));
        let base = self.doc.asset_base();
        let project = self.doc.project();
        for suffix in 0usize..10_000 {
            let rel = if suffix == 0 {
                format!("{subdir}/{slug}.wav")
            } else {
                format!("{subdir}/{slug}-{}.wav", suffix + 1)
            };
            let abs = base.join(&rel);
            if !self.io.exists(&abs) && !project_references_sample_path(project, &rel) {
                return (rel, abs);
            }
        }
        let rel = format!("{subdir}/{slug}-{fallback_slug}.wav");
        let abs = base.join(&rel);
        (rel, abs)
    }

    pub(crate) fn validate_bounce_target(&self, target: &BounceTarget) -> Result<()> {
        let project = self.doc.project();
        match target {
            BounceTarget::NewSampler => {
                ensure!(
                    project.instruments.len() < material::MAX_INSTRUMENTS,
                    "Project already has the maximum {} instruments",
                    material::MAX_INSTRUMENTS
                );
            }
            BounceTarget::RackZone {
                instrument,
                zone_index,
                ..
            } => {
                let inst = project
                    .instrument(*instrument)
                    .context("Target Rack instrument missing")?;
                if let Some(idx) = *zone_index {
                    ensure!(
                        idx < inst.rack.zones.len(),
                        "Zone index z{} out of range on '{}'",
                        idx + 1,
                        inst.name
                    );
                } else {
                    ensure!(
                        inst.rack.zones.len() < MAX_ZONES,
                        "Rack '{}' already has the maximum {MAX_ZONES} zones",
                        inst.name
                    );
                }
            }
        }
        Ok(())
    }

    /// Build a pure `BounceRequest` on `Outcome` without touching audio rendering crates.
    pub(super) fn prepare_bounce(
        &mut self,
        scope: Option<BounceScope>,
        name: Option<String>,
        create_lane: bool,
        target: Option<BounceTarget>,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let target = target.unwrap_or_default();
        self.validate_bounce_target(&target)?;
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
                    |m| !matches!(m.target, ParamAddress::Lane { lane: l, .. } if l != lane_id),
                );
                for sec in &mut isolated.sections {
                    sec.items.retain(|item| item.lane() == lane_id);
                    sec.values.retain(|(addr, _)| {
                        !matches!(addr, ParamAddress::Lane { lane: l, .. } if *l != lane_id)
                    });
                }
                for inst in &mut isolated.instances {
                    inst.overrides.retain(|item| item.lane() == lane_id);
                    inst.values.retain(|(addr, _)| {
                        !matches!(addr, ParamAddress::Lane { lane: l, .. } if *l != lane_id)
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
                        self.assets.filter_grooves.compiled_bank(),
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
                    let next_id = isolated.max_id() + 1;
                    let spb = isolated.time_signature.steps_per_bar();
                    isolated.bars = (period as usize).div_ceil(spb).max(1);
                    isolated.end = EndRule::Stop;
                    isolated.sections.clear();
                    isolated.instances.clear();
                    isolated
                        .modulations
                        .retain(|m| !matches!(m.target, ParamAddress::Section { .. }));
                    isolated.lanes = vec![Lane {
                        id: lane.id,
                        name: lane.name.clone(),
                        instrument: lane.instrument,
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
                        self.assets.filter_grooves.compiled_bank(),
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
                let mut next_id = isolated.max_id() + 1;
                let matching_lane = self
                    .lane_for_node(node_id)
                    .and_then(|id| project.lane(id))
                    .filter(|l| project.lane_nodes(l).any(|n| n == node_id));
                let (inst_id, voice) = if let Some(lane) = matching_lane {
                    (lane.instrument, lane.voice)
                } else {
                    let inst_id = self
                        .active_instrument()
                        .filter(|id| project.instrument(*id).is_some())
                        .or_else(|| project.instruments.first().map(|i| i.id));
                    let inst_id = if let Some(id) = inst_id {
                        id
                    } else {
                        let ch_id = next_id;
                        next_id += 1;
                        let synth_id = next_id;
                        next_id += 1;
                        isolated.mixer.channels.push(Channel::new(
                            ch_id,
                            ChannelKind::Audio,
                            "Bounce",
                        ));
                        isolated.instruments.push(InstrumentInstance {
                            id: synth_id,
                            name: "Bounce Preview".into(),
                            rack: self.preview_patch.clone(),
                            channel: ch_id,
                        });
                        synth_id
                    };
                    (inst_id, VoiceSlots::default())
                };
                let lane_id = next_id;
                let placement_id = next_id + 1;
                let spb = isolated.time_signature.steps_per_bar();
                isolated.bars = (period as usize).div_ceil(spb).max(1);
                isolated.end = EndRule::Stop;
                isolated.sections.clear();
                isolated.instances.clear();
                isolated.ducks.clear();
                isolated.modulations.retain(|m| {
                    !matches!(
                        m.target,
                        ParamAddress::Lane { .. } | ParamAddress::Section { .. }
                    )
                });
                isolated.lanes = vec![Lane {
                    id: lane_id,
                    name: "Bounce".into(),
                    instrument: inst_id,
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
                    self.assets.filter_grooves.compiled_bank(),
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
                    end_bar <= project.bars,
                    "Bounce bar range {start_bar}..{end_bar} exceeds project length ({} bars)",
                    project.bars
                );
                let bar_map = project.bar_map();
                let start_step = bar_map.bar_start(start_bar - 1);
                let steps = bar_map.bar_start(end_bar).saturating_sub(start_step).max(1);
                let default_name = if start_bar == end_bar {
                    format!("Bar {start_bar} Bounce")
                } else {
                    format!("Bars {start_bar}-{end_bar} Bounce")
                };
                (self.doc.compiled().clone(), start_step, steps, default_name)
            }
        };

        ensure_sample_bank_ready(&score, &self.sample_bank())?;

        let requested_name = name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or(default_name);
        let (instrument_name, file_slug_base) = match &target {
            BounceTarget::NewSampler => {
                let base = if requested_name.trim().is_empty() {
                    "Bounce"
                } else {
                    requested_name.as_str()
                };
                let unique = crate::unique_name_in(base, self.existing_entity_names());
                (unique.clone(), unique)
            }
            BounceTarget::RackZone {
                instrument,
                zone_index,
                midi,
                zone_name,
            } => {
                let inst = self.instrument(*instrument).context("Instrument missing")?;
                let zlabel = match *zone_index {
                    Some(idx) => inst
                        .rack
                        .zones
                        .get(idx)
                        .map_or_else(|| format!("z{}", idx + 1), |z| z.name.clone()),
                    None => zone_name
                        .clone()
                        .unwrap_or_else(|| note_name(midi.unwrap_or(60))),
                };
                (
                    format!("{} [{}]", inst.name, zlabel),
                    format!("{}-{}-{}", inst.name, zlabel, requested_name),
                )
            }
        };
        let (relative_path, output_path) =
            self.unique_sample_paths("samples", &file_slug_base, "bounce");

        let request = BounceRequest {
            scope,
            target,
            score,
            start_step,
            steps,
            sample_rate: self.effective_audio_sample_rate(0),
            relative_path: relative_path.clone(),
            output_path,
            instrument_name: instrument_name.clone(),
            create_lane,
        };
        self.status = format!("Bouncing {instrument_name} → {relative_path}…");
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
        let status_summary = match &request.target {
            BounceTarget::RackZone { .. } => format!(
                "Bounced → {} ({}, {duration_sec:.2}s)",
                request.instrument_name, request.relative_path
            ),
            BounceTarget::NewSampler => format!(
                "Bounced {} → {} ({duration_sec:.2}s)",
                request.instrument_name, request.relative_path
            ),
        };
        self.land_recorded_sample(SampleLandingSpec {
            target: request.target.clone(),
            relative_path: request.relative_path.clone(),
            output_path: request.output_path.clone(),
            instrument_name: request.instrument_name.clone(),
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
        let stay_on_sample_deck = self.sample_deck_focused();
        self.assets
            .library
            .set_project_dir_if_unset(self.doc.asset_base());
        self.assets.library.register_file(&spec.output_path);

        let sample = self
            .load_library_sample(&spec.relative_path)
            .with_context(|| format!("Loading sample {}", spec.relative_path))?;

        if let BounceTarget::RackZone {
            instrument: inst_id,
            zone_index,
            midi,
            zone_name,
        } = &spec.target
        {
            let inst = self
                .instrument(*inst_id)
                .context("Target Rack instrument missing")?;
            let inst_name = inst.name.clone();
            let mut rack = inst.rack.clone();
            let (z_idx, z_id, mod_id) = if let Some(idx) = *zone_index {
                ensure!(
                    idx < rack.zones.len(),
                    "Zone index z{} out of range on '{inst_name}'",
                    idx + 1
                );
                let mid = Self::ensure_zone_sampler_module(&mut rack.zones[idx], None)?;
                let fallback = rack.zones[idx].root_midi;
                rack.zones[idx].apply_sample_metadata(
                    Some(mid),
                    spec.relative_path.clone(),
                    &sample.meta,
                    sample.frames,
                    fallback,
                );
                if let Some(m) = rack.zones[idx].module_mut(mid) {
                    if let ModuleKind::Sampler(s) = &mut m.kind {
                        s.one_shot = true;
                    }
                }
                for m in &mut rack.zones[idx].modules {
                    if let ModuleKind::Env(e) = &mut m.kind {
                        e.attack_ms = 0.5;
                        break;
                    }
                }
                if let Some(custom) = zone_name.as_deref().filter(|s| !s.trim().is_empty()) {
                    rack.zones[idx].name = custom.trim().chars().take(32).collect();
                }
                let zid = rack.zones[idx].id;
                (idx, zid, mid)
            } else {
                ensure!(
                    rack.zones.len() < MAX_ZONES,
                    "Rack '{inst_name}' already has the maximum {MAX_ZONES} zones"
                );
                let note = midi.unwrap_or(60).min(127);
                let zname = zone_name
                    .clone()
                    .unwrap_or_else(|| format!("Take {}", note_name(note)));
                let zid = rack.next_zone_id();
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
                if let Some(m) = zone.module_mut(mid) {
                    if let ModuleKind::Sampler(s) = &mut m.kind {
                        s.one_shot = true;
                    }
                }
                for m in &mut zone.modules {
                    if let ModuleKind::Env(e) = &mut m.kind {
                        e.attack_ms = 0.5;
                        break;
                    }
                }
                rack.zones.push(zone);
                (rack.zones.len() - 1, zid, mid)
            };
            let mut out = self.commit(
                vec![Edit::UpdateRackPatch { id: *inst_id, rack }],
                spec.status_summary.clone(),
            )?;
            self.assets
                .samples
                .insert(module_sample_key(*inst_id, z_id, mod_id), sample);
            self.assets
                .issues
                .retain(|issue| !(issue.instrument_id == *inst_id && issue.zone_id == Some(z_id)));
            if stay_on_sample_deck {
                self.sample_ui.cursor_frame = 0;
                self.sample_ui.zoom = 1.0;
                self.sample_ui.view_start_frame = 0;
                self.open_sample_deck_for(*inst_id, z_id, mod_id)?;
                self.rack_ui_by_instrument
                    .entry(*inst_id)
                    .or_default()
                    .zone_cursor = z_idx;
                if self.active_rack_ui_instrument == Some(*inst_id) {
                    self.rack_ui.zone_cursor = z_idx;
                }
            } else {
                self.open_instrument(*inst_id)?;
                self.rack_ui.zone_cursor = z_idx;
            }
            self.status = spec.status_summary;
            out.changed = true;
            out.samples_changed = true;
            return Ok(out);
        }

        let mut rack = RackPatch::default_sampler();
        let (z_id, mod_id) = if let Some(zone) = rack.zones.first_mut() {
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
                    s.one_shot = true;
                }
            }
            for m in &mut zone.modules {
                if let ModuleKind::Env(e) = &mut m.kind {
                    e.attack_ms = 0.5;
                    break;
                }
            }
            (zone.id, mid)
        } else {
            (1, 1)
        };

        let want_lane = (spec.create_lane || spec.place_in_arrange_at.is_some())
            && self.doc.project().lanes.len() < material::MAX_LANES;
        let want_placement = want_lane && spec.place_in_arrange_at.is_some();
        let id_count = 2
            + if want_lane { 2 } else { 0 } // trigger node + dedicated lane
            + usize::from(want_placement);
        let ids = self.doc.fresh_ids(id_count)?;
        let ch_id = ids[0];
        let inst_id = ids[1];

        let mut edits = Vec::new();
        let length_steps = (spec.steps.max(1)).min(material::MAX_LITERAL_STEPS as u64) as u32;
        if let Some(start_step) = spec.place_in_arrange_at.filter(|_| want_placement) {
            let needed_bars = self
                .doc
                .project()
                .bar_map()
                .bars_covering(u64::from(start_step) + u64::from(length_steps))
                .min(material::MAX_BARS);
            if needed_bars > self.doc.project().bars {
                edits.push(Edit::SetBars { bars: needed_bars });
            }
        }

        edits.push(Edit::CreateChannel {
            channel: Channel::new(ch_id, ChannelKind::Audio, spec.instrument_name.clone()),
        });
        edits.push(Edit::CreateInstrument {
            instrument: InstrumentInstance {
                id: inst_id,
                name: spec.instrument_name.clone(),
                rack,
                channel: ch_id,
            },
        });

        let mut created_node: Option<Id> = None;
        let mut created_lane: Option<Id> = None;
        let mut created_placement: Option<Id> = None;
        if want_lane {
            let mut cursor = 2usize;
            let node_id = ids[cursor];
            cursor += 1;
            let lane_id = ids[cursor];
            cursor += 1;
            // The bounce plays back at its recorded pitch whatever the key becomes.
            let mut trig = NoteEvent::midi(0, 60);
            trig.velocity = 1.0;
            trig.gate = (length_steps as f32).clamp(1.0, 64.0);
            edits.push(Edit::PutNode {
                node: Node::named(
                    node_id,
                    format!("{} Trig", spec.instrument_name),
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
                    name: spec.instrument_name.clone(),
                    instrument: inst_id,
                    voice: VoiceSlots::default(),
                    launch: vec![launch_entry],
                    placements: placement.into_iter().collect(),
                },
            });
            created_node = Some(node_id);
            created_lane = Some(lane_id);
        }

        let mut out = self.commit(edits, spec.status_summary.clone())?;
        self.assets
            .samples
            .insert(module_sample_key(inst_id, z_id, mod_id), sample);
        if let Some(node_id) = created_node {
            self.selected_node = Some(node_id);
        }
        if let Some(lane_id) = created_lane {
            self.selected_lane = Some(lane_id);
        }
        if let Some(placement_id) = created_placement {
            self.selected_placement = Some(placement_id);
        }
        if stay_on_sample_deck {
            self.sample_ui.cursor_frame = 0;
            self.sample_ui.zoom = 1.0;
            self.sample_ui.view_start_frame = 0;
            self.open_sample_deck_for(inst_id, z_id, mod_id)?;
        } else {
            self.open_instrument(inst_id)?;
        }
        self.status = spec.status_summary;
        out.changed = true;
        out.samples_changed = true;
        Ok(out)
    }
}
