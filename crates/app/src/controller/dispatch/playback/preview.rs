//! Pattern audition (solo when stopped, layered on the launch boundary when
//! playing), off-timeline preview audition SPOT, cueing, single-note audition,
//! and unified transport observation.
use super::*;
use cadence_core::sampler::SamplePreview;

/// Identifies what off-timeline preview sound is currently active so pressing `A`
/// again on the exact same target toggles it off while moving to another preset,
/// zone, sample, or slice starts the new preview cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PreviewAuditionTarget {
    RackVoiceNote {
        rack_id: Id,
        zone_id: Option<u16>,
        preset_id: Option<String>,
        midi: u8,
    },
    SampleSlice {
        rack_id: Id,
        zone_id: u16,
        module_id: u16,
        start_frame: usize,
        end_frame: usize,
    },
    BrowserSample {
        path: PathBuf,
    },
    WorkflowPreset {
        preset_id: Option<String>,
        midi: u8,
    },
    RackNote {
        midi: u8,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct PreviewAuditionState {
    pub(crate) target: PreviewAuditionTarget,
    pub(crate) badge_label: String,
    pub(crate) expected_generation: Option<u32>,
    pub(crate) observed_by_engine: bool,
    pub(crate) start_snapshot_generation: u32,
}

/// A musical request names its source. The audition owner derives identity, audio
/// and feedback together so the sound cannot disagree with the active target.
pub(crate) enum AuditionRequest {
    Node {
        node: Id,
        length: Option<usize>,
    },
    Lane(Id),
    Placement(Id),
    ToggleNode {
        node: Id,
        rack: Option<Id>,
    },
    Picker {
        node: Id,
        rack: Option<Id>,
    },
    CurrentNote,
    EditedNote {
        midi: u8,
        velocity: f32,
    },
    JamNote {
        midi: u8,
        velocity: f32,
    },
    Rack(Id),
    Slice(cadence_core::rack::ModuleSampleKey),
    Browser {
        path: PathBuf,
        sample: Arc<SampleData>,
        label: String,
    },
    Preset {
        preset_id: Option<String>,
        patch: RackPatch,
        name: String,
    },
    EndPreview,
}

/// A score auditions over transport. A voice has its own clock and lifetime.
pub(in crate::controller::dispatch) enum AuditionPlan {
    Score {
        node: Id,
        rack: Id,
        length: Option<usize>,
        toggle: bool,
    },
    Voice(VoicePreview),
    StopPreview,
    Notice(String),
    Silent,
}

pub(in crate::controller::dispatch) struct VoicePreview {
    pub(super) target: PreviewAuditionTarget,
    pub(super) command: AuditionCommand,
    pub(super) label: String,
    pub(super) transient: bool,
}

impl VoicePreview {
    fn toggle(
        target: PreviewAuditionTarget,
        command: AuditionCommand,
        label: String,
    ) -> AuditionPlan {
        AuditionPlan::Voice(Self {
            target,
            command,
            label,
            transient: false,
        })
    }

    fn note(
        project: &Project,
        playback: &Playback,
        rack: Option<Id>,
        midi: u8,
        velocity: f32,
    ) -> AuditionPlan {
        let note = cadence_core::music::note_name(midi);
        let (target, command, label) = if let Some(rack_id) = rack {
            let name = project
                .rack(rack_id)
                .map_or_else(|| format!("Rack #{rack_id}"), |r| r.name.clone());
            (
                PreviewAuditionTarget::RackVoiceNote {
                    rack_id,
                    zone_id: None,
                    preset_id: None,
                    midi,
                },
                AuditionCommand::RackNote {
                    rack_id,
                    midi,
                    velocity,
                },
                format!("{name} ({note})"),
            )
        } else {
            (
                PreviewAuditionTarget::RackNote { midi },
                AuditionCommand::Rack {
                    patch: playback.preview_patch(),
                    midi,
                    velocity,
                },
                note,
            )
        };
        AuditionPlan::Voice(Self {
            target,
            command,
            label,
            transient: true,
        })
    }
}

impl AuditionRequest {
    pub(in crate::controller::dispatch) fn resolve(
        self,
        playback: &Playback,
        workspace: &workspace::Workspace,
        assets: &AssetCatalogs,
        preset_id: Option<&str>,
    ) -> Result<AuditionPlan> {
        let project = playback.document().project();
        let selected = workspace.selection();
        let context = || workspace.material_context(project);
        let node_rack = |node, rack| -> Result<Id> {
            if let Some(id) = rack {
                return Ok(id);
            }
            let id = if workspace.pattern_canvas_focused() && selected.node() == Some(node) {
                context().destination()?
            } else {
                workspace.active_voice_rack(project)
            };
            Ok(id.unwrap_or(AUDITION_RACK_ID))
        };
        let play = |node, rack| AuditionPlan::Score {
            node,
            rack,
            length: None,
            toggle: true,
        };
        Ok(match self {
            Self::Lane(id) => {
                let lane = project.lane(id).context("Lane missing")?;
                let node = selected
                    .placement()
                    .and_then(|id| workspace.arrange().block(project, id))
                    .filter(|block| block.lane == id)
                    .and_then(|block| block.as_play().map(|p| p.node))
                    .or_else(|| lane.placements.first().map(|p| p.node))
                    .or_else(|| lane.launch.first().map(|e| e.node));
                match node {
                    Some(node) => play(node, lane.rack),
                    None => return rack_preview(project, workspace, assets, lane.rack, preset_id),
                }
            }
            Self::Placement(id) => {
                let Some(block) = workspace.arrange().block(project, id) else {
                    return Ok(AuditionPlan::Silent);
                };
                let Some(placement) = block.as_play() else {
                    return Ok(AuditionPlan::Silent);
                };
                play(
                    placement.node,
                    project.lane(block.lane).context("Lane missing")?.rack,
                )
            }
            Self::ToggleNode { node, rack } => play(node, node_rack(node, rack)?),
            Self::Picker { node, rack } => AuditionPlan::Score {
                node,
                rack: node_rack(node, rack)?,
                length: None,
                toggle: false,
            },
            Self::Node { node, length } => AuditionPlan::Score {
                node,
                rack: node_rack(node, None)?,
                length,
                toggle: false,
            },
            Self::CurrentNote => {
                let position = &workspace.pattern_state().position;
                let material = context();
                let voices = material.checked_voices_at(position.step())?;
                let index = position.voice().min(voices.len().saturating_sub(1));
                let Some(voice) = voices.get(index) else {
                    return Ok(AuditionPlan::Silent);
                };
                let rack = material.destination()?;
                if let Some(id) = rack {
                    assets.rack_samples_ready(project, id)?;
                }
                VoicePreview::note(
                    project,
                    playback,
                    rack,
                    voice.midi,
                    voice.properties.velocity.as_f32(),
                )
            }
            Self::EditedNote { midi, velocity } => {
                let Ok(rack) = context().destination() else {
                    return Ok(AuditionPlan::Silent);
                };
                if rack.is_some_and(|id| assets.rack_samples_ready(project, id).is_err()) {
                    return Ok(AuditionPlan::Silent);
                }
                VoicePreview::note(project, playback, rack, midi, velocity)
            }
            Self::JamNote { midi, velocity } => {
                VoicePreview::note(project, playback, None, midi, velocity)
            }
            Self::Rack(rack) => return rack_preview(project, workspace, assets, rack, preset_id),
            Self::Slice(key) => return slice_preview(project, workspace, assets, key),
            Self::Browser {
                path,
                sample,
                label,
            } => VoicePreview::toggle(
                PreviewAuditionTarget::BrowserSample { path },
                AuditionCommand::Sample(SamplePreview::full(sample)),
                label,
            ),
            Self::Preset {
                preset_id,
                patch,
                name,
            } => {
                let midi = project.root_midi;
                VoicePreview::toggle(
                    PreviewAuditionTarget::WorkflowPreset { preset_id, midi },
                    AuditionCommand::Rack {
                        patch,
                        midi,
                        velocity: PRESET_VELOCITY,
                    },
                    format!("{name} ({})", cadence_core::music::note_name(midi)),
                )
            }
            Self::EndPreview => AuditionPlan::StopPreview,
        })
    }
}

const PRESET_VELOCITY: f32 = 0.8;
const ZONE_VELOCITY: f32 = 0.85;
const VOICE_VELOCITY: f32 = 0.88;
const PREVIEW_PITCH: std::ops::RangeInclusive<u8> = 36..=72;

fn rack_preview(
    project: &Project,
    workspace: &workspace::Workspace,
    assets: &AssetCatalogs,
    rack_id: Id,
    preset_id: Option<&str>,
) -> Result<AuditionPlan> {
    let Some(rack) = project.voice_rack(rack_id) else {
        return Ok(AuditionPlan::Silent);
    };
    let Some(voice) = rack.voice_patch() else {
        return Ok(AuditionPlan::Silent);
    };
    let zone = match voice.zones.as_slice() {
        [] => {
            return Ok(AuditionPlan::Notice(format!(
                "{} has no zones to audition",
                rack.name
            )))
        }
        [zone] => zone,
        zones => zones
            .get(workspace.active_zone_index(rack_id, voice))
            .context("Active zone missing")?,
    };
    let availability = assets.zone_samples(rack_id, zone);
    let (midi, velocity, label) = if voice.zones.len() > 1 {
        ensure!(
            availability != assets::ZoneSamples::Missing,
            "Zone '{}' sample is unavailable · assign a WAV in the Sample Browser",
            zone.name
        );
        let midi = zone.root_midi.clamp(zone.low_midi, zone.high_midi);
        (
            midi,
            ZONE_VELOCITY,
            format!(
                "zone {} ({})",
                zone.name,
                crate::zones::format_midi_note(midi)
            ),
        )
    } else {
        let midi = match availability {
            assets::ZoneSamples::Ready => zone.root_midi,
            assets::ZoneSamples::Optional => project
                .root_midi
                .clamp(*PREVIEW_PITCH.start(), *PREVIEW_PITCH.end()),
            assets::ZoneSamples::Missing => {
                return Ok(AuditionPlan::Notice(format!(
                    "{} has no loaded sample · choose a file in the Sample Browser",
                    rack.name
                )))
            }
        };
        (
            midi,
            VOICE_VELOCITY,
            format!("{} ({})", rack.name, cadence_core::music::note_name(midi)),
        )
    };
    Ok(VoicePreview::toggle(
        PreviewAuditionTarget::RackVoiceNote {
            rack_id,
            zone_id: Some(zone.id),
            preset_id: preset_id.map(str::to_owned),
            midi,
        },
        AuditionCommand::RackNote {
            rack_id,
            midi,
            velocity,
        },
        label,
    ))
}

fn slice_preview(
    project: &Project,
    workspace: &workspace::Workspace,
    assets: &AssetCatalogs,
    key: cadence_core::rack::ModuleSampleKey,
) -> Result<AuditionPlan> {
    let smp = crate::param_ops::sampler_module(project, key).context("Sampler module missing")?;
    let sample = assets
        .resolved()
        .sample(key)
        .cloned()
        .context("Load a sample in the Sample Browser first")?;
    let (start_frame, end_frame, label) = if let Some((idx, marker)) =
        crate::sample_deck::active_slice_at_cursor(
            smp.visible_markers(sample.frames),
            workspace.sample().cursor_frame(),
        ) {
        let label = marker
            .label
            .map(str::to_string)
            .unwrap_or_else(|| format!("Slice {}", idx + 1));
        (marker.start_frame, marker.end_frame, label)
    } else {
        let (start, end) = smp.crop_bounds(sample.frames);
        (start, end, "Sample".into())
    };
    let duration_ms = end_frame.saturating_sub(start_frame) as f64 * 1000.0
        / f64::from(sample.sample_rate.max(1));
    Ok(VoicePreview::toggle(
        PreviewAuditionTarget::SampleSlice {
            rack_id: key.rack_id,
            zone_id: key.zone_id,
            module_id: key.module_id,
            start_frame,
            end_frame,
        },
        AuditionCommand::Sample(SamplePreview::region(sample, start_frame, end_frame)),
        format!("{label} ({duration_ms:.0}ms)"),
    ))
}

/// The meaning of the transport toggle at the current observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackToggle {
    Play,
    Pause,
    StopPreview,
}

