//! Session-only unified scalar entry (`ValueInput` overlay) and authored-point navigation.
//!
//! Handles exact value entry across Node Values, Instrument / Effect / Channel / Send / Zone /
//! Score `ParamAddress` controls, Placement voice slots, Section/Instance pinned values, Rack
//! structural zone fields, Macro dials, Placement spans, and Song Properties (BPM, Key Root,
//! Length) with live keystroke parse validation.
use super::*;
use crate::param_ops::{parse_normalized, parse_percent};
use cadence_core::material::{DEGREE_OFFSET, MAX_BARS};
use cadence_core::music::{note_name, parse_root_midi, TimeSignature, MAX_STEPS_PER_BAR};

fn parse_sample_sensitivity(trimmed: &str) -> Result<f32> {
    let norm = parse_percent(trimmed).context("Enter 5%..100% (e.g. 60, 60%, or 0.6)")?;
    ensure!(
        (0.05..=1.0).contains(&norm),
        "Sensitivity must be 5%..100% (0.05..1.0)"
    );
    Ok(norm)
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

#[derive(Clone, Debug)]
pub(super) enum ValueInputTarget {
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
        address: ParamAddress,
    },
    ZoneField {
        instrument: Id,
        field: ZoneControl,
    },
    Macro {
        index: u8,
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
    SectionValue {
        section: Id,
        address: ParamAddress,
    },
    InstanceValue {
        instance: Id,
        address: ParamAddress,
    },
    CueBar {
        max_bars: usize,
    },
    AudioLatencyTrim,
    SongBpm,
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
        instrument: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        to_kind: ModuleKindTag,
        default_amount: f32,
    },
    RackRenameModule {
        instrument: Id,
        zone: u16,
        module: u16,
    },
    RackRenamePin {
        instrument: Id,
        pin_index: usize,
        target: cadence_core::params::InstrumentParam,
    },
    SampleSliceLabel {
        instrument: Id,
        zone: u16,
        module: u16,
        slice_index: usize,
    },
    SampleToolbar {
        field: SampleToolbarField,
    },
    RenameEntity(RenameEntity),
}

