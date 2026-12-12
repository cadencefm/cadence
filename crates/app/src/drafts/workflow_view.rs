//! Default naming, view projection, and shortcut tests for `WorkflowDraft`.
use super::form::{
    is_name, parse_section_feel, parse_section_key, parse_section_tempo,
    parse_section_time_signature, unique_name, DraftCandidate, DraftField, DraftFieldView,
    DraftView,
};
use super::plan::WorkflowKind;
use super::workflow::{
    BounceActionChoice, BounceScopeKind, BounceTargetKind, KitSourceChoice, ModTargetNode,
    RecordActionChoice, RefChoice, SamplerSourceChoice, WorkflowDraft,
};
use cadence_core::material::{PhaseMode, Project, MAX_NAME_LEN};
use cadence_core::mixer::{RackRef, RackRole, MAX_MIXER_NAME_LEN};
use cadence_core::music::{note_name, scale_label};
use cadence_core::params::{ConductorSlotParam, ParamRef};
use cadence_core::rack::RackTemplate;

pub(super) fn rack_display_name(project: &Project, rack: RackRef) -> String {
    match rack {
        RackRef::Master => "Master".into(),
        RackRef::Rack(id) => project
            .rack(id)
            .map_or_else(|| format!("Missing #{id}"), |r| r.name.clone()),
    }
}

impl super::workflow::BounceRecordForm {
    pub(super) fn length_label(&self) -> String {
        match self.recording_length() {
            Ok(None) if self.record_mode == crate::recording::RecordingMode::Free => {
                "Manual stop".into()
            }
            Ok(None) => "Open / Loop".into(),
            Ok(Some(1)) => "1 bar".into(),
            Ok(Some(count)) => format!("{count} bars"),
            Err(_) => self.record_bars.trim().to_owned(),
        }
    }
}

impl BounceActionChoice {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::BounceNow => "Bounce now",
            Self::EditScope => "Change scope",
            Self::EditRange => "Edit bar range",
            Self::EditTarget => "Change target",
            Self::EditName => "Edit name",
            Self::EditCreateLane => "Arrange lane",
        }
    }
}

impl RecordActionChoice {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::RecordNow => "Record now",
            Self::EditMode => "Timing mode",
            Self::EditBars => "Length (bars)",
            Self::EditTarget => "Change target",
            Self::EditName => "Edit name",
            Self::EditArrange => "Place in Arrange",
        }
    }
}

impl WorkflowDraft {
    pub(super) fn name_default(&self, project: &Project, field: DraftField) -> String {
        let base = self.lane_name(project);
        match field {
            DraftField::RackName => unique_name(
                if self.kind == WorkflowKind::PlacedLane {
                    &self.name
                } else {
                    &base
                },
                project.racks.iter().map(|r| r.name.as_str()),
                MAX_MIXER_NAME_LEN,
            ),
            DraftField::ReturnName => unique_name(
                "Return",
                project.racks.iter().map(|r| r.name.as_str()),
                MAX_MIXER_NAME_LEN,
            ),
            DraftField::LaneName => unique_name(
                &self.name,
                project.lanes.iter().map(|l| l.name.as_str()),
                MAX_NAME_LEN,
            ),
            _ => self.name.clone(),
        }
    }

    pub(super) fn lane_name(&self, project: &Project) -> String {
        if self.kind == WorkflowKind::Place {
            let lane_name = self.placement().map_or("", |p| p.lane_name.as_str());
            if lane_name.is_empty() {
                unique_name(
                    &self.name,
                    project.lanes.iter().map(|l| l.name.as_str()),
                    MAX_NAME_LEN,
                )
            } else {
                lane_name.to_string()
            }
        } else {
            self.name.clone()
        }
    }

    pub(super) fn rack_name(&self, project: &Project) -> String {
        let name = self.sound().map_or("", |s| s.rack_name.as_str());
        if self.kind == WorkflowKind::Rack {
            self.name.clone()
        } else if name.is_empty() {
            unique_name(
                &self.lane_name(project),
                project.racks.iter().map(|r| r.name.as_str()),
                MAX_MIXER_NAME_LEN,
            )
        } else {
            name.to_string()
        }
    }

