//! Standalone Conductor Orbit Lens view model — polyrhythmic concentric phase-ring
//! projection for an active or pinned Section (or Song span), directly integrated with
//! Score & Material Rack selection, hover cross-highlighting, and live playheads.
use crate::layout::{MaterialOccurrence, ScoreInlineFocus};
use crate::pointer::HoveredEntity;
use crate::App;
use cadence_core::material::{BlockKind, Id, InstanceAt, Lane, Node, Placement, Project};
use cadence_core::params::ParamRef;
use cadence_core::runtime::AudioSnapshot;

/// One evaluated note onset + gate arc projected onto a concentric [`ConductorOrbitRing`].
#[derive(Clone, Debug, PartialEq)]
pub struct OrbitNoteDot {
    /// Normalized angular position `[0.0, 1.0)` around the ring (`0.0` = `12 o'clock`, clockwise).
    pub angle_norm: f32,
    /// Normalized gate arc span `[0.0, 1.0]` around the ring.
    pub gate_norm: f32,
    pub midi: u8,
    /// Normalized pitch `[0.0, 1.0]` within this ring's pitch span for subtle radial contouring.
    pub pitch_norm: f32,
    pub velocity: f32,
    pub local_exception: bool,
}

/// One concentric loop ring inside the polyrhythmic [`ConductorOrbitView`] Lens.
#[derive(Clone, Debug, PartialEq)]
pub struct ConductorOrbitRing {
    pub lane_id: Id,
    pub placement_id: Id,
    pub visit: Option<Id>,
    /// First audible step of this placement inside the projected window.
    pub start_step: u32,
    pub color_index: usize,
    pub lane_name: String,
    pub node_name: String,
    pub rack_name: String,
    pub cycle_steps: u32,
    pub cycle_badge: String,
    pub phase_label: &'static str,
    pub offset_steps: i32,
    /// Normalized angular phase handle `[0.0, 1.0)` for `offset_steps` (`0.0` = `12 o'clock`).
    pub phase_angle_norm: f32,
    pub is_hero: bool,
    pub is_hovered: bool,
    pub muted: bool,
    pub notes: Vec<OrbitNoteDot>,
    pub playhead_angle_norm: Option<f32>,
}

impl ConductorOrbitRing {
    pub fn occurrence(&self) -> MaterialOccurrence {
        MaterialOccurrence {
            visit: self.visit,
            lane: self.lane_id,
            placement: self.placement_id,
            song_step: self.start_step,
        }
    }
}

/// Polyrhythmic concentric phase-ring visualizer rendered inside the standalone `Orbit` Lens.
#[derive(Clone, Debug, PartialEq)]
pub struct ConductorOrbitView {
    pub title: String,
    pub header: String,
    pub section_name: Option<String>,
    pub section_instance_id: Option<Id>,
    pub span_steps: u32,
    pub steps_per_bar: u8,
    pub steps_per_beat: u8,
    pub master_playhead_norm: Option<f32>,
    pub rings: Vec<ConductorOrbitRing>,
    pub focused: bool,
}

#[derive(Clone, Copy)]
struct OrbitPreviewNote {
    step: f32,
    gate: f32,
    midi: u8,
    velocity: f32,
    local_exception: bool,
}

#[derive(Clone, Copy)]
struct OrbitPreviewWindow {
    owner: Option<InstanceAt>,
    audible_from: u32,
    start: u32,
    steps: u32,
}

/// Evaluate a placement cycle window using `Project::placement_notes_at` as the single
/// authoritative compiler SPOT for chain evaluation, local step exceptions, harmony, and feel.
fn evaluate_orbit_window(
    project: &Project,
    lane: &Lane,
    placement: &Placement,
    window: OrbitPreviewWindow,
    sheets: &cadence_core::material::Sheets<'_>,
    live_values: &[(ParamRef, f32)],
    out: &mut Vec<OrbitPreviewNote>,
) {
    let mut sounding = Vec::with_capacity(8);
    for rel in 0..window.steps {
        let song_step = window.start + rel;
        if !sheets
            .at(lane.id, u64::from(song_step))
            .is_some_and(|p| p.id() == placement.id)
        {
            continue;
        }
        sounding.clear();
        if project
            .placement_notes_at(
                lane,
                placement,
                window.owner,
                window.audible_from,
                song_step,
                live_values,
                &mut sounding,
            )
            .is_ok()
        {
            for note in &sounding {
                out.push(OrbitPreviewNote {
                    step: rel as f32 + note.offset.clamp(0.0, 0.9999),
                    gate: note.gate,
                    midi: note.midi,
                    velocity: note.velocity,
                    local_exception: note.local_exception,
                });
            }
        }
    }
}

