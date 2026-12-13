//! Render sources, recording modes and target zones.
use super::{
    push_typed_nodes, BounceActionChoice, BounceScopeKind, BounceTargetKind, Id, NodeType, Project,
    RecordActionChoice, RecordingMode, Rows, WorkflowDraft, WorkflowKind,
};
use crate::recording::MAX_RECORDING_BARS;
use cadence_core::music::note_name;

impl WorkflowDraft {
    pub(super) fn bounce_actions(&self, project: &Project, out: &mut Rows<'_, BounceActionChoice>) {
        if let Some(capture) = self.capture() {
            let scope_desc = self.bounce_scope_summary(project);
            let target_desc = self.bounce_target_summary(project);
            for (key, act, detail) in [
                (
                    'b',
                    BounceActionChoice::BounceNow,
                    format!("{scope_desc} → {target_desc}"),
                ),
                (
                    's',
                    BounceActionChoice::EditScope,
                    format!("Current: {scope_desc} (Lane / Node / Range)"),
                ),
                (
                    'r',
                    BounceActionChoice::EditRange,
                    format!("Current range: bars {}", capture.range),
                ),
                (
                    't',
                    BounceActionChoice::EditTarget,
                    format!("Current: {target_desc} (New Sampler / Replace Zone / New Zone)"),
                ),
                (
                    'n',
                    BounceActionChoice::EditName,
                    format!(
                        "Current: {}",
                        if self.name.trim().is_empty() {
                            "Auto"
                        } else {
                            self.name.trim()
                        }
                    ),
                ),
                (
                    'l',
                    BounceActionChoice::EditCreateLane,
                    format!(
                        "Current: {}",
                        if capture.create_lane { "Yes" } else { "No" }
                    ),
                ),
            ] {
                out.shortcut(key, act.label(), detail, act);
            }
        }
    }

    pub(super) fn bounce_scopes(&self, project: &Project, out: &mut Rows<'_, BounceScopeKind>) {
        let range_str = self.capture().map_or("1..1", |c| c.range.as_str());
        for (key, kind, label, detail) in [
            (
                'r',
                BounceScopeKind::Range,
                "Bar range",
                format!("Render arrangement bars ({range_str})"),
            ),
            (
                'l',
                BounceScopeKind::Lane,
                "Lane",
                "Render one isolated Lane through its instrument & FX".to_string(),
            ),
            (
                'n',
                BounceScopeKind::Node,
                "Node",
                "Render one Notes node through the active instrument".to_string(),
            ),
        ] {
            if kind == BounceScopeKind::Lane && project.lanes.is_empty() {
                continue;
            }
            if kind == BounceScopeKind::Node
                && !project
                    .nodes
                    .iter()
                    .any(|n| project.node_type(n.id).ok() == Some(NodeType::Notes))
            {
                continue;
            }
            out.shortcut(key, label, detail, kind);
        }
    }

    pub(super) fn bounce_targets(&self, project: &Project, out: &mut Rows<'_, BounceTargetKind>) {
        for (key, kind, label, detail) in [
            (
                's',
                BounceTargetKind::NewSampler,
                "New Sampler",
                "Create a brand-new Sampler Sound Rack",
            ),
            (
                'z',
                BounceTargetKind::ReplaceZone,
                "Replace Zone",
                "Load bounced WAV directly into an existing Rack zone",
            ),
            (
                'n',
                BounceTargetKind::NewZoneMidi,
                "New Zone + MIDI",
                "Append a brand-new zone at a chosen MIDI note on a Rack",
            ),
        ] {
            if kind != BounceTargetKind::NewSampler && project.voice_racks().next().is_none() {
                continue;
            }
            out.shortcut(key, label, detail, kind);
        }
    }

