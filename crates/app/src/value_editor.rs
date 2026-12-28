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
use cadence_core::material::{DEGREE_OFFSET, MAX_BARS, MAX_DERIVED_OFFSET};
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
    fn capture(self, app: &App, target: (Id, u16, u16)) -> Result<ValueInputTarget> {
        let source = LensSource::sample_for_target(app, app.layout().focus(), target)
            .filter(|source| source.is_current(app))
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
    NoteOffset,
    NoteSculpt {
        step: usize,
        field: crate::radial::NoteSculptField,
    },
    Param {
        address: ParamRef,
    },
    ZoneField {
        rack: Id,
        field: ZoneControl,
    },
    DuckDepth {
        duck: Id,
    },
    DuckRecovery {
        duck: Id,
    },
    PlacementStart {
        placement: Id,
    },
    PlacementLength {
        placement: Id,
    },
    PlacementOffset {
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
    SaveFilterGroove {
        device: Id,
        compiled: cadence_core::filter_patterns::CompiledFilterPattern,
    },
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

enum ParsedValueOp {
    KeepCurrent(Option<String>),
    NodeValue {
        node: Id,
        step: usize,
        unit: ValueUnit,
        value: f32,
    },
    NoteOffset(f32),
    NoteSculpt {
        step: usize,
        field: crate::radial::NoteSculptField,
        native: f32,
    },
    Param {
        address: ParamRef,
        native: f32,
    },
    ResetParam(ParamRef),
    ZoneField {
        rack: Id,
        parsed: crate::zones::ParsedZoneField,
    },
    DuckDepth {
        duck: Id,
        depth: f32,
    },
    DuckRecovery {
        duck: Id,
        ms: f32,
    },
    PlacementStart {
        placement: Id,
        start_step: i32,
    },
    PlacementLength {
        placement: Id,
        resize: i64,
    },
    PlacementOffset {
        placement: Id,
        offset: i32,
    },
    Pin {
        pin: ScorePin,
        value: Option<f32>,
    },
    CueBar(usize),
    AudioLatencyTrim(f32),
    SongTimeSignature(TimeSignature),
    SectionTimeSignature {
        section: Id,
        time_signature: Option<TimeSignature>,
    },
    SongKeyRoot(u8),
    SongBars(usize),
    SettingsDefaultBpm(f64),
    SettingsDefaultRoot(u8),
    SettingsLateTolerance(u32),
    SaveFilterGroove {
        device: Id,
        compiled: cadence_core::filter_patterns::CompiledFilterPattern,
        raw_name: String,
    },
    RackConnectCable {
        rack: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        amount: f32,
    },
    RackRenamePin {
        rack: Id,
        pin_index: usize,
        target: cadence_core::params::InstrumentParam,
        label: String,
    },
    SampleSliceLabel {
        rack: Id,
        zone: u16,
        module: u16,
        slice_index: usize,
        label: Option<String>,
    },
    SampleCursor {
        target: (Id, u16, u16),
        frame: usize,
    },
    SampleToolbar(crate::workspace::SampleSetting),
    RenameEntity {
        entity: EntityRef,
        name: String,
    },
}

struct ParsedValueInput {
    preview: Option<String>,
    op: ParsedValueOp,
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

impl App {
    pub(crate) fn value_input_matches_control(&self, target: &crate::ControlTarget) -> bool {
        let Some(vi) = self.overlays().value_input() else {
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
                ValueInputTarget::Pin(pin),
                crate::ControlTarget::Score(ScoreControl::Pin(target)),
            ) => pin == target,
            (
                ValueInputTarget::Param {
                    address: ParamRef::Macro { index: a },
                },
                crate::ControlTarget::Macro(b),
            ) => a == b,
            (
                ValueInputTarget::ZoneField {
                    rack: r1,
                    field: f1,
                },
                crate::ControlTarget::Zone {
                    rack: r2,
                    field: f2,
                    ..
                },
            ) => r1 == r2 && f1 == f2,
            (ValueInputTarget::DuckDepth { duck: a }, crate::ControlTarget::DuckDepth(b)) => a == b,
            (ValueInputTarget::DuckRecovery { duck: a }, crate::ControlTarget::DuckRecovery(b)) => {
                a == b
            }
            (
                ValueInputTarget::PlacementStart { placement: a },
                crate::ControlTarget::Score(ScoreControl::PlacementStart(b)),
            ) => a == b,
            (
                ValueInputTarget::PlacementLength { placement: a },
                crate::ControlTarget::Score(ScoreControl::PlacementLength(b)),
            ) => a == b,
            (
                ValueInputTarget::PlacementOffset { placement: a },
                crate::ControlTarget::Score(ScoreControl::PlacementOffset(b)),
            ) => a == b,
            _ => false,
        }
    }

    pub(crate) fn is_editing_audio_latency_trim(&self) -> bool {
        self.overlays()
            .value_input()
            .is_some_and(|vi| matches!(vi.target, ValueInputTarget::AudioLatencyTrim))
    }

    pub fn value_cursor(&self) -> Option<ValueCursorView> {
        self.value_cursor_at(self.selected_node()?, self.cursor())
    }

    pub(crate) fn value_cursor_at(&self, id: Id, step: usize) -> Option<ValueCursorView> {
        if self.workspace().pattern_scope() != EditScope::Definition {
            return None;
        }
        let node = self.node(id)?;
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
        let NodeValue::Value(value) = self.resolve_node(node.id, step as i64).ok()? else {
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

    pub fn value_input_view(&self) -> Option<ValueInputView> {
        let input = self.overlays().value_input()?;
        let title = if let ValueInputTarget::NodeValue { node, .. } = &input.target {
            self.node(*node)
                .map_or_else(|| "Missing source".into(), |n| n.display_name())
        } else {
            input.prompt.title.clone()
        };
        let expired = matches!(&input.target,
            ValueInputTarget::Sample { source, .. } if source.current_sample(self).is_none());
        Some(ValueInputView {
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
        })
    }

    pub(super) fn value_canvas(&self) -> bool {
        self.pattern_canvas_focused() && self.value_cursor().is_some()
    }

    fn open_value_input_state(
        &mut self,
        target: ValueInputTarget,
        prompt: ValueInputPrompt,
        initial: String,
        status: String,
    ) -> Result<Outcome> {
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

        self.overlays_mut().open_value_input(Box::new(state));
        self.set_status(status);
        Ok(self.release_held())
    }

    pub(super) fn begin_value_input(&mut self) -> Result<Outcome> {
        self.begin_value_input_with(String::new())
    }

    pub(super) fn begin_value_input_with(&mut self, initial: String) -> Result<Outcome> {
        let value = self.value_cursor().context("Open a literal value source")?;
        ensure!(self.value_canvas(), "Focus the value canvas first");
        self.suspend_follow();
        let title = self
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

    pub(crate) fn begin_param_value_input(
        &mut self,
        address: ParamRef,
        initial: String,
    ) -> Result<Outcome> {
        let (title, subtitle, current_display) = self.param_value_input_meta(address);
        let hint = self.param_units_hint(address);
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
            } if self.sample_target_at(Some(self.layout().focus()))
                == Some((rack, zone, module)) =>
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

    pub(crate) fn begin_zone_field_value_input(
        &mut self,
        rack: Id,
        field: ZoneControl,
        initial: String,
    ) -> Result<Outcome> {
        if field == ZoneControl::Name {
            let zone = self.active_rack_zone(rack).context("Rack zone missing")?.id;
            return self.begin_rename_entity(EntityRef::Zone { rack, zone });
        }
        let Some(units_hint) = field.units_hint() else {
            return Ok(Outcome::default());
        };
        let (title, subtitle, current_display) = self
            .rack(rack)
            .and_then(|r| {
                let voice = r.voice_patch()?;
                let idx = self.active_zone_index(rack, voice);
                let z = voice.zones.get(idx)?;
                let cur = match field {
                    ZoneControl::Name => z.name.clone(),
                    ZoneControl::LowMidi => note_name(z.low_midi),
                    ZoneControl::HighMidi => note_name(z.high_midi),
                    ZoneControl::LowVel => format!("{:.0}%", z.low_vel * 100.0),
                    ZoneControl::HighVel => format!("{:.0}%", z.high_vel * 100.0),
                    ZoneControl::ChokeGroup => z
                        .choke_group
                        .map_or_else(|| "None".into(), |g| format!("Group {g}")),
                    ZoneControl::SamplePath => "—".into(),
                };
                Some((
                    format!("{} · {}", z.name, field.label()),
                    format!("{} · z{}", r.name, z.id),
                    cur,
                ))
            })
            .unwrap_or_else(|| (field.label().into(), "ZONE".into(), "—".into()));
        let status = format!("Exact {title} ({units_hint})");
        self.open_value_input_state(
            ValueInputTarget::ZoneField { rack, field },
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

    pub(crate) fn begin_macro_value_input(
        &mut self,
        index: u8,
        initial: String,
    ) -> Result<Outcome> {
        self.begin_param_value_input(ParamRef::Macro { index }, initial)
    }

    pub(crate) fn begin_duck_depth_value_input(
        &mut self,
        duck: Id,
        initial: String,
    ) -> Result<Outcome> {
        let d = self
            .doc()
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck)
            .context("Duck missing")?;
        let title = format!("{} Depth", d.name);
        let cur = format!("{:.0}%", d.depth * 100.0);
        let status = format!("Exact {title} (0–100%)");
        self.open_value_input_state(
            ValueInputTarget::DuckDepth { duck },
            ValueInputPrompt {
                title,
                subtitle: "SIDECHAIN DUCK DEPTH".into(),
                units_hint: "0–100% (e.g. 65, 65%, or 0.65)".into(),
                current_display: cur,
            },
            initial,
            status,
        )
    }

    pub(crate) fn begin_duck_recovery_value_input(
        &mut self,
        duck: Id,
        initial: String,
    ) -> Result<Outcome> {
        let d = self
            .doc()
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck)
            .context("Duck missing")?;
        let title = format!("{} Recovery", d.name);
        let cur = format!("{:.0}ms", d.recovery_ms);
        let status = format!(
            "Exact {title} ({cur}) · {:.0}..{:.0}ms",
            cadence_core::mixer::DUCK_RECOVERY_MIN_MS,
            cadence_core::mixer::DUCK_RECOVERY_MAX_MS
        );
        self.open_value_input_state(
            ValueInputTarget::DuckRecovery { duck },
            ValueInputPrompt {
                title,
                subtitle: "SIDECHAIN DUCK RECOVERY".into(),
                units_hint: "10..2000 ms (e.g. 120ms, 0.25s)".into(),
                current_display: cur,
            },
            initial,
            status,
        )
    }

    pub(crate) fn begin_placement_start_value_input(
        &mut self,
        placement: Id,
        initial: String,
    ) -> Result<Outcome> {
        let block = self.block(placement).context("Placement missing")?;
        let node_name = match &block.kind {
            BlockKind::Play { placement, .. } => self.project().node_name(placement.node),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let current_display = self.format_placement_starts(block.start_step(), block.home);
        let section_name = self.song_form().placed_in(block.home).map(|p| p.name);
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

    pub(crate) fn begin_placement_length_value_input(
        &mut self,
        placement: Id,
        initial: String,
    ) -> Result<Outcome> {
        let block = self.block(placement).context("Placement missing")?;
        let node_name = match &block.kind {
            BlockKind::Play { placement, .. } => self.project().node_name(placement.node),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let current_length = block.length_steps();
        self.open_value_input_state(
            ValueInputTarget::PlacementLength { placement },
            ValueInputPrompt {
                title: format!("{node_name} Length"),
                subtitle: "PLACEMENT LENGTH".into(),
                units_hint: "whole bars (2 or 2b) or steps (24s, min 4s)".into(),
                current_display: format!("{current_length} steps"),
            },
            initial,
            "Exact placement length (bars e.g. 4, or steps e.g. 24s)".into(),
        )
    }

    pub(crate) fn begin_placement_offset_value_input(
        &mut self,
        placement: Id,
        initial: String,
    ) -> Result<Outcome> {
        let block = self.block(placement).context("Placement missing")?;
        let pl = block
            .as_play()
            .context("Silence block does not have a phase offset")?;
        let node_name = self.project().node_name(pl.node);
        let current_offset = block.offset_steps().unwrap_or(0);
        self.open_value_input_state(
            ValueInputTarget::PlacementOffset { placement },
            ValueInputPrompt {
                title: format!("{node_name} Offset"),
                subtitle: "PLACEMENT PHASE OFFSET".into(),
                units_hint: format!(
                    "signed integer steps (-{MAX_DERIVED_OFFSET}..{MAX_DERIVED_OFFSET})"
                ),
                current_display: format!("{current_offset:+} steps"),
            },
            initial,
            "Exact placement offset (steps)".into(),
        )
    }

    pub(crate) fn begin_pin_value_input(&mut self, pin: ScorePin) -> Result<Outcome> {
        let owner = pin.scope.label(self.doc().project())?;
        let source = if pin.value(self.doc().project())?.is_some() {
            "pinned"
        } else {
            match pin.scope {
                PinScope::Section(_) => "default",
                PinScope::Instance(_) => "inherited",
            }
        };
        let current = self.format_param(pin.address, self.score_pin_native(pin)?);
        let units_hint = self.param_units_hint(pin.address);
        let title = format!("{owner} · {}", self.param_label(pin.address));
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

    pub(crate) fn begin_cue_bar_value_input(&mut self) -> Result<Outcome> {
        let project = self.doc().project();
        let max_bars = project.bars.get();
        let current_bar =
            (project.bar_map().bar_at_step(self.song_step_heard()).bar + 1).min(max_bars);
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

    pub(crate) fn begin_audio_latency_trim_value_input(&mut self) -> Result<Outcome> {
        let current_ms = self.config().audio_input_latency_ms;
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

    pub(crate) fn begin_note_offset_value_input(&mut self) -> Result<Outcome> {
        ensure!(
            self.can_edit_current_node_notes(),
            "Open a literal Notes node, Variation, or Placement scope first"
        );
        let events = self.current_notes()?;
        ensure!(
            !events.is_empty(),
            "Empty step · add a note before editing its offset"
        );
        let voices = self.current_step_voices();
        let current_offset = voices
            .get(self.note_voice().min(voices.len().saturating_sub(1)))
            .map_or(events[0].offset, |v| v.properties.offset);
        self.open_value_input_state(
            ValueInputTarget::NoteOffset,
            ValueInputPrompt {
                title: "Sub-Step Offset".into(),
                subtitle: format!("PATTERN STEP {}", self.cursor() + 1),
                units_hint: "0..0.99 or fraction (e.g. 0, 1/4, 1/3, 1/2, 2/3, 3/4, 0.15)".into(),
                current_display: crate::editing::format_sub_step_offset(current_offset),
            },
            String::new(),
            "Exact sub-step offset (0..0.99 or fraction e.g. 1/3, 1/2, 2/3, 3/4)".into(),
        )
    }

    pub(crate) fn begin_note_sculpt_value_input(
        &mut self,
        node_id: Id,
        step: usize,
        field: crate::radial::NoteSculptField,
    ) -> Result<Outcome> {
        use crate::radial::NoteSculptField;

        ensure!(
            self.can_edit_current_node_notes(),
            "Open a literal Notes node, Variation, or Placement scope first"
        );
        let Some((_, _, current_display)) = self.read_note_sculpt_field(node_id, step, field)
        else {
            self.set_status("Empty step · add a note first");
            return Ok(Outcome::default());
        };
        let units_hint = match field {
            NoteSculptField::Velocity => NodeParam::NotesVel.units_hint(),
            NoteSculptField::Gate => NodeParam::NotesGate.units_hint(),
            NoteSculptField::Probability => NodeParam::ChanceProb.units_hint(),
        };
        let title = field.label().to_string();
        let status = format!("Exact {title} ({units_hint})");
        self.open_value_input_state(
            ValueInputTarget::NoteSculpt { step, field },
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

    pub(crate) fn begin_song_bpm_value_input(&mut self, initial: String) -> Result<Outcome> {
        self.begin_param_value_input(
            ParamRef::Song {
                slot: ConductorSlotParam::Tempo,
            },
            initial,
        )
    }

    pub(crate) fn begin_song_time_signature_value_input(
        &mut self,
        initial: String,
    ) -> Result<Outcome> {
        let current = self.doc().project().time_signature;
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

    pub(crate) fn begin_section_time_signature_value_input(
        &mut self,
        section: Id,
        initial: String,
    ) -> Result<Outcome> {
        let sec = self
            .doc()
            .project()
            .section(section)
            .context("Section missing")?;
        let section_name = sec.name.clone();
        let current_display = match sec.conductor.time_signature {
            Some(ts) => format!("{} ({} steps/bar)", ts.label(), ts.steps_per_bar()),
            None => format!("Inherit ({})", self.doc().project().time_signature.label()),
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

    pub(crate) fn begin_song_key_root_value_input(&mut self, initial: String) -> Result<Outcome> {
        let current_root = self.doc().project().root_midi;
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

    pub(crate) fn begin_song_bars_value_input(&mut self, initial: String) -> Result<Outcome> {
        let current_bars = self.doc().project().bars.get();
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

    pub(crate) fn begin_settings_default_bpm_value_input(
        &mut self,
        initial: String,
    ) -> Result<Outcome> {
        let current_bpm = self.config().default_bpm;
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

    pub(crate) fn begin_settings_default_root_value_input(
        &mut self,
        initial: String,
    ) -> Result<Outcome> {
        let current_root = self.config().default_root_midi;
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

    pub(crate) fn begin_late_tolerance_value_input(&mut self, initial: String) -> Result<Outcome> {
        let current_steps = self.doc().project().timing.late_tolerance_steps;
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

    pub(crate) fn begin_save_filter_groove_input(
        &mut self,
        device: Id,
        compiled: cadence_core::filter_patterns::CompiledFilterPattern,
        suggested_id: u8,
        source_summary: String,
        initial: String,
    ) -> Result<Outcome> {
        self.open_value_input_state(
            ValueInputTarget::SaveFilterGroove { device, compiled },
            ValueInputPrompt {
                title: "Save Filter Groove to Bank".into(),
                subtitle: "FILTER GROOVE BANK  ·  presets/filter_grooves.json".into(),
                units_hint: format!(
                    "Name (auto slot {:02}) or 'NN Name' to target slot 00–127",
                    suggested_id
                ),
                current_display: source_summary,
            },
            initial,
            "Save Filter Groove · name the groove or specify a bank slot".into(),
        )
    }

    pub(crate) fn begin_rack_cable_amount_input(
        &mut self,
        rack: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
    ) -> Result<Outcome> {
        let rack_obj = self.rack(rack).context("Rack missing")?;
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

    pub(crate) fn begin_rack_rename_module(
        &mut self,
        rack: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        self.begin_rename_entity(EntityRef::Module { rack, zone, module })
    }

    pub(crate) fn begin_rack_rename_pin(&mut self, rack: Id, pin_index: usize) -> Result<Outcome> {
        let rack_obj = self.rack(rack).context("Rack missing")?;
        let voice = rack_obj.voice_patch().context("Rack has no voice stage")?;
        let pin = voice
            .panel_pins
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

    pub(crate) fn begin_rename_entity(&mut self, entity: EntityRef) -> Result<Outcome> {
        let project = self.doc().project();
        let (kind_label, subtitle, current_name, units_hint) = match entity {
            EntityRef::Placement(id) => {
                let block = self.block(id).context("Placement missing")?;
                let phrase = block.as_play().context("Silence has no name")?.node;
                return self.begin_rename_entity(EntityRef::Node(phrase));
            }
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
                    format!("{}  ·  {}", self.rack_name(owner), dev.kind.label()),
                    dev.name.clone(),
                    "1–80 printable characters",
                )
            }
            EntityRef::Macro(index) => {
                let owners = self.owners();
                owners
                    .workspace
                    .focus_macro(owners.doc.project(), usize::from(index), None);
                let cur = owners
                    .doc
                    .project()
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
                if self.focused_deck_kind() == Some(DeckKind::Pattern) {
                    self.workspace()
                        .material_state()
                        .edit_scope
                        .ensure_stage_editable()?;
                }
                let node = project.node(id).context("Material node missing")?;
                let uses = match project.pointer_counts().get(&id).copied().unwrap_or(0) {
                    1 => "1 use".into(),
                    uses => format!("{uses} uses"),
                };
                (
                    "Material",
                    format!("MATERIAL  ·  {}  ·  {uses}", node.body.summary()),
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
                    format!("{} · z{zone}", self.rack_name(RackRef::Rack(rack))),
                    item.name.clone(),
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
                    format!("{} · {}", self.rack_name(rack), item.kind.label()),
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
                    format!("{} · {} ({})", rack_obj.name, z.name, m.kind.tag().label()),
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
        let project = self.doc().project();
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
        let block = self.block(placement).context("Placement missing")?;
        let placed = self.song_form().placed_in(block.home);
        let project = self.doc().project();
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
                op: ParsedValueOp::KeepCurrent(Some("Kept current value".into())),
            });
        }
        if is_clear_keyword(trimmed) && address.is_clearable() {
            return Ok(ParsedValueInput {
                preview: Some("Reset to inherited/default".into()),
                op: ParsedValueOp::ResetParam(address),
            });
        }
        let native = self.parse_param_native(address, trimmed)?;
        Ok(ParsedValueInput {
            preview: Some(self.describe_param(address, native)),
            op: ParsedValueOp::Param { address, native },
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
                op: ParsedValueOp::KeepCurrent(status),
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
                        op: ParsedValueOp::NodeValue {
                            node: *node,
                            step: *step,
                            unit: *unit,
                            value: *current_value,
                        },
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
                    op: ParsedValueOp::NodeValue {
                        node: *node,
                        step: *step,
                        unit: *unit,
                        value,
                    },
                })
            }
            ValueInputTarget::NoteOffset => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current sub-step offset".into()));
                }
                let offset = crate::editing::parse_sub_step_offset(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(crate::editing::format_sub_step_offset(offset)),
                    op: ParsedValueOp::NoteOffset(offset),
                })
            }
            ValueInputTarget::NoteSculpt { step, field } => {
                if trimmed.is_empty() {
                    return keep(Some(format!("Kept current {}", field.label())));
                }
                let (native, preview) = App::parse_note_sculpt_input(*field, trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ParsedValueOp::NoteSculpt {
                        step: *step,
                        field: *field,
                        native,
                    },
                })
            }
            ValueInputTarget::Param { address } => self.parse_parameter_entry(*address, trimmed),
            ValueInputTarget::ZoneField { rack, field } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current zone value".into()));
                }
                let (parsed, preview) = self.parse_zone_field_text(*rack, *field, trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ParsedValueOp::ZoneField {
                        rack: *rack,
                        parsed,
                    },
                })
            }
            ValueInputTarget::DuckDepth { duck } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current duck depth".into()));
                }
                let depth = parse_percent(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(format!("{:.0}%", depth * 100.0)),
                    op: ParsedValueOp::DuckDepth { duck: *duck, depth },
                })
            }
            ValueInputTarget::DuckRecovery { duck } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current duck recovery".into()));
                }
                let ms = crate::param_ops::parse_ms(trimmed)?;
                ensure!(
                    ms.is_finite()
                        && (cadence_core::mixer::DUCK_RECOVERY_MIN_MS
                            ..=cadence_core::mixer::DUCK_RECOVERY_MAX_MS)
                            .contains(&ms),
                    "Duck recovery must be {:.0}..{:.0} ms",
                    cadence_core::mixer::DUCK_RECOVERY_MIN_MS,
                    cadence_core::mixer::DUCK_RECOVERY_MAX_MS
                );
                Ok(ParsedValueInput {
                    preview: Some(format!("{ms:.0}ms")),
                    op: ParsedValueOp::DuckRecovery { duck: *duck, ms },
                })
            }
            ValueInputTarget::PlacementStart { placement } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current placement start".into()));
                }
                let start_step = self.resolve_placement_start_input(*placement, trimmed)?;
                let block = self.block(*placement).context("Placement missing")?;
                Ok(ParsedValueInput {
                    preview: Some(self.format_placement_starts(start_step, block.home)),
                    op: ParsedValueOp::PlacementStart {
                        placement: *placement,
                        start_step,
                    },
                })
            }
            ValueInputTarget::PlacementLength { placement } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current placement length".into()));
                }
                let block = self.block(*placement).context("Placement missing")?;
                let meter = self.block_time_signature(&block);
                let length = drafts::form::parse_bar_duration_steps(trimmed, meter)?;
                ensure!(length >= 4, "A placement is at least 4 steps long");
                if let Some(pl) = block.as_play() {
                    ensure!(
                        pl.exceptions.iter().all(|e| e.step < length),
                        "Local exception lies past the shortened end"
                    );
                }
                let end_step = i64::from(block.start_step()) + i64::from(length);
                ensure!(end_step > 0, "Placement must end after bar 1");
                let bar_map = self.doc().project().bar_map();
                let end_bar = bar_map.bars_covering(end_step as u64);
                ensure!(
                    end_bar <= MAX_BARS,
                    "Placement cannot extend past the {MAX_BARS}-bar arrangement limit"
                );
                let spb = meter.steps_per_bar() as u32;
                let preview = if length.is_multiple_of(spb) {
                    let bars = length / spb;
                    format!(
                        "{bars} bar{} ({length} steps)",
                        if bars == 1 { "" } else { "s" }
                    )
                } else {
                    format!("{length} steps")
                };
                let resize = i64::from(length) - i64::from(block.length_steps());
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ParsedValueOp::PlacementLength {
                        placement: *placement,
                        resize,
                    },
                })
            }
            ValueInputTarget::PlacementOffset { placement } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current placement offset".into()));
                }
                let offset: i32 = trimmed
                    .parse()
                    .context("Enter a signed integer step offset")?;
                ensure!(
                    offset.unsigned_abs() <= MAX_DERIVED_OFFSET,
                    "Offset must be within ±{MAX_DERIVED_OFFSET} steps"
                );
                Ok(ParsedValueInput {
                    preview: Some(format!("{offset:+} steps")),
                    op: ParsedValueOp::PlacementOffset {
                        placement: *placement,
                        offset,
                    },
                })
            }
            ValueInputTarget::Pin(pin) => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current pinned value".into()));
                }
                let (value, preview) = if is_clear_keyword(trimmed) {
                    (None, "Unpin (inherit)".into())
                } else {
                    let native = self.parse_param_native(pin.address, trimmed)?;
                    (Some(native), self.describe_param(pin.address, native))
                };
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ParsedValueOp::Pin { pin: *pin, value },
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
                    op: ParsedValueOp::CueBar(bar),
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
                    op: ParsedValueOp::AudioLatencyTrim(ms),
                })
            }
            ValueInputTarget::SongTimeSignature => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let ts = TimeSignature::parse(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(format!("{} ({} steps/bar)", ts.label(), ts.steps_per_bar())),
                    op: ParsedValueOp::SongTimeSignature(ts),
                })
            }
            ValueInputTarget::SectionTimeSignature { section } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current section meter".into()));
                }
                let (time_signature, preview) =
                    if is_clear_keyword(trimmed) || trimmed.eq_ignore_ascii_case("song") {
                        let song = self.doc().project().time_signature;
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
                    op: ParsedValueOp::SectionTimeSignature {
                        section: *section,
                        time_signature,
                    },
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
                    op: ParsedValueOp::SongKeyRoot(midi),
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
                let steps = self.doc().project().bar_map().bar_start(bars);
                Ok(ParsedValueInput {
                    preview: Some(format!("{bars} bars ({steps} steps)")),
                    op: ParsedValueOp::SongBars(bars),
                })
            }
            ValueInputTarget::SettingsDefaultBpm => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let bpm = cadence_core::domain::Bpm::parse(trimmed)?.as_f64();
                Ok(ParsedValueInput {
                    preview: Some(format!("{bpm:.0} BPM")),
                    op: ParsedValueOp::SettingsDefaultBpm(bpm),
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
                    op: ParsedValueOp::SettingsDefaultRoot(midi),
                })
            }
            ValueInputTarget::SettingsLateTolerance => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let steps = parse_late_tolerance_steps(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(format!("{steps} step{}", if steps == 1 { "" } else { "s" })),
                    op: ParsedValueOp::SettingsLateTolerance(steps),
                })
            }
            ValueInputTarget::SaveFilterGroove { device, compiled } => {
                if trimmed.is_empty() && !for_commit {
                    return keep(None);
                }
                let (id, preset, _, replacing) =
                    self.plan_save_filter_groove(*compiled, trimmed)?;
                let verb = if replacing { "Update" } else { "Save" };
                Ok(ParsedValueInput {
                    preview: Some(format!(
                        "{verb} slot {id:02} → '{}' (1/{} · {}st)",
                        preset.name, preset.resolution, preset.length
                    )),
                    op: ParsedValueOp::SaveFilterGroove {
                        device: *device,
                        compiled: *compiled,
                        raw_name: trimmed.to_string(),
                    },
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
                    op: ParsedValueOp::RackConnectCable {
                        rack: *rack,
                        zone: *zone,
                        from_module: *from_module,
                        to_module: *to_module,
                        to_port: *to_port,
                        amount,
                    },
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
                    op: ParsedValueOp::RackRenamePin {
                        rack: *rack,
                        pin_index: *pin_index,
                        target: *target,
                        label: clean,
                    },
                })
            }
            ValueInputTarget::Sample { source, edit } => {
                let (rack, zone, module) = source.current_sample(self).context(SAMPLE_CHANGED)?;
                match *edit {
                    SampleInput::SliceLabel(slice_index) => {
                        let label = (!trimmed.is_empty())
                            .then(|| {
                                drafts::form::validate_printable_name("Slice label", trimmed, 48)
                            })
                            .transpose()?;
                        Ok(ParsedValueInput {
                            preview: label.clone(),
                            op: ParsedValueOp::SampleSliceLabel {
                                rack,
                                zone,
                                module,
                                slice_index,
                                label,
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
                            .loaded_sample_for(rack, zone, module)
                            .context(SAMPLE_CHANGED)?;
                        ensure!(frame < sample.frames, "Frame must be within the sample");
                        Ok(ParsedValueInput {
                            preview: Some(crate::sample_deck::format_sample_time(
                                frame,
                                sample.sample_rate,
                            )),
                            op: ParsedValueOp::SampleCursor {
                                target: (rack, zone, module),
                                frame,
                            },
                        })
                    }
                    SampleInput::Sensitivity => {
                        let norm = parse_percent(trimmed)?;
                        Ok(ParsedValueInput {
                            preview: Some(format!("{:.0}%", norm * 100.0)),
                            op: ParsedValueOp::SampleToolbar(
                                crate::workspace::SampleSetting::Sensitivity(norm),
                            ),
                        })
                    }
                    SampleInput::MinGap => {
                        let v = parse_transient_gap(trimmed)?;
                        Ok(ParsedValueInput {
                            preview: Some(format!("{v:.0}ms")),
                            op: ParsedValueOp::SampleToolbar(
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
                            op: ParsedValueOp::SampleToolbar(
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
                let project = self.doc().project();
                let clean = match entity {
                    EntityRef::Rack(RackRef::Rack(id)) => {
                        drafts::form::validate_new_name(
                            trimmed,
                            project
                                .racks
                                .iter()
                                .filter(|r| r.id != *id)
                                .map(|r| r.name.as_str()),
                            80,
                        )?;
                        trimmed.to_string()
                    }
                    EntityRef::Lane(id) => {
                        drafts::form::validate_new_name(
                            trimmed,
                            project
                                .lanes
                                .iter()
                                .filter(|l| l.id != *id)
                                .map(|l| l.name.as_str()),
                            120,
                        )?;
                        trimmed.to_string()
                    }
                    EntityRef::Effect(_) => {
                        drafts::form::validate_printable_name("Effect", trimmed, 80)?
                    }
                    EntityRef::Macro(_) => drafts::form::validate_printable_name(
                        "Macro",
                        trimmed,
                        cadence_core::macros::MAX_MACRO_NAME_LEN,
                    )?,
                    EntityRef::Section(id) => {
                        drafts::form::validate_new_name(
                            trimmed,
                            project
                                .sections
                                .iter()
                                .filter(|s| s.id != *id)
                                .map(|s| s.name.as_str()),
                            120,
                        )?;
                        trimmed.to_string()
                    }
                    EntityRef::Node(id) => {
                        self.plan_node_rename(*id, Some(trimmed))?;
                        trimmed.to_string()
                    }
                    EntityRef::Module { .. } | EntityRef::Zone { .. } => {
                        drafts::form::validate_printable_name(entity.badge(), trimmed, 32)?
                    }
                    EntityRef::RackMod { .. } => {
                        drafts::form::validate_printable_name("Modulator", trimmed, 80)?
                    }
                    other => bail!("{} entities cannot be renamed here", other.badge()),
                };
                Ok(ParsedValueInput {
                    preview: Some(clean.clone()),
                    op: ParsedValueOp::RenameEntity {
                        entity: *entity,
                        name: clean,
                    },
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

    pub(super) fn handle_value_input(&mut self, key: KeyEvent) -> Result<Outcome> {
        if key.code == crate::commands::dialog::CANCEL
            || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
        {
            self.overlays_mut().take_value_input();
            self.set_status("Value entry cancelled");
            return Ok(Outcome::default());
        }
        if key.modifiers.contains(KeyModifiers::ALT)
            || (key.modifiers.contains(KeyModifiers::CONTROL)
                && key.code != crate::commands::CLEAR_TEXT)
        {
            return Ok(Outcome::default());
        }
        if key.code == crate::commands::dialog::ACCEPT {
            if key.kind == KeyEventKind::Repeat {
                return Ok(Outcome::default());
            }
            let input = self
                .overlays()
                .value_input()
                .context("Value entry missing")?
                .clone();
            let result = self.commit_value_input(&input);
            return match result {
                Ok(outcome) => {
                    self.overlays_mut().take_value_input();
                    Ok(outcome)
                }
                Err(error) => {
                    let message = format!("{error:#}");
                    if let Some(v) = self.overlays_mut().value_input_mut() {
                        v.error = Some(message.clone());
                        v.live_preview = None;
                    }
                    self.set_status(message);
                    Ok(Outcome::default())
                }
            };
        }
        let Some(mut state) = self.overlays_mut().take_value_input() else {
            return Ok(Outcome::default());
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
            self.refresh_value_input_validation(&mut state);
        }
        self.overlays_mut().open_value_input(state);
        Ok(Outcome::default())
    }

    fn commit_value_input(&mut self, input: &ValueInput) -> Result<Outcome> {
        let parsed = self.parse_value_input(&input.target, &input.text, true)?;
        self.apply_parsed_value_op(parsed.op)
    }

    fn apply_parsed_value_op(&mut self, op: ParsedValueOp) -> Result<Outcome> {
        match op {
            ParsedValueOp::KeepCurrent(status) => {
                if let Some(msg) = status {
                    self.set_status(msg);
                }
                Ok(Outcome::default())
            }
            ParsedValueOp::NodeValue {
                node,
                step,
                unit,
                value,
            } => {
                ensure!(
                    self.node(node).is_some_and(
                        |n| matches!(&n.body, NodeBody::Values { unit: u, .. } if *u == unit)
                    ),
                    "The value source changed; cancel and reopen the field"
                );
                let edit = Edit::SetValue {
                    node,
                    step: step as u32,
                    value: Some(value),
                };
                let outcome = self.commit_material_edit(edit)?;
                self.set_status(format!(
                    "Value committed at step {} / offset {step}",
                    step + 1
                ));
                Ok(outcome)
            }
            ParsedValueOp::NoteOffset(offset) => self.set_selected_voice_offset(offset),
            ParsedValueOp::NoteSculpt {
                step,
                field,
                native,
            } => self.set_note_sculpt_field_native_with_key(step, field, native, None),
            ParsedValueOp::Param { address, native } => {
                if let ParamRef::Macro { index } = address {
                    return self.set_macro_by_hand(index, native, false);
                }
                if let Some(target) = self.driven_target(address) {
                    let norm = self
                        .normalized_for_native(address, native)
                        .context("That value has no position on the control")?;
                    let (_, name) = self.format_macro_target(address);
                    return self.ride(target, &name, norm);
                }
                let out = self.set_param(address, native)?;
                self.append_macro_override_status(address);
                Ok(out)
            }
            ParsedValueOp::ResetParam(address) => self.reset_param_default(address),
            ParsedValueOp::ZoneField { rack, parsed } => {
                self.commit_parsed_zone_field(rack, parsed)
            }
            ParsedValueOp::DuckDepth { duck, depth } => {
                let mut updated = self
                    .doc()
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == duck)
                    .context("Duck missing")?
                    .clone();
                updated.depth = depth;
                let label = format!("{} depth → {:.0}%", updated.name, updated.depth * 100.0);
                self.commit(vec![Edit::PutDuck { duck: updated }], label)
            }
            ParsedValueOp::DuckRecovery { duck, ms } => {
                let mut updated = self
                    .doc()
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == duck)
                    .context("Duck missing")?
                    .clone();
                updated.recovery_ms = ms;
                let label = format!("{} recovery → {:.0}ms", updated.name, updated.recovery_ms);
                self.commit(vec![Edit::PutDuck { duck: updated }], label)
            }
            ParsedValueOp::PlacementStart {
                placement,
                start_step,
            } => {
                let block = self.block(placement).context("Placement missing")?;
                if start_step == block.start_step() {
                    self.set_status("Kept current placement start");
                    return Ok(Outcome::default());
                }
                let length = i64::from(block.length_steps());
                self.set_placement_span(placement, i64::from(start_step), length, true, true, false)
            }
            ParsedValueOp::PlacementLength { placement, resize } => {
                if resize == 0 {
                    self.set_status("Kept current placement length");
                    return Ok(Outcome::default());
                }
                self.reshape_placement(placement, 0, resize, false)
            }
            ParsedValueOp::PlacementOffset { placement, offset } => {
                self.set_score_offset(placement, offset, None)
            }
            ParsedValueOp::Pin { pin, value } => self.set_score_pin(pin, value, None),
            ParsedValueOp::CueBar(bar) => self.apply_cue_bar(bar - 1),
            ParsedValueOp::AudioLatencyTrim(ms) => {
                self.configure_audio_input([crate::preferences::InputEdit::Latency(ms)])
            }
            ParsedValueOp::SongTimeSignature(time_signature) => {
                self.apply_set_time_signature(time_signature)
            }
            ParsedValueOp::SectionTimeSignature {
                section,
                time_signature,
            } => self.apply_set_section_time_signature(section, time_signature),
            ParsedValueOp::SongKeyRoot(root_midi) => {
                let scale = self.doc().project().scale.clone();
                let label = format!(
                    "Key → {} {}",
                    note_name(root_midi),
                    cadence_core::music::scale_label(&scale)
                );
                self.commit(vec![Edit::SetKey { root_midi, scale }], label)
            }
            ParsedValueOp::SongBars(bars) => self.commit(
                vec![Edit::SetBars { bars }],
                format!("Arrangement length → {bars} bars"),
            ),
            ParsedValueOp::SettingsDefaultBpm(bpm) => {
                let message = self.preferences_mut().default_bpm(bpm)?;
                self.set_status(message);
                Ok(Outcome::default())
            }
            ParsedValueOp::SettingsDefaultRoot(midi) => {
                let message = self.preferences_mut().default_root(midi)?;
                self.set_status(message);
                Ok(Outcome::default())
            }
            ParsedValueOp::SettingsLateTolerance(steps) => {
                let mut timing = self.doc().project().timing;
                timing.late_tolerance_steps = steps;
                self.commit(
                    vec![Edit::SetLiveTiming { timing }],
                    format!(
                        "Late tolerance → {steps} step{}",
                        if steps == 1 { "" } else { "s" }
                    ),
                )
            }
            ParsedValueOp::SaveFilterGroove {
                device,
                compiled,
                raw_name,
            } => self.commit_save_filter_groove(device, compiled, &raw_name),
            ParsedValueOp::RackConnectCable {
                rack,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => self.apply_rack_connect_cable(rack, zone, from_module, to_module, to_port, amount),
            ParsedValueOp::RackRenamePin {
                rack,
                pin_index,
                target,
                label,
            } => {
                let pin = cadence_core::rack::PanelPin {
                    target,
                    label: label.clone(),
                };
                self.commit(
                    vec![Edit::PinPanelControl {
                        rack,
                        pin,
                        index: Some(pin_index),
                    }],
                    format!("Renamed Quick Pin → '{label}'"),
                )
            }
            ParsedValueOp::SampleSliceLabel {
                rack,
                zone,
                module,
                slice_index,
                label,
            } => {
                let mut slices = self
                    .sampler_module_at(rack, zone, module)
                    .context("Sampler module missing")?
                    .slices
                    .clone();
                slices
                    .get_mut(slice_index)
                    .context("Slice marker missing")?
                    .label = label;
                self.apply_set_sampler_slices(rack, zone, module, slices)
            }
            ParsedValueOp::SampleCursor { target, frame } => {
                self.seek_sample_frame(target, frame);
                Ok(Outcome::default())
            }
            ParsedValueOp::SampleToolbar(value) => {
                let message = self.workspace_mut().apply_sample_setting(value);
                self.set_status(message);
                Ok(Outcome::default())
            }
            ParsedValueOp::RenameEntity { entity, name } => match entity {
                EntityRef::Rack(RackRef::Rack(rack)) => self.apply_rename_rack(rack, name),
                EntityRef::Lane(lane) => self.apply_rename_lane(lane, name),
                EntityRef::Effect(device) => self.apply_rename_effect(device, name),
                EntityRef::Macro(index) => self.apply_rename_macro(index, name),
                EntityRef::Section(section) => self.apply_rename_section(section, name),
                EntityRef::Node(node) => {
                    let (edit, label) = self.plan_node_rename(node, Some(&name))?;
                    if self.node(node).and_then(Node::name_str) == Some(name.as_str()) {
                        return Ok(Outcome::default());
                    }
                    self.commit_material(vec![edit], label)
                }
                EntityRef::Zone { rack, zone } => self.rename_zone(rack, zone, &name),
                EntityRef::RackMod { rack, modulator } => {
                    self.commit_edit(Edit::UpdateRackModulator {
                        rack,
                        modulator,
                        name: Some(name),
                        bypassed: None,
                        trigger_lane: None,
                    })
                }
                EntityRef::Module { rack, zone, module } => {
                    self.apply_rack_rename_module(rack, zone, module, name)
                }
                other => bail!("{} entities cannot be renamed here", other.badge()),
            },
        }
    }

    pub(crate) fn begin_rename_sample_slice(
        &mut self,
        rack: Id,
        zone: u16,
        module: u16,
        slice_index: usize,
    ) -> Result<Outcome> {
        let target = SampleInput::SliceLabel(slice_index).capture(self, (rack, zone, module))?;
        let current_label = self
            .sampler_module_at(rack, zone, module)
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

    pub(crate) fn begin_sample_toolbar_value_input(
        &mut self,
        field: SampleToolbarField,
    ) -> Result<Outcome> {
        let target @ (rack, zone, module) = self
            .sample_target_at(Some(self.layout().focus()))
            .context("Open a sampler first")?;
        let (edit, current_display, units_hint) = match field {
            SampleToolbarField::Sensitivity => (
                SampleInput::Sensitivity,
                format!("{:.0}%", self.workspace().sample().sensitivity() * 100.0),
                "0–100% (e.g. 60, 60%, or 0.6)".to_owned(),
            ),
            SampleToolbarField::MinGap => (
                SampleInput::MinGap,
                format!("{:.0}ms", self.workspace().sample().min_gap_ms()),
                format!("{MIN_TRANSIENT_GAP_MS}–{MAX_TRANSIENT_GAP_MS} ms (refractory gap)"),
            ),
            SampleToolbarField::GridDivisions => (
                SampleInput::GridDivisions,
                format!("{}", self.workspace().sample().grid_divisions()),
                format!(
                    "{}..{} equal divisions",
                    crate::workspace::GRID_DIVISIONS.start(),
                    crate::workspace::GRID_DIVISIONS.end()
                ),
            ),
            SampleToolbarField::LoopXfade => {
                return self.begin_param_value_input(
                    ParamRef::Module {
                        rack,
                        zone,
                        module,
                        param: ModuleParam::LoopXfade,
                    },
                    String::new(),
                )
            }
            SampleToolbarField::Cursor => {
                let Some(last) = self.module_sample_frames(rack, zone, module).checked_sub(1)
                else {
                    return self.sample_deck_browse_assign(target);
                };
                (
                    SampleInput::Cursor,
                    self.sample_ui().cursor_frame().to_string(),
                    format!("Frame 0..{last}"),
                )
            }
            SampleToolbarField::SnapZero => return Ok(self.toggle_sample_snap()),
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
    }

    pub(super) fn delete_value_point(&mut self) -> Result<Outcome> {
        let point = self.value_cursor().context("Open a literal value source")?;
        if !point.authored {
            self.set_status("This is a held/interpolated value, not an authored point");
            return Ok(Outcome::default());
        }
        ensure!(
            point.deletable(),
            "A value curve needs one point; edit its value instead of deleting the last point"
        );
        self.commit_material_edit(Edit::SetValue {
            node: point.node,
            step: point.offset as u32,
            value: None,
        })
    }

    pub(crate) fn set_value_mode(
        &mut self,
        node_id: Id,
        mode: Option<ValueMode>,
    ) -> Result<Outcome> {
        // PutNode replaces the whole curve. Read its scoped breakpoints before editing.
        let scope = self
            .layout()
            .focused()
            .filter(|deck| deck.kind == DeckKind::Pattern)
            .and_then(|deck| deck.state.material.edit_scope.override_scope());
        let (effective, _) = self.project().resolve_node_override(scope, node_id);
        let (edit, label) = plan_value_mode(self.project(), effective, mode)?;
        self.commit_material(vec![edit], label)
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

pub(super) fn plan_value_mode(
    project: &Project,
    node_id: Id,
    mode: Option<ValueMode>,
) -> Result<(Edit, String)> {
    let mut node = project
        .node(node_id)
        .context("Select a value source")?
        .clone();
    let name = node.display_name();
    let current = editable_value_mode(&node.body)
        .context("Degree offsets use Hold; normalized Values support Hold and Ramp")?;
    let NodeBody::Values {
        mode: interpolation,
        ..
    } = &mut node.body
    else {
        bail!("Select a literal Values source")
    };
    *interpolation = mode.unwrap_or_else(|| current.toggle());
    let label = format!("Value mode for '{name}' → {}", interpolation.label());
    Ok((Edit::PutNode { node }, label))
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
        let mut app = App::new_in_memory(project, "cable-input.json".into()).unwrap();
        let address = ParamRef::Cable {
            rack: 1,
            zone: 1,
            cable: 5,
        };
        let hint = app.param_units_hint(address);
        assert!(hint.contains("octaves") && hint.contains("-6..+6"));
        app.begin_rack_cable_amount_input(1, 1, 4, 2, InPort::Cv)
            .unwrap();
        assert_eq!(app.value_input_view().unwrap().units_hint, hint);
        app.press_keys(["Esc"]).unwrap();
        app.begin_rack_cable_amount_input(1, 1, 4, 1, InPort::PwCv)
            .unwrap();
        assert!(app
            .value_input_view()
            .unwrap()
            .units_hint
            .contains("-45%..+45%"));
        app.press_keys([KeyStep::text("50%")]).unwrap();
        assert!(app.value_input_view().unwrap().error.is_some());
    }

    #[test]
    fn percent_value_input_targets_accept_bare_percent_and_prompt_uniformly() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/tmp/pct-vi.json"))
            .expect("init app");
        let rack_id = app.doc().project().racks[0].id;
        let lane_id = app.doc().project().lanes[0].id;
        app.apply(Action::CreateRack {
            name: "Verb".into(),
            role: cadence_core::mixer::RackRole::Return,
            sound: None,
        })
        .unwrap();
        let ret_id = app
            .doc()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "Verb")
            .unwrap()
            .id;
        app.apply(Action::AddDuck {
            name: "Pump".into(),
            source_lane: lane_id,
            target: RackRef::Rack(rack_id),
            depth: 0.25,
            recovery_ms: 120.0,
        })
        .unwrap();
        let duck_id = app.doc().project().ducks.last().unwrap().id;

        // 1. Macro dial (`Exact M1 · ... (0–100%)`): bare "60" -> 0.60.
        app.begin_macro_value_input(0, String::new()).unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        let mac_val = app.doc().project().macro_control(0).unwrap().value;
        assert!((mac_val - 0.60).abs() < 1e-6);

        // 2. Send (`ParamRef::Send`): bare "60" -> 0.60.
        let send_addr = ParamRef::Send {
            rack: RackRef::Rack(rack_id),
            target: ret_id,
        };
        app.begin_param_value_input(send_addr, String::new())
            .unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.read_param_normalized(send_addr).unwrap() - 0.60).abs() < 1e-6);

        // 3. DuckDepth: bare "60" -> 0.60.
        app.begin_duck_depth_value_input(duck_id, String::new())
            .unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        let depth = app
            .doc()
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck_id)
            .unwrap()
            .depth;
        assert!((depth - 0.60).abs() < 1e-6);

        // 4. Placement Dynamics via ParamRef::Placement: "60%" -> 0.60, "clear" -> None.
        let pl_id = app.doc().project().lanes[0].placements[0].id;
        let pl_dyn = ParamRef::Placement {
            placement: pl_id,
            slot: VoiceSlotParam::Dynamics,
        };
        app.begin_param_value_input(pl_dyn, String::new()).unwrap();
        app.press_keys([KeyStep::text("60%"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.placement(pl_id).unwrap().1.voice.dynamics.unwrap() - 0.60).abs() < 1e-6);
        app.begin_param_value_input(pl_dyn, String::new()).unwrap();
        app.press_keys([KeyStep::text("clear"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!(app.placement(pl_id).unwrap().1.voice.dynamics.is_none());

        // 5. Zone velocity bounds (`LowVel` & `HighVel`): bare "60" & "85" -> 0.60 & 0.85.
        app.begin_zone_field_value_input(rack_id, ZoneControl::LowVel, String::new())
            .unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        app.begin_zone_field_value_input(rack_id, ZoneControl::HighVel, String::new())
            .unwrap();
        assert!(
            app.status().contains("(0–100%)"),
            "status: {}",
            app.status()
        );
        app.press_keys([KeyStep::text("85"), KeyStep::stroke("Enter")])
            .unwrap();
        let zone = &app.voice_patch(rack_id).unwrap().zones[0];
        assert!((zone.low_vel - 0.60).abs() < 1e-6);
        assert!((zone.high_vel - 0.85).abs() < 1e-6);

        // The Sample tile owns its toolbar settings.
        app.apply(Action::SetRackPatch {
            rack: rack_id,
            patch: RackPatch::default_sampler(),
        })
        .unwrap();
        app.open_deck(DeckKind::Sample).unwrap();
        app.begin_sample_toolbar_value_input(SampleToolbarField::Sensitivity)
            .unwrap();
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.workspace().sample().sensitivity() - 0.60).abs() < 1e-6);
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
        let song_pl_id = song_app.doc().project().lanes[0].placements[0].id;
        let orig_start = song_app.block(song_pl_id).unwrap().start_step();
        song_app
            .begin_placement_start_value_input(song_pl_id, String::new())
            .unwrap();
        song_app
            .press_keys([KeyStep::text("-4s"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(song_app.mode_name(), "VALUE ENTRY");
        assert!(
            song_app
                .value_input_view()
                .unwrap()
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Song placements cannot start before bar 1")),
            "song placement must reject negative pickup"
        );
        song_app.press_keys(["Esc"]).unwrap();
        assert_eq!(song_app.block(song_pl_id).unwrap().start_step(), orig_start);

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
        app.begin_placement_start_value_input(chorus_item_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-4s")]).unwrap();
        assert_eq!(
            app.value_input_view().unwrap().live_preview.as_deref(),
            Some("bar 8 · step 13 (-4 steps before Chorus)")
        );
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(
            app.doc().project().section(chorus_sec_id).unwrap().items[0].start_step(),
            -4
        );
        assert_eq!(app.block(chorus_item_id).unwrap().start_step(), 124);

        // `-2` -> song step 126 (local -2).
        app.begin_placement_start_value_input(chorus_item_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-2"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.doc().project().section(chorus_sec_id).unwrap().items[0].start_step(),
            -2
        );
        assert_eq!(app.block(chorus_item_id).unwrap().start_step(), 126);

        // `-1b` -> song step 112 (local -16).
        app.begin_placement_start_value_input(chorus_item_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-1b"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.doc().project().section(chorus_sec_id).unwrap().items[0].start_step(),
            -16
        );
        assert_eq!(app.block(chorus_item_id).unwrap().start_step(), 112);

        // 3. Section at bar 1 (step 0) accepts `-4s` (clipped bar-1 pickup at song step -4)
        //    and rejects `-24s` (would end at step 0).
        app.begin_placement_start_value_input(intro_item_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-4s")]).unwrap();
        assert_eq!(
            app.value_input_view().unwrap().live_preview.as_deref(),
            Some("4 steps before bar 1 (-4 steps before Intro)")
        );
        app.press_keys(["Enter"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(
            app.doc().project().section(intro_sec_id).unwrap().items[0].start_step(),
            -4
        );
        assert_eq!(app.block(intro_item_id).unwrap().start_step(), -4);

        app.begin_placement_start_value_input(intro_item_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-24s"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.mode_name(), "VALUE ENTRY");
        assert!(app
            .value_input_view()
            .unwrap()
            .error
            .as_deref()
            .is_some_and(|e| e.contains("Placement must end after bar 1")));
        app.press_keys(["Esc"]).unwrap();

        // 4. Instance override (`Home::Instance`) also accepts `-4s` pickup cleanly.
        app.apply(Action::SelectPlacement {
            placement: chorus_item_id,
        })
        .unwrap();
        app.apply(Action::OwnSectionBlock {
            placement: Some(chorus_item_id),
        })
        .unwrap();
        let own_id = app
            .doc()
            .project()
            .instances
            .iter()
            .find(|i| i.id == chorus_inst_id)
            .unwrap()
            .overrides[0]
            .id();
        app.begin_placement_start_value_input(own_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-4s"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert_eq!(app.block(own_id).unwrap().start_step(), 124);
    }

    #[test]
    fn value_input_derives_return_mode_dynamically_and_preserves_from_here_fork_repeat() {
        let mut app = App::new_in_memory(Project::demo(), "val-return-repeat.json".into()).unwrap();

        // 1. Invoking Song BPM / Key Root / Bars ValueInput from Studio returns to Studio (never ghost SongProperties).
        app.begin_song_bpm_value_input(String::new()).unwrap();
        assert_eq!(app.mode_name(), "VALUE ENTRY");
        app.press_keys(["1", "3", "0", "Enter"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");
        assert!(app.overlays().song_props().is_none());
        assert!((app.doc().project().bpm.as_f64() - 130.0).abs() < 1e-6);

        app.begin_song_bars_value_input(String::new()).unwrap();
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");

        // A from-here edit belongs to the new branch and is undone as a unit.
        let before = app.project().clone();
        let val_node_id = app
            .doc()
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
                ) && app.doc().project().lanes.iter().any(|l| {
                    l.placements
                        .iter()
                        .any(|p| app.doc().project().derives_from(p.node, n.id))
                })
            })
            .expect("demo placed Values(Degrees) node")
            .id;
        app.set_arrange_cursor(None, 16);
        app.select_node(val_node_id).unwrap();
        app.press_keys(["g", "p"]).unwrap();
        app.set_cursor(0);
        app.set_from_here(true);
        app.begin_value_input().unwrap();
        app.press_keys([KeyStep::text("3"), KeyStep::stroke("Enter")])
            .unwrap();
        let forked_id = app.selected_node().expect("selected node after fork");
        assert_ne!(
            forked_id, val_node_id,
            "from_here must fork the Values node"
        );
        assert!(
            matches!(app.resolve_node(forked_id,0).unwrap(), NodeValue::Value(value) if value==3.0)
        );
        assert_eq!(app.node(val_node_id), before.node(val_node_id));
        app.apply(Action::Undo).unwrap();
        assert_eq!(app.project(), &before);
    }

    #[test]
    fn rename_enters_with_selected_text_and_commits_to_stable_zone_and_modulator_ids() {
        let mut p = Project::demo();
        let rack = p.racks[0].id;
        let zone = p.voice_patch(rack).unwrap().zones[0].id;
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
            let before = app.project().entity_name(entity);
            app.begin_rename_entity(entity).unwrap();
            let input = app.value_input_view().unwrap();
            assert_eq!(input.title, title);
            assert!(input.select_all);
            app.press_key("Backspace").unwrap();
            assert!(app.value_input_view().unwrap().input.is_empty());
            app.type_text(name).unwrap();
            app.press_key("Enter").unwrap();
            assert_eq!(app.project().entity_name(entity), name);
            app.apply(Action::Undo).unwrap();
            assert_eq!(app.project().entity_name(entity), before);
        }
    }

    #[test]
    fn unified_entity_rename_value_input_renames_module_and_rejects_master() {
        let mut app = App::new_in_memory(Project::demo(), "entity-rename.json".into()).unwrap();
        let rack_id = app.doc().project().voice_racks().next().unwrap().id;
        let zone_id = app.voice_patch(rack_id).unwrap().zones[0].id;
        let mod_id = app.voice_patch(rack_id).unwrap().zones[0].modules[0].id;

        // Master rack rename is rejected cleanly via EntityRef::Rack(RackRef::Master).
        assert!(app
            .begin_rename_entity(EntityRef::Rack(RackRef::Master))
            .is_err());

        // Module rename routes through ValueInputTarget::RenameEntity(EntityRef::Module { .. }).
        app.begin_rack_rename_module(rack_id, zone_id, mod_id)
            .unwrap();
        assert_eq!(app.mode_name(), "VALUE ENTRY");
        app.press_keys([KeyStep::text("LeadOsc"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.voice_patch(rack_id)
                .unwrap()
                .zone(zone_id)
                .unwrap()
                .module(mod_id)
                .unwrap()
                .name,
            "LeadOsc"
        );
    }
}