impl App {
    /// Resolve the active section instance ID for a Following `Orbit` Lens.
    pub(crate) fn active_orbit_instance_id(&self) -> Option<Id> {
        let placed = self.form();
        let cur_step = self.workspace.arrange().step;
        if let ScoreInlineFocus::Section(sec_id) = self.workspace.score_state().inline_focus {
            if let Some(p) = placed
                .iter()
                .find(|p| {
                    p.section == sec_id
                        && cur_step >= p.start_step
                        && cur_step < p.start_step.saturating_add(p.length_steps)
                })
                .or_else(|| placed.iter().find(|p| p.section == sec_id))
            {
                return Some(p.instance);
            }
        }
        if let Some(pid) = self.selected_placement() {
            if let Some(block) = self.block(pid) {
                return self.placed_section_of(block.home).map(|p| p.instance);
            }
        }
        placed
            .iter()
            .find(|p| {
                cur_step >= p.start_step && cur_step < p.start_step.saturating_add(p.length_steps)
            })
            .or_else(|| placed.first())
            .map(|p| p.instance)
    }

    pub(crate) fn build_orbit_view(
        &self,
        target_instance: Option<Id>,
        focused: bool,
        snapshot: &AudioSnapshot,
    ) -> ConductorOrbitView {
        const MAX_ORBIT_RINGS: usize = 6;
        const MAX_ORBIT_CYCLE_STEPS: u32 = 256;

        let project = self.project();
        let resolved_inst = target_instance.or_else(|| self.active_orbit_instance_id());
        let placed = resolved_inst.and_then(|id| self.resolve_placed_section_for_id(id));

        let hero_block = self.selected_placement().and_then(|pid| self.block(pid));
        let (window_start, span_steps, section_name, section_instance_id) = match &placed {
            Some(sec) => (
                sec.start_step,
                sec.length_steps.max(1),
                Some(sec.name.clone()),
                Some(sec.instance),
            ),
            None => match &hero_block {
                Some(block) => (
                    block.start_step().max(0) as u32,
                    block.length_steps().max(1),
                    None,
                    None,
                ),
                None => (
                    0,
                    (project.arrangement_steps().max(16) as u32).min(MAX_ORBIT_CYCLE_STEPS),
                    None,
                    None,
                ),
            },
        };

        let window_end = window_start.saturating_add(span_steps);
        let meter = project.time_signature_at(u64::from(window_start));
        let spb = meter.steps_per_bar().max(1) as u32;
        let spbt = meter.steps_per_beat().max(1) as u8;
        let sheets = project.sheets();
        let live_values = self.session.performance().live_values();

        let smooth_pos = snapshot
            .playing
            .then(|| self.song_position_smooth(snapshot))
            .flatten();
        let master_playhead_norm = smooth_pos.and_then(|pos| {
            (pos >= f64::from(window_start) && pos < f64::from(window_end)).then(|| {
                ((pos - f64::from(window_start)) / f64::from(span_steps.max(1))).rem_euclid(1.0)
                    as f32
            })
        });

        let hovered = self.workspace.view().hovered.and_then(|hover| hover.entity);

        // Count every represented lane, but only sample the visible rings.
        // A selected part takes priority within its lane and across the window.
        let mut candidates = Vec::new();
        for lane in &project.lanes {
            let candidate = sheets
                .lane(lane.id)
                .iter()
                .take_while(|played| played.from < window_end)
                .filter(|played| played.until > window_start && played.as_play().is_some())
                .min_by_key(|played| Some(played.id()) != self.selected_placement());
            if let Some(played) = candidate {
                let selected = Some(played.id()) == self.selected_placement();
                candidates.push((played, selected));
            }
        }
        let lane_count = candidates.len();
        candidates.sort_by_key(|(_, selected)| !*selected);
        let candidate_blocks: Vec<_> = candidates
            .into_iter()
            .take(MAX_ORBIT_RINGS)
            .filter_map(|(played, selected)| {
                let block = project.block(played.id(), played.instance.map(|v| v.id))?;
                let first_step = played.from.max(window_start);
                Some((block, selected, first_step))
            })
            .collect();
        let mut rings = Vec::with_capacity(candidate_blocks.len());
        for (block, is_hero, first_step) in candidate_blocks {
            let BlockKind::Play {
                placement,
                phase,
                offset_steps,
            } = &block.kind
            else {
                continue;
            };
            let Some(lane) = project.lane(block.lane) else {
                continue;
            };
            let audible_from = block.start_step().max(0) as u32;
            let eval_start = audible_from.max(window_start);
            let ctx = project.placement_context(
                placement,
                block.home.instance(),
                u64::from(eval_start),
                live_values,
            );
            let period = project
                .node_period_in(placement.node, ctx.override_scope)
                .ok()
                .unwrap_or(u64::from(placement.length_steps.max(1)))
                .max(1);
            let cycle_steps = (period.min(u64::from(span_steps.max(placement.length_steps).max(1)))
                as u32)
                .clamp(1, MAX_ORBIT_CYCLE_STEPS);
            let cycle_badge = if cycle_steps.is_multiple_of(spb) {
                format!("{}b", cycle_steps / spb)
            } else {
                format!("{cycle_steps}st")
            };

            let mut raw_notes = Vec::new();
            evaluate_orbit_window(
                project,
                lane,
                placement,
                OrbitPreviewWindow {
                    owner: block.home.instance(),
                    audible_from,
                    start: eval_start,
                    steps: cycle_steps.min(window_end.saturating_sub(eval_start)),
                },
                &sheets,
                live_values,
                &mut raw_notes,
            );
            let min_midi = raw_notes.iter().map(|n| n.midi).min().unwrap_or(60);
            let max_midi = raw_notes.iter().map(|n| n.midi).max().unwrap_or(min_midi);
            let midi_span = f32::from(max_midi.saturating_sub(min_midi).max(1));
            let cycle_f = cycle_steps as f32;
            let cycle_f64 = f64::from(cycle_steps);
            let eval_offset_from_window = f64::from(eval_start) - f64::from(window_start);
            let notes: Vec<OrbitNoteDot> = raw_notes
                .into_iter()
                .map(|n| OrbitNoteDot {
                    angle_norm: ((eval_offset_from_window + f64::from(n.step)) / cycle_f64)
                        .rem_euclid(1.0) as f32,
                    gate_norm: (n.gate / cycle_f).clamp(1.0 / (cycle_f * 4.0), 0.98),
                    midi: n.midi,
                    pitch_norm: if max_midi == min_midi {
                        0.5
                    } else {
                        (f32::from(n.midi - min_midi) / midi_span).clamp(0.0, 1.0)
                    },
                    velocity: n.velocity.clamp(0.05, 1.0),
                    local_exception: n.local_exception,
                })
                .collect();

            let playhead_angle_norm = smooth_pos
                .filter(|_| master_playhead_norm.is_some())
                .and_then(|pos| {
                    if !self.flags().lane_enabled(lane.id) {
                        return None;
                    }
                    let active_here = sheets
                        .at(lane.id, pos.floor() as u64)
                        .is_some_and(|p| p.id() == placement.id);
                    active_here.then(|| {
                        ((pos - f64::from(window_start)) / cycle_f64).rem_euclid(1.0) as f32
                    })
                });

            let phase_angle_norm = (*offset_steps as f32 / cycle_f).rem_euclid(1.0);
            let node_name = self
                .node(
                    project
                        .resolve_node_override(ctx.override_scope, placement.node)
                        .0,
                )
                .map_or_else(|| "?".into(), Node::display_name);
            let rack_name = self
                .rack(lane.rack)
                .map_or_else(|| "?".into(), |r| r.name.clone());
            let color_index = project
                .lanes
                .iter()
                .position(|l| l.id == lane.id)
                .unwrap_or(0);

            let visit = block
                .home
                .instance()
                .map(|owner| owner.id)
                .or(section_instance_id);
            let is_hovered = match hovered {
                Some(HoveredEntity::OrbitPlacement(at)) => {
                    at.placement == placement.id && at.visit == visit && at.song_step == first_step
                }
                Some(HoveredEntity::ArrangePlacement { placement_id, .. }) => {
                    placement_id == placement.id
                }
                _ => false,
            };
            rings.push(ConductorOrbitRing {
                lane_id: lane.id,
                placement_id: placement.id,
                visit,
                start_step: first_step,
                color_index,
                lane_name: lane.name.clone(),
                node_name,
                rack_name,
                cycle_steps,
                cycle_badge,
                phase_label: phase.label(),
                offset_steps: *offset_steps,
                phase_angle_norm,
                is_hero,
                is_hovered,
                muted: !self.flags().lane_enabled(lane.id),
                notes,
                playhead_angle_norm,
            });
        }

        rings.sort_by_key(|r| r.color_index);

        let bars = span_steps / spb;
        let span_lbl = if span_steps.is_multiple_of(spb) && bars > 0 {
            format!("{bars} bar{}", if bars == 1 { "" } else { "s" })
        } else {
            format!("{span_steps} steps")
        };
        let title = match &section_name {
            Some(sec) => format!("ORBIT · {sec}"),
            None => "ORBIT".to_string(),
        };
        let scope = section_instance_id
            .and_then(|id| self.visit_label(id))
            .map_or_else(|| span_lbl.clone(), |label| format!("{label} · {span_lbl}"));
        let header = if lane_count > rings.len() {
            format!("{scope} · {} of {lane_count} lanes", rings.len())
        } else {
            format!(
                "{scope} · {} ring{}",
                rings.len(),
                if rings.len() == 1 { "" } else { "s" }
            )
        };

        ConductorOrbitView {
            title,
            header,
            section_name,
            section_instance_id,
            span_steps,
            steps_per_bar: spb.min(u32::from(u8::MAX)) as u8,
            steps_per_beat: spbt,
            master_playhead_norm,
            rings,
            focused,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{DeckKind, ScoreInlineFocus};
    use crate::view::DeckView;
    use cadence_core::material::Project;
    use cadence_core::runtime::AudioSnapshot;
    use std::path::PathBuf;

    #[test]
    fn activating_section_opens_standalone_orbit_lens_and_cross_highlights_selected_ring() {
        let mut app =
            App::new_in_memory(Project::demo(), PathBuf::from("orbit_lens.json")).unwrap();
        let inst = app.project().instances[0].clone();
        app.open_section_detail(inst.id, true);

        assert_eq!(app.focused_deck_kind(), Some(DeckKind::Orbit));
        assert_eq!(
            app.workspace.score_state().inline_focus,
            ScoreInlineFocus::Section(inst.section)
        );

        let frame = app.frame_view(&AudioSnapshot::default(), "");
        let orbit = frame
            .decks
            .iter()
            .find_map(|slot| match &slot.view {
                DeckView::Orbit(v) => Some(v),
                _ => None,
            })
            .expect("standalone Orbit Lens visible after section activation");
        assert_eq!(orbit.section_instance_id, Some(inst.id));
        assert!(
            !orbit.rings.is_empty(),
            "demo section must project polyrhythmic placement rings"
        );

        // Selecting a placement ring highlights it as hero and updates Score + Material Rack context.
        let ring = &orbit.rings[0];
        let pid = ring.placement_id;
        app.apply_pointer_op(crate::pointer::ScoreOp::SelectOrbitPlacement {
            lane_id: ring.lane_id,
            placement_id: pid,
            start_step: ring.start_step,
            open: false,
        })
        .unwrap();
        assert_eq!(app.selected_placement(), Some(pid));

        let frame2 = app.frame_view(&AudioSnapshot::default(), "");
        let orbit2 = frame2
            .decks
            .iter()
            .find_map(|slot| match &slot.view {
                DeckView::Orbit(v) => Some(v),
                _ => None,
            })
            .expect("Orbit Lens remains visible");
        assert!(
            orbit2
                .rings
                .iter()
                .any(|r| r.placement_id == pid && r.is_hero),
            "selected placement ring must highlight as hero in Orbit Lens"
        );
    }
}
