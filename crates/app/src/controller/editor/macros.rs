//! Resolve the focused macro or one of its parameter bindings.
use super::*;
impl Editor {
    pub(in crate::controller) fn macro_verb(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        verb: commands::TargetVerb,
    ) -> Result<Reply> {
        use commands::TargetVerb::*;
        let workspace = self.workspace();
        let parameters = Parameters::for_edit(playback, assets, workspace.arrange().step);
        let index = workspace.macros().slot();
        let binding = workspace.macros().binding();
        let slot = parameters.project().macro_control(index);
        let param = ParamRef::Macro { index };
        Ok(match verb {
            ComposeOrCreate => return self.open_macro_bind_picker(parameters, index),
            RenameOrProperties => {
                Reply::command(StudioCommand::RenameEntity(EntityRef::Macro(index)))
            }
            DeleteContainer => Reply::command(Action::ClearMacro { index }),
            DeleteOrClear if binding.is_some() || slot.is_some_and(|m| !m.bindings.is_empty()) => {
                Reply::command(Action::UnbindMacro { index, binding })
            }
            DeleteOrClear if slot.is_some() => Reply::command(Action::ClearMacro { index }),
            DeleteOrClear => Reply::Message(format!("M{} is already empty", index + 1)),
            ActivateOrOpen | ExactValueEntry => {
                if let Some(binding) = binding {
                    let target = slot
                        .and_then(|m| m.bindings.get(binding))
                        .context("Macro binding missing")?
                        .target;
                    return links::follow_parameter(playback.document(), target);
                } else {
                    Reply::OpenParameter(param)
                }
            }
            MuteOrBypass | ResetDefault if binding.is_some() => parameters.macro_range(
                index,
                binding.context("Select a binding")?,
                verb == ResetDefault,
            )?,
            ResetDefault if parameters.live_value(param).is_some() => {
                Reply::command(Action::LiveValue {
                    target: param,
                    value: None,
                })
            }
            ResetDefault if slot.is_none() => {
                Reply::Message(format!("M{} is already at 0%", index + 1))
            }
            ResetDefault => Reply::command(Action::SetMacro { index, value: 0.0 }),
            _ => Reply::Done,
        })
    }
}

impl Parameters<'_> {
    pub(in crate::controller) fn macro_range(
        &self,
        index: u8,
        binding: usize,
        reset: bool,
    ) -> Result<Reply> {
        let b = self
            .project()
            .macro_control(index)
            .and_then(|m| m.bindings.get(binding))
            .context("Macro binding missing")?;
        let (min, max) = if reset { (0.0, 1.0) } else { (b.max, b.min) };
        Ok(Reply::command(Action::BindMacro {
            index,
            target: b.target,
            min,
            max,
        }))
    }

    pub(crate) fn macro_slot_status(&self, index: u8, selected: Option<usize>) -> String {
        if let Some(mac) = self.project().macro_control(index) {
            if let Some(b_idx) = selected {
                if let Some(b) = mac.bindings.get(b_idx) {
                    let (_, tname) = self.format_macro_target(b.target);
                    return format!(
                        "M{} binding #{}/{} · {tname} ({:.0}% → {:.0}%)",
                        usize::from(index) + 1,
                        b_idx + 1,
                        mac.bindings.len(),
                        b.min * 100.0,
                        b.max * 100.0
                    );
                }
            }
            // What is heard: a live value, the curve's value now, or the written value.
            let target = ParamRef::Macro { index };
            let position = match self.driven_now(target) {
                Some(driven) if driven.live => {
                    format!(
                        "live {:.0}% over {}",
                        driven.value * 100.0,
                        driven.driver_label
                    )
                }
                Some(driven) => {
                    format!("{:.0}% from {}", driven.value * 100.0, driven.driver_label)
                }
                None => match self.live_value(target) {
                    Some(v) => format!("live {:.0}%", v * 100.0),
                    None => format!("{:.0}%", mac.value * 100.0),
                },
            };
            format!(
                "M{} {} · {position} · {} binding{}",
                usize::from(index) + 1,
                mac.name,
                mac.bindings.len(),
                if mac.bindings.len() == 1 { "" } else { "s" }
            )
        } else {
            format!(
                "M{} (unassigned) · bind a parameter to control it here",
                usize::from(index) + 1
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointer::DragOp;

    #[test]
    fn pinned_macro_gestures_ride_while_explicit_song_edits_write_the_base() {
        let mut app = App::new_in_memory(Project::demo(), "pinned-macro.json".into()).unwrap();
        let target = ParamRef::Macro { index: 0 };
        app.apply(Action::SetMacro {
            index: 0,
            value: 0.15,
        })
        .unwrap();
        app.apply(Action::SetSectionValue {
            section: app.document().project().sections[0].id,
            address: target,
            value: Some(0.4),
        })
        .unwrap();
        assert!(app.document().project().driver(target).is_none());
        let revision = app.document().revision();
        app.apply(DragOp::SetMacroValue {
            index: 0,
            value: 0.7,
        })
        .unwrap();
        assert_eq!(app.playback().performance().live_value(target), Some(0.7));
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.apply(crate::HandGesture::Position(target, 0.6))
            .unwrap();
        assert_eq!(app.playback().performance().live_value(target), Some(0.6));
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.apply(crate::pointer::ControlOp::OpenParamValueInput {
            address: crate::ParamRef::Macro { index: 0 },
        })
        .unwrap();
        app.press_keys([KeyStep::text("85%"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.playback().performance().live_value(target), Some(0.85));
        assert_eq!(app.document().revision(), revision);
        assert_eq!(app.parameters().read_param_native(target), Some(0.15));

        app.apply(Action::SetMacro {
            index: 0,
            value: 0.25,
        })
        .unwrap();
        assert_eq!(app.parameters().read_param_native(target), Some(0.25));
        assert_eq!(app.playback().performance().live_value(target), Some(0.85));
    }

    #[test]
    fn macro_dial_clamps_finite_gestures_and_rejects_nonfinite_input() {
        let mut app = App::new_in_memory(Project::demo(), "dial.json".into()).unwrap();
        let target = ParamRef::Macro { index: 0 };
        assert!(app
            .apply(Action::SetMacro {
                index: 0,
                value: 2.0
            })
            .is_err());
        app.apply(crate::HandGesture::Position(
            crate::ParamRef::Macro { index: 0 },
            2.0,
        ))
        .unwrap();
        assert_eq!(app.parameters().read_param_native(target), Some(1.0));
        let revision = app.document().revision();
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(app
                .apply(crate::HandGesture::Position(
                    crate::ParamRef::Macro { index: 0 },
                    value
                ))
                .is_err());
        }
        assert_eq!(app.document().revision(), revision);
    }
}
