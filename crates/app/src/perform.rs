//! Performing: launching nodes over the arrangement, live mute and solo,
//! live parameter values, staging, and live edits on the single performance clock.
use super::{App, Outcome};
use anyhow::{ensure, Context, Result};
use cadence_core::live::{beats_until_in, position_label_in, Change, Landed, StagedChange};
use cadence_core::material::{
    Boundary, Edit, EditTiming, Id, Launchable, Modulation, NodeBody, Project, MAX_LITERAL_STEPS,
};
use cadence_core::mixer::{LiveFlags, RackRef};
use cadence_core::params::ParamRef;
use cadence_core::runtime::MidiMessage;
use std::path::PathBuf;
use std::sync::Arc;

/// Pending quantized live change summary projected by [`App::live_state`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LivePendingItem {
    pub id: u64,
    pub at: u64,
    pub label: String,
}

/// Active audition session summary projected by [`App::live_state`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveAuditionSummary {
    pub node: Id,
    pub rack: Id,
    pub anchor: u64,
    pub length: usize,
    pub solo: bool,
}

/// Active take recording summary projected by [`App::live_state`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveTakeSummary {
    pub path: Option<PathBuf>,
    pub start_step: u64,
    pub changes: usize,
}

/// Pure Rust snapshot of live performance, pending changes, audition, and take recording state.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveStateSnapshot {
    pub playing: bool,
    pub step: u64,
    pub next_step: u64,
    pub sequence: u64,
    pub active: Vec<cadence_core::material::Override>,
    pub live_values: Vec<(ParamRef, f32)>,
    pub pending: Vec<LivePendingItem>,
    pub audition: Option<LiveAuditionSummary>,
    pub take_armed: bool,
    pub take: Option<LiveTakeSummary>,
}

/// Keys that open each lane's layer in Jam and on Alt, in lane order.
pub const LANE_KEYS: [char; 10] = ['q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p'];
/// Keys that move the song to a section in Jam and on Alt, in section order.
pub const SECTION_KEYS: [char; 10] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'];

/// Keep landed/cancelled status lines readable when many changes fire on the same boundary:
/// up to 3 labels render verbatim; 4+ collapse to the first 2 plus `+{remaining} more`.
fn summarize_change_labels(labels: &[String]) -> String {
    if labels.len() <= 3 {
        labels.join(" · ")
    } else {
        let remaining = labels.len() - 2;
        format!("{} · {} · +{remaining} more", labels[0], labels[1])
    }
}

impl App {
    /// Lanes strictly in the active bank (`10` per bank).
    pub fn bank_lanes(&self) -> Vec<Id> {
        self.doc
            .project()
            .lanes
            .iter()
            .skip(self.clamped_bank() * LANE_KEYS.len())
            .take(LANE_KEYS.len())
            .map(|l| l.id)
            .collect()
    }

    /// The ten lanes addressed by `q..p` / `Alt+q..p` in the active bank.
    ///
    /// When the active bank contains lanes, returns strictly that bank's slice
    /// (never leaking Bank 1 slots into a partially populated Bank 2+). When the
    /// user paged to Bank 2+ for sections (`>10` sections, `<=10` lanes) so the
    /// active bank has no lanes of its own, falls back to Bank 1's lanes so `q..p`
    /// remain usable.
    pub fn play_bank_lanes(&self) -> Vec<Id> {
        let bank = self.bank_lanes();
        if !bank.is_empty() {
            bank
        } else {
            self.doc
                .project()
                .lanes
                .iter()
                .take(LANE_KEYS.len())
                .map(|l| l.id)
                .collect()
        }
    }

    /// Lane shortcut (`q..p`) currently bound to `lane_id`, if active in this bank.
    pub(crate) fn lane_key_char(&self, lane_id: Id) -> Option<char> {
        self.play_bank_lanes()
            .iter()
            .position(|&id| id == lane_id)
            .and_then(|pos| LANE_KEYS.get(pos).copied())
    }

    fn edit_boundary(&self) -> Boundary {
        match self.doc.project().timing.edits {
            EditTiming::Now => Boundary::Now,
            EditTiming::Launch => self.doc.project().timing.launch,
        }
    }

    /// Ordered live-launch quantization choices: standard musical grid boundaries plus
    /// `Boundary::Cycle { node }` for every named/shared node in the current project.
    pub(crate) fn live_boundary_choices(&self) -> Vec<Boundary> {
        let mut choices = vec![
            Boundary::Now,
            Boundary::Beat,
            Boundary::Bar,
            Boundary::Bars { count: 2 },
            Boundary::Bars { count: 4 },
            Boundary::Bars { count: 8 },
        ];
        let current = self.doc.project().timing.launch;
        if matches!(current, Boundary::Bars { .. }) && !choices.contains(&current) {
            choices.push(current);
        }
        let project = self.doc.project();
        for node in &project.nodes {
            if !project.is_inline_node(node.id) || current == (Boundary::Cycle { node: node.id }) {
                choices.push(Boundary::Cycle { node: node.id });
            }
        }
        choices
    }

    pub(crate) fn set_launch_boundary(&mut self, boundary: Boundary) -> Result<Outcome> {
        let mut timing = self.doc.project().timing;
        timing.launch = boundary;
        let label = boundary.label(self.doc.project());
        let out = self.commit_edit(Edit::SetLiveTiming { timing })?;
        self.status = format!("Launch quantize → {label}");
        Ok(out)
    }

    pub(crate) fn cycle_launch_boundary(&mut self, delta: isize) -> Result<Outcome> {
        let choices = self.live_boundary_choices();
        let current = self.doc.project().timing.launch;
        let idx = choices.iter().position(|&b| b == current).unwrap_or(0) as isize;
        let next = choices[(idx + delta).rem_euclid(choices.len() as isize) as usize];
        self.set_launch_boundary(next)
    }

    pub(crate) fn toggle_edit_timing(&mut self) -> Result<Outcome> {
        let mut timing = self.doc.project().timing;
        timing.edits = match timing.edits {
            EditTiming::Now => EditTiming::Launch,
            EditTiming::Launch => EditTiming::Now,
        };
        let label = match timing.edits {
            EditTiming::Now => "Now (next step)",
            EditTiming::Launch => "Follow Launch Quantize",
        };
        let out = self.commit_edit(Edit::SetLiveTiming { timing })?;
        self.status = format!("Live edit timing → {label}");
        Ok(out)
    }

    pub(crate) fn adjust_late_tolerance(&mut self, delta: isize) -> Result<Outcome> {
        let mut timing = self.doc.project().timing;
        let max = cadence_core::material::MAX_LATE_TOLERANCE as isize;
        let next = (timing.late_tolerance_steps as isize + delta).clamp(0, max) as u32;
        timing.late_tolerance_steps = next;
        let out = self.commit_edit(Edit::SetLiveTiming { timing })?;
        self.status = format!(
            "Late boundary tolerance → {next} step{}",
            if next == 1 { "" } else { "s" }
        );
        Ok(out)
    }

    /// Recompile the sliding ring window published to the audio engine.
    pub(super) fn refresh_audio(&mut self) -> Result<()> {
        let score = self.session.perf.compile_with_grooves(
            self.doc.project(),
            self.doc.flags(),
            Some(self.preview_patch.clone()),
            self.assets.filter_grooves.compiled_bank(),
        )?;
        self.session.set_audio_score(score);
        Ok(())
    }

    /// Format a transport step as its musical `bar.beat.step` song position,
    /// matching the transport header (raw step during solo audition, timeline-mapped
    /// song position otherwise).
    pub(crate) fn transport_step_position_label(&self, transport_step: u64) -> String {
        let step = if self.is_solo_auditioning() {
            transport_step
        } else {
            let clamped = transport_step.max(self.session.perf.heard_segment().from);
            self.song_position(clamped)
        };
        position_label_in(step, &self.project().bar_map())
    }

    pub(super) fn record_landed(&mut self, landed: Vec<Landed>) {
        if landed.is_empty() {
            return;
        }
        let labels: Vec<_> = landed.iter().map(|l| l.label.clone()).collect();
        if let Some(take) = self.session.takes.active.as_mut() {
            take.record(&landed);
            self.session.takes.saved = false;
        }
        let landed_at = landed.last().map_or(0, |l| l.at);
        self.status = format!(
            "Landed at {} · {}",
            self.transport_step_position_label(landed_at),
            summarize_change_labels(&labels)
        );
    }

    /// Called after the document changed. The new document is heard from the
    /// change's boundary; changes to racks, tempo or key are
    /// heard immediately with everything before them.
    pub(super) fn live_song_changed(
        &mut self,
        previous: &Project,
        edits: Option<Vec<Edit>>,
        boundary: Boundary,
        label: &str,
    ) -> Result<()> {
        if !previous.timeline_compatible(self.doc.project()) {
            let landed = self.session.perf.land_all();
            self.record_landed(landed);
            self.session
                .perf
                .reset_heard(self.doc.project(), self.doc.flags());
            if let Some(take) = self.session.takes.active.as_mut() {
                take.record_song(
                    self.session.perf.next_step,
                    edits,
                    self.doc.project(),
                    label,
                );
                self.session.takes.saved = false;
            }
        } else {
            let at = self.session.perf.boundary(self.doc.project(), boundary)?;
            self.session.perf.enqueue(
                at,
                Change::Song {
                    project: Arc::new(self.doc.project().clone()),
                    edits,
                },
                label.to_string(),
            );
            let landed = self.session.perf.land_due();
            self.record_landed(landed);
        }
        self.refresh_audio()
    }

