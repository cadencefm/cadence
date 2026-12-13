//! Multi-item marquee / box selection state and atomic multi-note, step-span, and
//! multi-placement mutations across the Pattern and Arrange decks.
use super::*;
use crate::workspace::MaterialRange;
use std::collections::BTreeSet;

/// One copied note voice relative to the selection's `(start_step, anchor_midi)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CopiedNoteVoice {
    pub rel_step: usize,
    pub midi: u8,
    pub properties: editing::VoiceProperties,
}

/// One copied placement relative to the Arrange selection's `(anchor_lane_idx, anchor_step)`.
#[derive(Clone, Debug)]
pub(crate) struct CopiedPlacementItem {
    pub rel_lane_offset: isize,
    pub rel_step_offset: u32,
    pub placement: Placement,
}

pub(crate) fn pitch_bounds(notes: &BTreeSet<(usize, u8)>) -> Option<(u8, u8)> {
    let mut pitches = notes.iter().map(|&(_, pitch)| pitch);
    let pitch = pitches.next()?;
    Some(pitches.fold((pitch, pitch), |(lo, hi), p| (lo.min(p), hi.max(p))))
}

/// Active multi-item / box selection state on the Pattern deck.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatternSelection {
    pub node_id: Option<Id>,
    pub scope: Option<EditScope>,
    /// Selected `(step_index, midi)` pairs on Pattern `Notes`.
    pub selected_notes: BTreeSet<(usize, u8)>,
    /// Active 2D `(start_step..=end_step, min_midi..=max_midi)` box on Pattern `Notes`.
    pub note_box: Option<((usize, usize), (u8, u8))>,
    /// Anchor `(step_index, midi)` for `Shift + Left-Click` range extension on Pattern `Notes`.
    pub note_anchor: Option<(usize, u8)>,
    /// Target MIDI pitch from the most recent piano-roll cell click (or copied `anchor_midi`),
    /// driving pitch-transposing `Cmd/Ctrl+V` pastes (`target_midi - anchor_midi`).
    pub target_midi: Option<u8>,
    /// Active 1D `(start_step, end_step)` inclusive step range on `Rhythm`, `Values`, or `Notes`.
    pub step_range: Option<(usize, usize)>,
    /// Anchor step index for `Shift + Left-Click` range extension on `Rhythm` and `Values`.
    pub step_anchor: Option<usize>,
}

impl PatternSelection {
    #[inline]
    pub fn matches_context(&self, node_id: Option<Id>, scope: EditScope) -> bool {
        node_id.is_some() && self.node_id == node_id && self.scope == Some(scope)
    }

    #[inline]
    pub fn has_multi_selection(&self, node_id: Option<Id>, scope: EditScope) -> bool {
        self.matches_context(node_id, scope)
            && (!self.selected_notes.is_empty()
                || self.note_box.is_some()
                || self.step_range.is_some())
    }

    pub fn clear_multi(&mut self) {
        self.selected_notes.clear();
        self.note_box = None;
        self.step_range = None;
    }

    pub fn sync_context(&mut self, node_id: Option<Id>, scope: EditScope) {
        if !self.matches_context(node_id, scope) {
            self.node_id = node_id;
            self.scope = Some(scope);
            self.selected_notes.clear();
            self.note_box = None;
            self.note_anchor = None;
            self.target_midi = None;
            self.step_range = None;
            self.step_anchor = None;
        }
    }
}

pub use crate::workspace::ArrangeSelection;

impl crate::workspace::Workspace {
    #[inline]
    pub fn has_pattern_multi_selection(&self) -> bool {
        self.pattern_selection()
            .has_multi_selection(self.selection().node(), self.pattern_scope())
    }

    #[inline]
    pub fn has_pattern_notes_multi_selection(&self) -> bool {
        self.pattern_selection()
            .matches_context(self.selection().node(), self.pattern_scope())
            && (!self.pattern_selection().selected_notes.is_empty()
                || self.pattern_selection().note_box.is_some())
    }

    #[inline]
    pub fn has_arrange_multi_selection(&self) -> bool {
        self.arrange_selection().has_multi_selection()
    }

    pub fn arrange_selection(&self) -> &ArrangeSelection {
        self.arrange().selection()
    }

    /// Visually select all notes/steps in the focused Pattern node (`Cmd/Ctrl+A`).
    pub(crate) fn select_all_pattern_visual(&mut self, project: &Project) -> Result<()> {
        self.selection().node().context("Select a node")?;
        self.select_material_range(project, MaterialRange::All);
        Ok(())
    }

    /// Visually select all placements in the current Arrange view (`Cmd/Ctrl+A`).
    pub(crate) fn select_all_arrange_visual(&mut self, project: &Project) {
        self.select_score_range(project, workspace::ScoreRange::All);
    }

