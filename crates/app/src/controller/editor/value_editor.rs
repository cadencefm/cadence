//! Session-only unified scalar entry (`ValueInput` overlay) and authored-point navigation.
//!
//! Handles exact value entry across Node Values, Rack / Effect / Out / Send / Zone /
//! Score `ParamRef` controls, Placement voice slots, Section/Instance pinned values, Rack
//! structural zone fields, Macro dials, Placement spans, and Song Properties (BPM, Key Root,
//! Length) with live keystroke parse validation.
use super::*;
use crate::param_ops::{parse_normalized, parse_percent};
use crate::pointer::LensSource;
use cadence_core::dsp::{MAX_TRANSIENT_GAP_MS, MIN_TRANSIENT_GAP_MS};
use cadence_core::material::{DEGREE_OFFSET, MAX_BARS};
use cadence_core::music::{note_name, TimeSignature};
use cadence_core::params::parse_midi_note;

fn parse_transient_gap(raw: &str) -> Result<f32> {
    let raw = raw.trim();
    let ms = raw
        .strip_suffix("ms")
        .unwrap_or(raw)
        .trim()
        .parse::<f32>()
        .context("Enter the time between transients in milliseconds")?;
    ensure!(
        (MIN_TRANSIENT_GAP_MS..=MAX_TRANSIENT_GAP_MS).contains(&ms),
        "Min gap must be {MIN_TRANSIENT_GAP_MS}..{MAX_TRANSIENT_GAP_MS} ms"
    );
    Ok(ms)
}

fn parse_node_value_input(unit: ValueUnit, trimmed: &str) -> Result<f32> {
    match unit {
        ValueUnit::Normalized => parse_normalized(trimmed),
        ValueUnit::Degrees => {
            let v: f32 = trimmed.parse().context("Enter an integral degree offset")?;
            let lo = f32::from(*DEGREE_OFFSET.start());
            let hi = f32::from(*DEGREE_OFFSET.end());
            ensure!(
                v.is_finite() && v.fract().abs() < 1e-6 && (lo..=hi).contains(&v),
                "Enter an integral degree offset ({lo:.0}..={hi:.0})"
            );
            Ok(v.round())
        }
    }
}

fn is_clear_keyword(trimmed: &str) -> bool {
    matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "clear" | "none" | "unpin" | "inherit" | "default"
    )
}

fn parse_late_tolerance_steps(trimmed: &str) -> Result<u32> {
    let steps: u32 = trimmed
        .trim_end_matches("steps")
        .trim_end_matches("step")
        .trim()
        .parse()
        .with_context(|| {
            format!(
                "Enter integer steps 0..{}",
                cadence_core::material::MAX_LATE_TOLERANCE
            )
        })?;
    ensure!(
        steps <= cadence_core::material::MAX_LATE_TOLERANCE,
        "Late tolerance must be 0..{}",
        cadence_core::material::MAX_LATE_TOLERANCE
    );
    Ok(steps)
}

#[derive(Clone, Debug)]
pub struct ValueCursorView {
    pub node: Id,
    pub step: usize,
    pub offset: usize,
    pub unit: ValueUnit,
    pub mode: ValueMode,
    pub value: f32,
    pub authored: bool,
    pub point_index: Option<usize>,
    pub point_count: usize,
    pub held_from: usize,
}

#[derive(Clone, Debug)]
pub struct ValueInputView {
    pub title: String,
    pub subtitle: String,
    pub units_hint: String,
    pub current_display: String,
    pub input: String,
    pub select_all: bool,
    pub live_preview: Option<String>,
    pub error: Option<String>,
    pub hints: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub(crate) struct ValueInputPrompt {
    pub title: String,
    pub subtitle: String,
    pub units_hint: String,
    pub current_display: String,
}

const SAMPLE_CHANGED: &str = "Sample or tile changed. Cancel and reopen the field.";

#[derive(Clone, Copy, Debug)]
enum SampleInput {
    SliceLabel(usize),
    Cursor,
    Sensitivity,
    MinGap,
    GridDivisions,
    Module(ModuleParam),
}

impl SampleInput {
    fn capture(self, fields: &Fields<'_>, target: (Id, u16, u16)) -> Result<ValueInputTarget> {
        let source = LensSource::authored_sample_for_target(
            fields.document,
            fields.assets,
            fields.workspace.layout().focus(),
            target,
        )
        .filter(|source| {
            source
                .current_authored_sample(fields.document, fields.workspace, fields.assets)
                .is_some()
        })
        .context(SAMPLE_CHANGED)?;
        Ok(ValueInputTarget::Sample { source, edit: self })
    }
}

#[derive(Clone, Debug)]
enum ValueInputTarget {
    NodeValue {
        node: Id,
        step: usize,
        unit: ValueUnit,
        current_value: f32,
    },
    Note {
        target: editing::NoteTarget,
        field: editing::NoteField,
    },
    Param {
        address: ParamRef,
    },
    ZoneField {
        rack: Id,
        zone: u16,
        identity: document::ZoneIdentity,
        field: ZoneControl,
    },
    Duck {
        id: Id,
        field: DuckField,
    },
    PlacementStart {
        placement: Id,
    },
    Pin(ScorePin),
    CueBar {
        max_bars: usize,
    },
    AudioLatencyTrim,
    SongTimeSignature,
    SectionTimeSignature {
        section: Id,
    },
    SongKeyRoot,
    SongBars,
    SettingsDefaultBpm,
    SettingsDefaultRoot,
    SettingsLateTolerance,
    SaveFilterGroove(Arc<crate::document::GrooveSave>),
    RackConnectCable {
        rack: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        to_kind: ModuleKindTag,
        default_amount: f32,
    },
    RackRenamePin {
        rack: Id,
        pin_index: usize,
        target: cadence_core::params::InstrumentParam,
    },
    Sample {
        source: LensSource,
        edit: SampleInput,
    },
    RenameEntity(EntityRef),
}

/// Opened value input prompt ready to push onto the overlay stack.
pub(in crate::controller) struct ValuePrompt {
    pub input: Box<ValueInput>,
    pub status: String,
}

/// Narrow outcome of opening a sample toolbar value field.
pub(in crate::controller) enum SampleInputStart {
    Prompt(ValuePrompt),
    Browse(browser::BrowserTarget),
    SampleSetting(workspace::SampleSetting),
}

/// Narrow outcome of submitting a parsed value field.
pub(in crate::controller) enum ValueSubmission {
    Done,
    Message(String),
    Hand(HandGesture),
    ScoreGesture(ScoreGesture),
    Select(SelectionEdit),
    ZoneEdit(Id, u16, crate::zones::ZoneEdit),
    CueBar { bar: usize },
    LatencyTrim(f32),
    Author(SongOp),
    Setting(preferences::Change),
    ExportGroove(document::GrooveExport),
    SampleSeek { frame: usize, frames: usize },
    SampleSetting(workspace::SampleSetting),
}

/// Narrow outcome of handling a key inside the active value input overlay.
pub(in crate::controller) enum ValueKeyOutcome {
    Done,
    Cancelled,
    Submit,
}

struct ParsedValueInput {
    preview: Option<String>,
    op: ValueSubmission,
}

#[derive(Clone, Debug)]
pub(crate) struct ValueInput {
    target: ValueInputTarget,
    prompt: ValueInputPrompt,
    text: String,
    /// When true (inline entity rename), the first typed character replaces the pre-filled name.
    select_all: bool,
    live_preview: Option<String>,
    error: Option<String>,
}

impl ValueInput {
    pub(super) fn focus(&self, workspace: &mut workspace::Workspace, project: &Project) -> bool {
        match self.target {
            ValueInputTarget::RenameEntity(EntityRef::Macro(index)) => {
                workspace.focus_macro(project, index.into(), None)
            }
            ValueInputTarget::NodeValue { .. } => return true,
            _ => {}
        }
        false
    }

    pub(in crate::controller) fn groove_save(&self) -> Option<&Arc<document::GrooveSave>> {
        if let ValueInputTarget::SaveFilterGroove(source) = &self.target {
            Some(source)
        } else {
            None
        }
    }
}

impl OverlayStack {
    pub(crate) fn value_input_matches_control(&self, target: &crate::ControlTarget) -> bool {
        let Some(vi) = self.value_input() else {
            return false;
        };
        match (&vi.target, target) {
            (ValueInputTarget::Param { address }, crate::ControlTarget::Param(target)) => {
                address == target
            }
            (ValueInputTarget::Pin(pin), crate::ControlTarget::Param(target)) => {
                pin.address == *target
            }
            (
                ValueInputTarget::ZoneField {
                    rack: r1,
                    zone: z1,
                    field: f1,
                    ..
                },
                crate::ControlTarget::Zone {
                    rack: r2,
                    zone: z2,
                    field: f2,
                    ..
                },
            ) => r1 == r2 && z1 == z2 && f1 == f2,
            (
                ValueInputTarget::Duck { id, field },
                ControlTarget::Duck {
                    id: other,
                    field: Some(selected),
                },
            ) => id == other && field == selected,
            _ => false,
        }
    }
}
impl OverlayStack {
    pub(crate) fn is_editing_audio_latency_trim(&self) -> bool {
        self.value_input()
            .is_some_and(|vi| matches!(vi.target, ValueInputTarget::AudioLatencyTrim))
    }
}

impl crate::workspace::Workspace {
    pub fn value_cursor(&self, project: &Project) -> Option<ValueCursorView> {
        self.value_cursor_at(
            project,
            self.selection().node()?,
            self.pattern_state().position.step(),
        )
    }

    pub(crate) fn value_cursor_at(
        &self,
        project: &Project,
        id: Id,
        step: usize,
    ) -> Option<ValueCursorView> {
        if self.pattern_scope() != EditScope::Definition {
            return None;
        }
        let node = project.node(id)?;
        let NodeBody::Values {
            unit,
            mode,
            points,
            period,
        } = &node.body
        else {
            return None;
        };
        if points.is_empty() || step >= *period as usize {
            return None;
        }
        let NodeValue::Value(value) = project.evaluate_node(node.id, step as i64).ok()? else {
            return None;
        };
        let point_index = points.iter().position(|p| p.step as usize == step);
        let after = points.partition_point(|p| p.step as usize <= step);
        let previous = if after == 0 {
            points.len() - 1
        } else {
            after - 1
        };
        Some(ValueCursorView {
            node: node.id,
            step: step + 1,
            offset: step,
            unit: *unit,
            mode: *mode,
            value,
            authored: point_index.is_some(),
            point_index,
            point_count: points.len(),
            held_from: points[previous].step as usize,
        })
    }
}

impl ValueInput {
    pub(crate) fn view(
        &self,
        document: &Document,
        workspace: &workspace::Workspace,
        assets: &AssetCatalogs,
    ) -> ValueInputView {
        let input = self;
        let title = if let ValueInputTarget::NodeValue { node, .. } = &input.target {
            document
                .authored_project()
                .node(*node)
                .map_or_else(|| "Missing source".into(), |n| n.display_name())
        } else {
            input.prompt.title.clone()
        };
        let expired = matches!(&input.target,
            ValueInputTarget::Sample { source, .. } if source.current_authored_sample(document, workspace, assets).is_none());
        ValueInputView {
            title,
            subtitle: input.prompt.subtitle.clone(),
            units_hint: input.prompt.units_hint.clone(),
            current_display: input.prompt.current_display.clone(),
            input: input.text.clone(),
            select_all: input.select_all,
            live_preview: if expired {
                None
            } else {
                input.live_preview.clone()
            },
            error: if expired {
                Some(SAMPLE_CHANGED.into())
            } else {
                input.error.clone()
            },
            hints: Vec::new(),
        }
    }
}

/// Building a prompt and checking its text are read-only operations. The
/// result of a successful parse is the same command submitted by other inputs.
pub(in crate::controller) struct Fields<'a> {
    document: &'a Document,
    workspace: &'a workspace::Workspace,
    assets: &'a AssetCatalogs,
    params: Parameters<'a>,
}

