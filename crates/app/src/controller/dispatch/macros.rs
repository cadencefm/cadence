//! Authored and performed macro edits.
use super::*;
use cadence_core::macros::{MacroBinding, MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};

/// Explicit song edits always write the constant. A hand gesture may ride a driver.
pub(super) enum MacroEdit {
    Written,
    ByHand(Option<document::CoalesceKey>),
}

impl App {
    pub(super) fn edit_macro(
        &mut self,
        index: u8,
        value: f32,
        intent: MacroEdit,
    ) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        ensure!(value.is_finite(), "Macro value must be finite");
        let target = ParamRef::Macro { index };
        let name = self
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
        self.live()
            .live_value(target)
            .or_else(|| self.driven_now(target).map(|driven| driven.value))
            .or_else(|| self.project().macro_control(index).map(|m| m.value))
            .unwrap_or(0.0)
    }

    pub(super) fn apply_rename_macro(&mut self, index: u8, name: String) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        let trimmed = name.trim().to_string();
        let mut macro_control = self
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
        self.project().validate_address(target)?;

        let mut macro_control = self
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
        if self.project().macro_control(index).is_none() {
            self.set_status(format!("Macro {} is already empty", usize::from(index) + 1));
            return Ok(Outcome::default());
        }
        let project = self.project();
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
}
