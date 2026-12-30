//! Pattern audition (solo when stopped, layered on the launch boundary when
//! playing), off-timeline preview audition SPOT, cueing, single-note audition,
//! and unified transport observation.
use super::*;
use cadence_core::sampler::SamplePreview;
use cadence_core::timeline::Segment;

/// Identifies what off-timeline preview sound is currently active so pressing `A`
/// again on the exact same target toggles it off while moving to another preset,
/// zone, sample, or slice starts the new preview cleanly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PreviewAuditionTarget {
    RackVoiceNote {
        rack_id: Id,
        scope: RackAudition,
        preset_id: Option<crate::preset_browser::PresetIdentity>,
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

impl App {
    /// Observe a full live [`cadence_core::runtime::AudioSnapshot`]: transport position
    /// advancement, pending landing, take recording, Follow, audition completion, and
    /// edge-triggered stream health alerts.
    pub fn observe_snapshot(&mut self, snapshot: &cadence_core::runtime::AudioSnapshot) -> Outcome {
        let out = self.observe_transport(
            snapshot.absolute_step,
            snapshot.next_step,
            snapshot.playing,
            snapshot.pending,
        );
        self.observe_preview_audition(snapshot);
        self.observe_audio_health(&snapshot.health);
        self.observe_audio_recording(snapshot);
        out
    }

    fn observe_preview_audition(&mut self, snapshot: &cadence_core::runtime::AudioSnapshot) {
        if self.session_mut().observe_audition_snapshot(snapshot) {
            self.feedback_mut().finish_preview();
        }
    }

    /// Record the monotonic audio-runtime generation assigned when a preview audition
    /// request was enqueued, preventing async `observe_snapshot` races before the audio
    /// thread has polled the request.
    pub fn note_audition_generation(&mut self, generation: u32) {
        self.session_mut().note_audition_generation(generation);
    }

    /// Clear pending UI preview state when the audio host fails to enqueue an audition command.
    pub fn clear_failed_preview_audition(&mut self) {
        if self.session_mut().take_preview_audition().is_some() {
            self.feedback_mut().finish_preview();
        }
    }

    pub(crate) fn preview_audition_rack(&self) -> Option<Id> {
        match self.session().preview_audition().map(|p| &p.target) {
            Some(PreviewAuditionTarget::RackVoiceNote { rack_id, .. })
            | Some(PreviewAuditionTarget::SampleSlice { rack_id, .. }) => Some(*rack_id),
            _ => None,
        }
    }

    pub(crate) fn audition_badge(&self) -> Option<String> {
        self.session().audition_badge()
    }

    /// Stop only off-timeline preview audition (and cancel any pending async browser audition)
    /// while preserving song transport and any active pattern audition.
    pub(crate) fn stop_preview_audition(&mut self) -> Outcome {
        let out = self.stop_preview_audition_silent();
        self.set_status("Stopped audition");
        out
    }

    /// Forget the preview that is playing and any that is still loading. The engine decides how
    /// what is already sounding ends.
    pub(crate) fn forget_preview_audition(&mut self) {
        self.session_mut().clear_preview_audition();
        self.feedback_mut().finish_preview();
        self.stop_pending_browser_audition();
    }

    /// Stop off-timeline preview audition and cancel pending browser audition without
    /// clearing unrelated feedback.
    pub(crate) fn stop_preview_audition_silent(&mut self) -> Outcome {
        self.forget_preview_audition();
        Outcome {
            audition: Some(AuditionCommand::Stop),
            ..Outcome::default()
        }
    }

    /// `Space` handler: when stopped with an active preview audition, stops the preview cleanly
    /// instead of launching song playback; otherwise toggles transport play/pause normally.
    pub(crate) fn toggle_play_or_stop_preview(&mut self) -> Result<Outcome> {
        if !self.session().performance().playing && self.has_preview_audition() {
            return Ok(self.stop_preview_audition());
        }
        self.apply_play(!self.session().performance().playing)
    }

    fn install_preview_state(
        &mut self,
        target: PreviewAuditionTarget,
        badge_label: String,
        status_banner: String,
    ) {
        self.session_mut()
            .begin_preview_audition(target, badge_label);
        self.feedback_mut().preview(status_banner);
    }

    /// Explicit Sound Rack and preset-browser audition inspects one zone.
    /// A musical keyboard note uses the patch's regular layer selection.
    pub(crate) fn audition_rack_preview(&mut self, rack_id: Id) -> Result<Outcome> {
        let rack = self.voice_rack(rack_id).context("Voice Rack missing")?;
        let voice = rack.voice_patch().context("Voice patch missing")?;
        let Some(zone) = voice.zones.get(self.active_zone_index(rack_id, voice)) else {
            self.set_status(format!("{} has no zones to audition", rack.name));
            return Ok(Outcome::default());
        };
        let layered = voice.zones.len() > 1;
        let preferred = match self.assets().zone_samples(rack_id, zone) {
            state::ZoneSamples::Optional if !layered => self.project().root_midi.clamp(36, 72),
            state::ZoneSamples::Optional | state::ZoneSamples::Ready => zone.root_midi,
            state::ZoneSamples::Missing => {
                self.set_status(format!(
                    "{} has no loaded sample · choose a file in the Sample Browser",
                    zone.name
                ));
                return Ok(Outcome::default());
            }
        };
        let (midi, velocity) = zone.audition_note(preferred, if layered { 0.85 } else { 0.88 });
        let name = if layered {
            format!("zone {}", zone.name)
        } else {
            rack.name.clone()
        };
        let label = format!("{name} ({})", cadence_core::music::note_name(midi));
        let scope =
            RackAudition::Zone(std::num::NonZeroU16::new(zone.id).context("Invalid zone ID")?);
        let preset_id = self
            .overlays()
            .preset_browser()
            .and_then(|pb| pb.selected_item())
            .map(|item| item.id.clone());
        let target = PreviewAuditionTarget::RackVoiceNote {
            rack_id,
            scope,
            preset_id,
            midi,
        };
        if self
            .session()
            .preview_audition()
            .is_some_and(|p| p.target == target)
        {
            return Ok(self.stop_preview_audition());
        }
        let mut out = if self.session().performance().audition.is_some() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        self.stop_pending_browser_audition();
        let status = format!("Audition {label}");
        self.install_preview_state(target, format!("AUDITION · {label}"), status);
        out.audition = Some(AuditionCommand::RackNote {
            rack_id,
            target: scope,
            midi,
            velocity,
        });
        Ok(out)
    }

    /// Toggle an off-timeline sample/slice preview (used by Sample Deck and Sample Browser).
    pub(crate) fn toggle_sample_preview(
        &mut self,
        target: PreviewAuditionTarget,
        spec: SamplePreview,
        label: String,
    ) -> Result<Outcome> {
        if self
            .session()
            .preview_audition()
            .is_some_and(|p| p.target == target)
        {
            return Ok(self.stop_preview_audition());
        }
        self.start_sample_preview(target, spec, label)
    }

    /// Start an off-timeline sample/slice preview unconditionally (e.g., async decode completion).
    pub(crate) fn start_sample_preview(
        &mut self,
        target: PreviewAuditionTarget,
        spec: SamplePreview,
        label: String,
    ) -> Result<Outcome> {
        let mut out = if self.session().performance().audition.is_some() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        self.stop_pending_browser_audition();
        let status = format!("Auditioning {label}");
        self.install_preview_state(target, format!("AUDITION · {label}"), status);
        out.audition = Some(AuditionCommand::Sample(spec));
        Ok(out)
    }

    /// Toggle an off-timeline Rack patch preview (used by Workflow preset audition).
    pub(crate) fn toggle_rack_preview(
        &mut self,
        target: PreviewAuditionTarget,
        patch: RackPatch,
        midi: u8,
        velocity: f32,
        label: String,
    ) -> Result<Outcome> {
        if self
            .session()
            .preview_audition()
            .is_some_and(|p| p.target == target)
            || self.assets().pending_preset() == Some(&target)
        {
            return Ok(self.stop_preview_audition());
        }
        let mut out = self.stop_preview_audition_silent();
        let owner = self.overlay_stamp().context("Sound Rack chooser closed")?;
        let note = state::PresetNote {
            target,
            label,
            patch,
            midi,
            velocity,
        };
        let owners = self.owners();
        match owners.assets.begin_preset(owner, note, owners.io) {
            Ok(()) => out.merge(self.poll_rack_preview()?),
            Err(error) => self.show_preset_error(error),
        }
        Ok(out)
    }

    fn show_preset_error(&mut self, error: anyhow::Error) {
        self.assets_mut().cancel_sample_selection();
        let message = format!("Cannot preview preset · {error:#}");
        if let Some(draft) = self.overlays_mut().workflow_mut() {
            draft.set_error(message.clone());
        }
        self.set_status(message);
    }

    pub(crate) fn poll_rack_preview(&mut self) -> Result<Outcome> {
        let owner = self.overlay_stamp();
        let owners = self.owners();
        let (note, samples) = match owners.assets.poll_preset(owner, owners.io) {
            Ok(Some(ready)) => ready,
            Ok(None) => return Ok(Outcome::default()),
            Err(error) => {
                self.show_preset_error(error);
                return Ok(Outcome::default());
            }
        };
        let mut out = if self.session().performance().audition.is_some() {
            self.stop_audition()?
        } else {
            Outcome::default()
        };
        let state::PresetNote {
            label,
            target,
            patch,
            midi,
            velocity,
        } = note;
        self.install_preview_state(
            target,
            format!("AUDITION · {label}"),
            format!("Audition {label}"),
        );
        out.audition = Some(AuditionCommand::Rack {
            patch,
            samples,
            midi,
            velocity,
        });
        Ok(out)
    }

    /// Fire a transient note audition (during step editing or fallback Jam without racks)
    /// while keeping `preview_audition` synchronized without overwriting the caller's edit status.
    pub(crate) fn start_transient_note_audition(
        &mut self,
        out: &mut Outcome,
        rack_id: Option<Id>,
        midi: u8,
        velocity: f32,
    ) {
        self.stop_pending_browser_audition();
        if let Some(id) = rack_id {
            let name = self
                .rack(id)
                .map_or_else(|| format!("Rack #{id}"), |r| r.name.clone());
            self.install_preview_state(
                PreviewAuditionTarget::RackVoiceNote {
                    rack_id: id,
                    scope: RackAudition::Note,
                    preset_id: None,
                    midi,
                },
                format!(
                    "AUDITION · {name} ({})",
                    cadence_core::music::note_name(midi)
                ),
                String::new(),
            );
            out.audition = Some(AuditionCommand::RackNote {
                rack_id: id,
                target: RackAudition::Note,
                midi,
                velocity,
            });
        } else {
            self.install_preview_state(
                PreviewAuditionTarget::RackNote { midi },
                format!("AUDITION · {}", cadence_core::music::note_name(midi)),
                String::new(),
            );
            out.audition = Some(AuditionCommand::Rack {
                patch: self.session().preview_patch(),
                samples: Vec::new(),
                midi,
                velocity,
            });
        }
    }

    /// The engine's transport each frame. Lands pending changes, records takes,
    /// keeps the ring ahead of the playhead, and updates Follow observation.
    pub fn observe_transport(
        &mut self,
        step: u64,
        next_step: u64,
        playing: bool,
        pending: bool,
    ) -> Outcome {
        if pending {
            return Outcome::default();
        }
        let was_playing = self.session().performance().playing;
        self.session_mut().set_clock(step, next_step, playing);
        let landed = self.session_mut().land_due();
        self.describe_landed(landed);
        self.session_mut().advance_take(next_step);
        self.sync_arrange_viewport();
        let mut out = Outcome::default();
        if playing {
            match self.grow_active_keeps() {
                Ok(grew) => out.changed |= grew,
                Err(error) => self.set_status(format!("Could not extend kept passage · {error:#}")),
            }
        }
        if was_playing && !playing && !self.is_solo_auditioning() {
            let song_len = self.doc().project().arrangement_steps() as u64;
            if self
                .session()
                .performance()
                .timeline()
                .stop_at(next_step, song_len)
                .is_some_and(|stop| next_step >= stop)
            {
                self.session_mut().end_growth();
                match self.finish_active_take() {
                    Ok(recording) => recording.add_to(self.feedback_mut()),
                    Err(error) => {
                        self.set_status(format!("Take could not be finalized · {error:#}"));
                    }
                }
            }
        }
        if self.session().performance().needs_extension() {
            match self.refresh_audio() {
                Ok(()) => out.changed = true,
                Err(error) => self.set_status(format!("Live: {error:#}")),
            }
        }
        self.observe_follow(step);
        out
    }

    pub(super) fn observe_follow(&mut self, step: u64) {
        if self.session().follow().active() {
            let visible_bars = self.arrange_visible_bars();
            let _ = self.arrange_view_page(step, visible_bars);
        }
        if self.session().follow().active()
            && self.active_canvas() == Workspace::Pattern
            && !self.deck_zoomed()
        {
            if let Some(request) = self.playback_request(step) {
                let owners = self.owners();
                owners.session.observe_follow(owners.doc, step, request);
            }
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
/// and [`Action::InspectArrangementEvent`].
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

impl App {
    pub fn inspect_assets(&self) -> AssetsInspection {
        AssetsInspection {
            ready: self.ready(),
            issues: self.sample_issues().to_vec(),
            required: self.required_sample_issues().into_iter().cloned().collect(),
            repair: "Choose a sample for the Voice Rack in the Sample Browser, then run Reload Project Samples from the Action Palette.",
        }
    }

    pub fn inspect(&self, node: Option<Id>) -> NodeInspection {
        let id = node.or(self.selected_node());
        let material = id.and_then(|id| self.node(id).cloned());
        let preview = id.map(|id| {
            self.doc()
                .project()
                .preview_node(id, self.cursor() as i64, 16)
                .map_err(|e| e.to_string())
        });
        NodeInspection {
            node: material,
            period: id.and_then(|id| self.doc().project().node_period(id).ok()),
            dependencies: id.and_then(|id| self.doc().project().dependencies(id).ok()),
            consumers: id.map(|id| self.consumers(id)),
            preview,
            placement: self
                .selected_placement()
                .and_then(|id| self.placement(id).map(|(_, p)| p.clone())),
            lane: self.selected_lane().and_then(|id| self.lane(id).cloned()),
            rack: self.selected_rack_object().cloned(),
            scope: self.workspace().pattern_scope(),
            modulations: self.doc().project().modulations.clone(),
            ducks: self.doc().project().ducks.clone(),
            required_rack_ids: self.doc().compiled().required_rack_ids().to_vec(),
        }
    }

    /// Cue song step `step` (preserving active overrides and ringing voices/tails).
    pub(super) fn cue_song(&mut self, step: usize, play: bool) -> Result<Outcome> {
        self.cue_song_with_region(step, play, None)
    }

    /// Cue song step `step` while optionally preserving an active loop `region` (`(start, len)`).
    pub(super) fn cue_song_with_region(
        &mut self,
        step: usize,
        play: bool,
        region: Option<(u64, u64)>,
    ) -> Result<Outcome> {
        ensure!(
            step < self.doc().project().arrangement_steps(),
            "Song step out of range"
        );
        let mut out = Outcome::default();
        if self.is_solo_auditioning() {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
        }
        let playing = play || self.session().performance().playing;
        let now = self.session().performance().next_step;
        let segment = Segment::new(now, step as u64, region, self.end_rule());
        if playing {
            let owners = self.owners();
            owners
                .session
                .cue_for_playback(owners.doc, segment, "cue", owners.io)?;
        } else {
            let owners = self.owners();
            owners
                .session
                .replace_timeline(owners.doc, segment, "cue")?;
        }
        out.merge(self.release_held());
        self.session_mut().set_clock(now, now, playing);
        out.changed = true;
        out.transport.push(TransportIntent::Seek { step: now });
        out.transport.push(TransportIntent::Play { playing });
        let pos = self.doc().project().bar_map().format_pos(step as u64);
        self.set_status(format!("Cued {pos} · Score cursor unchanged"));
        Ok(out)
    }

    /// Verify that all sample buffers referenced by `rack_id` (across every
    /// `Sampler` module in every `RackZone`) are assigned, loaded, and ready.
    pub(crate) fn rack_samples_ready(&self, rack_id: Id) -> Result<()> {
        let Some(rack) = self.rack(rack_id) else {
            return Ok(());
        };
        let Some(voice) = rack.voice_patch() else {
            return Ok(());
        };
        let zone_count = voice.zones.len();
        for (zone_id, zone, mod_id, smp) in voice.sampler_modules() {
            if smp.path.is_none() {
                if zone_count <= 1 {
                    bail!(
                        "Rack '{}' has no sample assigned · choose a WAV in the Sample Browser",
                        rack.name
                    );
                }
                bail!(
                    "Rack '{}' zone '{}' has no sample assigned · choose a WAV in the Sample Browser",
                    rack.name,
                    zone.name
                );
            }
            let key = module_sample_key(rack_id, zone_id, mod_id);
            ensure!(
                self.rack_sample(key).is_some(),
                "Rack '{}' zone '{}' sample is unavailable",
                rack.name,
                zone.name
            );
        }
        Ok(())
    }

    /// Audition a note node in context using the active Voice Rack.
    pub(super) fn start_audition(&mut self, node: Id, length: Option<usize>) -> Result<Outcome> {
        let rack = self
            .active_voice_rack_id()
            .filter(|id| self.voice_rack(*id).is_some())
            .unwrap_or(AUDITION_RACK_ID);
        self.start_audition_on(node, rack, length)
    }

    /// Audition a note node through an explicit `rack` ID:
    /// - Stopped: plays alone from step 0 with transport parked, restoring on stop.
    /// - Playing: joins over the live mix on the launch boundary without
    ///   disturbing any other rack, take, or override.
    pub(super) fn start_audition_on(
        &mut self,
        node: Id,
        rack: Id,
        length: Option<usize>,
    ) -> Result<Outcome> {
        ensure!(
            self.doc().project().node_type(node)? == NodeType::Notes,
            "Rhythm/value sources need a note-producing derivation to audition"
        );
        let period = self.node_period(node);
        let length = length.unwrap_or(period.min(material::MAX_LITERAL_STEPS));
        ensure!(
            (1..=material::MAX_LITERAL_STEPS).contains(&length),
            "Audition range must be 1..1024 steps"
        );
        self.rack_samples_ready(rack)?;
        self.stop_pending_browser_audition();
        if !self.session().performance().playing || self.is_solo_auditioning() {
            let owners = self.owners();
            owners.session.start_score_audition(
                owners.doc,
                Audition {
                    node,
                    rack,
                    anchor: 0,
                    length,
                    solo: true,
                },
            )?;
            self.set_status(format!("AUDITION (SOLO) · {length} steps"));
            let mut out = self.release_held();
            out.changed = true;
            out.audition = Some(AuditionCommand::Stop);
            out.transport.push(TransportIntent::Seek { step: 0 });
            out.transport.push(TransportIntent::Play { playing: true });
            Ok(out)
        } else {
            let anchor = self
                .session()
                .performance()
                .boundary(self.doc().project(), self.doc().project().timing.launch)?;
            let owners = self.owners();
            owners.session.start_score_audition(
                owners.doc,
                Audition {
                    node,
                    rack,
                    anchor,
                    length,
                    solo: false,
                },
            )?;
            self.set_status(format!(
                "AUDITION (LIVE) · {length} steps · joins at {}",
                self.transport_step_position_label(anchor)
            ));
            Ok(Outcome {
                changed: true,
                audition: Some(AuditionCommand::Stop),
                ..Outcome::default()
            })
        }
    }

    pub(super) fn stop_audition(&mut self) -> Result<Outcome> {
        self.stop_pending_browser_audition();
        let had_preview = self.session_mut().take_preview_audition().is_some();
        let owners = self.owners();
        let Some(aud) = owners.session.stop_score_audition(owners.doc)? else {
            if had_preview {
                self.set_status("Stopped audition");
                return Ok(Outcome {
                    audition: Some(AuditionCommand::Stop),
                    ..Outcome::default()
                });
            }
            return Ok(Outcome::default());
        };
        let mut out = self.release_held();
        out.audition = Some(AuditionCommand::Stop);
        if aud.solo {
            let step = self.transport_step();
            out.changed = true;
            out.transport.push(TransportIntent::Play { playing: false });
            out.transport.push(TransportIntent::Seek { step });
            self.set_status("Stopped audition · returned to song");
        } else {
            out.changed = true;
            self.set_status("Stopped audition · live playback continues");
        }
        Ok(out)
    }

    /// Re-validate an active audition after a document edit or undo/redo; stop
    /// cleanly if its node or sample disappeared.
    pub(super) fn validate_active_audition(&mut self, out: &mut Outcome) -> Result<()> {
        let Some(aud) = self.session().performance().audition else {
            return Ok(());
        };
        let node_ok = self
            .doc()
            .project()
            .node_type(aud.node)
            .is_ok_and(|t| t == NodeType::Notes);
        let rack_ok = if self.voice_rack(aud.rack).is_some() {
            self.rack_samples_ready(aud.rack).is_ok()
        } else {
            aud.rack == AUDITION_RACK_ID
        };
        if !node_ok || !rack_ok {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
            self.set_status("Edit applied · audition ended");
        }
        Ok(())
    }

    pub(super) fn audition_current(&mut self) -> Result<Outcome> {
        let events = self.current_notes()?;
        if events.is_empty() {
            return Ok(Outcome::default());
        }
        let voices = crate::editing::step_voices_sorted(self.doc().project(), &events);
        let Some(voice) = voices.get(self.note_voice()).or_else(|| voices.first()) else {
            return Ok(Outcome::default());
        };
        let (midi, velocity) = (voice.midi, voice.properties.velocity.as_f32());
        let rack_id = self.selected_voice_rack_id();
        if let Some(id) = rack_id {
            self.rack_samples_ready(id)?;
        }
        let mut out = Outcome::default();
        self.start_transient_note_audition(&mut out, rack_id, midi, velocity);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Boundary;

    #[test]
    fn dependency_card_names_inputs_and_uses_one_based_musical_steps() {
        let mut app = App::new_in_memory(Project::demo(), "inspect.json".into()).unwrap();
        app.apply(Action::SelectNode { node: 4 }).unwrap();
        app.open_palette_view("Inspect Node Dependencies");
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
        assert_eq!(app.revision(), 0);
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
            app.apply(Action::SelectNode { node }).unwrap();
            let text = app.inspect_overlay_lines().join("\n");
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
        let rack = project.lanes[0].rack;
        let mut app = App::new_in_memory(project, "audition-song-bar.json".into()).unwrap();

        // Cue to song bar 17 (step 256) and advance 4 steps while raw transport is still in bar 1.
        app.apply(Action::CueSong {
            step: 16 * 16,
            play: true,
        })
        .unwrap();
        app.advance(4);

        app.start_audition_on(node, rack, None).unwrap();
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
        let rack_id = app.project().racks[0].id;
        app.open_rack(RackRef::Rack(rack_id)).unwrap();

        // 1. Pressing A starts preview audition with the chrome badge.
        let out = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(out.audition.as_ref().is_some_and(|c| c.is_rack_note()));
        assert!(app.has_preview_audition());
        assert!(app.is_any_auditioning());
        assert!(app.has_pending_or_active_audition());
        assert!(app.status().contains("Audition"));
        let fv = app.frame_view(&cadence_core::runtime::AudioSnapshot::default(), "");
        assert!(fv.chrome.audition_badge.is_some());

        // 2. Async race: host notes expected_generation = 1, then pre-dispatch snapshot arrives
        //    with audition_active = false & audition_generation = 0. Must NOT wipe preview_audition!
        app.note_audition_generation(1);
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: false,
            audition_generation: 0,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(app.has_preview_audition());

        // 3. Engine starts playing gen 1 -> stays active.
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: true,
            audition_generation: 1,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(app.has_preview_audition());

        // 4. Engine finishes natural release on gen 1 -> clears preview_audition & status banner!
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            audition_active: false,
            audition_generation: 1,
            ..cadence_core::runtime::AudioSnapshot::default()
        });
        assert!(!app.has_preview_audition());
        assert!(app.status().is_empty());

        // 5. Pressing A twice on the same target toggles audition off cleanly.
        app.press_keys(["A"]).unwrap();
        assert!(app.has_preview_audition());
        let stop_out = app.press_keys(["A"]).unwrap().pop().unwrap();
        assert!(stop_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.has_preview_audition());
    }

    #[test]
    fn space_stops_preview_audition_and_a_stops_after_focus_switch() {
        let mut app = App::new_in_memory(Project::demo(), "preview-controls.json".into()).unwrap();
        let rack_id = app.project().racks[0].id;
        app.open_rack(RackRef::Rack(rack_id)).unwrap();

        // Space while stopped during active preview audition stops the preview instead of playing.
        app.press_keys(["a"]).unwrap();
        assert!(app.has_preview_audition());
        let space_out = app.press_keys([" "]).unwrap().pop().unwrap();
        assert!(space_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.has_preview_audition());
        assert!(!app.playing());

        // Switching focus to Mixer (`4`) and pressing `a` stops active preview audition cleanly.
        app.open_rack(RackRef::Rack(rack_id)).unwrap();
        app.press_keys(["a"]).unwrap();
        assert!(app.has_preview_audition());
        app.press_keys(["4"]).unwrap();
        let stop_out = app.press_keys(["a"]).unwrap().pop().unwrap();
        assert!(stop_out.audition.as_ref().is_some_and(|c| c.is_stop()));
        assert!(!app.has_preview_audition());
    }

    #[test]
    fn alt_chords_do_not_preempt_picker_and_zero_bar_take_and_nan_input_scope_are_safe() {
        let mut app = App::new_in_memory(Project::demo(), "modal-guards.json".into()).unwrap();
        // Open Mixer add picker (`4` then `c`) and send Alt+Enter / Alt+m.
        app.press_keys(["4", "c"]).unwrap();
        assert!(app.picker_view().is_some());
        app.press_keys(["Alt+Enter", "Alt+m"]).unwrap();
        assert!(
            app.picker_view().is_some(),
            "Alt chords must not preempt an open Picker modal"
        );
        app.press_keys(["Esc"]).unwrap();
        assert!(app.picker_view().is_none());

        // Zero-bar take with range marks must not underflow/panic in TakeDeckView.
        let take = cadence_core::take::Take {
            header: cadence_core::take::TakeHeader {
                take: cadence_core::take::TAKE_VERSION,
                title: app.project().title.to_string(),
                start_step: 0,
                active: Vec::new(),
                project: Box::new(app.project().clone()),
                flags: app.flags().clone(),
                segment: None,
            },
            events: Vec::new(),
            end_step: 0,
        };
        assert_eq!(take.bars(), 1);
        app.session_mut().load_take(take, None);
        app.session_mut().select_take_range(0, 2, 3);
        app.open_deck(DeckKind::Take).unwrap();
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
        smp_app.open_deck(DeckKind::Sample).unwrap();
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