impl PlaybackToggle {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Play => "Play Song",
            Self::Pause => "Pause Playback",
            Self::StopPreview => "Stop Preview",
        }
    }

    pub(crate) fn detail(self) -> &'static str {
        match self {
            Self::Play => "Start song playback",
            Self::Pause => "Pause song playback",
            Self::StopPreview => "Stop the active audition preview",
        }
    }
}

/// Structured read-only report of project sample asset readiness and repair guidance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetsInspection {
    pub ready: bool,
    pub issues: Vec<SampleIssue>,
    pub required: Vec<SampleIssue>,
    pub repair: &'static str,
}

/// Structured read-only inspection of a material node and active workspace selection.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeInspection {
    pub node: Option<Node>,
    pub period: Option<u64>,
    pub dependencies: Option<Vec<Id>>,
    pub consumers: Option<Vec<Consumer>>,
    pub preview: Option<std::result::Result<Vec<cadence_core::material::PreviewStep>, String>>,
    pub placement: Option<Placement>,
    pub lane: Option<Lane>,
    pub rack: Option<Rack>,
    pub scope: EditScope,
    pub modulations: Vec<Modulation>,
    pub ducks: Vec<Duck>,
    pub required_rack_ids: Vec<Id>,
}

/// Pure Rust typed inspection payload emitted by [`Action::Inspect`], [`Action::InspectAssets`],
/// and [`ViewOp::InspectArrangementEvent`].
#[derive(Clone, Debug, PartialEq)]
pub enum InspectionReport {
    Assets(AssetsInspection),
    Node(Box<NodeInspection>),
    ArrangementEvent(Box<cadence_core::arrangement_view::ArrangementInspection>),
}

