//! Hybrid key and typed-action replay scripts (`--key-script`): executable
//! construction workflows and headless assertion harnesses.

use super::protocol::serialize_compact_state_json;
use super::{EngineRuntimeState, HeadlessOutcomeHooks};
use anyhow::{ensure, Context, Result};
use cadence_app::{Action, App, KeySequence};
use std::collections::BTreeMap;
use std::path::Path;

/// Maximum key script file size (4 MiB) to bound memory before parsing.
const MAX_KEY_SCRIPT_BYTES: u64 = 4 * 1024 * 1024;

/// One step in a JSONL `--key-script` replay file.
///
/// Execution order per step:
/// 1. `action` (if present)
/// 2. `actions` (in order)
/// 3. `keys` (if non-empty)
/// 4. `advance` (if present)
/// 5. `expect` assertions
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct ScriptStep {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub action: Option<Action>,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub keys: KeySequence,
    #[serde(default)]
    pub expect: BTreeMap<String, serde_json::Value>,
    /// Headless live clock: advance the transport, e.g. `"2 bars"` or `"16 steps"`.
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
    let mut runtime_state = EngineRuntimeState::default();
    let mut hooks = HeadlessOutcomeHooks;
    let mut count = 0usize;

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
        let ctx_msg = || format!("Key script line {} ({})", line_no + 1, step.label);
        let mut quit = false;

        if let Some(action) = step.action {
            let outcome = app.apply(action).with_context(ctx_msg)?;
            runtime_state
                .apply_outcome(app, None, &outcome, &mut hooks)
                .with_context(ctx_msg)?;
            quit |= outcome.quit;
        }
        if !quit {
            for action in step.actions {
                let outcome = app.apply(action).with_context(ctx_msg)?;
                runtime_state
                    .apply_outcome(app, None, &outcome, &mut hooks)
                    .with_context(ctx_msg)?;
                if outcome.quit {
                    quit = true;
                    break;
                }
            }
        }
        if !quit && !step.keys.is_empty() {
            for &decoded in step.keys.decoded() {
                let step_out = cadence_app::router::dispatch_decoded_key(app, decoded);
                runtime_state
                    .apply_outcome(app, None, &step_out, &mut hooks)
                    .with_context(ctx_msg)?;
                if step_out.quit {
                    quit = true;
                    break;
                }
            }
        }
        if !quit {
            if let Some(advance) = &step.advance {
                app.advance(advance).with_context(ctx_msg)?;
            }
        }

        let mut state = serialize_compact_state_json(app);
        if let Some(obj) = state.as_object_mut() {
            obj.insert("quit".into(), serde_json::Value::Bool(quit));
        }
        let project = serde_json::to_value(app.project())?;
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

    Ok(serde_json::json!({
        "ok": true,
        "key_steps": count,
        "revision": app.revision(),
        "title": app.project().meta.title,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::default_demo_project;
    use cadence_app::MemoryHostIo;
    use cadence_core::config::UserConfig;
    use std::sync::Arc;

    fn test_app() -> App {
        App::from_project(
            default_demo_project(&UserConfig::default()),
            Arc::new(MemoryHostIo::default()),
        )
    }

    #[test]
    fn replay_key_script_executes_action_actions_keys_advance_and_expect_in_order() {
        let mut app = test_app();
        let script = concat!(
            r#"{"label":"single action","action":{"op":"set_tempo","bpm":136.0},"expect":{"bpm":136.0,"/meta/bpm":136.0,"font_family":"intel_one_mono","ui_scale":1.0,"cued_section":null}}"#,
            "\n",
            r#"{"label":"batch actions","actions":[{"op":"set_tempo","bpm":140.0},{"op":"set_title","title":"Acid Rig"}],"expect":{"bpm":140.0,"title":"Acid Rig"}}"#,
            "\n",
            r#"{"label":"play + jam + advance","action":{"op":"set_play","playing":true},"keys":["Ctrl+Shift+j"],"advance":"1 bar","expect":{"mode":"JAM","playing":true,"step":16}}"#,
            "\n",
            r#"{"label":"close jam and undo title","keys":["Ctrl+Shift+j","u"],"expect":{"mode":"MAP","title":"Canonical Open-Graph Studio"}}"#,
            "\n"
        );
        let summary = replay_key_script_str(&mut app, script).unwrap();
        assert_eq!(summary["ok"], true);
        assert_eq!(summary["key_steps"], 4);
        assert_eq!(app.project().meta.bpm, 140.0);

        let compact = serialize_compact_state_json(&app);
        assert!(compact.get("focus_id").is_some());
        assert!(compact.get("workspace_mode").is_some());
        assert!(compact.get("lens_stack_depth").is_some());
        assert_eq!(compact.get("mix_focus"), Some(&serde_json::json!(false)));
        assert_eq!(
            compact.get("provenance_open"),
            Some(&serde_json::json!(false))
        );
        assert!(compact.get("drawer_open").is_none());
    }

    #[test]
    fn replay_key_script_rejects_empty_step() {
        let mut app = test_app();
        let err = replay_key_script_str(&mut app, r#"{"label":"noop"}"#).unwrap_err();
        assert!(
            err.to_string().contains("must specify at least one of"),
            "unexpected error: {err:#}"
        );
    }
}