    pub(super) fn named_text(&self, project: &Project, field: DraftField) -> String {
        let value = match field {
            DraftField::RackName => self.sound().map_or("", |s| s.rack_name.as_str()),
            DraftField::ReturnName => self.mixer().map_or("", |m| m.return_name.as_str()),
            DraftField::LaneName => self.placement().map_or("", |p| p.lane_name.as_str()),
            _ => self.name.as_str(),
        };
        if value.is_empty() {
            self.name_default(project, field)
        } else {
            value.to_string()
        }
    }

    pub fn view(&self, project: &Project) -> DraftView {
        let choices = self.choices(project, self.field);
        let selected = self.selected_index(self.field, &choices);
        let mut summary = match self.kind {
            WorkflowKind::Rack => format!(
                "{} → {} · new Sound Rack, one transaction",
                self.rack_name(project),
                self.field_value(project, DraftField::RackOutput)
            ),
            WorkflowKind::Lane => {
                let transpose = self.placement().map_or("0", |p| p.voice_transpose.as_str());
                let dynamics = self
                    .placement()
                    .map_or("100%", |p| p.voice_dynamics.as_str());
                format!(
                    "Lane '{}' → {} · transpose {} · dyn {}",
                    self.name,
                    self.field_value(project, DraftField::Rack),
                    transpose,
                    dynamics,
                )
            }
            WorkflowKind::EditLaunchable { lane, node } => {
                let l_name = project.lane(lane).map_or("Lane", |l| l.name.as_str());
                let n_name = project
                    .node(node)
                    .map_or_else(|| "Node".to_string(), |n| n.display_name());
                let phase = self.placement().map_or(PhaseMode::Song, |p| p.phase);
                let offset = self
                    .placement()
                    .and_then(|p| p.offset.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                format!(
                    "Launch '{n_name}' on '{l_name}' · {:?} {:+} steps",
                    phase, offset
                )
            }
            WorkflowKind::FreezeNode(id) => {
                let src = project
                    .node(id)
                    .map_or_else(|| "Node".to_string(), |n| n.display_name());
                let node_len = self.placement().map_or("16", |p| p.node_length.as_str());
                let start = self.start_text().unwrap_or("1");
                format!(
                    "Freeze '{src}' → literal '{}' ({node_len} steps from {start})",
                    self.name
                )
            }
            WorkflowKind::Place => {
                let start = self.start_text().unwrap_or("1");
                let duration = self.duration_text().unwrap_or("1");
                let phase = self.placement().map_or(PhaseMode::Song, |p| p.phase);
                let offset = self
                    .placement()
                    .and_then(|p| p.offset.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                format!(
                    "{} → {} · start {start} · length {duration} · {:?} {:+} steps",
                    self.field_value(project, DraftField::Node),
                    self.field_value(project, DraftField::Lane),
                    phase,
                    offset
                )
            }
            WorkflowKind::PlacedLane => {
                let start = self.start_text().unwrap_or("1");
                let duration = self.duration_text().unwrap_or("1");
                let phase = self.placement().map_or(PhaseMode::Song, |p| p.phase);
                let offset = self
                    .placement()
                    .and_then(|p| p.offset.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                format!(
                    "{} ({}) on lane '{}' · start {start} · length {duration} · {:?} {:+} steps",
                    self.field_value(project, DraftField::Node),
                    self.field_value(project, DraftField::Rack),
                    self.name,
                    phase,
                    offset
                )
            }
            WorkflowKind::Section | WorkflowKind::EditSection(_) => {
                let mut extras = Vec::new();
                if let Some(section) = self.section() {
                    if let Ok(Some(k)) = parse_section_key(
                        &section.key,
                        &project.scale,
                        section.key_custom_scale.as_deref(),
                    ) {
                        extras.push(format!(
                            "{} {}",
                            note_name(k.root_midi),
                            scale_label(&k.scale)
                        ));
                    }
                    if let Some(n) = section.harmony.and_then(|id| project.node(id)) {
                        extras.push(format!("follows {}", n.display_name()));
                    }
                    if let Ok(Some(bpm)) = parse_section_tempo(&section.tempo) {
                        extras.push(ConductorSlotParam::Tempo.format_native(bpm as f32));
                    }
                    if let Ok(Some(feel)) = parse_section_feel(&section.feel) {
                        if feel <= 0.0001 {
                            extras.push("straight".into());
                        } else {
                            extras.push(format!("swing {:.0}%", feel * 100.0));
                        }
                    }
                    if let Ok(Some(ts)) = parse_section_time_signature(&section.time_signature) {
                        extras.push(ts.label());
                    }
                }
                let suffix = if extras.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", extras.join(" · "))
                };
                format!(
                    "Section {} · start {} · length {}{suffix} · jump with {}",
                    self.name,
                    self.start_text().unwrap_or("1"),
                    self.duration_text().unwrap_or("1"),
                    crate::commands::performance::sections(crate::KeyModifiers::ALT)
                )
            }
            WorkflowKind::BusRack => {
                let role = self.mixer().map_or(RackRole::Bus, |m| m.rack_role);
                let out = self.output().copied().unwrap_or(RackRef::Master);
                format!(
                    "{} Rack '{}' → {}",
                    role.label(),
                    self.name,
                    if role == RackRole::Return {
                        "Master".into()
                    } else {
                        rack_display_name(project, out)
                    }
                )
            }
            WorkflowKind::Effect => format!(
                "Add {} onto {}",
                self.mixer().map_or("eq", |m| m.effect_kind),
                rack_display_name(
                    project,
                    self.mixer().map_or(RackRef::Master, |m| m.effect_rack)
                )
            ),
            WorkflowKind::Send => format!(
                "{} → {} @ {}",
                self.field_value(project, DraftField::SendSource),
                self.field_value(project, DraftField::SendTarget),
                self.mixer().map_or("30%", |m| m.send_amount.as_str())
            ),
            WorkflowKind::Duck | WorkflowKind::EditDuck(_) => format!(
                "Duck '{}' · {} → {} · {} / {}",
                self.name,
                self.field_value(project, DraftField::DuckSource),
                rack_display_name(
                    project,
                    self.mixer().map_or(RackRef::Master, |m| m.duck_target)
                ),
                self.mixer().map_or("50%", |m| m.duck_depth.as_str()),
                self.mixer().map_or("160ms", |m| m.duck_recovery.as_str())
            ),
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => format!(
                "Mod '{}' · {} → {} ({})",
                self.named_text(project, DraftField::Name),
                self.field_value(project, DraftField::ModNode),
                self.field_value(project, DraftField::ModTarget),
                self.field_value(project, DraftField::ModParam),
            ),
            WorkflowKind::ZoneImportFolder(id) => format!(
                "Import audio folder into {} zones · {}",
                project.rack(id).map_or("Rack", |r| r.name.as_str()),
                self.field_value(project, DraftField::SampleFolder)
            ),
            WorkflowKind::SavePreset(id) => format!(
                "Save '{}' ({}) preset from {}",
                self.name.trim(),
                self.sound().map_or("Synth", |s| s.preset_category),
                project.rack(id).map_or("Rack", |r| r.name.as_str()),
            ),
            WorkflowKind::Bounce => format!(
                "Bounce {} → {}{}",
                self.bounce_scope_summary(project),
                self.bounce_target_summary(project),
                if self.capture().is_some_and(|c| c.create_lane) {
                    " · +Arrange lane"
                } else {
                    ""
                }
            ),
            WorkflowKind::Record => format!(
                "Record {} → {}{}",
                self.capture()
                    .map_or("Quantized", |c| c.record_mode.label()),
                self.bounce_target_summary(project),
                if self.capture().is_some_and(|c| c.create_lane) {
                    " · +Arrange clip"
                } else {
                    ""
                }
            ),
        };
        if self.field == DraftField::Sample {
            summary = format!(
                "Assign selected sample to {} only when this complete draft is accepted",
                self.rack_name(project)
            );
        }
        let preview_node = match self.kind {
            WorkflowKind::Place | WorkflowKind::PlacedLane => {
                match self.placement().and_then(|p| p.node) {
                    Some(RefChoice::Existing(id)) => Some(id),
                    _ => None,
                }
            }
            WorkflowKind::FreezeNode(id) => Some(id),
            WorkflowKind::Modulation | WorkflowKind::EditModulation(_) => {
                match self.modulation().and_then(|m| m.node) {
                    Some(RefChoice::Existing(id)) => Some(id),
                    _ => None,
                }
            }
            _ => None,
        };
        let preview = preview_node
            .and_then(|id| {
                project.node(id).map(|n| {
                    vec![format!(
                        "Material: {} · {} steps",
                        n.display_name(),
                        project.node_period(id).unwrap_or(0)
                    )]
                })
            })
            .unwrap_or_default();
        let candidates: Vec<DraftCandidate> = choices.into_iter().map(|c| c.view).collect();
        DraftView {
            title: self.kind.title().into(),
            fields: self
                .fields()
                .into_iter()
                .map(|field| DraftFieldView {
                    label: self.field_label(field).into(),
                    value: self.field_value(project, field),
                    active: field == self.field,
                })
                .collect(),
            field: self.field,
            field_label: self.field_label(self.field).into(),
            input: self.field.workflow_input_kind(),
            text: self.text().unwrap_or("").into(),
            replace_on_type: self.input.replace_on_type,
            query: self.input.query.clone(),
            searching: self.input.searching,
            selected,
            candidates,
            scroll_offset: None,
            summary,
            preview,
            error: self.input.error.clone(),
            can_commit: true,
        }
    }

    pub(super) fn bounce_scope_summary(&self, project: &Project) -> String {
        let Some(capture) = self.capture() else {
            return "Range".into();
        };
        match capture.scope_kind {
            BounceScopeKind::Lane => capture
                .lane
                .and_then(|id| project.lane(id))
                .map_or_else(|| "Lane".into(), |l| format!("Lane '{}'", l.name)),
            BounceScopeKind::Node => capture
                .node
                .and_then(|id| project.node(id))
                .map_or_else(|| "Node".into(), |n| format!("Node '{}'", n.display_name())),
            BounceScopeKind::Range => format!("Bars {}", capture.range),
        }
    }

    pub(super) fn bounce_target_summary(&self, project: &Project) -> String {
        let Some(capture) = self.capture() else {
            return "New Sampler".into();
        };
        match capture.target_kind {
            BounceTargetKind::NewSampler => "New Sampler".into(),
            BounceTargetKind::ReplaceZone => capture
                .zone_rack
                .and_then(|id| project.voice_rack(id))
                .and_then(|rack| Some((rack, rack.voice_patch()?.zone(capture.zone_id?)?)))
                .map_or_else(
                    || "Choose a zone".into(),
                    |(r, z)| format!("Replace {} · z{} {}", r.name, z.id, z.name),
                ),
            BounceTargetKind::NewZoneMidi => {
                let rname = capture
                    .zone_rack
                    .and_then(|id| project.rack(id))
                    .map_or("Rack", |r| r.name.as_str());
                format!("New Zone {rname} @ {}", capture.zone_midi)
            }
        }
    }

    fn field_value(&self, project: &Project, field: DraftField) -> String {
        if field == DraftField::Name
            && matches!(self.kind, WorkflowKind::Bounce | WorkflowKind::Record)
        {
            return if self.name.trim().is_empty() {
                "Auto".into()
            } else {
                self.name.clone()
            };
        }
        if is_name(field) {
            return self.named_text(project, field);
        }
        match field {
            DraftField::NodeLength => format!(
                "{} steps",
                self.placement().map_or("16", |p| p.node_length.as_str())
            ),
            DraftField::VoiceTranspose => format!(
                "{} st",
                self.placement().map_or("0", |p| p.voice_transpose.as_str())
            ),
            DraftField::VoiceDynamics => self
                .placement()
                .map_or_else(|| "100%".into(), |p| p.voice_dynamics.clone()),
            DraftField::Start => self.start_text().unwrap_or("1").to_string(),
            DraftField::Duration => self.duration_text().unwrap_or("1").to_string(),
            DraftField::SectionKey => {
                let key = self.section().map_or("", |s| s.key.as_str());
                if key.trim().is_empty() {
                    format!(
                        "Song ({} {})",
                        note_name(project.root_midi),
                        scale_label(&project.scale)
                    )
                } else {
                    key.to_string()
                }
            }
            DraftField::SectionHarmony => self
                .section()
                .and_then(|s| s.harmony)
                .and_then(|id| project.node(id))
                .map_or_else(|| "None (Song)".into(), |n| n.display_name()),
            DraftField::SectionTempo => {
                let tempo = self.section().map_or("", |s| s.tempo.as_str());
                if tempo.trim().is_empty() {
                    format!(
                        "Song ({})",
                        ConductorSlotParam::Tempo.format_native(project.bpm.as_f32())
                    )
                } else {
                    tempo.to_string()
                }
            }
            DraftField::SectionFeel => {
                let feel = self.section().map_or("", |s| s.feel.as_str());
                if feel.trim().is_empty() {
                    match project.feel {
                        Some(f) if f > 0.0001 => format!("Song ({:.0}%)", f * 100.0),
                        _ => "Song (straight)".into(),
                    }
                } else {
                    feel.to_string()
                }
            }
            DraftField::SectionTimeSignature => {
                let ts = self.section().map_or("", |s| s.time_signature.as_str());
                if ts.trim().is_empty() {
                    format!("Song ({})", project.time_signature.label())
                } else {
                    ts.to_string()
                }
            }
            DraftField::Offset => format!(
                "{} steps",
                self.placement().map_or("0", |p| p.offset.as_str())
            ),
            DraftField::RackTemplate => self
                .sound()
                .map_or(RackTemplate::Synth, |s| s.rack_template)
                .label()
                .into(),
            DraftField::Preset => match self.sound() {
                Some(sound) => match &sound.preset {
                    None => sound.rack_template.default_preset_name().into(),
                    Some(id) => sound
                        .rack_presets
                        .iter()
                        .find(|p| &p.id == id)
                        .map_or_else(|| id.clone(), |p| p.name.clone()),
                },
                None => RackTemplate::Synth.default_preset_name().into(),
            },
            DraftField::KitSource => match self.sound() {
                Some(sound) => match &sound.kit_source {
                    KitSourceChoice::Blank => "Blank Kit".into(),
                    KitSourceChoice::BlankSynth => "Blank Synth Kit".into(),
                    KitSourceChoice::Preset(id) => sound
                        .rack_presets
                        .iter()
                        .find(|p| &p.id == id)
                        .map_or_else(|| id.clone(), |p| p.name.clone()),
                    KitSourceChoice::Folder => "Sample folder…".into(),
                },
                None => "Blank Kit".into(),
            },
            DraftField::Sample => match self.sound() {
                Some(sound) => match &sound.sampler_source {
                    SamplerSourceChoice::SelectedSample => sound
                        .sample
                        .as_ref()
                        .map_or("Blank Sampler".into(), |(_, label)| label.clone()),
                    SamplerSourceChoice::Blank => "Blank Sampler".into(),
                    SamplerSourceChoice::Browse => "Browse sample files…".into(),
                    SamplerSourceChoice::Preset(id) => sound
                        .rack_presets
                        .iter()
                        .find(|p| &p.id == id)
                        .map_or_else(|| id.clone(), |p| p.name.clone()),
                },
                None => "Blank Sampler".into(),
            },
            DraftField::SampleFolder => {
                let folder = self.sound().map_or("", |s| s.sample_folder.as_str());
                if folder.trim().is_empty() {
                    "Enter folder path…".into()
                } else {
                    folder.to_string()
                }
            }
            DraftField::Phase => format!(
                "{:?}",
                self.placement().map_or(PhaseMode::Song, |p| p.phase)
            ),
            DraftField::RackRole => self
                .mixer()
                .map_or(RackRole::Bus, |m| m.rack_role)
                .label()
                .into(),
            DraftField::RackOutput => {
                rack_display_name(project, self.output().copied().unwrap_or(RackRef::Master))
            }
            DraftField::EffectKind => self
                .mixer()
                .map_or("eq", |m| m.effect_kind)
                .to_ascii_uppercase(),
            DraftField::EffectRack => rack_display_name(
                project,
                self.mixer().map_or(RackRef::Master, |m| m.effect_rack),
            ),
            DraftField::SendSource => self.mixer().and_then(|m| m.send_source).map_or_else(
                || "Choose…".into(),
                |id| rack_display_name(project, RackRef::Rack(id)),
            ),
            DraftField::SendAmount => self
                .mixer()
                .map_or_else(|| "30%".into(), |m| m.send_amount.clone()),
            DraftField::DuckSource => self.mixer().and_then(|m| m.duck_source).map_or_else(
                || "Choose…".into(),
                |id| {
                    project
                        .lane(id)
                        .map_or_else(|| format!("Missing #{id}"), |l| l.name.clone())
                },
            ),
            DraftField::DuckTarget => rack_display_name(
                project,
                self.mixer().map_or(RackRef::Master, |m| m.duck_target),
            ),
            DraftField::DuckDepth => self
                .mixer()
                .map_or_else(|| "50%".into(), |m| m.duck_depth.clone()),
            DraftField::DuckRecovery => self
                .mixer()
                .map_or_else(|| "160ms".into(), |m| m.duck_recovery.clone()),
            DraftField::ModTarget => self
                .modulation()
                .and_then(|m| m.target_node)
                .map_or_else(|| "Choose…".into(), |n| format_mod_node(project, n)),
            DraftField::ModParam => self
                .modulation()
                .and_then(|m| m.target)
                .map_or_else(|| "Choose…".into(), |t| format_mod_param(project, t)),
            DraftField::PresetCategory => {
                self.sound().map_or("Synth", |s| s.preset_category).into()
            }
            DraftField::BounceAction => self
                .capture()
                .map_or_else(String::new, |capture| capture.bounce_action.label().into()),
            DraftField::BounceScope => match self.capture().map(|c| c.scope_kind) {
                Some(BounceScopeKind::Lane) => "Lane".into(),
                Some(BounceScopeKind::Node) => "Node".into(),
                _ => "Bar range".into(),
            },
            DraftField::BounceLane => self
                .capture()
                .and_then(|c| c.lane)
                .and_then(|id| project.lane(id))
                .map_or_else(|| "Choose…".into(), |l| l.name.clone()),
            DraftField::BounceNode => self
                .capture()
                .and_then(|c| c.node)
                .and_then(|id| project.node(id))
                .map_or_else(|| "Choose…".into(), |n| n.display_name()),
            DraftField::BounceRange => self
                .capture()
                .map_or_else(|| "1..1".into(), |c| c.range.clone()),
            DraftField::BounceTarget => match self.capture().map(|c| c.target_kind) {
                Some(BounceTargetKind::ReplaceZone) => "Replace Zone".into(),
                Some(BounceTargetKind::NewZoneMidi) => "New Zone + MIDI".into(),
                _ => "New Sampler".into(),
            },
            DraftField::BounceZoneRack => self
                .capture()
                .and_then(|c| c.zone_rack)
                .and_then(|id| project.rack(id))
                .map_or_else(|| "Choose…".into(), |r| r.name.clone()),
            DraftField::BounceZone => self
                .capture()
                .and_then(|c| {
                    c.zone_rack
                        .and_then(|id| project.voice_rack(id))
                        .and_then(|r| r.voice_patch())
                        .and_then(|p| p.zone(c.zone_id?))
                        .map(|z| format!("z{} · {}", z.id, z.name))
                })
                .unwrap_or_else(|| "Choose…".into()),
            DraftField::BounceZoneMidi => self
                .capture()
                .map_or_else(|| "C4".into(), |c| c.zone_midi.clone()),
            DraftField::BounceCreateLane => {
                if self.capture().is_some_and(|c| c.create_lane) {
                    if self.kind == WorkflowKind::Record {
                        "Yes (Arrange)".into()
                    } else {
                        "Yes".into()
                    }
                } else {
                    "No".into()
                }
            }
            DraftField::RecordAction => self
                .capture()
                .map_or_else(String::new, |capture| capture.record_action.label().into()),
            DraftField::RecordMode => self
                .capture()
                .map_or("Quantized", |c| c.record_mode.label())
                .into(),
            DraftField::RecordBars => self
                .capture()
                .map_or_else(String::new, |capture| capture.length_label()),
            reference => match self.reference(reference) {
                Some(RefChoice::Existing(id)) => match reference {
                    DraftField::Node | DraftField::ModNode => project
                        .node(id)
                        .map(cadence_core::material::Node::display_name),
                    DraftField::Rack | DraftField::SendTarget => {
                        project.rack(id).map(|r| r.name.clone())
                    }
                    DraftField::Lane => project.lane(id).map(|l| l.name.clone()),
                    _ => None,
                }
                .unwrap_or_else(|| format!("Missing #{id}")),
                Some(RefChoice::New) => format!(
                    "+ New {}",
                    match reference {
                        DraftField::Node => "Notes (inline)",
                        DraftField::ModNode => "inline Values curve",
                        DraftField::Rack => "Sound Rack",
                        DraftField::SendTarget => "Return Rack",
                        DraftField::Lane => "lane",
                        _ => "object",
                    }
                ),
                None => "Choose…".into(),
            },
        }
    }

    pub(super) fn default_modulation_name(&self, project: &Project) -> String {
        let base = match self.modulation().and_then(|m| m.target) {
            Some(target) => {
                let node = format_mod_node(project, ModTargetNode::from_address(target));
                let param = format_mod_param(project, target);
                format!("{node} {param}")
            }
            None => "Mod".into(),
        };
        unique_name(
            &base,
            project.modulations.iter().map(|m| m.name.as_str()),
            MAX_NAME_LEN,
        )
    }
}

pub(super) fn format_mod_node(project: &Project, node: ModTargetNode) -> String {
    match node {
        ModTargetNode::Rack(rack_ref) => rack_display_name(project, rack_ref),
        ModTargetNode::Effect(id) => project.device(id).map_or_else(
            || format!("FX #{id}"),
            |(owner, d)| format!("{} · {}", rack_display_name(project, owner), d.name),
        ),
        ModTargetNode::Macro(index) => project.macro_control(index).map_or_else(
            || format!("M{}", usize::from(index) + 1),
            |m| format!("M{} {}", usize::from(index) + 1, m.name),
        ),
        ModTargetNode::Node(id) => project
            .node(id)
            .map_or_else(|| format!("Node #{id}"), |n| n.display_name()),
        ModTargetNode::Lane(id) => project
            .lane(id)
            .map_or_else(|| format!("Lane #{id}"), |l| l.name.clone()),
        ModTargetNode::Placement(id) => project.any_placement(id).map_or_else(
            || format!("Placement #{id}"),
            |(lane_id, pl)| {
                let lname = project
                    .lane(lane_id)
                    .map_or_else(|| format!("Lane #{lane_id}"), |l| l.name.clone());
                let nname = project
                    .node(pl.node)
                    .map_or_else(|| format!("Node #{}", pl.node), |n| n.display_name());
                format!("{lname} · {nname} #{id}")
            },
        ),
        ModTargetNode::Song => "Song".into(),
        ModTargetNode::Section(id) => project
            .section(id)
            .map_or_else(|| format!("Section #{id}"), |s| s.name.clone()),
    }
}

pub(super) fn format_mod_param(project: &Project, target: ParamRef) -> String {
    if let Some((rack, vp)) = target.as_voice() {
        return crate::links_ui::format_voice_param_short(project, rack, vp);
    }
    match target {
        ParamRef::Effect { param, .. } => param.label().into(),
        ParamRef::Out { param, .. } => param.label().into(),
        ParamRef::Send { target, .. } => format!(
            "Send → {}",
            rack_display_name(project, RackRef::Rack(target))
        ),
        ParamRef::RackMod {
            rack,
            modulator,
            param,
        } => {
            let mname = project
                .rack_ref(rack)
                .and_then(|r| r.modulator(modulator))
                .map_or_else(|| format!("Mod #{modulator}"), |m| m.name.clone());
            format!("{mname} {}", param.label())
        }
        ParamRef::RackModLink { rack, link } => {
            if let Some(r) = project.rack_ref(rack) {
                if let Some(l) = r.mod_link(link) {
                    let mname = r
                        .modulator(l.from_mod)
                        .map_or_else(|| format!("Mod #{}", l.from_mod), |m| m.name.clone());
                    return format!(
                        "{mname} → {}",
                        crate::links_ui::format_rack_mod_target(project, rack, l.target)
                    );
                }
            }
            format!("Link #{link}")
        }
        ParamRef::Macro { index } => format!("M{} Value", usize::from(index) + 1),
        ParamRef::Node { param, .. } => param.label().into(),
        ParamRef::Lane { slot, .. } | ParamRef::Placement { slot, .. } => slot.label().into(),
        ParamRef::Song { slot } | ParamRef::Section { slot, .. } => slot.label().into(),
        ParamRef::Rack { .. }
        | ParamRef::Zone { .. }
        | ParamRef::Module { .. }
        | ParamRef::Cable { .. } => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::plan::WorkflowContext;
    use super::*;
    use cadence_core::presets::PresetCatalog;
    use std::collections::HashSet;

    #[test]
    fn workflow_picker_shortcuts_never_collide_with_navigation_or_each_other() {
        // Reserved choice-picker navigation & action keys matched before shortcut lookup
        // in `WorkflowDraft::handle_key` (`j` Down, `k` Up, `/` Search, `A` Audition).
        const RESERVED: [char; 4] = ['j', 'k', '/', 'a'];
        let project = Project::demo();
        let presets = PresetCatalog::empty();
        let rack_id = project.voice_racks().next().unwrap().id;
        let representative_kinds = [
            WorkflowKind::PlacedLane,
            WorkflowKind::Section,
            WorkflowKind::BusRack,
            WorkflowKind::Effect,
            WorkflowKind::Send,
            WorkflowKind::Modulation,
            WorkflowKind::SavePreset(rack_id),
            WorkflowKind::Bounce,
            WorkflowKind::Record,
        ];

        let mut total_shortcuts = 0usize;
        for kind in representative_kinds {
            let draft = WorkflowDraft::new(kind, &project, WorkflowContext::default(), &presets);
            for field in DraftField::ALL {
                let mut seen = HashSet::new();
                for candidate in draft.choices(&project, field) {
                    if let Some(key) = candidate.view.key {
                        let lower = key.to_ascii_lowercase();
                        assert_eq!(
                            key, lower,
                            "{kind:?}/{field:?} candidate '{}' shortcut '{key}' must be lowercase",
                            candidate.view.label
                        );
                        assert!(
                            !RESERVED.contains(&lower),
                            "{kind:?}/{field:?} candidate '{}' shortcut '{key}' collides with reserved navigation key {RESERVED:?}",
                            candidate.view.label
                        );
                        assert!(
                            seen.insert(lower),
                            "{kind:?}/{field:?} has duplicate choice shortcut '{key}' (on '{}')",
                            candidate.view.label
                        );
                        total_shortcuts += 1;
                    }
                }
            }
        }
        assert!(
            total_shortcuts >= 20,
            "expected at least 20 workflow choice shortcuts across DraftField::ALL, got {total_shortcuts}"
        );
    }
}
