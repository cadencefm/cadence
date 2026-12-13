//! Hybrid key and typed-action replay scripts: executable construction examples
//! and headless replay harnesses.
use super::protocol::{state_json, wire};
use super::{apply_outcome, replay_view_keys, settle_browser};
use anyhow::{ensure, Context, Result};
use cadence_app::{App, KeySequence};
use cadence_core::runtime::AudioSnapshot;
use std::collections::BTreeMap;
use std::path::Path;

/// Maximum key script file size (4 MiB) to bound memory before parsing.
const MAX_KEY_SCRIPT_BYTES: u64 = 4 * 1024 * 1024;

/// One step in a JSONL `--key-script` replay file.
///
/// Each JSON object may combine typed `Action` mutations, modal `KeySequence`
/// strokes, headless transport `advance`, and `expect` assertions.
///
/// Execution order per step:
/// 1. `action` (if present)
/// 2. `actions` (in order)
/// 3. `keys` (if non-empty)
/// 4. `advance` (if present)
/// 5. `expect` assertions
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptStep {
    #[serde(default)]
    pub label: String,
    #[serde(default, with = "wire::opt_action_serde")]
    pub action: Option<wire::HostOp>,
    #[serde(default, with = "wire::vec_action_serde")]
    pub actions: Vec<wire::HostOp>,
    #[serde(default, with = "wire::key_sequence_serde")]
    pub keys: KeySequence,
    #[serde(default)]
    pub expect: BTreeMap<String, serde_json::Value>,
    /// Headless live clock: advance the transport, e.g. "2 bars" or "64 steps".
    #[serde(default)]
    pub advance: Option<String>,
}

/// Replay a JSONL key/action script from disk through the pure `cadence-app` controller.
pub fn replay_key_script(app: &mut App, path: &Path) -> Result<serde_json::Value> {
    let bytes = cadence_core::store::read_bounded(path, MAX_KEY_SCRIPT_BYTES)
        .with_context(|| format!("Reading key script {}", path.display()))?;
    let text = std::str::from_utf8(&bytes)
        .with_context(|| format!("Key script {} is not valid UTF-8", path.display()))?;
    replay_key_script_str(app, text)
}

fn replay_action(app: &mut App, action: wire::HostOp) -> Result<bool> {
    let outcome = action.dispatch(app)?;
    apply_outcome(app, None, &outcome)?;
    settle_browser(app, false)?;
    Ok(outcome.quit)
}

