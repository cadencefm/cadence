//! Semantic Arrange deck view (Placements, Evaluated Overview, Evaluated Lane Roll).
use crate::{
    kind_label, ActiveOverlay, ArrangeView, EventInspectionView, EventSourceView, NodeValue,
};
use cadence_core::arrangement_view::{MAX_VISIBLE_NOTES, MAX_VISIBLE_STEPS};
use cadence_core::material::{
    ConductorSlots, ContextMode, Id, Node, NodeType, PhaseMode, PlayedKind, Project, Section,
    SectionInstance, Sheet, ValueUnit, VoiceSlots,
};
use cadence_core::mixer::RackRef;
use cadence_core::music::{key_prefers_flats, note_name_in_key};
use cadence_core::params::ParamRef;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrangeBarView {
    /// 1-based bar number.
    pub bar_number: usize,
    /// Absolute song step where this bar starts.
    pub start_step: u32,
    /// Duration of this bar in 16th-note steps (e.g. `16` for 4/4, `14` for 7/8, `12` for 6/8).
    pub length_steps: u32,
    /// Steps per beat subdivision for gridlines (`4` for /4, `6` for compound 6/8–12/8, `2` for 5/8 & 7/8).
    pub steps_per_beat: u8,
    /// Non-`None` when this bar introduces a new meter (or bar 1 in non-4/4 or mixed-meter songs).
    pub meter_change: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ArrangeDeckView {
    pub vertical_zoom: f32,
    pub lane_scroll: Option<usize>,
    pub mode: ArrangeView,
    pub zoom: f32,
    pub song_bars: usize,
    pub page_start_step: usize,
    pub page_steps: usize,
    pub default_steps_per_bar: u8,
    pub default_steps_per_beat: u8,
    pub bars: Vec<ArrangeBarView>,
    pub cursor_step: u32,
    pub selected_lane: Option<Id>,
    pub playhead_step: Option<f64>,
    /// Authoritative song playhead `(bar_1based, beat_1based, step_in_beat_1based)` resolved from
    /// `project.bar_map()` independently of the currently paged `bars` viewport.
    pub playhead_clock: Option<(usize, u32, u32)>,
    pub solo_audition: bool,
    pub playing: bool,
    pub focused: bool,
    pub jam_active: bool,
    pub show_lane_meters: bool,
    pub playing_loop: Option<(u32, u32)>,
    pub loop_region: Option<(u32, u32)>,
    pub staging_active: bool,
    pub staged_boundary_step: Option<u64>,
    pub sections: Vec<SectionBand>,
    /// Ordered unique section definitions for the collapsible `§ FORM` rail above the bar ruler.
    pub form_cards: Vec<FormSectionCardView>,
    /// Return/repeat arcs `(from_card_idx, to_card_idx)` where an earlier section returns later in form.
    pub form_return_arcs: Vec<(usize, usize)>,
    pub pending_edit_bars: Vec<u64>,
    pub lanes: Vec<ArrangeLaneRow>,
    pub selected_box: Option<((usize, usize), (u32, u32))>,
    /// Group drag origins, one per authored block in this tile's selected visits.
    pub selected_placements: Vec<(Id, usize, u32)>,
    pub evaluated: Option<ArrangeEvaluatedView>,
    /// True when the active/hovered Material stage is a Transform/Variation that Score can compare.
    pub compare_available: bool,
    /// True when `Compare` transform input-vs-output overlay is actively enabled on Score.
    pub compare_active: bool,
    /// Human-readable transform comparison label (e.g. `"Compare: Chord Cell → Sparkle Arp"`).
    pub compare_label: Option<String>,
    /// Active input-vs-output comparison overlay rendered directly over the selected placement span.
    pub compare_overlay: Option<Box<ScoreCompareOverlay>>,
    /// Inline contextual bar (`Placement` | `Section` | `Lane`) anchored along Score's bottom edge.
    pub inline_bar: Option<Box<ScoreInlineBarView>>,
}

impl ArrangeDeckView {
    pub fn drag_group(&self, placement: Id, start: u32) -> Option<&[(Id, usize, u32)]> {
        let items = &self.selected_placements;
        let group = items.len() > 1
            && items
                .binary_search_by_key(&placement, |item| item.0)
                .is_ok();
        (group
            && self
                .lanes
                .iter()
                .flat_map(|l| &l.placements)
                .any(|block| block.id == placement && block.start_step == start && block.selected))
        .then_some(items.as_slice())
    }
}

/// Transform input-vs-output comparison overlay rendered directly on the Score timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreCompareOverlay {
    pub lane_id: Id,
    pub placement_id: Id,
    pub start_step: u32,
    pub length_steps: u32,
    pub input_name: String,
    pub output_name: String,
    /// `(relative_step, normalized_0_1)` markers evaluated on the transform's upstream input.
    pub input_steps: Vec<(u32, f32)>,
    /// `(relative_step, normalized_0_1)` markers evaluated on the transform's output.
    pub output_steps: Vec<(u32, f32)>,
}

/// Active entity projected into Score's sleek bottom inline contextual bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScoreInlineBarKind {
    Placement {
        placement_id: Id,
        lane_id: Id,
        node_id: Id,
        node_name: String,
        start_step: u32,
        is_silence: bool,
        start_label: String,
        length_label: String,
        phase_label: &'static str,
        offset_label: String,
        scope_label: &'static str,
        can_make_own: bool,
        is_own_override: bool,
        has_exceptions: bool,
    },
    Section {
        section_id: Id,
        instance_id: Id,
        name: String,
        bars_label: String,
        tempo_label: String,
        meter_label: String,
        key_label: String,
        feel_label: String,
        pass_count: usize,
    },
    Lane {
        lane_id: Id,
        name: String,
        transpose_label: String,
        dynamics_label: String,
        feel_label: String,
        muted: bool,
        solo: bool,
    },
}

/// Inline contextual bar anchored along Score's bottom edge (`Placement` | `Section` | `Lane`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreInlineBarView {
    pub destination: Option<super::SoundDestination>,
    pub active_tab: crate::layout::ScoreInlineFocus,
    pub has_placement: bool,
    pub has_section: bool,
    pub has_lane: bool,
    pub kind: ScoreInlineBarKind,
}

/// Semantic category for a section band's conductor override badge pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionConductorBadgeKind {
    Conductor,
    Follows,
    Tempo,
    Feel,
    Values,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionConductorBadge {
    pub kind: SectionConductorBadgeKind,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct SectionBand {
    /// The section this band is an instance of.
    pub id: Id,
    /// The instance the band draws.
    pub instance: Id,
    pub name: String,
    /// Conductor overrides and pinned values for this band, such as
    /// `F4 Major · follows Chorus chords · 128 BPM · straight · 2 values`.
    pub context: Option<String>,
    /// Pre-classified conductor badges corresponding 1:1 with `context`.
    pub conductor_badges: Vec<SectionConductorBadge>,
    pub start_step: u32,
    pub length_steps: u32,
    pub key_char: Option<char>,
    pub active: bool,
    pub queued: bool,
    pub staged: bool,
    /// True for the instance the Arrange cursor is in: the one the section keys act on.
    pub under_cursor: bool,
    /// True for sibling instances of the same `Section` definition as the band under cursor.
    pub sibling_pass: bool,
}

/// Aggregated nonlinear section card shown in the collapsible Arrange `§ FORM` rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormSectionCardView {
    pub section_id: Id,
    pub first_instance_id: Id,
    pub name: String,
    pub bars_label: String,
    pub pass_count: usize,
    pub has_overrides: bool,
    pub conductor_summary: Option<String>,
    pub active: bool,
    pub under_cursor: bool,
}

#[derive(Clone, Debug)]
pub struct ArrangeLaneRow {
    pub id: Id,
    pub index: usize,
    pub name: String,
    /// Compact non-default VoiceSlots summary for this lane (e.g., `+12st · 80% · swing 18%`).
    pub voice_hint: Option<String>,
    pub key_char: Option<char>,
    /// True when this lane and the lane above it target the same Voice Rack.
    pub shares_rack_above: bool,
    /// True when this lane and the lane below it target the same Voice Rack.
    pub shares_rack_below: bool,
    /// When folded, the number of shared-Rack lanes collapsed into this row (`>= 2`).
    pub folded_count: Option<usize>,
    pub selected: bool,
    pub muted: bool,
    pub solo: bool,
    pub staged_mute: Option<bool>,
    pub staged_solo: Option<bool>,
    pub meter_peak: Option<[f32; 2]>,
    pub meter_norms: Option<super::StereoMeterNorms>,
    pub meter_hot: bool,
    pub meter_clipped: bool,
    pub placements: Vec<ArrangePlacementBlock>,
    pub override_info: Option<ArrangeOverrideRow>,
    pub pending: Vec<ArrangeMark>,
    pub staged: Vec<ArrangeMark>,
}