impl<'a> Fields<'a> {
    pub(in crate::controller) fn new(
        playback: &'a Playback,
        workspace: &'a workspace::Workspace,
        assets: &'a AssetCatalogs,
    ) -> Self {
        Self {
            document: playback.document(),
            workspace,
            assets,
            params: Parameters::for_authored_edit(playback, assets, workspace.arrange().step),
        }
    }

    fn authored_project(&self) -> &'a Project {
        self.document.authored_project()
    }

    fn open_value_input_state(
        &self,
        target: ValueInputTarget,
        prompt: ValueInputPrompt,
        initial: String,
        status: String,
    ) -> Result<ValuePrompt> {
        let select_all = matches!(target, ValueInputTarget::RenameEntity(_)) && !initial.is_empty();
        let mut state = ValueInput {
            target,
            prompt,
            text: initial,
            select_all,
            live_preview: None,
            error: None,
        };
        self.refresh_value_input_validation(&mut state);

        Ok(ValuePrompt {
            input: Box::new(state),
            status,
        })
    }

    pub(in crate::controller) fn begin_value_input(&self, initial: String) -> Result<ValuePrompt> {
        let value = self
            .workspace
            .value_cursor(self.authored_project())
            .context("Open a literal value source")?;
        ensure!(
            self.workspace.pattern_canvas_focused(),
            "Focus the value canvas first"
        );
        let title = self
            .authored_project()
            .node(value.node)
            .map_or_else(|| "Missing source".into(), |n| n.display_name());
        let units_hint = if value.unit == ValueUnit::Degrees {
            "DEGREES · integer offset (e.g. -2, +4)".into()
        } else {
            "NORMALIZED · 0–1 or 0%–100%".into()
        };
        self.open_value_input_state(
            ValueInputTarget::NodeValue {
                node: value.node,
                step: value.offset,
                unit: value.unit,
                current_value: value.value,
            },
            ValueInputPrompt {
                title,
                subtitle: format!("Offset {} / Step {}", value.offset, value.offset + 1),
                units_hint,
                current_display: format!("{:.3}", value.value),
            },
            initial,
            "Exact value".into(),
        )
    }

    pub(in crate::controller) fn begin_param_value_input(
        &self,
        address: ParamRef,
        initial: String,
    ) -> Result<ValuePrompt> {
        let (title, subtitle, current_display) = self.params.param_value_input_meta(address);
        let hint = self.params.param_units_hint(address);
        let units_hint = if address.is_clearable() {
            format!("{hint} · or 'clear'")
        } else {
            hint.to_owned()
        };
        let status = format!("Exact {title} ({units_hint})");
        let target = match address {
            ParamRef::Module {
                rack,
                zone,
                module,
                param,
            } if self.workspace.sample_target_at(
                self.authored_project(),
                Some(self.workspace.layout().focus()),
            ) == Some((rack, zone, module)) =>
            {
                SampleInput::Module(param).capture(self, (rack, zone, module))?
            }
            _ => ValueInputTarget::Param { address },
        };
        self.open_value_input_state(
            target,
            ValueInputPrompt {
                title,
                subtitle,
                units_hint,
                current_display,
            },
            initial,
            status,
        )
    }

    pub(in crate::controller) fn begin_zone_field_value_input(
        &self,
        rack: Id,
        zone: u16,
        field: ZoneControl,
        initial: String,
    ) -> Result<ValuePrompt> {
        let identity = self
            .document
            .zone_identity(rack, zone)
            .context("Rack zone missing")?;
        let owner = self.authored_project().rack(rack).context("Rack missing")?;
        let current = owner
            .voice_patch()
            .and_then(|voice| voice.zone(zone))
            .context("Rack zone missing")?;
        let units_hint = field
            .units_hint()
            .context("This zone property has no numeric field")?;
        let title = format!("{} · {}", current.name(), field.label());
        let subtitle = format!("{} · z{zone}", owner.name);
        let current_display = self
            .params
            .zone_control_descriptors(rack, current)
            .into_iter()
            .find(|c| matches!(c.target,ControlTarget::Zone{field:f,..} if f==field))
            .context("Zone field missing")?
            .display;
        let status = format!("Exact {title} ({units_hint})");
        self.open_value_input_state(
            ValueInputTarget::ZoneField {
                rack,
                zone,
                identity,
                field,
            },
            ValueInputPrompt {
                title,
                subtitle,
                units_hint: units_hint.into(),
                current_display,
            },
            initial,
            status,
        )
    }

    pub(in crate::controller) fn begin_duck_value_input(
        &self,
        id: Id,
        field: DuckField,
    ) -> Result<ValuePrompt> {
        use cadence_core::mixer::{DUCK_RECOVERY_MAX_MS, DUCK_RECOVERY_MIN_MS};
        let control = self.document.duck_control(id, field)?;
        let (units_hint, status) = match field {
            DuckField::Depth => (
                "0–100% (e.g. 65, 65%, or 0.65)".into(),
                format!("Exact {} (0–100%)", control.label),
            ),
            DuckField::Recovery => (
                format!("{DUCK_RECOVERY_MIN_MS}..{DUCK_RECOVERY_MAX_MS} ms (e.g. 120ms, 0.25s)"),
                format!(
                    "Exact {} ({}) · {DUCK_RECOVERY_MIN_MS}..{DUCK_RECOVERY_MAX_MS}ms",
                    control.label, control.display
                ),
            ),
        };
        self.open_value_input_state(
            ValueInputTarget::Duck { id, field },
            ValueInputPrompt {
                title: control.label,
                subtitle: format!("SIDECHAIN DUCK {}", field.label().to_ascii_uppercase()),
                units_hint,
                current_display: control.display,
            },
            String::new(),
            status,
        )
    }

    pub(in crate::controller) fn begin_placement_start_value_input(
        &self,
        placement: Id,
        initial: String,
    ) -> Result<ValuePrompt> {
        let block = self
            .workspace
            .arrange()
            .block(self.authored_project(), placement)
            .context("Placement missing")?;
        let node_name = match &block.kind {
            BlockKind::Play { placement, .. } => self
                .authored_project()
                .node(placement.node)
                .context("Material missing")?
                .display_name(),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let current_display = self
            .document
            .format_placement_starts(block.start_step(), block.home);
        let section_name = self.document.placed_section_of(block.home).map(|p| p.name);
        let (units_hint, status) = match &section_name {
            Some(sec) => (
                format!("bar (1..{MAX_BARS}), step (17s), or pickup before {sec} (-4s, -1b)"),
                format!(
                    "Exact placement start (bar e.g. 2, step e.g. 17s, or pickup e.g. -4s before {sec})"
                ),
            ),
            None => (
                format!("1-based bar (1..{MAX_BARS} or 2b) or step (17s)"),
                "Exact placement start (bar e.g. 2, or step e.g. 17s)"
                    .into(),
            ),
        };
        self.open_value_input_state(
            ValueInputTarget::PlacementStart { placement },
            ValueInputPrompt {
                title: format!("{node_name} Start"),
                subtitle: "PLACEMENT START POSITION".into(),
                units_hint,
                current_display,
            },
            initial,
            status,
        )
    }

    pub(in crate::controller) fn begin_pin_value_input(
        &self,
        pin: ScorePin,
    ) -> Result<ValuePrompt> {
        let owner = pin.scope.label(self.authored_project())?;
        let source = if pin.value(self.authored_project())?.is_some() {
            "pinned"
        } else {
            match pin.scope {
                PinScope::Section(_) => "default",
                PinScope::Instance(_) => "inherited",
            }
        };
        let current = self
            .params
            .format_param(pin.address, self.params.score_pin_native(pin)?);
        let units_hint = self.params.param_units_hint(pin.address);
        let title = format!("{owner} · {}", self.params.param_label(pin.address));
        let status = format!("Pin {title} ({units_hint}, or 'clear' to unpin)");
        self.open_value_input_state(
            ValueInputTarget::Pin(pin),
            ValueInputPrompt {
                title,
                subtitle: format!("{} PINNED VALUE · {owner}", pin.scope.kind()),
                units_hint: format!("{units_hint} · or 'clear' to unpin"),
                current_display: format!("{current} ({source})"),
            },
            String::new(),
            status,
        )
    }

    pub(in crate::controller) fn begin_cue_bar_value_input(
        &self,
        heard: u64,
    ) -> Result<ValuePrompt> {
        let project = self.authored_project();
        let max_bars = project.bars.get();
        let current_bar = (project.bar_map().bar_at_step(heard).bar + 1).min(max_bars);
        self.open_value_input_state(
            ValueInputTarget::CueBar { max_bars },
            ValueInputPrompt {
                title: "Cue Playback to Bar".into(),
                subtitle: "TRANSPORT CUE".into(),
                units_hint: format!("1-based bar number (1..{max_bars})"),
                current_display: format!("Bar {current_bar}"),
            },
            String::new(),
            format!("Cue playback to bar (1..{max_bars})"),
        )
    }

    pub(in crate::controller) fn begin_audio_latency_trim_value_input(
        &self,
        config: &cadence_core::config::UserConfig,
    ) -> Result<ValuePrompt> {
        let current_ms = config.audio_input_latency_ms;
        self.open_value_input_state(
            ValueInputTarget::AudioLatencyTrim,
            ValueInputPrompt {
                title: "Recording Latency Trim".into(),
                subtitle: "AUDIO INPUT & RECORDING".into(),
                units_hint: "-250..+250 ms (positive trims earlier, negative pads)".into(),
                current_display: format!("{current_ms:+.1} ms"),
            },
            String::new(),
            "Manual recording latency trim (-250..+250 ms)".into(),
        )
    }

    pub(in crate::controller) fn begin_note_offset_value_input(&self) -> Result<ValuePrompt> {
        let node = self.workspace.selection().node().context("Select a node")?;
        let target = editing::NoteTarget::capture(
            self.document,
            self.workspace,
            node,
            self.workspace.pattern_state().position.step(),
        )?;
        let current_offset = target.offset();
        self.open_value_input_state(
            ValueInputTarget::Note {
                target,
                field: editing::NoteField::Offset,
            },
            ValueInputPrompt {
                title: "Sub-Step Offset".into(),
                subtitle: format!(
                    "PATTERN STEP {}",
                    self.workspace.pattern_state().position.step() + 1
                ),
                units_hint: "0..0.99 or fraction (e.g. 0, 1/4, 1/3, 1/2, 2/3, 3/4, 0.15)".into(),
                current_display: crate::editing::format_sub_step_offset(current_offset),
            },
            String::new(),
            "Exact sub-step offset (0..0.99 or fraction e.g. 1/3, 1/2, 2/3, 3/4)".into(),
        )
    }

    pub(in crate::controller) fn begin_note_sculpt_value_input(
        &self,
        node_id: Id,
        step: usize,
        field: crate::radial::NoteSculptField,
    ) -> Result<ValuePrompt> {
        let target = editing::NoteTarget::capture(self.document, self.workspace, node_id, step)?;
        let current_display = target.display(field);
        let units_hint = field.parameter().units_hint();
        let title = field.label().to_string();
        let status = format!("Exact {title} ({units_hint})");
        self.open_value_input_state(
            ValueInputTarget::Note {
                target,
                field: editing::NoteField::Sculpt(field),
            },
            ValueInputPrompt {
                title,
                subtitle: format!("PATTERN STEP {}", step + 1),
                units_hint: units_hint.into(),
                current_display,
            },
            String::new(),
            status,
        )
    }

    pub(in crate::controller) fn begin_song_time_signature_value_input(
        &self,
        initial: String,
    ) -> Result<ValuePrompt> {
        let current = self.authored_project().time_signature;
        self.open_value_input_state(
            ValueInputTarget::SongTimeSignature,
            ValueInputPrompt {
                title: "Time Signature".into(),
                subtitle: "SONG PROPERTIES".into(),
                units_hint: "N/D meter (e.g. 4/4, 3/4, 6/8, 7/8, 5/4)".into(),
                current_display: format!(
                    "{} ({} steps/bar)",
                    current.label(),
                    current.steps_per_bar()
                ),
            },
            initial,
            "Time signature (e.g. 4/4, 3/4, 6/8, 7/8, 5/4)".into(),
        )
    }

    pub(in crate::controller) fn begin_section_time_signature_value_input(
        &self,
        section: Id,
        initial: String,
    ) -> Result<ValuePrompt> {
        let sec = self
            .authored_project()
            .section(section)
            .context("Section missing")?;
        let section_name = sec.name.clone();
        let current_display = match sec.conductor.time_signature {
            Some(ts) => format!("{} ({} steps/bar)", ts.label(), ts.steps_per_bar()),
            None => format!(
                "Inherit ({})",
                self.authored_project().time_signature.label()
            ),
        };
        self.open_value_input_state(
            ValueInputTarget::SectionTimeSignature { section },
            ValueInputPrompt {
                title: format!("{section_name} · Meter"),
                subtitle: "SECTION TIME SIGNATURE".into(),
                units_hint: "N/D meter (e.g. 7/8, 6/8, 3/4) · or 'clear' to inherit song meter"
                    .into(),
                current_display,
            },
            initial,
            format!("{section_name} time signature (e.g. 7/8, 6/8, 3/4, or 'clear' to inherit)"),
        )
    }

    pub(in crate::controller) fn begin_song_key_root_value_input(
        &self,
        initial: String,
    ) -> Result<ValuePrompt> {
        let current_root = self.authored_project().root_midi;
        self.open_value_input_state(
            ValueInputTarget::SongKeyRoot,
            ValueInputPrompt {
                title: "Key Root".into(),
                subtitle: "SONG PROPERTIES".into(),
                units_hint: "Note name (C4, F#3, Bb2) or MIDI 0–127".into(),
                current_display: format!("{} (MIDI {current_root})", note_name(current_root)),
            },
            initial,
            "Exact key root (e.g. D4, F#3, 62)".into(),
        )
    }

    pub(in crate::controller) fn begin_song_bars_value_input(
        &self,
        initial: String,
    ) -> Result<ValuePrompt> {
        let current_bars = self.authored_project().bars.get();
        self.open_value_input_state(
            ValueInputTarget::SongBars,
            ValueInputPrompt {
                title: "Arrangement Length".into(),
                subtitle: "SONG PROPERTIES".into(),
                units_hint: format!("whole bars (1..{MAX_BARS})"),
                current_display: format!("{current_bars} bars"),
            },
            initial,
            format!("Exact song length (1–{MAX_BARS} bars)"),
        )
    }

    pub(in crate::controller) fn begin_settings_default_bpm_value_input(
        &self,
        config: &cadence_core::config::UserConfig,
        initial: String,
    ) -> Result<ValuePrompt> {
        let current_bpm = config.default_bpm;
        self.open_value_input_state(
            ValueInputTarget::SettingsDefaultBpm,
            ValueInputPrompt {
                title: "Default New-Song Tempo".into(),
                subtitle: "SETTINGS".into(),
                units_hint: "20..300 BPM (e.g. 124, 138)".into(),
                current_display: format!("{current_bpm:.0} BPM"),
            },
            initial,
            "Exact default tempo (20–300 BPM)".into(),
        )
    }

    pub(in crate::controller) fn begin_settings_default_root_value_input(
        &self,
        config: &cadence_core::config::UserConfig,
        initial: String,
    ) -> Result<ValuePrompt> {
        let current_root = config.default_root_midi;
        self.open_value_input_state(
            ValueInputTarget::SettingsDefaultRoot,
            ValueInputPrompt {
                title: "Default New-Song Key".into(),
                subtitle: "SETTINGS".into(),
                units_hint: "Note name (C1–C6, e.g. D4, F3) or MIDI 24–84".into(),
                current_display: format!("{} (MIDI {current_root})", note_name(current_root)),
            },
            initial,
            "Exact default root (C1–C6 or MIDI 24–84)".into(),
        )
    }

    pub(in crate::controller) fn begin_late_tolerance_value_input(
        &self,
        initial: String,
    ) -> Result<ValuePrompt> {
        let current_steps = self.authored_project().timing.late_tolerance_steps;
        self.open_value_input_state(
            ValueInputTarget::SettingsLateTolerance,
            ValueInputPrompt {
                title: "Late Tolerance".into(),
                subtitle: "SETTINGS · LIVE TIMING".into(),
                units_hint: format!("0..{} steps", cadence_core::material::MAX_LATE_TOLERANCE),
                current_display: format!(
                    "{current_steps} step{}",
                    if current_steps == 1 { "" } else { "s" }
                ),
            },
            initial,
            format!(
                "Exact late tolerance (0–{} steps)",
                cadence_core::material::MAX_LATE_TOLERANCE
            ),
        )
    }

    pub(in crate::controller) fn begin_save_filter_groove_input(
        &self,
        save: Arc<crate::document::GrooveSave>,
        source_summary: String,
        initial: String,
    ) -> Result<ValuePrompt> {
        let prompt = ValueInputPrompt {
            title: "Save Filter Groove to Bank".into(),
            subtitle: save.relative_destination().display().to_string(),
            units_hint: save.hint(),
            current_display: source_summary,
        };
        let status = format!("Save Filter Groove → {}", save.destination().display());
        self.open_value_input_state(
            ValueInputTarget::SaveFilterGroove(save),
            prompt,
            initial,
            status,
        )
    }

    pub(in crate::controller) fn begin_rack_cable_amount_input(
        &self,
        rack: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
    ) -> Result<ValuePrompt> {
        let rack_obj = self.authored_project().rack(rack).context("Rack missing")?;
        let voice = rack_obj.voice_patch().context("Rack has no voice stage")?;
        let z = voice
            .zone(zone)
            .with_context(|| format!("Zone z{zone} missing"))?;
        let from_name = z
            .module(from_module)
            .map_or_else(|| format!("m{from_module}"), |m| m.name.clone());
        let to_mod = z
            .module(to_module)
            .with_context(|| format!("Target module m{to_module} missing"))?;
        let to_kind = to_mod.kind.tag();
        let to_name = to_mod.name.clone();
        let default_amount = cadence_core::rack::cable_default_amount(to_kind, to_port);
        let default_display =
            cadence_core::rack::format_cable_amount(to_kind, to_port, default_amount);
        let units_hint = cadence_core::rack::cable_units_hint(to_kind, to_port);
        let title = format!("Patch {from_name} → {to_name}.{}", to_port.slug());
        let subtitle = format!("PATCHBAY CABLE · {}", rack_obj.name);
        self.open_value_input_state(
            ValueInputTarget::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                to_kind,
                default_amount,
            },
            ValueInputPrompt {
                title: title.clone(),
                subtitle,
                units_hint: units_hint.into(),
                current_display: format!("default {default_display}"),
            },
            String::new(),
            format!("{title} · leave the amount blank to use {default_display}"),
        )
    }

    pub(in crate::controller) fn begin_rack_rename_pin(
        &self,
        rack: Id,
        pin_index: usize,
    ) -> Result<ValuePrompt> {
        let rack_obj = self.authored_project().rack(rack).context("Rack missing")?;
        let voice = rack_obj.voice_patch().context("Rack has no voice stage")?;
        let pin = voice
            .panel_pins()
            .get(pin_index)
            .context("Quick Panel pin missing")?;
        let current_label = pin.display_label().to_string();
        let target = pin.target;
        let title = format!("Rename Quick Pin · {current_label}");
        let subtitle = format!("{} · Quick Pin #{}", rack_obj.name, pin_index + 1);
        self.open_value_input_state(
            ValueInputTarget::RackRenamePin {
                rack,
                pin_index,
                target,
            },
            ValueInputPrompt {
                title,
                subtitle,
                units_hint: "1–32 printable characters (Quick Panel label)".into(),
                current_display: current_label.clone(),
            },
            String::new(),
            format!("Rename Quick Pin '{current_label}'"),
        )
    }

    pub(in crate::controller) fn begin_rename_entity(
        &self,
        entity: EntityRef,
    ) -> Result<ValuePrompt> {
        let project = self.authored_project();
        let (kind_label, subtitle, current_name, units_hint) = match entity {
            EntityRef::Rack(RackRef::Rack(id)) => {
                let rack = project.rack(id).context("Rack missing")?;
                (
                    "Rack",
                    format!(
                        "{} RACK  ·  {}",
                        rack.role().label().to_ascii_uppercase(),
                        rack.name
                    ),
                    rack.name.clone(),
                    "1–80 printable characters (unique rack name)",
                )
            }
            EntityRef::Rack(RackRef::Master) => bail!("Master rack cannot be renamed"),
            EntityRef::Lane(id) => {
                let lane = project.lane(id).context("Lane missing")?;
                (
                    "Lane",
                    format!("ARRANGEMENT LANE  ·  {}", lane.name),
                    lane.name.clone(),
                    "1–120 printable characters (unique lane name)",
                )
            }
            EntityRef::Effect(id) => {
                let (owner, dev) = project.device(id).context("Effect device missing")?;
                (
                    "Effect",
                    format!(
                        "{}  ·  {}",
                        workspace::mixer::label(self.authored_project(), owner),
                        dev.kind.label()
                    ),
                    dev.name.clone(),
                    "1–80 printable characters",
                )
            }
            EntityRef::Macro(index) => {
                let cur = project
                    .macro_control(index)
                    .map(|m| m.name.clone())
                    .unwrap_or_else(|| cadence_core::macros::MacroControl::default_name(index));
                (
                    "Macro",
                    format!("PROJECT MACRO M{}", usize::from(index) + 1),
                    cur,
                    "1–32 printable characters",
                )
            }
            EntityRef::Section(id) => {
                let sec = project.section(id).context("Section missing")?;
                (
                    "Section",
                    format!("SONG SECTION  ·  {}", sec.name),
                    sec.name.clone(),
                    "1–120 printable characters (unique section name)",
                )
            }
            EntityRef::Node(id) => {
                if self.workspace.focused_deck_kind() == Some(DeckKind::Pattern) {
                    self.workspace
                        .material_state()
                        .edit_scope
                        .ensure_stage_editable()?;
                }
                let node = project.node(id).context("Material node missing")?;
                (
                    "Material",
                    format!("MATERIAL  ·  {}", node.body.summary()),
                    node.display_name(),
                    "1–120 printable characters",
                )
            }
            EntityRef::Zone { rack, zone } => {
                let item = project
                    .voice_patch(rack)
                    .and_then(|p| p.zone(zone))
                    .context("Rack zone missing")?;
                (
                    "Zone",
                    format!(
                        "{} · z{zone}",
                        workspace::mixer::label(self.authored_project(), RackRef::Rack(rack))
                    ),
                    item.name().to_string(),
                    "1–32 printable characters",
                )
            }
            EntityRef::RackMod { rack, modulator } => {
                let item = project
                    .rack_ref(rack)
                    .and_then(|r| r.modulator(modulator))
                    .context("Rack modulator missing")?;
                (
                    "Modulator",
                    format!(
                        "{} · {}",
                        workspace::mixer::label(self.authored_project(), rack),
                        item.kind.label()
                    ),
                    item.name.clone(),
                    "1–80 printable characters",
                )
            }
            EntityRef::Module { rack, zone, module } => {
                let rack_obj = project.rack(rack).context("Rack missing")?;
                let voice = rack_obj.voice_patch().context("Rack has no voice stage")?;
                let z = voice.zone(zone).context("Rack zone missing")?;
                let m = z.module(module).context("Rack module missing")?;
                (
                    "Module",
                    format!(
                        "{} · {} ({})",
                        rack_obj.name,
                        z.name(),
                        m.kind.tag().label()
                    ),
                    m.name.clone(),
                    "1–32 printable characters",
                )
            }
            other => bail!("{} entities cannot be renamed here", other.badge()),
        };
        self.open_value_input_state(
            ValueInputTarget::RenameEntity(entity),
            ValueInputPrompt {
                title: format!("RENAME · {kind_label}"),
                subtitle,
                units_hint: units_hint.into(),
                current_display: current_name.clone(),
            },
            current_name.clone(),
            format!("Rename {kind_label} '{current_name}'"),
        )
    }

    fn block_time_signature(&self, block: &Block) -> TimeSignature {
        let project = self.authored_project();
        if let Some(at) = block.home.instance() {
            if let Some(ts) = project
                .section(at.section)
                .and_then(|s| s.conductor.time_signature)
            {
                return ts;
            }
        }
        project.time_signature_at(block.start_step().max(0) as u64)
    }

    fn resolve_placement_start_input(&self, placement: Id, trimmed: &str) -> Result<i32> {
        let block = self
            .workspace
            .arrange()
            .block(self.authored_project(), placement)
            .context("Placement missing")?;
        let placed = self.document.placed_section_of(block.home);
        let project = self.authored_project();
        let bar_map = project.bar_map();
        let meter = self.block_time_signature(&block);
        let start = match drafts::form::parse_placement_position_in(trimmed, &bar_map, meter)? {
            drafts::form::PlacementPosition::Absolute(step) => i64::from(step),
            drafts::form::PlacementPosition::Pickup(offset) => {
                let Some(placed) = &placed else {
                    bail!("Song placements cannot start before bar 1");
                };
                i64::from(placed.start_step) + i64::from(offset)
            }
        };
        let start_i32 = i32::try_from(start).context("Placement start exceeds step bounds")?;
        let end_step = start
            .checked_add(i64::from(block.length_steps()))
            .context("Placement extends past arrangement bounds")?;
        ensure!(end_step > 0, "Placement must end after bar 1");
        let end_bar = bar_map.bars_covering(end_step as u64);
        ensure!(
            end_bar <= MAX_BARS,
            "Placement cannot extend past the {MAX_BARS}-bar arrangement limit"
        );
        if let Some(placed) = &placed {
            let local = start - i64::from(placed.start_step);
            ensure!(
                local.unsigned_abs() <= cadence_core::material::MAX_SONG_STEPS as u64,
                "Placement start exceeds arrangement bounds"
            );
        }
        Ok(start_i32)
    }

    fn parse_parameter_entry(&self, address: ParamRef, trimmed: &str) -> Result<ParsedValueInput> {
        if trimmed.is_empty() {
            return Ok(ParsedValueInput {
                preview: None,
                op: ValueSubmission::Message("Kept current value".into()),
            });
        }
        if is_clear_keyword(trimmed) && address.is_clearable() {
            return Ok(ParsedValueInput {
                preview: Some("Reset to inherited/default".into()),
                op: ValueSubmission::Hand(HandGesture::Reset(address)),
            });
        }
        let native = self.params.parse_param_native(address, trimmed)?;
        Ok(ParsedValueInput {
            preview: Some(self.params.describe_param(address, native)),
            op: ValueSubmission::Hand(HandGesture::Enter(address, native)),
        })
    }

    /// Single authoritative parser, validator, and live-preview formatter across all
    /// `ValueInputTarget` domains (shared by keystroke live validation and `Enter` commit).
    fn parse_value_input(
        &self,
        target: &ValueInputTarget,
        raw: &str,
        for_commit: bool,
    ) -> Result<ParsedValueInput> {
        let trimmed = raw.trim();
        let keep = |status: Option<String>| {
            Ok(ParsedValueInput {
                preview: None,
                op: status.map_or(ValueSubmission::Done, ValueSubmission::Message),
            })
        };
        match target {
            ValueInputTarget::NodeValue {
                node,
                step,
                unit,
                current_value,
            } => {
                if trimmed.is_empty() {
                    return Ok(ParsedValueInput {
                        preview: None,
                        op: ValueSubmission::Select(SelectionEdit::ExactValue {
                            node: *node,
                            step: *step,
                            unit: *unit,
                            value: *current_value,
                        }),
                    });
                }
                let value = parse_node_value_input(*unit, trimmed)?;
                let preview = if *unit == ValueUnit::Normalized {
                    format!("{:.3} ({:.0}%)", value, value * 100.0)
                } else {
                    format!("{:+.0} deg", value)
                };
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ValueSubmission::Select(SelectionEdit::ExactValue {
                        node: *node,
                        step: *step,
                        unit: *unit,
                        value,
                    }),
                })
            }
            ValueInputTarget::Note { target, field } => {
                if trimmed.is_empty() {
                    return keep(Some(format!("Kept current {}", field.label())));
                }
                let (native, preview) = field.parse(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ValueSubmission::Select(SelectionEdit::ExactNote {
                        target: target.clone(),
                        field: *field,
                        native,
                    }),
                })
            }
            ValueInputTarget::Param { address } => self.parse_parameter_entry(*address, trimmed),
            ValueInputTarget::ZoneField {
                rack,
                zone,
                identity,
                field,
            } => {
                ensure!(
                    self.document.zone_identity(*rack, *zone).as_ref() == Some(identity),
                    "The zone changed. Reopen the field."
                );
                if trimmed.is_empty() {
                    return keep(Some("Kept current zone value".into()));
                }
                let (value, preview) = field.parse(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ValueSubmission::ZoneEdit(
                        *rack,
                        *zone,
                        crate::zones::ZoneEdit::Field {
                            value,
                            repeat: None,
                        },
                    ),
                })
            }
            ValueInputTarget::Duck { id, field } => {
                if trimmed.is_empty() {
                    return keep(Some(format!(
                        "Kept current duck {}",
                        field.label().to_ascii_lowercase()
                    )));
                }
                let value = field.parse(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(field.format(value)),
                    op: ValueSubmission::Select(SelectionEdit::DuckField {
                        id: *id,
                        field: *field,
                        edit: crate::controls::DuckEdit::Set(value),
                    }),
                })
            }
            ValueInputTarget::PlacementStart { placement } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current placement start".into()));
                }
                let start_step = self.resolve_placement_start_input(*placement, trimmed)?;
                let block = self
                    .workspace
                    .arrange()
                    .block(self.authored_project(), *placement)
                    .context("Placement missing")?;
                Ok(ParsedValueInput {
                    preview: Some(
                        self.document
                            .format_placement_starts(start_step, block.home),
                    ),
                    op: ValueSubmission::ScoreGesture(ScoreGesture::Span {
                        placement: *placement,
                        lane: None,
                        start: i64::from(start_step),
                        length: i64::from(block.length_steps()),
                        edge: SpanEdge::Pickup,
                    }),
                })
            }
            ValueInputTarget::Pin(pin) => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current pinned value".into()));
                }
                let (value, preview) = if is_clear_keyword(trimmed) {
                    (None, "Unpin (inherit)".into())
                } else {
                    let native = self.params.parse_param_native(pin.address, trimmed)?;
                    (
                        Some(native),
                        self.params.describe_param(pin.address, native),
                    )
                };
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ValueSubmission::ScoreGesture(ScoreGesture::Pin { pin: *pin, value }),
                })
            }
            ValueInputTarget::CueBar { max_bars } => {
                if trimmed.is_empty() {
                    return keep(Some("Playback position unchanged".into()));
                }
                let bar: usize = trimmed
                    .trim_start_matches(['b', 'B'])
                    .trim()
                    .parse()
                    .context("Enter a 1-based bar number")?;
                ensure!((1..=*max_bars).contains(&bar), "Bar must be 1..{max_bars}");
                Ok(ParsedValueInput {
                    preview: Some(format!("Cue → Bar {bar}")),
                    op: ValueSubmission::CueBar { bar: bar - 1 },
                })
            }
            ValueInputTarget::AudioLatencyTrim => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let ms = crate::param_ops::parse_ms(trimmed)?;
                ensure!(
                    (cadence_core::runtime::MIN_AUDIO_LATENCY_TRIM_MS
                        ..=cadence_core::runtime::MAX_AUDIO_LATENCY_TRIM_MS)
                        .contains(&ms),
                    "Latency trim must be -250..+250 ms"
                );
                Ok(ParsedValueInput {
                    preview: Some(format!("{ms:+.1} ms")),
                    op: ValueSubmission::LatencyTrim(ms),
                })
            }
            ValueInputTarget::SongTimeSignature => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let ts = TimeSignature::parse(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(format!("{} ({} steps/bar)", ts.label(), ts.steps_per_bar())),
                    op: ValueSubmission::Author(
                        ScoreEdit::SetTimeSignature { time_signature: ts }.into(),
                    ),
                })
            }
            ValueInputTarget::SectionTimeSignature { section } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current section meter".into()));
                }
                let (time_signature, preview) =
                    if is_clear_keyword(trimmed) || trimmed.eq_ignore_ascii_case("song") {
                        let song = self.authored_project().time_signature;
                        (None, format!("Inherit ({})", song.label()))
                    } else {
                        let ts = TimeSignature::parse(trimmed)?;
                        (
                            Some(ts),
                            format!("{} ({} steps/bar)", ts.label(), ts.steps_per_bar()),
                        )
                    };
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ValueSubmission::Author(
                        ScoreEdit::SetSectionTimeSignature {
                            section: *section,
                            time_signature,
                        }
                        .into(),
                    ),
                })
            }
            ValueInputTarget::SongKeyRoot => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let midi = parse_midi_note(trimmed)
                    .context("Enter note name (e.g. D4, F#3) or MIDI 0–127")?;
                Ok(ParsedValueInput {
                    preview: Some(format!("{} (MIDI {midi})", note_name(midi))),
                    op: ValueSubmission::Author(
                        ScoreEdit::SetKey {
                            root_midi: midi,
                            scale: self.authored_project().scale.clone(),
                        }
                        .into(),
                    ),
                })
            }
            ValueInputTarget::SongBars => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let bars: usize = trimmed
                    .trim_end_matches("bars")
                    .trim_end_matches("bar")
                    .trim()
                    .parse()
                    .context("Enter a positive whole number of bars")?;
                ensure!(
                    (1..=MAX_BARS).contains(&bars),
                    "Song length must be 1..{MAX_BARS} bars"
                );
                let steps = self.authored_project().bar_map().bar_start(bars);
                Ok(ParsedValueInput {
                    preview: Some(format!("{bars} bars ({steps} steps)")),
                    op: ValueSubmission::Author(ScoreEdit::SetBars { bars: bars as u32 }.into()),
                })
            }
            ValueInputTarget::SettingsDefaultBpm => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let bpm = cadence_core::domain::Bpm::parse(trimmed)?.as_f64();
                Ok(ParsedValueInput {
                    preview: Some(format!("{bpm:.0} BPM")),
                    op: ValueSubmission::Setting(preferences::Change::Song(
                        preferences::SongDefault::Tempo(bpm),
                    )),
                })
            }
            ValueInputTarget::SettingsDefaultRoot => {
                use cadence_core::config::{MAX_DEFAULT_ROOT_MIDI, MIN_DEFAULT_ROOT_MIDI};
                if trimmed.is_empty() {
                    return keep(None);
                }
                let midi = parse_midi_note(trimmed)
                    .context("Enter note name (e.g. D4, F3) or MIDI 24–84")?;
                ensure!(
                    (MIN_DEFAULT_ROOT_MIDI..=MAX_DEFAULT_ROOT_MIDI).contains(&midi),
                    "Default root must be MIDI {MIN_DEFAULT_ROOT_MIDI}..{MAX_DEFAULT_ROOT_MIDI} (C1–C6)"
                );
                Ok(ParsedValueInput {
                    preview: Some(format!("{} (MIDI {midi})", note_name(midi))),
                    op: ValueSubmission::Setting(preferences::Change::Song(
                        preferences::SongDefault::Root(midi),
                    )),
                })
            }
            ValueInputTarget::SettingsLateTolerance => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let steps = parse_late_tolerance_steps(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(format!("{steps} step{}", if steps == 1 { "" } else { "s" })),
                    op: ValueSubmission::Author(
                        ScoreEdit::SetTiming {
                            launch: None,
                            edits: None,
                            late_tolerance_steps: Some(steps),
                        }
                        .into(),
                    ),
                })
            }
            ValueInputTarget::SaveFilterGroove(source) => {
                if trimmed.is_empty() && !for_commit {
                    return keep(None);
                }
                let plan = source.plan(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(plan.preview()),
                    op: ValueSubmission::ExportGroove(plan),
                })
            }
            ValueInputTarget::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                to_kind,
                default_amount,
            } => {
                let (amount, preview) = if trimmed.is_empty() {
                    (*default_amount, None)
                } else {
                    let amt = cadence_core::rack::parse_cable_amount(*to_kind, *to_port, trimmed)?;
                    (
                        amt,
                        Some(cadence_core::rack::format_cable_amount(
                            *to_kind, *to_port, amt,
                        )),
                    )
                };
                Ok(ParsedValueInput {
                    preview,
                    op: ValueSubmission::Author(
                        RackOp::ConnectCable {
                            rack: *rack,
                            zone: *zone,
                            from_module: *from_module,
                            to_module: *to_module,
                            to_port: *to_port,
                            amount,
                        }
                        .into(),
                    ),
                })
            }
            ValueInputTarget::RackRenamePin {
                rack,
                pin_index,
                target,
            } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current Quick Pin label".into()));
                }
                let clean = drafts::form::validate_printable_name("Pin label", trimmed, 32)?;
                Ok(ParsedValueInput {
                    preview: Some(clean.clone()),
                    op: ValueSubmission::Select(SelectionEdit::RenamePin {
                        rack: *rack,
                        pin_index: *pin_index,
                        target: *target,
                        label: clean,
                    }),
                })
            }
            ValueInputTarget::Sample { source, edit } => {
                let (rack, zone, module) = source
                    .current_authored_sample(self.document, self.workspace, self.assets)
                    .context(SAMPLE_CHANGED)?;
                match *edit {
                    SampleInput::SliceLabel(slice_index) => {
                        let label = (!trimmed.is_empty())
                            .then(|| {
                                drafts::form::validate_printable_name("Slice label", trimmed, 48)
                            })
                            .transpose()?;
                        Ok(ParsedValueInput {
                            preview: label.clone(),
                            op: if for_commit {
                                let key = cadence_core::rack::module_sample_key(rack, zone, module);
                                let mut slices =
                                    crate::param_ops::sampler_module(self.authored_project(), key)
                                        .context(SAMPLE_CHANGED)?
                                        .slices
                                        .clone();
                                slices
                                    .get_mut(slice_index)
                                    .context("Slice marker missing")?
                                    .label = label;
                                ValueSubmission::Author(
                                    SampleSongOp::SetSamplerSlices {
                                        rack,
                                        zone,
                                        module,
                                        slices,
                                    }
                                    .into(),
                                )
                            } else {
                                ValueSubmission::Done
                            },
                        })
                    }
                    SampleInput::Module(param) => self.parse_parameter_entry(
                        ParamRef::Module {
                            rack,
                            zone,
                            module,
                            param,
                        },
                        trimmed,
                    ),
                    _ if trimmed.is_empty() => keep(None),
                    SampleInput::Cursor => {
                        let frame: usize =
                            trimmed.parse().context("Enter a sample frame number")?;
                        let sample = self
                            .document
                            .authored_samples(self.assets)
                            .sample(cadence_core::rack::module_sample_key(rack, zone, module))
                            .context(SAMPLE_CHANGED)?;
                        ensure!(frame < sample.frames, "Frame must be within the sample");
                        Ok(ParsedValueInput {
                            preview: Some(crate::sample_deck::format_sample_time(
                                frame,
                                sample.sample_rate,
                            )),
                            op: ValueSubmission::SampleSeek {
                                frame,
                                frames: sample.frames,
                            },
                        })
                    }
                    SampleInput::Sensitivity => {
                        let norm = parse_percent(trimmed)?;
                        Ok(ParsedValueInput {
                            preview: Some(format!("{:.0}%", norm * 100.0)),
                            op: ValueSubmission::SampleSetting(
                                crate::workspace::SampleSetting::Sensitivity(norm),
                            ),
                        })
                    }
                    SampleInput::MinGap => {
                        let v = parse_transient_gap(trimmed)?;
                        Ok(ParsedValueInput {
                            preview: Some(format!("{v:.0}ms")),
                            op: ValueSubmission::SampleSetting(
                                crate::workspace::SampleSetting::MinGap(v),
                            ),
                        })
                    }
                    SampleInput::GridDivisions => {
                        let n: usize = trimmed.parse().context("Enter a whole number of slices")?;
                        let range = crate::workspace::GRID_DIVISIONS;
                        ensure!(
                            range.contains(&n),
                            "Grid divisions must be {}..{}",
                            range.start(),
                            range.end()
                        );
                        Ok(ParsedValueInput {
                            preview: Some(format!("{n} slices")),
                            op: ValueSubmission::SampleSetting(
                                crate::workspace::SampleSetting::GridDivisions(n),
                            ),
                        })
                    }
                }
            }
            ValueInputTarget::RenameEntity(entity) => {
                if trimmed.is_empty() {
                    anyhow::bail!("Name cannot be empty");
                }
                let clean = self.document.validate_entity_rename(*entity, trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(clean.clone()),
                    op: rename(*entity, clean)?,
                })
            }
        }
    }

    fn refresh_value_input_validation(&self, state: &mut ValueInput) {
        match self.parse_value_input(&state.target, &state.text, false) {
            Ok(parsed) => {
                state.live_preview = parsed.preview;
                state.error = None;
            }
            Err(err) => {
                state.live_preview = None;
                state.error = Some(format!("{err:#}"));
            }
        }
    }

    pub(in crate::controller) fn begin_rename_sample_slice(
        &self,
        rack: Id,
        zone: u16,
        module: u16,
        slice_index: usize,
    ) -> Result<ValuePrompt> {
        let target = SampleInput::SliceLabel(slice_index).capture(self, (rack, zone, module))?;
        let current_label = crate::param_ops::sampler_module(
            self.authored_project(),
            cadence_core::rack::module_sample_key(rack, zone, module),
        )
        .and_then(|smp| smp.slices.get(slice_index))
        .context("Slice marker missing")?
        .label
        .clone()
        .unwrap_or_default();
        let current_display = if current_label.is_empty() {
            format!("Slice {:02}", slice_index + 1)
        } else {
            current_label.clone()
        };
        self.open_value_input_state(
            target,
            ValueInputPrompt {
                title: format!("Rename Slice {}", slice_index + 1),
                subtitle: "SAMPLE DECK  ·  RIFF cue/labl slice label".into(),
                units_hint: "1–48 printable characters (empty clears label)".into(),
                current_display,
            },
            current_label,
            format!("Rename Slice {}", slice_index + 1),
        )
    }

    pub(in crate::controller) fn begin_sample_toolbar_value_input(
        &self,
        field: SampleToolbarField,
    ) -> Result<SampleInputStart> {
        let target @ (rack, zone, module) = self
            .workspace
            .sample_target_at(
                self.authored_project(),
                Some(self.workspace.layout().focus()),
            )
            .context("Open a sampler first")?;
        let (edit, current_display, units_hint) = match field {
            SampleToolbarField::Sensitivity => (
                SampleInput::Sensitivity,
                format!("{:.0}%", self.workspace.sample().sensitivity() * 100.0),
                "0–100% (e.g. 60, 60%, or 0.6)".to_owned(),
            ),
            SampleToolbarField::MinGap => (
                SampleInput::MinGap,
                format!("{:.0}ms", self.workspace.sample().min_gap_ms()),
                format!("{MIN_TRANSIENT_GAP_MS}–{MAX_TRANSIENT_GAP_MS} ms (refractory gap)"),
            ),
            SampleToolbarField::GridDivisions => (
                SampleInput::GridDivisions,
                format!("{}", self.workspace.sample().grid_divisions()),
                format!(
                    "{}..{} equal divisions",
                    crate::workspace::GRID_DIVISIONS.start(),
                    crate::workspace::GRID_DIVISIONS.end()
                ),
            ),
            SampleToolbarField::LoopXfade => {
                return self
                    .begin_param_value_input(
                        ParamRef::Module {
                            rack,
                            zone,
                            module,
                            param: ModuleParam::LoopXfade,
                        },
                        String::new(),
                    )
                    .map(SampleInputStart::Prompt)
            }
            SampleToolbarField::Cursor => {
                let Some(last) = self
                    .params
                    .module_sample_frames(rack, zone, module)
                    .checked_sub(1)
                else {
                    return Ok(SampleInputStart::Browse(
                        browser::BrowserTarget::AssignModule {
                            rack,
                            zone_id: zone,
                            module_id: Some(module),
                        },
                    ));
                };
                (
                    SampleInput::Cursor,
                    self.workspace.sample().cursor_frame().to_string(),
                    format!("Frame 0..{last}"),
                )
            }
            SampleToolbarField::SnapZero => {
                return Ok(SampleInputStart::SampleSetting(
                    workspace::SampleSetting::SnapZero(!self.workspace.sample().snap_zero()),
                ))
            }
        };
        self.open_value_input_state(
            edit.capture(self, target)?,
            ValueInputPrompt {
                title: format!("Sample · {}", field.label()),
                subtitle: "SAMPLE DECK  ·  Slicing parameter".into(),
                units_hint,
                current_display,
            },
            String::new(),
            format!("Exact {}", field.label()),
        )
        .map(SampleInputStart::Prompt)
    }

    pub(in crate::controller) fn submit(&self, input: &ValueInput) -> Result<ValueSubmission> {
        self.parse_value_input(&input.target, &input.text, true)
            .map(|parsed| parsed.op)
    }
}

