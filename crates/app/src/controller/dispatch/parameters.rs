//! Translate one manual control gesture into a written transaction or live rides.
use super::*;
use crate::{
    document::{CoalesceKey, SongEdit},
    live_session::Ride,
};
use cadence_core::material::MAX_LITERAL_STEPS;

/// A manually operated control follows its driver. Explicit song edits always
/// write the underlying value, even while a driver is audible.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HandGesture {
    StepDiscrete {
        address: ParamRef,
        delta: i8,
    },
    Enter(ParamRef, f32),
    Position(ParamRef, f32),
    Pair((ParamRef, f32), (ParamRef, f32)),
    Nudge {
        address: ParamRef,
        direction: i8,
        coarse: bool,
        repeat: bool,
    },
    Reset(ParamRef),
}

pub(super) enum Change {
    Write(SongEdit),
    Manual {
        edit: SongEdit,
        addresses: [Option<ParamRef>; 2],
    },
    Live {
        rides: Vec<Ride>,
        label: String,
    },
    Notice(String),
    Unchanged,
}

/// Native entry preserves exact units. Controller positions preserve the
/// original normalized value when riding a curve or another live value.
#[derive(Clone, Copy)]
enum Entry {
    Native(f32),
    Position(f32),
    Nudge { direction: i8, coarse: bool },
}

/// Written values use native units. Live rides use control positions.
#[derive(Clone, Copy)]
enum HandValue {
    Written(f32),
    Ride(f32),
}

struct HandEdit {
    address: ParamRef,
    value: HandValue,
    name: String,
    display: String,
}