#[derive(Clone, Debug)]
pub struct ArrangePlacementBlock {
    pub id: Id,
    pub node_id: Id,
    pub node_name: String,
    /// The stretch that is heard. A placement of the song is drawn only where no section
    /// plays over it.
    pub start_step: u32,
    pub length_steps: u32,
    /// The section that plays this block, when it is a section's item or an override of
    /// one of its instances and not a placement of the song.
    pub section: Option<String>,
    /// True when the block is this instance's own override and not the section's item.
    pub own: bool,
    pub phase_restart: bool,
    pub has_exceptions: bool,
    /// True when this block represents an explicit `Item::Silence` masking lower sheets.
    pub is_silence: bool,
    /// True for the block the cursor is on: the whole placement, or the section's block
    /// in the instance under the cursor. It is what the placement keys act on.
    pub selected: bool,
    /// True for the same section block in the section's other instances, which change
    /// with the selected one.
    pub linked: bool,
    /// Absolute times where the active material actually contributes to this placement.
    pub material_ranges: Vec<std::ops::Range<u32>>,
    /// Compact normalized `0..=255` micro-density preview bins across the placement's period.
    pub density_bins: PlacementDensityBins,
}

#[derive(Clone, Debug)]
pub struct ArrangeOverrideRow {
    pub node_id: Id,
    pub node_name: String,
    pub from_step: u64,
    pub end_step: u64,
}

#[derive(Clone, Debug)]
pub struct ArrangeMark {
    pub step: u64,
    pub label: String,
    pub is_release: bool,
}

#[derive(Clone, Debug)]
pub struct ArrangeEvaluatedView {
    pub notes: Vec<ArrangeEvalNote>,
    pub pitch_range: (u8, u8),
    pub root_pc: u8,
    pub prefers_flats: bool,
    pub scale_pcs: [bool; 12],
    pub provenance: Option<EventInspectionView>,
}

#[derive(Clone, Debug)]
pub struct ArrangeEvalNote {
    pub step: u32,
    /// Fractional sub-step onset inside `step` (`0.0 <= offset < 1.0`).
    pub offset: f32,
    pub gate: f32,
    pub midi: u8,
    pub note_name: String,
    pub velocity: f32,
    pub lane_id: Id,
    pub lane_index: usize,
    pub local_exception: bool,
    /// True when this note is generated by an active live lane override rather than
    /// the underlying static arrangement placement.
    pub live_override: bool,
    pub selected: bool,
    pub rack_muted: bool,
}

impl crate::view::FrameProjection<'_> {
    pub fn is_arrangement_inspection(&self) -> bool {
        matches!(self.overlays.top(), Some(ActiveOverlay::ArrangementInspect))
    }

    pub fn arrangement_inspection(&self) -> Option<EventInspectionView> {
        if !self.is_arrangement_inspection() {
            return None;
        }
        let document = self.playback.document();
        let project = document.project();
        let inspection = self.workspace.inspected_event(document);
        let inspection = match inspection {
            Ok(value) => value,
            Err(error) => {
                return Some(EventInspectionView {
                    event: None,
                    event_note_name: None,
                    sources: Vec::new(),
                    selected: 0,
                    scroll_offset: None,
                    summary: Vec::new(),
                    error: Some(format!("{error:#}")),
                    hints: Vec::new(),
                })
            }
        };
        let note = &inspection.note;
        let lane = project.lane(note.lane)?;
        let node = project.node(note.node)?;
        let rack = project.rack(note.rack)?;
        // The placement that made the note, on whichever sheet it lies: the song's own, a
        // section's block or an instance's.
        let sheets = project.sheets();
        let heard = sheets
            .at(note.lane, u64::from(note.key.song_step))
            .filter(|played| played.id() == note.key.placement)?;
        let placement = heard.as_play()?;
        let sources: Vec<_> = inspection
            .sources
            .into_iter()
            .map(|source| {
                let src_node = project.node(source.node)?;
                let role = format!(
                    "{}{}{}",
                    source.role,
                    if source.displaced {
                        " · underlying / replaced locally"
                    } else {
                        ""
                    },
                    if source.reference_only {
                        " · shared reference"
                    } else {
                        ""
                    }
                );
                Some(EventSourceView {
                    node: source.node,
                    name: src_node.display_name(),
                    kind: kind_label(&src_node.body).into(),
                    step: source.step,
                    period: source.period,
                    role,
                    depth: source.depth,
                    value: match source.value {
                        NodeValue::Notes(events) if events.is_empty() => "rest".into(),
                        NodeValue::Notes(events) => {
                            let ev = &events[0];
                            format!(
                                "{} · {:.0}% · gate {:.2}{}{}",
                                match ev.pitch {
                                    cadence_core::music::Pitch::Degree { degree, .. } => {
                                        format!("degree {degree}")
                                    }
                                    cadence_core::music::Pitch::Midi(midi) => {
                                        format!("fixed {}", cadence_core::music::note_name(midi))
                                    }
                                },
                                ev.velocity.as_f32() * 100.0,
                                ev.gate.as_f32(),
                                if ev.chord().is_empty() {
                                    String::new()
                                } else {
                                    format!(" · +{} chord tones", ev.chord().len())
                                },
                                if events.len() > 1 {
                                    format!(" · +{} sub-events", events.len() - 1)
                                } else {
                                    String::new()
                                }
                            )
                        }
                        NodeValue::Rhythm(hit) => if hit { "hit" } else { "rest" }.into(),
                        NodeValue::Value(value) => format!("{value:.3}"),
                    },
                })
            })
            .collect::<Option<_>>()?;
        let voice_transpose =
            lane.voice.transpose.unwrap_or(0) + placement.voice.transpose.unwrap_or(0);
        let voice_dynamics =
            lane.voice.dynamics.unwrap_or(1.0) * placement.voice.dynamics.unwrap_or(1.0);
        let summary = vec![
            format!(
                "{} · MIDI {} · velocity {:.0}% · gate {:.2} steps · chord tone {}",
                cadence_core::music::note_name(note.midi),
                note.midi,
                note.velocity * 100.0,
                note.gate,
                note.key.tone + 1
            ),
            {
                let pos = project.bar_map().format_pos(u64::from(note.key.song_step));
                format!(
                    "Song {pos} · offset {} · lane {}",
                    note.key.song_step, lane.name
                )
            },
            {
                // The clock as written: a section's block names the section's clock.
                let (phase, offset_steps) = project
                    .block(placement.id, heard.instance.map(|at| at.id))
                    .map_or(
                        (placement.phase.label().to_string(), placement.offset_steps),
                        |block| {
                            (
                                block.phase().unwrap_or(placement.phase).label().to_string(),
                                block.offset_steps().unwrap_or(placement.offset_steps),
                            )
                        },
                    );
                format!(
                    "Placement #{} · local offset {} · {phase} phase {offset_steps:+} steps · context {}",
                    placement.id,
                    note.local_step,
                    placement.context.label()
                )
            },
            format!(
                "{} → {} → {} · voice {:+} st / {:.0}%",
                node.display_name(),
                rack.name,
                crate::workspace::mixer::label(project, rack.out().output()),
                voice_transpose,
                voice_dynamics * 100.0
            ),
            format!(
                "Source clock {} · {}{}",
                note.pattern_time,
                if note.local_exception {
                    "LOCAL EXCEPTION · underlying sources are displaced"
                } else {
                    "retained source result"
                },
                if note.rack_muted {
                    " · Sound Rack muted"
                } else {
                    ""
                }
            ),
            "Scheduled note/gate; audio envelopes and effect tails can last beyond this range"
                .into(),
        ];
        let event_note_name = Some(cadence_core::music::note_name(inspection.note.midi));
        Some(EventInspectionView {
            event: Some(inspection.note),
            event_note_name,
            selected: self
                .workspace
                .arrange()
                .source_cursor
                .min(sources.len().saturating_sub(1)),
            scroll_offset: self.workspace.arrange().inspect_scroll_offset,
            sources,
            summary,
            error: None,
            hints: Vec::new(),
        })
    }
}

