//! Projection, miniature dependency-graph preview, control-target diagnostics, and shortcut tests for `Draft`.
use super::form::{
    DraftCandidate, DraftField, DraftFieldView, DraftView, INLINE_SIDE_PLACEHOLDER_ID,
};
use super::pattern::Draft;
use crate::ChainSite;
use anyhow::{ensure, Context, Result};
use cadence_core::material::{Id, Node, NodeBody, NodeType, NodeValue, Project, MAX_NODES};
use cadence_core::music::note_name;
use cadence_core::params::{resolve_control_for_rack, ControlResolveError};
use std::collections::{HashSet, VecDeque};

impl Draft {
    pub fn view(&self, project: &Project) -> DraftView {
        let fields = self
            .fields()
            .into_iter()
            .map(|field| DraftFieldView {
                label: field.label().into(),
                value: self.field_value(project, field),
                active: field == self.field,
            })
            .collect();
        let candidates = if self.field.is_reference() {
            self.references(project, self.field)
        } else {
            self.field
                .material_options()
                .iter()
                .map(|option| DraftCandidate {
                    id: None,
                    key: Some(option.key),
                    label: option.label.into(),
                    detail: option.detail.into(),
                })
                .collect()
        };
        let selected = if self.field.is_reference() {
            let current = self.reference(self.field);
            candidates.iter().position(|c| c.id == current)
        } else {
            self.selected_option(self.field).map(|(index, _)| index)
        };
        let (mut summary, mut preview) =
            match self
                .candidate_body(project)
                .and_then(|(body, inline_sides)| {
                    let (temporary, root) =
                        preview_project(project, &body, &inline_sides, self.target)?;
                    let kind = temporary.node_type(root)?;
                    let period = temporary.node_period(root)?;
                    let steps = temporary
                        .preview_node(root, 0, 8)?
                        .into_iter()
                        .map(|sample| format_preview(&temporary, &sample.value))
                        .collect::<Vec<_>>();
                    let scope_note = if self.wrap.is_some() {
                        "inline 1-pointer transform"
                    } else if self.requires_bank_name(project) {
                        "named Bank node"
                    } else if self.allows_unnamed(project) && self.name.trim().is_empty() {
                        "inline unnamed node"
                    } else {
                        "retained node"
                    };
                    Ok((
                        format!("{} · {period}-step repeat · {scope_note}", type_label(kind)),
                        vec![format!("Steps 1–8: {}", steps.join("  "))],
                    ))
                }) {
                Ok(value) => value,
                Err(_) => (
                    if self.derived {
                        "Choose compatible inputs to preview the retained result"
                    } else {
                        "Choose a kind, name and parameters"
                    }
                    .into(),
                    Vec::new(),
                ),
            };
        if self.field == DraftField::Name && self.requires_bank_name(project) {
            summary = "Unattached Bank nodes need a name so they aren't collected at 0 pointers · Enter / Cmd/Ctrl+Enter accepts default".into();
        } else if self.field == DraftField::Name && self.allows_unnamed(project) {
            summary = "Leave blank to keep inline (unnamed) or enter a name to show in Bank".into();
        } else if self.field == DraftField::ControlTarget {
            if let Some(diag) = self.control_target_diagnostic(project) {
                summary = diag;
            } else {
                summary = "Control name resolves on lane's Rack: panel pins → Rack → unique module → Module.param".into();
            }
            if let Some(pins_hint) = self.control_target_pins_hint(project) {
                preview.push(pins_hint);
            }
        }
        if self.field.is_reference() && candidates.is_empty() {
            summary = if self.input.query.is_empty() {
                format!(
                    "No compatible {}. Esc returns to create material first.",
                    self.field.label().to_lowercase()
                )
            } else {
                "No matching sources. Esc clears the filter; choose only a visible result.".into()
            };
        }
        DraftView {
            title: if let Some((_, input, reader)) = &self.wrap {
                format!(
                    "ADD TRANSFORM · {reader} ← {}",
                    project
                        .node(*input)
                        .map_or_else(|| "?".to_string(), |n| n.display_name())
                )
            } else if self.target.is_some() {
                if self.derived {
                    "EDIT DERIVATION"
                } else {
                    "EDIT NODE"
                }
                .into()
            } else if self.derived {
                "DERIVE NODE".into()
            } else {
                "NEW NODE".into()
            },
            fields,
            field: self.field,
            field_label: self.field.label().into(),
            input: self.field.pattern_input_kind(),
            text: self.text().unwrap_or("").into(),
            replace_on_type: self.input.replace_on_type,
            query: self.input.query.clone(),
            searching: self.input.searching,
            candidates,
            selected,
            scroll_offset: None,
            summary,
            preview,
            error: self.input.error.clone(),
            can_commit: true,
        }
    }