impl AssetsInspection {
    pub(crate) fn format_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        lines.push(format!(
            "Status: {} · {} issue(s) ({} required)",
            if self.ready {
                "READY"
            } else {
                "MISSING SAMPLES"
            },
            self.issues.len(),
            self.required.len(),
        ));
        if self.issues.is_empty() {
            lines.push("All referenced project samples are loaded.".into());
        } else {
            lines.push(String::new());
            lines.push("Issues:".into());
            for issue in &self.issues {
                let key = issue.key;
                let path = issue.path.as_deref().unwrap_or("<unassigned>");
                lines.push(format!(
                    "  • {} (#{} zone #{} module #{}) · {path}: {}",
                    issue.rack_name, key.rack_id, key.zone_id, key.module_id, issue.message
                ));
            }
            lines.push(String::new());
            lines.push(format!("Repair: {}", self.repair));
        }
        lines
    }
}

impl NodeInspection {
    /// A definition preview uses the song key. The selected occurrence and
    /// its edit scope describe where the material is used, separately.
    pub(crate) fn format_lines(
        &self,
        project: &Project,
        scope: MaterialEditScope,
        selected: Option<(&Block, String)>,
    ) -> Vec<String> {
        use cadence_core::music::{key_prefers_flats, note_name_in_key, scale_label};
        let mut lines = Vec::new();
        let Some(node) = &self.node else {
            return vec!["Select material to inspect its inputs and uses.".into()];
        };
        let mut header = node.display_name();
        if node.is_named() {
            header.push_str(&format!(" · {}", node.body.summary()));
        }
        if let Some(period) = self.period {
            header.push_str(&format!(" · {period} steps"));
        }
        if node.body.is_bypassed() {
            header.push_str(" · bypassed");
        }
        lines.push(header);
        let inputs = node
            .body
            .source_roles()
            .into_iter()
            .map(|(id, role)| format!("{role} ← {}", project.entity_name(EntityRef::Node(id))))
            .collect::<Vec<_>>();
        lines.push(if inputs.is_empty() {
            "Inputs · none".into()
        } else {
            format!("Inputs · {}", inputs.join("   "))
        });
        if let Some(consumers) = &self.consumers {
            let names = consumers
                .iter()
                .map(|c| format!("{} {} (#{})", c.kind, c.name, c.id))
                .collect::<Vec<_>>();
            lines.push(if names.is_empty() {
                "Used by · none".into()
            } else {
                format!("Used by · {}", names.join(", "))
            });
        }
        if let Some(lane) = &self.lane {
            let rack = project.entity_name(EntityRef::Rack(RackRef::Rack(lane.rack)));
            lines.push(format!("Lane · {} → {rack}", lane.name));
        }
        if let Some((block, start)) = selected {
            if let (Some(pl), Some(phase)) = (block.as_play(), block.phase()) {
                let material = project.entity_name(EntityRef::Node(pl.node));
                lines.push(format!(
                    "Placement · {material} · {start} · {} steps · {} phase",
                    pl.length_steps,
                    phase.label()
                ));
            }
        }
        if let Some(rack) = &self.rack {
            lines.push(format!(
                "Rack · {} · {} · {} FX",
                rack.name,
                rack.role().label(),
                rack.chain.len()
            ));
        }
        let scope = match scope {
            MaterialEditScope::SharedSource => "Shared source".to_string(),
            MaterialEditScope::SharedSection(id) => {
                format!("Section · {}", project.entity_name(EntityRef::Section(id)))
            }
            MaterialEditScope::ThisVisit(id) => {
                let section = project.entity_name(EntityRef::Instance(id));
                project.instance(id).map_or_else(
                    || section.clone(),
                    |visit| {
                        let bar = project
                            .bar_map()
                            .bar_at_step(u64::from(visit.start_step))
                            .bar
                            + 1;
                        format!("Visit · {section} at bar {bar}")
                    },
                )
            }
            MaterialEditScope::PlacementLocal(id) => format!(
                "Local steps · {}",
                project.entity_name(EntityRef::Placement(id))
            ),
        };
        lines.push(format!("Edit scope · {scope}"));
        lines.push(format!(
            "Song · {} modulations · {} ducks · {} required racks",
            self.modulations.len(),
            self.ducks.len(),
            self.required_rack_ids.len()
        ));
        let Some(preview) = &self.preview else {
            return lines;
        };
        lines.push(String::new());
        let steps = match preview {
            Ok(steps) => steps,
            Err(error) => {
                lines.push(format!("Preview unavailable · {error}"));
                return lines;
            }
        };
        let key = project.definition_context();
        let flats = key_prefers_flats(key.root_midi, key.scale);
        let stream = project.node_type(node.id).ok();
        let label = match stream {
            Some(NodeType::Notes) => format!(
                "{} {}",
                note_name_in_key(key.root_midi, flats),
                scale_label(key.scale)
            ),
            Some(NodeType::Rhythm) => "Rhythm".into(),
            Some(NodeType::Values(ValueUnit::Normalized)) => "Normalized values".into(),
            Some(NodeType::Values(ValueUnit::Degrees)) => "Degree offsets".into(),
            None => node.body.label().into(),
        };
        lines.push(format!(
            "Definition preview · {label} · {} steps",
            steps.len()
        ));
        for step in steps {
            let number = step.time + 1;
            match &step.value {
                NodeValue::Notes(events) if !events.is_empty() => {
                    for event in events {
                        lines.push(format!(
                            "  {number:>3}   {}",
                            note_preview(project, event, flats)
                        ));
                    }
                }
                NodeValue::Notes(_) | NodeValue::Rhythm(false) => {
                    lines.push(format!("  {number:>3}   Rest"))
                }
                NodeValue::Rhythm(true) => lines.push(format!("  {number:>3}   Hit")),
                NodeValue::Value(value) => {
                    let text = if stream == Some(NodeType::Values(ValueUnit::Degrees)) {
                        format!("{value:+.2} degrees")
                    } else {
                        format!("{:.1}%", value * 100.0)
                    };
                    lines.push(format!("  {number:>3}   {text}"));
                }
            }
        }
        lines
    }
}

