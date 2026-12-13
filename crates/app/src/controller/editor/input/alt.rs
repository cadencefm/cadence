//! Momentary performance operations after modal and text capture.
use super::*;
use crate::live_session::MixFlag;

impl Input {
    pub(in crate::controller::editor) fn live_key(
        &mut self,
        project: &Project,
        workspace: &workspace::Workspace,
        key: KeyEvent,
    ) -> Result<Reply> {
        use crate::commands::performance::LiveVerb as Live;
        if key.kind == KeyEventKind::Repeat {
            return Ok(Reply::Done);
        }
        let code = match key.code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            other => other,
        };
        let Some(verb) = Live::resolve(code) else {
            return match code {
                KeyCode::Char(c) => Ok(self.performance_key(project, c)?.unwrap_or(Reply::Done)),
                _ => Ok(Reply::Done),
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
                    Reply::ClearLaneFlag(flag)
                } else if workspace.mixer_canvas_focused() && self.focused_lane().is_none() {
                    Reply::command(MixTarget::Rack(workspace.selection().rack()).toggle(flag))
                } else {
                    Reply::command(
                        MixTarget::Lane(lane.context(match flag {
                            MixFlag::Mute => "Name a lane to mute",
                            MixFlag::Solo => "Name a lane to solo",
                        })?)
                        .toggle(flag),
                    )
                }
            }
            Live::Release if every => Reply::command(Action::ReleaseAll { at: None }),
            Live::Keep if every => Reply::command(Action::KeepOverride { lane: None }),
            Live::Keep if workspace.focused_deck_kind() == Some(DeckKind::Take) => {
                Reply::KeepMarkedTake
            }
            Live::Keep => Reply::command(Action::KeepOverride {
                lane: Some(lane.context("Name a lane to keep")?),
            }),
            Live::Release => Reply::command(Action::Release {
                lane: lane.context("Name a lane to release")?,
                at: None,
            }),
            Live::Stage => Reply::ReviewStage,
        })
    }
}