    pub(super) fn create_lane_options(&self, _project: &Project, out: &mut Rows<'_, bool>) {
        let (no_detail, yes_label, yes_detail) = if self.kind == WorkflowKind::Record {
            (
                "Create Sampler Rack only (no Arrangement placement)",
                "Yes (Arrange)",
                "Create Sampler + inline trigger Notes + Lane placement at punch-in",
            )
        } else {
            (
                "Bounce WAV into target only",
                "Yes",
                "Also create an inline trigger Notes node, Lane, and placement",
            )
        };
        for (key, val, label, detail) in [
            ('n', false, "No", no_detail),
            ('y', true, yes_label, yes_detail),
        ] {
            out.shortcut(key, label, detail, val);
        }
    }

    pub(super) fn record_actions(&self, project: &Project, out: &mut Rows<'_, RecordActionChoice>) {
        if let Some(capture) = self.capture() {
            let target_desc = self.bounce_target_summary(project);
            let bars_desc = capture.length_label();
            for (key, act, detail) in [
                (
                    'r',
                    RecordActionChoice::RecordNow,
                    format!(
                        "{} ({bars_desc}) → {target_desc}",
                        capture.record_mode.label()
                    ),
                ),
                (
                    'm',
                    RecordActionChoice::EditMode,
                    format!(
                        "Current: {} (Quantized / 1-Bar Count-in / Free)",
                        capture.record_mode.label()
                    ),
                ),
                (
                    'b',
                    RecordActionChoice::EditBars,
                    format!(
                        "Current: {bars_desc} (1..={MAX_RECORDING_BARS} or blank for open/loop)"
                    ),
                ),
                (
                    't',
                    RecordActionChoice::EditTarget,
                    format!("Current: {target_desc} (New Sampler / Replace Zone / New Zone)"),
                ),
                (
                    'n',
                    RecordActionChoice::EditName,
                    format!(
                        "Current: {}",
                        if self.name.trim().is_empty() {
                            "Auto"
                        } else {
                            self.name.trim()
                        }
                    ),
                ),
                (
                    'p',
                    RecordActionChoice::EditArrange,
                    format!(
                        "Current: {}",
                        if capture.create_lane { "Yes" } else { "No" }
                    ),
                ),
            ] {
                out.shortcut(key, act.label(), detail, act);
            }
        }
    }

    pub(super) fn record_modes(&self, _project: &Project, out: &mut Rows<'_, RecordingMode>) {
        for (key, mode, detail) in [
            (
                'q',
                crate::recording::RecordingMode::Quantized,
                "Start transport & punch in on bar/loop boundary",
            ),
            (
                'c',
                crate::recording::RecordingMode::CountIn,
                "1-bar count-in before punching in on the beat",
            ),
            (
                'f',
                crate::recording::RecordingMode::Free,
                "Record immediately without starting transport",
            ),
        ] {
            out.shortcut(key, mode.label(), detail, mode);
        }
    }

    pub(super) fn bounce_sources(&self, project: &Project, out: &mut Rows<'_, Id>) {
        push_typed_nodes(project, NodeType::Notes, "Notes", |id, label, detail| {
            out.item(Some(id), label, detail, id);
        });
    }

    pub(super) fn zone_racks(&self, project: &Project, out: &mut Rows<'_, Id>) {
        for r in project.voice_racks() {
            let zones = r.voice_patch().map_or(0, |p| p.zones().len());
            out.item(
                Some(r.id),
                r.name.clone(),
                format!("Rack ({zones}z) · #{}", r.id),
                r.id,
            );
        }
    }

    pub(super) fn zones(&self, project: &Project, out: &mut Rows<'_, u16>) {
        if let Some(patch) = self
            .capture()
            .and_then(|c| c.zone_rack)
            .and_then(|id| project.voice_rack(id))
            .and_then(|r| r.voice_patch())
        {
            for z in patch.zones() {
                out.item(
                    None,
                    format!("z{} · {}", z.id(), z.name()),
                    format!(
                        "{}..{} (root {})",
                        note_name(z.low_midi()),
                        note_name(z.high_midi()),
                        note_name(z.root_midi())
                    ),
                    z.id(),
                );
            }
        }
    }
}