fn rename(entity: EntityRef, name: String) -> Result<ValueSubmission> {
    let action: SongOp = match entity {
        EntityRef::Rack(RackRef::Rack(rack)) => RackOp::RenameRack { rack, name }.into(),
        EntityRef::Lane(lane) => ScoreEdit::RenameLane { lane, name }.into(),
        EntityRef::Effect(device) => RackOp::RenameEffect { device, name }.into(),
        EntityRef::Macro(index) => ParamOp::RenameMacro { index, name }.into(),
        EntityRef::Section(section) => ScoreEdit::RenameSection { section, name }.into(),
        EntityRef::Node(node) => {
            return Ok(ValueSubmission::Select(SelectionEdit::RenameNode {
                node,
                name,
            }))
        }
        EntityRef::Zone { rack, zone } => {
            return Ok(ValueSubmission::ZoneEdit(
                rack,
                zone,
                crate::zones::ZoneEdit::Rename(name),
            ))
        }
        EntityRef::RackMod { rack, modulator } => MaterialEdit::Edit {
            edit: Edit::UpdateRackModulator {
                rack,
                modulator,
                name: Some(name),
                bypassed: None,
                trigger_lane: None,
            },
        }
        .into(),
        EntityRef::Module { rack, zone, module } => RackOp::RenameModule {
            rack,
            zone,
            module,
            name,
        }
        .into(),
        other => bail!("{} entities cannot be renamed here", other.badge()),
    };
    Ok(ValueSubmission::Author(action))
}