/// Replay JSONL key/action script text through the pure `cadence-app` controller.
pub fn replay_key_script_str(app: &mut App, text: &str) -> Result<serde_json::Value> {
    let mut count = 0;
    for (line_no, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let step: ScriptStep = serde_json::from_str(line)
            .with_context(|| format!("Key script line {}", line_no + 1))?;
        ensure!(
            step.action.is_some()
                || !step.actions.is_empty()
                || !step.keys.is_empty()
                || step.advance.is_some()
                || !step.expect.is_empty(),
            "Key script line {} ({}): step must specify at least one of action, actions, keys, advance, or expect",
            line_no + 1,
            step.label
        );
        let context = || format!("Key script line {} ({})", line_no + 1, step.label);
        let mut quit = false;
        for action in step.action.into_iter().chain(step.actions) {
            if replay_action(app, action).with_context(context)? {
                quit = true;
                break;
            }
        }
        if !quit && !step.keys.is_empty() {
            quit |= replay_view_keys(app, &step.keys).with_context(context)?;
        }
        if !quit {
            if let Some(advance) = &step.advance {
                let meter = app
                    .document()
                    .project()
                    .time_signature_at(app.playback().song_step_heard());
                let steps = cadence_core::music::parse_duration_in_meter(
                    advance,
                    meter,
                    cadence_core::music::DefaultUnit::Steps,
                )
                .with_context(context)?;
                quit = replay_action(app, cadence_app::LiveOp::Advance { steps }.into())
                    .with_context(context)?;
            }
        }
        let document = app.durable_document();
        let project = document.project();
        let live = app.playback().live_state();
        let default_snapshot = AudioSnapshot::default();
        let active_bpm = app.playback().active_bpm(&default_snapshot);
        let active_time_signature = app
            .playback()
            .active_time_signature_label(&default_snapshot);
        let placements = project
            .lanes
            .iter()
            .map(|l| l.placements.len())
            .sum::<usize>()
            + project
                .sheet_items()
                .filter(|item| !item.is_silence())
                .count();
        let mut state = serde_json::json!({
            "title": project.title.as_str(),
            "nodes": project.nodes.len(),
            "racks": project.racks.len(),
            "voice_racks": project.voice_rack_count(),
            "lanes": project.lanes.len(),
            "placements": placements,
            "sections": project.sections.len(),
            "instances": project.instances.len(),
            "ducks": project.ducks.len(),
            "active_bpm": active_bpm,
            "active_time_signature": active_time_signature,
            "ready": document.ready(),
            "mode": app.bindings().mode_name(),
            "draft_open": app.bindings().authoring(),
            "value_entry_open": app.bindings().editing_value(),
            "step": live.next_step,
            "playing": live.playing,
            "active": live.active.len(),
            "pending": live.pending.len(),
            "launchables": project.lanes.iter().map(|l| l.launch.len()).sum::<usize>(),
            "workspace": state_json::workspace_json(app.editor().workspace().workspace()),
            "quit": quit,
        });
        state_json::add_document_fields(&mut state, &document);
        let encoded = step
            .expect
            .keys()
            .any(|key| key.starts_with('/'))
            .then(|| state_json::project_to_json(project))
            .transpose()?;
        for (key, value) in step.expect {
            let actual = if key.starts_with('/') {
                encoded.as_ref().and_then(|doc| doc.pointer(&key))
            } else {
                state.get(&key)
            };
            ensure!(
                expect_matches(actual, &value),
                "Key script line {} ({}): expected {}={}, got {:?}",
                line_no + 1,
                step.label,
                key,
                value,
                actual
            );
        }
        count += 1;
        if quit {
            break;
        }
    }
    let document = app.durable_document();
    Ok(serde_json::json!({
        "ok": true,
        "key_steps": count,
        "revision": document.revision(),
        "title": document.project().title.as_str(),
        "preview_active": document.preview_active(),
    }))
}

