//! Edge JSON state, live-performance, and inspection encoders for `--script`, `--stdio`, `--ctl`,
//! and `cadence mcp`.
//!
//! All serialization of pure `cadence-core` and `cadence-app` domain values happens strictly
//! here (reusing `cadence_formats::dto` for every core domain schema) so `cadence-app` and
//! `cadence-core` carry zero `serde` or `serde_json` dependencies.
use super::wire::{ArrangeViewDto, DetailDto, EditScopeDto, WorkspaceDto};
use anyhow::Result;
use cadence_app::{
    App, AssetsInspection, DurableDocument, InspectionReport, LiveStateSnapshot, NodeInspection,
    Workspace,
};
use cadence_core::material::Project;
use cadence_formats::dto::inspect::{
    ArrangementInspectionDto, ConsumerDto, EventKeyDto, PreviewStepDto, SampleIssueDto,
};
use cadence_formats::dto::project::{
    LaneDto, ModulationDto, NodeDto, OverrideDto, PlacementDto, ProjectDto,
};
use cadence_formats::dto::rack::{DuckDto, LiveFlagsDto, RackDto};
use cadence_formats::dto::{ChoiceDto, ParamRefDto, RackRefDto};
use serde_json::{json, Value};

/// Wire string slug for [`Workspace`].
pub fn workspace_json(workspace: Workspace) -> Value {
    serde_json::to_value(WorkspaceDto::from(workspace)).unwrap_or(Value::Null)
}

/// Encode a pure [`Project`] as a `serde_json::Value` using the authoritative [`ProjectDto`].
pub fn project_to_json(project: &Project) -> Result<Value> {
    Ok(serde_json::to_value(ProjectDto::from(project))?)
}

/// Encode an [`AssetsInspection`] as structured wire JSON.
pub fn assets_inspection_json(assets: &AssetsInspection) -> Value {
    let issues: Vec<SampleIssueDto> = assets.issues.iter().map(SampleIssueDto::from).collect();
    let required: Vec<SampleIssueDto> = assets.required.iter().map(SampleIssueDto::from).collect();
    json!({
        "ready": assets.ready,
        "issues": issues,
        "required": required,
        "repair": assets.repair,
    })
}

/// Encode a [`NodeInspection`] as structured wire JSON.
pub fn node_inspection_json(info: &NodeInspection) -> Value {
    let preview = info.preview.as_ref().map(|res| {
        res.as_ref()
            .map(|steps| steps.iter().map(PreviewStepDto::from).collect::<Vec<_>>())
            .map_err(Clone::clone)
    });
    json!({
        "node": info.node.as_ref().map(NodeDto::from),
        "period": info.period,
        "dependencies": info.dependencies,
        "consumers": info.consumers.as_ref().map(|cs| cs.iter().map(ConsumerDto::from).collect::<Vec<_>>()),
        "preview": preview,
        "placement": info.placement.as_ref().map(PlacementDto::from),
        "lane": info.lane.as_ref().map(LaneDto::from),
        "rack": info.rack.as_ref().map(RackDto::from),
        "scope": EditScopeDto::from(info.scope),
        "modulations": info.modulations.iter().map(ModulationDto::from).collect::<Vec<_>>(),
        "ducks": info.ducks.iter().map(DuckDto::from).collect::<Vec<_>>(),
        "required_rack_ids": info.required_rack_ids,
    })
}

/// Encode any [`InspectionReport`] into wire JSON matching `--script`/`--ctl` expectations.
pub fn inspection_to_json(report: &InspectionReport) -> Value {
    match report {
        InspectionReport::Assets(assets) => assets_inspection_json(assets),
        InspectionReport::Node(info) => node_inspection_json(info),
        InspectionReport::ArrangementEvent(insp) => {
            serde_json::to_value(ArrangementInspectionDto::from(insp.as_ref()))
                .unwrap_or(Value::Null)
        }
    }
}