    /// Song edits made through ordinary editing follow edit timing.
    pub(super) fn live_after_commit(
        &mut self,
        previous: &Project,
        edits: Option<Vec<Edit>>,
        label: &str,
    ) -> Result<()> {
        let boundary = self.edit_boundary();
        self.live_song_changed(previous, edits, boundary, label)
    }

    /// Propagate a live-flag change. Lane mutes/solos land on the boundary when
    /// playing; rack mutes/solos affect the static mixer and take effect now
    /// without landing pending launches, lane flags, or timeline remaps.
    /// Returns `Some(pending_id)` when a lane-flag change remains queued for a future boundary.
    fn live_flags_changed(
        &mut self,
        previous: &LiveFlags,
        boundary: Boundary,
        label: &str,
    ) -> Result<Option<u64>> {
        let mut pending_id = None;
        if !previous.mixer_compatible(self.doc.flags()) {
            self.session.perf.apply_rack_flags(self.doc.flags());
            if let Some(take) = self.session.takes.active.as_mut() {
                take.record_flags(
                    self.session.perf.next_step,
                    self.session.perf.heard_flags().clone(),
                    label,
                );
                self.session.takes.saved = false;
            }
        }
        let lane_changed = previous.muted_lanes != self.doc.flags().muted_lanes
            || previous.solo_lanes != self.doc.flags().solo_lanes;
        if lane_changed {
            let at = self.session.perf.boundary(self.doc.project(), boundary)?;
            let id = self.session.perf.enqueue(
                at,
                Change::Flags {
                    flags: self.doc.flags().clone(),
                },
                label.to_string(),
            );
            let landed = self.session.perf.land_due();
            if self.session.perf.pending.iter().any(|p| p.id == id) {
                pending_id = Some(id);
            }
            self.record_landed(landed);
        }
        self.refresh_audio()?;
        Ok(pending_id)
    }