impl crate::view::FrameProjection<'_> {
    pub(super) fn build_arrange_view(
        &self,
        score: &crate::layout::ScoreLensState,
        focused: bool,
    ) -> ArrangeDeckView {
        let snapshot = self.snapshot;
        let position = &score.position;
        let project = self.playback.document().project();
        let song_bars = project.bars.get();
        let bar_map = project.bar_map();
        let song_steps = project.arrangement_steps().max(1);
        let playhead_step = self.playback.song_position_smooth(snapshot);
        let visible_bars = score.visible_bars(project);
        let observed_step = self.playback.observed_transport_step(snapshot);
        let page = score.page(
            project,
            self.playback.follow().mode(),
            self.playback.playback_clock(observed_step),
            visible_bars,
        );
        let page_steps = page.count.min(song_steps).clamp(1, MAX_VISIBLE_STEPS);
        let max_start = song_steps.saturating_sub(page_steps);
        let page_start_step = page.start.min(max_start);

        let spans = bar_map.spans_in_step_range(
            page_start_step as u64,
            (page_start_step + page_steps) as u64,
        );
        let mut bars = Vec::with_capacity(spans.len());
        for span in spans {
            let prev_meter = if span.bar == 0 {
                None
            } else {
                Some(bar_map.bar_span(span.bar - 1).meter)
            };
            let meter_change = match prev_meter {
                None => (!bar_map.is_uniform()
                    || span.meter != cadence_core::music::TimeSignature::COMMON)
                    .then(|| span.meter.label()),
                Some(prev) if prev != span.meter => Some(span.meter.label()),
                Some(_) => None,
            };
            bars.push(ArrangeBarView {
                bar_number: span.bar + 1,
                start_step: span.start_step as u32,
                length_steps: span.length_steps,
                steps_per_beat: span.meter.steps_per_beat() as u8,
                meter_change,
            });
        }

        let heard_step = self.playback.song_step_heard() as u32;
        let queued_section_start: Option<u64> = self
            .playback
            .performance()
            .pending()
            .iter()
            .find_map(|p| match p.change {
                cadence_core::live::Change::Timeline { segment } => Some(segment.song),
                _ => None,
            });
        let staged_landing = self.playback.staged_landing(self.workspace.arrange().step);
        let staged_instance = staged_landing.as_ref().and_then(|landing| landing.instance);
        let form_entries = project.form();
        let cursor_section_id = form_entries.iter().find_map(|(instance, s)| {
            (instance.start_step..instance.start_step + s.length_steps)
                .contains(&position.step)
                .then_some(s.id)
        });
        let sp_bar_default = project.time_signature.steps_per_bar().max(1);
        let mut form_cards: Vec<FormSectionCardView> = Vec::new();
        let mut form_card_index: std::collections::HashMap<Id, usize> =
            std::collections::HashMap::new();
        let mut form_return_arcs: Vec<(usize, usize)> = Vec::new();
        let mut prev_card_idx: Option<usize> = None;

        let sections: Vec<SectionBand> = form_entries
            .into_iter()
            .map(|(instance, s)| {
                let start = instance.start_step;
                let len = s.length_steps.max(1);
                let key_char = self.bank.section_key(s.id);
                let (context, conductor_badges) = instance_context_and_badges(project, instance, s);
                let active = (start..start + len).contains(&heard_step);
                let under_cursor = (start..start + s.length_steps).contains(&position.step);
                let has_inst_override = !instance.overrides.is_empty()
                    || !instance.values.is_empty()
                    || instance.conductor != ConductorSlots::default();

                let card_idx = if let Some(&idx) = form_card_index.get(&s.id) {
                    let card = &mut form_cards[idx];
                    card.pass_count += 1;
                    card.has_overrides |= has_inst_override;
                    card.active |= active;
                    card.under_cursor |= under_cursor;
                    if let Some(prev) = prev_card_idx {
                        if prev != idx && !form_return_arcs.contains(&(prev, idx)) {
                            form_return_arcs.push((prev, idx));
                        }
                    }
                    idx
                } else {
                    let idx = form_cards.len();
                    let bars_f = len as f32 / sp_bar_default as f32;
                    let bars_label = if (bars_f - bars_f.round()).abs() < 0.01 {
                        format!("{}b", bars_f.round() as u32)
                    } else {
                        format!("{bars_f:.1}b")
                    };
                    let conductor_summary = conductor_badges.first().map(|b| b.label.clone());
                    form_cards.push(FormSectionCardView {
                        section_id: s.id,
                        first_instance_id: instance.id,
                        name: s.name.clone(),
                        bars_label,
                        pass_count: 1,
                        has_overrides: has_inst_override,
                        conductor_summary,
                        active,
                        under_cursor,
                    });
                    form_card_index.insert(s.id, idx);
                    idx
                };
                prev_card_idx = Some(card_idx);

                SectionBand {
                    id: s.id,
                    instance: instance.id,
                    name: s.name.clone(),
                    context,
                    conductor_badges,
                    start_step: start,
                    length_steps: len,
                    key_char,
                    active,
                    queued: queued_section_start == Some(u64::from(start)),
                    staged: staged_instance == Some(instance.id),
                    under_cursor,
                    sibling_pass: cursor_section_id == Some(s.id) && !under_cursor,
                }
            })
            .collect();
        form_return_arcs.truncate(4);

        let override_end = self
            .playback
            .performance()
            .heard_segment()
            .region
            .map_or(song_steps as u64, |(start, len)| start + len);

        let sheets = project.sheets();
        let mut uses = self
            .workspace
            .active_material_highlight_node(project)
            .map(|node| {
                crate::workspace::MaterialUses::new(self.playback.document().project(), node)
            });
        // The section block under the cursor: its other instances are drawn as linked.
        let item_under_cursor = position.lane().and_then(|lane| {
            sheets
                .at(lane, u64::from(position.step))
                .filter(|played| played.instance.is_some())
                .map(cadence_core::material::Played::id)
        });
        let groups = position.visible_groups(project);
        let mut lane_to_row: std::collections::HashMap<Id, (Id, usize)> =
            std::collections::HashMap::with_capacity(project.lanes.len());
        for group in &groups {
            for &lid in &group.lane_ids {
                lane_to_row.insert(lid, (group.primary_lane_id, group.primary_lane_index));
            }
        }
        let group_shares =
            |a: &crate::arrangement::ArrangeVisibleGroup,
             b: &crate::arrangement::ArrangeVisibleGroup| {
                a.lane_ids.iter().any(|&la| {
                    project.lane(la).is_some_and(|lane_a| {
                        b.lane_ids.iter().any(|&lb| {
                            project
                                .lane(lb)
                                .is_some_and(|lane_b| lane_a.rack == lane_b.rack)
                        })
                    })
                })
            };

        let lanes: Vec<ArrangeLaneRow> = groups
            .iter()
            .enumerate()
            .filter_map(|(g_idx, group)| {
                let primary_lane = project.lane(group.primary_lane_id)?;
                let key_char = self.bank.lane_key(primary_lane.id);
                let folded_count = group.folded_rack.map(|_| group.lane_ids.len());
                let name = match group.folded_rack {
                    Some(rack_id) => project
                        .rack(rack_id)
                        .map_or_else(|| primary_lane.name.clone(), |r| r.name.clone()),
                    None => primary_lane.name.clone(),
                };
                let voice_hint = if folded_count.is_some() {
                    None
                } else {
                    voice_slots_hint(&primary_lane.voice)
                };
                let mut placements: Vec<ArrangePlacementBlock> = Vec::new();
                let mut override_info: Option<ArrangeOverrideRow> = None;
                let mut pending: Vec<ArrangeMark> = Vec::new();
                let mut staged: Vec<ArrangeMark> = Vec::new();
                let mut meter_observed = false;
                let mut meter_peak_acc = [0.0_f32; 2];
                let mut meter_hot = false;
                let mut meter_clipped = false;

                for &lane_id in &group.lane_ids {
                    let Some(lane) = project.lane(lane_id) else {
                        continue;
                    };
                    for played in sheets.lane(lane.id) {
                        let under_cursor = Some(lane.id) == position.lane()
                            && played.covers(u64::from(position.step));
                        let played_id = played.id();
                        let in_multi = position
                            .selection()
                            .contains(played_id, played.instance.map(|i| i.id));
                        let cursor_item = item_under_cursor == Some(played_id);
                        let section = played
                            .instance
                            .and_then(|instance| project.section(instance.section))
                            .map(|section| section.name.clone());
                        let block = match &played.kind {
                            PlayedKind::Play(p) => ArrangePlacementBlock {
                                id: p.id,
                                node_id: p.node,
                                node_name: self
                                    .playback
                                    .document()
                                    .project()
                                    .node(p.node)
                                    .map_or_else(|| "?".into(), Node::display_name),
                                start_step: played.from,
                                length_steps: played.until - played.from,
                                section,
                                own: played.sheet == Sheet::Instance,
                                // A section's item restarts only when it was written to.
                                phase_restart: match played.item_phase {
                                    Some(phase) => phase == PhaseMode::Restart,
                                    None => p.phase == PhaseMode::Restart,
                                },
                                has_exceptions: !p.exceptions.is_empty(),
                                is_silence: false,
                                selected: in_multi
                                    || match played.instance {
                                        None => Some(p.id) == position.placement(),
                                        Some(_) => under_cursor,
                                    },
                                linked: played.sheet == Sheet::Section
                                    && cursor_item
                                    && !under_cursor,
                                material_ranges: uses
                                    .as_mut()
                                    .map_or_else(Vec::new, |index| index.ranges(played)),
                                density_bins: self.workspace.cached_placement_density_bins(
                                    self.playback.document(),
                                    p.node,
                                    played.until - played.from,
                                ),
                            },
                            PlayedKind::Silence { id, .. } => ArrangePlacementBlock {
                                id: *id,
                                node_id: 0,
                                node_name: "Silence".into(),
                                start_step: played.from,
                                length_steps: played.until - played.from,
                                section,
                                own: played.sheet == Sheet::Instance,
                                phase_restart: false,
                                has_exceptions: false,
                                is_silence: true,
                                selected: in_multi || under_cursor,
                                linked: played.sheet == Sheet::Section
                                    && cursor_item
                                    && !under_cursor,
                                material_ranges: Vec::new(),
                                density_bins: PlacementDensityBins::empty(),
                            },
                        };
                        placements.push(block);
                    }
                    let lane_ov = self.playback.override_from(lane.id).and_then(|from| {
                        let state = self.playback.performance().lane_state(lane.id)?;
                        Some(ArrangeOverrideRow {
                            node_id: state.entry.node,
                            node_name: self
                                .playback
                                .document()
                                .project()
                                .node(state.entry.node)
                                .map_or_else(|| "?".into(), Node::display_name),
                            from_step: from,
                            end_step: override_end,
                        })
                    });
                    if self.config.show_arrange_lane_meters {
                        let (pk, hot, clipped) = self.lane_meter_state(lane);
                        if let Some(p) = pk {
                            meter_observed = true;
                            meter_peak_acc[0] = meter_peak_acc[0].max(p[0]);
                            meter_peak_acc[1] = meter_peak_acc[1].max(p[1]);
                        }
                        meter_hot |= hot;
                        meter_clipped |= clipped;
                    }
                    if override_info.is_none() {
                        override_info = lane_ov;
                    }
                    pending.extend(self.playback.pending_on_lane(lane.id).into_iter().map(
                        |(step, node)| ArrangeMark {
                            step,
                            label: node.map_or_else(
                                || "■ rel".into(),
                                |id| {
                                    format!(
                                        "◆ {}",
                                        self.playback
                                            .document()
                                            .project()
                                            .node(id)
                                            .map_or_else(|| "?".into(), Node::display_name)
                                    )
                                },
                            ),
                            is_release: node.is_none(),
                        },
                    ));
                    if let Some((step, node)) = staged_landing
                        .as_ref()
                        .and_then(|landing| landing.on_lane(lane.id))
                    {
                        staged.push(ArrangeMark {
                            step,
                            label: node.map_or_else(
                                || "□ rel".into(),
                                |id| {
                                    format!(
                                        "◇ {}",
                                        self.playback
                                            .document()
                                            .project()
                                            .node(id)
                                            .map_or_else(|| "?".into(), Node::display_name)
                                    )
                                },
                            ),
                            is_release: node.is_none(),
                        });
                    }
                }
                if group.lane_ids.len() > 1 {
                    placements.sort_by_key(|b| (b.start_step, b.length_steps, b.id));
                }
                let meter_peak = meter_observed.then_some(meter_peak_acc);
                let meter_norms = meter_peak.map(super::StereoMeterNorms::from_peaks);
                Some(ArrangeLaneRow {
                    id: group.primary_lane_id,
                    index: group.primary_lane_index,
                    name,
                    voice_hint,
                    key_char,
                    shares_rack_above: g_idx
                        .checked_sub(1)
                        .and_then(|i| groups.get(i))
                        .is_some_and(|prev| group_shares(group, prev)),
                    shares_rack_below: groups
                        .get(g_idx + 1)
                        .is_some_and(|next| group_shares(group, next)),
                    folded_count,
                    selected: position
                        .lane()
                        .is_some_and(|sel| group.lane_ids.contains(&sel)),
                    muted: group
                        .lane_ids
                        .iter()
                        .all(|&id| self.playback.document().flags().lane_muted(id)),
                    solo: group
                        .lane_ids
                        .iter()
                        .any(|&id| self.playback.document().flags().lane_solo(id)),
                    staged_mute: group.lane_ids.iter().find_map(|&id| {
                        self.playback
                            .stage()
                            .staged_flag(id, crate::live_session::MixFlag::Mute)
                    }),
                    staged_solo: group.lane_ids.iter().find_map(|&id| {
                        self.playback
                            .stage()
                            .staged_flag(id, crate::live_session::MixFlag::Solo)
                    }),
                    meter_peak,
                    meter_norms,
                    meter_hot,
                    meter_clipped,
                    placements,
                    override_info,
                    pending,
                    staged,
                })
            })
            .collect();

        let evaluated = if position.view != ArrangeView::Placements {
            let lane_filter = (position.view == ArrangeView::Roll)
                .then_some(position.lane())
                .flatten();
            let selected_event = position
                .selected_event(self.playback.document())
                .map(|n| n.key);
            let key_step = self.query_time.max(0.0).floor() as u64;
            let (key_root, key_scale) = project.key_at(key_step);
            let prefers_flats = key_prefers_flats(key_root, key_scale);
            let root_pc = key_root % 12;
            let mut scale_pcs = [false; 12];
            for &interval in key_scale {
                let pc = (i16::from(key_root) + i16::from(interval)).rem_euclid(12) as usize;
                scale_pcs[pc] = true;
            }

            let mut notes = Vec::new();
            let mut min_midi = 127u8;
            let mut max_midi = 0u8;
            let mut marked_selected = false;
            if let Ok(proj) = self.playback.document().arrangement_projection(
                page_start_step as u32,
                page_steps,
                lane_filter,
            ) {
                for n in proj.notes {
                    let (lane_id, lane_index) = if position.view == ArrangeView::Overview {
                        lane_to_row.get(&n.lane).copied().unwrap_or_else(|| {
                            let idx = project
                                .lanes
                                .iter()
                                .position(|l| l.id == n.lane)
                                .unwrap_or(0);
                            (n.lane, idx)
                        })
                    } else {
                        let idx = project
                            .lanes
                            .iter()
                            .position(|l| l.id == n.lane)
                            .unwrap_or(0);
                        (n.lane, idx)
                    };
                    min_midi = min_midi.min(n.midi);
                    max_midi = max_midi.max(n.midi);
                    let is_selected = !marked_selected && Some(n.key) == selected_event;
                    if is_selected {
                        marked_selected = true;
                    }
                    notes.push(ArrangeEvalNote {
                        step: n.key.song_step,
                        offset: n.offset,
                        gate: n.gate,
                        midi: n.midi,
                        note_name: note_name_in_key(n.midi, prefers_flats),
                        velocity: n.velocity,
                        lane_id,
                        lane_index,
                        local_exception: n.local_exception,
                        live_override: false,
                        selected: is_selected,
                        rack_muted: n.rack_muted,
                    });
                }
            }
            // Project active live lane overrides into the visible window so Overview and
            // Lane Roll display both the underlying arrangement ghost and the live notes.
            let vis_start = page_start_step as u64;
            let vis_end = (page_start_step + page_steps).min(song_steps) as u64;
            let empty_voice = VoiceSlots::default();
            let live_values = self.playback.performance().live_values();
            for (orig_idx, orig_lane) in project.lanes.iter().enumerate() {
                if lane_filter.is_some_and(|id| id != orig_lane.id)
                    || !self.playback.document().flags().lane_enabled(orig_lane.id)
                {
                    continue;
                }
                let Some(from_step) = self.playback.override_from(orig_lane.id) else {
                    continue;
                };
                let Some(state) = self.playback.performance().lane_state(orig_lane.id) else {
                    continue;
                };
                if project.rack(orig_lane.rack).is_none() {
                    continue;
                }
                let (row_lane_id, row_lane_index) = if position.view == ArrangeView::Overview {
                    lane_to_row
                        .get(&orig_lane.id)
                        .copied()
                        .unwrap_or((orig_lane.id, orig_idx))
                } else {
                    (orig_lane.id, orig_idx)
                };
                let rack_muted = self
                    .playback
                    .document()
                    .flags()
                    .rack_muted(RackRef::Rack(orig_lane.rack));
                let ov_start = from_step.max(vis_start);
                let ov_end = override_end.min(vis_end);
                let pattern_time = |song_step: u64| match state.entry.phase {
                    PhaseMode::Song => song_step as i64 + i64::from(state.entry.offset_steps),
                    PhaseMode::Section => {
                        let origin = project
                            .instance_at(song_step)
                            .map_or(0i64, |(inst, _)| i64::from(inst.start_step));
                        (song_step as i64 - origin) + i64::from(state.entry.offset_steps)
                    }
                    PhaseMode::Restart => {
                        (song_step.saturating_sub(from_step)) as i64
                            + i64::from(state.entry.offset_steps)
                    }
                };
                for song_step in ov_start..ov_end {
                    // What the launched node sounds here: Conductor by time, Voice from lane.
                    let Ok(sounding) = project.node_notes_at(
                        orig_lane,
                        state.entry.node,
                        &empty_voice,
                        ContextMode::Follow,
                        None,
                        song_step,
                        pattern_time(song_step),
                        (song_step > from_step).then(|| pattern_time(song_step - 1)),
                        live_values,
                    ) else {
                        continue;
                    };
                    for note in sounding {
                        if notes.len() >= MAX_VISIBLE_NOTES {
                            break;
                        }
                        min_midi = min_midi.min(note.midi);
                        max_midi = max_midi.max(note.midi);
                        notes.push(ArrangeEvalNote {
                            step: song_step as u32,
                            offset: note.offset.clamp(0.0, 0.9999),
                            gate: note.gate,
                            midi: note.midi,
                            note_name: note_name_in_key(note.midi, prefers_flats),
                            velocity: note.velocity,
                            lane_id: row_lane_id,
                            lane_index: row_lane_index,
                            local_exception: false,
                            live_override: true,
                            selected: false,
                            rack_muted,
                        });
                    }
                }
            }
            let pitch_range = if min_midi <= max_midi {
                (
                    min_midi.saturating_sub(2),
                    max_midi.saturating_add(2).min(127),
                )
            } else {
                let kit_center = position
                    .lane()
                    .and_then(|id| project.lane(id))
                    .and_then(|l| crate::navigation::kit_zone_layout(project, l.rack))
                    .map(|k| k.center_midi);
                let center = position.pitch_anchor.or(kit_center).unwrap_or(key_root);
                (
                    center.saturating_sub(12),
                    center.saturating_add(12).min(127),
                )
            };
            let provenance = (focused && self.is_arrangement_inspection())
                .then(|| self.arrangement_inspection())
                .flatten();
            Some(ArrangeEvaluatedView {
                notes,
                pitch_range,
                root_pc,
                prefers_flats,
                scale_pcs,
                provenance,
            })
        } else {
            None
        };

        let selected_box = position.selection().bounds();
        let selected_placements = position
            .selection()
            .blocks(project)
            .filter_map(|b| {
                let row = project.lanes.iter().position(|l| l.id == b.lane)?;
                Some((b.id(), row, b.start_step().max(0) as u32))
            })
            .collect();

        let playhead_clock = playhead_step.map(|pos| {
            let s = pos.floor().max(0.0) as u64;
            let span = bar_map.bar_at_step(s);
            let rel = s.saturating_sub(span.start_step) as u32;
            let sp_beat = span.meter.steps_per_beat().max(1) as u32;
            (span.bar + 1, rel / sp_beat + 1, rel % sp_beat + 1)
        });

        let (compare_available, compare_active, compare_label, compare_overlay) = self
            .build_score_compare(
                position,
                score.compare_transform,
                &lanes,
                &sheets,
                page_start_step as u32..(page_start_step + page_steps) as u32,
            );
        let inline_bar = self.build_score_inline_bar(position, &bar_map, score.inline_focus);

        ArrangeDeckView {
            mode: position.view,
            zoom: crate::layout::ScoreLensState::effective_zoom(song_bars, visible_bars),
            vertical_zoom: crate::state::sanitize_zoom(
                score.v_zoom,
                crate::state::ARRANGE_V_ZOOM_MIN,
                crate::state::ARRANGE_V_ZOOM_MAX,
            ),
            lane_scroll: (!score.lane_follow_cursor).then_some(score.lane_scroll),
            song_bars,
            page_start_step,
            page_steps,
            default_steps_per_bar: project.time_signature.steps_per_bar() as u8,
            default_steps_per_beat: project.time_signature.steps_per_beat() as u8,
            bars,
            cursor_step: position.step,
            selected_lane: position.lane(),
            playhead_step,
            playhead_clock,
            solo_audition: self.playback.is_solo_auditioning(),
            playing: snapshot.playing,
            focused,
            jam_active: self.jam,
            show_lane_meters: self.config.show_arrange_lane_meters,
            playing_loop: self.playback.playing_loop(),
            loop_region: self.playback.loop_region(),
            staging_active: self.playback.stage().changes().is_some(),
            staged_boundary_step: staged_landing.as_ref().map(|landing| landing.song_step),
            sections,
            form_cards,
            form_return_arcs,
            pending_edit_bars: self.playback.pending_edit_bars(),
            lanes,
            selected_box,
            selected_placements,
            evaluated,
            compare_available,
            compare_active,
            compare_label,
            compare_overlay: compare_overlay.map(Box::new),
            inline_bar: inline_bar.map(Box::new),
        }
    }

    fn build_score_compare(
        &self,
        position: &crate::ArrangeUiState,
        compare_active: bool,
        lanes: &[ArrangeLaneRow],
        sheets: &cadence_core::material::Sheets<'_>,
        visible: std::ops::Range<u32>,
    ) -> (bool, bool, Option<String>, Option<ScoreCompareOverlay>) {
        use cadence_core::material::{NodeBody, NodeValue};

        let project = self.playback.document().project();
        let hi_id = self.workspace.active_material_highlight_node(project);
        let transform_pair = hi_id.and_then(|id| {
            let n = self.playback.document().project().node(id)?;
            let src_id = match &n.body {
                NodeBody::Apply { main, .. } => *main,
                NodeBody::Variation { base, .. } => *base,
                _ => return None,
            };
            Some((id, src_id, n.display_name()))
        });
        let Some((xform_id, src_id, out_name)) = transform_pair else {
            return (false, false, None, None);
        };
        let in_name = self
            .playback
            .document()
            .project()
            .node(src_id)
            .map_or_else(|| "Source".into(), Node::display_name);
        let compare_label = Some(format!("Compare: {in_name} → {out_name}"));
        if !compare_active {
            return (true, false, compare_label, None);
        }

        // Find the selected (or first matching) placement whose DAG reaches `xform_id`.
        let matched = lanes
            .iter()
            .flat_map(|lane| lane.placements.iter().map(move |pl| (lane.id, pl)))
            .filter(|(_, pl)| {
                pl.material_ranges
                    .iter()
                    .any(|span| span.start < visible.end && visible.start < span.end)
            })
            .filter(|(_, pl)| {
                pl.start_step < visible.end
                    && pl.start_step.saturating_add(pl.length_steps) > visible.start
            })
            .max_by_key(|(lane, pl)| {
                let cursor_here = Some(*lane) == position.lane()
                    && pl
                        .material_ranges
                        .iter()
                        .any(|span| span.contains(&position.step));
                (cursor_here, pl.selected, std::cmp::Reverse(pl.start_step))
            });

        let Some((lane_id, pl)) = matched else {
            return (true, true, compare_label, None);
        };

        let mut input_steps = Vec::new();
        let mut output_steps = Vec::new();
        let from = pl.start_step.max(visible.start);
        let until = (pl.start_step + pl.length_steps).min(visible.end);
        for song_step in from..until {
            if !pl
                .material_ranges
                .iter()
                .any(|range| range.contains(&song_step))
            {
                continue;
            }
            let Ok(trace) = project.trace_step_with_sheets(
                sheets,
                lane_id,
                song_step,
                self.playback.performance().live_values(),
            ) else {
                continue;
            };
            let Some(stage) = trace
                .stages
                .iter()
                .rev()
                .find(|s| s.effective_node == xform_id || s.authored_node == xform_id)
            else {
                continue;
            };
            let anchor = project.conductor_owner(
                u64::from(song_step),
                sheets
                    .at(lane_id, u64::from(song_step))
                    .and_then(|p| p.as_play())
                    .map_or(ContextMode::Follow, |p| p.context),
                trace.sheet_instance,
            );
            let (root, scale) = project.key_for(u64::from(song_step), anchor);
            let rel = song_step - pl.start_step;
            let append = |value: &NodeValue, markers: &mut Vec<(u32, f32)>| match value {
                NodeValue::Notes(notes) => {
                    for note in notes {
                        for pitch in std::iter::once(note.pitch)
                            .chain(note.chord().iter().map(|tone| tone.pitch))
                        {
                            let midi = pitch.midi(root, scale);
                            markers
                                .push((rel, ((f32::from(midi) - 36.0) / 48.0).clamp(0.08, 0.95)));
                        }
                    }
                }
                NodeValue::Rhythm(true) => markers.push((rel, 0.62)),
                NodeValue::Value(v) if v.is_finite() => {
                    markers.push((rel, (v.abs() / (1.0 + v.abs())).clamp(0.1, 0.95)))
                }
                _ => {}
            };
            if let Some(input) = stage.input.as_ref() {
                append(input, &mut input_steps);
            }
            append(&stage.output, &mut output_steps);
        }

        let overlay = ScoreCompareOverlay {
            lane_id,
            placement_id: pl.id,
            start_step: pl.start_step,
            length_steps: pl.length_steps,
            input_name: in_name,
            output_name: out_name,
            input_steps,
            output_steps,
        };
        (true, true, compare_label, Some(overlay))
    }

    fn build_score_inline_bar(
        &self,
        position: &crate::ArrangeUiState,
        bar_map: &cadence_core::material::BarMap,
        requested: crate::layout::ScoreInlineFocus,
    ) -> Option<ScoreInlineBarView> {
        use crate::layout::ScoreInlineFocus;
        use cadence_core::material::{BlockKind, Home};

        let project = self.playback.document().project();
        if project.lanes.is_empty() {
            return None;
        }
        let cursor_step = position.step;
        let sel_lane = position
            .lane()
            .and_then(|id| project.lane(id))
            .or_else(|| project.lanes.first());
        let sel_block = position
            .placement()
            .and_then(|pid| position.block(project, pid))
            .or_else(|| {
                let lid = sel_lane?.id;
                let sheets = project.sheets();
                let played = sheets.at(lid, u64::from(cursor_step))?;
                let id = played.id();
                position.block(project, id)
            });
        let sel_section = self
            .playback
            .document()
            .placed_section_at(cursor_step)
            .and_then(|ps| {
                let sec = project.section(ps.section)?;
                Some((sec, ps.instance))
            })
            .or_else(|| {
                let inst = project.instances.first()?;
                let sec = project.section(inst.section)?;
                Some((sec, inst.id))
            });

        let has_placement = sel_block.is_some();
        let has_section = sel_section.is_some();
        let has_lane = sel_lane.is_some();

        let resolved = match requested {
            ScoreInlineFocus::Placement(_) if has_placement => {
                ScoreInlineFocus::Placement(sel_block.as_ref()?.id())
            }
            ScoreInlineFocus::Section(_) if has_section => {
                ScoreInlineFocus::Section(sel_section?.0.id)
            }
            ScoreInlineFocus::Lane(_) if has_lane => ScoreInlineFocus::Lane(sel_lane?.id),
            _ => {
                if let Some(ref blk) = sel_block {
                    ScoreInlineFocus::Placement(blk.id())
                } else {
                    let lane = sel_lane?;
                    ScoreInlineFocus::Lane(lane.id)
                }
            }
        };

        let kind = match resolved {
            ScoreInlineFocus::Placement(_) => {
                let blk = sel_block?;
                let start_u32 = blk.start_step().max(0) as u32;
                let (bar, beat, sub) = bar_map.step_to_bar_beat_step(u64::from(start_u32));
                let start_label = if sub == 1 {
                    format!("{bar}.{beat}")
                } else {
                    format!("{bar}.{beat}.{sub}")
                };
                let spb = project.time_signature.steps_per_bar().max(1) as u32;
                let len = blk.length_steps();
                let length_label = if len % spb == 0 {
                    format!("{}b", len / spb)
                } else {
                    format!("{len} stp")
                };
                let (scope_label, can_make_own, is_own_override) = match blk.home {
                    Home::Song => ("Song", false, false),
                    Home::Section(_) => ("Section", true, false),
                    Home::Instance(_) => ("This visit", false, true),
                };
                match &blk.kind {
                    BlockKind::Play {
                        placement,
                        phase,
                        offset_steps,
                    } => {
                        let displayed_offset = if *phase == PhaseMode::Section {
                            project
                                .strictly_periodic_period(placement.node)
                                .filter(|&period| i64::from(*offset_steps).abs() >= period as i64)
                                .map_or(*offset_steps, |period| {
                                    i64::from(*offset_steps).rem_euclid(period as i64) as i32
                                })
                        } else {
                            *offset_steps
                        };
                        ScoreInlineBarKind::Placement {
                            placement_id: placement.id,
                            lane_id: blk.lane,
                            node_id: placement.node,
                            node_name: self
                                .playback
                                .document()
                                .project()
                                .node(placement.node)
                                .map_or_else(|| "Material".into(), Node::display_name),
                            start_step: start_u32,
                            is_silence: false,
                            start_label,
                            length_label,
                            phase_label: phase.label(),
                            offset_label: if displayed_offset == 0 {
                                "0".into()
                            } else {
                                format!("{displayed_offset:+} stp")
                            },
                            scope_label,
                            can_make_own,
                            is_own_override,
                            has_exceptions: !placement.exceptions.is_empty(),
                        }
                    }
                    BlockKind::Silence { id, .. } => ScoreInlineBarKind::Placement {
                        placement_id: *id,
                        lane_id: blk.lane,
                        node_id: 0,
                        node_name: "Silence".into(),
                        start_step: start_u32,
                        is_silence: true,
                        start_label,
                        length_label,
                        phase_label: "—",
                        offset_label: "—".into(),
                        scope_label,
                        can_make_own,
                        is_own_override,
                        has_exceptions: false,
                    },
                }
            }
            ScoreInlineFocus::Section(_) => {
                let (sec, inst_id) = sel_section?;
                let spb = sec
                    .conductor
                    .time_signature
                    .unwrap_or(project.time_signature)
                    .steps_per_bar()
                    .max(1) as u32;
                let bars_label = if sec.length_steps % spb == 0 {
                    format!("{}b", sec.length_steps / spb)
                } else {
                    format!("{} stp", sec.length_steps)
                };
                let tempo_label = sec.conductor.tempo.map_or_else(
                    || format!("{:.0} BPM", project.bpm.as_f64()),
                    |t| format!("{t:.0} BPM"),
                );
                let meter = sec
                    .conductor
                    .time_signature
                    .unwrap_or(project.time_signature);
                let meter_label = format!("{}/{}", meter.numerator(), meter.denominator());
                let (key_root, key_scale) = sec
                    .conductor
                    .key
                    .as_ref()
                    .map_or((project.root_midi, project.scale.as_slice()), |k| {
                        (k.root_midi(), k.scale())
                    });
                let key_label = format!(
                    "{} {}",
                    note_name_in_key(key_root, key_prefers_flats(key_root, key_scale)),
                    cadence_core::music::scale_short_label(key_scale)
                );
                let feel_label = sec.conductor.feel.map_or_else(
                    || "Inherit".into(),
                    |f| cadence_core::params::VoiceSlotParam::Feel.format_native(f),
                );
                let pass_count = project
                    .instances
                    .iter()
                    .filter(|i| i.section == sec.id)
                    .count();
                ScoreInlineBarKind::Section {
                    section_id: sec.id,
                    instance_id: inst_id,
                    name: sec.name.clone(),
                    bars_label,
                    tempo_label,
                    meter_label,
                    key_label,
                    feel_label,
                    pass_count,
                }
            }
            ScoreInlineFocus::Lane(_) | ScoreInlineFocus::Auto => {
                let lane = sel_lane?;
                let transpose_label = lane
                    .voice
                    .transpose
                    .map_or_else(|| "+0 st".into(), |t| format!("{t:+} st"));
                let dynamics_label = lane
                    .voice
                    .dynamics
                    .map_or_else(|| "100%".into(), |d| format!("{:.0}%", d * 100.0));
                let feel_label = lane.voice.feel.map_or_else(
                    || "Inherit".into(),
                    |f| cadence_core::params::VoiceSlotParam::Feel.format_native(f),
                );
                ScoreInlineBarKind::Lane {
                    lane_id: lane.id,
                    name: lane.name.clone(),
                    transpose_label,
                    dynamics_label,
                    feel_label,
                    muted: self.playback.document().flags().lane_muted(lane.id),
                    solo: self.playback.document().flags().lane_solo(lane.id),
                }
            }
        };

        let destination = match &kind {
            ScoreInlineBarKind::Placement { lane_id, .. }
            | ScoreInlineBarKind::Lane { lane_id, .. } => {
                super::SoundDestination::for_lane(project, *lane_id)
            }
            ScoreInlineBarKind::Section { .. } => None,
        };
        Some(ScoreInlineBarView {
            destination,
            active_tab: resolved,
            has_placement,
            has_section,
            has_lane,
            kind,
        })
    }

    /// Resolve stereo peak / headroom state for an Arrange lane from its Voice Rack meter.
    fn lane_meter_state(
        &self,
        lane: &cadence_core::material::Lane,
    ) -> (Option<[f32; 2]>, bool, bool) {
        let snapshot = self.snapshot;
        let Some(m) = snapshot.rack_meter(RackRef::Rack(lane.rack)) else {
            return (None, false, false);
        };
        (Some(m.output_peak), m.hot, m.clipped)
    }
}

