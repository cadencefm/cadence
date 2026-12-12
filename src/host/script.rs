//! Hybrid key and typed-action replay scripts: executable construction examples
//! and headless replay harnesses.
use super::protocol::{state_json, wire};
use super::{apply_outcome, replay_view_keys, settle_browser};
use anyhow::{ensure, Context, Result};
use cadence_app::{Action, App, KeySequence};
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
    pub action: Option<Action>,
    #[serde(default, with = "wire::vec_action_serde")]
    pub actions: Vec<Action>,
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
        let mut quit = false;
        if let Some(action) = step.action {
            let outcome = app
                .apply(action)
                .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
            apply_outcome(app, None, &outcome)
                .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
            settle_browser(app, false)
                .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
            quit |= outcome.quit;
        }
        if !quit {
            for action in step.actions {
                let outcome = app
                    .apply(action)
                    .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
                apply_outcome(app, None, &outcome)
                    .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
                settle_browser(app, false)
                    .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
                if outcome.quit {
                    quit = true;
                    break;
                }
            }
        }
        if !quit && !step.keys.is_empty() {
            quit |= replay_view_keys(app, &step.keys)
                .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
        }
        if !quit {
            if let Some(advance) = &step.advance {
                let meter = app.project().time_signature_at(app.song_step_heard());
                let steps = cadence_core::music::parse_duration_in_meter(
                    advance,
                    meter,
                    cadence_core::music::DefaultUnit::Steps,
                )
                .with_context(|| format!("Key script line {} ({})", line_no + 1, step.label))?;
                app.advance(steps);
            }
        }
        let live = state_json::live_state_json(app);
        let default_snapshot = AudioSnapshot::default();
        let active_bpm = app.active_bpm(&default_snapshot);
        let active_time_signature = app.active_time_signature_label(&default_snapshot);
        let placements = app
            .project()
            .lanes
            .iter()
            .map(|l| l.placements.len())
            .sum::<usize>()
            + app
                .project()
                .sheet_items()
                .filter(|item| !item.is_silence())
                .count();
        let state = serde_json::json!({
            "title": app.project().title.as_str(),
            "nodes": app.project().nodes.len(),
            "racks": app.project().racks.len(),
            "voice_racks": app.project().voice_rack_count(),
            "lanes": app.project().lanes.len(),
            "placements": placements,
            "sections": app.project().sections.len(),
            "instances": app.project().instances.len(),
            "ducks": app.project().ducks.len(),
            "bpm": app.project().bpm.as_f64(),
            "active_bpm": active_bpm,
            "time_signature": app.project().time_signature.label(),
            "active_time_signature": active_time_signature,
            "revision": app.revision(),
            "dirty": app.dirty(),
            "ready": app.ready(),
            "mode": app.mode_name(),
            "draft_open": app.is_authoring(),
            "value_entry_open": app.is_value_input(),
            "step": live["next_step"],
            "playing": live["playing"],
            "active": live["active"].as_array().map_or(0, Vec::len),
            "pending": live["pending"].as_array().map_or(0, Vec::len),
            "launchables": app.project().lanes.iter().map(|l| l.launch.len()).sum::<usize>(),
            "workspace": state_json::workspace_json(app.workspace()),
            "quit": quit,
        });
        let project = state_json::project_to_json(app.project())?;
        for (key, value) in step.expect {
            let actual = if key.starts_with('/') {
                project.pointer(&key)
            } else {
                state.get(&key)
            };
            ensure!(
                actual == Some(&value),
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
    Ok(
        serde_json::json!({"ok":true,"key_steps":count,"revision":app.revision(),"title":app.project().title.as_str()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::MemoryHostIo;
    use cadence_core::material::Project;
    use std::path::PathBuf;
    use std::sync::Arc;

    fn test_app() -> App {
        App::new_with_host_io(
            Project::demo(),
            PathBuf::from("/virtual/project.json"),
            Arc::new(MemoryHostIo::default()),
        )
        .unwrap()
    }

    #[test]
    fn replay_key_script_executes_action_actions_keys_advance_and_expect_in_order() {
        let mut app = test_app();
        let orig_bars = app.project().bars.get();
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
        assert_eq!(app.project().bpm.as_f64(), 140.0);
    }

    #[test]
    fn replay_key_script_rejects_empty_and_unknown_field_steps() {
        let mut app = test_app();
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
        let mut app = test_app();
        app.apply(Action::SetTempo { bpm: 128.0 }).unwrap();
        let script = concat!(
            r#"{"label":"confirm quit ignores trailing keys","keys":["Ctrl+q","y","Ctrl+j"],"expect":{"quit":true,"mode":"STUDIO"}}"#,
            "\n",
            r#"{"label":"must not execute after quit","action":{"op":"set_tempo","bpm":199.0}}"#,
            "\n"
        );
        let summary = replay_key_script_str(&mut app, script).unwrap();
        assert_eq!(summary["ok"], true);
        assert_eq!(summary["key_steps"], 1);
        assert_ne!(app.project().bpm.as_f64(), 199.0);

        // 2. Triggering an interactive file dialog in headless key replay surfaces the host error
        // instead of silently discarding `Outcome`.
        let mut app = test_app();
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
}
