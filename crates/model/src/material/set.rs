//! Live timing and boundary parsing.
//!
//! Each lane stores the `Launchable` nodes it can launch, and the project holds
//! one launch-timing configuration. What is playing right now lives in
//! `crate::live`, never in the song.
use super::{
    Edit, Id, Launchable, NodeType, Project, MAX_DERIVED_OFFSET, MAX_LANE_LAUNCHABLES,
    MAX_LAUNCHABLES,
};
use anyhow::{ensure, Context, Result};
use std::collections::HashSet;

pub const MAX_BOUNDARY_BARS: u32 = 64;
pub const MAX_LATE_TOLERANCE: u32 = 4;

/// Where a live change lands on the playing clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Now,
    Beat,
    Bar,
    Bars {
        count: u32,
    },
    /// The next step where this node's repeat period begins.
    Cycle {
        node: Id,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditTiming {
    /// Song edits made while playing are heard on the next step.
    #[default]
    Now,
    /// Song edits made while playing follow launch timing.
    Launch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveTiming {
    pub launch: Boundary,
    pub edits: EditTiming,
    /// A change made within this many steps after a boundary lands on it.
    pub late_tolerance_steps: u32,
}

impl Default for LiveTiming {
    fn default() -> Self {
        Self {
            launch: Boundary::Bar,
            edits: EditTiming::Now,
            late_tolerance_steps: 1,
        }
    }
}

impl LiveTiming {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl Boundary {
    /// `(previous, upcoming)` boundary steps around `next` under `project`'s bar map,
    /// or `None` for `Boundary::Now`. `upcoming >= next` and `previous < next` (or `0` at step 0).
    pub fn previous_and_upcoming(self, project: &Project, next: u64) -> Result<Option<(u64, u64)>> {
        Ok(match self {
            Self::Now => None,
            Self::Beat => Some(project.bar_map().prev_and_next_beat(next)),
            Self::Bar => Some(project.bar_map().prev_and_next_bar_group(next, 1)),
            Self::Bars { count } => Some(project.bar_map().prev_and_next_bar_group(next, count)),
            Self::Cycle { node } => {
                let q = project.node_period(node)?.max(1);
                let upcoming = next.div_ceil(q) * q;
                let previous = if next == 0 { 0 } else { (next - 1) / q * q };
                Some((previous, upcoming))
            }
        })
    }

    /// Approximate step stride for callers needing a scalar step length (`Beat` / `Bar` use
    /// `project.time_signature`). Prefer [`Self::previous_and_upcoming`] for live quantization.
    pub fn quantum(self, project: &Project) -> Result<Option<u64>> {
        let ts = project.time_signature;
        Ok(match self {
            Self::Now => None,
            Self::Beat => Some(ts.steps_per_beat() as u64),
            Self::Bar => Some(ts.steps_per_bar() as u64),
            Self::Bars { count } => Some(u64::from(count.max(1)) * ts.steps_per_bar() as u64),
            Self::Cycle { node } => Some(project.node_period(node)?.max(1)),
        })
    }

    pub fn label(self, project: &Project) -> String {
        match self {
            Self::Now => "now".into(),
            Self::Beat => "beat".into(),
            Self::Bar => "bar".into(),
            Self::Bars { count } => format!("{count} bars"),
            Self::Cycle { node } => format!(
                "cycle {}",
                project
                    .node(node)
                    .map_or_else(|| "?".to_string(), |n| n.display_name())
            ),
        }
    }

    /// Parses `now`, `beat`, `bar`, `4`, `4bars`, `4 bars` or `cycle NAME`.
    pub fn parse(text: &str, project: &Project) -> Result<Self> {
        let text = text.trim();
        let lower = text.to_ascii_lowercase();
        if let Some(name) = lower.strip_prefix("cycle") {
            let name = text[text.len() - name.len()..].trim().trim_matches('"');
            let node = project
                .nodes
                .iter()
                .find(|n| n.name_str().is_some_and(|s| s.eq_ignore_ascii_case(name)))
                .with_context(|| format!("No node named {name}"))?;
            return Ok(Self::Cycle { node: node.id });
        }
        let boundary = match lower.as_str() {
            "now" | "immediate" => Self::Now,
            "beat" => Self::Beat,
            "bar" | "1" | "1bar" | "1 bar" => Self::Bar,
            other => {
                let digits = other
                    .trim_end_matches("bars")
                    .trim_end_matches("bar")
                    .trim();
                let raw_count: u32 = digits.parse().with_context(|| {
                    format!("Unknown boundary {text}; use now, beat, bar, N bars or cycle NODE")
                })?;
                let count = raw_count.clamp(1, MAX_BOUNDARY_BARS);
                if count == 1 {
                    Self::Bar
                } else {
                    Self::Bars { count }
                }
            }
        };
        Ok(boundary)
    }
}

pub fn edit_label(edit: &Edit) -> &'static str {
    match edit {
        Edit::InsertStage { .. }
        | Edit::PutNode { .. }
        | Edit::RemoveNode { .. }
        | Edit::RenameNode { .. }
        | Edit::ResizeNode { .. }
        | Edit::ForkNode { .. }
        | Edit::FreezeNode { .. }
        | Edit::SetNodeBypass { .. } => "node",
        Edit::SetNote { .. }
        | Edit::SetRhythm { .. }
        | Edit::SetValue { .. }
        | Edit::SetVariationStep { .. }
        | Edit::SetException { .. } => "step",
        Edit::PutLane { .. }
        | Edit::RemoveLane { .. }
        | Edit::ReorderLane { .. }
        | Edit::AddLaunchable { .. }
        | Edit::DropLaunchable { .. } => "lane",
        Edit::PutPlacement { .. } | Edit::RemovePlacement { .. } => "placement",
        Edit::PutSection { .. }
        | Edit::RemoveSection { .. }
        | Edit::PutInstance { .. }
        | Edit::RemoveInstance { .. }
        | Edit::SetSectionValue { .. }
        | Edit::SetInstanceValue { .. }
        | Edit::SetSectionNodeOverride { .. }
        | Edit::SetInstanceNodeOverride { .. } => "section",
        Edit::CreateRack { .. }
        | Edit::UpdateRackMeta { .. }
        | Edit::UpdateRackVoice { .. }
        | Edit::ReplaceRackVoice { .. }
        | Edit::AddRackZone { .. }
        | Edit::RemoveRackZone { .. }
        | Edit::ReorderRackZone { .. }
        | Edit::AddRackModule { .. }
        | Edit::RemoveRackModule { .. }
        | Edit::RenameRackModule { .. }
        | Edit::SetRackModuleBypass { .. }
        | Edit::SetRackZoneMuted { .. }
        | Edit::SetRackZoneSolo { .. }
        | Edit::ConnectCable { .. }
        | Edit::DisconnectCable { .. }
        | Edit::PinPanelControl { .. }
        | Edit::UnpinPanelControl { .. }
        | Edit::RemoveRack { .. }
        | Edit::AddRackModulator { .. }
        | Edit::RemoveRackModulator { .. }
        | Edit::UpdateRackModulator { .. }
        | Edit::AddRackModLink { .. }
        | Edit::RemoveRackModLink { .. } => "rack",
        Edit::AddEffect { .. }
        | Edit::RemoveEffect { .. }
        | Edit::MoveEffect { .. }
        | Edit::UpdateEffect { .. } => "effect",
        Edit::SetParam { .. } => "param",
        Edit::PutModulation { .. } | Edit::RemoveModulation { .. } => "modulation",
        Edit::PutDuck { .. } | Edit::RemoveDuck { .. } => "duck",
        Edit::SetMacroValue { .. } | Edit::PutMacro { .. } | Edit::RemoveMacro { .. } => "macro",
        Edit::SetTempo { .. } => "tempo",
        Edit::SetTimeSignature { .. } => "time_signature",
        Edit::SetKey { .. } => "key",
        Edit::SetHarmony { .. } => "harmony",
        Edit::SetFeel { .. } => "feel",
        Edit::SetEndRule { .. }
        | Edit::SetBars { .. }
        | Edit::RenameProject { .. }
        | Edit::SetLiveTiming { .. } => "song",
    }
}

impl Project {
    /// Stored slots, live gestures and replay can all launch a playable node by value.
    /// A live launch does not require a slot on the destination lane.
    pub fn validate_launch(&self, lane: Id, entry: Launchable) -> Result<()> {
        let lane = self
            .lane(lane)
            .with_context(|| format!("Launch targets missing lane {lane}"))?;
        let node = self
            .node(entry.node)
            .with_context(|| format!("Lane {} launches missing node {}", lane.name, entry.node))?;
        ensure!(
            self.node_type(entry.node)? == NodeType::Notes,
            "Lane {} launch node '{}' must produce notes",
            lane.name,
            node.display_name()
        );
        ensure!(
            entry.offset_steps.unsigned_abs() <= MAX_DERIVED_OFFSET,
            "Launch node '{}' offset exceeds ±{MAX_DERIVED_OFFSET} steps",
            node.display_name()
        );
        Ok(())
    }

    pub(super) fn validate_live_setup(&self) -> Result<()> {
        let mut total_launchables = 0usize;
        for lane in &self.lanes {
            ensure!(
                lane.launch.len() <= MAX_LANE_LAUNCHABLES,
                "Lane {} has more than {MAX_LANE_LAUNCHABLES} launch slots",
                lane.name
            );
            let mut seen = HashSet::new();
            for entry in &lane.launch {
                ensure!(
                    seen.insert(entry.node),
                    "Lane {} lists node {} more than once",
                    lane.name,
                    entry.node
                );
                self.validate_launch(lane.id, *entry)?;
                total_launchables += 1;
            }
        }
        ensure!(
            total_launchables <= MAX_LAUNCHABLES,
            "Too many lane launch entries (max {MAX_LAUNCHABLES})"
        );
        self.validate_boundary(self.timing.launch)?;
        ensure!(
            self.timing.late_tolerance_steps <= MAX_LATE_TOLERANCE,
            "Late tolerance must be 0..={MAX_LATE_TOLERANCE} steps"
        );
        Ok(())
    }

    fn validate_boundary(&self, boundary: Boundary) -> Result<()> {
        match boundary {
            Boundary::Bars { count } => ensure!(
                (1..=MAX_BOUNDARY_BARS).contains(&count),
                "Boundary must be 1..={MAX_BOUNDARY_BARS} bars"
            ),
            Boundary::Cycle { node } => {
                self.node(node).context("Boundary names a missing node")?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{Node, NodeBody};
    use crate::params::NodeParam;
    use crate::params::ParamRef;

    #[test]
    fn boundary_cycle_parses_labels_and_computes_node_period() {
        let project = Project::demo();
        let parsed = Boundary::parse("cycle motif", &project).unwrap();
        assert_eq!(parsed, Boundary::Cycle { node: 1 });
        assert_eq!(parsed.label(&project), "cycle Motif");
        assert_eq!(parsed.quantum(&project).unwrap(), Some(5));
        assert!(Boundary::parse("cycle nonexistent", &project).is_err());

        assert_eq!(Boundary::parse("now", &project).unwrap(), Boundary::Now);
        assert_eq!(Boundary::parse("beat", &project).unwrap(), Boundary::Beat);
        assert_eq!(Boundary::parse("bar", &project).unwrap(), Boundary::Bar);
        assert_eq!(
            Boundary::parse("4 bars", &project).unwrap(),
            Boundary::Bars { count: 4 }
        );
        assert_eq!(Boundary::parse("0 bars", &project).unwrap(), Boundary::Bar);
        assert_eq!(
            Boundary::parse("999 bars", &project).unwrap(),
            Boundary::Bars {
                count: MAX_BOUNDARY_BARS
            }
        );
    }

    #[test]
    fn edit_label_classifies_node_step_lane_section_and_param_edits() {
        let node = Node::new(99, NodeBody::Rhythm { steps: vec![true] });
        assert_eq!(edit_label(&Edit::PutNode { node }), "node");
        assert_eq!(
            edit_label(&Edit::SetNodeBypass {
                node: 4,
                bypassed: true,
            }),
            "node"
        );
        assert_eq!(
            edit_label(&Edit::SetVariationStep {
                node: 4,
                step: 0,
                events: None,
            }),
            "step"
        );
        assert_eq!(
            edit_label(&Edit::AddLaunchable {
                lane: 1,
                entry: Launchable::new(1),
            }),
            "lane"
        );
        assert_eq!(
            edit_label(&Edit::SetSectionValue {
                section: 1,
                address: ParamRef::Node {
                    node: 4,
                    param: NodeParam::SwingAmount,
                },
                value: Some(0.2),
            }),
            "section"
        );
        assert_eq!(
            edit_label(&Edit::SetInstanceValue {
                instance: 1,
                address: ParamRef::Node {
                    node: 4,
                    param: NodeParam::SwingAmount,
                },
                value: None,
            }),
            "section"
        );
        assert_eq!(
            edit_label(&Edit::SetSectionNodeOverride {
                section: 1,
                target: 1,
                replacement: Some(2),
            }),
            "section"
        );
        assert_eq!(
            edit_label(&Edit::SetInstanceNodeOverride {
                instance: 1,
                target: 1,
                replacement: None,
            }),
            "section"
        );
    }
}
