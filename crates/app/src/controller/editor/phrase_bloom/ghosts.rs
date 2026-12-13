//! Sibling arrangement notes in the clock of the inspected material.
use crate::layout::MaterialOccurrence;
use crate::view::GhostNoteView;
#[cfg(test)]
use crate::App;
use crate::{EditScope, Id, LiveFlags, Playback, Project};
use cadence_core::live::Performance;
use cadence_core::material::{Played, Sheets};
use cadence_core::music::MAX_GATE_STEPS;
use cadence_core::params::{AddressClass, ParamRef};
use cadence_core::playback::SourcePass;
use cadence_core::score::{ScoreEvent, ScoreWindow};
use cadence_core::timeline::Segment;

#[derive(Clone, Copy)]
enum Source {
    Document,
    Live,
    Evaluate,
}

impl Source {
    fn for_lane(project: &Project, flags: &LiveFlags, live: &Performance, lane: Id) -> Self {
        // An unmuted lane outside a Solo group still contributes ghosts.
        if !flags.lane_enabled(lane) {
            return Self::Evaluate;
        }
        // Mixer controls cannot change a note. A Macro may fan out to both
        // score and sound targets, so classify it against the actual project.
        let affected = live.live_values().iter().any(|&(target, _)| match target {
            ParamRef::Lane { lane: owner, .. } => lane == owner,
            _ => project.address_class(target) == AddressClass::Score,
        });
        if !affected {
            Self::Document
        } else if live.lane_state(lane).is_none() && live.heard_flags().lane_enabled(lane) {
            Self::Live
        } else {
            Self::Evaluate
        }
    }
}

/// The ring holds transport steps. Reuse only a matching song reading,
/// excluding historical edits, pending changes, other passes and auditions.
struct LiveReading<'a> {
    score: &'a ScoreWindow,
    segment: Segment,
    next_step: u64,
    song_length: u64,
}

impl<'a> LiveReading<'a> {
    fn matching(project: &Project, live: &Performance, score: &'a ScoreWindow) -> Option<Self> {
        if live.audition.is_some() || !live.pending().is_empty() || live.heard() != project {
            return None;
        }
        Some(Self {
            score,
            segment: live.heard_segment(),
            next_step: live.next_step,
            song_length: project.arrangement_steps() as u64,
        })
    }

    fn events(&self, song_step: u64) -> Option<&[ScoreEvent]> {
        let at = self
            .segment
            .from
            .checked_add(song_step)?
            .checked_sub(self.segment.song)?;
        if at < self.next_step
            || !self.score.live_window?.contains(at)
            || self.segment.song_step(at, self.song_length) != Some(song_step)
        {
            return None;
        }
        Some(self.score.step_events(at))
    }
}

/// A local page can begin before the song. Upstream of a transform,
/// multiple independent clocks can cross that page in a single placement.
enum GhostClock {
    Linear(i64),
    Source(SourcePass),
}

impl GhostClock {
    fn steps(&self, page: std::ops::Range<usize>, length: u64) -> Vec<std::ops::Range<u64>> {
        match self {
            Self::Linear(origin) => {
                let song = |at| {
                    origin
                        .saturating_add(i64::try_from(at).unwrap_or(i64::MAX))
                        .clamp(0, length as i64) as u64
                };
                std::iter::once(song(page.start)..song(page.end)).collect()
            }
            Self::Source(pass) => pass.song_steps(page),
        }
    }

    fn project(&self, step: u64, offset: f32, gate: f32, mut emit: impl FnMut(f64, f32)) {
        match self {
            Self::Linear(origin) => emit((step as i64 - origin) as f64 + f64::from(offset), gate),
            Self::Source(pass) => pass.project(step, offset, gate, emit),
        }
    }
}