/// Compact 16-bin micro-density resolution for Arrange placement blocks.
pub const PLACEMENT_DENSITY_BINS: usize = 16;

/// Zero-heap-allocation 16-bin (`0..=255`) micro-density envelope for an Arrange placement block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlacementDensityBins {
    bins: [u8; PLACEMENT_DENSITY_BINS],
    len: u8,
}

impl PlacementDensityBins {
    #[inline]
    pub const fn empty() -> Self {
        Self {
            bins: [0; PLACEMENT_DENSITY_BINS],
            len: 0,
        }
    }

    #[inline]
    pub const fn from_array(bins: [u8; PLACEMENT_DENSITY_BINS]) -> Self {
        Self {
            bins,
            len: PLACEMENT_DENSITY_BINS as u8,
        }
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        &self.bins[..usize::from(self.len)]
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl std::ops::Deref for PlacementDensityBins {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl From<[u8; PLACEMENT_DENSITY_BINS]> for PlacementDensityBins {
    #[inline]
    fn from(bins: [u8; PLACEMENT_DENSITY_BINS]) -> Self {
        Self::from_array(bins)
    }
}

impl FromIterator<u8> for PlacementDensityBins {
    fn from_iter<T: IntoIterator<Item = u8>>(iter: T) -> Self {
        let mut bins = [0u8; PLACEMENT_DENSITY_BINS];
        let mut len = 0usize;
        for byte in iter.into_iter().take(PLACEMENT_DENSITY_BINS) {
            bins[len] = byte;
            len += 1;
        }
        Self {
            bins,
            len: len as u8,
        }
    }
}

/// Compute a fast, zero-heap-allocation 16-bin normalized `0..=255` micro-density preview of
/// notes, rhythm, or value activity across one placement period for Arrange rendering.
pub fn compute_placement_density_bins(
    project: &Project,
    node_id: Id,
    length_steps: u32,
) -> PlacementDensityBins {
    let mut bins = [0u8; PLACEMENT_DENSITY_BINS];
    if length_steps == 0 || project.node(node_id).is_none() {
        return PlacementDensityBins::from_array(bins);
    }
    let Ok(ntype) = project.node_type(node_id) else {
        return PlacementDensityBins::from_array(bins);
    };
    let period = project
        .node_period(node_id)
        .ok()
        .unwrap_or(u64::from(length_steps))
        .clamp(1, 256) as u32;
    let span = length_steps.min(period).max(1);

    match ntype {
        NodeType::Notes => {
            let mut ev_buf = Vec::with_capacity(4);
            for (b, slot) in bins.iter_mut().enumerate() {
                let s0 = (b as u32 * span) / PLACEMENT_DENSITY_BINS as u32;
                let s1 = (((b + 1) as u32 * span) / PLACEMENT_DENSITY_BINS as u32)
                    .max(s0 + 1)
                    .min(span);
                let count = (s1 - s0).clamp(1, 4);
                let mut peak = 0.0_f32;
                for k in 0..count {
                    let step = s0 + (k * (s1 - s0)) / count;
                    ev_buf.clear();
                    if cadence_core::evaluate::evaluate_notes_into(
                        project,
                        node_id,
                        i64::from(step),
                        &mut ev_buf,
                    )
                    .is_ok()
                        && !ev_buf.is_empty()
                    {
                        let mut step_vel = 0.0_f32;
                        let mut voices = 0usize;
                        for ev in &ev_buf {
                            step_vel = step_vel.max(ev.event.velocity.as_f32());
                            voices += 1 + ev.event.chord().len();
                        }
                        let density =
                            (step_vel * (0.72 + 0.07 * voices.min(4) as f32)).clamp(0.0, 1.0);
                        peak = peak.max(density);
                    }
                }
                *slot = (peak * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        NodeType::Rhythm => {
            for (b, slot) in bins.iter_mut().enumerate() {
                let s0 = (b as u32 * span) / PLACEMENT_DENSITY_BINS as u32;
                let s1 = (((b + 1) as u32 * span) / PLACEMENT_DENSITY_BINS as u32)
                    .max(s0 + 1)
                    .min(span);
                let count = (s1 - s0).clamp(1, 4);
                let mut hits = 0u32;
                for k in 0..count {
                    let step = s0 + (k * (s1 - s0)) / count;
                    if project
                        .evaluate_node(node_id, i64::from(step))
                        .is_ok_and(|v| v.active())
                    {
                        hits += 1;
                    }
                }
                let ratio = hits as f32 / count as f32;
                *slot = (ratio * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        NodeType::Values(unit) => {
            let mut raw = [0.0_f32; PLACEMENT_DENSITY_BINS];
            for (b, slot) in raw.iter_mut().enumerate() {
                let t = (b as f64 + 0.5) / PLACEMENT_DENSITY_BINS as f64 * f64::from(span);
                let v = project.value_at(node_id, t).unwrap_or(0.0);
                *slot = if v.is_finite() { v } else { 0.0 };
            }
            if unit == ValueUnit::Degrees {
                let lo = raw.iter().copied().fold(f32::INFINITY, f32::min);
                let hi = raw.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                let range = (hi - lo).max(1.0);
                for (dst, &v) in bins.iter_mut().zip(&raw) {
                    let norm = ((v - lo) / range).clamp(0.0, 1.0);
                    *dst = (norm * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            } else {
                for (dst, &v) in bins.iter_mut().zip(&raw) {
                    *dst = (v.clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    PlacementDensityBins::from_array(bins)
}

/// Compact non-default summary of VoiceSlots (`+12st · 80% · swing 18%`).
pub(crate) fn voice_slots_hint(voice: &VoiceSlots) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(st) = voice.transpose.filter(|&t| t != 0) {
        parts.push(format!("{st:+}st"));
    }
    if let Some(dyn_scale) = voice.dynamics.filter(|&d| (d - 1.0).abs() > 0.005) {
        parts.push(format!("{:.0}%", dyn_scale * 100.0));
    }
    if let Some(feel) = voice.feel {
        if feel <= 0.001 {
            parts.push("straight".into());
        } else {
            parts.push(format!("swing {:.0}%", feel * 100.0));
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn build_conductor_badges(
    project: &Project,
    conductor: &ConductorSlots,
    pinned_values: usize,
) -> Vec<SectionConductorBadge> {
    let mut badges = Vec::new();
    if let Some(key) = &conductor.key {
        let flats = cadence_core::music::key_prefers_flats(key.root_midi(), key.scale());
        badges.push(SectionConductorBadge {
            kind: SectionConductorBadgeKind::Conductor,
            label: format!(
                "{} {}",
                cadence_core::music::note_name_in_key(key.root_midi(), flats),
                cadence_core::music::scale_label(key.scale())
            ),
        });
    }
    if let Some(harmony) = conductor.harmony.and_then(|id| project.node(id)) {
        badges.push(SectionConductorBadge {
            kind: SectionConductorBadgeKind::Follows,
            label: format!("follows {}", harmony.display_name()),
        });
    }
    if let Some(bpm) = conductor.tempo {
        let label = if (bpm - bpm.round()).abs() < 0.05 {
            format!("{bpm:.0} BPM")
        } else {
            format!("{bpm:.1} BPM")
        };
        badges.push(SectionConductorBadge {
            kind: SectionConductorBadgeKind::Tempo,
            label,
        });
    }
    if let Some(feel) = conductor.feel {
        let label = if feel <= 0.001 {
            "straight".into()
        } else {
            format!("swing {:.0}%", feel * 100.0)
        };
        badges.push(SectionConductorBadge {
            kind: SectionConductorBadgeKind::Feel,
            label,
        });
    }
    if let Some(ts) = conductor.time_signature {
        badges.push(SectionConductorBadge {
            kind: SectionConductorBadgeKind::Conductor,
            label: ts.label(),
        });
    }
    if pinned_values > 0 {
        badges.push(SectionConductorBadge {
            kind: SectionConductorBadgeKind::Values,
            label: if pinned_values == 1 {
                "1 value".into()
            } else {
                format!("{pinned_values} values")
            },
        });
    }
    badges
}

fn instance_context_and_badges(
    project: &Project,
    instance: &SectionInstance,
    section: &Section,
) -> (Option<String>, Vec<SectionConductorBadge>) {
    let effective = ConductorSlots {
        key: instance
            .conductor
            .key
            .clone()
            .or_else(|| section.conductor.key.clone()),
        harmony: instance.conductor.harmony.or(section.conductor.harmony),
        tempo: instance.conductor.tempo.or(section.conductor.tempo),
        feel: instance.conductor.feel.or(section.conductor.feel),
        time_signature: instance
            .conductor
            .time_signature
            .or(section.conductor.time_signature),
    };
    let unique: HashSet<ParamRef> = section
        .values
        .iter()
        .chain(instance.values.iter())
        .map(|&(a, _)| a)
        .collect();
    let badges = build_conductor_badges(project, &effective, unique.len());
    let context = (!badges.is_empty()).then(|| {
        badges
            .iter()
            .map(|b| b.label.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    });
    (context, badges)
}

#[cfg(test)]
mod tests {
    use crate::{App, ArrangeView};
    use cadence_core::domain::NoteGate;
    use cadence_core::material::{
        Key, Lane, Launchable, Node, NodeBody, Placement, Project, Section, SectionInstance,
        ValuePoint, ValueUnit, VoiceSlots,
    };
    use cadence_core::music::{NoteEvent, Pitch};
    use cadence_core::params::{ConductorSlotParam, ParamRef, ValueMode};
    use cadence_core::runtime::AudioSnapshot;

    #[test]
    fn zoomed_out_overview_and_roll_project_all_notes_and_sub_step_offsets() {
        use crate::pointer::{ViewportOp, ViewportTarget};

        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(64).unwrap();
        let bell_rack_id = project.max_id() + 1;
        let bell_node_id = bell_rack_id + 1;
        let bell_place_id = bell_rack_id + 2;
        let bell_lane_id = bell_rack_id + 3;
        project.racks.push(cadence_core::mixer::Rack::voice(
            bell_rack_id,
            "Bell",
            cadence_core::rack::RackPatch::default_synth(),
        ));
        project.nodes.push(Node::named(
            bell_node_id,
            "Bell Subdiv",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![
                    NoteEvent::note(0, Pitch::Midi(72))
                        .with_offset(0.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.33).unwrap()),
                    NoteEvent::note(0, Pitch::Midi(76))
                        .with_offset(1.0 / 3.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.33).unwrap()),
                    NoteEvent::note(0, Pitch::Midi(79))
                        .with_offset(2.0 / 3.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.33).unwrap()),
                    NoteEvent::note(1, Pitch::Midi(81)),
                    NoteEvent::note(3, Pitch::Midi(74))
                        .with_offset(0.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.5).unwrap()),
                    NoteEvent::note(3, Pitch::Midi(77))
                        .with_offset(0.5)
                        .unwrap()
                        .with_gate(NoteGate::new(0.5).unwrap()),
                ],
            },
        ));
        let mut bell_lane = Lane::new(bell_lane_id, "Bell", bell_rack_id);
        bell_lane
            .placements
            .push(Placement::new(bell_place_id, bell_node_id, 0, 64 * 16));
        project.lanes.push(bell_lane);
        let mut app =
            App::new_in_memory(project, "zoom-overview-test.json".into()).expect("create App");
        let snap = AudioSnapshot::default();

        let target = ViewportTarget::active(crate::DeckKind::Arrange);
        for (mode, zoom) in [
            (ArrangeView::Overview, 0.25_f32),
            (ArrangeView::Overview, 0.5_f32),
            (ArrangeView::Roll, 0.25_f32),
            (ArrangeView::Roll, 0.5_f32),
        ] {
            app.view(crate::ViewOp::SetArrangeView { view: mode })
                .unwrap();
            app.view(ViewportOp::ResetDeckZoom { target }).unwrap();
            app.view(ViewportOp::ZoomDeckHorizontal {
                target,
                factor: zoom,
                anchor: None,
            })
            .unwrap();
            let view = app
                .projection(&snap)
                .build_arrange_view(app.editor().workspace().score_state(), true);
            let eval = view.evaluated.expect("evaluated view");
            assert!(
                !eval.notes.is_empty(),
                "mode={mode:?} zoom={zoom} must project non-empty notes across wide window"
            );
            if zoom == 0.25 {
                assert_eq!(view.page_steps, 1024, "64-bar full-song overview");
            }
            if mode == ArrangeView::Overview {
                assert!(
                    eval.notes.iter().any(|n| n.offset > 0.01),
                    "Bell sub-step offsets must be preserved at zoom={zoom}"
                );
            }
        }
    }

    #[test]
    fn live_override_notes_appear_in_overview_and_roll() {
        let mut project = Project::demo();
        let new_node_id = project.max_id() + 1;
        project.nodes.push(Node::named(
            new_node_id,
            "Live Subdiv",
            NodeBody::Notes {
                length_steps: 2,
                events: vec![
                    NoteEvent::note(0, Pitch::Midi(72))
                        .with_offset(0.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.33).unwrap()),
                    NoteEvent::note(0, Pitch::Midi(76))
                        .with_offset(1.0 / 3.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.33).unwrap()),
                    NoteEvent::note(0, Pitch::Midi(79))
                        .with_offset(2.0 / 3.0)
                        .unwrap()
                        .with_gate(NoteGate::new(0.33).unwrap()),
                    NoteEvent::note(1, Pitch::Midi(81)),
                ],
            },
        ));
        let lane_id = project.lanes[0].id;
        project.lanes[0].launch.push(Launchable::new(new_node_id));

        let mut app = App::new_in_memory(project, "live_override_test.json".into()).unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 0,
            next_step: 1,
            playing: true,
            pending: false,
            ..Default::default()
        });
        app.live(crate::LiveOp::Launch {
            lane: lane_id,
            entry: Launchable::new(new_node_id),
            at: Some(cadence_core::material::Boundary::Now),
        })
        .unwrap();
        app.observe_snapshot(&cadence_core::runtime::AudioSnapshot {
            absolute_step: 4,
            next_step: 5,
            playing: true,
            pending: false,
            ..Default::default()
        });
        app.view(crate::ViewOp::SetArrangeView {
            view: ArrangeView::Roll,
        })
        .unwrap();
        let snap = AudioSnapshot {
            playing: true,
            absolute_step: 4,
            ..AudioSnapshot::default()
        };
        let view = app
            .projection(&snap)
            .build_arrange_view(app.editor().workspace().score_state(), true);
        let eval = view.evaluated.expect("evaluated roll");
        let live_notes: Vec<_> = eval.notes.iter().filter(|n| n.live_override).collect();
        assert!(
            !live_notes.is_empty(),
            "expected live override notes in roll"
        );
        assert!(
            live_notes.iter().any(|n| n.offset > 0.2),
            "expected fractional sub-step offsets on live override notes"
        );
    }

    #[test]
    fn section_bands_show_conductor_slots_and_lanes_show_voice_hints() {
        let mut project = Project::demo();
        let harm_id = project.max_id() + 1;
        let sec_id = harm_id + 1;
        let inst_id = harm_id + 2;
        project.nodes.push(Node::named(
            harm_id,
            "ChorusChords",
            NodeBody::Values {
                unit: ValueUnit::Degrees,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.0,
                }],
            },
        ));
        let mut sec = Section::new(sec_id, "Chorus", 32);
        sec.conductor.key = Some(Key::new(65, vec![0, 2, 4, 5, 7, 9, 11]).unwrap());
        sec.conductor.harmony = Some(harm_id);
        sec.conductor.tempo = Some(128.0);
        sec.conductor.feel = Some(0.0);
        sec.values.push((
            ParamRef::Song {
                slot: ConductorSlotParam::Feel,
            },
            0.0,
        ));
        project.sections.clear();
        project.instances.clear();
        project.sections.push(sec);
        project
            .instances
            .push(SectionInstance::new(inst_id, sec_id, 0));
        project.lanes[0].voice = VoiceSlots {
            transpose: Some(-12),
            dynamics: Some(0.8),
            feel: Some(0.18),
        };

        let app = App::new_in_memory(project, "conductor-badges.json".into()).unwrap();
        let view = app
            .projection(&AudioSnapshot::default())
            .build_arrange_view(app.editor().workspace().score_state(), true);
        let ctx = view.sections[0]
            .context
            .as_deref()
            .expect("section conductor context");
        assert!(ctx.contains("F4 Major"), "missing key in {ctx}");
        assert!(
            ctx.contains("follows ChorusChords"),
            "missing harmony in {ctx}"
        );
        assert!(ctx.contains("128 BPM"), "missing tempo in {ctx}");
        assert!(ctx.contains("straight"), "missing feel in {ctx}");
        assert!(ctx.contains("1 value"), "missing pinned value in {ctx}");

        let hint = view.lanes[0]
            .voice_hint
            .as_deref()
            .expect("lane voice hint");
        assert!(hint.contains("-12st"), "missing transpose in {hint}");
        assert!(hint.contains("80%"), "missing dynamics in {hint}");
        assert!(hint.contains("swing 18%"), "missing feel in {hint}");
    }
}