impl OverlayStack {
    pub(super) fn reject_value(&mut self, message: &str) {
        if let Some(input) = self.value_input_mut() {
            input.error = Some(message.into());
            input.live_preview = None;
        }
    }

    pub(in crate::controller::editor) fn handle_value_input(
        &mut self,
        fields: &Fields<'_>,
        key: KeyEvent,
    ) -> ValueKeyOutcome {
        if key.code == crate::commands::dialog::CANCEL
            || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
        {
            self.take_value_input();
            return ValueKeyOutcome::Cancelled;
        }
        if key.modifiers.contains(KeyModifiers::ALT)
            || (key.modifiers.contains(KeyModifiers::CONTROL)
                && key.code != crate::commands::CLEAR_TEXT)
        {
            return ValueKeyOutcome::Done;
        }
        if key.code == crate::commands::dialog::ACCEPT {
            if key.kind == KeyEventKind::Repeat {
                return ValueKeyOutcome::Done;
            }
            return ValueKeyOutcome::Submit;
        }
        let Some(state) = self.value_input_mut() else {
            return ValueKeyOutcome::Done;
        };
        let max_len = if matches!(state.target, ValueInputTarget::RenameEntity(_)) {
            120
        } else {
            64
        };
        let mut mutated = false;
        match key.code {
            crate::commands::CLEAR_TEXT if key.modifiers.contains(KeyModifiers::CONTROL) => {
                state.text.clear();
                state.select_all = false;
                mutated = true;
            }
            KeyCode::Backspace => {
                if state.select_all {
                    state.text.clear();
                } else {
                    state.text.pop();
                }
                state.select_all = false;
                mutated = true;
            }
            KeyCode::Char(c)
                if !c.is_control()
                    && !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if state.select_all {
                    state.text.clear();
                    state.select_all = false;
                }
                if state.text.chars().count() < max_len {
                    state.text.push(c);
                    mutated = true;
                }
            }
            _ => {}
        }
        if mutated {
            fields.refresh_value_input_validation(state);
        }
        ValueKeyOutcome::Done
    }
}
impl ValueCursorView {
    pub(crate) fn deletable(&self) -> bool {
        self.authored && self.point_count > 1
    }
}

