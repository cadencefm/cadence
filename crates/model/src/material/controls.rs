//! Per-note controls, read statically: which parameters a lane's chains lock per note, and
//! the warnings for control stages that cannot resolve.
use crate::material::{Id, Lane, NodeBody, Project, TransformOp};
use crate::params::ParamRef;
use cadence_sound::control::{
    resolve_control_for_rack, ControlResolveError, InstrumentParam, MAX_NOTE_CONTROLS,
};
use cadence_sound::mixer::Rack;

/// Structured diagnostic category emitted by [`Project::check_control_warnings`] for non-bypassed
/// `TransformOp::Control` stages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlWarningKind {
    DuplicateTarget { resolved: String },
    ExceedsMaxControls { limit: usize },
    Unresolved,
    Ambiguous { matches: Vec<String> },
}

/// One structured diagnostic record returned by [`Project::check_control_warnings`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlWarning {
    pub lane_id: Id,
    pub lane_name: String,
    pub node_id: Option<Id>,
    pub node_name: Option<String>,
    pub rack_id: Id,
    pub rack_name: String,
    pub target: Option<String>,
    pub kind: ControlWarningKind,
    pub message: String,
}

impl std::fmt::Display for ControlWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl Project {
    pub fn active_override_scopes(&self) -> Vec<Option<super::NodeOverrideScope>> {
        let mut scopes: Vec<Option<super::NodeOverrideScope>> = vec![None];
        for sec in &self.sections {
            if !sec.node_overrides.is_empty() {
                scopes.push(Some(super::NodeOverrideScope::Section(sec.id)));
            }
        }
        for inst in &self.instances {
            if !inst.node_overrides.is_empty() {
                scopes.push(Some(super::NodeOverrideScope::Instance(inst.id)));
            }
        }
        scopes
    }

    pub fn lane_root_nodes(&self, lane: &Lane) -> Vec<Id> {
        let mut roots: Vec<Id> = lane
            .placements
            .iter()
            .map(|p| p.node)
            .chain(lane.launch.iter().map(|l| l.node))
            .chain(
                self.sheet_items()
                    .filter(|item| item.lane() == lane.id)
                    .filter_map(|item| item.as_play().map(|p| p.node)),
            )
            .collect();
        roots.sort_unstable();
        roots.dedup();
        roots
    }

    /// True if any reachable non-bypassed `TransformOp::Control` transform on a lane targeting
    /// `address`'s Voice Rack resolves to `address` (across base definitions and active scoped
    /// `node_overrides`).
    pub fn param_has_note_control(&self, address: ParamRef) -> bool {
        let Some((rack_id, voice_param)) = address.as_voice() else {
            return false;
        };
        let Some(patch) = self.voice_rack(rack_id).and_then(Rack::voice_patch) else {
            return false;
        };
        let scopes = self.active_override_scopes();
        for lane in &self.lanes {
            if lane.rack != rack_id {
                continue;
            }
            let roots = self.lane_root_nodes(lane);
            for &scope in &scopes {
                if self.visit_note_dag_in(
                    roots.iter().copied(),
                    scope,
                    super::graph::DagWalkOptions::ACTIVE_NOTE_STAGES,
                    |node| match &node.body {
                        NodeBody::Apply {
                            op: TransformOp::Control { target },
                            ..
                        } if resolve_control_for_rack(target, patch).ok() == Some(voice_param) => {
                            std::ops::ControlFlow::Break(())
                        }
                        _ => std::ops::ControlFlow::Continue(()),
                    },
                ) {
                    return true;
                }
            }
        }
        false
    }

    /// Check all reachable non-bypassed `TransformOp::Control` transforms against their lane
    /// Voice Racks, reporting structured unresolved, ambiguous, duplicate-target, or over-limit
    /// diagnostics.
    ///
    /// Mutually-exclusive `Every` / `Concat` branches and independent `Stack` voices each
    /// validate their own per-note control chain against outer controls rather than falsely
    /// colliding across sibling branches.
    pub fn check_control_warnings(&self) -> Vec<ControlWarning> {
        let mut warnings = Vec::new();
        let scopes = self.active_override_scopes();
        for lane in &self.lanes {
            let Some(rack) = self.voice_rack(lane.rack) else {
                continue;
            };
            let Some(voice) = rack.voice_patch() else {
                continue;
            };
            let roots = self.lane_root_nodes(lane);

            for &scope in &scopes {
                for &root in &roots {
                    let mut path_targets = Vec::new();
                    let mut active_stack = Vec::new();
                    self.check_control_branch(
                        lane,
                        rack,
                        voice,
                        scope,
                        root,
                        &mut path_targets,
                        &mut active_stack,
                        &mut warnings,
                    );
                }
            }
        }
        warnings
    }

