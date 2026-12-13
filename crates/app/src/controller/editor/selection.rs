//! Multi-item marquee / box selection state and atomic multi-note, step-span, and
//! multi-placement mutations across the Pattern and Arrange decks.
use super::*;
use crate::workspace::{MaterialPick, MaterialRange};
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

impl App {
    /// Marquee and anchor belonging to the active Material Rack.
    pub fn pattern_selection(&self) -> &PatternSelection {
        self.editor.workspace.pattern_selection()
    }

    #[inline]
    pub fn has_pattern_multi_selection(&self) -> bool {
        self.editor
            .workspace
            .pattern_selection()
            .has_multi_selection(self.selected_node(), self.scope())
    }

    #[inline]
    pub fn has_pattern_notes_multi_selection(&self) -> bool {
        self.editor
            .workspace
            .pattern_selection()
            .matches_context(self.selected_node(), self.scope())
            && (!self
                .editor
                .workspace
                .pattern_selection()
                .selected_notes
                .is_empty()
                || self.editor.workspace.pattern_selection().note_box.is_some())
    }

    #[inline]
    pub fn has_arrange_multi_selection(&self) -> bool {
        self.arrange_selection().has_multi_selection()
    }

    pub fn arrange_selection(&self) -> &ArrangeSelection {
        self.arrange_ui().selection()
    }

    pub(in crate::controller) fn clear_pattern_multi_selection(&mut self) {
        self.editor.workspace.clear_pattern_selection();
    }

    pub(in crate::controller) fn clear_arrange_multi_selection(&mut self) {
        self.editor.workspace.clear_score_range();
    }

    pub(crate) fn pick_material(&mut self, step: usize, pick: MaterialPick) -> Result<Outcome> {
        self.suspend_follow();
        self.editor
            .workspace
            .pick_material(self.playback.project(), step, pick);
        Ok(Outcome::default())
    }

    pub(crate) fn select_material_range(&mut self, range: MaterialRange) {
        if let Some(message) = self
            .editor
            .workspace
            .select_material_range(self.playback.project(), range)
        {
            self.set_status(message);
        }
    }

    pub(crate) fn select_score_range(&mut self, range: workspace::ScoreRange) {
        let previous = self.selected_node();
        if let Some(count) = self
            .editor
            .workspace
            .select_score_range(self.playback.project(), range)
        {
            self.finish_score_selection(previous);
            self.set_status(format!(
                "Selected {count} placement{}",
                if count == 1 { "" } else { "s" }
            ));
        }
    }

    /// Visually select all notes/steps in the focused Pattern node (`Cmd/Ctrl+A`).
    pub(crate) fn select_all_pattern_visual(&mut self) -> Result<()> {
        self.selected_node().context("Select a node")?;
        self.select_material_range(MaterialRange::All);
        Ok(())
    }

    /// Visually select all placements in the current Arrange view (`Cmd/Ctrl+A`).
    pub(crate) fn select_all_arrange_visual(&mut self) {
        self.select_score_range(workspace::ScoreRange::All);
    }

    /// Build a 2D pitch-filtered `NotesBox` clipboard payload from the active Pattern `Notes` selection.
    pub(crate) fn build_selected_notes_box_clip(
        &mut self,
    ) -> Result<(usize, u8, Vec<CopiedNoteVoice>)> {
        self.selected_node().context("Select a note node")?;
        let len = self.current_length().max(1);
        let selected = self
            .editor
            .workspace
            .pattern_selection()
            .selected_notes
            .clone();
        let (s0, s1) = self
            .editor
            .workspace
            .pattern_selection()
            .note_box
            .map(|(sr, _)| sr)
            .or(self.editor.workspace.pattern_selection().step_range)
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
        let ctx = self.material_context();
        for step in s0..=s1 {
            for v in ctx.voices_at(step) {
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
            .or_else(|| {
                self.editor
                    .workspace
                    .pattern_selection()
                    .note_box
                    .map(|(_, (m0, _))| m0)
            })
            .unwrap_or(60);
        self.editor.workspace.set_paste_anchor(anchor_midi);
        Ok((span, anchor_midi, voices))
    }

    /// Build a multi-lane `Placements` clipboard payload from the active Arrange selection.
    pub(crate) fn build_selected_placements_clip(&self) -> Result<(u32, Vec<CopiedPlacementItem>)> {
        let project = self.project();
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
        app.apply(Action::OpenLocalScope {
            placement: Some(40),
        })
        .unwrap();
        app.apply_pointer_op(MaterialOp::MarqueeSelectPatternNotes {
            start_step: 0,
            end_step: 16,
            min_midi: 0,
            max_midi: 127,
        })
        .unwrap();
        let before = app.revision();
        assert_eq!(
            app.pattern_selection().selected_notes,
            BTreeSet::from([(0, 60), (16, 67)])
        );
        let (_, _, voices) = app.build_selected_notes_box_clip().unwrap();
        assert_eq!(
            voices.iter().map(|v| v.midi).collect::<Vec<_>>(),
            vec![60, 67]
        );
        assert_eq!(app.cursor(), 0);
        assert_eq!(app.revision(), before);
        app.apply(SelectionEdit::Notes {
            delta_step: 1,
            delta_midi: 0,
            operation: GroupOperation::Move,
        })
        .unwrap();
        assert_eq!(
            app.pattern_selection().selected_notes,
            BTreeSet::from([(1, 60), (17, 67)])
        );
        app.apply(SelectionEdit::DeleteMaterial).unwrap();
        for step in [1, 17] {
            assert!(app.notes_at_step_for_edit(step).unwrap().is_empty());
        }
        app.apply(Action::Undo).unwrap();
        for step in [1, 17] {
            assert_eq!(app.notes_at_step_for_edit(step).unwrap().len(), 1);
        }
    }
}