    fn wrap_rack<'a>(&self, project: &'a Project) -> Option<&'a cadence_core::mixer::Rack> {
        let (site, ..) = self.wrap.as_ref()?;
        let lane_id = match *site {
            ChainSite::Placement(pid) => project.block(pid, None).map(|b| b.lane),
            ChainSite::Launch { lane, .. } => Some(lane),
            ChainSite::Node(_) => None,
        }?;
        let lane = project.lane(lane_id)?;
        project.voice_rack(lane.rack)
    }

    fn control_target_diagnostic(&self, project: &Project) -> Option<String> {
        let rack_obj = self.wrap_rack(project)?;
        let patch = rack_obj.voice_patch()?;
        let raw = self.transform.control_target.trim();
        if raw.is_empty() {
            return Some(format!(
                "Enter a pin or parameter name on {} (e.g. cutoff, resonance, Module.param)",
                rack_obj.name
            ));
        }
        match resolve_control_for_rack(raw, patch) {
            Ok(vp) => Some(format!(
                "Resolves on {} → {}",
                rack_obj.name,
                crate::links_ui::format_voice_param_short(project, rack_obj.id, vp)
            )),
            Err(ControlResolveError::Ambiguous(matches)) => Some(format!(
                "Ambiguous on {} ({}) — qualify as Module.param",
                rack_obj.name,
                matches.join(", ")
            )),
            Err(ControlResolveError::NotFound) => Some(format!(
                "No match for '{raw}' on {} (ignored unless another lane's Rack matches)",
                rack_obj.name
            )),
        }
    }

    fn control_target_pins_hint(&self, project: &Project) -> Option<String> {
        let rack_obj = self.wrap_rack(project)?;
        let patch = rack_obj.voice_patch()?;
        let mut names: Vec<String> = patch
            .panel_pins
            .iter()
            .filter(|pin| patch.supports_automatable_param(pin.target))
            .map(|pin| pin.display_label().to_string())
            .take(6)
            .collect();
        if names.is_empty() {
            names.extend(
                cadence_core::rack::RackParam::ALL
                    .iter()
                    .map(|p| p.name().to_string()),
            );
        }
        (!names.is_empty()).then(|| format!("{} pins: {}", rack_obj.name, names.join(", ")))
    }

    fn field_value(&self, project: &Project, field: DraftField) -> String {
        if let Some((_, selected)) = self.selected_option(field) {
            return selected.label.into();
        }
        if let Some(text) = self.text_for_field(field) {
            if field == DraftField::Name && text.trim().is_empty() {
                if self.names_itself() {
                    return "automatic".into();
                }
                if self.allows_unnamed(project) {
                    return "inline (unnamed)".into();
                }
            }
            return text.into();
        }
        match field {
            DraftField::GateSource => self.links.gate_source.map_or_else(
                || "None (keep source)".into(),
                |id| {
                    project
                        .node(id)
                        .map_or_else(|| format!("Missing #{id}"), |n| n.display_name())
                },
            ),
            DraftField::ExtraNodes => {
                if self.links.extra_nodes.is_empty() {
                    "None (2 nodes)".into()
                } else {
                    self.links
                        .extra_nodes
                        .iter()
                        .map(|&id| {
                            project
                                .node(id)
                                .map_or_else(|| format!("#{id}"), |n| n.display_name())
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            }
            reference => self.reference(reference).map_or_else(
                || "Choose…".into(),
                |id| {
                    if id == INLINE_SIDE_PLACEHOLDER_ID {
                        "+ New inline curve".into()
                    } else {
                        project
                            .node(id)
                            .map_or_else(|| format!("Missing #{id}"), |n| n.display_name())
                    }
                },
            ),
        }
    }
}

pub(super) fn type_label(kind: NodeType) -> &'static str {
    crate::node_type_label(kind)
}

/// Build only the draft's needed source graph, with no instrument, mixer,
/// timeline compilation or asset preparation. Canonical core evaluation supplies
/// the miniature result instead of a second implementation of musical semantics.
pub(super) fn preview_project(
    project: &Project,
    body: &NodeBody,
    inline_sides: &[(usize, NodeBody)],
    target: Option<Id>,
) -> Result<(Project, Id)> {
    let mut preview = Project::empty();
    preview.root_midi = project.root_midi;
    preview.scale = project.scale.clone();
    let mut needed = HashSet::new();
    let mut pending = VecDeque::new();
    for id in body.sources() {
        if id != INLINE_SIDE_PLACEHOLDER_ID {
            pending.push_back(id);
        }
    }
    while let Some(id) = pending.pop_front() {
        ensure!(Some(id) != target, "A derivation cannot depend on itself");
        if needed.insert(id) {
            ensure!(
                needed.len() <= MAX_NODES,
                "Draft source graph exceeds bounds"
            );
            let source = project.node(id).context("A draft source was removed")?;
            pending.extend(source.body.sources());
            preview.nodes.push(source.clone());
        }
    }
    let next_synth_id = |used: &mut HashSet<Id>| -> Result<Id> {
        let id = (1..=MAX_NODES as u64 + 16)
            .find(|id| !used.contains(id) && Some(*id) != target)
            .context("Draft node ID space exhausted")?;
        used.insert(id);
        Ok(id)
    };
    let mut patched_body = body.clone();
    if !inline_sides.is_empty() {
        if let NodeBody::Apply { side, .. } = &mut patched_body {
            for (idx, side_body) in inline_sides {
                let side_id = next_synth_id(&mut needed)?;
                preview.nodes.push(Node::new(side_id, side_body.clone()));
                if let Some(slot) = side.get_mut(*idx) {
                    *slot = side_id;
                }
            }
        }
    }
    let root = match target {
        Some(id) => id,
        None => next_synth_id(&mut needed)?,
    };
    preview
        .nodes
        .push(Node::named(root, "Draft result", patched_body));
    Ok((preview, root))
}

fn format_preview(project: &Project, value: &NodeValue) -> String {
    match value {
        NodeValue::Notes(events) if !events.is_empty() => {
            let ev = &events[0];
            let mut label = note_name(project.midi_of(ev.pitch));
            if !ev.chord.is_empty() {
                label.push_str(&format!("+{}", ev.chord.len()));
            }
            if events.len() > 1 {
                label.push_str(&format!("…×{}", events.len()));
            } else if ev.retrigger > 1 {
                label.push_str(&format!("×{}", ev.retrigger));
            }
            label
        }
        NodeValue::Rhythm(true) => "x".into(),
        NodeValue::Value(v) if v.fract() == 0.0 => format!("{v:+.0}"),
        NodeValue::Value(v) => format!("{v:.2}"),
        _ => "·".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_material_option_round_trips_from_row_and_shortcut_to_the_selected_payload() {
        use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
        let project = Project::demo();
        for field in DraftField::ALL {
            let options = field.material_options();
            if options.is_empty() {
                continue;
            }
            let mut draft = Draft::new_node();
            draft.field = field;
            for (index, option) in options.iter().enumerate() {
                assert!(draft.select_candidate_row(&project, index));
                let projection = draft.view(&project);
                assert_eq!(
                    projection.selected,
                    Some(index),
                    "{field:?}: {}",
                    option.label
                );
                assert_eq!(
                    projection.candidates[index].label,
                    draft.field_value(&project, field)
                );
                assert!(option.value.selected_in(&draft));
                let mut shortcut = Draft::new_node();
                shortcut.field = field;
                shortcut.handle_key(
                    &project,
                    KeyEvent::new(KeyCode::Char(option.key), KeyModifiers::NONE),
                );
                assert!(
                    option.value.selected_in(&shortcut),
                    "{field:?}: {}",
                    option.label
                );
            }
            let before = draft.clone();
            assert!(!draft.select_candidate_row(&project, options.len()));
            assert_eq!(draft, before);
        }
    }

    #[test]
    fn node_draft_choice_shortcuts_never_collide_with_navigation_or_each_other() {
        // Reserved choice navigation keys matched before shortcut lookup in `Draft::handle_key`.
        const RESERVED: [char; 3] = ['j', 'k', '/'];
        let mut total_shortcuts = 0usize;
        for field in DraftField::ALL {
            let mut seen = HashSet::new();
            for option in field.material_options() {
                let key = option.key;
                let label = option.label;
                let lower = key.to_ascii_lowercase();
                assert_eq!(
                    key, lower,
                    "{field:?} candidate '{label}' shortcut '{key}' must be lowercase"
                );
                assert!(
                    !RESERVED.contains(&lower),
                    "{field:?} candidate '{label}' shortcut '{key}' collides with {RESERVED:?}"
                );
                assert!(
                    seen.insert(lower),
                    "{field:?} has duplicate choice shortcut '{key}' (on '{label}')"
                );
                total_shortcuts += 1;
            }
        }
        assert!(
            total_shortcuts >= 30,
            "expected at least 30 node draft choice shortcuts across DraftField::ALL, got {total_shortcuts}"
        );
    }
}
