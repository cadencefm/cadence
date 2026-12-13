//! Resolve the focused macro or one of its parameter bindings.
use super::*;
/// Narrow outcome of resolving a target verb on the Macros deck.
pub(in crate::controller) enum MacroVerbOutcome {
    Done,
    Message(String),
    RenameMacro(u8),
    OpenParameter(ParamRef),
    Follow(links::ParamFollow),
    Author(ParamOp),
    ClearLiveValue(ParamRef),
}

impl Editor {
    pub(in crate::controller) fn macro_verb(
        &mut self,
        playback: &Playback,
        assets: &AssetCatalogs,
        verb: commands::TargetVerb,
    ) -> Result<MacroVerbOutcome> {
        use commands::TargetVerb::*;
        let workspace = self.workspace();
        let parameters = Parameters::for_edit(playback, assets, workspace.arrange().step);
        let index = workspace.macros().slot();
        let binding = workspace.macros().binding();
        let slot = parameters.project().macro_control(index);
        let param = ParamRef::Macro { index };
        Ok(match verb {
            ComposeOrCreate => {
                MacroVerbOutcome::Message(self.open_macro_bind_picker(parameters, index)?)
            }
            RenameOrProperties => MacroVerbOutcome::RenameMacro(index),
            DeleteContainer => MacroVerbOutcome::Author(ParamOp::ClearMacro { index }),
            DeleteOrClear if binding.is_some() || slot.is_some_and(|m| !m.bindings.is_empty()) => {
                MacroVerbOutcome::Author(ParamOp::UnbindMacro { index, binding })
            }
            DeleteOrClear if slot.is_some() => {
                MacroVerbOutcome::Author(ParamOp::ClearMacro { index })
            }
            DeleteOrClear => MacroVerbOutcome::Message(format!("M{} is already empty", index + 1)),
            ActivateOrOpen | ExactValueEntry => {
                if let Some(binding) = binding {
                    let target = slot
                        .and_then(|m| m.bindings.get(binding))
                        .context("Macro binding missing")?
                        .target;
                    MacroVerbOutcome::Follow(links::follow_parameter(playback.document(), target)?)
                } else {
                    MacroVerbOutcome::OpenParameter(param)
                }
            }
            MuteOrBypass | ResetDefault if binding.is_some() => {
                MacroVerbOutcome::Author(parameters.macro_range(
                    index,
                    binding.context("Select a binding")?,
                    verb == ResetDefault,
                )?)
            }
            ResetDefault if parameters.live_value(param).is_some() => {
                MacroVerbOutcome::ClearLiveValue(param)
            }
            ResetDefault if slot.is_none() => {
                MacroVerbOutcome::Message(format!("M{} is already at 0%", index + 1))
            }
            ResetDefault => MacroVerbOutcome::Author(ParamOp::SetMacro { index, value: 0.0 }),
            _ => MacroVerbOutcome::Done,
        })
    }
}

impl Parameters<'_> {
    pub(in crate::controller) fn macro_range(
        &self,
        index: u8,
        binding: usize,
        reset: bool,
    ) -> Result<ParamOp> {
        let b = self
            .project()
            .macro_control(index)
            .and_then(|m| m.bindings.get(binding))
            .context("Macro binding missing")?;
        let (min, max) = if reset { (0.0, 1.0) } else { (b.max, b.min) };
        Ok(ParamOp::BindMacro {
            index,
            target: b.target,
            min,
            max,
        })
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
        app.author(crate::ParamOp::SetMacro {
            index: 0,
            value: 0.15,
        })
        .unwrap();
        app.author(crate::ScoreEdit::SetSectionValue {
            section: app.document().project().sections[0].id,
            address: target,
            value: Some(0.4),
        })
        .unwrap();
        assert!(app.document().project().driver(target).is_none());
        let revision = app.document().revision();
        app.pointer_drag(DragOp::SetMacroValue {
            index: 0,
            value: 0.7,
        })
        .unwrap();
        assert_eq!(app.playback().performance().live_value(target), Some(0.7));
        app.live(crate::LiveOp::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.author(crate::HandGesture::Position(target, 0.6))
            .unwrap();
        assert_eq!(app.playback().performance().live_value(target), Some(0.6));
        app.live(crate::LiveOp::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.pointer_control(crate::pointer::ControlOp::OpenParamValueInput {
            address: crate::ParamRef::Macro { index: 0 },
        })
        .unwrap();
        app.press_keys([KeyStep::text("85%"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.playback().performance().live_value(target), Some(0.85));
        assert_eq!(app.document().revision(), revision);
        assert_eq!(app.parameters().read_param_native(target), Some(0.15));

        app.author(crate::ParamOp::SetMacro {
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
            .author(crate::ParamOp::SetMacro {
                index: 0,
                value: 2.0
            })
            .is_err());
        app.author(crate::HandGesture::Position(
            crate::ParamRef::Macro { index: 0 },
            2.0,
        ))
        .unwrap();
        assert_eq!(app.parameters().read_param_native(target), Some(1.0));
        let revision = app.document().revision();
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(app
                .author(crate::HandGesture::Position(
                    crate::ParamRef::Macro { index: 0 },
                    value
                ))
                .is_err());
        }
        assert_eq!(app.document().revision(), revision);
    }
}

// ─── Macro Binding Picker ────────────────────────────────────────────────────
mod macro_pickers {
    use crate::controller::editor::picker::{Pick, Picker};
    use crate::*;
    use cadence_core::macros::{MacroControl, MAX_MACRO_BINDINGS};

    impl crate::Editor {
        pub(in crate::controller) fn open_macro_bind_picker(
            &mut self,
            params: Parameters<'_>,
            slot: u8,
        ) -> Result<String> {
            let project = params.project();
            let existing_bindings: Vec<ParamRef> = project
                .macro_control(slot)
                .map(|m| m.bindings.iter().map(|b| b.target).collect())
                .unwrap_or_default();
            ensure!(
                existing_bindings.len() < MAX_MACRO_BINDINGS,
                "Macro M{} already has the maximum {MAX_MACRO_BINDINGS} bindings",
                usize::from(slot) + 1
            );
            let all = params.all_bindable_macro_targets();
            ensure!(
                !all.is_empty(),
                "No bindable parameters exist in this project yet"
            );
            let mname = project
                .macro_control(slot)
                .map_or_else(|| MacroControl::default_name(slot), |m| m.name.clone());
            let rows = all.into_iter().map(|(addr, name, cur)| {
                let detail = if existing_bindings.contains(&addr) {
                    format!("{cur} · [bound]")
                } else {
                    cur
                };
                (addr, name, detail)
            });
            Ok(self.open_picker(Picker::choices(
                format!("BIND TARGET → M{} {mname}", usize::from(slot) + 1),
                "No binding added",
                rows,
                None,
                |target| {
                    Pick::action(ParamOp::BindMacro {
                        index: slot,
                        target,
                        min: 0.0,
                        max: 1.0,
                    })
                },
            )))
        }
    }
}
