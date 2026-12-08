//! Assignable Project Macros (`M1..M8`) actions,
//! keyboard controls inside the Macros deck (`gk`), and target formatting helpers.
use super::*;
use cadence_core::macros::{MacroBinding, MacroControl, MAX_MACRO_BINDINGS, MAX_PROJECT_MACROS};

impl App {
    pub(super) fn apply_set_macro(&mut self, index: u8, value: f32) -> Result<Outcome> {
        self.commit_macro_value(index, value, false)
    }

    pub(super) fn commit_macro_value(
        &mut self,
        index: u8,
        value: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.commit_macro_value_with_key(
            index,
            value,
            document::CoalesceKey::Macro(index),
            coalesce,
        )
    }

    pub(crate) fn commit_macro_value_with_key(
        &mut self,
        index: u8,
        value: f32,
        key: document::CoalesceKey,
        coalesce: bool,
    ) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        ensure!(
            value.is_finite() && (0.0..=1.0).contains(&value),
            "Macro value must be within 0.0..=1.0 (or 0%..=100%)"
        );
        let name = self
            .doc
            .project()
            .macro_control(index)
            .map_or_else(|| MacroControl::default_name(index), |m| m.name.clone());
        // The written value of a macro that a curve drives is not what is heard: say so.
        let slot = usize::from(index) + 1;
        let label = match self.driven_now(ParamAddress::Macro { index }) {
            Some(driven) => format!(
                "M{slot} {name} written as {:.0}% · {} plays over it (e rides it live)",
                value * 100.0,
                driven.curve,
            ),
            None => format!("M{slot} {name} → {:.0}%", value * 100.0),
        };
        self.commit_coalesced(
            vec![Edit::SetMacroValue { index, value }],
            label,
            key,
            coalesce,
        )
    }

    /// Set a macro by hand, from its dial, its value field or a knob: a macro that a
    /// curve/section drives (or already has a live value) is ridden with a live value,
    /// and any other has its value edited.
    pub(crate) fn set_macro_by_hand(
        &mut self,
        index: u8,
        value: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        let target = ParamAddress::Macro { index };
        if !self.doc.project().is_driven(target) && self.live.live_value(target).is_none() {
            return self.commit_macro_value(index, value, coalesce);
        }
        let name = self
            .doc
            .project()
            .macro_control(index)
            .map_or_else(|| MacroControl::default_name(index), |m| m.name.clone());
        self.ride(
            target,
            &format!("M{} {name}", usize::from(index) + 1),
            value,
        )
    }

    /// Where Project Macro `index` is now: where it is live or driven to if active/driven,
    /// otherwise its written value.
    pub(crate) fn macro_position(&self, index: u8) -> f32 {
        let target = ParamAddress::Macro { index };
        self.live
            .live_value(target)
            .or_else(|| self.driven_now(target).map(|driven| driven.value))
            .or_else(|| self.doc.project().macro_control(index).map(|m| m.value))
            .unwrap_or(0.0)
    }

    pub(super) fn apply_rename_macro(&mut self, index: u8, name: String) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        let trimmed = name.trim().to_string();
        let mut macro_control = self
            .doc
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
        target: ParamAddress,
        min: f32,
        max: f32,
    ) -> Result<Outcome> {
        ensure!(
            usize::from(index) < MAX_PROJECT_MACROS,
            "Macro slot must be 1..={MAX_PROJECT_MACROS}"
        );
        let binding = MacroBinding::new(target, min, max);
        binding.validate()?;
        ensure!(
            !matches!(target, ParamAddress::Macro { .. }),
            "Macro {} cannot bind to another Macro",
            usize::from(index) + 1
        );
        self.doc.project().validate_address(target)?;

        let mut macro_control = self
            .doc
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
            .doc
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
                    self.status = format!("M{} has no bindings", usize::from(index) + 1);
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
        if self.doc.project().macro_control(index).is_none() {
            self.status = format!("Macro {} is already empty", usize::from(index) + 1);
            return Ok(Outcome::default());
        }
        let project = self.doc.project();
        let target = ParamAddress::Macro { index };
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
    pub fn param_is_macro_bound(&self, address: ParamAddress) -> bool {
        self.doc
            .project()
            .macros
            .iter()
            .any(|m| m.bindings.iter().any(|b| b.target == address))
    }

    /// Clamp `self.view_state.macro_binding_cursor` cleanly to the selected macro's bindings.
    pub(crate) fn clamp_macro_binding_cursor(&mut self) {
        self.view_state.macro_cursor = self.view_state.macro_cursor.min(MAX_PROJECT_MACROS - 1);
        let count = self
            .doc
            .project()
            .macro_control(self.view_state.macro_cursor as u8)
            .map_or(0, |m| m.bindings.len());
        self.view_state.macro_binding_cursor =
            self.view_state.macro_binding_cursor.and_then(|idx| {
                if count == 0 {
                    None
                } else {
                    Some(idx.min(count - 1))
                }
            });
    }

    pub(crate) fn step_macro_vertical(&mut self, delta: isize, wrap: bool) {
        self.view_state.macro_cursor = self.view_state.macro_cursor.min(MAX_PROJECT_MACROS - 1);
        let count = self
            .doc
            .project()
            .macro_control(self.view_state.macro_cursor as u8)
            .map_or(0, |m| m.bindings.len());
        if count == 0 {
            self.view_state.macro_binding_cursor = None;
            self.status = self.macro_slot_status(self.view_state.macro_cursor as u8);
            return;
        }
        // Positions: 0 = Dial (`None`), 1..=count = Binding(`i - 1`).
        let total = (count + 1) as isize;
        let cur = match self.view_state.macro_binding_cursor {
            None => 0isize,
            Some(i) => (i + 1).min(count) as isize,
        };
        let next = if wrap {
            (cur + delta).rem_euclid(total) as usize
        } else {
            (cur + delta).clamp(0, total - 1) as usize
        };
        self.view_state.macro_binding_cursor = if next == 0 { None } else { Some(next - 1) };
        self.status = self.macro_slot_status(self.view_state.macro_cursor as u8);
    }

    pub(crate) fn select_macro_slot(&mut self, slot: usize) {
        self.view_state.macro_cursor = slot.min(MAX_PROJECT_MACROS - 1);
        self.view_state.macro_binding_cursor = None;
        self.status = self.macro_slot_status(self.view_state.macro_cursor as u8);
    }

    pub(crate) fn step_macro_slot(&mut self, delta: isize) {
        self.clamp_macro_binding_cursor();
        let next = if delta < 0 {
            self.view_state
                .macro_cursor
                .saturating_sub(delta.unsigned_abs())
        } else {
            (self.view_state.macro_cursor + delta as usize).min(MAX_PROJECT_MACROS - 1)
        };
        self.select_macro_slot(next);
    }

    pub(crate) fn activate_macro_focused(&mut self) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.view_state.macro_cursor as u8;
        if let Some(b_idx) = self.view_state.macro_binding_cursor {
            self.jump_to_macro_binding_target(slot, b_idx)
        } else {
            self.begin_macro_value_input(slot, String::new())
        }
    }

    pub(crate) fn invert_macro_focused(&mut self) -> Option<Result<Outcome>> {
        self.clamp_macro_binding_cursor();
        let slot = self.view_state.macro_cursor as u8;
        self.view_state
            .macro_binding_cursor
            .map(|b_idx| self.invert_macro_binding(slot, b_idx))
    }

    pub(crate) fn delete_or_clear_macro_focused(&mut self) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.view_state.macro_cursor as u8;
        if let Some(b_idx) = self.view_state.macro_binding_cursor {
            let res = self.apply(Action::UnbindMacro {
                index: slot,
                binding: Some(b_idx),
            });
            self.clamp_macro_binding_cursor();
            return res;
        }
        if let Some(mac) = self.doc.project().macro_control(slot) {
            if !mac.bindings.is_empty() {
                self.apply(Action::UnbindMacro {
                    index: slot,
                    binding: None,
                })
            } else {
                self.apply(Action::ClearMacro { index: slot })
            }
        } else {
            self.status = format!("M{} is already empty", usize::from(slot) + 1);
            Ok(Outcome::default())
        }
    }

    pub(crate) fn jump_to_macro_binding_target(
        &mut self,
        index: u8,
        binding_idx: usize,
    ) -> Result<Outcome> {
        let Some(target) = self
            .doc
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
            .doc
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

    /// Direct-manipulate the focused Macro dial (`±1%` fine, `±5%` coarse via SPOT) or binding range (`min`/`max`).
    pub(crate) fn nudge_macro_focused(
        &mut self,
        direction: i8,
        coarse: bool,
        coalesce: bool,
    ) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.view_state.macro_cursor as u8;
        match self.view_state.macro_binding_cursor {
            None => {
                let current = self.macro_position(slot);
                let next = self.param_native_nudge_normalized(
                    ParamAddress::Macro { index: slot },
                    current,
                    i32::from(direction),
                    coarse,
                );
                self.apply_macro_nudge(slot, next, coalesce)
            }
            Some(b_idx) => {
                // Fine (`h`/`l` in `Mode::Edit`) adjusts `min`; coarse (`H`/`L`) adjusts `max`.
                let delta = f32::from(direction) * 0.02;
                self.nudge_macro_binding_bound(slot, b_idx, coarse, delta, coalesce)
            }
        }
    }

    /// Reorder the focused Macro binding row (`J`/`K` in `Mode::Edit`).
    pub(crate) fn reorder_macro_binding(&mut self, delta: isize) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let Some(b_idx) = self.view_state.macro_binding_cursor else {
            return Ok(Outcome::default());
        };
        let slot = self.view_state.macro_cursor as u8;
        let mut mac = self
            .doc
            .project()
            .macro_control(slot)
            .cloned()
            .context("Macro not configured")?;
        let len = mac.bindings.len();
        if len <= 1 {
            return Ok(Outcome::default());
        }
        let next = (b_idx as isize + delta).clamp(0, len.saturating_sub(1) as isize) as usize;
        if next == b_idx {
            return Ok(Outcome::default());
        }
        let item = mac.bindings.remove(b_idx);
        mac.bindings.insert(next, item);
        let label = format!("Moved M{} binding → #{}", usize::from(slot) + 1, next + 1);
        let out = self.commit(vec![Edit::PutMacro { macro_control: mac }], label)?;
        self.view_state.macro_binding_cursor = Some(next);
        Ok(out)
    }

    /// Reset the focused Macro dial (`0%`) or binding range (`0% → 100%`) (`Backspace` in `Mode::Edit`).
    pub(crate) fn reset_macro_focused(&mut self) -> Result<Outcome> {
        self.clamp_macro_binding_cursor();
        let slot = self.view_state.macro_cursor as u8;
        match self.view_state.macro_binding_cursor {
            None => {
                let name = format!("M{}", usize::from(slot) + 1);
                if let Some(released) =
                    self.release_live_value(ParamAddress::Macro { index: slot }, &name)?
                {
                    return Ok(released);
                }
                if self.doc.project().macro_control(slot).is_none() {
                    self.status = format!("{name} is already at 0%");
                    return Ok(Outcome::default());
                }
                self.apply_macro_nudge(slot, 0.0, false)
            }
            Some(b_idx) => {
                let mut mac = self
                    .doc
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

    fn nudge_macro_binding_bound(
        &mut self,
        index: u8,
        binding_idx: usize,
        is_max: bool,
        delta: f32,
        coalesce: bool,
    ) -> Result<Outcome> {
        let mut mac = self
            .doc
            .project()
            .macro_control(index)
            .cloned()
            .context("Macro not configured")?;
        let binding = mac
            .bindings
            .get_mut(binding_idx)
            .context("Macro binding missing")?;
        if is_max {
            binding.max = (((binding.max + delta) * 100.0).round() / 100.0).clamp(0.0, 1.0);
        } else {
            binding.min = (((binding.min + delta) * 100.0).round() / 100.0).clamp(0.0, 1.0);
        }
        let min = binding.min;
        let max = binding.max;
        let target = binding.target;
        let (_, tname) = self.format_macro_target(target);
        let arrow = if binding.is_inverted() { "↓" } else { "→" };
        let label = format!(
            "M{} {tname} range {:.0}% {arrow} {:.0}%",
            usize::from(index) + 1,
            min * 100.0,
            max * 100.0
        );
        self.commit_coalesced(
            vec![Edit::PutMacro { macro_control: mac }],
            label,
            document::CoalesceKey::MacroBinding {
                index,
                binding: binding_idx,
            },
            coalesce,
        )
    }

    fn apply_macro_nudge(&mut self, index: u8, next: f32, repeat: bool) -> Result<Outcome> {
        let rounded = (next * 1000.0).round() / 1000.0;
        self.set_macro_by_hand(index, rounded, repeat)
    }

    pub(crate) fn macro_slot_status(&self, index: u8) -> String {
        if let Some(mac) = self.doc.project().macro_control(index) {
            if let Some(b_idx) = self.view_state.macro_binding_cursor {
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
            let target = ParamAddress::Macro { index };
            let position = match self.driven_now(target) {
                Some(driven) if driven.live => format!(
                    "live {:.0}% over {} · e + Bksp releases",
                    driven.value * 100.0,
                    driven.curve
                ),
                Some(driven) => format!("{:.0}% from {}", driven.value * 100.0, driven.curve),
                None => match self.live.live_value(target) {
                    Some(v) => format!("live {:.0}% · e + Bksp releases", v * 100.0),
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
                "M{} (unassigned) · e edit · & mod · a bind · r rename · Enter exact",
                usize::from(index) + 1
            )
        }
    }
}
