//! Assignable Project Macros (`M1..M8`) actions,
//! keyboard controls inside the Macros deck, and target formatting helpers.
use super::*;
use cadence_core::macros::{MacroBinding, MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};

/// Explicit song edits always write the constant. A hand gesture may ride a driver.
enum MacroEdit {
    Written,
    ByHand(Option<document::CoalesceKey>),
}

impl App {
    pub(super) fn apply_set_macro(&mut self, index: u8, value: f32) -> Result<Outcome> {
        self.edit_macro(index, value, MacroEdit::Written)
    }

    pub(crate) fn set_macro_by_hand(
        &mut self,
        index: u8,
        value: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        let key = coalesce.then_some(document::CoalesceKey::Macro(index));
        self.set_macro_normalized_with_key(index, value, key)
    }

    pub(crate) fn set_macro_normalized_with_key(
        &mut self,
        index: u8,
        value: f32,
        key: Option<document::CoalesceKey>,
    ) -> Result<Outcome> {
        self.edit_macro(index, value, MacroEdit::ByHand(key))
    }

    fn edit_macro(&mut self, index: u8, value: f32, intent: MacroEdit) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        ensure!(value.is_finite(), "Macro value must be finite");
        let target = ParamRef::Macro { index };
        let name = self
            .doc()
            .project()
            .macro_control(index)
            .map_or_else(|| MacroControl::default_name(index), |m| m.name.clone());
        let title = format!("M{} {name}", usize::from(index) + 1);
        let (value, key) = match intent {
            MacroEdit::Written => {
                ensure!(
                    (0.0..=1.0).contains(&value),
                    "Macro value must be within 0.0..=1.0 (or 0%..=100%)"
                );
                (value, None)
            }
            MacroEdit::ByHand(key) => {
                let value = value.clamp(0.0, 1.0);
                if self.driven_target(target).is_some() {
                    return self.ride(target, &title, value);
                }
                (value, key)
            }
        };
        let label = match self.driven_now(target) {
            Some(driven) if driven.live => format!(
                "{title} written as {:.0}% · live at {:.0}%",
                value * 100.0,
                driven.value * 100.0
            ),
            Some(driven) => format!(
                "{title} written as {:.0}% · {} plays over it",
                value * 100.0,
                driven.driver_label,
            ),
            None => format!("{title} → {:.0}%", value * 100.0),
        };
        self.commit_coalesced(
            vec![Edit::SetMacroValue { index, value }],
            label,
            key.unwrap_or(document::CoalesceKey::Macro(index)),
            key.is_some(),
        )
    }

    /// Where Project Macro `index` is now: where it is live or driven to if active/driven,
    /// otherwise its written value.
    pub(crate) fn macro_position(&self, index: u8) -> f32 {
        let target = ParamRef::Macro { index };
        self.session()
            .performance()
            .live_value(target)
            .or_else(|| self.driven_now(target).map(|driven| driven.value))
            .or_else(|| self.doc().project().macro_control(index).map(|m| m.value))
            .unwrap_or(0.0)
    }

    pub(super) fn apply_rename_macro(&mut self, index: u8, name: String) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        let trimmed = name.trim().to_string();
        let mut macro_control = self
            .doc()
            .project()
            .macro_control(index)
            .cloned()
            .unwrap_or_else(|| MacroControl::new(index, trimmed.clone()));
        macro_control.name = trimmed.clone();
        macro_control.validate_self()?;
        let label = format!("Renamed M{} → {trimmed}", usize::from(index) + 1);
        self.commit(vec![Edit::PutMacro { macro_control }], label)
    }

    pub(super) fn apply_bind_macro(
        &mut self,
        index: u8,
        target: ParamRef,
        min: f32,
        max: f32,
    ) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        let binding = MacroBinding::new(target, min, max);
        binding.validate()?;
        self.doc().project().validate_address(target)?;

        let mut macro_control = self
            .doc()
            .project()
            .macro_control(index)
            .cloned()
            .unwrap_or_else(|| MacroControl::new(index, MacroControl::default_name(index)));
        if let Some(existing) = macro_control
            .bindings
            .iter_mut()
            .find(|b| b.target == target)
        {
            existing.min = min;
            existing.max = max;
        } else {
            ensure!(
                macro_control.bindings.len() < MAX_MACRO_BINDINGS,
                "Macro {} already has {MAX_MACRO_BINDINGS} bindings",
                usize::from(index) + 1
            );
            macro_control.bindings.push(binding);
        }
        let (_, target_label) = self.format_macro_target(target);
        let min_display = self.format_param_normalized_value(target, min);
        let max_display = self.format_param_normalized_value(target, max);
        let arrow = if binding.is_inverted() { "↓" } else { "→" };
        let label = format!(
            "Bound M{} {} → {target_label} ({min_display} {arrow} {max_display})",
            usize::from(index) + 1,
            macro_control.name,
        );
        self.commit(vec![Edit::PutMacro { macro_control }], label)
    }

    pub(super) fn apply_unbind_macro(
        &mut self,
        index: u8,
        binding: Option<usize>,
    ) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        let mut macro_control = self
            .doc()
            .project()
            .macro_control(index)
            .cloned()
            .with_context(|| format!("Macro {} is not configured", usize::from(index) + 1))?;
        let label = match binding {
            Some(b_idx) => {
                ensure!(
                    b_idx < macro_control.bindings.len(),
                    "Macro {} has no binding #{}",
                    usize::from(index) + 1,
                    b_idx + 1
                );
                let removed = macro_control.bindings.remove(b_idx);
                let (_, tname) = self.format_macro_target(removed.target);
                format!("Unbound {tname} from M{}", usize::from(index) + 1)
            }
            None => {
                if macro_control.bindings.is_empty() {
                    self.set_status(format!("M{} has no bindings", usize::from(index) + 1));
                    return Ok(Outcome::default());
                }
                macro_control.bindings.clear();
                format!(
                    "Cleared all bindings on M{} {}",
                    usize::from(index) + 1,
                    macro_control.name
                )
            }
        };
        self.commit(vec![Edit::PutMacro { macro_control }], label)
    }

    pub(super) fn apply_clear_macro(&mut self, index: u8) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        if self.doc().project().macro_control(index).is_none() {
            self.set_status(format!("Macro {} is already empty", usize::from(index) + 1));
            return Ok(Outcome::default());
        }
        let project = self.doc().project();
        let target = ParamRef::Macro { index };
        let mut edits: Vec<Edit> = project
            .modulations
            .iter()
            .filter(|m| m.target == target)
            .map(|m| Edit::RemoveModulation { id: m.id })
            .collect();
        let removed_mods = edits.len();
        for section in &project.sections {
            if section.values.iter().any(|(addr, _)| *addr == target) {
                edits.push(Edit::SetSectionValue {
                    section: section.id,
                    address: target,
                    value: None,
                });
            }
        }
        for instance in &project.instances {
            if instance.values.iter().any(|(addr, _)| *addr == target) {
                edits.push(Edit::SetInstanceValue {
                    instance: instance.id,
                    address: target,
                    value: None,
                });
            }
        }
        edits.push(Edit::RemoveMacro { index });
        let label = if removed_mods > 0 {
            format!(
                "Cleared M{} (unlinked {removed_mods} modulation{})",
                usize::from(index) + 1,
                if removed_mods == 1 { "" } else { "s" }
            )
        } else {
            format!("Cleared M{}", usize::from(index) + 1)
        };
        self.commit(edits, label)
    }

    /// Whether any Project Macro currently binds `address`.
    pub fn param_is_macro_bound(&self, address: ParamRef) -> bool {
        self.doc()
            .project()
            .macros
            .iter()
            .any(|m| m.bindings.iter().any(|b| b.target == address))
    }

    pub(crate) fn clamp_macro_binding_cursor(&mut self) {
        let owners = self.owners();
        owners.workspace.repair_macro_focus(owners.doc.project());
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
            let res = self.apply_unbind_macro(slot, Some(b_idx));
            self.clamp_macro_binding_cursor();
            return res;
        }
        if let Some(mac) = self.doc().project().macro_control(slot) {
            if !mac.bindings.is_empty() {
                self.apply_unbind_macro(slot, None)
            } else {
                self.apply_clear_macro(slot)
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
            .doc()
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
            .doc()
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
        self.commit(vec![Edit::PutMacro { macro_control: mac }], label)
    }

    /// Reset the focused Macro dial (`0%`) or binding range (`0% → 100%`) (`0` / `Alt+Left-Click`).
    pub(crate) fn reset_macro_focused(&mut self) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.macro_ui().slot();
        match self.macro_ui().binding() {
            None => {
                let name = format!("M{}", usize::from(slot) + 1);
                if let Some(released) =
                    self.release_live_value(ParamRef::Macro { index: slot }, &name)?
                {
                    return Ok(released);
                }
                if self.doc().project().macro_control(slot).is_none() {
                    self.set_status(format!("{name} is already at 0%"));
                    return Ok(Outcome::default());
                }
                self.apply_macro_nudge(slot, 0.0, false)
            }
            Some(b_idx) => {
                let mut mac = self
                    .doc()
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
                self.commit(vec![Edit::PutMacro { macro_control: mac }], label)
            }
        }
    }

    fn apply_macro_nudge(&mut self, index: u8, next: f32, repeat: bool) -> Result<Outcome> {
        let rounded = (next * 1000.0).round() / 1000.0;
        self.set_macro_by_hand(index, rounded, repeat)
    }

    pub(crate) fn macro_slot_status(&self, index: u8) -> String {
        if let Some(mac) = self.doc().project().macro_control(index) {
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
                None => match self.session().performance().live_value(target) {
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
        assert_eq!(app.session().performance().live_value(target), Some(0.7));
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.set_param_normalized_with_key(target, 0.6, None)
            .unwrap();
        assert_eq!(app.session().performance().live_value(target), Some(0.6));
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        app.begin_macro_value_input(0, String::new()).unwrap();
        app.press_keys([KeyStep::text("85%"), KeyStep::stroke("Enter")])
            .unwrap();
        assert_eq!(app.session().performance().live_value(target), Some(0.85));
        assert_eq!(app.revision(), revision);
        assert_eq!(app.read_param_native(target), Some(0.15));

        app.apply(Action::SetMacro {
            index: 0,
            value: 0.25,
        })
        .unwrap();
        assert_eq!(app.read_param_native(target), Some(0.25));
        assert_eq!(app.session().performance().live_value(target), Some(0.85));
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
        app.set_macro_normalized_with_key(0, 2.0, None).unwrap();
        assert_eq!(app.read_param_native(target), Some(1.0));
        let revision = app.revision();
        for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(app.set_macro_normalized_with_key(0, value, None).is_err());
        }
        assert_eq!(app.revision(), revision);
    }
}