impl crate::workspace::Workspace {
    fn ghost_anchor(
        &self,
        playback: &Playback,
        node_id: Id,
        scope: EditScope,
        occurrence: Option<MaterialOccurrence>,
        sheets: &Sheets<'_>,
    ) -> Option<(Option<Id>, GhostClock)> {
        let project = playback.document().project();
        let reading = |lane, played: &Played<'_>, anchor: u32| {
            let placement = played.as_play()?;
            let clock = match scope {
                EditScope::Placement(id) => {
                    if id != placement.id {
                        return None;
                    }
                    GhostClock::Linear(i64::from(placement.start_step))
                }
                EditScope::Definition if placement.node == node_id => {
                    let period = i64::try_from(project.editor_period(node_id).ok()?).ok()?;
                    let step = i64::from(anchor);
                    GhostClock::Linear(step - placement.pattern_time(step).rem_euclid(period))
                }
                EditScope::Definition => GhostClock::Source(
                    SourcePass::at(
                        project,
                        played,
                        node_id,
                        anchor,
                        playback.performance().live_values(),
                    )
                    .ok()?,
                ),
            };
            Some((Some(lane), clock))
        };
        if let Some(at) = occurrence {
            let step = u64::from(at.song_step);
            let played = sheets.at(at.lane, step)?;
            let visit = played
                .instance
                .map(|owner| owner.id)
                .or_else(|| project.instance_at(step).map(|(visit, _)| visit.id));
            if played.id() != at.placement || visit != at.visit {
                return None;
            }
            return reading(at.lane, played, at.song_step);
        }
        if let EditScope::Placement(id) = scope {
            let block = self.arrange().block(project, id)?;
            return Some((
                Some(block.lane),
                GhostClock::Linear(i64::from(block.as_play()?.start_step)),
            ));
        }
        let first_reading = |lane, selected: Option<Id>| {
            sheets.lane(lane).iter().find_map(|played| {
                let placement = played.as_play()?;
                if selected.is_some_and(|id| id != placement.id)
                    || !project.contains_material(
                        placement.node,
                        node_id,
                        project.override_scope_at(u64::from(played.from)),
                    )
                {
                    return None;
                }
                reading(lane, played, played.from)
            })
        };
        self.selection()
            .lane()
            .and_then(|lane| {
                self.selection()
                    .placement()
                    .and_then(|id| first_reading(lane, Some(id)))
                    .or_else(|| first_reading(lane, None))
            })
            .or_else(|| {
                project
                    .lanes
                    .iter()
                    .find_map(|lane| first_reading(lane.id, None))
            })
            .or_else(|| Some((self.selection().lane(), GhostClock::Linear(0))))
    }

    /// Project concurrent pitched ghost notes from unmuted non-kit sibling lanes
    /// across the displayed page of one specific occurrence.
    pub(crate) fn collect_sibling_ghost_notes(
        &self,
        playback: &Playback,
        node_id: Id,
        scope: EditScope,
        occurrence: Option<MaterialOccurrence>,
        page: std::ops::Range<usize>,
        (min_midi, max_midi): (&mut u8, &mut u8),
    ) -> Vec<GhostNoteView> {
        let project = playback.document().project();
        if page.is_empty() || project.lanes.len() < 2 {
            return Vec::new();
        }
        let sheets = project.sheets();
        let Some((active_lane_id, clock)) =
            self.ghost_anchor(playback, node_id, scope, occurrence, &sheets)
        else {
            return Vec::new();
        };
        let score = playback.document().compiled();
        let steps = clock.steps(page.clone(), score.arrangement_steps() as u64);
        if steps.is_empty() {
            return Vec::new();
        }

        let live = playback.performance();
        let live_vals = live.live_values();
        let siblings: Vec<_> = project
            .lanes
            .iter()
            .filter(|lane| {
                Some(lane.id) != active_lane_id
                    && !playback.stage().effective_lane_flag(
                        playback.document(),
                        lane.id,
                        crate::live_session::MixFlag::Mute,
                    )
                    && !project
                        .voice_patch(lane.rack)
                        .is_some_and(cadence_core::rack::RackPatch::is_kit)
            })
            .map(|lane| {
                (
                    lane,
                    Source::for_lane(project, playback.document().flags(), live, lane.id),
                )
            })
            .collect();
        if siblings.is_empty() {
            return Vec::new();
        }
        let audio = if siblings.iter().any(|(_, s)| matches!(s, Source::Live)) {
            LiveReading::matching(project, live, playback.audio_score())
        } else {
            None
        };
        let mut ghosts = Vec::new();
        let mut sounding = Vec::new();
        for song_step in steps.into_iter().flatten() {
            let events = score.step_events(song_step);
            let live_events = audio.as_ref().and_then(|reading| reading.events(song_step));
            for &(lane, source) in &siblings {
                let Some(played) = sheets.at(lane.id, song_step) else {
                    continue;
                };
                let Some(pl) = played.as_play() else {
                    continue;
                };
                if pl.node == node_id {
                    continue;
                }
                let mut push = |offset: f32, midi: u8, gate: f32| {
                    clock.project(song_step, offset, gate, |position, duration| {
                        let step = position.floor() as usize;
                        if !page.contains(&step) {
                            return;
                        }
                        *min_midi = (*min_midi).min(midi);
                        *max_midi = (*max_midi).max(midi);
                        ghosts.push(GhostNoteView {
                            step_rel: step - page.start,
                            offset: position.fract() as f32,
                            midi,
                            gate: duration.min(MAX_GATE_STEPS),
                            lane_id: lane.id,
                        });
                    });
                };
                let scheduled = match source {
                    Source::Document => Some(events),
                    Source::Live => live_events,
                    Source::Evaluate => None,
                };
                if let Some(events) = scheduled {
                    for event in events.iter().filter(|e| e.lane_id == Some(lane.id)) {
                        push(event.offset, event.midi, event.gate);
                        for tone in event.chord_tones() {
                            push(event.offset, tone.midi, tone.gate);
                        }
                    }
                    continue;
                }
                sounding.clear();
                if project
                    .placement_notes_at(
                        lane,
                        pl,
                        played.instance,
                        played.from,
                        song_step as u32,
                        live_vals,
                        &mut sounding,
                    )
                    .is_err()
                {
                    continue;
                }
                for sn in &sounding {
                    push(sn.offset, sn.midi, sn.gate);
                }
            }
        }
        ghosts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ConductorSlotParam, Lane, Node, NodeBody, OutParam, Placement, Rack, RackPatch, RackRef,
        TransformOp, VoiceSlotParam,
    };
    use cadence_core::music::NoteEvent;

    fn dense_arrangement(lanes: usize) -> App {
        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(80).unwrap();
        project
            .racks
            .push(Rack::voice(1, "Poly", RackPatch::default_synth()));
        project.nodes.push(Node::named(
            2,
            "Sketch",
            NodeBody::Notes {
                length_steps: 128,
                events: Vec::new(),
            },
        ));
        let events = (0..128)
            .map(|at| {
                let mut note = NoteEvent::degree(at, (at % 7 + 1) as i16);
                if at % 4 == 1 {
                    note.set_offset(0.8).unwrap();
                }
                if at == 8 {
                    note.set_retrigger(3).unwrap();
                }
                if at == 12 {
                    note.push_chord_tone(cadence_core::music::ChordTone {
                        pitch: crate::Pitch::degree(5),
                        velocity: note.velocity,
                        gate: note.gate,
                    })
                    .unwrap();
                }
                note
            })
            .collect();
        project.nodes.push(Node::named(
            3,
            "Siblings",
            NodeBody::Notes {
                length_steps: 128,
                events,
            },
        ));
        project.nodes.push(Node::named(
            4,
            "Lift",
            NodeBody::Apply {
                op: TransformOp::Transpose { semitones: 5 },
                bypassed: false,
                main: 3,
                side: Vec::new(),
            },
        ));
        for i in 0..lanes as u64 {
            let mut lane = Lane::new(10 + i, format!("Part {i}"), 1);
            let mut pl = Placement::new(50 + i, if i == 0 { 2 } else { 4 }, 0, 1280);
            pl.offset_steps = i as i32;
            lane.placements.push(pl);
            project.lanes.push(lane);
        }
        let mut app = App::new_in_memory(project, "ghosts.json".into()).unwrap();
        app.view(crate::Cursor::Lane(10)).unwrap();
        app
    }

    fn ghosts(app: &App, start: usize, steps: usize) -> Vec<GhostNoteView> {
        app.editor().workspace().collect_sibling_ghost_notes(
            app.playback(),
            2,
            EditScope::Definition,
            None,
            start..start + steps,
            (&mut 127, &mut 0),
        )
    }

    /// The arrangement compiler is the oracle even if the live window
    /// contains an audition, a pending launch or a different clock.
    fn assert_matches_arrangement(app: &App, start: usize, steps: usize) {
        let score = app
            .document()
            .project()
            .compile_with_live(
                &crate::LiveFlags::default(),
                app.playback().performance().live_values(),
            )
            .unwrap();
        let mut expected = Vec::new();
        for rel in 0..steps {
            for event in score.step_events((start + rel) as u64) {
                let lane_id = event.lane_id.unwrap();
                if lane_id == 10
                    || app.playback().stage().effective_lane_flag(
                        app.document(),
                        lane_id,
                        crate::live_session::MixFlag::Mute,
                    )
                {
                    continue;
                }
                let mut add = |midi, gate| {
                    expected.push(GhostNoteView {
                        step_rel: rel,
                        offset: event.offset,
                        midi,
                        gate,
                        lane_id,
                    })
                };
                add(event.midi, event.gate);
                for tone in event.chord_tones() {
                    add(tone.midi, tone.gate);
                }
            }
        }
        let mut actual = ghosts(app, start, steps);
        let key = |note: &GhostNoteView| {
            (
                note.step_rel,
                note.lane_id,
                note.offset.to_bits(),
                note.midi,
            )
        };
        actual.sort_by_key(key);
        expected.sort_by_key(key);
        assert_eq!(actual, expected);
    }

    #[test]
    fn sibling_ghosts_follow_live_values_across_window_and_lane_changes() {
        use crate::{Boundary, Launchable};
        let mut app = dense_arrangement(4);
        let pan = ParamRef::Out {
            rack: RackRef::Rack(1),
            param: OutParam::Pan,
        };
        let transpose = VoiceSlotParam::Transpose;
        let mut original = ghosts(&app, 0, 64);
        let revision = app.document().revision();
        app.live(crate::LiveOp::LiveValue {
            target: pan,
            value: Some(0.9),
        })
        .unwrap();
        assert_eq!(ghosts(&app, 0, 64), original);
        app.live(crate::LiveOp::LiveValue {
            target: ParamRef::Lane {
                lane: 11,
                slot: transpose,
            },
            value: Some(transpose.normalize(12.0)),
        })
        .unwrap();
        for note in original.iter_mut().filter(|n| n.lane_id == 11) {
            note.midi += 12;
        }
        assert_eq!(ghosts(&app, 0, 64), original);
        app.live(crate::LiveOp::LiveValue {
            target: ParamRef::Song {
                slot: ConductorSlotParam::Feel,
            },
            value: Some(ConductorSlotParam::Feel.normalize(0.35)),
        })
        .unwrap();
        assert_matches_arrangement(&app, 0, 64);
        assert_matches_arrangement(&app, 1000, 64);
        app.live(crate::LiveOp::CueSong {
            step: 17,
            play: true,
        })
        .unwrap();
        assert_matches_arrangement(&app, 0, 64);
        app.live(crate::LiveOp::Launch {
            lane: 11,
            entry: Launchable::new(2),
            at: Some(Boundary::Now),
        })
        .unwrap();
        assert!(!app.playback().performance().pending().is_empty());
        assert_matches_arrangement(&app, 17, 64);
        app.live(crate::LiveOp::Advance { steps: 1 }).unwrap();
        assert!(app.playback().performance().lane_state(11).is_some());
        assert_matches_arrangement(&app, 17, 64);
        app.live(crate::LiveOp::set_lane_solo(12, true)).unwrap();
        app.live(crate::LiveOp::set_lane_muted(13, true)).unwrap();
        assert_matches_arrangement(&app, 17, 64);
        assert_eq!(app.document().revision(), revision);
    }

    #[test]
    fn a_macro_bound_to_sound_and_score_changes_the_projected_notes() {
        let mut app = dense_arrangement(3);
        for target in [
            ParamRef::Out {
                rack: RackRef::Rack(1),
                param: OutParam::Pan,
            },
            ParamRef::Lane {
                lane: 11,
                slot: VoiceSlotParam::Transpose,
            },
        ] {
            app.author(crate::ParamOp::BindMacro {
                index: 0,
                target,
                min: 0.5,
                max: 0.5625,
            })
            .unwrap();
        }
        let original = ghosts(&app, 0, 32);
        app.live(crate::LiveOp::LiveValue {
            target: ParamRef::Macro { index: 0 },
            value: Some(1.0),
        })
        .unwrap();
        assert_ne!(ghosts(&app, 0, 32), original);
        assert_matches_arrangement(&app, 0, 32);
        app.live(crate::LiveOp::Audition {
            node: 2,
            length: Some(16),
        })
        .unwrap();
        assert_matches_arrangement(&app, 0, 32);
    }

    #[test]
    fn an_upstream_stage_aligns_siblings_to_the_shifted_source_clock() {
        let mut project = dense_arrangement(3).document().project().clone();
        project.node_mut(4).unwrap().body = NodeBody::Apply {
            op: TransformOp::Shift { steps: 3 },
            bypassed: false,
            main: 3,
            side: Vec::new(),
        };
        let app = App::new_in_memory(project, "shifted.json".into()).unwrap();
        let at = MaterialOccurrence {
            lane: 11,
            placement: 51,
            visit: None,
            song_step: 16,
        };
        // Placement phase is +1, then Shift reads three steps earlier.
        let (lane, clock) = app
            .editor()
            .workspace()
            .ghost_anchor(
                app.playback(),
                3,
                EditScope::Definition,
                Some(at),
                &app.document().project().sheets(),
            )
            .unwrap();
        assert_eq!(lane, Some(11));
        assert_eq!(
            clock
                .steps(0..128, 1280)
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            (2..130).collect::<Vec<_>>()
        );
        let mut positions = Vec::new();
        clock.project(16, 0.25, 0.5, |at, gate| positions.push((at, gate)));
        assert_eq!(positions, [(14.25, 0.5)]);
    }

    #[test]
    fn sibling_ghosts_use_the_held_visit_phase_and_leave_space_for_clipped_pickups() {
        use crate::{Item, PhaseMode, Section, SectionInstance};
        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(2).unwrap();
        project
            .racks
            .push(Rack::voice(1, "Poly", RackPatch::default_synth()));
        project.nodes.push(Node::named(
            2,
            "Sketch",
            NodeBody::Notes {
                length_steps: 4,
                events: vec![NoteEvent::midi(2, 52)],
            },
        ));
        project.nodes.push(Node::named(
            3,
            "Answers",
            NodeBody::Notes {
                length_steps: 32,
                events: vec![
                    NoteEvent::midi(0, 42),
                    NoteEvent::midi(14, 68),
                    NoteEvent::midi(16, 66),
                    NoteEvent::midi(18, 64),
                ],
            },
        ));
        let mut answer = Lane::new(11, "Answer", 1);
        answer.placements.push(Placement::new(51, 3, 0, 32));
        project.lanes = vec![Lane::new(10, "Lead", 1), answer];
        let mut section = Section::new(20, "Verse", 16);
        let mut pickup = Placement::in_section(50, 2, -2, 8);
        pickup.phase = PhaseMode::Restart;
        section.items.push(Item::Play {
            lane: 10,
            placement: pickup,
        });
        project.sections.push(section);
        project.instances = vec![
            SectionInstance::new(21, 20, 0),
            SectionInstance::new(22, 20, 16),
        ];
        let mut app = App::new_in_memory(project, "ghosts.json".into()).unwrap();
        app.view(crate::Cursor::Lane(11)).unwrap();
        app.view(crate::ViewOp::SelectPlacement { placement: 51 })
            .unwrap();
        let read = |scope, visit, song_step| {
            let at = MaterialOccurrence {
                visit: Some(visit),
                lane: 10,
                placement: 50,
                song_step,
            };
            app.editor()
                .workspace()
                .collect_sibling_ghost_notes(
                    app.playback(),
                    2,
                    scope,
                    Some(at),
                    0..4,
                    (&mut 127, &mut 0),
                )
                .into_iter()
                .map(|n| (n.step_rel, n.midi))
                .collect::<Vec<_>>()
        };
        assert_eq!(read(EditScope::Placement(50), 21, 0), [(2, 42)]);
        assert_eq!(read(EditScope::Placement(50), 22, 16), [(0, 68), (2, 66)]);
        assert_eq!(read(EditScope::Definition, 22, 18), [(0, 64)]);
        assert!(read(EditScope::Definition, 23, 18).is_empty());
    }
}
