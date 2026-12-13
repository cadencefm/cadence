//! Performing: launching nodes over the arrangement, live mute and solo,
//! live parameter values, staging, and live edits on the single performance clock.
mod take_files;
use super::{App, Outcome};
use crate::live_session::{LiveUpdate, MixFlag, Review, Ride, SwitchIntent};
use anyhow::{ensure, Context, Result};
use cadence_core::live::{beats_until_in, position_label_in, Landed, StagedChange};
use cadence_core::material::{
    Boundary, Edit, EditTiming, Id, Launchable, Modulation, NodeBody, MAX_LITERAL_STEPS,
};
use cadence_core::mixer::RackRef;
use cadence_core::params::ParamRef;
use std::path::PathBuf;
pub(crate) use take_files::TakeDestination;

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
        self.project()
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
            self.project()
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
        let current = self.project().timing.launch;
        if matches!(current, Boundary::Bars { .. }) && !choices.contains(&current) {
            choices.push(current);
        }
        let project = self.project();
        for node in &project.nodes {
            if !project.is_inline_node(node.id) || current == (Boundary::Cycle { node: node.id }) {
                choices.push(Boundary::Cycle { node: node.id });
            }
        }
        choices
    }

    pub(in crate::controller::dispatch) fn set_launch_boundary(
        &mut self,
        boundary: Boundary,
    ) -> Result<Outcome> {
        let mut timing = self.project().timing;
        timing.launch = boundary;
        let label = boundary.label(self.project());
        let out = self.commit_edit(Edit::SetLiveTiming { timing })?;
        self.set_status(format!("Launch quantize → {label}"));
        Ok(out)
    }

    pub(crate) fn cycle_launch_boundary(&mut self, delta: isize) -> Result<Outcome> {
        let choices = self.live_boundary_choices();
        let current = self.project().timing.launch;
        let idx = choices.iter().position(|&b| b == current).unwrap_or(0) as isize;
        let next = choices[(idx + delta).rem_euclid(choices.len() as isize) as usize];
        self.set_launch_boundary(next)
    }

    pub(crate) fn toggle_edit_timing(&mut self) -> Result<Outcome> {
        let mut timing = self.project().timing;
        timing.edits = match timing.edits {
            EditTiming::Now => EditTiming::Launch,
            EditTiming::Launch => EditTiming::Now,
        };
        let label = match timing.edits {
            EditTiming::Now => "Now (next step)",
            EditTiming::Launch => "Follow Launch Quantize",
        };
        let out = self.commit_edit(Edit::SetLiveTiming { timing })?;
        self.set_status(format!("Live edit timing → {label}"));
        Ok(out)
    }

    pub(crate) fn adjust_late_tolerance(&mut self, delta: isize) -> Result<Outcome> {
        let mut timing = self.project().timing;
        let max = cadence_core::material::MAX_LATE_TOLERANCE as isize;
        let next = (timing.late_tolerance_steps as isize + delta).clamp(0, max) as u32;
        timing.late_tolerance_steps = next;
        let out = self.commit_edit(Edit::SetLiveTiming { timing })?;
        self.set_status(format!(
            "Late boundary tolerance → {next} step{}",
            if next == 1 { "" } else { "s" }
        ));
        Ok(out)
    }

    /// Recompile the sliding ring window published to the audio engine.
    pub(crate) fn refresh_audio(&mut self) -> Result<()> {
        self.playback.session.refresh_audio(&self.playback.doc)
    }

    /// Format a transport step as its musical `bar.beat.step` song position,
    /// matching the transport header (raw step during solo audition, timeline-mapped
    /// song position otherwise).
    pub(crate) fn transport_step_position_label(&self, transport_step: u64) -> String {
        let step = if self.is_solo_auditioning() {
            transport_step
        } else {
            let clamped = transport_step.max(self.live().heard_segment().from);
            self.song_position(clamped)
        };
        position_label_in(step, &self.project().bar_map())
    }

    pub(crate) fn describe_landed(&mut self, landed: Vec<Landed>) {
        if landed.is_empty() {
            return;
        }
        let labels: Vec<_> = landed.iter().map(|l| l.label.clone()).collect();
        let landed_at = landed.last().map_or(0, |l| l.at);
        self.set_status(format!(
            "Landed at {} · {}",
            self.transport_step_position_label(landed_at),
            summarize_change_labels(&labels)
        ));
    }

    pub(in crate::controller::dispatch) fn report_live(&mut self, update: LiveUpdate) -> Outcome {
        let mut out = Outcome::default();
        let message = match update {
            LiveUpdate::Notice(message) => message,
            LiveUpdate::Scheduled { label, id } => {
                out.changed = true;
                self.describe_landing(&label, id)
            }
            LiveUpdate::Fired {
                at,
                moved_to,
                stopped_solo,
            } => {
                if stopped_solo {
                    self.stop_pending_browser_audition();
                    out = self.release_held();
                    out.audition = Some(crate::AuditionCommand::Stop);
                    out.transport
                        .push(cadence_core::runtime::TransportIntent::Play { playing: false });
                }
                if let Some(step) = moved_to {
                    self.move_score_cursor(None, step);
                    out.transport
                        .push(cadence_core::runtime::TransportIntent::Seek { step: at });
                }
                out.changed = true;
                if self.playing() {
                    format!(
                        "The staged change lands at {} (in {} beats)",
                        self.transport_step_position_label(at),
                        beats_until_in(self.live().next_step, at, &self.project().bar_map())
                    )
                } else {
                    "Applied the staged change".into()
                }
            }
        };
        self.set_status(message);
        out
    }

    pub(in crate::controller::dispatch) fn switch_lane(
        &mut self,
        lane: Id,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<Outcome> {
        let update =
            self.playback
                .session
                .lane_switch(&mut self.playback.doc, lane, flag, intent)?;
        Ok(self.report_live(update))
    }

    pub(in crate::controller::dispatch) fn clear_every_lane_flag(
        &mut self,
        flag: MixFlag,
    ) -> Result<Outcome> {
        let update = self
            .playback
            .session
            .clear_lane_flag(&mut self.playback.doc, flag)?;
        Ok(self.report_live(update))
    }

    pub(in crate::controller::dispatch) fn switch_rack(
        &mut self,
        rack: RackRef,
        flag: MixFlag,
        intent: SwitchIntent,
    ) -> Result<Outcome> {
        let update =
            self.playback
                .session
                .rack_switch(&mut self.playback.doc, rack, flag, intent)?;
        Ok(self.report_live(update))
    }

    /// Give any valid parameter address (Sound or Score, written or driven) a live value
    /// in normalized `0.0..=1.0`, or release it back to its written/driven value with `None`.
    ///
    /// A live value is heard at once in place of the written or driven value. It is a
    /// performance gesture, not an edit: the song is not changed, there is nothing to undo,
    /// and an armed take records it.
    pub(in crate::controller::dispatch) fn set_live_value(
        &mut self,
        target: ParamRef,
        value: Option<f32>,
        label: String,
    ) -> Result<Outcome> {
        let ride = match value {
            Some(value) => Ride::set(target, value, label.clone())?,
            None => Ride::release(target, label.clone()),
        };
        if !self
            .playback
            .session
            .apply_rides(&self.playback.doc, vec![ride])?
        {
            self.set_status("That parameter has no live value");
            return Ok(Outcome::default());
        }
        self.set_status(label);
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    /// Ride or release any valid parameter address (Sound or Score, written or driven).
    pub(in crate::controller::dispatch) fn apply_live_value(
        &mut self,
        target: ParamRef,
        value: Option<f32>,
    ) -> Result<Outcome> {
        self.project().validate_address(target)?;
        let name = self
            .project()
            .driver(target)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| self.param_label(target));
        match value {
            Some(value) => self.ride(target, &name, value),
            None => match self.release_live_value(target, &name)? {
                Some(released) => Ok(released),
                None => {
                    self.set_status(if self.project().driver(target).is_some() {
                        format!("{name} already follows its curve")
                    } else {
                        format!("{name} has no live value")
                    });
                    Ok(Outcome::default())
                }
            },
        }
    }

    /// Release every live value, returning each parameter to its written or driven value.
    pub(in crate::controller::dispatch) fn release_live_values(&mut self) -> Result<Outcome> {
        let targets = self.live().live_values();
        if targets.is_empty() {
            self.set_status("No live values to release");
            return Ok(Outcome::default());
        }
        let count = targets.len();
        let releases = targets
            .iter()
            .map(|&(target, _)| {
                Ride::release(target, format!("Release {}", self.param_label(target)))
            })
            .collect();
        self.playback
            .session
            .apply_rides(&self.playback.doc, releases)?;
        self.set_status(format!(
            "Released {count} live value{} · written/driven values play again",
            if count == 1 { "" } else { "s" }
        ));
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
    pub(in crate::controller::dispatch) fn keep_live_value(
        &mut self,
        target: ParamRef,
        flatten: bool,
    ) -> Result<Outcome> {
        let value = self
            .live()
            .live_value(target)
            .with_context(|| format!("No live value is active on {}", self.param_label(target)))?;
        self.keep_live_value_entries(vec![(target, value)], flatten)
    }

    /// Keep all active live values into the document as one undoable edit, then release them.
    pub(in crate::controller::dispatch) fn keep_all_live_values(
        &mut self,
        flatten: bool,
    ) -> Result<Outcome> {
        let entries: Vec<(ParamRef, f32)> = self.live().live_values().to_vec();
        if entries.is_empty() {
            self.set_status("No live values to keep");
            return Ok(Outcome::default());
        }
        self.keep_live_value_entries(entries, flatten)
    }

    fn keep_live_value_entries(
        &mut self,
        entries: Vec<(ParamRef, f32)>,
        flatten: bool,
    ) -> Result<Outcome> {
        let song_step = if self.live().playing {
            self.song_step_heard()
        } else {
            u64::from(self.arrange_ui().step)
        };
        let freeze_needed = if flatten {
            0
        } else {
            let project = self.project();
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
            self.playback.doc.fresh_ids(freeze_needed)?.into_iter()
        } else {
            Vec::new().into_iter()
        };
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
        let releases = entries
            .into_iter()
            .map(|(target, _)| {
                Ride::release(target, format!("Release {}", self.param_label(target)))
            })
            .collect();
        self.commit_with_rides(edits, summary, releases)
    }

    /// What drives `target` at the position being heard, or at the cursor when stopped.
    pub(crate) fn driven_now(&self, target: ParamRef) -> Option<crate::view::Driven> {
        let query_time = if self.live().playing {
            self.song_step_heard()
        } else {
            self.arrange_ui().step as u64
        };
        self.driven_value_at(target, query_time as f64)
    }

    /// Set any valid parameter address live by hand: `name` is how the status line calls it.
    pub(in crate::controller::dispatch) fn ride(
        &mut self,
        target: ParamRef,
        name: &str,
        value: f32,
    ) -> Result<Outcome> {
        let label = self.ride_label(target, name, value);
        self.set_live_value(target, Some(value), label)
    }

    pub(crate) fn ride_label(&self, target: ParamRef, name: &str, value: f32) -> String {
        let formatted = self.format_param_normalized_value(target, value);
        match self.driven_now(target) {
            Some(driven) => format!("{name} live at {formatted} over {}", driven.driver_label),
            None => format!("{name} live at {formatted}"),
        }
    }

    /// Release the live value of `target` if it has one. `None` when it has none, so the
    /// caller's reset means what it meant before.
    pub(in crate::controller::dispatch) fn release_live_value(
        &mut self,
        target: ParamRef,
        name: &str,
    ) -> Result<Option<Outcome>> {
        if self.live().live_value(target).is_none() {
            return Ok(None);
        }
        let label = match self.driven_now(target) {
            Some(driven) => format!("{name} released · {}", driven.driver_label),
            None => format!("{name} released · restored written value"),
        };
        self.set_live_value(target, None, label).map(Some)
    }

    pub(crate) fn describe_landing(&self, label: &str, pending_id: Option<u64>) -> String {
        let Some(pending_id) = pending_id else {
            return label.to_owned();
        };
        if !self.live().playing {
            return label.to_string();
        }
        let Some(pending) = self.live().pending().iter().find(|p| p.id == pending_id) else {
            return label.to_string();
        };
        let bar_map = self.project().bar_map();
        format!(
            "{label} · lands at {} (in {} beats)",
            self.transport_step_position_label(pending.at),
            beats_until_in(self.live().next_step, pending.at, &bar_map)
        )
    }

    /// Headless clock for scripts and tests: advance the transport as if it
    /// had played `steps` sixteenths, respecting `EndRule::Stop`.
    pub(in crate::controller::dispatch) fn advance(&mut self, steps: u64) -> Outcome {
        if !self.live().playing {
            return Outcome::default();
        }
        let target = self.live().next_step.saturating_add(steps);
        let stop = if self.is_solo_auditioning() {
            None
        } else {
            let song_len = self.project().arrangement_steps() as u64;
            self.live()
                .timeline()
                .stop_at(self.live().next_step, song_len)
        };
        let (step, next, playing) = match stop {
            Some(stop) if target >= stop => (stop, stop, false),
            _ => (target.saturating_sub(1), target, true),
        };
        let mut out = self.observe_transport(step, next, playing, false);
        let bar_start = self
            .project()
            .bar_map()
            .snap_bar_down(self.live().next_step.saturating_sub(1));
        if self.live().base != bar_start {
            match self.refresh_audio() {
                Ok(()) => out.changed = true,
                Err(error) => self.set_status(format!("Live window update failed · {error:#}")),
            }
        }
        out
    }

    pub(in crate::controller::dispatch) fn launch(
        &mut self,
        lane: Id,
        entry: Launchable,
        at: Option<Boundary>,
    ) -> Result<Outcome> {
        let update = self
            .playback
            .session
            .gate(&mut self.playback.doc, lane, Some(entry), at)?;
        Ok(self.report_live(update))
    }

    pub(in crate::controller::dispatch) fn release_lane(
        &mut self,
        lane: Id,
        at: Option<Boundary>,
    ) -> Result<Outcome> {
        let update = self
            .playback
            .session
            .gate(&mut self.playback.doc, lane, None, at)?;
        Ok(self.report_live(update))
    }

    pub(in crate::controller::dispatch) fn release_all(
        &mut self,
        at: Option<Boundary>,
    ) -> Result<Outcome> {
        let update = self
            .playback
            .session
            .release_all(&mut self.playback.doc, at)?;
        Ok(self.report_live(update))
    }

    pub(in crate::controller::dispatch) fn toggle_lane(
        &mut self,
        lane: Id,
        at: Option<Boundary>,
    ) -> Result<Outcome> {
        let update = self
            .playback
            .session
            .toggle_lane(&mut self.playback.doc, lane, at)?;
        Ok(self.report_live(update))
    }

    pub(in crate::controller::dispatch) fn cancel_pending(&mut self, all: bool) -> Result<Outcome> {
        let Some(labels) = self
            .playback
            .session
            .cancel_pending(&mut self.playback.doc, all)?
        else {
            self.set_status(if self.live().pending().is_empty() {
                "Nothing pending"
            } else {
                "Pending song edits stay · use Undo to remove them"
            });
            return Ok(Outcome::default());
        };
        self.set_status(format!("Cancelled {}", summarize_change_labels(&labels)));
        Ok(Outcome {
            changed: true,
            ..Outcome::default()
        })
    }

    pub fn staging(&self) -> Option<&[StagedChange]> {
        self.playback.session.staging()
    }

    pub(in crate::controller::dispatch) fn start_staging(&mut self) -> Result<Outcome> {
        self.playback.session.start_staging()?;
        Ok(self.show_staging())
    }

    fn show_staging(&mut self) -> Outcome {
        self.set_status(
            "Staging · launches, releases, mutes, solos and section changes will land together",
        );
        Outcome::default()
    }

    /// Studio and the palette review a populated stage before firing.
    pub(in crate::controller::dispatch) fn toggle_stage_key(&mut self) -> Result<Outcome> {
        match self.playback.session.review_staging()? {
            Review::Started => return Ok(self.show_staging()),
            Review::Exited => self.set_status("Exited staging"),
            Review::Pending => self.open_leader_radial(crate::RadialLeader::Stage),
        }
        Ok(Outcome::default())
    }

    pub(in crate::controller::dispatch) fn fire_from_jam(&mut self) -> Result<Outcome> {
        let cursor = self.arrange_ui().step;
        let update = self
            .playback
            .session
            .fire_from_jam(&mut self.playback.doc, cursor)?;
        Ok(update
            .map(|update| self.report_live(update))
            .unwrap_or_default())
    }

    /// Trigger a section jump for a number-row key slot (`0..10`) in the active bank.
    /// Never leaks Bank 1 sections onto empty slots of a partially populated Bank 2+.
    pub(in crate::controller::dispatch) fn trigger_bank_section_key(
        &mut self,
        slot: usize,
    ) -> Result<Outcome> {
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
    pub(in crate::controller::dispatch) fn trigger_section_jump(
        &mut self,
        index: usize,
    ) -> Result<Outcome> {
        let id = self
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
    pub(in crate::controller::dispatch) fn trigger_section_jump_by_id(
        &mut self,
        id: Id,
        key_hint: Option<char>,
    ) -> Result<Outcome> {
        self.jump_to_section_id(id, key_hint, None)
    }

    pub(in crate::controller::dispatch) fn finish_staging(
        &mut self,
        choice: StageChoice,
    ) -> Result<Outcome> {
        let cursor = self.arrange_ui().step;
        let update =
            self.playback
                .session
                .finish_staging(&mut self.playback.doc, choice, cursor)?;
        self.close_stage_review();
        Ok(self.report_live(update))
    }

    pub(in crate::controller::dispatch) fn add_launchable(
        &mut self,
        lane: Id,
        entry: Launchable,
    ) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let node_name = self
            .node(entry.node)
            .context("Node missing")?
            .display_name();
        let out = self.commit(
            vec![Edit::AddLaunchable { lane, entry }],
            format!("Added {node_name} to {lane_name} launch slots"),
        )?;
        self.select_lane(Some(lane));
        Ok(out)
    }

    pub(in crate::controller::dispatch) fn drop_launchable(
        &mut self,
        lane: Id,
        node: Id,
    ) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let node_name = self
            .node(node)
            .map_or_else(|| format!("#{node}"), |n| n.display_name());
        self.commit(
            vec![Edit::DropLaunchable { lane, node }],
            format!("Dropped {node_name} from {lane_name}"),
        )
    }

    pub fn record_export_summary(&mut self, summary: crate::ExportSummary) {
        let message = self.playback.session.record_export(summary);
        self.set_status(message);
    }

    pub(crate) fn select_take_bar(&mut self, bar: usize, extend: bool) {
        let total = self.take_bar_count();
        self.playback.session.select_take_bar(bar, extend, total);
    }

    pub(crate) fn select_take_range(&mut self, start: usize, end: usize) {
        let total = self.take_bar_count();
        if let Some((first, last)) = self.playback.session.select_take_range(start, end, total) {
            let count = last - first + 1;
            self.set_status(format!(
                "Selected {count} take bar{} ({}–{})",
                if count == 1 { "" } else { "s" },
                first + 1,
                last + 1
            ));
        }
    }

    pub(crate) fn select_whole_take(&mut self) {
        let total = self.take_bar_count();
        if let Some(last) = total.checked_sub(1) {
            self.playback.session.select_take_range(0, last, total);
            self.set_status(format!("Selected all {total} take bars"));
        }
    }

    pub(crate) fn move_take_cursor(&mut self, bar: usize) {
        let last = self.take_bar_count().saturating_sub(1);
        self.playback.session.move_take_cursor(bar.min(last));
    }

    pub(crate) fn scroll_take(&mut self, delta: isize) {
        let Some(last) = self.take_bar_count().checked_sub(1) else {
            return;
        };
        let take = self.takes();
        let current = take.bar_scroll_offset.unwrap_or(take.cursor_bar);
        self.playback
            .session
            .set_take_scroll(Some(current.saturating_add_signed(delta).min(last)));
    }

    pub(crate) fn take_clear_marks(&mut self) {
        self.playback.session.clear_take_marks();
        self.set_status("Cleared take range marks");
    }

    pub(crate) fn keep_take_selection(&mut self) -> Result<Outcome> {
        let take = self.takes();
        let start = take.mark_start.unwrap_or(take.cursor_bar);
        let end = take.mark_end.unwrap_or(take.cursor_bar);
        let out = self.keep_take_range(start.min(end) + 1, start.max(end) + 1)?;
        self.playback.session.finish_take_selection();
        Ok(out)
    }

    /// Arm or disarm live take recording.
    /// Arming while playing opens a fresh `TakeJournal` from the current step immediately;
    /// disarming while playing seals any active take cleanly.
    pub(in crate::controller::dispatch) fn set_take_armed(
        &mut self,
        armed: bool,
    ) -> Result<Outcome> {
        let recording = self.takes().is_recording();
        self.playback.session.arm_take(armed, self.io.as_ref())?;
        let message = if armed {
            if self.takes().is_recording() {
                "Take recording started · disarm to finish"
            } else {
                "Take armed · start playback to record"
            }
        } else if recording {
            self.takes()
                .cleanup_warning()
                .unwrap_or("Take disarmed & sealed · open Take to review")
        } else {
            "Take disarmed"
        };
        self.set_status(message.to_owned());
        Ok(Outcome::default())
    }

    /// All accepted exits must either have sealed the take or resolved a previous write failure.
    pub(crate) fn finish_take_for_exit(&mut self) -> Result<()> {
        self.recording().require_released()?;
        self.finish_active_take()?;
        self.takes().require_saved_recovery()
    }

    /// Open a take journal when playback starts and take recording is armed.
    pub(crate) fn ensure_take_open(&mut self) -> Result<()> {
        let landed = self.playback.session.open_take(self.io.as_ref())?;
        self.describe_landed(landed);
        Ok(())
    }

    /// Pure Rust snapshot of live performance, pending changes, audition, and take recording state.
    pub fn live_state(&self) -> LiveStateSnapshot {
        let live = &self.live();
        LiveStateSnapshot {
            playing: self.live().playing,
            step: self.transport().step,
            next_step: self.live().next_step,
            sequence: live.sequence,
            active: live.active().to_vec(),
            live_values: live.live_values().to_vec(),
            pending: live
                .pending()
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
            take_armed: self.takes().armed,
            take: self
                .take_recording()
                .map(|(start_step, changes)| LiveTakeSummary {
                    path: self.active_take_path().map(PathBuf::from),
                    start_step,
                    changes,
                }),
        }
    }

    /// A short, specific label for a single edit.
    pub(crate) fn describe_edit(&self, edit: &Edit) -> String {
        let node = |id: Id| {
            self.project()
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
                self.project()
                    .section(*id)
                    .map_or_else(|| format!("#{id}"), |s| s.name.clone())
            ),
            Edit::PutInstance { instance } => format!(
                "Placed {} at bar {}",
                self.project()
                    .section(instance.section)
                    .map_or("section", |section| section.name.as_str()),
                self.project()
                    .bar_map()
                    .bar_at_step(u64::from(instance.start_step))
                    .bar
                    + 1
            ),
            Edit::RemoveInstance { id } => {
                let label = self
                    .project()
                    .instances
                    .iter()
                    .find(|inst| inst.id == *id)
                    .and_then(|inst| {
                        self.project().section(inst.section).map(|sec| {
                            let bar = self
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
                self.project()
                    .modulations
                    .iter()
                    .find(|m| m.id == *id)
                    .map_or_else(|| format!("#{id}"), |m| m.name.clone())
            ),
            Edit::RemoveDuck { id } => format!(
                "Deleted duck {}",
                self.project()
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
        self.playback
            .session
            .launch_label(self.project(), lane, node)
    }

    /// True while the active take journal has hit its bounded on-disk size cap (`MAX_TAKE_BYTES`).
    pub fn take_capped(&self) -> bool {
        self.takes().is_capped()
    }

    pub fn take_recording(&self) -> Option<(u64, usize)> {
        self.takes().recording()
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
    use cadence_core::live::Change;
    use cadence_core::material::{NodeType, Project, ValueUnit};
    use cadence_core::params::{ConductorSlotParam, ParamRef, VoiceSlotParam};
    use cadence_core::runtime::AudioSnapshot;

    impl App {
        /// A producer can advance the clock before the next poll lands pending events.
        pub(crate) fn set_unpolled_transport(&mut self, step: u64, next: u64, playing: bool) {
            self.playback.session.set_clock(step, next, playing);
        }

        pub(crate) fn install_test_journal(&mut self, journal: cadence_core::take::TakeJournal) {
            self.playback.session.install_test_journal(journal);
        }
    }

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
        let lanes = &app.playback.session.audio_score().mod_lanes;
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
    fn manual_macro_ride_displays_the_written_value_it_will_restore() {
        let mut app = App::new_in_memory(Project::demo(), "macro.json".into()).unwrap();
        let target = ParamRef::Macro { index: 0 };
        app.apply(Action::SetMacro {
            index: 0,
            value: 0.46,
        })
        .unwrap();
        app.open_deck(DeckKind::Macros).unwrap();
        let revision = app.revision();
        app.apply(Action::LiveValue {
            target,
            value: Some(0.37),
        })
        .unwrap();
        app.apply_pointer_op(crate::pointer::DragOp::SetMacroValue {
            index: 0,
            value: 0.62,
        })
        .unwrap();
        assert_eq!(
            macro_slot(&app, 0).driver_label.as_deref(),
            Some("Base 46%")
        );
        assert!(
            app.status().contains("62% over Base 46%"),
            "{}",
            app.status()
        );
        app.press_keys(["0"]).unwrap();
        assert!(app.status().contains("Base 46%"), "{}", app.status());
        assert_eq!(app.live().live_value(target), None);
        assert_eq!(app.revision(), revision);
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
        assert_eq!(app.live().live_value(target), Some(0.3));
        assert!(app.status().contains("live at 30%"), "{}", app.status());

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
        app.apply_pointer_op(crate::pointer::DragOp::SetMacroValue {
            index: 0,
            value: 0.31,
        })
        .unwrap();
        assert!((app.live().live_value(target).unwrap() - 0.31).abs() < 1e-6);
        app.press_keys(["0"]).unwrap();
        assert_eq!(app.live().live_value(target), None);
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
        assert!((app.live().live_value(target).unwrap() - expected).abs() < 1e-6);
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
        assert_eq!(app.live().live_value(macro_target), Some(0.4));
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
        assert_eq!(app.live().live_value(macro_target), None);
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
        assert_eq!(app.live().live_value(macro_target), None);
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
        assert_eq!(app.live().live_values().len(), 2);

        app.apply(Action::KeepAllLiveValues { flatten: false })
            .unwrap();
        assert!(app.live().live_values().is_empty());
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
        let ridden = app.live().live_value(target).expect("a live value");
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
        assert_eq!(app.live().live_value(target), None);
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
        app.apply(crate::Action::Advance { steps: 8 }).unwrap();
        app.apply(Action::LiveValue {
            target,
            value: Some(0.25),
        })
        .unwrap();
        app.apply(crate::Action::Advance { steps: 8 }).unwrap();
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        let take = app.current_take().expect("a take is recording");
        let ridden: Vec<_> = take
            .events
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
        app.apply(crate::Action::Advance { steps: 18 }).unwrap();

        // Queue a future 2-bar launch on lane0 (remains pending at step 32).
        app.apply(Action::Launch {
            lane: lane0,
            entry: Launchable::new(node0),
            at: Some(Boundary::Bars { count: 2 }),
        })
        .unwrap();
        assert!(app.status().contains("lands at"), "{}", app.status());
        assert_eq!(app.live().pending().len(), 1);

        // Trigger a Bar launch on lane1: late tolerance snaps it to step 16 (< next_step = 18),
        // so `land_due()` lands it immediately while lane0 stays pending at step 32.
        app.apply(Action::Launch {
            lane: lane1,
            entry: Launchable::new(node1),
            at: Some(Boundary::Bar),
        })
        .unwrap();
        assert!(
            !app.status().contains("lands at"),
            "immediate landing must not report earlier unrelated pending item: {}",
            app.status()
        );
        assert_eq!(app.live().pending().len(), 1);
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
        app.apply(crate::Action::Advance { steps: 34 * 16 - 4 })
            .unwrap();
        app.apply(Action::SetLoopRegion {
            start_step: 136 * 16,
            length_steps: 8 * 16,
        })
        .unwrap();
        assert!(
            app.status().contains("lands at 137.1.1"),
            "pending loop should report song position 137.1.1, got: {}",
            app.status()
        );
        app.apply(crate::Action::Advance { steps: 5 }).unwrap();
        assert!(
            app.status().contains("Landed at 137.1.1 · Looping bars 137–144"),
            "landed loop must report song bar 137.1.1 (not raw elapsed transport bar 035.1.1), got: {}",
            app.status()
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
            app.status().contains("lands at 138.1.1"),
            "pending launch inside loop should report 138.1.1, got: {}",
            app.status()
        );
        app.apply(crate::Action::Advance { steps: 16 }).unwrap();
        assert!(
            app.status().contains("Landed at 138.1.1"),
            "landed launch inside loop must report song position 138.1.1, got: {}",
            app.status()
        );

        // Late-tolerance snap right after cueing mid-bar to bar 137 clamps to segment start
        // rather than falling back to the end of the song.
        app.apply(Action::Stop).unwrap();
        app.apply(Action::Stop).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.apply(crate::Action::Advance { steps: 1 }).unwrap();
        app.apply(Action::CueSong {
            step: 136 * 16,
            play: true,
        })
        .unwrap();
        assert_eq!(app.live().heard_segment().from, 1);
        assert_eq!(app.transport_step_position_label(0), "137.1.1");
        app.describe_landed(vec![Landed {
            at: 0,
            change: Change::ReleaseAll,
            label: "release all".into(),
        }]);
        assert_eq!(app.status(), "Landed at 137.1.1 · release all");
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

        app.describe_landed(make_batch(3));
        assert_eq!(
            app.status(),
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · Edit step 3"
        );

        app.describe_landed(make_batch(4));
        assert_eq!(
            app.status(),
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · +2 more"
        );

        app.describe_landed(make_batch(16));
        assert_eq!(
            app.status(),
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · +14 more"
        );
        assert!(
            app.status().len() < 80,
            "summarized landed status must stay compact, got {} chars: {}",
            app.status().len(),
            app.status()
        );
    }
}