pub(crate) fn editable_value_mode(body: &NodeBody) -> Option<ValueMode> {
    match body {
        NodeBody::Values {
            mode,
            unit: ValueUnit::Normalized,
            ..
        } => Some(*mode),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{Item, Placement, Section, SectionInstance};

    #[test]
    fn patching_and_editing_a_cable_share_destination_specific_units() {
        let mut project = Project::empty();
        project.racks.push(cadence_core::mixer::Rack::voice(
            1,
            "Synth",
            RackPatch::default_synth(),
        ));
        let app = App::new_in_memory(project, "cable-input.json".into()).unwrap();
        let address = ParamRef::Cable {
            rack: 1,
            zone: 1,
            cable: 5,
        };
        let hint = app.parameters().param_units_hint(address);
        assert!(hint.contains("octaves") && hint.contains("-6..+6"));
        let fields = Fields::new(app.playback(), app.editor().workspace(), app.assets());
        let mut stack = OverlayStack::default();
        for (module, port, units) in [(2, InPort::Cv, hint), (1, InPort::PwCv, "-45%..+45%")] {
            let ValuePrompt { input, .. } = fields
                .begin_rack_cable_amount_input(1, 1, 4, module, port)
                .unwrap();
            assert!(input
                .view(app.document(), app.editor().workspace(), app.assets())
                .units_hint
                .contains(units));
            stack.open_value_input(input);
        }
        for c in "50%".chars() {
            stack.handle_value_input(&fields, KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert!(stack
            .value_input()
            .unwrap()
            .view(app.document(), app.editor().workspace(), app.assets())
            .error
            .is_some());
    }

    #[test]
    fn percent_value_input_targets_accept_bare_percent_and_prompt_uniformly() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/tmp/pct-vi.json"))
            .expect("init app");
        let rack_id = app.document().project().racks[0].id;
        let lane_id = app.document().project().lanes[0].id;
        app.author(crate::RackOp::CreateRack {
            name: "Verb".into(),
            role: cadence_core::mixer::RackRole::Return,
            sound: None,
        })
        .unwrap();
        let ret_id = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "Verb")
            .unwrap()
            .id;
        app.author(crate::RackOp::AddDuck {
            name: "Pump".into(),
            source_lane: lane_id,
            target: RackRef::Rack(rack_id),
            depth: 0.25,
            recovery_ms: 120.0,
        })
        .unwrap();
        let duck_id = app.document().project().ducks.last().unwrap().id();

        // 1. Macro dial (`Exact M1 · ... (0–100%)`): bare "60" -> 0.60.
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput {
            address: crate::ParamRef::Macro { index: 0 },
        })
        .unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        let mac_val = app.document().project().macro_control(0).unwrap().value;
        assert!((mac_val - 0.60).abs() < 1e-6);

        // 2. Send (`ParamRef::Send`): bare "60" -> 0.60.
        let send_addr = ParamRef::Send {
            rack: RackRef::Rack(rack_id),
            target: ret_id,
        };
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput { address: send_addr })
            .unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.parameters().read_param_normalized(send_addr).unwrap() - 0.60).abs() < 1e-6);

        // 3. Duck depth: bare "60" -> 0.60.
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        let row=app.controls().rows().iter().position(|c|matches!(c.target,ControlTarget::Duck{id,field:Some(DuckField::Depth)} if id==duck_id)).expect("duck depth");
        app.pointer_control(pointer::ControlOp::OpenRow(row))
            .unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        let depth = app
            .document()
            .project()
            .ducks
            .iter()
            .find(|d| d.id() == duck_id)
            .unwrap()
            .depth();
        assert!((depth - 0.60).abs() < 1e-6);

        // 4. Placement Dynamics via ParamRef::Placement: "60%" -> 0.60, "clear" -> None.
        let pl_id = app.document().project().lanes[0].placements[0].id;
        let pl_dyn = ParamRef::Placement {
            placement: pl_id,
            slot: VoiceSlotParam::Dynamics,
        };
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput { address: pl_dyn })
            .unwrap();
        app.press_keys([KeyStep::text("60%"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!(
            (app.document()
                .project()
                .placement(pl_id)
                .unwrap()
                .1
                .voice
                .dynamics
                .unwrap()
                - 0.60)
                .abs()
                < 1e-6
        );
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput { address: pl_dyn })
            .unwrap();
        app.press_keys([KeyStep::text("clear"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!(app
            .document()
            .project()
            .placement(pl_id)
            .unwrap()
            .1
            .voice
            .dynamics
            .is_none());

        // 5. Zone velocity bounds (`LowVel` & `HighVel`): bare "60" & "85" -> 0.60 & 0.85.
        app.studio(StudioCommand::SetRackTab(RackTab::Zones))
            .unwrap();
        let open_bound = |app: &mut App, bound| {
            let row=app.controls().rows().iter().position(|c|matches!(c.target,ControlTarget::Zone{rack,field,..} if rack==rack_id&&field==bound)).expect("zone velocity bound");
            app.pointer_control(pointer::ControlOp::OpenRow(row))
                .unwrap();
        };
        open_bound(&mut app, ZoneControl::LowVel);
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        open_bound(&mut app, ZoneControl::HighVel);
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("85"), KeyStep::stroke("Enter")])
            .unwrap();
        let zone = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone();
        assert!((zone.low_vel() - 0.60).abs() < 1e-6);
        assert!((zone.high_vel() - 0.85).abs() < 1e-6);

        // The Sample tile owns its toolbar settings.
        app.author(crate::RackOp::SetRackPatch {
            rack: rack_id,
            patch: RackPatch::default_sampler(),
        })
        .unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Sample)).unwrap();
        app.pointer_lens(crate::pointer::focused_test_source(&app).sample(
            crate::pointer::SampleOp::OpenSampleToolbarValueInput {
                field_idx: SampleToolbarField::Sensitivity.index(),
            },
        ))
        .unwrap();
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.editor().workspace().sample().sensitivity() - 0.60).abs() < 1e-6);
    }

    #[test]
    fn transient_gap_input_matches_detector_bounds() {
        assert_eq!(parse_transient_gap("15 ms").unwrap(), MIN_TRANSIENT_GAP_MS);
        assert_eq!(parse_transient_gap("500").unwrap(), MAX_TRANSIENT_GAP_MS);
        for invalid in ["14ms", "501", "NaN", "inf", "37msms"] {
            assert!(parse_transient_gap(invalid).is_err());
        }
    }

    #[test]
    fn node_value_input_preview_and_commit_share_normalized_and_degree_bounds() {
        assert!((parse_node_value_input(ValueUnit::Normalized, "50%").unwrap() - 0.5).abs() < 1e-6);
        assert!(parse_node_value_input(ValueUnit::Normalized, "1.5").is_err());
        assert!(parse_node_value_input(ValueUnit::Normalized, "-0.1").is_err());
        assert_eq!(
            parse_node_value_input(ValueUnit::Degrees, "-4").unwrap(),
            -4.0
        );
        assert!(parse_node_value_input(ValueUnit::Degrees, "1.5").is_err());
        assert!(parse_node_value_input(ValueUnit::Degrees, "99").is_err());
    }

    fn edit_start(app: &mut App, id: Id) {
        let block = app.document().project().block(id, None).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Arrange))
            .unwrap();
        app.pointer_score(crate::pointer::ScoreOp::SelectArrangePlacement {
            lane_id: block.lane,
            placement_id: id,
            start_step: block.start_step().max(0) as u32,
        })
        .unwrap();
        app.press_key("e").unwrap();
        assert!(app.bindings().editing_value(), "{}", app.status());
    }

    #[test]
    fn placement_start_value_input_accepts_signed_pickups_in_sections_and_rejects_on_song() {
        use cadence_core::material::BarMap;
        use cadence_core::music::TimeSignature;
        use drafts::form::{parse_placement_position_in, PlacementPosition};

        let bar_map = BarMap::uniform(TimeSignature::COMMON);
        let parse_pos =
            |text: &str| parse_placement_position_in(text, &bar_map, TimeSignature::COMMON);

        assert_eq!(parse_pos("1").unwrap(), PlacementPosition::Absolute(0));
        assert_eq!(parse_pos("2b").unwrap(), PlacementPosition::Absolute(16));
        assert_eq!(parse_pos("17s").unwrap(), PlacementPosition::Absolute(16));
        assert_eq!(parse_pos("-4s").unwrap(), PlacementPosition::Pickup(-4));
        assert_eq!(parse_pos("-2").unwrap(), PlacementPosition::Pickup(-2));
        assert_eq!(parse_pos("-1b").unwrap(), PlacementPosition::Pickup(-16));
        for bad in ["0", "-0", "-0s", "-0b", "-+4s", "--4s", "-"] {
            assert!(parse_pos(bad).is_err(), "expected '{bad}' to be rejected");
        }

        // 1. Song placement (`Home::Song`) rejects negative pickup entry and stays >= 0.
        let mut song_app =
            App::new_in_memory(Project::demo(), PathBuf::from("/tmp/song-start.json"))
                .expect("init app");
        let song_pl_id = song_app.document().project().lanes[0].placements[0].id;
        let orig_start = song_app
            .editor()
            .workspace()
            .arrange()
            .block(song_app.document().project(), song_pl_id)
            .unwrap()
            .start_step();
        edit_start(&mut song_app, song_pl_id);
        song_app
            .press_keys([KeyStep::text("-4s"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(song_app.bindings().mode_name(), "VALUE ENTRY");
        assert!(
            song_app
                .projection(&Default::default())
                .value_entry()
                .unwrap()
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Song placements cannot start before bar 1")),
            "song placement must reject negative pickup"
        );
        song_app.press_keys(["Esc"]).unwrap();
        assert_eq!(
            song_app
                .editor()
                .workspace()
                .arrange()
                .block(song_app.document().project(), song_pl_id)
                .unwrap()
                .start_step(),
            orig_start
        );

        // 2. Section at bar 9 (step 128) accepts `-4s`, `-2`, `-1b`, and positive `"9"`.
        let mut proj = Project::demo();
        proj.sections.clear();
        proj.instances.clear();
        let lane_id = proj.lanes[0].id;
        let node_id = proj.lanes[0].placements[0].node;
        let base_id = proj.max_id() + 1;
        let chorus_sec_id = base_id;
        let chorus_inst_id = base_id + 1;
        let chorus_item_id = base_id + 2;
        let intro_sec_id = base_id + 3;
        let intro_inst_id = base_id + 4;
        let intro_item_id = base_id + 5;
        let mut chorus = Section::new(chorus_sec_id, "Chorus", 64);
        chorus.items.push(Item::Play {
            lane: lane_id,
            placement: Placement::new(chorus_item_id, node_id, 0, 32),
        });
        let mut intro = Section::new(intro_sec_id, "Intro", 32);
        intro.items.push(Item::Play {
            lane: lane_id,
            placement: Placement::new(intro_item_id, node_id, 0, 24),
        });
        proj.sections.push(chorus);
        proj.sections.push(intro);
        proj.instances
            .push(SectionInstance::new(intro_inst_id, intro_sec_id, 0));
        proj.instances
            .push(SectionInstance::new(chorus_inst_id, chorus_sec_id, 128));

        let mut app =
            App::new_in_memory(proj, PathBuf::from("/tmp/sec-pickup.json")).expect("init app");

        // `-4s` on Chorus (bar 9 = step 128) -> song step 124 (local -4).
        edit_start(&mut app, chorus_item_id);
        app.press_keys([KeyStep::text("-4s")]).unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .value_entry()
                .unwrap()
                .live_preview
                .as_deref(),
            Some("bar 8 · step 13 (-4 steps before Chorus)")
        );
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.document()
                .project()
                .section(chorus_sec_id)
                .unwrap()
                .items[0]
                .start_step(),
            -4
        );
        assert_eq!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), chorus_item_id)
                .unwrap()
                .start_step(),
            124
        );

        // `-2` -> song step 126 (local -2).
        edit_start(&mut app, chorus_item_id);
        app.press_keys([KeyStep::text("-2"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.document()
                .project()
                .section(chorus_sec_id)
                .unwrap()
                .items[0]
                .start_step(),
            -2
        );
        assert_eq!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), chorus_item_id)
                .unwrap()
                .start_step(),
            126
        );

        // `-1b` -> song step 112 (local -16).
        edit_start(&mut app, chorus_item_id);
        app.press_keys([KeyStep::text("-1b"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.document()
                .project()
                .section(chorus_sec_id)
                .unwrap()
                .items[0]
                .start_step(),
            -16
        );
        assert_eq!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), chorus_item_id)
                .unwrap()
                .start_step(),
            112
        );

        // 3. Section at bar 1 (step 0) accepts `-4s` (clipped bar-1 pickup at song step -4)
        //    and rejects `-24s` (would end at step 0).
        edit_start(&mut app, intro_item_id);
        app.press_keys([KeyStep::text("-4s")]).unwrap();
        assert_eq!(
            app.projection(&Default::default())
                .value_entry()
                .unwrap()
                .live_preview
                .as_deref(),
            Some("4 steps before bar 1 (-4 steps before Intro)")
        );
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.document()
                .project()
                .section(intro_sec_id)
                .unwrap()
                .items[0]
                .start_step(),
            -4
        );
        assert_eq!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), intro_item_id)
                .unwrap()
                .start_step(),
            -4
        );

        edit_start(&mut app, intro_item_id);
        app.press_keys([KeyStep::text("-24s"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
        assert!(app
            .projection(&Default::default())
            .value_entry()
            .unwrap()
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Placement must end after bar 1")));
        app.press_keys(["Esc"]).unwrap();

        // 4. Instance override (`Home::Instance`) also accepts `-4s` pickup cleanly.
        app.view(crate::ViewOp::SelectPlacement {
            placement: chorus_item_id,
        })
        .unwrap();
        app.author(crate::ScoreEdit::OwnSectionBlock {
            placement: Some(chorus_item_id),
        })
        .unwrap();
        let own_id = app
            .document()
            .project()
            .instances
            .iter()
            .find(|i| i.id == chorus_inst_id)
            .unwrap()
            .overrides[0]
            .id();
        edit_start(&mut app, own_id);
        app.press_keys([KeyStep::text("-4s"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert_eq!(
            app.editor()
                .workspace()
                .arrange()
                .block(app.document().project(), own_id)
                .unwrap()
                .start_step(),
            124
        );
    }

    #[test]
    fn value_input_derives_return_mode_dynamically_and_preserves_from_here_fork_repeat() {
        let mut app = App::new_in_memory(Project::demo(), "val-return-repeat.json".into()).unwrap();

        // 1. Invoking Song BPM / Key Root / Bars ValueInput from Studio returns to Studio (never ghost SongProperties).
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput {
            address: ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            },
        })
        .unwrap();
        assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
        app.press_keys(["1", "3", "0", "Enter"]).unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");
        assert!(app.editor().overlays().song_props().is_none());
        assert!((app.document().project().bpm.as_f64() - 130.0).abs() < 1e-6);

        app.studio(StudioCommand::SongProperties {
            row: SongPropRow::Bars,
            edit: false,
        })
        .unwrap();
        app.press_key("Enter").unwrap();
        assert!(app.bindings().editing_value());
        app.press_key("Esc").unwrap();
        assert!(app.editor().overlays().song_props().is_some());
        app.press_key("Esc").unwrap();
        assert_eq!(app.bindings().mode_name(), "STUDIO");

        // A from-here edit belongs to the new branch and is undone as a unit.
        let before = app.document().project().clone();
        let val_node_id = app
            .document()
            .project()
            .nodes
            .iter()
            .find(|n| {
                matches!(
                    n.body,
                    NodeBody::Values {
                        unit: ValueUnit::Degrees,
                        ..
                    }
                ) && app.document().project().lanes.iter().any(|l| {
                    l.placements
                        .iter()
                        .any(|p| app.document().project().derives_from(p.node, n.id))
                })
            })
            .expect("demo placed Values(Degrees) node")
            .id;
        app.view(crate::Cursor::Score(None, 16)).unwrap();
        app.studio(StudioCommand::OpenNode(val_node_id)).unwrap();
        app.view(crate::Cursor::Step(0)).unwrap();
        app.live(crate::LiveOp::ArmFromHere).unwrap();
        app.press_key("e").unwrap();
        app.press_keys([KeyStep::text("3"), KeyStep::stroke("Enter")])
            .unwrap();
        let forked_id = app
            .editor()
            .workspace()
            .selection()
            .node()
            .expect("selected node after fork");
        assert_ne!(
            forked_id, val_node_id,
            "from_here must fork the Values node"
        );
        assert!(
            matches!(app.document().project().evaluate_node(forked_id,0).unwrap(), NodeValue::Value(value) if value==3.0)
        );
        assert_eq!(
            app.document().project().node(val_node_id),
            before.node(val_node_id)
        );
        app.author(crate::HistoryStep::Undo).unwrap();
        assert_eq!(app.document().project(), &before);
    }

    #[test]
    fn rename_enters_with_selected_text_and_commits_to_stable_zone_and_modulator_ids() {
        let mut p = Project::demo();
        let rack = p.racks[0].id;
        let zone = p.voice_patch(rack).unwrap().first_zone().id();
        p.racks[0]
            .modulators
            .push(cadence_core::mixer::RackModulator::lfo(1, "Motion"));
        let mut app = App::new_in_memory(p, "demo.json".into()).unwrap();
        for (entity, title, name) in [
            (EntityRef::Zone { rack, zone }, "RENAME · Zone", "Warm"),
            (
                EntityRef::RackMod {
                    rack: RackRef::Rack(rack),
                    modulator: 1,
                },
                "RENAME · Modulator",
                "Sweep",
            ),
        ] {
            let before = app.document().project().entity_name(entity);
            app.studio(crate::StudioCommand::RenameEntity(entity))
                .unwrap();
            let input = app.projection(&Default::default()).value_entry().unwrap();
            assert_eq!(input.title, title);
            assert!(input.select_all);
            app.press_key("Backspace").unwrap();
            assert!(app
                .projection(&Default::default())
                .value_entry()
                .unwrap()
                .input
                .is_empty());
            app.press_keys([crate::KeyStep::text(name)]).unwrap();
            app.press_key("Enter").unwrap();
            assert_eq!(app.document().project().entity_name(entity), name);
            app.author(crate::HistoryStep::Undo).unwrap();
            assert_eq!(app.document().project().entity_name(entity), before);
        }
    }

    #[test]
    fn unified_entity_rename_value_input_renames_module_and_rejects_master() {
        let mut app = App::new_in_memory(Project::demo(), "entity-rename.json".into()).unwrap();
        let rack_id = app.document().project().voice_racks().next().unwrap().id;
        let zone_id = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .id();
        let mod_id = app
            .document()
            .project()
            .voice_patch(rack_id)
            .unwrap()
            .first_zone()
            .modules()[0]
            .id;

        // Master rack rename is rejected cleanly via EntityRef::Rack(RackRef::Master).
        assert!(app
            .studio(crate::StudioCommand::RenameEntity(EntityRef::Rack(
                RackRef::Master
            )))
            .is_err());

        // Module rename routes through ValueInputTarget::RenameEntity(EntityRef::Module { .. }).
        app.studio(crate::StudioCommand::RenameEntity(EntityRef::Module {
            rack: rack_id,
            zone: zone_id,
            module: mod_id,
        }))
        .unwrap();
        assert_eq!(app.bindings().mode_name(), "VALUE ENTRY");
        app.press_keys([KeyStep::text("LeadOsc"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.document()
                .project()
                .voice_patch(rack_id)
                .unwrap()
                .zone(zone_id)
                .unwrap()
                .module(mod_id)
                .unwrap()
                .name,
            "LeadOsc"
        );
    }

    #[test]
    fn value_input_stacked_over_preset_browser_commits_authored_and_restores_preview_feedback_on_error(
    ) {
        use cadence_core::presets::{PresetCatalog, PresetEntry};
        use cadence_core::rack::{ModuleKind, RackPatch, RackZone};
        use cadence_core::sampler::SampleSlice;

        let dir = tempfile::tempdir().unwrap();
        let wav_path = dir.path().join("loop.wav");
        let pcm = vec![0.25_f32; 4800];
        let wav_bytes = cadence_core::sampler::encode_wav_with_metadata_bytes(
            &pcm,
            Some(&pcm),
            48_000,
            &cadence_core::sampler::SampleMetadata::default(),
        )
        .unwrap();
        std::fs::write(&wav_path, wav_bytes).unwrap();
        let wav_str = "loop.wav".to_owned();

        let authored_slices = vec![
            SampleSlice::new(0, Some("AuthoredHit".into())),
            SampleSlice::new(1200, None),
        ];
        let preview_slices = vec![
            SampleSlice::new(0, Some("PreviewA".into())),
            SampleSlice::new(400, Some("PreviewB".into())),
            SampleSlice::new(800, Some("PreviewC".into())),
        ];

        let build_sampler_patch = |slices: Vec<SampleSlice>| {
            let mut zone = RackZone::sample_pad(1, "Loop", 60, wav_str.clone());
            zone.update_first_sampler(|smp| {
                smp.slices = slices;
            })
            .unwrap();
            RackPatch::single_zone(zone).unwrap()
        };

        let authored_patch = build_sampler_patch(authored_slices);
        let preview_patch = build_sampler_patch(preview_slices);
        let sampler_mod_id = authored_patch
            .first_zone()
            .modules()
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Sampler(_)))
            .unwrap()
            .id;

        let mut project = Project::demo();
        let rack_id = project.voice_racks().next().unwrap().id;
        *project
            .racks
            .iter_mut()
            .find(|r| r.id == rack_id)
            .unwrap()
            .voice_patch_mut()
            .unwrap() = authored_patch;

        let mut app = App::new_in_memory(project, dir.path().join("song.json")).unwrap();
        let catalog = PresetCatalog::from_entries(
            Vec::new(),
            vec![PresetEntry {
                id: "preview-slices".into(),
                name: "Preview Slices".into(),
                category: Some("Sampler".into()),
                path: PathBuf::from("preview_slices.json"),
                patch: preview_patch,
            }],
            Vec::new(),
        );
        app.session(crate::SessionOp::SupplyPresets(catalog))
            .unwrap();

        // Focus Sample deck on Rack 1's sampler module so SampleInput can anchor to it.
        app.studio(StudioCommand::OpenRack(RackRef::Rack(rack_id)))
            .unwrap();
        app.view(crate::ViewOp::Workspace(crate::WorkspaceOp::OpenDeck(
            DeckKind::Sample,
        )))
        .unwrap();

        // Open PresetBrowser on Rack 1 and step onto "Preview Slices" so a live trial is active.
        app.studio(StudioCommand::BrowsePresets(Some(rack_id)))
            .unwrap();
        let idx = app
            .frame_view(&cadence_core::runtime::AudioSnapshot::default(), "")
            .overlay
            .as_ref()
            .and_then(|o| match o {
                crate::view::OverlayView::PresetBrowser(pb) => {
                    pb.items.iter().position(|i| i.name == "Preview Slices")
                }
                _ => None,
            })
            .expect("Preview Slices preset listed");
        for _ in 0..idx {
            app.press_key("Down").unwrap();
        }
        assert!(app.document().preview_active());
        let preview_banner = app.status().to_owned();
        assert!(
            !preview_banner.is_empty(),
            "active preset preview must populate feedback banner"
        );
        let key = cadence_core::rack::module_sample_key(rack_id, 1, sampler_mod_id);
        assert_eq!(
            crate::param_ops::sampler_module(app.document().project(), key)
                .unwrap()
                .slices
                .len(),
            3,
            "preview project carries 3 preview slices"
        );
        assert_eq!(
            crate::param_ops::sampler_module(app.document().authored_project(), key)
                .unwrap()
                .slices
                .len(),
            2,
            "authored project retains 2 authored slices"
        );

        // 1. Stack RenameEntity ValueInput over PresetBrowser and submit reserved name "Master".
        //    Error stays inline on ValueInput, PresetBrowser stays active, and preview feedback is preserved.
        app.studio(StudioCommand::RenameEntity(EntityRef::Rack(RackRef::Rack(
            rack_id,
        ))))
        .unwrap();
        for ch in "Master".chars() {
            app.press_key(&ch.to_string()).unwrap();
        }
        app.press_key("Enter").unwrap();
        assert!(app.document().preview_active());
        assert_eq!(
            app.status(),
            preview_banner,
            "failed ValueInput over PresetBrowser must preserve preview feedback"
        );
        let err = match app
            .frame_view(&cadence_core::runtime::AudioSnapshot::default(), "")
            .overlay
        {
            Some(crate::view::OverlayView::ValueInput(vi)) => vi.error,
            other => panic!("expected ValueInput still open with error, got {other:?}"),
        };
        assert!(
            err.as_deref().is_some_and(|e| e.contains("Master")),
            "expected reserved-name error on ValueInput, got {err:?}"
        );
        app.press_key("Esc").unwrap();
        assert!(app.document().preview_active());
        assert_eq!(app.status(), preview_banner);

        // 2. Stack SliceLabel ValueInput over PresetBrowser and commit against authored slices (NOT preview slices!).
        app.studio(StudioCommand::Sample {
            target: key,
            command: crate::SampleCommand::RenameSlice(0),
        })
        .unwrap();
        app.press_key("Ctrl+u").unwrap();
        for ch in "AuthoredKick".chars() {
            app.press_key(&ch.to_string()).unwrap();
        }
        app.press_key("Enter").unwrap();

        assert!(
            !app.document().preview_active(),
            "committed ValueInput must cleanly conclude the preview"
        );
        let committed_slices = &crate::param_ops::sampler_module(app.document().project(), key)
            .unwrap()
            .slices;
        assert_eq!(
            committed_slices.len(),
            2,
            "commit must edit authored slices (2), never preview slices (3)"
        );
        assert_eq!(committed_slices[0].label.as_deref(), Some("AuthoredKick"));
        assert_eq!(committed_slices[1].frame, 1200);
    }
}
