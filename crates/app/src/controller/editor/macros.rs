//! Assignable Project Macros (`M1..M8`) actions,
//! keyboard controls inside the Macros deck, and target formatting helpers.
use super::*;

impl App {
    /// Whether any Project Macro currently binds `address`.
    pub fn param_is_macro_bound(&self, address: ParamRef) -> bool {
        self.project()
            .macros
            .iter()
            .any(|m| m.bindings.iter().any(|b| b.target == address))
    }

    pub(crate) fn clamp_macro_binding_cursor(&mut self) {
        self.editor
            .workspace
            .repair_macro_focus(self.playback.project());
    }

    pub(crate) fn activate_macro_focused(&mut self) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.macro_ui().slot();
        if let Some(b_idx) = self.macro_ui().binding() {
            self.jump_to_macro_binding_target(slot, b_idx)
        } else {
            self.begin_macro_value_input(slot, String::new())
        }
    }

    pub(crate) fn invert_macro_focused(&mut self) -> Option<Result<Outcome>> {
        self.clamp_macro_binding_cursor();
        let slot = self.macro_ui().slot();
        self.macro_ui()
            .binding()
            .map(|b_idx| self.invert_macro_binding(slot, b_idx))
    }

    pub(crate) fn delete_or_clear_macro_focused(&mut self) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.macro_ui().slot();
        if let Some(b_idx) = self.macro_ui().binding() {
            let res = self.apply(Action::UnbindMacro {
                index: slot,
                binding: Some(b_idx),
            });
            self.clamp_macro_binding_cursor();
            return res;
        }
        if let Some(mac) = self.project().macro_control(slot) {
            if !mac.bindings.is_empty() {
                self.apply(Action::UnbindMacro {
                    index: slot,
                    binding: None,
                })
            } else {
                self.apply(Action::ClearMacro { index: slot })
            }
        } else {
            self.set_status(format!("M{} is already empty", usize::from(slot) + 1));
            Ok(Outcome::default())
        }
    }

    pub(crate) fn jump_to_macro_binding_target(
        &mut self,
        index: u8,
        binding_idx: usize,
    ) -> Result<Outcome> {
        let Some(target) = self
            .project()
            .macro_control(index)
            .and_then(|m| m.bindings.get(binding_idx))
            .map(|b| b.target)
        else {
            return Ok(Outcome::default());
        };
        self.jump_to_param_address(target)?;
        Ok(Outcome::default())
    }

    pub(crate) fn invert_macro_binding(
        &mut self,
        index: u8,
        binding_idx: usize,
    ) -> Result<Outcome> {
        let mut mac = self
            .project()
            .macro_control(index)
            .cloned()
            .context("Macro not configured")?;
        let binding = mac
            .bindings
            .get_mut(binding_idx)
            .context("Macro binding missing")?;
        std::mem::swap(&mut binding.min, &mut binding.max);
        let (_, tname) = self.format_macro_target(binding.target);
        let label = format!(
            "Inverted M{} {tname} ({:.0}% → {:.0}%)",
            usize::from(index) + 1,
            binding.min * 100.0,
            binding.max * 100.0
        );
        self.apply(Write::Project(
            vec![Edit::PutMacro { macro_control: mac }],
            label,
        ))
    }

    /// Reset the focused Macro dial (`0%`) or binding range (`0% → 100%`) (`0` / `Alt+Left-Click`).
    pub(crate) fn reset_macro_focused(&mut self) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.macro_ui().slot();
        match self.macro_ui().binding() {
            None => {
                let name = format!("M{}", usize::from(slot) + 1);
                let target = ParamRef::Macro { index: slot };
                if self.live().live_value(target).is_some() {
                    return self.apply(Action::LiveValue {
                        target,
                        value: None,
                    });
                }
                if self.project().macro_control(slot).is_none() {
                    self.set_status(format!("{name} is already at 0%"));
                    return Ok(Outcome::default());
                }
                self.apply_macro_nudge(slot, 0.0, false)
            }
            Some(b_idx) => {
                let mut mac = self
                    .project()
                    .macro_control(slot)
                    .cloned()
                    .context("Macro not configured")?;
                let binding = mac
                    .bindings
                    .get_mut(b_idx)
                    .context("Macro binding missing")?;
                binding.min = 0.0;
                binding.max = 1.0;
                let (_, tname) = self.format_macro_target(binding.target);
                let label = format!("Reset M{} {tname} range → 0% → 100%", usize::from(slot) + 1);
                self.apply(Write::Project(
                    vec![Edit::PutMacro { macro_control: mac }],
                    label,
                ))
            }
        }
    }

    fn apply_macro_nudge(&mut self, index: u8, next: f32, repeat: bool) -> Result<Outcome> {
        let rounded = (next * 1000.0).round() / 1000.0;
        self.apply(Request::MacroPosition(
            index,
            rounded,
            repeat.then_some(crate::document::CoalesceKey::Macro(index)),
        ))
    }

    pub(crate) fn macro_slot_status(&self, index: u8) -> String {
        if let Some(mac) = self.project().macro_control(index) {
            if let Some(b_idx) = self.macro_ui().binding() {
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
                None => match self.live().live_value(target) {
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
            section: app.project().sections[0].id,
            address: target,
            value: Some(0.4),
        })
        .unwrap();
        assert!(app.project().driver(target).is_none());
        let revision = app.revision();
        app.apply_pointer_op(DragOp::SetMacroValue {
            index: 0,
            value: 0.7,
        })
        .unwrap();
        assert_eq!(app.live().live_value(target), Some(0.7));
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.set_param_normalized_with_key(target, 0.6, None)
            .unwrap();
        assert_eq!(app.live().live_value(target), Some(0.6));
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.begin_macro_value_input(0, String::new()).unwrap();
        app.press_keys([KeyStep::text("85%"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.live().live_value(target), Some(0.85));
        assert_eq!(app.revision(), revision);
        assert_eq!(app.read_param_native(target), Some(0.15));

        app.apply(Action::SetMacro {
            index: 0,
            value: 0.25,
        })
        .unwrap();
        assert_eq!(app.read_param_native(target), Some(0.25));
        assert_eq!(app.live().live_value(target), Some(0.85));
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
        app.apply(Request::MacroPosition(0, 2.0, None)).unwrap();
        assert_eq!(app.read_param_native(target), Some(1.0));
        let revision = app.revision();
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(app.apply(Request::MacroPosition(0, value, None)).is_err());
        }
        assert_eq!(app.revision(), revision);
    }
}