fn note_preview(project: &Project, event: &NoteEvent, flats: bool) -> String {
    use std::fmt::Write;
    let voices = crate::editing::step_voices_sorted(project, std::slice::from_ref(event));
    let mut note = String::new();
    if event.offset > 0.0 {
        let _ = write!(
            note,
            "{}  ",
            crate::editing::format_sub_step_offset(event.offset)
        );
    }
    if !event.chord.is_empty() {
        let midi = voices.iter().map(|voice| voice.midi).collect::<Vec<_>>();
        if let Some(chord) = cadence_core::music::analyze_chord(&midi) {
            let _ = write!(note, "{} · ", chord.name_in_key(flats));
        }
    }
    let shared = event
        .chord
        .iter()
        .all(|tone| tone.velocity == event.velocity && tone.gate == event.gate);
    for (index, voice) in voices.iter().enumerate() {
        if index > 0 {
            note.push_str(" + ");
        }
        note.push_str(&voice.name_in_key(flats));
        if !shared {
            let _ = write!(
                note,
                " ({} · {})",
                voice.properties.velocity, voice.properties.gate
            );
        }
    }
    if shared {
        let _ = write!(note, " · vel {} · gate {}", event.velocity, event.gate);
    }
    if !event.condition.is_always() {
        let _ = write!(note, " · pass {}", event.condition.label());
    }
    if event.probability < 1.0 {
        let _ = write!(note, " · {:.0}% chance", event.probability * 100.0);
    }
    if event.retrigger > 1 {
        let _ = write!(note, " · ×{} retrigger", event.retrigger);
    }
    note
}