    #[allow(clippy::too_many_arguments)]
    fn check_control_branch(
        &self,
        lane: &Lane,
        rack: &Rack,
        voice: &cadence_sound::rack::RackPatch,
        scope: Option<super::NodeOverrideScope>,
        raw_id: Id,
        resolved_targets: &mut Vec<InstrumentParam>,
        active_stack: &mut Vec<Id>,
        warnings: &mut Vec<ControlWarning>,
    ) {
        if active_stack.len() >= super::MAX_DEPTH {
            return;
        }
        let (node_id, _) = self.resolve_node_override(scope, raw_id);
        if active_stack.contains(&node_id) {
            return;
        }
        let Some(node) = self.node(node_id) else {
            return;
        };
        active_stack.push(node_id);
        let saved_len = resolved_targets.len();
        match &node.body {
            NodeBody::Apply {
                op,
                bypassed,
                main,
                side,
            } => {
                if *bypassed && op.can_bypass() {
                    self.check_control_branch(
                        lane,
                        rack,
                        voice,
                        scope,
                        *main,
                        resolved_targets,
                        active_stack,
                        warnings,
                    );
                } else {
                    if let TransformOp::Control { target } = op {
                        match resolve_control_for_rack(target, voice) {
                            Ok(param) => {
                                if resolved_targets.contains(&param) {
                                    let resolved = param.short_label();
                                    let message = format!(
                                        "Lane '{}' node '{}' control '{}' resolves to the same target ({resolved}) as another control in the chain",
                                        lane.name,
                                        node.display_name(),
                                        target,
                                    );
                                    push_unique_warning(
                                        warnings,
                                        ControlWarning {
                                            lane_id: lane.id,
                                            lane_name: lane.name.clone(),
                                            node_id: Some(node.id),
                                            node_name: Some(node.display_name()),
                                            rack_id: rack.id,
                                            rack_name: rack.name.clone(),
                                            target: Some(target.clone()),
                                            kind: ControlWarningKind::DuplicateTarget {
                                                resolved: resolved.to_string(),
                                            },
                                            message,
                                        },
                                    );
                                } else {
                                    resolved_targets.push(param);
                                    if resolved_targets.len() > MAX_NOTE_CONTROLS {
                                        let message = format!(
                                            "Lane '{}' chain exceeds maximum of {MAX_NOTE_CONTROLS} per-note controls",
                                            lane.name
                                        );
                                        push_unique_warning(
                                            warnings,
                                            ControlWarning {
                                                lane_id: lane.id,
                                                lane_name: lane.name.clone(),
                                                node_id: Some(node.id),
                                                node_name: Some(node.display_name()),
                                                rack_id: rack.id,
                                                rack_name: rack.name.clone(),
                                                target: Some(target.clone()),
                                                kind: ControlWarningKind::ExceedsMaxControls {
                                                    limit: MAX_NOTE_CONTROLS,
                                                },
                                                message,
                                            },
                                        );
                                    }
                                }
                            }
                            Err(ControlResolveError::NotFound) => {
                                let message = format!(
                                    "Lane '{}' node '{}' control '{}' does not match any automatable parameter on '{}'",
                                    lane.name,
                                    node.display_name(),
                                    target,
                                    rack.name
                                );
                                push_unique_warning(
                                    warnings,
                                    ControlWarning {
                                        lane_id: lane.id,
                                        lane_name: lane.name.clone(),
                                        node_id: Some(node.id),
                                        node_name: Some(node.display_name()),
                                        rack_id: rack.id,
                                        rack_name: rack.name.clone(),
                                        target: Some(target.clone()),
                                        kind: ControlWarningKind::Unresolved,
                                        message,
                                    },
                                );
                            }
                            Err(ControlResolveError::Ambiguous(matches)) => {
                                let message = format!(
                                    "Lane '{}' node '{}' control '{}' is ambiguous on '{}' (matches: {})",
                                    lane.name,
                                    node.display_name(),
                                    target,
                                    rack.name,
                                    matches.join(", ")
                                );
                                push_unique_warning(
                                    warnings,
                                    ControlWarning {
                                        lane_id: lane.id,
                                        lane_name: lane.name.clone(),
                                        node_id: Some(node.id),
                                        node_name: Some(node.display_name()),
                                        rack_id: rack.id,
                                        rack_name: rack.name.clone(),
                                        target: Some(target.clone()),
                                        kind: ControlWarningKind::Ambiguous { matches },
                                        message,
                                    },
                                );
                            }
                        }
                    }
                    let branch_base_len = resolved_targets.len();
                    self.check_control_branch(
                        lane,
                        rack,
                        voice,
                        scope,
                        *main,
                        resolved_targets,
                        active_stack,
                        warnings,
                    );
                    resolved_targets.truncate(branch_base_len);
                    if matches!(
                        op,
                        TransformOp::Every { .. } | TransformOp::Concat | TransformOp::Stack
                    ) {
                        for &branch in side {
                            self.check_control_branch(
                                lane,
                                rack,
                                voice,
                                scope,
                                branch,
                                resolved_targets,
                                active_stack,
                                warnings,
                            );
                            resolved_targets.truncate(branch_base_len);
                        }
                    }
                }
            }
            NodeBody::Variation { base, .. } => {
                self.check_control_branch(
                    lane,
                    rack,
                    voice,
                    scope,
                    *base,
                    resolved_targets,
                    active_stack,
                    warnings,
                );
            }
            _ => {}
        }
        resolved_targets.truncate(saved_len);
        active_stack.pop();
    }
}

fn push_unique_warning(warnings: &mut Vec<ControlWarning>, warning: ControlWarning) {
    if !warnings.iter().any(|w| w.message == warning.message) {
        warnings.push(warning);
    }
}