/// Entity target for the unified lightweight single-line rename popover (`ValueInput`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenameEntity {
    Instrument(Id),
    Lane(Id),
    Channel(Id),
    Effect(Id),
    Macro(u8),
    Node(Id),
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
        address: ParamAddress,
        native: f32,
    },
    ResetParam(ParamAddress),
    ZoneField {
        instrument: Id,
        parsed: crate::zones::ParsedZoneField,
    },
    Macro {
        index: u8,
        value: f32,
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
    SectionValue {
        section: Id,
        address: ParamAddress,
        value: Option<f32>,
    },
    InstanceValue {
        instance: Id,
        address: ParamAddress,
        value: Option<f32>,
    },
    CueBar(usize),
    AudioLatencyTrim(f32),
    SongBpm(f64),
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
        instrument: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
        amount: f32,
    },
    RackRenameModule {
        instrument: Id,
        zone: u16,
        module: u16,
        name: String,
    },
    RackRenamePin {
        instrument: Id,
        pin_index: usize,
        target: cadence_core::params::InstrumentParam,
        label: String,
    },
    SampleSliceLabel {
        instrument: Id,
        zone: u16,
        module: u16,
        slice_index: usize,
        label: Option<String>,
    },
    SampleToolbarSensitivity(f32),
    SampleToolbarMinGap(f32),
    SampleToolbarGridDivisions(usize),
    RenameEntity {
        entity: RenameEntity,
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
        let Some(vi) = self.overlays.value_input() else {
            return false;
        };
        match (&vi.target, target) {
            (
                ValueInputTarget::Param { address: a }
                | ValueInputTarget::SectionValue { address: a, .. }
                | ValueInputTarget::InstanceValue { address: a, .. },
                crate::ControlTarget::Param(b),
            ) => a == b,
            (ValueInputTarget::Macro { index: a }, crate::ControlTarget::Macro(b)) => a == b,
            (
                ValueInputTarget::Macro { index: a },
                crate::ControlTarget::Param(ParamAddress::Macro { index: b }),
            ) => a == b,
            (
                ValueInputTarget::ZoneField {
                    instrument: i1,
                    field: f1,
                },
                crate::ControlTarget::Zone {
                    instrument: i2,
                    field: f2,
                    ..
                },
            ) => i1 == i2 && f1 == f2,
            (ValueInputTarget::DuckDepth { duck: a }, crate::ControlTarget::DuckDepth(b)) => a == b,
            (ValueInputTarget::DuckRecovery { duck: a }, crate::ControlTarget::DuckRecovery(b)) => {
                a == b
            }
            (
                ValueInputTarget::PlacementStart { placement: a },
                crate::ControlTarget::PlacementStart(b),
            ) => a == b,
            (
                ValueInputTarget::PlacementLength { placement: a },
                crate::ControlTarget::PlacementLength(b),
            ) => a == b,
            (
                ValueInputTarget::PlacementOffset { placement: a },
                crate::ControlTarget::PlacementOffset(b),
            ) => a == b,
            _ => false,
        }
    }

    pub(crate) fn is_editing_audio_latency_trim(&self) -> bool {
        self.overlays
            .value_input()
            .is_some_and(|vi| matches!(vi.target, ValueInputTarget::AudioLatencyTrim))
    }

    pub fn value_cursor(&self) -> Option<ValueCursorView> {
        if self.scope != EditScope::Definition {
            return None;
        }
        let node = self.selected_node_object()?;
        let NodeBody::Values {
            unit,
            mode,
            points,
            period,
        } = &node.body
        else {
            return None;
        };
        if points.is_empty() || self.cursor >= *period as usize {
            return None;
        }
        let NodeValue::Value(value) = self.resolve_node(node.id, self.cursor as i64).ok()? else {
            return None;
        };
        let point_index = points.iter().position(|p| p.step as usize == self.cursor);
        let after = points.partition_point(|p| p.step as usize <= self.cursor);
        let previous = if after == 0 {
            points.len() - 1
        } else {
            after - 1
        };
        Some(ValueCursorView {
            node: node.id,
            step: self.cursor + 1,
            offset: self.cursor,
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
        let input = self.overlays.value_input()?;
        let title = if let ValueInputTarget::NodeValue { node, .. } = &input.target {
            self.node(*node)
                .map_or_else(|| "Missing source".into(), |n| n.display_name())
        } else {
            input.prompt.title.clone()
        };
        Some(ValueInputView {
            title,
            subtitle: input.prompt.subtitle.clone(),
            units_hint: input.prompt.units_hint.clone(),
            current_display: input.prompt.current_display.clone(),
            input: input.text.clone(),
            live_preview: input.live_preview.clone(),
            error: input.error.clone(),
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
        self.input.count = None;
        self.overlays.open_value_input(Box::new(state));
        self.status = status;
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
            "Exact value · Enter commits · Esc cancels".into(),
        )
    }

    pub(crate) fn begin_param_value_input(
        &mut self,
        address: ParamAddress,
        initial: String,
    ) -> Result<Outcome> {
        let (title, subtitle, current_display) = self.param_value_input_meta(address);
        let units_hint = self.param_units_hint(address);
        let status = format!("Exact {title} ({units_hint}) · Enter applies · Esc cancels");
        self.open_value_input_state(
            ValueInputTarget::Param { address },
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

    pub(crate) fn begin_zone_field_value_input(
        &mut self,
        instrument: Id,
        field: ZoneControl,
        initial: String,
    ) -> Result<Outcome> {
        let Some(units_hint) = field.units_hint() else {
            return Ok(Outcome::default());
        };
        let (title, subtitle, current_display) = self
            .instrument(instrument)
            .and_then(|inst| {
                let idx = self.active_zone_index(&inst.rack);
                let z = inst.rack.zones.get(idx)?;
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
                    format!("{} · z{}", inst.name, z.id),
                    cur,
                ))
            })
            .unwrap_or_else(|| (field.label().into(), "ZONE".into(), "—".into()));
        let status = format!("Exact {title} ({units_hint}) · Enter applies · Esc cancels");
        self.open_value_input_state(
            ValueInputTarget::ZoneField { instrument, field },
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
        let (name, cur) = self
            .doc
            .project()
            .macro_control(index)
            .map(|m| (m.name.clone(), format!("{:.0}%", m.value * 100.0)))
            .unwrap_or_else(|| (format!("Macro {}", usize::from(index) + 1), "0%".into()));
        let title = format!("M{} · {name}", usize::from(index) + 1);
        let status = format!("Exact {title} (0–100%) · Enter applies · Esc cancels");
        self.open_value_input_state(
            ValueInputTarget::Macro { index },
            ValueInputPrompt {
                title,
                subtitle: "MACRO DIAL".into(),
                units_hint: "0–100% (e.g. 60, 60%, or 0.6)".into(),
                current_display: cur,
            },
            initial,
            status,
        )
    }

    pub(crate) fn begin_duck_depth_value_input(
        &mut self,
        duck: Id,
        initial: String,
    ) -> Result<Outcome> {
        let d = self
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck)
            .context("Duck missing")?;
        let title = format!("{} Depth", d.name);
        let cur = format!("{:.0}%", d.depth * 100.0);
        let status = format!("Exact {title} (0–100%) · Enter applies · Esc cancels");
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
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck)
            .context("Duck missing")?;
        let title = format!("{} Recovery", d.name);
        let cur = format!("{:.0}ms", d.recovery_ms);
        let status = format!(
            "Exact {title} ({cur}) · {:.0}..{:.0}ms · Enter applies · Esc cancels",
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
            BlockKind::Play { placement, .. } => self.node_name(placement.node),
            BlockKind::Silence { .. } => "Silence".to_string(),
        };
        let current_display = self.format_placement_starts(block.start_step(), block.home);
        let section_name = self.placed_section_of(block.home).map(|p| p.name);
        let (units_hint, status) = match &section_name {
            Some(sec) => (
                format!("bar (1..{MAX_BARS}), step (17s), or pickup before {sec} (-4s, -1b)"),
                format!(
                    "Exact placement start (bar e.g. 2, step e.g. 17s, or pickup e.g. -4s before {sec}) · Enter applies · Esc cancels"
                ),
            ),
            None => (
                format!("1-based bar (1..{MAX_BARS} or 2b) or step (17s)"),
                "Exact placement start (bar e.g. 2, or step e.g. 17s) · Enter applies · Esc cancels"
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
            BlockKind::Play { placement, .. } => self.node_name(placement.node),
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
            "Exact placement length (bars e.g. 4, or steps e.g. 24s) · Enter applies · Esc cancels"
                .into(),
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
        let node_name = self.node_name(pl.node);
        let current_offset = block.offset_steps().unwrap_or(0);
        self.open_value_input_state(
            ValueInputTarget::PlacementOffset { placement },
            ValueInputPrompt {
                title: format!("{node_name} Offset"),
                subtitle: "PLACEMENT PHASE OFFSET".into(),
                units_hint: "signed integer steps (-1048576..1048576)".into(),
                current_display: format!("{current_offset:+} steps"),
            },
            initial,
            "Exact placement offset (steps) · Enter applies · Esc cancels".into(),
        )
    }

    pub(crate) fn begin_section_value_input(
        &mut self,
        section: Id,
        address: ParamAddress,
        initial: String,
    ) -> Result<Outcome> {
        let sec = self
            .doc
            .project()
            .section(section)
            .context("Section missing")?;
        let sec_name = sec.name.clone();
        let pinned = sec
            .values
            .iter()
            .find(|(a, _)| *a == address)
            .map(|(_, v)| *v);
        let param_label = self.param_label(address);
        let current_display = match pinned {
            Some(v) => format!("{} (pinned)", self.format_param(address, v)),
            None => self.read_param_native(address).map_or_else(
                || "Unpinned".into(),
                |v| format!("{} (default)", self.format_param(address, v)),
            ),
        };
        let units_hint = self.param_units_hint(address);
        let title = format!("{sec_name} · {param_label}");
        let status = format!(
            "Pin {title} ({units_hint}, or 'clear' to unpin) · Enter applies · Esc cancels"
        );
        self.open_value_input_state(
            ValueInputTarget::SectionValue { section, address },
            ValueInputPrompt {
                title,
                subtitle: format!("SECTION PINNED VALUE · {sec_name}"),
                units_hint: format!("{units_hint} · or 'clear' to unpin"),
                current_display,
            },
            initial,
            status,
        )
    }

    pub(crate) fn begin_instance_value_input(
        &mut self,
        instance: Id,
        address: ParamAddress,
        initial: String,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let inst = project
            .instance(instance)
            .context("Section instance missing")?;
        let sec_name = project
            .section(inst.section)
            .map_or("Section", |s| s.name.as_str())
            .to_string();
        let bar = project
            .bar_map()
            .bar_at_step(u64::from(inst.start_step))
            .bar
            + 1;
        let inst_label = format!("{sec_name} @ bar {bar}");
        let pinned = inst
            .values
            .iter()
            .find(|(a, _)| *a == address)
            .map(|(_, v)| *v);
        let param_label = self.param_label(address);
        let current_display = match pinned {
            Some(v) => format!("{} (pinned)", self.format_param(address, v)),
            None => self.read_param_native(address).map_or_else(
                || "Inherited".into(),
                |v| format!("{} (inherited)", self.format_param(address, v)),
            ),
        };
        let units_hint = self.param_units_hint(address);
        let title = format!("{inst_label} · {param_label}");
        let status = format!(
            "Pin {title} ({units_hint}, or 'clear' to unpin) · Enter applies · Esc cancels"
        );
        self.open_value_input_state(
            ValueInputTarget::InstanceValue { instance, address },
            ValueInputPrompt {
                title,
                subtitle: format!("INSTANCE PINNED VALUE · {inst_label}"),
                units_hint: format!("{units_hint} · or 'clear' to unpin"),
                current_display,
            },
            initial,
            status,
        )
    }

    pub(crate) fn begin_cue_bar_value_input(&mut self) -> Result<Outcome> {
        let project = self.doc.project();
        let max_bars = project.bars.max(1);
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
            format!("Cue playback to bar (1..{max_bars}) · Enter cues · Esc cancels"),
        )
    }

    pub(crate) fn begin_audio_latency_trim_value_input(&mut self) -> Result<Outcome> {
        let current_ms = self.config.audio_input_latency_ms;
        self.open_value_input_state(
            ValueInputTarget::AudioLatencyTrim,
            ValueInputPrompt {
                title: "Recording Latency Trim".into(),
                subtitle: "AUDIO INPUT & RECORDING".into(),
                units_hint: "-250..+250 ms (positive trims earlier, negative pads)".into(),
                current_display: format!("{current_ms:+.1} ms"),
            },
            String::new(),
            "Manual recording latency trim (-250..+250 ms) · Enter applies · Esc cancels".into(),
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
            "Empty step · press o or i to add a note first"
        );
        let voices = self.current_step_voices();
        let current_offset = voices
            .get(self.note_voice.min(voices.len().saturating_sub(1)))
            .map_or(events[0].offset, |v| v.offset);
        self.open_value_input_state(
            ValueInputTarget::NoteOffset,
            ValueInputPrompt {
                title: "Sub-Step Offset".into(),
                subtitle: format!("PATTERN STEP {}", self.cursor + 1),
                units_hint: "0..0.99 or fraction (e.g. 0, 1/4, 1/3, 1/2, 2/3, 3/4, 0.15)".into(),
                current_display: crate::editing::format_sub_step_offset(current_offset),
            },
            String::new(),
            "Exact sub-step offset (0..0.99 or fraction e.g. 1/3, 1/2, 2/3, 3/4) · Enter applies · Esc cancels".into(),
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
            self.status = "Empty step · add a note first".into();
            return Ok(Outcome::default());
        };
        let units_hint = match field {
            NoteSculptField::Velocity => "5%..100% or 0.05..1.0 (e.g. 80%, 0.8)",
            NoteSculptField::Gate => "16th-note steps 0.05..64 (e.g. 0.75, 1.5, 4)",
            NoteSculptField::Probability => "0%..100% or 0..1 (e.g. 75%, 0.5)",
        };
        let title = field.label().to_string();
        let status = format!("Exact {title} ({units_hint}) · Enter applies · Esc cancels");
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
        let current_bpm = self.doc.project().bpm;
        self.open_value_input_state(
            ValueInputTarget::SongBpm,
            ValueInputPrompt {
                title: "Tempo (BPM)".into(),
                subtitle: "SONG PROPERTIES".into(),
                units_hint: "20..300 BPM (e.g. 128, 136.5)".into(),
                current_display: format!("{current_bpm:.1} BPM"),
            },
            initial,
            "Exact tempo (20–300 BPM) · Enter applies · Esc cancels".into(),
        )
    }

    pub(crate) fn begin_song_time_signature_value_input(
        &mut self,
        initial: String,
    ) -> Result<Outcome> {
        let current = self.doc.project().time_signature;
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
            "Time signature (e.g. 4/4, 3/4, 6/8, 7/8, 5/4) · Enter applies · Esc cancels".into(),
        )
    }

    pub(crate) fn begin_section_time_signature_value_input(
        &mut self,
        section: Id,
        initial: String,
    ) -> Result<Outcome> {
        let sec = self
            .doc
            .project()
            .section(section)
            .context("Section missing")?;
        let section_name = sec.name.clone();
        let current_display = match sec.conductor.time_signature {
            Some(ts) => format!("{} ({} steps/bar)", ts.label(), ts.steps_per_bar()),
            None => format!("Inherit ({})", self.doc.project().time_signature.label()),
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
            format!(
                "{section_name} time signature (e.g. 7/8, 6/8, 3/4, or 'clear' to inherit) · Enter applies · Esc cancels"
            ),
        )
    }

    pub(crate) fn begin_song_key_root_value_input(&mut self, initial: String) -> Result<Outcome> {
        let current_root = self.doc.project().root_midi;
        self.open_value_input_state(
            ValueInputTarget::SongKeyRoot,
            ValueInputPrompt {
                title: "Key Root".into(),
                subtitle: "SONG PROPERTIES".into(),
                units_hint: "Note name (C4, F#3, Bb2) or MIDI 0–127".into(),
                current_display: format!("{} (MIDI {current_root})", note_name(current_root)),
            },
            initial,
            "Exact key root (e.g. D4, F#3, 62) · Enter applies · Esc cancels".into(),
        )
    }

    pub(crate) fn begin_song_bars_value_input(&mut self, initial: String) -> Result<Outcome> {
        let current_bars = self.doc.project().bars;
        self.open_value_input_state(
            ValueInputTarget::SongBars,
            ValueInputPrompt {
                title: "Arrangement Length".into(),
                subtitle: "SONG PROPERTIES".into(),
                units_hint: format!("whole bars (1..{MAX_BARS})"),
                current_display: format!("{current_bars} bars"),
            },
            initial,
            format!("Exact song length (1–{MAX_BARS} bars) · Enter applies · Esc cancels"),
        )
    }

    pub(crate) fn begin_settings_default_bpm_value_input(
        &mut self,
        initial: String,
    ) -> Result<Outcome> {
        let current_bpm = self.config.default_bpm;
        self.open_value_input_state(
            ValueInputTarget::SettingsDefaultBpm,
            ValueInputPrompt {
                title: "Default New-Song Tempo".into(),
                subtitle: "SETTINGS".into(),
                units_hint: "20..300 BPM (e.g. 124, 138)".into(),
                current_display: format!("{current_bpm:.0} BPM"),
            },
            initial,
            "Exact default tempo (20–300 BPM) · Enter applies · Esc cancels".into(),
        )
    }

    pub(crate) fn begin_settings_default_root_value_input(
        &mut self,
        initial: String,
    ) -> Result<Outcome> {
        let current_root = self.config.default_root_midi;
        self.open_value_input_state(
            ValueInputTarget::SettingsDefaultRoot,
            ValueInputPrompt {
                title: "Default New-Song Key".into(),
                subtitle: "SETTINGS".into(),
                units_hint: "Note name (C1–C6, e.g. D4, F3) or MIDI 24–84".into(),
                current_display: format!("{} (MIDI {current_root})", note_name(current_root)),
            },
            initial,
            "Exact default root (C1–C6 or MIDI 24–84) · Enter applies · Esc cancels".into(),
        )
    }

    pub(crate) fn begin_late_tolerance_value_input(&mut self, initial: String) -> Result<Outcome> {
        let current_steps = self.doc.project().timing.late_tolerance_steps;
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
                "Exact late tolerance (0–{} steps) · Enter applies · Esc cancels",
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
            "Save Filter Groove · type name (Ctrl+u clears) · Enter saves to bank · Esc cancels"
                .into(),
        )
    }

    pub(crate) fn begin_rack_cable_amount_input(
        &mut self,
        instrument: Id,
        zone: u16,
        from_module: u16,
        to_module: u16,
        to_port: InPort,
    ) -> Result<Outcome> {
        let inst = self.instrument(instrument).context("Instrument missing")?;
        let z = inst
            .rack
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
        let units_hint = match to_port {
            InPort::PitchCv => "semitones (e.g. +12st, -24st) · Enter accepts default",
            InPort::In => "level (0..2 or 0%..200%) · Enter accepts default",
            InPort::Cv => "attenuverter (-200%..+200% or octaves) · Enter accepts default",
            InPort::FmIn | InPort::PwCv | InPort::TrigIn => {
                "depth (-100%..+100%) · Enter accepts default"
            }
        };
        let title = format!("Patch {from_name} → {to_name}.{}", to_port.slug());
        let subtitle = format!("PATCHBAY CABLE · {}", inst.name);
        self.open_value_input_state(
            ValueInputTarget::RackConnectCable {
                instrument,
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
            format!("{title} ({default_display}) · type amount or Enter for default · Esc cancels"),
        )
    }

    pub(crate) fn begin_rack_rename_module(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
    ) -> Result<Outcome> {
        let inst = self.instrument(instrument).context("Instrument missing")?;
        let z = inst.rack.zone(zone).context("Rack zone missing")?;
        let m = z.module(module).context("Rack module missing")?;
        let current_name = m.name.clone();
        let title = format!("Rename Module · {}", m.name);
        let subtitle = format!("{} · {} ({})", inst.name, z.name, m.kind.tag().label());
        self.open_value_input_state(
            ValueInputTarget::RackRenameModule {
                instrument,
                zone,
                module,
            },
            ValueInputPrompt {
                title,
                subtitle,
                units_hint: "1–32 printable characters".into(),
                current_display: current_name.clone(),
            },
            String::new(),
            format!("Rename module '{current_name}' · Enter applies · Esc cancels"),
        )
    }

    pub(crate) fn begin_rack_rename_pin(
        &mut self,
        instrument: Id,
        pin_index: usize,
    ) -> Result<Outcome> {
        let inst = self.instrument(instrument).context("Instrument missing")?;
        let pin = inst
            .rack
            .panel_pins
            .get(pin_index)
            .context("Quick Panel pin missing")?;
        let current_label = pin.display_label().to_string();
        let target = pin.target;
        let title = format!("Rename Quick Pin · {current_label}");
        let subtitle = format!("{} · Quick Pin #{}", inst.name, pin_index + 1);
        self.open_value_input_state(
            ValueInputTarget::RackRenamePin {
                instrument,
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
            format!("Rename Quick Pin '{current_label}' · Enter applies · Esc cancels"),
        )
    }

    pub(crate) fn begin_rename_entity(&mut self, entity: RenameEntity) -> Result<Outcome> {
        let project = self.doc.project();
        let (kind_label, subtitle, current_name, units_hint) = match entity {
            RenameEntity::Instrument(id) => {
                let inst = project.instrument(id).context("Instrument missing")?;
                (
                    "Instrument",
                    format!("RACK  ·  {}", inst.name),
                    inst.name.clone(),
                    "1–120 printable characters (unique instrument name)",
                )
            }
            RenameEntity::Lane(id) => {
                let lane = project.lane(id).context("Lane missing")?;
                (
                    "Lane",
                    format!("ARRANGEMENT LANE  ·  {}", lane.name),
                    lane.name.clone(),
                    "1–120 printable characters (unique lane name)",
                )
            }
            RenameEntity::Channel(id) => {
                let ch = project.channel(id).context("Channel missing")?;
                (
                    "Channel",
                    format!("MIXER {}  ·  {}", ch.kind.label(), ch.name),
                    ch.name.clone(),
                    "1–80 printable characters (unique channel name)",
                )
            }
            RenameEntity::Effect(id) => {
                let (ch, dev) = project.device(id).context("Effect device missing")?;
                (
                    "Effect",
                    format!("{}  ·  {}", self.channel_name(ch), dev.kind.label()),
                    dev.name.clone(),
                    "1–80 printable characters",
                )
            }
            RenameEntity::Macro(index) => {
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
            RenameEntity::Node(id) => {
                let node = project.node(id).context("Material node missing")?;
                (
                    "Material",
                    format!("MATERIAL  ·  {}", node.body.summary()),
                    node.display_name(),
                    "1–120 printable characters",
                )
            }
        };
        self.open_value_input_state(
            ValueInputTarget::RenameEntity(entity),
            ValueInputPrompt {
                title: format!("Rename {kind_label} · {current_name}"),
                subtitle,
                units_hint: units_hint.into(),
                current_display: current_name.clone(),
            },
            current_name.clone(),
            format!("Rename {kind_label} '{current_name}' · Enter applies · Esc cancels"),
        )
    }

    fn block_time_signature(&self, block: &Block) -> TimeSignature {
        let project = self.doc.project();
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
        let placed = self.placed_section_of(block.home);
        let project = self.doc.project();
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
                local.unsigned_abs() <= (MAX_BARS * MAX_STEPS_PER_BAR) as u64,
                "Placement start exceeds arrangement bounds"
            );
        }
        Ok(start_i32)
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
            ValueInputTarget::Param { address } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current value".into()));
                }
                if is_clear_keyword(trimmed)
                    && matches!(
                        address,
                        ParamAddress::Placement { .. }
                            | ParamAddress::Lane {
                                slot: VoiceSlotParam::Feel,
                                ..
                            }
                            | ParamAddress::Section { .. }
                            | ParamAddress::Song {
                                slot: ConductorSlotParam::Feel,
                            }
                    )
                {
                    return Ok(ParsedValueInput {
                        preview: Some("Reset to inherited/default".into()),
                        op: ParsedValueOp::ResetParam(*address),
                    });
                }
                let native = self.parse_param_native(*address, trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(self.describe_param(*address, native)),
                    op: ParsedValueOp::Param {
                        address: *address,
                        native,
                    },
                })
            }
            ValueInputTarget::ZoneField { instrument, field } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current zone value".into()));
                }
                let (parsed, preview) = self.parse_zone_field_text(*instrument, *field, trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ParsedValueOp::ZoneField {
                        instrument: *instrument,
                        parsed,
                    },
                })
            }
            ValueInputTarget::Macro { index } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current macro value".into()));
                }
                let value = parse_percent(trimmed)?;
                Ok(ParsedValueInput {
                    preview: Some(format!("{:.0}%", value * 100.0)),
                    op: ParsedValueOp::Macro {
                        index: *index,
                        value,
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
                let bar_map = self.doc.project().bar_map();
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
                    offset.unsigned_abs() <= 1_048_576,
                    "Offset must be within ±1048576 steps"
                );
                Ok(ParsedValueInput {
                    preview: Some(format!("{offset:+} steps")),
                    op: ParsedValueOp::PlacementOffset {
                        placement: *placement,
                        offset,
                    },
                })
            }
            ValueInputTarget::SectionValue { section, address } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current section value".into()));
                }
                let (value, preview) = if is_clear_keyword(trimmed) {
                    (None, "Unpin (inherit)".into())
                } else {
                    let native = self.parse_param_native(*address, trimmed)?;
                    (Some(native), self.describe_param(*address, native))
                };
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ParsedValueOp::SectionValue {
                        section: *section,
                        address: *address,
                        value,
                    },
                })
            }
            ValueInputTarget::InstanceValue { instance, address } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current instance value".into()));
                }
                let (value, preview) = if is_clear_keyword(trimmed) {
                    (None, "Unpin (inherit)".into())
                } else {
                    let native = self.parse_param_native(*address, trimmed)?;
                    (Some(native), self.describe_param(*address, native))
                };
                Ok(ParsedValueInput {
                    preview: Some(preview),
                    op: ParsedValueOp::InstanceValue {
                        instance: *instance,
                        address: *address,
                        value,
                    },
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
            ValueInputTarget::SongBpm => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                let bpm: f64 = trimmed
                    .trim_end_matches("bpm")
                    .trim_end_matches("BPM")
                    .trim()
                    .parse()
                    .context("Enter BPM between 20 and 300")?;
                ensure!(
                    bpm.is_finite() && (20.0..=300.0).contains(&bpm),
                    "Tempo must be 20..300 BPM"
                );
                Ok(ParsedValueInput {
                    preview: Some(format!("{bpm:.1} BPM")),
                    op: ParsedValueOp::SongBpm(bpm),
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
                        let song = self.doc.project().time_signature;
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
                let midi = if let Ok(n) = trimmed.parse::<u8>() {
                    ensure!(n <= 127, "MIDI note must be 0..127");
                    n
                } else {
                    parse_root_midi(trimmed)
                        .context("Enter note name (e.g. D4, F#3) or MIDI 0–127")?
                };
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
                let steps = self.doc.project().bar_map().bar_start(bars);
                Ok(ParsedValueInput {
                    preview: Some(format!("{bars} bars ({steps} steps)")),
                    op: ParsedValueOp::SongBars(bars),
                })
            }
            ValueInputTarget::SettingsDefaultBpm => {
                use cadence_core::config::{MAX_DEFAULT_BPM, MIN_DEFAULT_BPM};
                if trimmed.is_empty() {
                    return keep(None);
                }
                let bpm: f64 = trimmed
                    .trim_end_matches("bpm")
                    .trim_end_matches("BPM")
                    .trim()
                    .parse()
                    .context("Enter BPM between 20 and 300")?;
                ensure!(
                    bpm.is_finite() && (MIN_DEFAULT_BPM..=MAX_DEFAULT_BPM).contains(&bpm),
                    "Default tempo must be {MIN_DEFAULT_BPM}..{MAX_DEFAULT_BPM} BPM"
                );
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
                let midi = if let Ok(n) = trimmed.parse::<u8>() {
                    n
                } else {
                    parse_root_midi(trimmed)
                        .context("Enter note name (e.g. D4, F3) or MIDI 24–84")?
                };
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
                instrument,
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
                        instrument: *instrument,
                        zone: *zone,
                        from_module: *from_module,
                        to_module: *to_module,
                        to_port: *to_port,
                        amount,
                    },
                })
            }
            ValueInputTarget::RackRenameModule {
                instrument,
                zone,
                module,
            } => {
                if trimmed.is_empty() {
                    return keep(Some("Kept current module name".into()));
                }
                let clean = drafts::form::validate_printable_name("Module", trimmed, 32)?;
                Ok(ParsedValueInput {
                    preview: Some(clean.clone()),
                    op: ParsedValueOp::RackRenameModule {
                        instrument: *instrument,
                        zone: *zone,
                        module: *module,
                        name: clean,
                    },
                })
            }
            ValueInputTarget::RackRenamePin {
                instrument,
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
                        instrument: *instrument,
                        pin_index: *pin_index,
                        target: *target,
                        label: clean,
                    },
                })
            }
            ValueInputTarget::SampleSliceLabel {
                instrument,
                zone,
                module,
                slice_index,
            } => {
                let (label, preview) = if trimmed.is_empty() {
                    (None, None)
                } else {
                    let clean = drafts::form::validate_printable_name("Slice label", trimmed, 48)?;
                    (Some(clean.clone()), Some(clean))
                };
                Ok(ParsedValueInput {
                    preview,
                    op: ParsedValueOp::SampleSliceLabel {
                        instrument: *instrument,
                        zone: *zone,
                        module: *module,
                        slice_index: *slice_index,
                        label,
                    },
                })
            }
            ValueInputTarget::SampleToolbar { field } => {
                if trimmed.is_empty() {
                    return keep(None);
                }
                match field {
                    SampleToolbarField::Sensitivity => {
                        let norm = parse_sample_sensitivity(trimmed)?;
                        Ok(ParsedValueInput {
                            preview: Some(format!("{:.0}%", norm * 100.0)),
                            op: ParsedValueOp::SampleToolbarSensitivity(norm),
                        })
                    }
                    SampleToolbarField::MinGap => {
                        let v: f32 = trimmed
                            .trim_end_matches("ms")
                            .trim()
                            .parse()
                            .context("Enter 10..500 ms")?;
                        ensure!((10.0..=500.0).contains(&v), "Min gap must be 10..500 ms");
                        Ok(ParsedValueInput {
                            preview: Some(format!("{v:.0}ms")),
                            op: ParsedValueOp::SampleToolbarMinGap(v),
                        })
                    }
                    SampleToolbarField::GridDivisions => {
                        let n: usize = trimmed.parse().context("Enter integer 2..32")?;
                        ensure!((2..=32).contains(&n), "Grid divisions must be 2..32");
                        Ok(ParsedValueInput {
                            preview: Some(format!("{n} slices")),
                            op: ParsedValueOp::SampleToolbarGridDivisions(n),
                        })
                    }
                    _ => keep(None),
                }
            }
            ValueInputTarget::RenameEntity(entity) => {
                if trimmed.is_empty() {
                    anyhow::bail!("Name cannot be empty");
                }
                let project = self.doc.project();
                let clean = match entity {
                    RenameEntity::Instrument(id) => {
                        drafts::form::validate_new_name(
                            trimmed,
                            project
                                .instruments
                                .iter()
                                .filter(|i| i.id != *id)
                                .map(|i| i.name.as_str()),
                            120,
                        )?;
                        trimmed.to_string()
                    }
                    RenameEntity::Lane(id) => {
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
                    RenameEntity::Channel(id) => {
                        drafts::form::validate_new_name(
                            trimmed,
                            project
                                .mixer
                                .channels
                                .iter()
                                .filter(|c| c.id != *id)
                                .map(|c| c.name.as_str()),
                            80,
                        )?;
                        trimmed.to_string()
                    }
                    RenameEntity::Effect(_) => {
                        drafts::form::validate_printable_name("Effect", trimmed, 80)?
                    }
                    RenameEntity::Macro(_) => drafts::form::validate_printable_name(
                        "Macro",
                        trimmed,
                        cadence_core::macros::MAX_MACRO_NAME_LEN,
                    )?,
                    RenameEntity::Node(id) => {
                        drafts::form::validate_new_name(
                            trimmed,
                            project
                                .nodes
                                .iter()
                                .filter(|n| n.id != *id)
                                .filter_map(|n| n.name.as_deref()),
                            120,
                        )?;
                        trimmed.to_string()
                    }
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
        if key.code == KeyCode::Esc
            || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
        {
            self.overlays.take_value_input();
            self.status = "Value entry cancelled".into();
            return Ok(Outcome::default());
        }
        if key.modifiers.contains(KeyModifiers::ALT)
            || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code != KeyCode::Char('u'))
        {
            return Ok(Outcome::default());
        }
        if key.code == KeyCode::Enter {
            if key.kind == KeyEventKind::Repeat {
                return Ok(Outcome::default());
            }
            let input = self
                .overlays
                .value_input()
                .context("Value entry missing")?
                .clone();
            let result = self.commit_value_input(&input);
            return match result {
                Ok(outcome) => {
                    self.overlays.take_value_input();
                    Ok(outcome)
                }
                Err(error) => {
                    let message = format!("{error:#}");
                    if let Some(v) = self.overlays.value_input_mut() {
                        v.error = Some(message.clone());
                        v.live_preview = None;
                    }
                    self.status = message;
                    Ok(Outcome::default())
                }
            };
        }
        let Some(mut state) = self.overlays.take_value_input() else {
            return Ok(Outcome::default());
        };
        let max_len = if matches!(state.target, ValueInputTarget::RenameEntity(_)) {
            120
        } else {
            64
        };
        let mut mutated = false;
        match key.code {
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                state.text.clear();
                state.select_all = false;
                mutated = true;
            }
            KeyCode::Backspace => {
                state.select_all = false;
                state.text.pop();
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
                if state.text.len() < max_len {
                    state.text.push(c);
                    mutated = true;
                }
            }
            _ => {}
        }
        if mutated {
            self.refresh_value_input_validation(&mut state);
        }
        self.overlays.open_value_input(state);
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
                    self.status = msg;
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
                let outcome = self.apply(Action::Edit { edit: edit.clone() })?;
                if !outcome.changed {
                    self.last_edit = Some(vec![edit]);
                }
                self.status = format!("Value committed at step {} / offset {step}", step + 1);
                Ok(outcome)
            }
            ParsedValueOp::NoteOffset(offset) => self.set_selected_voice_offset(offset),
            ParsedValueOp::NoteSculpt {
                step,
                field,
                native,
            } => self.set_note_sculpt_field_native_with_key(step, field, native, None),
            ParsedValueOp::Param { address, native } => {
                if let Some(target) = self.driven_target(address) {
                    let norm = self
                        .normalized_for_native(address, native)
                        .context("That value has no position on the control")?;
                    let (_, name) = self.format_macro_target(address);
                    return self.ride(target, &name, norm);
                }
                let out = self.apply(Action::SetParam {
                    address,
                    value: native,
                })?;
                self.append_macro_override_status(address);
                Ok(out)
            }
            ParsedValueOp::ResetParam(address) => self.reset_param_default(address),
            ParsedValueOp::ZoneField { instrument, parsed } => {
                self.commit_parsed_zone_field(instrument, parsed)
            }
            ParsedValueOp::Macro { index, value } => self.set_macro_by_hand(index, value, false),
            ParsedValueOp::DuckDepth { duck, depth } => {
                let mut updated = self
                    .doc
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
                    .doc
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
                    self.status = "Kept current placement start".into();
                    return Ok(Outcome::default());
                }
                let length = i64::from(block.length_steps());
                self.set_placement_span(placement, i64::from(start_step), length, true, true, false)
            }
            ParsedValueOp::PlacementLength { placement, resize } => {
                if resize == 0 {
                    self.status = "Kept current placement length".into();
                    return Ok(Outcome::default());
                }
                self.reshape_placement(placement, 0, resize, false)
            }
            ParsedValueOp::PlacementOffset { placement, offset } => {
                let phase = self
                    .block(placement)
                    .context("Placement missing")?
                    .phase()
                    .context("Silence block has no offset")?;
                self.commit(
                    vec![self.put_placement_clock(placement, phase, offset)?],
                    format!("Placement offset → {offset:+} steps"),
                )
            }
            ParsedValueOp::SectionValue {
                section,
                address,
                value,
            } => self.apply(Action::SetSectionValue {
                section,
                address,
                value,
            }),
            ParsedValueOp::InstanceValue {
                instance,
                address,
                value,
            } => self.apply(Action::SetInstanceValue {
                instance,
                address,
                value,
            }),
            ParsedValueOp::CueBar(bar) => self.apply(Action::CueBar { bar: bar - 1 }),
            ParsedValueOp::AudioLatencyTrim(ms) => Ok(self.set_audio_latency_trim_ms(ms)),
            ParsedValueOp::SongBpm(bpm) => self.commit(
                vec![Edit::SetTempo { bpm }],
                format!("Tempo → {bpm:.1} BPM"),
            ),
            ParsedValueOp::SongTimeSignature(time_signature) => {
                self.apply(Action::SetTimeSignature { time_signature })
            }
            ParsedValueOp::SectionTimeSignature {
                section,
                time_signature,
            } => self.apply(Action::SetSectionTimeSignature {
                section,
                time_signature,
            }),
            ParsedValueOp::SongKeyRoot(root_midi) => {
                let scale = self.doc.project().scale.clone();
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
                self.config.default_bpm = bpm;
                self.settings_ui.config_dirty = true;
                self.status = format!("Default new-song BPM: {:.0}", self.config.default_bpm);
                Ok(Outcome::default())
            }
            ParsedValueOp::SettingsDefaultRoot(midi) => {
                self.config.default_root_midi = midi;
                self.settings_ui.config_dirty = true;
                self.status = format!("Default new-song key: {}", note_name(midi));
                Ok(Outcome::default())
            }
            ParsedValueOp::SettingsLateTolerance(steps) => {
                let mut timing = self.doc.project().timing;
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
                instrument,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            } => self.apply(Action::RackConnectCable {
                instrument,
                zone,
                from_module,
                to_module,
                to_port,
                amount,
            }),
            ParsedValueOp::RackRenameModule {
                instrument,
                zone,
                module,
                name,
            } => self.apply(Action::RackRenameModule {
                instrument,
                zone,
                module,
                name,
            }),
            ParsedValueOp::RackRenamePin {
                instrument,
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
                        instrument,
                        pin,
                        index: Some(pin_index),
                    }],
                    format!("Renamed Quick Pin → '{label}'"),
                )
            }
            ParsedValueOp::SampleSliceLabel {
                instrument,
                zone,
                module,
                slice_index,
                label,
            } => {
                let smp = self
                    .sampler_module_at(instrument, zone, module)
                    .context("Sampler module missing")?
                    .clone();
                let mut slices = smp.slices;
                ensure!(slice_index < slices.len(), "Slice marker missing");
                slices[slice_index].label = label;
                self.apply(Action::SetSamplerSlices {
                    instrument,
                    zone,
                    module,
                    slices,
                })
            }
            ParsedValueOp::SampleToolbarSensitivity(norm) => {
                self.sample_ui.sensitivity = norm;
                self.status = format!(
                    "Transient sensitivity → {:.0}% · press d to re-slice",
                    norm * 100.0
                );
                Ok(Outcome::default())
            }
            ParsedValueOp::SampleToolbarMinGap(v) => {
                self.sample_ui.min_gap_ms = v;
                self.status = format!("Transient min gap → {v:.0}ms · press d to re-slice");
                Ok(Outcome::default())
            }
            ParsedValueOp::SampleToolbarGridDivisions(n) => {
                self.sample_ui.grid_divisions = n;
                self.status = format!("Grid divisions → {n} · press D to grid-slice");
                Ok(Outcome::default())
            }
            ParsedValueOp::RenameEntity { entity, name } => match entity {
                RenameEntity::Instrument(instrument) => {
                    self.apply(Action::RenameInstrument { instrument, name })
                }
                RenameEntity::Lane(lane) => self.apply(Action::RenameLane { lane, name }),
                RenameEntity::Channel(channel) => {
                    self.apply(Action::RenameChannel { channel, name })
                }
                RenameEntity::Effect(device) => self.apply(Action::RenameEffect { device, name }),
                RenameEntity::Macro(index) => self.apply(Action::RenameMacro { index, name }),
                RenameEntity::Node(node) => self.apply(Action::RenameNode {
                    node,
                    name: Some(name),
                }),
            },
        }
    }

    pub(crate) fn begin_sample_slice_label_input(
        &mut self,
        instrument: Id,
        zone: u16,
        module: u16,
        slice_index: usize,
        current_label: String,
    ) -> Result<Outcome> {
        let current_display = if current_label.is_empty() {
            format!("Slice {:02}", slice_index + 1)
        } else {
            current_label.clone()
        };
        self.open_value_input_state(
            ValueInputTarget::SampleSliceLabel {
                instrument,
                zone,
                module,
                slice_index,
            },
            ValueInputPrompt {
                title: format!("Rename Slice {}", slice_index + 1),
                subtitle: "SAMPLE DECK  ·  RIFF cue/labl slice label".into(),
                units_hint: "1–48 printable characters (empty clears label)".into(),
                current_display,
            },
            current_label,
            format!(
                "Rename Slice {} · Enter applies · Esc cancels",
                slice_index + 1
            ),
        )
    }

    pub(crate) fn begin_sample_toolbar_value_input(
        &mut self,
        field: SampleToolbarField,
    ) -> Result<Outcome> {
        let (current_display, units_hint) = match field {
            SampleToolbarField::Sensitivity => (
                format!("{:.0}%", self.sample_ui.sensitivity * 100.0),
                "5–100% (e.g. 60, 60%, or 0.6)",
            ),
            SampleToolbarField::MinGap => (
                format!("{:.0}ms", self.sample_ui.min_gap_ms),
                "10..500 ms (refractory gap)",
            ),
            SampleToolbarField::GridDivisions => (
                format!("{}", self.sample_ui.grid_divisions),
                "2..32 equal divisions",
            ),
            _ => (String::new(), "Value"),
        };
        self.open_value_input_state(
            ValueInputTarget::SampleToolbar { field },
            ValueInputPrompt {
                title: format!("Sample · {}", field.label()),
                subtitle: "SAMPLE DECK  ·  Slicing parameter".into(),
                units_hint: units_hint.into(),
                current_display,
            },
            String::new(),
            format!("Exact {} · Enter applies · Esc cancels", field.label()),
        )
    }

    pub(super) fn delete_value_point(&mut self) -> Result<Outcome> {
        let point = self.value_cursor().context("Open a literal value source")?;
        if !point.authored {
            self.status = "This is a held/interpolated value, not an authored point".into();
            return Ok(Outcome::default());
        }
        ensure!(
            point.point_count > 1,
            "A value curve needs one point; edit its value instead of deleting the last point"
        );
        self.apply(Action::Edit {
            edit: Edit::SetValue {
                node: point.node,
                step: point.offset as u32,
                value: None,
            },
        })
    }

    pub(crate) fn set_value_mode(
        &mut self,
        node_id: Id,
        mode: Option<ValueMode>,
    ) -> Result<Outcome> {
        let mut node = self.node(node_id).context("Select a value source")?.clone();
        let name = node.display_name();
        let NodeBody::Values {
            unit,
            mode: interpolation,
            ..
        } = &mut node.body
        else {
            bail!(
                "Value mode (Hold/Ramp) applies to literal normalized Values nodes; '{}' is {}",
                name,
                node.body.label()
            );
        };
        ensure!(
            *unit == ValueUnit::Normalized,
            "Degree offsets use Hold; normalized Values support Hold and Ramp"
        );
        let next = mode.unwrap_or(match *interpolation {
            ValueMode::Hold => ValueMode::Ramp,
            ValueMode::Ramp => ValueMode::Hold,
        });
        *interpolation = next;
        let out = self.apply(Action::Edit {
            edit: Edit::PutNode { node },
        })?;
        self.status = format!(
            "Value mode for '{name}' → {}",
            match next {
                ValueMode::Hold => "Hold",
                ValueMode::Ramp => "Ramp",
            }
        );
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::{Item, Placement, Section, SectionInstance};

    #[test]
    fn percent_value_input_targets_accept_bare_percent_and_prompt_uniformly() {
        let mut app = App::new_in_memory(Project::demo(), PathBuf::from("/tmp/pct-vi.json"))
            .expect("init app");
        let inst_id = app.doc.project().instruments[0].id;
        let lane_id = app.doc.project().lanes[0].id;
        let ch_id = app.doc.project().mixer.channels[0].id;
        app.apply(Action::CreateChannel {
            name: "Verb".into(),
            kind: cadence_core::mixer::ChannelKind::Return,
        })
        .unwrap();
        let ret_id = app
            .doc
            .project()
            .mixer
            .channels
            .iter()
            .find(|c| c.name == "Verb")
            .unwrap()
            .id;
        app.apply(Action::AddDuck {
            name: "Pump".into(),
            source_lane: lane_id,
            target: ChannelRef::Channel(ch_id),
            depth: 0.25,
            recovery_ms: 120.0,
        })
        .unwrap();
        let duck_id = app.doc.project().ducks.last().unwrap().id;

        // 1. Macro dial (`Exact M1 · ... (0–100%)`): bare "60" -> 0.60.
        app.begin_macro_value_input(0, String::new()).unwrap();
        assert!(app.status.contains("(0–100%)"), "status: {}", app.status);
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        let mac_val = app.doc.project().macro_control(0).unwrap().value;
        assert!((mac_val - 0.60).abs() < 1e-6);

        // 2. Send (`ParamAddress::Send`): bare "60" -> 0.60.
        let send_addr = ParamAddress::Send {
            channel: ChannelRef::Channel(ch_id),
            target: ret_id,
        };
        app.begin_param_value_input(send_addr, String::new())
            .unwrap();
        assert!(app.status.contains("(0–100%)"), "status: {}", app.status);
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.read_param_normalized(send_addr).unwrap() - 0.60).abs() < 1e-6);

        // 3. DuckDepth: bare "60" -> 0.60.
        app.begin_duck_depth_value_input(duck_id, String::new())
            .unwrap();
        assert!(app.status.contains("(0–100%)"), "status: {}", app.status);
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        let depth = app
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck_id)
            .unwrap()
            .depth;
        assert!((depth - 0.60).abs() < 1e-6);

        // 4. Placement Dynamics via ParamAddress::Placement: "60%" -> 0.60, "clear" -> None.
        let pl_id = app.doc.project().lanes[0].placements[0].id;
        let pl_dyn = ParamAddress::Placement {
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
        app.begin_zone_field_value_input(inst_id, ZoneControl::LowVel, String::new())
            .unwrap();
        assert!(app.status.contains("(0–100%)"), "status: {}", app.status);
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        app.begin_zone_field_value_input(inst_id, ZoneControl::HighVel, String::new())
            .unwrap();
        assert!(app.status.contains("(0–100%)"), "status: {}", app.status);
        app.press_keys([KeyStep::text("85"), KeyStep::stroke("Enter")])
            .unwrap();
        let zone = &app.instrument(inst_id).unwrap().rack.zones[0];
        assert!((zone.low_vel - 0.60).abs() < 1e-6);
        assert!((zone.high_vel - 0.85).abs() < 1e-6);

        // 6. Sample toolbar Sensitivity: bare "60" -> 0.60.
        app.begin_sample_toolbar_value_input(SampleToolbarField::Sensitivity)
            .unwrap();
        app.press_keys([KeyStep::text("60"), KeyStep::stroke("Enter")])
            .unwrap();
        assert!((app.sample_ui.sensitivity - 0.60).abs() < 1e-6);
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
        let song_pl_id = song_app.doc.project().lanes[0].placements[0].id;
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
            app.doc.project().section(chorus_sec_id).unwrap().items[0].start_step(),
            -4
        );
        assert_eq!(app.block(chorus_item_id).unwrap().start_step(), 124);

        // `-2` -> song step 126 (local -2).
        app.begin_placement_start_value_input(chorus_item_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-2"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.doc.project().section(chorus_sec_id).unwrap().items[0].start_step(),
            -2
        );
        assert_eq!(app.block(chorus_item_id).unwrap().start_step(), 126);

        // `-1b` -> song step 112 (local -16).
        app.begin_placement_start_value_input(chorus_item_id, String::new())
            .unwrap();
        app.press_keys([KeyStep::text("-1b"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(
            app.doc.project().section(chorus_sec_id).unwrap().items[0].start_step(),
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
            app.doc.project().section(intro_sec_id).unwrap().items[0].start_step(),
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
            .doc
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
        assert!(app.overlays.song_props().is_none());
        assert!((app.doc.project().bpm - 130.0).abs() < 1e-6);

        app.begin_song_bars_value_input(String::new()).unwrap();
        app.press_keys(["Esc"]).unwrap();
        assert_eq!(app.mode_name(), "STUDIO");

        // 2. Committing a NodeValue input with `from_here` armed preserves the forked `last_edit`
        //    instead of clobbering `last_edit` back to the pre-fork node ID.
        let val_node_id = app
            .doc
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
                ) && app.doc.project().lanes.iter().any(|l| {
                    l.placements
                        .iter()
                        .any(|p| app.doc.project().derives_from(p.node, n.id))
                })
            })
            .expect("demo placed Values(Degrees) node")
            .id;
        app.arrange_ui.step = 16;
        app.select_node(val_node_id).unwrap();
        app.press_keys(["g", "p"]).unwrap();
        app.cursor = 0;
        app.from_here = true;
        app.begin_value_input().unwrap();
        app.press_keys([KeyStep::text("3"), KeyStep::stroke("Enter")])
            .unwrap();
        let forked_id = app.selected_node.expect("selected node after fork");
        assert_ne!(
            forked_id, val_node_id,
            "from_here must fork the Values node"
        );
        let recorded_edits = app.last_edit.as_ref().expect("last_edit recorded");
        assert!(
            recorded_edits.iter().any(|e| matches!(
                e,
                Edit::SetValue { node, .. } if *node == forked_id
            )),
            "last_edit must retain the forked node edit instead of clobbering to pre-fork node: {recorded_edits:?}"
        );
    }
}