/// Encode a [`LiveStateSnapshot`] as structured wire JSON.
pub fn live_state_snapshot_json(live: &LiveStateSnapshot) -> Value {
    json!({
        "playing": live.playing,
        "step": live.step,
        "next_step": live.next_step,
        "sequence": live.sequence,
        "active": live.active.iter().copied().map(OverrideDto::from).collect::<Vec<_>>(),
        "live_values": live.live_values.iter().map(|(target, value)| json!({
            "target": ParamRefDto::from(*target),
            "value": value,
        })).collect::<Vec<_>>(),
        "pending": live.pending.iter().map(|p| json!({
            "id": p.id,
            "at": p.at,
            "label": p.label,
        })).collect::<Vec<_>>(),
        "audition": live.audition.map(|a| json!({
            "node": a.node,
            "rack": a.rack,
            "anchor": a.anchor,
            "length": a.length,
            "solo": a.solo,
        })),
        "take_armed": live.take_armed,
        "take": live.take.as_ref().map(|t| json!({
            "path": t.path,
            "start_step": t.start_step,
            "changes": t.changes,
        })),
    })
}

/// Live performance state JSON for structured clients and script expectations.
pub fn live_state_json(app: &App) -> Value {
    live_state_snapshot_json(&app.playback().live_state())
}

/// Document fields describe what Save would write. Selection, inspection,
/// sample readiness and transport continue to describe the running session.
pub(in crate::host) fn add_document_fields(state: &mut Value, document: &DurableDocument<'_>) {
    let project = document.project();
    state["revision"] = json!(document.revision());
    state["dirty"] = json!(document.dirty());
    state["preview_active"] = json!(document.preview_active());
    state["bpm"] = json!(project.bpm.as_f64());
    state["time_signature"] = json!(project.time_signature.label());
}

/// Full structured state JSON for standard `--script`, `--stdio`, and `--ctl` responses.
pub fn full_state_response_json(
    app: &App,
    id: Option<Value>,
    inspection: Option<&InspectionReport>,
) -> Value {
    let issues: Vec<SampleIssueDto> = app
        .assets()
        .resolved()
        .issues()
        .iter()
        .map(SampleIssueDto::from)
        .collect();
    let required_issues: Vec<SampleIssueDto> = app
        .required_sample_issues()
        .into_iter()
        .map(SampleIssueDto::from)
        .collect();
    let document = app.durable_document();
    let mut reply = json!({
        "id": id,
        "ok": true,
        "mode": app.bindings().mode_name(),
        "message": app.status(),
        "status": app.status(),
        "project": ProjectDto::from(document.project()),
        "flags": LiveFlagsDto::from(document.flags()),
        "selection": {
            "workspace": WorkspaceDto::from(app.editor().workspace().workspace()),
            "arrange_view": ArrangeViewDto::from(app.editor().workspace().arrange().view),
            "arrange_step": app.editor().workspace().arrange().step,
            "event": app.editor().workspace().arrange().selected_event(app.document()).map(|n| EventKeyDto::from(n.key)),
            "node": app.editor().workspace().selection().node(),
            "lane": app.editor().workspace().selection().lane(),
            "placement": app.editor().workspace().selection().placement(),
            "rack": RackRefDto::from(app.editor().workspace().selection().rack()),
            "scope": EditScopeDto::from(app.editor().workspace().pattern_scope()),
            "deck": {
                "target": DetailDto::from(app.editor().workspace().detail()),
                "visible": app.editor().workspace().deck_visible(),
                "pinned": app.editor().workspace().deck_pinned(),
                "zoomed": app.editor().workspace().deck_zoomed(),
            }
        },
        "inspection": inspection.map(inspection_to_json),
        "ready": app.ready(),
        "sample_issues": issues,
        "required_sample_issues": required_issues,
        "audition": app.playback().performance().audition.map(|a|a.node),
        "follow": ChoiceDto(app.playback().follow_mode()),
        "live": live_state_json(app),
    });
    add_document_fields(&mut reply, &document);
    reply
}

/// Lightweight response JSON omitting the full `Project` / `LiveFlags` dump for fast polling.
pub fn compact_state_response_json(
    app: &App,
    id: Option<Value>,
    inspection: Option<&InspectionReport>,
) -> Value {
    let mut reply = json!({
        "id": id,
        "ok": true,
        "mode": app.bindings().mode_name(),
        "playing": app.playback().playing(),
        "step": app.playback().transport_step(),
        "status": app.status(),
        "message": app.status(),
        "ready": app.ready(),
        "rack_meters": json!([]),
        "effect_meters": json!([]),
    });
    add_document_fields(&mut reply, &app.durable_document());
    if let Some(insp) = inspection {
        reply["inspection"] = inspection_to_json(insp);
    }
    reply
}