    /// Lane and rack mute/solo are live state: saved as how you left them,
    /// never undoable, and never a new song revision.
    fn set_live_flags(&mut self, next: LiveFlags, label: String) -> Result<Outcome> {
        let previous = self.doc.flags().clone();
        if !self.doc.set_flags(next)? {
            self.status = label;
            return Ok(Outcome::default());
        }
        self.session.perf.sequence += 1;
        let boundary = self.doc.project().timing.launch;
        let pending_id = self.live_flags_changed(&previous, boundary, &label)?;
        self.status = match pending_id {
            Some(id) => self.describe_landing(&label, id),
            None => label,
        };
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    pub(super) fn set_lane_flags(
        &mut self,
        lane: Id,
        muted: Option<bool>,
        solo: Option<bool>,
    ) -> Result<Outcome> {
        if self.session.is_staging() {
            if let Some(muted) = muted {
                return self.stage(StagedChange::Mute { lane, muted });
            }
            if let Some(solo) = solo {
                return self.stage(StagedChange::Solo { lane, solo });
            }
        }
        let name = self.lane(lane).context("Lane missing")?.name.clone();
        let mut next = self.doc.flags().clone();
        let mut words = Vec::new();
        if let Some(muted) = muted {
            next.set_lane_muted(lane, muted);
            words.push(if muted { "muted" } else { "unmuted" });
        }
        if let Some(solo) = solo {
            next.set_lane_solo(lane, solo);
            words.push(if solo { "soloed" } else { "unsoloed" });
        }
        let label = format!("{name} {}", words.join(", "));
        self.set_live_flags(next, label)
    }

    /// Clear mute or solo on every lane as one live-state change.
    pub(super) fn clear_every_lane_flag(&mut self, solo: bool, label: &str) -> Result<Outcome> {
        let lanes: Vec<Id> = self
            .doc
            .project()
            .lanes
            .iter()
            .filter(|l| {
                if solo {
                    self.doc.flags().lane_solo(l.id)
                } else {
                    self.doc.flags().lane_muted(l.id)
                }
            })
            .map(|l| l.id)
            .collect();
        if lanes.is_empty() {
            self.status = label.into();
            return Ok(Outcome::default());
        }
        if self.session.is_staging() {
            let mut out = Outcome::default();
            for lane in lanes {
                out = self.stage(if solo {
                    StagedChange::Solo { lane, solo: false }
                } else {
                    StagedChange::Mute { lane, muted: false }
                })?;
            }
            return Ok(out);
        }
        let mut next = self.doc.flags().clone();
        for lane in lanes {
            if solo {
                next.set_lane_solo(lane, false);
            } else {
                next.set_lane_muted(lane, false);
            }
        }
        self.set_live_flags(next, label.into())
    }

    pub(super) fn set_rack_flags(
        &mut self,
        rack: RackRef,
        muted: Option<bool>,
        solo: Option<bool>,
    ) -> Result<Outcome> {
        if let RackRef::Rack(id) = rack {
            ensure!(self.rack(id).is_some(), "Rack missing");
        }
        let mut next = self.doc.flags().clone();
        if let Some(muted) = muted {
            next.set_rack_muted(rack, muted)?;
        }
        if let Some(solo) = solo {
            next.set_rack_solo(rack, solo)?;
        }
        let name = self.rack_name(rack);
        let label = match (muted, solo) {
            (Some(m), _) => format!("Rack {name} {}", if m { "muted" } else { "unmuted" }),
            (_, Some(s)) => format!("Rack {name} {}", if s { "soloed" } else { "unsoloed" }),
            _ => format!("Rack {name}"),
        };
        self.set_live_flags(next, label)
    }

    /// Give any valid parameter address (Sound or Score, written or driven) a live value
    /// in normalized `0.0..=1.0`, or release it back to its written/driven value with `None`.
    ///
    /// A live value is heard at once in place of the written or driven value. It is a
    /// performance gesture, not an edit: the song is not changed, there is nothing to undo,
    /// and an armed take records it.
    pub(crate) fn set_live_value(
        &mut self,
        target: ParamRef,
        value: Option<f32>,
        label: String,
    ) -> Result<Outcome> {
        self.doc.project().validate_address(target)?;
        if let Some(value) = value {
            ensure!(
                value.is_finite() && (0.0..=1.0).contains(&value),
                "A live value is within 0.0..=1.0 (or 0%..=100%)"
            );
        }
        if value.is_none() && self.session.perf.live_value(target).is_none() {
            self.status = "That parameter has no live value".into();
            return Ok(Outcome::default());
        }
        let landed = self
            .session
            .perf
            .set_live_value(target, value, label.clone());
        if let Some(take) = self.session.takes.active.as_mut() {
            take.record(&[landed]);
            self.session.takes.saved = false;
        }
        self.refresh_audio()?;
        self.status = label;
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Ride or release any valid parameter address (Sound or Score, written or driven).
    pub(crate) fn apply_live_value(
        &mut self,
        target: ParamRef,
        value: Option<f32>,
    ) -> Result<Outcome> {
        self.doc.project().validate_address(target)?;
        let name = self
            .doc
            .project()
            .driver(target)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| self.param_label(target));
        match value {
            Some(value) => self.ride(target, &name, value),
            None => match self.release_live_value(target, &name)? {
                Some(released) => Ok(released),
                None => {
                    self.status = if self.doc.project().driver(target).is_some() {
                        format!("{name} already follows its curve")
                    } else {
                        format!("{name} has no live value")
                    };
                    Ok(Outcome::default())
                }
            },
        }
    }

    /// Release every live value, returning each parameter to its written or driven value.
    pub(crate) fn release_live_values(&mut self) -> Result<Outcome> {
        let targets: Vec<ParamRef> = self
            .session
            .perf
            .live_values()
            .iter()
            .map(|(target, _)| *target)
            .collect();
        if targets.is_empty() {
            self.status = "No live values to release".into();
            return Ok(Outcome::default());
        }
        let count = targets.len();
        for target in targets {
            let landed = self
                .session
                .perf
                .set_live_value(target, None, String::new());
            if let Some(take) = self.session.takes.active.as_mut() {
                take.record(&[landed]);
                self.session.takes.saved = false;
            }
        }
        self.refresh_audio()?;
        self.status = format!(
            "Released {count} live value{} · written/driven values play again",
            if count == 1 { "" } else { "s" }
        );
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Keep one active live value into the document as one undoable edit, then release it.
    ///
    /// - If a `Modulation` curve drives `target` and `!flatten`: inserts/updates a held
    ///   `ValuePoint` breakpoint at the current song step (modulo the curve's period),
    ///   freezing non-literal curve sources first if needed.
    /// - If a `Modulation` curve drives `target` and `flatten`: removes the `Modulation`
    ///   and writes the live value as the target's constant.
    /// - Otherwise: writes the live value as the target's constant.
    pub(crate) fn keep_live_value(&mut self, target: ParamRef, flatten: bool) -> Result<Outcome> {
        let value =
            self.session.perf.live_value(target).with_context(|| {
                format!("No live value is active on {}", self.param_label(target))
            })?;
        self.keep_live_value_entries(vec![(target, value)], flatten)
    }

    /// Keep all active live values into the document as one undoable edit, then release them.
    pub(crate) fn keep_all_live_values(&mut self, flatten: bool) -> Result<Outcome> {
        let entries: Vec<(ParamRef, f32)> = self.session.perf.live_values().to_vec();
        if entries.is_empty() {
            self.status = "No live values to keep".into();
            return Ok(Outcome::default());
        }
        self.keep_live_value_entries(entries, flatten)
    }

    fn keep_live_value_entries(
        &mut self,
        entries: Vec<(ParamRef, f32)>,
        flatten: bool,
    ) -> Result<Outcome> {
        let song_step = if self.session.perf.playing {
            self.song_step_heard()
        } else {
            u64::from(self.arrange_ui.step)
        };
        let freeze_needed = if flatten {
            0
        } else {
            let project = self.doc.project();
            entries
                .iter()
                .filter(|&&(target, _)| {
                    project
                        .driver(target)
                        .and_then(|d| project.node(d.node))
                        .is_some_and(|n| !matches!(n.body, NodeBody::Values { .. }))
                })
                .count()
        };
        let mut fresh_ids = if freeze_needed > 0 {
            self.doc.fresh_ids(freeze_needed)?.into_iter()
        } else {
            Vec::new().into_iter()
        };
        let mut edits = Vec::new();
        let mut labels = Vec::new();
        let mut used_node_names: Vec<String> = self
            .doc
            .project()
            .nodes
            .iter()
            .filter_map(|n| n.name_str().map(str::to_string))
            .collect();
        let project = self.doc.project();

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
                        let frozen_id = fresh_ids.next().context("Object ID pool exhausted")?;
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
                        edits.push(Edit::SetParam {
                            address: other,
                            value: native,
                        });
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
        let out = self.commit(edits, summary.clone())?;
        for &(target, _) in &entries {
            if self.session.perf.live_value(target).is_some() {
                let landed = self
                    .session
                    .perf
                    .set_live_value(target, None, String::new());
                if let Some(take) = self.session.takes.active.as_mut() {
                    take.record(&[landed]);
                    self.session.takes.saved = false;
                }
            }
        }
        self.refresh_audio()?;
        self.status = summary;
        Ok(out)
    }

    /// What drives `target` at the position being heard, or at the cursor when stopped.
    pub(crate) fn driven_now(&self, target: ParamRef) -> Option<crate::view::Driven> {
        let query_time = if self.session.perf.playing {
            self.song_step_heard()
        } else {
            self.arrange_ui.step as u64
        };
        self.driven_value_at(target, query_time as f64)
    }

    /// Set any valid parameter address live by hand: `name` is how the status line calls it.
    pub(crate) fn ride(&mut self, target: ParamRef, name: &str, value: f32) -> Result<Outcome> {
        self.doc.project().validate_address(target)?;
        let formatted = self.format_param_normalized_value(target, value);
        let label = match self.driven_now(target) {
            Some(driven) => format!(
                "{name} live at {formatted} over {} · 0 releases",
                driven.curve
            ),
            None => format!("{name} live at {formatted} · 0 releases"),
        };
        self.set_live_value(target, Some(value), label)
    }

    /// Nudge a parameter live by hand from where it is now (live value, active curve/section
    /// value, or written value), using parameter-native fine/coarse increments.
    pub(crate) fn nudge_live_value(
        &mut self,
        target: ParamRef,
        name: &str,
        direction: i8,
        coarse: bool,
    ) -> Result<Outcome> {
        self.doc.project().validate_address(target)?;
        let current = self
            .session
            .perf
            .live_value(target)
            .or_else(|| self.driven_now(target).map(|driven| driven.value))
            .or_else(|| self.read_param_normalized(target))
            .unwrap_or(0.0);
        let next =
            self.param_native_nudge_normalized(target, current, i32::from(direction), coarse);
        self.ride(target, name, next)
    }

    /// Release the live value of `target` if it has one. `None` when it has none, so the
    /// caller's reset means what it meant before.
    pub(crate) fn release_live_value(
        &mut self,
        target: ParamRef,
        name: &str,
    ) -> Result<Option<Outcome>> {
        if self.session.perf.live_value(target).is_none() {
            return Ok(None);
        }
        let label = match self.driven_now(target) {
            Some(driven) => format!("{name} released · follows {}", driven.curve),
            None => format!("{name} released · restored written value"),
        };
        self.set_live_value(target, None, label).map(Some)
    }

    pub(super) fn describe_landing(&self, label: &str, pending_id: u64) -> String {
        if !self.session.perf.playing {
            return label.to_string();
        }
        let Some(pending) = self
            .session
            .perf
            .pending
            .iter()
            .find(|p| p.id == pending_id)
        else {
            return label.to_string();
        };
        let bar_map = self.project().bar_map();
        format!(
            "{label} · lands at {} (in {} beats)",
            self.transport_step_position_label(pending.at),
            beats_until_in(self.session.perf.next_step, pending.at, &bar_map)
        )
    }

    /// Headless clock for scripts and tests: advance the transport as if it
    /// had played `steps` sixteenths, respecting `EndRule::Stop`.
    pub fn advance(&mut self, steps: u64) -> Outcome {
        if !self.session.perf.playing {
            return Outcome::default();
        }
        let target = self.session.perf.next_step + steps;
        let stop = if self.is_solo_auditioning() {
            None
        } else {
            let song_len = self.doc.project().arrangement_steps() as u64;
            self.session
                .perf
                .timeline()
                .stop_at(self.session.perf.next_step, song_len)
        };
        let (step, next, playing) = match stop {
            Some(stop) if target >= stop => (stop, stop, false),
            _ => (target.saturating_sub(1), target, true),
        };
        let mut out = self.observe_transport(step, next, playing, false);
        let bar_start = self
            .doc
            .project()
            .bar_map()
            .snap_bar_down(self.session.perf.next_step.saturating_sub(1));
        if self.session.perf.base != bar_start && self.refresh_audio().is_ok() {
            out.changed = true;
        }
        out
    }

    pub(super) fn launch(
        &mut self,
        lane: Id,
        entry: Launchable,
        at: Option<Boundary>,
    ) -> Result<Outcome> {
        ensure!(self.lane(lane).is_some(), "Lane missing");
        ensure!(self.node(entry.node).is_some(), "Node missing");
        if self.session.is_staging() {
            return self.stage(StagedChange::Launch { lane, entry });
        }
        let label = self.lane_launch_label(lane, entry.node);
        let boundary = at.unwrap_or(self.doc.project().timing.launch);
        let at = self.session.perf.boundary(self.doc.project(), boundary)?;
        let pending_id =
            self.session
                .perf
                .enqueue(at, Change::Launch { lane, entry }, label.clone());
        let landed = self.session.perf.land_due();
        self.record_landed(landed);
        self.refresh_audio()?;
        self.status = self.describe_landing(&label, pending_id);
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    pub(super) fn release_lane(&mut self, lane: Id, at: Option<Boundary>) -> Result<Outcome> {
        if self.session.is_staging() {
            return self.stage(StagedChange::Release { lane });
        }
        let name = self.lane(lane).context("Lane missing")?.name.clone();
        let label = format!("{name} ■");
        let has_override = self.session.perf.lane_state(lane).is_some()
            || self.session.perf.pending_for_lane(lane).next().is_some();
        if !has_override {
            self.status = format!("{name} has no override");
            return Ok(Outcome::default());
        }
        let at = self.session.perf.boundary(
            self.doc.project(),
            at.unwrap_or(self.doc.project().timing.launch),
        )?;
        let pending_id = self
            .session
            .perf
            .enqueue(at, Change::Release { lane }, label.clone());
        let landed = self.session.perf.land_due();
        self.record_landed(landed);
        self.refresh_audio()?;
        self.status = self.describe_landing(&label, pending_id);
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    pub(super) fn release_all(&mut self, at: Option<Boundary>) -> Result<Outcome> {
        if self.session.is_staging() {
            let lanes: Vec<Id> = self
                .doc
                .project()
                .lanes
                .iter()
                .filter(|l| {
                    self.session.perf.lane_state(l.id).is_some()
                        || self
                            .session
                            .perf
                            .pending_for_lane(l.id)
                            .any(|p| matches!(p.change, Change::Launch { .. }))
                        || self.staged_launch_on_lane(l.id).is_some()
                })
                .map(|l| l.id)
                .collect();
            if lanes.is_empty() {
                self.status = "No overrides active".into();
                return Ok(Outcome::default());
            }
            let mut out = Outcome::default();
            for lane in lanes {
                out = self.stage(StagedChange::Release { lane })?;
            }
            return Ok(out);
        }
        let has_overrides = self.session.perf.overriding()
            || self
                .session
                .perf
                .pending
                .iter()
                .any(|p| matches!(p.change, Change::Launch { .. } | Change::Release { .. }));
        if !has_overrides {
            self.status = "No overrides active".into();
            return Ok(Outcome::default());
        }
        let at = self.session.perf.boundary(
            self.doc.project(),
            at.unwrap_or(self.doc.project().timing.launch),
        )?;
        let pending_id = self
            .session
            .perf
            .enqueue(at, Change::ReleaseAll, "release all".into());
        let landed = self.session.perf.land_due();
        self.record_landed(landed);
        self.refresh_audio()?;
        self.status = self.describe_landing("Release all", pending_id);
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Re-derive `doc.flags()` from `live.heard_flags()` plus any remaining
    /// pending `Change::Flags` in scheduled order so UI mute/solo stays synced with audio.
    pub(super) fn sync_flags_from_live(&mut self) -> Result<()> {
        let mut ordered: Vec<&cadence_core::live::Pending> =
            self.session.perf.pending.iter().collect();
        ordered.sort_by_key(|p| p.at);
        let mut effective = self.session.perf.heard_flags().clone();
        for pending in ordered {
            if let Change::Flags { flags } = &pending.change {
                effective = flags.clone();
            }
        }
        self.doc.set_flags(effective)?;
        Ok(())
    }

    /// Toggle a lane: release it if it plays (or is about to), otherwise relaunch
    /// its last launchable node, or its first.
    pub(super) fn toggle_lane(&mut self, lane: Id, at: Option<Boundary>) -> Result<Outcome> {
        let expected = self.session.perf.expected();
        if expected.iter().any(|a| a.lane == lane) {
            return self.release_lane(lane, at);
        }
        let entry = self
            .session
            .perf
            .last_launch(lane)
            .filter(|e| self.node(e.node).is_some())
            .or_else(|| self.lane(lane).and_then(|l| l.launch.first().copied()))
            .context("This lane has no launch slots; add one in Bank (G → W)")?;
        self.launch(lane, entry, at)
    }

    pub(super) fn cancel_pending(&mut self, all: bool) -> Result<Outcome> {
        let removable: Vec<_> = self
            .session
            .perf
            .pending
            .iter()
            .filter(|p| !matches!(p.change, Change::Song { .. }))
            .map(|p| p.id)
            .collect();
        let cancel: Vec<_> = if all {
            removable
        } else {
            removable.last().copied().into_iter().collect()
        };
        if cancel.is_empty() {
            self.status = if self.session.perf.pending.is_empty() {
                "Nothing pending".into()
            } else {
                "Pending song edits stay; use Cmd/Ctrl+Z to undo them".into()
            };
            return Ok(Outcome::default());
        }
        let labels: Vec<_> = self
            .session
            .perf
            .pending
            .iter()
            .filter(|p| cancel.contains(&p.id))
            .map(|p| p.label.clone())
            .collect();
        let had_flags = self
            .session
            .perf
            .pending
            .iter()
            .any(|p| cancel.contains(&p.id) && matches!(p.change, Change::Flags { .. }));
        self.session.perf.remove_pending(&cancel);
        if had_flags {
            self.sync_flags_from_live()?;
        }
        self.refresh_audio()?;
        self.status = format!("Cancelled {}", summarize_change_labels(&labels));
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Fire a staged change on one boundary: launches, releases, mutes, solos,
    /// and any staged section jump all land atomically on the same boundary step.
    fn fire_staged(&mut self, changes: Vec<StagedChange>, boundary: Boundary) -> Result<Outcome> {
        let mut out = Outcome::default();
        let has_section_jump = changes
            .iter()
            .any(|c| matches!(c, StagedChange::JumpSection { .. }));
        if has_section_jump && self.is_solo_auditioning() {
            let stopped = self.stop_audition()?;
            out.merge(stopped);
        }

        let at = self.session.perf.boundary(self.doc.project(), boundary)?;
        let mut next_flags = self.doc.flags().clone();
        for change in &changes {
            match change {
                StagedChange::Mute { lane, muted } if self.lane(*lane).is_some() => {
                    next_flags.set_lane_muted(*lane, *muted);
                }
                StagedChange::Solo { lane, solo } if self.lane(*lane).is_some() => {
                    next_flags.set_lane_solo(*lane, *solo);
                }
                _ => {}
            }
        }
        if self.doc.set_flags(next_flags)? {
            self.session.perf.sequence += 1;
            self.session.perf.enqueue(
                at,
                Change::Flags {
                    flags: self.doc.flags().clone(),
                },
                "staged change".into(),
            );
        }

        let mut landed_section_start: Option<u32> = None;
        for change in &changes {
            match change {
                StagedChange::Launch { lane, entry } => {
                    let label = self.lane_launch_label(*lane, entry.node);
                    self.session.perf.enqueue(
                        at,
                        Change::Launch {
                            lane: *lane,
                            entry: *entry,
                        },
                        label,
                    );
                }
                StagedChange::Release { lane } => {
                    let label = self
                        .lane(*lane)
                        .map_or("lane".into(), |l| format!("{} ■", l.name));
                    self.session
                        .perf
                        .enqueue(at, Change::Release { lane: *lane }, label);
                }
                StagedChange::JumpSection { section } => {
                    if let Some(sec) = self.next_instance_of(*section) {
                        let looping = self.playing_loop().is_some();
                        let start = u64::from(sec.start_step);
                        let len = u64::from(sec.length_steps);
                        if looping {
                            self.session.transport.loop_region = Some(sec.region());
                        }
                        let segment = cadence_core::timeline::Segment::new(
                            at,
                            start,
                            looping.then_some((start, len)),
                            self.end_rule(),
                        );
                        self.session.perf.enqueue(
                            at,
                            Change::Timeline { segment },
                            format!("section {}", sec.name),
                        );
                        landed_section_start = Some(sec.start_step);
                    }
                }
                _ => {}
            }
        }
        let landed = self.session.perf.land_due();
        self.record_landed(landed);
        if !self.session.perf.playing {
            if let Some(start_step) = landed_section_start {
                self.arrange_ui.step = start_step;
                self.select_at_cursor();
                self.session.transport.step = at;
                self.session.perf.next_step = at;
                self.session.perf.next_step = at;
                out.transport
                    .push(cadence_core::runtime::TransportIntent::Seek { step: at });
            }
        }
        self.refresh_audio()?;
        self.status = if self.session.perf.playing {
            let bar_map = self.project().bar_map();
            format!(
                "The staged change lands at {} (in {} beats)",
                self.transport_step_position_label(at),
                beats_until_in(self.session.perf.next_step, at, &bar_map)
            )
        } else {
            "Applied the staged change".into()
        };
        out.changed = true;
        Ok(out)
    }

    pub fn staging(&self) -> Option<&[StagedChange]> {
        self.session.staging()
    }

    pub(super) fn start_staging(&mut self) -> Result<Outcome> {
        ensure!(
            !self.session.is_staging(),
            "Already staging · Alt+Enter fires · Cmd/Ctrl+Z pops · Esc discards"
        );
        self.session.start_staging();
        self.status =
            "Staging · launches, releases, mutes, solos & sections collect · S fires · Esc discards"
                .into();
        Ok(Outcome::default())
    }

    /// `S` key in Normal mode (in Jam mode `s` plays C# and `Alt+Enter` manages staging):
    /// - First `S`: enters staging.
    /// - Second `S`: fires all staged changes atomically if non-empty,
    ///   or exits staging cleanly with status `"Exited staging"` if empty.
    pub(super) fn toggle_stage_key(&mut self) -> Result<Outcome> {
        match self.session.staging() {
            None => self.start_staging(),
            Some([]) => {
                let out = self.finish_staging(StageChoice::Discard)?;
                self.status = "Exited staging".into();
                Ok(out)
            }
            Some(_) => self.finish_staging(StageChoice::Fire),
        }
    }

    /// Undo (`Cmd/Ctrl+Z`) while staging is non-empty pops the most recent staged change.
    pub(super) fn pop_staged(&mut self) -> Result<Outcome> {
        let Some(staging) = self.session.staging_mut() else {
            return Ok(Outcome::default());
        };
        let Some(popped) = staging.pop() else {
            self.status = "Nothing staged to undo".into();
            return Ok(Outcome::default());
        };
        let remaining = staging.len();
        let label = popped.label(self.doc.project());
        self.status = if remaining == 0 {
            format!("Unstaged {label} · 0 staged · Alt+Enter or Esc exits")
        } else {
            format!("Unstaged {label} · {remaining} staged · Alt+Enter fires · Esc discards")
        };
        Ok(Outcome::default())
    }

    /// Trigger a section jump for a number-row key slot (`0..10`) in the active bank.
    /// Never leaks Bank 1 sections onto empty slots of a partially populated Bank 2+.
    pub(super) fn trigger_bank_section_key(&mut self, slot: usize) -> Result<Outcome> {
        let bank = self.effective_bank_sections();
        let id = bank
            .get(slot)
            .copied()
            .with_context(|| match SECTION_KEYS.get(slot) {
                Some(key) => format!("No section on {key}"),
                None => format!("No section {}", slot + 1),
            })?;
        self.trigger_section_jump_by_id(id, SECTION_KEYS.get(slot).copied())
    }

    /// Trigger a section jump by absolute 0-based index across `project.sections`
    /// (used by MIDI pads, Program Change, and Next/Prev Section transport bindings).
    pub(super) fn trigger_section_jump(&mut self, index: usize) -> Result<Outcome> {
        let id = self
            .doc
            .project()
            .sections
            .get(index)
            .map(|s| s.id)
            .with_context(|| format!("No section {}", index + 1))?;
        let key_hint = self.section_key_char(id);
        self.trigger_section_jump_by_id(id, key_hint)
    }

    /// Trigger a section jump by explicit `Section` ID.
    /// When staging is active, queues `StagedChange::JumpSection` instead of mutating
    /// the timeline immediately.
    pub(super) fn trigger_section_jump_by_id(
        &mut self,
        id: Id,
        key_hint: Option<char>,
    ) -> Result<Outcome> {
        if self.session.is_staging() {
            return self.stage(StagedChange::JumpSection { section: id });
        }
        self.jump_to_section_id(id, key_hint)
    }

    /// Record a gesture in the staged change instead of letting it land.
    fn stage(&mut self, change: StagedChange) -> Result<Outcome> {
        let label = change.label(self.doc.project());
        let staging = self.session.staging_mut().context("Not staging")?;
        // A later gesture for the same lane (or a newer section jump) replaces an earlier one of its kind.
        let same = |a: &StagedChange, b: &StagedChange| match (a, b) {
            (StagedChange::Mute { lane: x, .. }, StagedChange::Mute { lane: y, .. })
            | (StagedChange::Solo { lane: x, .. }, StagedChange::Solo { lane: y, .. }) => x == y,
            (
                StagedChange::Launch { lane: x, .. } | StagedChange::Release { lane: x },
                StagedChange::Launch { lane: y, .. } | StagedChange::Release { lane: y },
            ) => x == y,
            (StagedChange::JumpSection { .. }, StagedChange::JumpSection { .. }) => true,
            _ => false,
        };
        staging.retain(|existing| !same(existing, &change));
        staging.push(change);
        let count = staging.len();
        self.status = format!(
            "Staged {label} · {count} change{} · Alt+Enter fires · Cmd/Ctrl+Z pops · Esc discards",
            if count == 1 { "" } else { "s" }
        );
        Ok(Outcome::default())
    }

    /// Fire, save or discard what has been staged.
    pub(super) fn finish_staging(&mut self, choice: StageChoice) -> Result<Outcome> {
        let changes = self.session.take_staging().context("Not staging")?;
        match choice {
            StageChoice::Discard => {
                self.status = format!(
                    "Discarded {} staged change{}",
                    changes.len(),
                    if changes.len() == 1 { "" } else { "s" }
                );
                Ok(Outcome::default())
            }
            _ if changes.is_empty() => {
                self.status = "Nothing was staged".into();
                Ok(Outcome::default())
            }
            StageChoice::Fire => {
                let boundary = self.doc.project().timing.launch;
                self.fire_staged(changes, boundary)
            }
        }
    }

    pub(super) fn add_launchable(&mut self, lane: Id, entry: Launchable) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let node_name = self
            .node(entry.node)
            .context("Node missing")?
            .display_name();
        let out = self.commit(
            vec![Edit::AddLaunchable { lane, entry }],
            format!("Added {node_name} to {lane_name} launch slots"),
        )?;
        self.selected_lane = Some(lane);
        Ok(out)
    }

    pub(super) fn drop_launchable(&mut self, lane: Id, node: Id) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let node_name = self
            .node(node)
            .map_or_else(|| format!("#{node}"), |n| n.display_name());
        self.commit(
            vec![Edit::DropLaunchable { lane, node }],
            format!("Dropped {node_name} from {lane_name}"),
        )
    }

    /// Arm or disarm live take recording.
    /// Arming while playing opens a fresh `TakeJournal` from the current step immediately;
    /// disarming while playing seals any active take cleanly.
    pub(crate) fn set_take_armed(&mut self, armed: bool) -> Result<Outcome> {
        self.session.takes.armed = armed;
        if armed {
            if self.session.perf.playing && !self.is_solo_auditioning() {
                self.ensure_take_open()?;
                self.status = "Take recording started · T → R → T disarms & seals".into();
            } else {
                self.status = "Take armed · Space starts recording · T → R → T disarms".into();
            }
        } else if self.session.takes.active.is_some() {
            self.finish_active_take()?;
            self.status = "Take disarmed & sealed · G → E → 3 views take".into();
        } else {
            self.status = "Take disarmed".into();
        }
        Ok(Outcome::default())
    }

    /// Interactive `X` in Take deck: confirm before discarding an unsaved take with events.
    pub(crate) fn request_discard_take(&mut self) -> Result<Outcome> {
        let Some(take) = self.current_take() else {
            self.status = "No take to discard".into();
            return Ok(Outcome::default());
        };
        if !self.session.takes.saved && !take.events.is_empty() {
            self.open_confirm_overlay(super::ConfirmAction::DiscardTake);
            self.status = format!(
                "Discard unsaved take ({} event{})? y/Enter confirm · Esc cancel",
                take.events.len(),
                if take.events.len() == 1 { "" } else { "s" }
            );
            return Ok(Outcome::default());
        }
        self.discard_take_action()
    }

    /// Clear any active/loaded take, sealed path, visual anchor, and range marks,
    /// removing unkept session take journal files via `HostIo::remove_file`.
    pub(crate) fn discard_take_action(&mut self) -> Result<Outcome> {
        let active_journal = self.session.takes.take_active();
        let had_active = active_journal.is_some();
        let active_path = active_journal.as_ref().and_then(|t| t.path.clone());
        drop(active_journal);
        let had_last = self.session.takes.take_last().is_some();
        let sealed_path = self.session.takes.last_sealed_path.take();
        let was_saved = self.session.takes.saved;
        if let Some(dir) = &self.session.takes.session_dir {
            if let Some(path) = active_path.as_deref() {
                if path.starts_with(dir) {
                    let _ = self.io.remove_file(path);
                }
            }
            if !was_saved {
                if let Some(path) = sealed_path.as_deref() {
                    if path.starts_with(dir) {
                        let _ = self.io.remove_file(path);
                    }
                }
            }
        }
        self.session.takes.cursor_bar = 0;
        self.session.takes.mark_start = None;
        self.session.takes.mark_end = None;
        self.session.takes.visual_anchor = None;
        self.session.takes.saved = false;
        if had_active && self.session.perf.playing {
            self.session.takes.armed = false;
        }
        self.status = if had_active || had_last {
            "Discarded take".into()
        } else {
            "No take to discard".into()
        };
        Ok(Outcome::default())
    }

    /// Open a take journal when playback starts and take recording is armed.
    pub(super) fn ensure_take_open(&mut self) -> Result<()> {
        if !self.session.takes.armed || self.session.takes.active.is_some() {
            return Ok(());
        }
        let landed = self.session.perf.land_due();
        self.record_landed(landed);
        let start = self.session.perf.next_step;
        let (path, sink) = match &self.session.takes.session_dir {
            Some(dir) => {
                let p = self.io.next_session_take_path(dir)?;
                let s = self.io.open_take_sink(&p)?;
                (Some(p), Some(s))
            }
            None => (None, None),
        };
        self.session
            .takes
            .set_active(Some(cadence_core::take::TakeJournal::open_with_sink(
                path,
                sink,
                self.session.perf.heard(),
                self.session.perf.heard_flags(),
                self.session.perf.active(),
                start,
                Some(self.session.perf.heard_segment()),
            )?));
        self.session.takes.saved = false;
        Ok(())
    }

    /// Save the active (or most recently sealed) take to the project's `takes/`
    /// folder or an explicit path.
    pub(super) fn save_take_action(&mut self, path: Option<std::path::PathBuf>) -> Result<Outcome> {
        let target = match path {
            Some(p) if p.components().count() == 1 && !p.to_string_lossy().ends_with(".jsonl") => {
                let stem = p.to_string_lossy();
                self.doc
                    .asset_base()
                    .join("takes")
                    .join(format!("{stem}.take.jsonl"))
            }
            Some(p) => p,
            None => {
                let folder = self.doc.asset_base().join("takes");
                let stem = crate::slugify(&self.doc.project().title, "take", Some(64));
                (1..)
                    .map(|n| folder.join(format!("{stem}-{n:03}.take.jsonl")))
                    .find(|p| !self.io.exists(p))
                    .expect("free take name")
            }
        };
        let take = self.save_take(&target)?;
        self.session.takes.saved = true;
        self.status = format!(
            "Saved take: {} bars, {} changes → {}",
            take.bars(),
            take.events.len(),
            target.display()
        );
        Ok(Outcome::default())
    }

    /// Whether an active or sealed take holds unsaved recorded performance events.
    pub(crate) fn has_unsaved_take_events(&self) -> bool {
        !self.session.takes.saved
            && self
                .current_take()
                .is_some_and(|take| !take.events.is_empty())
    }

    /// Guard interactive take loading behind `Confirm` whenever an unsaved take has
    /// recorded events, stacking above any open FileHub modal cleanly.
    pub(crate) fn load_or_confirm_take(&mut self, path: std::path::PathBuf) -> Result<Outcome> {
        if self.has_unsaved_take_events() {
            self.open_confirm_overlay(super::ConfirmAction::LoadTake(path));
            self.status =
                "Unsaved take · s save take & load · y / Enter discard & load · Esc cancel".into();
            return Ok(Outcome::default());
        }
        let out = self.load_take_action(path)?;
        self.overlays.take_file_hub();
        Ok(out)
    }

    /// Load a `.take.jsonl` performance file via `self.io` into the Take deck
    /// so the user can inspect, mark bar ranges, keep into the arrangement, or export it.
    pub(super) fn load_take_action(&mut self, path: std::path::PathBuf) -> Result<Outcome> {
        let resolved = if path.is_relative() && !self.io.is_file(&path) {
            let rel = self.doc.asset_base().join(&path);
            if self.io.is_file(&rel) {
                rel
            } else {
                path
            }
        } else {
            path
        };
        let take = self.io.load_take(&resolved, true)?;
        // Seal any active take journal cleanly before replacing the take view.
        self.finish_active_take()?;
        let bars = take.bars();
        let events = take.events.len();
        self.session.takes.set_last(Some(take));
        self.session.takes.last_sealed_path = Some(resolved.clone());
        self.session.takes.cursor_bar = 0;
        self.session.takes.mark_start = None;
        self.session.takes.mark_end = None;
        self.session.takes.visual_anchor = None;
        self.session.takes.saved = true;
        self.go_to_deck(crate::layout::Deck::song(crate::layout::DeckKind::Take));
        self.status = format!(
            "Loaded take: {bars} bars, {events} changes ← {} · v mark · k keep",
            resolved.display()
        );
        Ok(Outcome::default())
    }

    /// Pure Rust snapshot of live performance, pending changes, audition, and take recording state.
    pub fn live_state(&self) -> LiveStateSnapshot {
        let live = &self.session.perf;
        LiveStateSnapshot {
            playing: self.session.perf.playing,
            step: self.session.transport.step,
            next_step: self.session.perf.next_step,
            sequence: live.sequence,
            active: live.active().to_vec(),
            live_values: live.live_values().to_vec(),
            pending: live
                .pending
                .iter()
                .map(|p| LivePendingItem {
                    id: p.id,
                    at: p.at,
                    label: p.label.clone(),
                })
                .collect(),
            audition: live.audition.map(|a| LiveAuditionSummary {
                node: a.node,
                rack: a.rack,
                anchor: a.anchor,
                length: a.length,
                solo: a.solo,
            }),
            take_armed: self.session.takes.armed,
            take: self.session.takes.active.as_ref().map(|t| LiveTakeSummary {
                path: t.path.clone(),
                start_step: t.start_step(),
                changes: t.len(),
            }),
        }
    }

    /// A short, specific label for a single edit.
    pub(super) fn describe_edit(&self, edit: &Edit) -> String {
        let node = |id: Id| {
            self.doc
                .project()
                .node(id)
                .map_or_else(|| format!("node {id}"), |n| n.display_name())
        };
        match edit {
            Edit::SetValue {
                node: id,
                step,
                value,
            } => match value {
                Some(value) => format!("{} step {} → {value}", node(*id), step + 1),
                None => format!("{} step {} cleared", node(*id), step + 1),
            },
            Edit::SetNote { node: id, step, .. } => {
                format!("{} step {} note", node(*id), step + 1)
            }
            Edit::SetRhythm {
                node: id,
                step,
                active,
            } => format!(
                "{} step {} {}",
                node(*id),
                step + 1,
                if *active { "on" } else { "off" }
            ),
            Edit::PutNode { node: n } => format!("Edited {}", n.display_name()),
            Edit::RenameNode { id, name } => match name {
                Some(next) => format!("Renamed {} → {next}", node(*id)),
                None => format!("Cleared name on {}", node(*id)),
            },
            Edit::SetVariationStep {
                node: id,
                step,
                events,
            } => match events {
                Some(_) => format!("{} variation step {}", node(*id), step + 1),
                None => format!("{} variation step {} reverted", node(*id), step + 1),
            },
            Edit::SetNodeBypass { node: id, bypassed } => format!(
                "{} {}",
                node(*id),
                if *bypassed { "bypassed" } else { "active" }
            ),
            Edit::ResizeNode { node: id, length } => {
                format!("Resized {} → {length} steps", node(*id))
            }
            Edit::RemoveNode { id } => format!("Deleted {}", node(*id)),
            Edit::AddLaunchable { lane, entry } => format!(
                "Added {} launch slot to {}",
                node(entry.node),
                self.lane(*lane)
                    .map_or_else(|| format!("lane {lane}"), |l| l.name.clone())
            ),
            Edit::DropLaunchable { lane, node: nid } => format!(
                "Dropped {} launch slot from {}",
                node(*nid),
                self.lane(*lane)
                    .map_or_else(|| format!("lane {lane}"), |l| l.name.clone())
            ),
            Edit::SetException {
                placement,
                step,
                events,
            } => {
                let lane = self
                    .placement(*placement)
                    .map_or_else(|| format!("placement {placement}"), |(l, _)| l.name.clone());
                match events {
                    Some(_) => format!("{lane} step {} changed in this placement only", step + 1),
                    None => format!("{lane} step {} follows its node again", step + 1),
                }
            }
            Edit::PutPlacement { lane, .. } => format!(
                "Edited placement on {}",
                self.lane(*lane)
                    .map_or_else(|| format!("lane {lane}"), |l| l.name.clone())
            ),
            Edit::RemovePlacement { id } => match self.placement(*id) {
                Some((lane, pl)) => format!("Removed {} from {}", node(pl.node), lane.name),
                None => format!("Removed placement #{id}"),
            },
            Edit::PutLane { lane } => format!("Edited lane {}", lane.name),
            Edit::RemoveLane { id } => format!(
                "Deleted lane {}",
                self.lane(*id)
                    .map_or_else(|| format!("#{id}"), |l| l.name.clone())
            ),
            Edit::PutSection { section } => format!("Edited section {}", section.name),
            Edit::RemoveSection { id } => format!(
                "Deleted section {}",
                self.doc
                    .project()
                    .section(*id)
                    .map_or_else(|| format!("#{id}"), |s| s.name.clone())
            ),
            Edit::PutInstance { instance } => format!(
                "Placed {} at bar {}",
                self.doc
                    .project()
                    .section(instance.section)
                    .map_or("section", |section| section.name.as_str()),
                self.doc
                    .project()
                    .bar_map()
                    .bar_at_step(u64::from(instance.start_step))
                    .bar
                    + 1
            ),
            Edit::RemoveInstance { id } => {
                let label = self
                    .doc
                    .project()
                    .instances
                    .iter()
                    .find(|inst| inst.id == *id)
                    .and_then(|inst| {
                        self.doc.project().section(inst.section).map(|sec| {
                            let bar = self
                                .doc
                                .project()
                                .bar_map()
                                .bar_at_step(u64::from(inst.start_step))
                                .bar
                                + 1;
                            format!("Removed {} at bar {bar}", sec.name)
                        })
                    });
                label.unwrap_or_else(|| format!("Removed section instance #{id}"))
            }
            Edit::RemoveRack { id } => format!(
                "Deleted rack {}",
                self.rack(*id)
                    .map_or_else(|| format!("#{id}"), |r| r.name.clone())
            ),
            Edit::RemoveEffect { device } => format!(
                "Deleted effect {}",
                self.effect(*device)
                    .map_or_else(|| format!("#{device}"), |(_, d)| d.name.clone())
            ),
            Edit::RemoveModulation { id } => format!(
                "Deleted modulation {}",
                self.doc
                    .project()
                    .modulations
                    .iter()
                    .find(|m| m.id == *id)
                    .map_or_else(|| format!("#{id}"), |m| m.name.clone())
            ),
            Edit::RemoveDuck { id } => format!(
                "Deleted duck {}",
                self.doc
                    .project()
                    .ducks
                    .iter()
                    .find(|d| d.id == *id)
                    .map_or_else(|| format!("#{id}"), |d| d.name.clone())
            ),
            Edit::SetSectionValue {
                section,
                address,
                value,
            } => {
                let sec = self
                    .doc
                    .project()
                    .section(*section)
                    .map_or_else(|| format!("section {section}"), |s| s.name.clone());
                match value {
                    Some(_) => format!("Pinned {} in {sec}", self.param_label(*address)),
                    None => format!("Cleared {} in {sec}", self.param_label(*address)),
                }
            }
            Edit::SetInstanceValue { address, value, .. } => match value {
                Some(_) => format!("Pinned {} on section instance", self.param_label(*address)),
                None => format!("Cleared {} on section instance", self.param_label(*address)),
            },
            Edit::SetSectionNodeOverride {
                section,
                target,
                replacement,
            } => {
                let sec = self
                    .doc
                    .project()
                    .section(*section)
                    .map_or_else(|| format!("section {section}"), |s| s.name.clone());
                match replacement {
                    Some(rep) => format!("Overrode {} → {} in {sec}", node(*target), node(*rep)),
                    None => format!("Cleared {} override in {sec}", node(*target)),
                }
            }
            Edit::SetInstanceNodeOverride {
                target,
                replacement,
                ..
            } => match replacement {
                Some(rep) => {
                    format!(
                        "Overrode {} → {} on section instance",
                        node(*target),
                        node(*rep)
                    )
                }
                None => format!("Cleared {} override on section instance", node(*target)),
            },
            Edit::SetTempo { bpm } => format!("Tempo {bpm:.1} BPM"),
            Edit::SetTimeSignature { time_signature } => {
                format!("Time signature {}", time_signature.label())
            }
            Edit::SetKey { root_midi, scale } => format!(
                "Key {} {}",
                cadence_core::music::note_name(*root_midi),
                cadence_core::music::scale_label(scale)
            ),
            Edit::SetBars { bars } => format!("Song length {bars} bars"),
            Edit::RenameProject { title } => format!("Song title {title}"),
            Edit::SetHarmony { node: curve } => match curve {
                Some(id) => format!("Every lane follows {}", node(*id)),
                None => "No song harmony".into(),
            },
            Edit::SetFeel { amount } => match amount {
                Some(swing) => format!("Every lane swings {:.0}%", swing * 100.0),
                None => "Song feel is straight".into(),
            },
            Edit::SetLiveTiming { .. } => "Live timing".into(),
            _ => "Edited the project".into(),
        }
    }

    /// `Lane ▶ Node` for a lane node launch.
    pub fn lane_launch_label(&self, lane: Id, node: Id) -> String {
        format!(
            "{} ▶ {}",
            self.lane(lane).map_or("?", |l| l.name.as_str()),
            self.node(node)
                .map_or_else(|| "?".to_string(), |n| n.display_name())
        )
    }

    /// True while the active take journal has hit its bounded on-disk size cap (`MAX_TAKE_BYTES`).
    pub fn take_capped(&self) -> bool {
        self.session
            .takes
            .active
            .as_ref()
            .is_some_and(cadence_core::take::TakeJournal::is_capped)
    }

    pub fn take_recording(&self) -> Option<(u64, usize)> {
        self.session
            .takes
            .active
            .as_ref()
            .map(|t| (t.start_step(), t.len()))
    }

    /// MIDI input: MIDI Learn, universal MMC transport, profile/user CC/Note mappings,
    /// performance pad modes (Notes/Sections/Mutes), live velocity-sensitive play,
    /// live MIDI note recording, and bi-directional hardware LED/OLED feedback.
    pub fn handle_midi(&mut self, message: MidiMessage) -> Result<Outcome> {
        self.handle_midi_event(message)
    }

    /// Release every note held by MIDI input.
    pub fn release_midi(&mut self) -> Outcome {
        Outcome {
            live_notes_off: self
                .input
                .midi_held
                .drain(..)
                .map(|(midi, rack_id)| super::RackNoteOff { rack_id, midi })
                .collect(),
            ..Outcome::default()
        }
    }
}

/// How a staged change finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageChoice {
    Fire,
    Discard,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::DeckView;
    use crate::{Action, DeckKind};
    use cadence_core::material::{NodeType, ValueUnit};
    use cadence_core::params::{ConductorSlotParam, ParamRef, VoiceSlotParam};
    use cadence_core::runtime::AudioSnapshot;

    fn demo_norm_values_node(project: &Project) -> Id {
        project
            .nodes
            .iter()
            .find(|n| project.node_type(n.id).ok() == Some(NodeType::Values(ValueUnit::Normalized)))
            .expect("demo normalized values node")
            .id
    }

    /// The demo with M1 bound to the Saw's cutoff and driven by the demo's contour curve.
    fn app_with_a_driven_macro() -> (App, ParamRef) {
        use cadence_core::rack::{ModuleKind, ModuleParam};

        let mut app = App::new_in_memory(Project::demo(), "live-values.json".into()).unwrap();
        let saw = app
            .project()
            .racks
            .iter()
            .find(|r| r.name == "Saw")
            .expect("demo Saw rack");
        let saw_id = saw.id;
        let saw_voice = saw.voice_patch().expect("Saw voice patch");
        let zone_id = saw_voice.zones[0].id;
        let filter_mod_id = saw_voice.zones[0]
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
            .expect("Saw filter module")
            .id;
        let curve_id = demo_norm_values_node(app.project());
        app.apply(Action::BindMacro {
            index: 0,
            target: ParamRef::Module {
                rack: saw_id,
                zone: zone_id,
                module: filter_mod_id,
                param: ModuleParam::Cutoff,
            },
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
        let target = ParamRef::Macro { index: 0 };
        app.apply(Action::AddModulation {
            name: "Sweep".into(),
            target,
            node: curve_id,
        })
        .unwrap();
        (app, target)
    }

    /// The cutoff values the engine is given for the Saw, one per step of the window.
    fn cutoff_lane(app: &App) -> Vec<f32> {
        let lanes = &app.session.audio_score().mod_lanes;
        assert_eq!(lanes.len(), 1, "only the Saw's cutoff is driven");
        lanes[0].values.clone()
    }

    fn macro_slot(app: &App, slot: usize) -> crate::view::MacroSlotView {
        let frame = app.frame_view(&AudioSnapshot::default(), "test");
        frame
            .decks
            .iter()
            .find_map(|deck| match &deck.view {
                DeckView::Macros(macros) => Some(macros.slots[slot].clone()),
                _ => None,
            })
            .expect("the Macros deck is open")
    }

    #[test]
    fn riding_a_driven_macro_is_heard_at_once_and_does_not_edit_the_song() {
        let (mut app, target) = app_with_a_driven_macro();
        let curve = cutoff_lane(&app);
        assert!(
            curve.iter().any(|v| (v - curve[0]).abs() > 1e-3),
            "the curve moves the cutoff"
        );
        let revision = app.revision();
        let written = app.project().macro_control(0).unwrap().value;

        // Riding the macro is heard at once on every step, over the curve.
        app.apply(Action::LiveValue {
            target,
            value: Some(0.3),
        })
        .unwrap();
        assert!(cutoff_lane(&app).iter().all(|v| (v - 0.3).abs() < 1e-6));
        assert_eq!(app.session.perf.live_value(target), Some(0.3));
        assert!(app.status.contains("live at 30%"), "{}", app.status);

        // The song is untouched: nothing was written and there is nothing to undo.
        assert_eq!(app.revision(), revision);
        assert_eq!(app.project().macro_control(0).unwrap().value, written);

        // The Macros deck and the top bar say a live value is playing.
        app.open_deck(DeckKind::Macros).unwrap();
        let slot = macro_slot(&app, 0);
        assert!(slot.live_value);
        assert!((slot.effective_value.unwrap() - 0.3).abs() < 1e-6);
        let frame = app.frame_view(&AudioSnapshot::default(), "test");
        assert_eq!(frame.chrome.live_values, 1);

        // Direct Macro dial drag (`SetMacroValue`) or Radial sculpt scrub moves by live value, and `0` releases.
        app.apply_pointer_op(crate::PointerOp::SetMacroValue {
            index: 0,
            value: 0.31,
        })
        .unwrap();
        assert!((app.session.perf.live_value(target).unwrap() - 0.31).abs() < 1e-6);
        app.press_keys(["0"]).unwrap();
        assert_eq!(app.session.perf.live_value(target), None);
        assert_eq!(cutoff_lane(&app), curve);
        assert!(!macro_slot(&app, 0).live_value);
        assert_eq!(app.revision(), revision);
    }

    #[test]
    fn a_nudge_starts_from_where_the_curve_has_the_parameter() {
        let (mut app, target) = app_with_a_driven_macro();
        let now = app.driven_now(target).unwrap();
        assert!(!now.live);
        app.open_deck(DeckKind::Macros).unwrap();
        app.press_keys(["q", "Right", "Esc"]).unwrap();
        let expected = app.param_native_nudge_normalized(target, now.value, 1, false);
        assert!((app.session.perf.live_value(target).unwrap() - expected).abs() < 1e-6);
    }

    #[test]
    fn live_values_ride_sound_and_score_targets_and_keep_into_curves_or_constants() {
        let (mut app, macro_target) = app_with_a_driven_macro();
        let curve_id = app
            .project()
            .driver(macro_target)
            .expect("macro driver")
            .node;

        // Ride a driven macro and verify live_state snapshot.
        app.apply(Action::LiveValue {
            target: macro_target,
            value: Some(0.4),
        })
        .unwrap();
        assert_eq!(app.session.perf.live_value(macro_target), Some(0.4));
        let snap = app.live_state();
        assert_eq!(snap.live_values.len(), 1);
        assert_eq!(snap.live_values[0].0, macro_target);
        assert!((snap.live_values[0].1 - 0.4).abs() < 1e-6);

        // Non-destructive Keep inserts a breakpoint on the driving curve and releases live value.
        app.apply(Action::KeepLiveValue {
            target: macro_target,
            flatten: false,
        })
        .unwrap();
        assert_eq!(app.session.perf.live_value(macro_target), None);
        assert!(app.project().driver(macro_target).is_some());
        assert!((app.project().value_at(curve_id, 0.0).unwrap() - 0.4).abs() < 1e-5);

        // Flattening Keep removes the driving modulation, writes the constant, and releases.
        app.apply(Action::LiveValue {
            target: macro_target,
            value: Some(0.65),
        })
        .unwrap();
        app.apply(Action::KeepLiveValue {
            target: macro_target,
            flatten: true,
        })
        .unwrap();
        assert_eq!(app.session.perf.live_value(macro_target), None);
        assert!(app.project().driver(macro_target).is_none());
        assert!((app.project().macro_control(0).unwrap().value - 0.65).abs() < 1e-6);

        // Score addresses (Song feel, Lane transpose) can also be ridden live and kept.
        let lane0 = app.project().lanes[0].id;
        let lane_tr = ParamRef::Lane {
            lane: lane0,
            slot: VoiceSlotParam::Transpose,
        };
        let song_feel = ParamRef::Song {
            slot: ConductorSlotParam::Feel,
        };
        let rev = app.revision();
        let tr_norm = VoiceSlotParam::Transpose.normalize(12.0);
        let feel_norm = ConductorSlotParam::Feel.normalize(0.25);
        app.apply(Action::LiveValue {
            target: lane_tr,
            value: Some(tr_norm),
        })
        .unwrap();
        app.apply(Action::LiveValue {
            target: song_feel,
            value: Some(feel_norm),
        })
        .unwrap();
        assert_eq!(app.revision(), rev, "live score values do not mutate song");
        assert_eq!(app.session.perf.live_values().len(), 2);

        app.apply(Action::KeepAllLiveValues { flatten: false })
            .unwrap();
        assert!(app.session.perf.live_values().is_empty());
        assert_eq!(app.lane(lane0).unwrap().voice.transpose, Some(12));
        assert!((app.project().feel.unwrap() - 0.25).abs() < 1e-4);

        // Missing entities are rejected cleanly.
        assert!(app
            .apply(Action::LiveValue {
                target: ParamRef::Macro { index: 5 },
                value: Some(0.5),
            })
            .is_err());
    }

    #[test]
    fn a_parameter_a_curve_writes_directly_is_ridden_from_its_own_control() {
        use cadence_core::mixer::{OutParam, RackRef};
        let mut app = App::new_in_memory(Project::demo(), "live-values.json".into()).unwrap();
        let rack = app.project().racks[0].clone();
        let curve_id = demo_norm_values_node(app.project());
        let address = ParamRef::Out {
            rack: RackRef::Rack(rack.id),
            param: OutParam::Pan,
        };
        app.apply(Action::AddModulation {
            name: "Drift".into(),
            target: address,
            node: curve_id,
        })
        .unwrap();
        let target = app
            .driven_target(address)
            .expect("the curve writes the pan");
        let written = app.rack(rack.id).unwrap().out.pan;
        let revision = app.revision();
        let now = app.driven_now(target).unwrap().value;

        // The nudge that would edit the pan rides it instead, by parameter-native pan step.
        app.nudge_param(address, 1, true, false).unwrap();
        let expected = app.param_native_nudge_normalized(address, now, 1, true);
        let ridden = app.session.perf.live_value(target).expect("a live value");
        assert!((ridden - expected).abs() < 1e-5, "{ridden} vs {expected}");
        assert_eq!(app.rack(rack.id).unwrap().out.pan, written);
        assert_eq!(app.revision(), revision);
        let mut live_cache = crate::view::live_params::LiveParamCache::default();
        assert_eq!(
            app.evaluate_live_param_cached(address, 0.0, &mut live_cache),
            Some(ridden)
        );
        assert!(app
            .param_driver_pills_cached(address, &mut live_cache)
            .contains(&"LIVE".to_string()));

        // Reset releases it; a second reset is the ordinary reset to the default.
        app.reset_param_default(address).unwrap();
        assert_eq!(app.session.perf.live_value(target), None);
        assert_eq!(app.revision(), revision);
        assert!(!app
            .param_driver_pills_cached(address, &mut live_cache)
            .contains(&"LIVE".to_string()));

        // A rack's out gain curve scales its fader, so the fader stays an ordinary edit.
        let gain = ParamRef::Out {
            rack: RackRef::Rack(app.project().racks[0].id),
            param: OutParam::Gain,
        };
        assert_eq!(app.driven_target(gain), None);
    }

    #[test]
    fn an_armed_take_records_live_values() {
        use cadence_core::take::TakeChange;
        let (mut app, target) = app_with_a_driven_macro();
        app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(8);
        app.apply(Action::LiveValue {
            target,
            value: Some(0.25),
        })
        .unwrap();
        app.advance(8);
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        let take = app
            .session
            .takes
            .active
            .as_ref()
            .expect("a take is recording");
        let ridden: Vec<_> = take
            .events()
            .iter()
            .filter_map(|event| match &event.change {
                TakeChange::LiveValue { target: t, value } if *t == target => {
                    Some((event.at, *value))
                }
                _ => None,
            })
            .collect();
        assert_eq!(ridden.len(), 2, "{ridden:?}");
        assert_eq!(ridden[0].1, Some(0.25));
        assert_eq!(ridden[1].1, None);
        assert!(ridden[1].0 > ridden[0].0);
    }

    #[test]
    fn immediate_landing_does_not_report_unrelated_pending_item_step() {
        let mut project = Project::demo();
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 4;
        let lane0 = project.lanes[0].id;
        let lane1 = project.lanes[1].id;
        let node0 = project.lanes[0].placements[0].node;
        let node1 = project.lanes[1].placements[0].node;
        let mut app = App::new_in_memory(project, "landing-id.json".into()).unwrap();

        app.apply(Action::Play { playing: true }).unwrap();
        // Step 18: 2 steps past bar 1 (within 4-step late tolerance of bar 1),
        // while the next 2-bar boundary lies ahead at step 32 (outside tolerance of step 0).
        app.advance(18);

        // Queue a future 2-bar launch on lane0 (remains pending at step 32).
        app.apply(Action::Launch {
            lane: lane0,
            entry: Launchable::new(node0),
            at: Some(Boundary::Bars { count: 2 }),
        })
        .unwrap();
        assert!(app.status.contains("lands at"), "{}", app.status);
        assert_eq!(app.session.perf.pending.len(), 1);

        // Trigger a Bar launch on lane1: late tolerance snaps it to step 16 (< next_step = 18),
        // so `land_due()` lands it immediately while lane0 stays pending at step 32.
        app.apply(Action::Launch {
            lane: lane1,
            entry: Launchable::new(node1),
            at: Some(Boundary::Bar),
        })
        .unwrap();
        assert!(
            !app.status.contains("lands at"),
            "immediate landing must not report earlier unrelated pending item: {}",
            app.status
        );
        assert_eq!(app.session.perf.pending.len(), 1);
    }

    #[test]
    fn record_landed_and_describe_landing_report_song_position_after_cue_and_loop() {
        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(164).unwrap();
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 0;
        let lane_id = project.lanes[0].id;
        let node_id = project.lanes[0].placements[0].node;
        let mut app = App::new_in_memory(project, "landed-song-bar.json".into()).unwrap();

        // Advance 34 bars of transport from bar 1, then schedule a loop over bars 137-144.
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(34 * 16 - 4);
        app.apply(Action::SetLoopRegion {
            start_step: 136 * 16,
            length_steps: 8 * 16,
        })
        .unwrap();
        assert!(
            app.status.contains("lands at 137.1.1"),
            "pending loop should report song position 137.1.1, got: {}",
            app.status
        );
        app.advance(5);
        assert!(
            app.status.contains("Landed at 137.1.1 · Looping bars 137–144"),
            "landed loop must report song bar 137.1.1 (not raw elapsed transport bar 035.1.1), got: {}",
            app.status
        );
        assert_eq!(app.song_step_heard() / 16 + 1, 137);

        // Launching a lane node while playing inside bars 137-144 also reports song position (138.1.1).
        app.apply(Action::Launch {
            lane: lane_id,
            entry: Launchable::new(node_id),
            at: Some(Boundary::Bar),
        })
        .unwrap();
        assert!(
            app.status.contains("lands at 138.1.1"),
            "pending launch inside loop should report 138.1.1, got: {}",
            app.status
        );
        app.advance(16);
        assert!(
            app.status.contains("Landed at 138.1.1"),
            "landed launch inside loop must report song position 138.1.1, got: {}",
            app.status
        );

        // Late-tolerance snap right after cueing mid-bar to bar 137 clamps to segment start
        // rather than falling back to the end of the song.
        app.apply(Action::Stop).unwrap();
        app.apply(Action::Stop).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.advance(1);
        app.apply(Action::CueSong {
            step: 136 * 16,
            play: true,
        })
        .unwrap();
        assert_eq!(app.session.perf.heard_segment().from, 1);
        assert_eq!(app.transport_step_position_label(0), "137.1.1");
        app.record_landed(vec![Landed {
            at: 0,
            change: Change::ReleaseAll,
            label: "release all".into(),
        }]);
        assert_eq!(app.status, "Landed at 137.1.1 · release all");
    }

    #[test]
    fn record_landed_keeps_up_to_three_labels_verbatim_and_summarizes_larger_batches() {
        let mut app = App::new_in_memory(Project::demo(), "landed-summary.json".into()).unwrap();
        let make_batch = |count: usize| -> Vec<Landed> {
            (1..=count)
                .map(|i| Landed {
                    at: 16,
                    change: Change::ReleaseAll,
                    label: format!("Edit step {i}"),
                })
                .collect()
        };

        app.record_landed(make_batch(3));
        assert_eq!(
            app.status,
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · Edit step 3"
        );

        app.record_landed(make_batch(4));
        assert_eq!(
            app.status,
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · +2 more"
        );

        app.record_landed(make_batch(16));
        assert_eq!(
            app.status,
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · +14 more"
        );
        assert!(
            app.status.len() < 80,
            "summarized landed status must stay compact, got {} chars: {}",
            app.status.len(),
            app.status
        );
    }
}
