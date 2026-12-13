//! Momentary performance operations after modal and text capture.
use super::*;
use crate::live_session::MixFlag;

/// Narrow outcome of an Alt-layer live performance keystroke.
pub(in crate::controller) enum LiveKeyOutcome {
    Done,
    Message(String),
    JumpSection(Id),
    ClearLaneFlag(MixFlag),
    ToggleMix(MixTarget, MixFlag),
    Live(LiveOp),
    KeepOverride(Option<Id>),
    KeepMarkedTake,
    ReviewStage,
}

impl Input {
    pub(in crate::controller::editor) fn live_key(
        &mut self,
        project: &Project,
        workspace: &workspace::Workspace,
        key: KeyEvent,
    ) -> Result<LiveKeyOutcome> {
        use crate::commands::performance::LiveVerb as Live;
        if key.kind == KeyEventKind::Repeat {
            return Ok(LiveKeyOutcome::Done);
        }
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        let Some(verb) = Live::resolve(code) else {
            return match code {
                KeyCode::Char(c) => Ok(match self.performance_key(project, c)? {
                    Some(jam::PerformanceKeyOutcome::JumpSection(id)) => {
                        LiveKeyOutcome::JumpSection(id)
                    }
                    Some(jam::PerformanceKeyOutcome::Message(msg)) => LiveKeyOutcome::Message(msg),
                    None => LiveKeyOutcome::Done,
                }),
                _ => Ok(LiveKeyOutcome::Done),
            };
        };
        let every = matches!(key.code,KeyCode::Char(c) if c.is_ascii_uppercase())
            || key.modifiers.contains(KeyModifiers::SHIFT);
        let lane = self.focused_lane().or(workspace.selection().lane());
        Ok(match verb {
            Live::Mute | Live::Solo => {
                let flag = if verb == Live::Mute {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                if every {
                    LiveKeyOutcome::ClearLaneFlag(flag)
                } else if workspace.mixer_canvas_focused() && self.focused_lane().is_none() {
                    LiveKeyOutcome::ToggleMix(MixTarget::Rack(workspace.selection().rack()), flag)
                } else {
                    LiveKeyOutcome::ToggleMix(
                        MixTarget::Lane(lane.context(match flag {
                            MixFlag::Mute => "Name a lane to mute",
                            MixFlag::Solo => "Name a lane to solo",
                        })?),
                        flag,
                    )
                }
            }
            Live::Release if every => LiveKeyOutcome::Live(LiveOp::ReleaseAll { at: None }),
            Live::Keep if every => LiveKeyOutcome::KeepOverride(None),
            Live::Keep if workspace.focused_deck_kind() == Some(DeckKind::Take) => {
                LiveKeyOutcome::KeepMarkedTake
            }
            Live::Keep => LiveKeyOutcome::KeepOverride(Some(lane.context("Name a lane to keep")?)),
            Live::Release => LiveKeyOutcome::Live(LiveOp::Release {
                lane: lane.context("Name a lane to release")?,
                at: None,
            }),
            Live::Stage => LiveKeyOutcome::ReviewStage,
        })
    }
}
