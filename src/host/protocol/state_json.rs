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

/// Convert any serializable DTO to a `serde_json::Value` through UTF-8 JSON bytes so `f32`
/// fields use `ryu`'s shortest decimal form identically to on-disk JSON rather than
/// `serde_json::to_value`'s direct `f32 -> f64` widening.
pub(in crate::host) fn to_canonical_value<T: serde::Serialize>(value: &T) -> Result<Value> {
    let bytes = serde_json::to_vec(value)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn to_canonical_or_null<T: serde::Serialize>(value: &T) -> Value {
    to_canonical_value(value).unwrap_or(Value::Null)
}

/// Wire string slug for [`Workspace`].
pub fn workspace_json(workspace: Workspace) -> Value {
    to_canonical_or_null(&WorkspaceDto::from(workspace))
}

/// Encode a pure [`Project`] as a `serde_json::Value` using the authoritative [`ProjectDto`].
pub fn project_to_json(project: &Project) -> Result<Value> {
    to_canonical_value(&ProjectDto::from(project))
}

/// Encode an [`AssetsInspection`] as structured wire JSON.
pub fn assets_inspection_json(assets: &AssetsInspection) -> Value {
    let issues: Vec<SampleIssueDto> = assets.issues.iter().map(SampleIssueDto::from).collect();
    let required: Vec<SampleIssueDto> = assets.required.iter().map(SampleIssueDto::from).collect();
    json!({
        "ready": assets.ready,
        "issues": to_canonical_or_null(&issues),
        "required": to_canonical_or_null(&required),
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
        "node": info.node.as_ref().map(|n| to_canonical_or_null(&NodeDto::from(n))),
        "period": info.period,
        "dependencies": info.dependencies,
        "consumers": info.consumers.as_ref().map(|cs| {
            let dtos: Vec<ConsumerDto> = cs.iter().map(ConsumerDto::from).collect();
            to_canonical_or_null(&dtos)
        }),
        "preview": to_canonical_or_null(&preview),
        "placement": info.placement.as_ref().map(|p| to_canonical_or_null(&PlacementDto::from(p))),
        "lane": info.lane.as_ref().map(|l| to_canonical_or_null(&LaneDto::from(l))),
        "rack": info.rack.as_ref().map(|r| to_canonical_or_null(&RackDto::from(r))),
        "scope": to_canonical_or_null(&EditScopeDto::from(info.scope)),
        "modulations": to_canonical_or_null(&info.modulations.iter().map(ModulationDto::from).collect::<Vec<_>>()),
        "ducks": to_canonical_or_null(&info.ducks.iter().map(DuckDto::from).collect::<Vec<_>>()),
        "required_rack_ids": info.required_rack_ids,
    })
}

/// Encode any [`InspectionReport`] into wire JSON matching `--script`/`--ctl` expectations.
pub fn inspection_to_json(report: &InspectionReport) -> Value {
    match report {
        InspectionReport::Assets(assets) => assets_inspection_json(assets),
        InspectionReport::Node(info) => node_inspection_json(info),
        InspectionReport::ArrangementEvent(insp) => {
            to_canonical_or_null(&ArrangementInspectionDto::from(insp.as_ref()))
        }
    }
}

/// Encode a [`LiveStateSnapshot`] as structured wire JSON.
pub fn live_state_snapshot_json(live: &LiveStateSnapshot) -> Value {
    let active: Vec<OverrideDto> = live.active.iter().copied().map(OverrideDto::from).collect();
    json!({
        "playing": live.playing,
        "step": live.step,
        "next_step": live.next_step,
        "sequence": live.sequence,
        "active": to_canonical_or_null(&active),
        "live_values": live.live_values.iter().map(|(target, value)| json!({
            "target": to_canonical_or_null(&ParamRefDto::from(*target)),
            "value": to_canonical_or_null(value),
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
/// and transport continue to describe the running session.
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
    let document = app.durable_document();
    let issues: Vec<SampleIssueDto> = document
        .sample_issues()
        .iter()
        .map(SampleIssueDto::from)
        .collect();
    let required_issues: Vec<SampleIssueDto> = document
        .required_sample_issues()
        .into_iter()
        .map(SampleIssueDto::from)
        .collect();
    let mut reply = json!({
        "id": id,
        "ok": true,
        "mode": app.bindings().mode_name(),
        "message": app.status(),
        "status": app.status(),
        "project": to_canonical_or_null(&ProjectDto::from(document.project())),
        "flags": to_canonical_or_null(&LiveFlagsDto::from(document.flags())),
        "selection": {
            "workspace": to_canonical_or_null(&WorkspaceDto::from(app.editor().workspace().workspace())),
            "arrange_view": to_canonical_or_null(&ArrangeViewDto::from(app.editor().workspace().arrange().view)),
            "arrange_step": app.editor().workspace().arrange().step,
            "event": app.editor().workspace().arrange().selected_durable_event(&document).map(|n| to_canonical_or_null(&EventKeyDto::from(n.key))),
            "node": app.editor().workspace().selection().node(),
            "lane": app.editor().workspace().selection().lane(),
            "placement": app.editor().workspace().selection().placement(),
            "rack": to_canonical_or_null(&RackRefDto::from(app.editor().workspace().selection().rack())),
            "scope": to_canonical_or_null(&EditScopeDto::from(app.editor().workspace().pattern_scope())),
            "deck": {
                "target": to_canonical_or_null(&DetailDto::from(app.editor().workspace().detail())),
                "visible": app.editor().workspace().deck_visible(),
                "pinned": app.editor().workspace().deck_pinned(),
                "zoomed": app.editor().workspace().deck_zoomed(),
            }
        },
        "inspection": inspection.map(inspection_to_json),
        "ready": document.ready(),
        "sample_issues": to_canonical_or_null(&issues),
        "required_sample_issues": to_canonical_or_null(&required_issues),
        "audition": app.playback().performance().audition.map(|a|a.node),
        "follow": to_canonical_or_null(&ChoiceDto(app.playback().follow_mode())),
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
    let document = app.durable_document();
    let mut reply = json!({
        "id": id,
        "ok": true,
        "mode": app.bindings().mode_name(),
        "playing": app.playback().playing(),
        "step": app.playback().transport_step(),
        "status": app.status(),
        "message": app.status(),
        "ready": document.ready(),
        "rack_meters": json!([]),
        "effect_meters": json!([]),
    });
    add_document_fields(&mut reply, &document);
    if let Some(insp) = inspection {
        reply["inspection"] = inspection_to_json(insp);
    }
    reply
}