impl crate::AssetCatalogs {
    pub(crate) fn ready(&self, score: &crate::ScoreWindow) -> bool {
        self.resolved().required_issues(score).is_empty()
    }

    pub(crate) fn inspect_assets(&self, score: &crate::ScoreWindow) -> AssetsInspection {
        let required = self.resolved().required_issues(score);
        AssetsInspection {
            ready: required.is_empty(),
            issues: self.resolved().issues().to_vec(),
            required: required.into_iter().cloned().collect(),
            repair: "Choose a sample for the Voice Rack in the Sample Browser, then run Reload Project Samples from the Action Palette.",
        }
    }
}

impl NodeInspection {
    pub(crate) fn read(
        document: &Document,
        workspace: &workspace::Workspace,
        node: Option<Id>,
    ) -> Self {
        const PREVIEW_STEPS: usize = 16;
        let project = document.project();
        let selection = workspace.selection();
        let id = node.or(selection.node());
        let cursor = workspace.pattern_state().position.step();
        Self {
            node: id.and_then(|id| project.node(id).cloned()),
            period: id.and_then(|id| project.node_period(id).ok()),
            dependencies: id.and_then(|id| project.dependencies(id).ok()),
            consumers: id.map(|id| project.consumers(id)),
            preview: id.map(|id| {
                project
                    .preview_node(id, cursor as i64, PREVIEW_STEPS)
                    .map_err(|e| e.to_string())
            }),
            placement: selection
                .placement()
                .and_then(|id| workspace.arrange().block(project, id))
                .and_then(|block| block.as_play().cloned()),
            lane: selection.lane().and_then(|id| project.lane(id).cloned()),
            rack: project.rack_ref(selection.rack()).cloned(),
            scope: workspace.pattern_scope(),
            modulations: project.modulations.clone(),
            ducks: project.ducks.clone(),
            required_rack_ids: document.compiled().required_rack_ids.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Boundary;

    #[test]
    fn dependency_card_names_inputs_and_uses_one_based_musical_steps() {
        let mut app = App::new_in_memory(Project::demo(), "inspect.json".into()).unwrap();
        app.view(crate::ViewOp::SelectNode { node: 4 }).unwrap();
        app.studio(crate::StudioCommand::OpenPalette).unwrap();
        app.press_keys([crate::KeyStep::text("Inspect Node Dependencies")])
            .unwrap();
        app.press_keys(["Enter"]).unwrap();
        let frame = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "ready");
        let Some(crate::view::OverlayView::Inspect { lines, .. }) = frame.overlay else {
            panic!("expected inspect card")
        };
        let text = lines.join("\n");
        assert!(
            text.contains("Notes ← Motif") && text.contains("Degrees ← Harmony"),
            "{text}"
        );
        assert!(text.contains("Moving") && text.contains("Definition preview"));
        assert!(
            lines.iter().any(|line| line.trim().starts_with("1   D4")),
            "{text}"
        );
        assert_eq!(app.document().revision(), 0);
    }

    #[test]
    fn definition_preview_spells_chords_and_nondefault_timing_in_song_key() {
        use cadence_core::domain::{NoteGate, Velocity};
        let mut project = Project::empty();
        project.root_midi = 60;
        project.scale = cadence_core::music::named_scale("major").unwrap();
        let note = NoteEvent::degree(0, 1)
            .with_offset(0.5)
            .with_condition(StepCondition { turn: 2, every: 3 })
            .with_probability(0.25)
            .with_retrigger(2)
            .with_chord(vec![
                ChordTone {
                    pitch: Pitch::degree(3),
                    velocity: Velocity::clamped(0.5),
                    gate: NoteGate::clamped(1.25),
                },
                ChordTone {
                    pitch: Pitch::Midi(67),
                    velocity: Velocity::clamped(0.6),
                    gate: NoteGate::clamped(1.5),
                },
            ]);
        let text = note_preview(&project, &note, false);
        for field in [
            "+1/2",
            "C4",
            "E4",
            "=G4",
            "50%",
            "1.25 stp",
            "pass 2:3",
            "25% chance",
            "×2",
        ] {
            assert!(text.contains(field), "{field} absent from {text}");
        }
        let ordinary = note_preview(&project, &NoteEvent::degree(0, 1), false);
        assert_eq!(ordinary, "C4 · vel 80% · gate 0.75 stp");
    }

    #[test]
    fn definition_preview_distinguishes_degree_curves_normalized_values_and_rests() {
        let mut app = App::new_in_memory(Project::demo(), "inspect.json".into()).unwrap();
        for (node, labels) in [
            (2, ["Degree offsets", "+0.00 degrees"]),
            (7, ["Normalized values", "65.0%"]),
            (3, ["Rest", "Hit"]),
        ] {
            app.view(crate::ViewOp::SelectNode { node }).unwrap();
            let text = NodeInspection::read(app.document(), app.editor().workspace(), None)
                .format_lines(
                    app.document().project(),
                    MaterialEditScope::SharedSource,
                    None,
                )
                .join("\n");
            for label in labels {
                assert!(text.contains(label), "{label} absent from {text}");
            }
        }
    }

    #[test]
    fn live_audition_status_reports_song_bar_position_after_cue() {
        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(32).unwrap();
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 0;
        let node = project.lanes[0].placements[0].node;
        let mut app = App::new_in_memory(project, "audition-song-bar.json".into()).unwrap();

        // Cue to song bar 17 (step 256) and advance 4 steps while raw transport is still in bar 1.
        app.live(crate::LiveOp::CueSong {
            step: 16 * 16,
            play: true,
        })
        .unwrap();
        app.live(crate::LiveOp::Advance { steps: 4 }).unwrap();

        app.live(crate::LiveOp::Audition { node, length: None })
            .unwrap();
        assert!(
            app.status().contains("joins at 018.1.1"),
            "live audition must report song bar 018.1.1 (not raw transport bar 002.1.1), got: {}",
            app.status()
        );
        assert!(app.status().contains("AUDITION (LIVE)"));
    }

    #[test]
    fn preview_audition_survives_async_snapshot_race_toggles_and_clears_on_completion() {
        let mut app = App::new_in_memory(Project::demo(), "preview-race.json".into()).unwrap();
        let rack_id = app.document().project().racks[0].id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();

        // 1. Pressing A starts preview audition with the chrome badge.
        let out = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(out.audition.as_ref().is_some_and(|c| c.is_rack_note()));
        assert!(app.playback().previewing());
        assert!(app.playback().is_any_auditioning());
        assert!(app.has_pending_or_active_audition());
        assert!(app.status().contains("Audition"));
        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        assert!(fv.chrome.audition_badge.is_some());

        // 2. Async race: host notes expected_generation = 1, then pre-dispatch snapshot arrives
        //    with audition_active = false & audition_generation = 0. Must NOT wipe preview_audition!
        app.preview_enqueued(Some(1));
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: false,
            audition_generation: 0,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(app.playback().previewing());

        // 3. Engine starts playing gen 1 -> stays active.
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: true,
            audition_generation: 1,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(app.playback().previewing());

        // 4. Engine finishes natural release on gen 1 -> clears preview_audition & status banner!
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: false,
            audition_generation: 1,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(!app.playback().previewing());
        assert!(app.status().is_empty());

        // 5. Pressing A twice on the same target toggles audition off cleanly.
        app.press_keys(["A"]).unwrap();
        assert!(app.playback().previewing());
        let stop_out = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(stop_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.playback().previewing());
    }

    #[test]
    fn space_stops_preview_audition_and_a_stops_after_focus_switch() {
        let mut app = App::new_in_memory(Project::demo(), "preview-controls.json".into()).unwrap();
        let rack_id = app.document().project().racks[0].id;
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();

        // Space while stopped during active preview audition stops the preview instead of playing.
        app.press_keys(["a"]).unwrap();
        assert!(app.playback().previewing());
        let space_out = app.press_keys([" "]).unwrap().pop().unwrap();
        assert!(space_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.playback().previewing());
        assert!(!app.playback().playing());

        // Switching focus to Mixer (`4`) and pressing `a` stops active preview audition cleanly.
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.press_keys(["a"]).unwrap();
        assert!(app.playback().previewing());
        app.press_keys(["4"]).unwrap();
        let stop_out = app.press_keys(["a"]).unwrap().pop().unwrap();
        assert!(stop_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.playback().previewing());
    }

    #[test]
    fn alt_chords_do_not_preempt_picker_and_zero_bar_take_and_nan_input_scope_are_safe() {
        let io = std::sync::Arc::new(crate::MemoryHostIo::new("/virtual"));
        let mut app =
            App::new_with_host_io(Project::demo(), "modal-guards.json".into(), io.clone()).unwrap();
        // Open Mixer add picker (`4` then `c`) and send Alt+Enter / Alt+m.
        app.press_keys(["4", "c"]).unwrap();
        assert!(app.projection(&Default::default()).picker().is_some());
        app.press_keys(["Alt+Enter", "Alt+m"]).unwrap();
        assert!(
            app.projection(&Default::default()).picker().is_some(),
            "Alt chords must not preempt an open Picker modal"
        );
        app.press_keys(["Esc"]).unwrap();
        assert!(app.projection(&Default::default()).picker().is_none());

        // Zero-bar take with range marks must not underflow/panic in TakeDeckView.
        let take = cadence_core::take::Take {
            header: cadence_core::take::TakeHeader {
                take: cadence_core::take::TAKE_VERSION,
                title: app.document().project().title.to_string(),
                start_step: 0,
                active: Vec::new(),
                project: Box::new(app.document().project().clone()),
                flags: app.document().flags().clone(),
                segment: None,
                filter_grooves: Vec::new(),
            },
            events: Vec::new(),
            end_step: 0,
        };
        assert_eq!(take.bars(), 1);
        let path = PathBuf::from("empty.take.jsonl");
        io.insert_take(&path, take);
        app.session(crate::SessionOp::LoadTake { path }).unwrap();
        app.live(crate::TakeGesture::Range { start: 0, end: 2 })
            .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Take)).unwrap();
        let snap = cadence_core::runtime::AudioSnapshot {
            input: cadence_core::runtime::AudioInputTelemetry {
                status: cadence_core::runtime::AudioInputStatus::Running,
                ..cadence_core::runtime::AudioInputTelemetry::default()
            },
            input_waveform: vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 0.25],
            ..cadence_core::runtime::AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, "");
        assert!(fv.decks.iter().any(|d| d.kind == DeckKind::Take));

        // SampleDeckView sanitizes non-finite `input_waveform` values before GPU upload.
        let mut proj = Project::empty();
        proj.racks.push(cadence_core::mixer::Rack::voice(
            1,
            "Smp",
            RackPatch::default_sampler(),
        ));
        let mut smp_app = App::new_in_memory(proj, "nan-scope.json".into()).unwrap();
        smp_app
            .studio(StudioCommand::GoDeck(DeckKind::Sample))
            .unwrap();
        let fv_smp = smp_app.frame_view(&snap, "");
        let sample_deck = fv_smp
            .decks
            .iter()
            .find_map(|d| match &d.view {
                crate::view::DeckView::Sample(v) => Some(v),
                _ => None,
            })
            .expect("Sample deck must project");
        assert!(sample_deck
            .record_monitor
            .as_ref()
            .expect("record monitor present")
            .live_scope
            .iter()
            .all(|s| s.is_finite()));
    }
}