impl Parameters<'_> {
    /// Resolve both axes before publishing a paired gesture. Preserve a
    /// normalized request even when the native readout is quantized.
    fn hand_edit(&self, address: ParamRef, entry: Entry) -> Result<HandEdit> {
        let parameter = self.editable_parameter(address)?;
        let riding = self.driven_target(address).is_some();
        let (native, position) = match entry {
            Entry::Native(value) => {
                ensure!(value.is_finite(), "Parameter value must be finite");
                (value, None)
            }
            Entry::Position(value) => (parameter.native_at(value)?, Some(value.clamp(0.0, 1.0))),
            Entry::Nudge { direction, coarse } if riding => {
                let current = self.ride_position(address).unwrap_or_default();
                let next = parameter.nudge_position(current, i32::from(direction), coarse);
                (parameter.native_at(next)?, Some(next))
            }
            Entry::Nudge { direction, coarse } => {
                let current = self
                    .effective_base_native(address)
                    .unwrap_or(parameter.spec.default_native);
                (parameter.nudge(current, direction, coarse), None)
            }
        };
        let value = if riding {
            HandValue::Ride(
                position
                    .or_else(|| parameter.normalize(native))
                    .context("That value has no position on the control")?,
            )
        } else {
            HandValue::Written(native)
        };
        Ok(HandEdit {
            address,
            value,
            name: self.param_label(address),
            display: parameter.format(native),
        })
    }

    pub(super) fn gesture(
        &self,
        change: HandGesture,
        drag: PointerDragSession,
        score: &ArrangeUiState,
    ) -> Result<Change> {
        let (address, entry, key) = match change {
            HandGesture::StepDiscrete { address, delta } => {
                if delta == 0 {
                    return Ok(Change::Unchanged);
                }
                let current = self.hand_position(address).context("Parameter missing")?;
                let next =
                    self.param_native_nudge_normalized(address, current, i32::from(delta), false);
                let position = if (next - current).abs() > f32::EPSILON {
                    next
                } else if delta > 0 {
                    0.0
                } else {
                    1.0
                };
                (
                    address,
                    Entry::Position(position),
                    drag.is_active().then(|| drag.param_key(address)),
                )
            }
            HandGesture::Enter(address, value) => (address, Entry::Native(value), None),
            HandGesture::Position(address, value) => (
                address,
                Entry::Position(value),
                drag.is_active().then(|| drag.param_key(address)),
            ),
            HandGesture::Pair(a, b) if a.0 != b.0 => return self.pair(a, b, drag),
            HandGesture::Pair(a, b) => {
                ensure!(a.1.is_finite(), "Parameter values must be finite");
                (
                    b.0,
                    Entry::Position(b.1),
                    drag.is_active().then(|| drag.param_key(b.0)),
                )
            }
            HandGesture::Nudge {
                address,
                direction,
                coarse,
                repeat,
            } => (
                address,
                Entry::Nudge { direction, coarse },
                repeat.then_some(CoalesceKey::Param(address)),
            ),
            HandGesture::Reset(address) => return self.reset(address, score),
        };
        self.hand_change(address, entry, key)
    }

    pub(super) fn controller_position(
        &self,
        address: ParamRef,
        value: f32,
        continuing: bool,
    ) -> Result<Change> {
        self.hand_change(
            address,
            Entry::Position(value),
            continuing.then_some(CoalesceKey::Param(address)),
        )
    }

    fn hand_change(
        &self,
        address: ParamRef,
        entry: Entry,
        key: Option<CoalesceKey>,
    ) -> Result<Change> {
        if self.param_is_disabled_in_ui(address) {
            return Ok(Change::Notice(
                "No sample loaded · assign a WAV first".into(),
            ));
        }
        let edit = self.hand_edit(address, entry)?;
        match edit.value {
            HandValue::Ride(value) => self.live_change(address, Some(value)),
            HandValue::Written(native) => self.write_value(address, native, key, true),
        }
    }

    pub(super) fn write_value(
        &self,
        address: ParamRef,
        native: f32,
        key: Option<CoalesceKey>,
        manual: bool,
    ) -> Result<Change> {
        ensure!(native.is_finite(), "Parameter value must be finite");
        if let ParamRef::Macro { index } = address {
            return self.write_macro(index, native, key);
        }
        let (edits, label) =
            self.build_param_edits(address, native, self.describe_param(address, native))?;
        let mut edit = SongEdit::new(edits, label)
            .gesture(key.unwrap_or(CoalesceKey::Param(address)), key.is_some());
        if manual && matches!(address, ParamRef::Node { .. }) {
            edit = edit.material();
        }
        if manual {
            Ok(Change::Manual {
                edit,
                addresses: [Some(address), None],
            })
        } else {
            Ok(Change::Write(edit))
        }
    }

    pub(super) fn live_change(&self, target: ParamRef, value: Option<f32>) -> Result<Change> {
        self.project().validate_address(target)?;
        let driver = self.project().driver(target);
        let name = driver.map_or_else(|| self.param_label(target), |m| m.name.clone());
        let (ride, label) = match value {
            Some(value) => {
                let label = self.ride_label(target, &name, value);
                (Ride::set(target, value, label.clone())?, label)
            }
            None if self.live_value(target).is_none() => {
                return Ok(Change::Notice(if driver.is_some() {
                    format!("{name} already follows its curve")
                } else {
                    format!("{name} has no live value")
                }));
            }
            None => {
                let label = match self.driven_now(target) {
                    Some(driven) => format!("{name} released · {}", driven.driver_label),
                    None => format!("{name} released · restored written value"),
                };
                (Ride::release(target, label.clone()), label)
            }
        };
        Ok(Change::Live {
            rides: vec![ride],
            label,
        })
    }

    /// Explicitly moving a written companion overrides inferred edits such as the
    /// default end of a newly enabled sample loop. A live ride on the companion
    /// does not replace the authored base value, so inferred companion edits stay.
    fn pair(
        &self,
        a: (ParamRef, f32),
        b: (ParamRef, f32),
        drag: PointerDragSession,
    ) -> Result<Change> {
        if self.param_is_disabled_in_ui(a.0) || self.param_is_disabled_in_ui(b.0) {
            return Ok(Change::Notice(
                "No sample loaded · assign a WAV first".into(),
            ));
        }
        let key = drag.pair_key(a.0, b.0);
        let a = self.hand_edit(a.0, Entry::Position(a.1))?;
        let b = self.hand_edit(b.0, Entry::Position(b.1))?;
        let mut rides = Vec::new();
        let mut edits = Vec::new();
        for (edit, other) in [(&a, &b), (&b, &a)] {
            let address = edit.address;
            let suppress_companion = matches!(other.value, HandValue::Written(_));
            match edit.value {
                HandValue::Ride(value) => rides.push(Ride::set(
                    address,
                    value,
                    self.ride_label(address, &edit.name, value),
                )?),
                HandValue::Written(native) => {
                    edits.extend(self.param_edits(address, native)?.into_iter().filter(
                        |change| {
                            !(suppress_companion
                                && matches!(change, Edit::SetParam { address, .. } if *address == other.address))
                        },
                    ))
                }
            }
        }
        let short_b = match (a.name.rsplit_once(" · "), b.name.rsplit_once(" · ")) {
            (Some((pa, _)), Some((pb, tail_b))) if pa == pb => tail_b,
            _ => b.name.as_str(),
        };
        let label = format!("{} {} · {short_b} {}", a.name, a.display, b.display);
        if edits.is_empty() {
            return Ok(Change::Live { rides, label });
        }
        let mut edit = SongEdit::new(edits, label)
            .gesture(key, drag.is_active())
            .with_rides(rides);
        if matches!(a.address, ParamRef::Node { .. }) || matches!(b.address, ParamRef::Node { .. })
        {
            edit = edit.material();
        }
        let addresses = [a, b]
            .map(|change| matches!(change.value, HandValue::Written(_)).then_some(change.address));
        Ok(Change::Manual { edit, addresses })
    }

    fn reset(&self, address: ParamRef, score: &ArrangeUiState) -> Result<Change> {
        if self.live_value(address).is_some() {
            return self.live_change(address, None);
        }
        let project = self.project();
        let (edit, label) = match address {
            ParamRef::Lane {
                lane,
                slot: VoiceSlotParam::Feel,
            } => {
                let mut updated = project.lane(lane).context("Lane missing")?.clone();
                if updated.voice.feel.take().is_none() {
                    return Ok(Change::Unchanged);
                }
                let label = format!("{} · Feel → Inherited", updated.name);
                (Edit::PutLane { lane: updated }, label)
            }
            ParamRef::Placement { placement, slot } => {
                let block = score
                    .block(project, placement)
                    .context("Placement missing")?;
                let mut pl = block.as_play().context("Placement missing")?.clone();
                if pl.voice.get_slot(slot).is_none() {
                    return Ok(Change::Unchanged);
                }
                pl.voice.set_slot(slot, None)?;
                let edit = project
                    .put_block(block.home, block.lane, pl)
                    .context("Placement owner missing")?;
                (edit, format!("Reset placement {} → default", slot.label()))
            }
            ParamRef::Section { section, slot } => {
                let mut updated = project.section(section).context("Section missing")?.clone();
                if updated.conductor.get_slot(slot).is_none() {
                    return Ok(Change::Unchanged);
                }
                updated.conductor.set_slot(slot, None)?;
                let label = format!("{} · {} → Inherited", updated.name, slot.label());
                (Edit::PutSection { section: updated }, label)
            }
            _ => {
                let Some(value) = self.default_param_native(address) else {
                    return Ok(Change::Unchanged);
                };
                let label = format!("Reset {}", self.describe_param(address, value));
                let (edits, label) = self.build_param_edits(address, value, label)?;
                return Ok(Change::Write(SongEdit::new(edits, label).material()));
            }
        };
        Ok(Change::Write(SongEdit::new(vec![edit], label)))
    }

    pub(super) fn release_all(&self) -> Change {
        let values = self.live_values();
        let count = values.len();
        if count == 0 {
            return Change::Notice("No live values to release".to_owned());
        }
        let rides = values
            .iter()
            .map(|&(target, _)| {
                Ride::release(target, format!("Release {}", self.param_label(target)))
            })
            .collect();
        let label = format!(
            "Released {count} live value{} · written/driven values play again",
            if count == 1 { "" } else { "s" }
        );
        Change::Live { rides, label }
    }

    /// A literal curve gets a breakpoint. A derived curve is frozen at
    /// its actual period. Flattening writes the heard value as a constant.
    pub(super) fn keep_values(
        &self,
        target: Option<ParamRef>,
        flatten: bool,
        mut ids: document::TransactionIds,
    ) -> Result<Change> {
        let entries = match target {
            Some(address) => vec![(
                address,
                self.live_value(address).with_context(|| {
                    format!("No live value is held for {}", self.param_label(address))
                })?,
            )],
            None if self.live_values().is_empty() => {
                return Ok(Change::Notice("No live values to keep".into()))
            }
            None => self.live_values().to_vec(),
        };
        let song_step = self.query_step();
        let mut edits = Vec::new();
        let mut labels = Vec::new();
        let mut used_node_names: Vec<String> = self
            .project()
            .nodes
            .iter()
            .filter_map(|n| n.name_str().map(str::to_string))
            .collect();
        let project = self.project();

        for &(target, norm) in &entries {
            project.validate_address(target)?;
            let drivers: Vec<Modulation> = project
                .modulations
                .iter()
                .filter(|m| m.target == target)
                .cloned()
                .collect();
            let param_label = self.param_label(target);
            let formatted = self.format_param_normalized_value(target, norm);

            if !drivers.is_empty() && !flatten {
                let driver = &drivers[0];
                let curve_node = project
                    .node(driver.node)
                    .context("Modulation curve node missing")?;
                match &curve_node.body {
                    NodeBody::Values { period, .. } => {
                        let period_u64 = u64::from((*period).max(1));
                        let step = (song_step % period_u64) as u32;
                        edits.push(Edit::SetValue {
                            node: curve_node.id,
                            step,
                            value: Some(norm),
                        });
                        labels.push(format!(
                            "Kept {param_label} = {formatted} at step {} on {}",
                            step + 1,
                            curve_node.display_name()
                        ));
                    }
                    _ => {
                        let period = project.node_period(curve_node.id)?;
                        ensure!(
                            period >= 1 && period <= MAX_LITERAL_STEPS as u64,
                            "Cannot insert breakpoint into derived curve '{}' (period {period}); pass flatten=true to write constant",
                            curve_node.display_name()
                        );
                        let frozen_id = ids.allocate()?;
                        let frozen_name = crate::unique_name(
                            &format!("{} kept", curve_node.display_name()),
                            used_node_names.iter().map(String::as_str),
                            Some(120),
                        );
                        used_node_names.push(frozen_name.clone());
                        let step = (song_step % period) as u32;
                        edits.push(Edit::FreezeNode {
                            source: curve_node.id,
                            id: frozen_id,
                            name: Some(frozen_name.clone()),
                            start: 0,
                            length: period as usize,
                        });
                        edits.push(Edit::PutModulation {
                            modulation: Modulation {
                                node: frozen_id,
                                ..driver.clone()
                            },
                        });
                        edits.push(Edit::SetValue {
                            node: frozen_id,
                            step,
                            value: Some(norm),
                        });
                        labels.push(format!(
                            "Kept {param_label} = {formatted} at step {} on {frozen_name}",
                            step + 1
                        ));
                    }
                }
            } else {
                if flatten {
                    for driver in &drivers {
                        edits.push(Edit::RemoveModulation { id: driver.id });
                    }
                }
                match target {
                    ParamRef::Macro { index } => {
                        edits.push(Edit::SetMacroValue { index, value: norm });
                    }
                    other => {
                        let (native, _, _) = self.resolve_param_normalized_display(other, norm)?;
                        edits.extend(self.param_edits(other, native)?);
                    }
                }
                if flatten && !drivers.is_empty() {
                    labels.push(format!("Flattened {param_label} → {formatted}"));
                } else {
                    labels.push(format!("Kept {param_label} → {formatted}"));
                }
            }
        }

        let summary = if labels.len() == 1 {
            labels.remove(0)
        } else {
            format!(
                "Kept {} live values{}",
                entries.len(),
                if flatten { " (flattened)" } else { "" }
            )
        };
        let releases = entries
            .into_iter()
            .map(|(target, _)| {
                Ride::release(target, format!("Release {}", self.param_label(target)))
            })
            .collect();
        Ok(Change::Write(
            SongEdit::new(edits, summary).with_rides(releases),
        ))
    }

    pub(super) fn plan_param_op(
        &self,
        op: ParamOp,
        playback: &Playback,
        score: &ArrangeUiState,
        drag: PointerDragSession,
    ) -> Result<ParamPlan> {
        let doc = playback.document();
        match op {
            ParamOp::SetParam { address, value } => self
                .write_value(address, value, None, false)
                .map(ParamPlan::Change),
            ParamOp::SetMacro { index, value } => {
                self.write_macro(index, value, None).map(ParamPlan::Change)
            }
            ParamOp::RenameMacro { index, name } => {
                self.apply_rename_macro(index, name).map(ParamPlan::Change)
            }
            ParamOp::BindMacro {
                index,
                target,
                min,
                max,
            } => self
                .apply_bind_macro(index, target, min, max)
                .map(ParamPlan::Change),
            ParamOp::UnbindMacro { index, binding } => self
                .apply_unbind_macro(index, binding)
                .map(ParamPlan::Change),
            ParamOp::ClearMacro { index } => self.apply_clear_macro(index).map(ParamPlan::Change),
            ParamOp::AddModulation { name, target, node } => doc
                .apply_add_modulation(name, target, node)
                .map(EditDecision::Write)
                .map(ParamPlan::Decision),
            ParamOp::DeleteModulation { modulation } => doc
                .apply_delete_modulation(modulation)
                .map(EditDecision::Write)
                .map(ParamPlan::Decision),
            ParamOp::KeepLiveValue { target, flatten } => self
                .keep_values(Some(target), flatten, doc.transaction_ids())
                .map(ParamPlan::Change),
            ParamOp::KeepAllLiveValues { flatten } => self
                .keep_values(None, flatten, doc.transaction_ids())
                .map(ParamPlan::Change),
            ParamOp::KeepOverride { lane } => playback
                .plan_keep(lane)
                .map(EditDecision::Write)
                .map(ParamPlan::Decision),
            ParamOp::KeepRange { start_bar, end_bar } => playback
                .keep_take_range(score.step, start_bar, end_bar)
                .map(ParamPlan::Decision),
            ParamOp::Hand(gesture) => self.gesture(gesture, drag, score).map(ParamPlan::Change),
        }
    }
}

pub(super) enum ParamPlan {
    Change(Change),
    Decision(EditDecision),
}