    /// Build a 2D pitch-filtered `NotesBox` clipboard payload from the active Pattern `Notes` selection.
    pub(crate) fn build_selected_notes_box_clip(
        &self,
        project: &Project,
    ) -> Result<(usize, u8, Vec<CopiedNoteVoice>)> {
        self.selection().node().context("Select a note node")?;
        let ctx = self.material_context(project);
        let len = ctx.length().max(1);
        let selected = &self.pattern_selection().selected_notes;
        let (s0, s1) = self
            .pattern_selection()
            .note_box
            .map(|(sr, _)| sr)
            .or(self.pattern_selection().step_range)
            .or_else(|| {
                let min_s = selected.iter().map(|(s, _)| *s).min()?;
                let max_s = selected.iter().map(|(s, _)| *s).max()?;
                Some((min_s, max_s))
            })
            .context("Select notes first")?;
        let s0 = s0.min(len - 1);
        let s1 = s1.max(s0).min(len - 1);
        let span = s1 - s0 + 1;

        let mut voices = Vec::new();
        for step in s0..=s1 {
            for v in ctx.checked_voices_at(step)? {
                if selected.contains(&(step, v.midi)) {
                    voices.push(CopiedNoteVoice {
                        rel_step: step - s0,
                        midi: v.midi,
                        properties: v.properties,
                    });
                }
            }
        }
        let anchor_midi = voices
            .iter()
            .map(|v| v.midi)
            .min()
            .or_else(|| self.pattern_selection().note_box.map(|(_, (m0, _))| m0))
            .unwrap_or(60);
        Ok((span, anchor_midi, voices))
    }

    /// Build a multi-lane `Placements` clipboard payload from the active Arrange selection.
    pub(crate) fn build_selected_placements_clip(
        &self,
        project: &Project,
    ) -> Result<(u32, Vec<CopiedPlacementItem>)> {
        let raw: Vec<_> = self
            .arrange_selection()
            .blocks(project)
            .filter_map(|block| {
                let lane = project.lanes.iter().position(|l| l.id == block.lane)?;
                let start = block.start_step().max(0) as u32;
                let BlockKind::Play { placement, .. } = block.kind else {
                    return None;
                };
                Some((lane, start, placement))
            })
            .collect();
        ensure!(
            !raw.is_empty(),
            "Select at least one playable placement to copy"
        );

        let anchor_lane = raw.iter().map(|(l, _, _)| *l).min().unwrap_or(0);
        let anchor_step = raw.iter().map(|(_, s, _)| *s).min().unwrap_or(0);
        let max_end = raw
            .iter()
            .map(|(_, s, p)| s.saturating_add(p.length_steps))
            .max()
            .unwrap_or(anchor_step);
        let span_steps = max_end.saturating_sub(anchor_step).max(1);

        let items = raw
            .into_iter()
            .map(|(lane_idx, start_step, placement)| CopiedPlacementItem {
                rel_lane_offset: lane_idx as isize - anchor_lane as isize,
                rel_step_offset: start_step.saturating_sub(anchor_step),
                placement,
            })
            .collect();
        Ok((span_steps, items))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointer::MaterialOp;

    #[test]
    fn a_local_marquee_resolves_each_voice_across_a_key_change() {
        let mut project = Project::empty();
        project.bars = cadence_core::domain::BarCount::new(2).unwrap();
        project.root_midi = 60;
        project
            .racks
            .push(Rack::voice(10, "Keys", RackPatch::default_synth()));
        project.nodes.push(Node::named(
            20,
            "Tonic",
            NodeBody::Notes {
                length_steps: 16,
                events: vec![NoteEvent::degree(0, 1)],
            },
        ));
        let mut lane = Lane::new(30, "Keys", 10);
        lane.placements.push(Placement::new(40, 20, 0, 32));
        project.lanes.push(lane);
        let mut chorus = Section::new(50, "Chorus", 16);
        chorus.conductor.key = Some(Key {
            root_midi: 67,
            scale: project.scale.clone(),
        });
        project.sections.push(chorus);
        project.instances.push(SectionInstance::new(60, 50, 16));
        let mut app = App::new_in_memory(project, "harmony.json".into()).unwrap();
        app.view(crate::ViewOp::OpenLocalScope {
            placement: Some(40),
        })
        .unwrap();
        app.pointer_material(MaterialOp::MarqueeSelectPatternNotes {
            start_step: 0,
            end_step: 16,
            min_midi: 0,
            max_midi: 127,
        })
        .unwrap();
        let before = app.document().revision();
        assert_eq!(
            app.editor().workspace().pattern_selection().selected_notes,
            BTreeSet::from([(0, 60), (16, 67)])
        );
        let (_, _, voices) = app
            .editor()
            .workspace()
            .build_selected_notes_box_clip(app.document().project())
            .unwrap();
        assert_eq!(
            voices.iter().map(|v| v.midi).collect::<Vec<_>>(),
            vec![60, 67]
        );
        assert_eq!(app.editor().workspace().material_position().step(), 0);
        assert_eq!(app.document().revision(), before);
        app.pointer_drag(crate::pointer::DragOp::MovePatternMultiNotes {
            delta_step: 1,
            delta_midi: 0,
        })
        .unwrap();
        assert_eq!(
            app.editor().workspace().pattern_selection().selected_notes,
            BTreeSet::from([(1, 60), (17, 67)])
        );
        app.press_key("x").unwrap();
        for step in [1, 17] {
            assert!(app
                .editor()
                .workspace()
                .material_context(app.document().project())
                .notes_at(step)
                .unwrap()
                .is_empty());
        }
        app.author(crate::HistoryStep::Undo).unwrap();
        for step in [1, 17] {
            assert_eq!(
                app.editor()
                    .workspace()
                    .material_context(app.document().project())
                    .notes_at(step)
                    .unwrap()
                    .len(),
                1
            );
        }
    }
}