/// Match a script `expect` assertion strictly by default, with an opt-in
/// `{"approx": <num>, "eps": <num>}` matcher for bounded floating-point comparisons.
fn expect_matches(actual: Option<&serde_json::Value>, expected: &serde_json::Value) -> bool {
    if let Some(obj) = expected.as_object() {
        if obj.len() == 2 {
            if let (Some(target), Some(eps)) = (
                obj.get("approx").and_then(serde_json::Value::as_f64),
                obj.get("eps").and_then(serde_json::Value::as_f64),
            ) {
                if target.is_finite() && eps.is_finite() && eps >= 0.0 {
                    return actual
                        .and_then(serde_json::Value::as_f64)
                        .is_some_and(|v| v.is_finite() && (v - target).abs() <= eps);
                }
            }
        }
    }
    actual == Some(expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::MemoryHostIo;
    use cadence_core::material::Project;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn test_app(project: Project) -> App {
        App::new_with_host_io(
            project,
            PathBuf::from("/virtual/project.json"),
            Arc::new(MemoryHostIo::default()),
        )
        .unwrap()
    }

    #[test]
    fn wire_and_script_report_the_committed_patch_while_inspection_follows_the_preview() {
        use crate::host::{
            execute_host_request_bytes, HeadlessOutcomeHooks, HostRequestContext,
            HostRequestOutcome,
        };
        use cadence_core::mixer::RackRef;
        use serde_json::json;

        let mut project = Project::demo();
        let lane = project.lanes[0].id;
        let rack = project.racks[0].id;
        project.racks[0]
            .voice_patch_mut()
            .unwrap()
            .try_edit_zone_at(0, |z| z.set_name("Written lead"))
            .unwrap();
        let mut app = test_app(project);
        app.studio(cadence_app::StudioCommand::OpenRack(RackRef::Rack(rack)))
            .unwrap();
        let revision = app.document().revision();
        let inspect = |app: &mut App, compact: bool| {
            let request = json!({
                "expected_revision": revision,
                "compact": compact,
                "action": {"op": "inspect"},
            });
            let mut ctx = HostRequestContext {
                audio: None,
                default_ear_path: "/virtual/ear.wav".into(),
                default_eye_path: "/virtual/eye.png".into(),
                live_tap_busy: None,
                capture_screenshot: None,
            };
            let HostRequestOutcome::Immediate { response, .. } = execute_host_request_bytes(
                app,
                &serde_json::to_vec(&request).unwrap(),
                &mut ctx,
                &mut HeadlessOutcomeHooks,
            ) else {
                panic!("Inspect must finish synchronously");
            };
            assert_eq!(response["ok"], true, "{response}");
            response
        };
        let original = inspect(&mut app, false);
        assert_eq!(original["preview_active"], false);
        app.studio(cadence_app::StudioCommand::BrowsePresets(
            app.editor()
                .workspace()
                .active_voice_rack(app.document().project()),
        ))
        .unwrap();
        let trial = inspect(&mut app, false);
        assert_eq!(trial["preview_active"], true);
        assert_eq!(trial["dirty"], false);
        assert_eq!(trial["project"], original["project"]);
        assert_eq!(trial["inspection"]["rack"]["id"], rack);
        assert_ne!(
            trial["inspection"]["rack"]["voice"]["zones"][0]["name"],
            "Written lead"
        );

        app.live(cadence_app::LiveOp::set_lane_muted(lane, true))
            .unwrap();
        let full = inspect(&mut app, false);
        let compact = inspect(&mut app, true);
        for reply in [&full, &compact] {
            assert_eq!(reply["preview_active"], true);
            assert_eq!(reply["dirty"], true);
            assert_eq!(reply["revision"], revision);
            assert_eq!(reply["inspection"]["rack"], trial["inspection"]["rack"]);
        }
        assert_eq!(full["flags"]["muted_lanes"], json!([lane]));
        assert_eq!(full["project"], original["project"]);
        assert!(compact.get("project").is_none());

        let script = json!({"expect": {
            "/racks/0/voice/zones/0/name": "Written lead",
            "preview_active": true,
            "dirty": true,
        }});
        let summary = replay_key_script_str(&mut app, &script.to_string()).unwrap();
        assert_eq!(summary["preview_active"], true);
        app.press_keys(["Esc"]).unwrap();
        let cancelled = inspect(&mut app, false);
        assert_eq!(cancelled["preview_active"], false);
        assert_eq!(
            cancelled["inspection"]["rack"],
            original["inspection"]["rack"]
        );
        assert_eq!(cancelled["flags"], full["flags"]);
    }

    #[test]
    fn replay_key_script_executes_action_actions_keys_advance_and_expect_in_order() {
        let mut app = test_app(Project::demo());
        let orig_bars = app.document().project().bars.get();
        let expanded_bars = orig_bars + 4;
        let script = format!(
            concat!(
                r#"{{"label":"single action","action":{{"op":"set_tempo","bpm":136.0}},"expect":{{"/bpm":136.0}}}}"#,
                "\n",
                r#"{{"label":"batch actions","actions":[{{"op":"set_tempo","bpm":140.0}},{{"op":"set_bars","bars":{expanded_bars}}}],"expect":{{"/bpm":140.0,"/bars":{expanded_bars}}}}}"#,
                "\n",
                r#"{{"label":"hybrid action + keys + advance","action":{{"op":"play","playing":true}},"keys":["Ctrl+j"],"advance":"1 bar","expect":{{"mode":"JAM","playing":true,"step":16}}}}"#,
                "\n",
                r#"{{"label":"keys only undo","keys":["Esc","Ctrl+z"],"expect":{{"mode":"STUDIO","/bars":{orig_bars}}}}}"#,
                "\n"
            ),
            expanded_bars = expanded_bars,
            orig_bars = orig_bars,
        );
        let summary = replay_key_script_str(&mut app, &script).unwrap();
        assert_eq!(summary["ok"], true);
        assert_eq!(summary["key_steps"], 4);
        assert_eq!(app.document().project().bpm.as_f64(), 140.0);
    }

    #[test]
    fn replay_key_script_rejects_empty_and_unknown_field_steps() {
        let mut app = test_app(Project::demo());
        let err = replay_key_script_str(&mut app, r#"{"label":"noop"}"#).unwrap_err();
        assert!(
            err.to_string().contains("must specify at least one of"),
            "unexpected error: {err:#}"
        );
        let unknown_err = replay_key_script_str(
            &mut app,
            r#"{"label":"bad","action":{"op":"play","playing":true},"wait_ms":500}"#,
        )
        .unwrap_err();
        assert!(
            format!("{unknown_err:#}").contains("unknown field"),
            "ScriptStep must reject unknown fields, got: {unknown_err:#}"
        );
    }

    #[test]
    fn replay_view_keys_stops_on_quit_and_propagates_host_outcome_errors() {
        // 1. Confirming quit via keys stops remaining keys in the sequence and skips later script lines.
        let mut app = test_app(Project::demo());
        app.author(cadence_app::ScoreEdit::SetTempo { bpm: 128.0 })
            .unwrap();
        let script = concat!(
            r#"{"label":"confirm quit ignores trailing keys","keys":["Ctrl+q","y","Ctrl+j"],"expect":{"quit":true,"mode":"STUDIO"}}"#,
            "\n",
            r#"{"label":"must not execute after quit","action":{"op":"set_tempo","bpm":199.0}}"#,
            "\n"
        );
        let summary = replay_key_script_str(&mut app, script).unwrap();
        assert_eq!(summary["ok"], true);
        assert_eq!(summary["key_steps"], 1);
        assert_ne!(app.document().project().bpm.as_f64(), 199.0);

        // 2. Triggering an interactive file dialog in headless key replay surfaces the host error
        // instead of silently discarding `Outcome`.
        let mut app = test_app(Project::demo());
        let err = replay_key_script_str(
            &mut app,
            r#"{"label":"file dialog rejected headless","keys":["Ctrl+f","F"]}"#,
        )
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("Interactive file dialog is unavailable in headless mode"),
            "expected headless file dialog error, got: {err:#}"
        );
    }

    #[test]
    fn wire_state_json_matches_disk_f32_shortest_decimals_exactly() {
        let mut project = Project::demo();
        project.racks[0].set_out_gain(0.7_f32).unwrap();
        project.racks[0].set_out_pan(-0.15_f32).unwrap();
        project.feel = Some(0.15_f32);
        project.validate().unwrap();

        let mut disk_bytes = Vec::new();
        cadence_formats::project::write_project_json(&mut disk_bytes, &project).unwrap();
        let disk_value: serde_json::Value = serde_json::from_slice(&disk_bytes).unwrap();
        let wire_value = state_json::project_to_json(&project).unwrap();

        assert_eq!(wire_value, disk_value);
        assert_eq!(
            wire_value.pointer("/racks/0/out/gain").unwrap().to_string(),
            "0.7"
        );
        assert_eq!(
            wire_value.pointer("/racks/0/out/pan").unwrap().to_string(),
            "-0.15"
        );
        assert_eq!(wire_value.pointer("/feel").unwrap().to_string(), "0.15");

        let app = test_app(project);
        let full = state_json::full_state_response_json(&app, None, None);
        assert_eq!(full["project"], disk_value);
        assert_eq!(
            full.pointer("/project/racks/0/out/gain")
                .unwrap()
                .to_string(),
            "0.7"
        );
    }

    #[test]
    fn script_expect_supports_opt_in_approx_matcher_while_keeping_plain_numbers_exact() {
        let mut project = Project::demo();
        project.racks[0].set_out_gain(0.7_f32).unwrap();
        let mut app = test_app(project);

        // Plain shortest decimal matches exactly.
        replay_key_script_str(
            &mut app,
            r#"{"label":"exact f32 decimal","expect":{"/racks/0/out/gain":0.7,"/bars":16}}"#,
        )
        .unwrap();

        // Plain numbers and integers remain strictly exact (no implicit fuzzing).
        assert!(replay_key_script_str(
            &mut app,
            r#"{"label":"plain near float fails","expect":{"/racks/0/out/gain":0.70001}}"#,
        )
        .is_err());
        assert!(replay_key_script_str(
            &mut app,
            r#"{"label":"plain integer fails","expect":{"/bars":17}}"#,
        )
        .is_err());

        // Opt-in {"approx": ..., "eps": ...} passes within eps and fails outside eps.
        replay_key_script_str(
            &mut app,
            r#"{"label":"opt-in approx passes","expect":{"/racks/0/out/gain":{"approx":0.7005,"eps":0.001}}}"#,
        )
        .unwrap();
        assert!(replay_key_script_str(
            &mut app,
            r#"{"label":"opt-in approx fails outside eps","expect":{"/racks/0/out/gain":{"approx":0.71,"eps":0.001}}}"#,
        )
        .is_err());
    }

    #[test]
    fn preview_trial_with_missing_sample_never_leaks_into_durable_state_readiness() {
        use cadence_core::presets::{PresetCatalog, PresetEntry};
        use cadence_core::rack::{RackPatch, RackZone};

        let project = Project::demo();
        let rack_id = project.voice_racks().next().unwrap().id;
        let mut app = test_app(project);
        let mut missing_patch = RackPatch::default_kit();
        missing_patch
            .replace_zones(vec![RackZone::sample_pad(
                1,
                "Missing",
                36,
                "./missing.wav",
            )])
            .unwrap();
        let catalog = PresetCatalog::from_entries(
            vec![PathBuf::from("/virtual/presets")],
            vec![PresetEntry {
                id: "missing_kit".into(),
                name: "Missing Kit".into(),
                category: Some("Kit".into()),
                path: PathBuf::from("/virtual/presets/missing_kit.preset.json"),
                patch: missing_patch,
            }],
            Vec::new(),
        );
        app.session(cadence_app::SessionOp::SupplyPresets(catalog))
            .unwrap();
        assert!(app.durable_document().ready());

        // Start a preset browser trial referencing an unavailable sample.
        app.studio(cadence_app::StudioCommand::BrowsePresets(Some(rack_id)))
            .unwrap();
        assert!(app.durable_document().preview_active());
        assert!(
            !app.ready(),
            "live preview session sees the preview kit's missing sample"
        );

        // Durable wire state (full + compact) and script expectations must keep authored readiness.
        let full = state_json::full_state_response_json(&app, None, None);
        let compact = state_json::compact_state_response_json(&app, None, None);
        assert_eq!(full["preview_active"], true);
        assert_eq!(full["ready"], true);
        assert_eq!(full["sample_issues"], serde_json::json!([]));
        assert_eq!(full["required_sample_issues"], serde_json::json!([]));
        assert_eq!(compact["preview_active"], true);
        assert_eq!(compact["ready"], true);

        replay_key_script_str(
            &mut app,
            r#"{"label":"durable ready stays true during preview","expect":{"preview_active":true,"ready":true}}"#,
        )
        .unwrap();
    }
}
