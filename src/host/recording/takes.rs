//! Streaming `.take.jsonl` performance journal (`HostTakeRecorder`) and session
//! replay helper (`replay_take_into_app`).

use anyhow::{Context, Result};
use cadence_app::{App, AppOutcome};
use cadence_core::config::UserConfig;
use cadence_core::graph::{NodeBody, NodeId, NoteSpan, ParamTarget, Project};
use cadence_core::store::{SessionDir, DEFAULT_UNKEPT_TAKES};
use cadence_core::take::{
    Take, TakeChange, TakeHeader, TakeJournal, TakeJournalSink, MAX_TAKE_BYTES,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
struct ObservedAppSnapshot {
    revision: u64,
    project: Arc<Project>,
    cued_section: Option<(NodeId, Option<u8>)>,
    vamp: bool,
    live_values: BTreeMap<ParamTarget, f32>,
}

impl ObservedAppSnapshot {
    fn capture(app: &App) -> Self {
        Self {
            revision: app.revision(),
            project: app.project_arc(),
            cued_section: app.transport().cued_section,
            vamp: app.transport().vamp,
            live_values: app.live_values().clone(),
        }
    }
}

/// Streaming `.take.jsonl` performance recorder observing [`App`] state transitions
/// for both explicit `--record-take <path>` and session `UserConfig::auto_record_takes`.
#[derive(Default)]
pub struct HostTakeRecorder {
    explicit_journal: Option<TakeJournal>,
    session_dir: Option<SessionDir>,
    session_journal: Option<TakeJournal>,
    baseline: Option<ObservedAppSnapshot>,
    warned_capped: bool,
}

impl HostTakeRecorder {
    pub fn new(session_dir: Option<SessionDir>) -> Self {
        Self {
            explicit_journal: None,
            session_dir,
            session_journal: None,
            baseline: None,
            warned_capped: false,
        }
    }

    /// Open an explicit `--record-take <path>` journal starting at `app.transport.step`.
    pub fn start_explicit_path(&mut self, path: PathBuf, app: &App) -> Result<()> {
        let header = build_take_header(app);
        let sink = cadence_core::take::open_disk_journal_sink(path.clone())?;
        let journal = TakeJournal::open_with_sink(Some(path), Some(sink), header)?;
        self.explicit_journal = Some(journal);
        self.baseline = Some(ObservedAppSnapshot::capture(app));
        Ok(())
    }

    /// Open an explicit journal backed by a custom [`TakeJournalSink`] (for hermetic tests).
    pub fn start_with_sink(&mut self, sink: Box<dyn TakeJournalSink>, app: &App) -> Result<()> {
        let header = build_take_header(app);
        let journal = TakeJournal::open_with_sink(None, Some(sink), header)?;
        self.explicit_journal = Some(journal);
        self.baseline = Some(ObservedAppSnapshot::capture(app));
        Ok(())
    }

    #[inline]
    pub fn is_recording(&self) -> bool {
        self.explicit_journal.is_some() || self.session_journal.is_some()
    }

    /// Observe `app` at `current_step`, starting/stopping auto-session takes and streaming
    /// diffed [`TakeChange`] events + periodic bar marks.
    pub fn observe(&mut self, app: &mut App, current_step: u64) {
        self.observe_with_outcome(app, current_step, None);
    }

    /// Observe `app` with optional [`AppOutcome`] fast-path hints so single-parameter
    /// `SetParam` / `ResetParam` edits stream compact `TakeChange::Param` records
    /// without deep graph diffs or full-project JSON dumps.
    pub fn observe_with_outcome(
        &mut self,
        app: &mut App,
        current_step: u64,
        outcome: Option<&AppOutcome>,
    ) {
        self.sync_auto_session_journal(app, current_step);
        if !self.is_recording() {
            self.baseline = None;
            return;
        }
        let Some(prev) = self.baseline.as_ref() else {
            self.baseline = Some(ObservedAppSnapshot::capture(app));
            return;
        };

        let mut changes: Vec<(&'static str, TakeChange)> = Vec::new();

        for (&target, &val) in app.live_values() {
            if prev.live_values.get(&target).copied() != Some(val) {
                changes.push((
                    "live_value",
                    TakeChange::LiveValue {
                        target,
                        value: Some(val),
                    },
                ));
            }
        }
        for &target in prev.live_values.keys() {
            if !app.live_values().contains_key(&target) {
                changes.push((
                    "release_live",
                    TakeChange::LiveValue {
                        target,
                        value: None,
                    },
                ));
            }
        }

        if app.transport().cued_section != prev.cued_section {
            let (section, pass) = match app.transport().cued_section {
                Some((s, p)) => (Some(s), p),
                None => (None, None),
            };
            changes.push(("cue_section", TakeChange::CueSection { section, pass }));
        }
        if app.transport().vamp != prev.vamp {
            changes.push((
                "set_vamp",
                TakeChange::SetVamp {
                    vamp: app.transport().vamp,
                },
            ));
        }
        if app.revision() != prev.revision {
            if let Some((target, norm, _)) = outcome.and_then(|o| o.mutated_param) {
                changes.push(("set_param", TakeChange::Param { target, norm }));
            } else {
                changes.push(classify_project_change(&prev.project, app.project()));
            }
        }

        let mut any_capped = false;
        for journal in [
            self.explicit_journal.as_mut(),
            self.session_journal.as_mut(),
        ]
        .into_iter()
        .flatten()
        {
            journal.advance_to(current_step);
            for (lbl, chg) in &changes {
                journal.record(current_step, *lbl, chg.clone());
            }
            any_capped |= journal.is_capped();
        }

        if any_capped && !self.warned_capped {
            self.warned_capped = true;
            app.set_status(format!(
                "Take journal reached {} MiB cap; further events skipped",
                MAX_TAKE_BYTES / (1024 * 1024)
            ));
        }
        if !changes.is_empty() || app.revision() != prev.revision {
            self.baseline = Some(ObservedAppSnapshot::capture(app));
        }
    }

    fn sync_auto_session_journal(&mut self, app: &App, current_step: u64) {
        let should_run = app.config().auto_record_takes && app.transport().playing;
        if should_run && self.session_journal.is_none() {
            if let Some(dir) = &self.session_dir {
                if let Ok(path) = dir.next_take_path() {
                    let header = build_take_header(app);
                    if let Ok(sink) = cadence_core::take::open_disk_journal_sink(path.clone()) {
                        if let Ok(j) = TakeJournal::open_with_sink(Some(path), Some(sink), header) {
                            self.session_journal = Some(j);
                            if self.baseline.is_none() {
                                self.baseline = Some(ObservedAppSnapshot::capture(app));
                            }
                        }
                    }
                }
            }
        } else if !app.transport().playing {
            if let Some(journal) = self.session_journal.take() {
                let _ = journal.seal(current_step);
                if let Some(dir) = &self.session_dir {
                    let _ = dir.prune_takes(DEFAULT_UNKEPT_TAKES);
                }
            }
        }
    }

    /// Seal all active take journals cleanly on shutdown, returning any sealed explicit [`Take`].
    pub fn seal_all(&mut self, end_step: u64) -> Result<Option<Take>> {
        if let Some(session_j) = self.session_journal.take() {
            let _ = session_j.seal(end_step);
            if let Some(dir) = &self.session_dir {
                let _ = dir.prune_takes(DEFAULT_UNKEPT_TAKES);
            }
        }
        self.baseline = None;
        match self.explicit_journal.take() {
            Some(explicit) => explicit.seal(end_step),
            None => Ok(None),
        }
    }
}

fn build_take_header(app: &App) -> TakeHeader {
    let mut header = TakeHeader::new(app.project(), app.transport().step);
    header.active_section = Some(app.nav().active_section);
    header.vamp = app.transport().vamp;
    header.live_values = app.live_values().clone();
    header
}

fn classify_project_change(prev: &Project, next: &Project) -> (&'static str, TakeChange) {
    if prev.meta == next.meta
        && prev.start_section == next.start_section
        && prev.graph.nodes().len() == next.graph.nodes().len()
        && prev.graph.wires() == next.graph.wires()
        && prev.graph.groups() == next.graph.groups()
    {
        let mut diff_nodes: Vec<NodeId> = Vec::new();
        for (&nid, pn) in prev.graph.nodes() {
            let Some(nn) = next.graph.node(nid) else {
                diff_nodes.clear();
                break;
            };
            if pn != nn {
                diff_nodes.push(nid);
                if diff_nodes.len() > 1 {
                    break;
                }
            }
        }
        if diff_nodes.len() == 1 {
            let nid = diff_nodes[0];
            let pn = &prev.graph.nodes()[&nid];
            let nn = &next.graph.nodes()[&nid];
            if pn.name == nn.name && pn.group == nn.group && pn.body == nn.body {
                if pn.muted != nn.muted && pn.solo == nn.solo {
                    return (
                        "node_mute",
                        TakeChange::NodeMute {
                            node: nid,
                            muted: nn.muted,
                        },
                    );
                }
                if pn.solo != nn.solo && pn.muted == nn.muted {
                    return (
                        "node_solo",
                        TakeChange::NodeSolo {
                            node: nid,
                            solo: nn.solo,
                        },
                    );
                }
            }
            if pn.name == nn.name && pn.muted == nn.muted && pn.solo == nn.solo {
                if let (NodeBody::Notes(pns), NodeBody::Notes(nns)) = (&pn.body, &nn.body) {
                    if nns.events.len() == pns.events.len() + 1
                        && nns.events[..pns.events.len()] == pns.events[..]
                    {
                        let span: NoteSpan = nns.events[pns.events.len()].clone();
                        return (
                            "recorded_note",
                            TakeChange::RecordedNote { node: nid, span },
                        );
                    }
                }
            }
        }
    }
    (
        "replace_project",
        TakeChange::ReplaceProject {
            project: Box::new(next.clone()),
        },
    )
}

/// Replay a loaded [`Take`] onto a fresh [`App`] initialized with `config` and `host_io`.
pub fn replay_take_into_app(
    take: &Take,
    config: UserConfig,
    host_io: std::sync::Arc<dyn cadence_app::HostIo>,
) -> Result<App> {
    let states = take.replay_states()?;
    let (_, final_state) = states.last().context("Take produced no replay states")?;
    let mut app = App::from_project_with_config((*final_state.project).clone(), config, host_io);
    if let Some(sec) = final_state.active_section {
        if app.project().graph.node(sec).is_some() {
            app.commit_center(sec);
        }
    }
    app.restore_replay_state(
        final_state.active_section,
        final_state
            .cued_section
            .map(|cued| (cued, final_state.cued_pass)),
        final_state.vamp,
        take.end_step,
        final_state.live_values.clone(),
    );
    Ok(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_app::{Action, CoreHostIo};
    use cadence_core::graph::{MacroSpec, PitchSpec};
    use cadence_core::take::MemoryJournalSink;
    use std::sync::{Arc, Mutex};

    #[test]
    fn host_take_recorder_streams_compact_diffs_and_roundtrips_replay() {
        let mut proj = Project::new("Take Host");
        let mac = proj
            .graph
            .insert_node("Sweep", NodeBody::Macro(MacroSpec::default()))
            .unwrap();
        let notes = proj
            .graph
            .insert_node("Lead Notes", NodeBody::Notes(Default::default()))
            .unwrap();
        let mut app = App::from_project(proj, Arc::new(CoreHostIo));

        let sealed_bytes: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&sealed_bytes);
        let sink = MemoryJournalSink::with_on_seal(move |bytes| {
            *slot.lock().unwrap() = Some(bytes);
            Ok(())
        });

        let mut rec = HostTakeRecorder::new(None);
        rec.start_with_sink(Box::new(sink), &app).unwrap();

        let target = ParamTarget::node(mac, MacroSpec::PARAM_VALUE);
        app.apply(Action::LiveValue { target, norm: 0.75 }).unwrap();
        rec.observe(&mut app, 8);

        app.apply(Action::SetVamp { enabled: true }).unwrap();
        rec.observe(&mut app, 12);

        let start_sec = app.project().start_section;
        app.apply(Action::CueSection {
            section: Some(start_sec),
            pass: Some(2),
        })
        .unwrap();
        rec.observe(&mut app, 14);

        app.apply(Action::SetNodeMute {
            node: mac,
            muted: true,
        })
        .unwrap();
        rec.observe(&mut app, 16);

        app.apply(Action::SetNote {
            node: notes,
            note: NoteSpan::at_step(4, PitchSpec::Midi(64)),
        })
        .unwrap();
        rec.observe(&mut app, 20);

        let sealed = rec.seal_all(32).unwrap().expect("non-empty take");
        assert_eq!(sealed.events.len(), 5);
        assert!(matches!(
            sealed.events[0].change,
            TakeChange::LiveValue {
                value: Some(v),
                ..
            } if (v - 0.75).abs() < 1e-6
        ));
        assert!(matches!(
            sealed.events[1].change,
            TakeChange::SetVamp { vamp: true }
        ));
        assert!(matches!(
            sealed.events[2].change,
            TakeChange::CueSection {
                section: Some(sec),
                pass: Some(2),
            } if sec == start_sec
        ));
        assert!(matches!(
            sealed.events[3].change,
            TakeChange::NodeMute {
                node,
                muted: true
            } if node == mac
        ));
        assert!(matches!(
            sealed.events[4].change,
            TakeChange::RecordedNote { node, .. } if node == notes
        ));

        let raw = sealed_bytes.lock().unwrap().clone().unwrap();
        let parsed = Take::from_jsonl_bytes(&raw, false).unwrap();
        let replayed =
            replay_take_into_app(&parsed, UserConfig::default(), Arc::new(CoreHostIo)).unwrap();
        assert!(replayed.transport().vamp);
        assert_eq!(
            replayed.transport().cued_section,
            Some((start_sec, Some(2)))
        );
        assert_eq!(replayed.live_values().get(&target), Some(&0.75));
        assert!(replayed.project().graph.node(mac).unwrap().muted);
    }

    #[test]
    fn observe_with_outcome_emits_compact_param_change_for_set_param() {
        let mut proj = Project::new("Param Take Fast Path");
        let flt = proj
            .graph
            .insert_node(
                "Filter",
                NodeBody::Filter(cadence_core::rack::FilterModule::default()),
            )
            .unwrap();
        let mut app = App::from_project(proj, Arc::new(CoreHostIo));

        let sealed_bytes: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&sealed_bytes);
        let sink = MemoryJournalSink::with_on_seal(move |bytes| {
            *slot.lock().unwrap() = Some(bytes);
            Ok(())
        });
        let mut rec = HostTakeRecorder::new(None);
        rec.start_with_sink(Box::new(sink), &app).unwrap();

        let target = ParamTarget::node(flt, cadence_core::graph::ParamId(1));
        let out = app
            .apply(Action::SetParam {
                target,
                value: cadence_app::ParamValueInput::Norm(0.625),
            })
            .unwrap();
        rec.observe_with_outcome(&mut app, 4, Some(&out));

        let sealed = rec.seal_all(16).unwrap().expect("non-empty take");
        assert_eq!(sealed.events.len(), 1);
        assert!(
            matches!(
                sealed.events[0].change,
                TakeChange::Param { target: t, norm } if t == target && (norm - 0.625).abs() < 1e-4
            ),
            "SetParam must emit compact TakeChange::Param instead of ReplaceProject: {:?}",
            sealed.events[0].change
        );

        let raw = sealed_bytes.lock().unwrap().clone().unwrap();
        let parsed = Take::from_jsonl_bytes(&raw, false).unwrap();
        let replayed =
            replay_take_into_app(&parsed, UserConfig::default(), Arc::new(CoreHostIo)).unwrap();
        let actual = replayed
            .project()
            .graph
            .node(flt)
            .unwrap()
            .body
            .read_param_norm(cadence_core::graph::ParamId(1))
            .unwrap();
        assert!(
            (actual - 0.625).abs() < 1e-4,
            "replayed TakeChange::Param must restore exact param value: got {actual}"
        );
    }
}
