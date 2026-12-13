//! Performing: launching nodes over the arrangement, live mute and solo,
//! live parameter values, staging, and live edits on the single performance clock.
mod take_files;
use anyhow::{Context, Result};
use cadence_core::live::{beats_until_in, position_label_in, Landed};
use cadence_core::material::{Edit, Id, Launchable};
use cadence_core::params::ParamRef;
use std::path::PathBuf;
pub(crate) use take_files::TakeDestination;
pub(in crate::controller::dispatch) use take_files::{TakeChange, TakeRequest};

/// Pending quantized live change summary projected by [`App::live_state`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LivePendingItem {
    pub id: u64,
    pub at: u64,
    pub label: String,
}

/// Active audition session summary projected by [`App::live_state`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveAuditionSummary {
    pub node: Id,
    pub rack: Id,
    pub anchor: u64,
    pub length: usize,
    pub solo: bool,
}

/// Active take recording summary projected by [`App::live_state`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveTakeSummary {
    pub path: Option<PathBuf>,
    pub start_step: u64,
    pub changes: usize,
}

/// Pure Rust snapshot of live performance, pending changes, audition, and take recording state.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveStateSnapshot {
    pub playing: bool,
    pub step: u64,
    pub next_step: u64,
    pub sequence: u64,
    pub active: Vec<cadence_core::material::Override>,
    pub live_values: Vec<(ParamRef, f32)>,
    pub pending: Vec<LivePendingItem>,
    pub audition: Option<LiveAuditionSummary>,
    pub take_armed: bool,
    pub take: Option<LiveTakeSummary>,
}

/// Keep landed/cancelled status lines readable when many changes fire on the same boundary:
/// up to 3 labels render verbatim; 4+ collapse to the first 2 plus `+{remaining} more`.
pub(super) fn summarize_change_labels(labels: &[String]) -> String {
    if labels.len() <= 3 {
        labels.join(" · ")
    } else {
        let remaining = labels.len() - 2;
        format!("{} · {} · +{remaining} more", labels[0], labels[1])
    }
}

impl crate::Playback {
    /// Format a transport step as its musical `bar.beat.step` song position,
    /// matching the transport header (raw step during solo audition, timeline-mapped
    /// song position otherwise).
    pub fn transport_step_position_label(&self, transport_step: u64) -> String {
        let step = if self.is_solo_auditioning() {
            transport_step
        } else {
            let clamped = transport_step.max(self.performance().heard_segment().from);
            self.song_position(clamped)
        };
        position_label_in(step, &self.document().project().bar_map())
    }

    pub(super) fn landing_message(&self, landed: &[Landed]) -> Option<String> {
        let landed_at = landed.last()?.at;
        let labels: Vec<_> = landed.iter().map(|l| l.label.clone()).collect();
        Some(format!(
            "Landed at {} · {}",
            self.transport_step_position_label(landed_at),
            summarize_change_labels(&labels)
        ))
    }

    pub(crate) fn describe_landing(&self, label: &str, pending_id: Option<u64>) -> String {
        let Some(pending_id) = pending_id else {
            return label.to_owned();
        };
        if !self.performance().playing {
            return label.to_string();
        }
        let Some(pending) = self
            .performance()
            .pending()
            .iter()
            .find(|p| p.id == pending_id)
        else {
            return label.to_string();
        };
        let bar_map = self.document().project().bar_map();
        format!(
            "{label} · lands at {} (in {} beats)",
            self.transport_step_position_label(pending.at),
            beats_until_in(self.performance().next_step, pending.at, &bar_map)
        )
    }
}
impl crate::Document {
    pub(in crate::controller::dispatch) fn add_launchable(
        &self,
        lane: Id,
        entry: Launchable,
    ) -> Result<crate::document::SongEdit> {
        let lane_name = self
            .authored_project()
            .lane(lane)
            .context("Lane missing")?
            .name
            .clone();
        let node_name = self
            .authored_project()
            .node(entry.node)
            .context("Node missing")?
            .display_name();
        Ok(crate::document::SongEdit::new(
            vec![Edit::AddLaunchable { lane, entry }],
            format!("Added {node_name} to {lane_name} launch slots"),
        )
        .focus(crate::workspace::EditFocus::Launch(lane)))
    }

    pub(in crate::controller::dispatch) fn drop_launchable(
        &self,
        lane: Id,
        node: Id,
    ) -> Result<crate::document::SongEdit> {
        let lane_name = self
            .authored_project()
            .lane(lane)
            .context("Lane missing")?
            .name
            .clone();
        let node_name = self
            .authored_project()
            .node(node)
            .map_or_else(|| format!("#{node}"), |n| n.display_name());
        Ok(crate::document::SongEdit::new(
            vec![Edit::DropLaunchable { lane, node }],
            format!("Dropped {node_name} from {lane_name}"),
        ))
    }
}
impl crate::Playback {
    pub fn current_take(&self) -> Option<cadence_core::take::Take> {
        self.takes().snapshot(self.transport_next())
    }

    pub fn take_bar_count(&self) -> usize {
        self.takes()
            .summary(self.transport_next())
            .map_or(0, |summary| summary.bars.len())
    }

    /// Pure Rust snapshot of live performance, pending changes, audition, and take recording state.
    pub fn live_state(&self) -> LiveStateSnapshot {
        let live = &self.performance();
        LiveStateSnapshot {
            playing: self.performance().playing,
            step: self.transport().step,
            next_step: self.performance().next_step,
            sequence: live.sequence,
            active: live.active().to_vec(),
            live_values: live.live_values().to_vec(),
            pending: live
                .pending()
                .iter()
                .map(|p| LivePendingItem {
                    id: p.id,
                    at: p.at,
                    label: p.label.clone(),
                })
                .collect(),
            audition: live.audition.map(|a| LiveAuditionSummary {
                node: a.node,
                rack: a.rack,
                anchor: a.anchor,
                length: a.length,
                solo: a.solo,
            }),
            take_armed: self.takes().armed,
            take: self
                .take_recording()
                .map(|(start_step, changes)| LiveTakeSummary {
                    path: self.takes().active_path().map(PathBuf::from),
                    start_step,
                    changes,
                }),
        }
    }

    /// True while the active take journal has hit its bounded on-disk size cap (`MAX_TAKE_BYTES`).
    pub fn take_capped(&self) -> bool {
        self.takes().is_capped()
    }

    pub fn take_recording(&self) -> Option<(u64, usize)> {
        self.takes().recording()
    }
}

/// How a staged change finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StageChoice {
    Fire,
    Discard,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::DeckView;
    use crate::App;
    use crate::StudioCommand;
    use crate::{Action, DeckKind};
    use cadence_core::live::Change;
    use cadence_core::material::Boundary;
    use cadence_core::material::{NodeType, Project, ValueUnit};
    use cadence_core::params::{ConductorSlotParam, ParamRef, VoiceSlotParam};
    use cadence_core::runtime::AudioSnapshot;

    fn demo_norm_values_node(project: &Project) -> Id {
        project
            .nodes
            .iter()
            .find(|n| project.node_type(n.id).ok() == Some(NodeType::Values(ValueUnit::Normalized)))
            .expect("demo normalized values node")
            .id
    }

    /// The demo with M1 bound to the Saw's cutoff and driven by the demo's contour curve.
    fn app_with_a_driven_macro() -> (App, ParamRef) {
        use cadence_core::rack::{ModuleKind, ModuleParam};

        let mut app = App::new_in_memory(Project::demo(), "live-values.json".into()).unwrap();
        let saw = app
            .document()
            .project()
            .racks
            .iter()
            .find(|r| r.name == "Saw")
            .expect("demo Saw rack");
        let saw_id = saw.id;
        let saw_voice = saw.voice_patch().expect("Saw voice patch");
        let zone_id = saw_voice.zones[0].id;
        let filter_mod_id = saw_voice.zones[0]
            .modules
            .iter()
            .find(|m| matches!(m.kind, ModuleKind::Filter(_)))
            .expect("Saw filter module")
            .id;
        let curve_id = demo_norm_values_node(app.document().project());
        app.apply(Action::BindMacro {
            index: 0,
            target: ParamRef::Module {
                rack: saw_id,
                zone: zone_id,
                module: filter_mod_id,
                param: ModuleParam::Cutoff,
            },
            min: 0.0,
            max: 1.0,
        })
        .unwrap();
        let target = ParamRef::Macro { index: 0 };
        app.apply(Action::AddModulation {
            name: "Sweep".into(),
            target,
            node: curve_id,
        })
        .unwrap();
        (app, target)
    }

    /// The cutoff values the engine is given for the Saw, one per step of the window.
    fn cutoff_lane(app: &App) -> Vec<f32> {
        let lanes = &app.playback().audio_score().mod_lanes;
        assert_eq!(lanes.len(), 1, "only the Saw's cutoff is driven");
        lanes[0].values.clone()
    }

    fn macro_slot(app: &App, slot: usize) -> crate::view::MacroSlotView {
        let frame = app.frame_view(&AudioSnapshot::default(), "test");
        frame
            .decks
            .iter()
            .find_map(|deck| match &deck.view {
                DeckView::Macros(macros) => Some(macros.slots[slot].clone()),
                _ => None,
            })
            .expect("the Macros deck is open")
    }

    #[test]
    fn manual_macro_ride_displays_the_written_value_it_will_restore() {
        let mut app = App::new_in_memory(Project::demo(), "macro.json".into()).unwrap();
        let target = ParamRef::Macro { index: 0 };
        app.apply(Action::SetMacro {
            index: 0,
            value: 0.46,
        })
        .unwrap();
        app.apply(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        let revision = app.document().revision();
        app.apply(Action::LiveValue {
            target,
            value: Some(0.37),
        })
        .unwrap();
        app.apply(crate::pointer::DragOp::SetMacroValue {
            index: 0,
            value: 0.62,
        })
        .unwrap();
        assert_eq!(
            macro_slot(&app, 0).driver_label.as_deref(),
            Some("Base 46%")
        );
        assert!(
            app.status().contains("62% over Base 46%"),
            "{}",
            app.status()
        );
        app.press_keys(["0"]).unwrap();
        assert!(app.status().contains("Base 46%"), "{}", app.status());
        assert_eq!(app.playback().performance().live_value(target), None);
        assert_eq!(app.document().revision(), revision);
    }

    #[test]
    fn riding_a_driven_macro_is_heard_at_once_and_does_not_edit_the_song() {
        let (mut app, target) = app_with_a_driven_macro();
        let curve = cutoff_lane(&app);
        assert!(
            curve.iter().any(|v| (v - curve[0]).abs() > 1e-3),
            "the curve moves the cutoff"
        );
        let revision = app.document().revision();
        let written = app.document().project().macro_control(0).unwrap().value;

        // Riding the macro is heard at once on every step, over the curve.
        app.apply(Action::LiveValue {
            target,
            value: Some(0.3),
        })
        .unwrap();
        assert!(cutoff_lane(&app).iter().all(|v| (v - 0.3).abs() < 1e-6));
        assert_eq!(app.playback().performance().live_value(target), Some(0.3));
        assert!(app.status().contains("live at 30%"), "{}", app.status());

        // The song is untouched: nothing was written and there is nothing to undo.
        assert_eq!(app.document().revision(), revision);
        assert_eq!(
            app.document().project().macro_control(0).unwrap().value,
            written
        );

        // The Macros deck and the top bar say a live value is playing.
        app.apply(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        let slot = macro_slot(&app, 0);
        assert!(slot.live_value);
        assert!((slot.effective_value.unwrap() - 0.3).abs() < 1e-6);
        let frame = app.frame_view(&AudioSnapshot::default(), "test");
        assert_eq!(frame.chrome.live_values, 1);

        // Direct Macro dial drag (`SetMacroValue`) or Radial sculpt scrub moves by live value, and `0` releases.
        app.apply(crate::pointer::DragOp::SetMacroValue {
            index: 0,
            value: 0.31,
        })
        .unwrap();
        assert!((app.playback().performance().live_value(target).unwrap() - 0.31).abs() < 1e-6);
        app.press_keys(["0"]).unwrap();
        assert_eq!(app.playback().performance().live_value(target), None);
        assert_eq!(cutoff_lane(&app), curve);
        assert!(!macro_slot(&app, 0).live_value);
        assert_eq!(app.document().revision(), revision);
    }

    #[test]
    fn a_nudge_starts_from_where_the_curve_has_the_parameter() {
        let (mut app, target) = app_with_a_driven_macro();
        let now = app.parameters().driven_now(target).unwrap();
        assert!(!now.live);
        app.apply(StudioCommand::GoDeck(DeckKind::Macros)).unwrap();
        app.press_keys(["q", "Right", "Esc"]).unwrap();
        let expected = app
            .parameters()
            .param_native_nudge_normalized(target, now.value, 1, false);
        assert!((app.playback().performance().live_value(target).unwrap() - expected).abs() < 1e-6);
    }

    #[test]
    fn live_values_ride_sound_and_score_targets_and_keep_into_curves_or_constants() {
        let (mut app, macro_target) = app_with_a_driven_macro();
        let curve_id = app
            .document()
            .project()
            .driver(macro_target)
            .expect("macro driver")
            .node;

        // Ride a driven macro and verify live_state snapshot.
        app.apply(Action::LiveValue {
            target: macro_target,
            value: Some(0.4),
        })
        .unwrap();
        assert_eq!(
            app.playback().performance().live_value(macro_target),
            Some(0.4)
        );
        let snap = app.playback().live_state();
        assert_eq!(snap.live_values.len(), 1);
        assert_eq!(snap.live_values[0].0, macro_target);
        assert!((snap.live_values[0].1 - 0.4).abs() < 1e-6);

        // Non-destructive Keep inserts a breakpoint on the driving curve and releases live value.
        app.apply(Action::KeepLiveValue {
            target: macro_target,
            flatten: false,
        })
        .unwrap();
        assert_eq!(app.playback().performance().live_value(macro_target), None);
        assert!(app.document().project().driver(macro_target).is_some());
        assert!((app.document().project().value_at(curve_id, 0.0).unwrap() - 0.4).abs() < 1e-5);

        // Flattening Keep removes the driving modulation, writes the constant, and releases.
        app.apply(Action::LiveValue {
            target: macro_target,
            value: Some(0.65),
        })
        .unwrap();
        app.apply(Action::KeepLiveValue {
            target: macro_target,
            flatten: true,
        })
        .unwrap();
        assert_eq!(app.playback().performance().live_value(macro_target), None);
        assert!(app.document().project().driver(macro_target).is_none());
        assert!((app.document().project().macro_control(0).unwrap().value - 0.65).abs() < 1e-6);

        // Score addresses (Song feel, Lane transpose) can also be ridden live and kept.
        let lane0 = app.document().project().lanes[0].id;
        let lane_tr = ParamRef::Lane {
            lane: lane0,
            slot: VoiceSlotParam::Transpose,
        };
        let song_feel = ParamRef::Song {
            slot: ConductorSlotParam::Feel,
        };
        let rev = app.document().revision();
        let tr_norm = VoiceSlotParam::Transpose.normalize(12.0);
        let feel_norm = ConductorSlotParam::Feel.normalize(0.25);
        app.apply(Action::LiveValue {
            target: lane_tr,
            value: Some(tr_norm),
        })
        .unwrap();
        app.apply(Action::LiveValue {
            target: song_feel,
            value: Some(feel_norm),
        })
        .unwrap();
        assert_eq!(
            app.document().revision(),
            rev,
            "live score values do not mutate song"
        );
        assert_eq!(app.playback().performance().live_values().len(), 2);

        app.apply(Action::KeepAllLiveValues { flatten: false })
            .unwrap();
        assert!(app.playback().performance().live_values().is_empty());
        assert_eq!(
            app.document()
                .project()
                .lane(lane0)
                .unwrap()
                .voice
                .transpose,
            Some(12)
        );
        assert!((app.document().project().feel.unwrap() - 0.25).abs() < 1e-4);

        // Missing entities are rejected cleanly.
        assert!(app
            .apply(Action::LiveValue {
                target: ParamRef::Macro { index: 5 },
                value: Some(0.5),
            })
            .is_err());
    }

    #[test]
    fn a_parameter_a_curve_writes_directly_is_ridden_from_its_own_control() {
        use cadence_core::mixer::{OutParam, RackRef};
        let mut app = App::new_in_memory(Project::demo(), "live-values.json".into()).unwrap();
        let rack = app.document().project().racks[0].clone();
        let curve_id = demo_norm_values_node(app.document().project());
        let address = ParamRef::Out {
            rack: RackRef::Rack(rack.id),
            param: OutParam::Pan,
        };
        app.apply(Action::AddModulation {
            name: "Drift".into(),
            target: address,
            node: curve_id,
        })
        .unwrap();
        let target = app
            .parameters()
            .driven_target(address)
            .expect("the curve writes the pan");
        let written = app.document().project().rack(rack.id).unwrap().out.pan;
        let revision = app.document().revision();
        let now = app.parameters().driven_now(target).unwrap().value;

        // The nudge that would edit the pan rides it instead, by parameter-native pan step.
        app.apply(crate::HandGesture::Nudge {
            address,
            direction: 1,
            coarse: true,
            repeat: false,
        })
        .unwrap();
        let expected = app
            .parameters()
            .param_native_nudge_normalized(address, now, 1, true);
        let ridden = app
            .playback()
            .performance()
            .live_value(target)
            .expect("a live value");
        assert!((ridden - expected).abs() < 1e-5, "{ridden} vs {expected}");
        assert_eq!(
            app.document().project().rack(rack.id).unwrap().out.pan,
            written
        );
        assert_eq!(app.document().revision(), revision);
        let mut live_cache = crate::view::live_params::LiveParamCache::default();
        assert_eq!(
            app.projection(&Default::default())
                .evaluate_live_param_cached(address, 0.0, &mut live_cache),
            Some(ridden)
        );
        assert!(app
            .projection(&Default::default())
            .param_driver_pills_cached(address, &mut live_cache)
            .contains(&"LIVE".to_string()));

        // Reset releases it; a second reset is the ordinary reset to the default.
        app.apply(crate::HandGesture::Reset(address)).unwrap();
        assert_eq!(app.playback().performance().live_value(target), None);
        assert_eq!(app.document().revision(), revision);
        assert!(!app
            .projection(&Default::default())
            .param_driver_pills_cached(address, &mut live_cache)
            .contains(&"LIVE".to_string()));

        // A rack's out gain curve scales its fader, so the fader stays an ordinary edit.
        let gain = ParamRef::Out {
            rack: RackRef::Rack(app.document().project().racks[0].id),
            param: OutParam::Gain,
        };
        assert_eq!(app.parameters().driven_target(gain), None);
    }

    #[test]
    fn an_armed_take_records_live_values() {
        use cadence_core::take::TakeChange;
        let (mut app, target) = app_with_a_driven_macro();
        app.apply(Action::SetTakeArmed { armed: true }).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.apply(crate::Action::Advance { steps: 8 }).unwrap();
        app.apply(Action::LiveValue {
            target,
            value: Some(0.25),
        })
        .unwrap();
        app.apply(crate::Action::Advance { steps: 8 }).unwrap();
        app.apply(Action::LiveValue {
            target,
            value: None,
        })
        .unwrap();
        let take = app.playback().current_take().expect("a take is recording");
        let ridden: Vec<_> = take
            .events
            .iter()
            .filter_map(|event| match &event.change {
                TakeChange::LiveValue { target: t, value } if *t == target => {
                    Some((event.at, *value))
                }
                _ => None,
            })
            .collect();
        assert_eq!(ridden.len(), 2, "{ridden:?}");
        assert_eq!(ridden[0].1, Some(0.25));
        assert_eq!(ridden[1].1, None);
        assert!(ridden[1].0 > ridden[0].0);
    }

    #[test]
    fn immediate_landing_does_not_report_unrelated_pending_item_step() {
        let mut project = Project::demo();
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 4;
        let lane0 = project.lanes[0].id;
        let lane1 = project.lanes[1].id;
        let node0 = project.lanes[0].placements[0].node;
        let node1 = project.lanes[1].placements[0].node;
        let mut app = App::new_in_memory(project, "landing-id.json".into()).unwrap();

        app.apply(Action::Play { playing: true }).unwrap();
        // Step 18: 2 steps past bar 1 (within 4-step late tolerance of bar 1),
        // while the next 2-bar boundary lies ahead at step 32 (outside tolerance of step 0).
        app.apply(crate::Action::Advance { steps: 18 }).unwrap();

        // Queue a future 2-bar launch on lane0 (remains pending at step 32).
        app.apply(Action::Launch {
            lane: lane0,
            entry: Launchable::new(node0),
            at: Some(Boundary::Bars { count: 2 }),
        })
        .unwrap();
        assert!(app.status().contains("lands at"), "{}", app.status());
        assert_eq!(app.playback().performance().pending().len(), 1);

        // Trigger a Bar launch on lane1: late tolerance snaps it to step 16 (< next_step = 18),
        // so `land_due()` lands it immediately while lane0 stays pending at step 32.
        app.apply(Action::Launch {
            lane: lane1,
            entry: Launchable::new(node1),
            at: Some(Boundary::Bar),
        })
        .unwrap();
        assert!(
            !app.status().contains("lands at"),
            "immediate landing must not report earlier unrelated pending item: {}",
            app.status()
        );
        assert_eq!(app.playback().performance().pending().len(), 1);
    }

    #[test]
    fn record_landed_and_describe_landing_report_song_position_after_cue_and_loop() {
        let mut project = Project::demo();
        project.bars = cadence_core::domain::BarCount::new(164).unwrap();
        project.timing.launch = Boundary::Bar;
        project.timing.late_tolerance_steps = 0;
        let lane_id = project.lanes[0].id;
        let node_id = project.lanes[0].placements[0].node;
        let mut app = App::new_in_memory(project, "landed-song-bar.json".into()).unwrap();

        // Advance 34 bars of transport from bar 1, then schedule a loop over bars 137-144.
        app.apply(Action::Play { playing: true }).unwrap();
        app.apply(crate::Action::Advance { steps: 34 * 16 - 4 })
            .unwrap();
        app.apply(Action::SetLoopRegion {
            start_step: 136 * 16,
            length_steps: 8 * 16,
        })
        .unwrap();
        assert!(
            app.status().contains("lands at 137.1.1"),
            "pending loop should report song position 137.1.1, got: {}",
            app.status()
        );
        app.apply(crate::Action::Advance { steps: 5 }).unwrap();
        assert!(
            app.status().contains("Landed at 137.1.1 · Looping bars 137–144"),
            "landed loop must report song bar 137.1.1 (not raw elapsed transport bar 035.1.1), got: {}",
            app.status()
        );
        assert_eq!(app.playback().song_step_heard() / 16 + 1, 137);

        // Launching a lane node while playing inside bars 137-144 also reports song position (138.1.1).
        app.apply(Action::Launch {
            lane: lane_id,
            entry: Launchable::new(node_id),
            at: Some(Boundary::Bar),
        })
        .unwrap();
        assert!(
            app.status().contains("lands at 138.1.1"),
            "pending launch inside loop should report 138.1.1, got: {}",
            app.status()
        );
        app.apply(crate::Action::Advance { steps: 16 }).unwrap();
        assert!(
            app.status().contains("Landed at 138.1.1"),
            "landed launch inside loop must report song position 138.1.1, got: {}",
            app.status()
        );

        // Late-tolerance snap right after cueing mid-bar to bar 137 clamps to segment start
        // rather than falling back to the end of the song.
        app.apply(Action::Stop).unwrap();
        app.apply(Action::Stop).unwrap();
        app.apply(Action::Play { playing: true }).unwrap();
        app.apply(crate::Action::Advance { steps: 1 }).unwrap();
        app.apply(Action::CueSong {
            step: 136 * 16,
            play: true,
        })
        .unwrap();
        assert_eq!(app.playback().performance().heard_segment().from, 1);
        assert_eq!(app.playback().transport_step_position_label(0), "137.1.1");
        let description = app
            .playback()
            .landing_message(&[Landed {
                at: 0,
                change: Change::ReleaseAll,
                label: "release all".into(),
            }])
            .unwrap();
        assert_eq!(description, "Landed at 137.1.1 · release all");
    }

    #[test]
    fn record_landed_keeps_up_to_three_labels_verbatim_and_summarizes_larger_batches() {
        let app = App::new_in_memory(Project::demo(), "landed-summary.json".into()).unwrap();
        let make_batch = |count: usize| -> Vec<Landed> {
            (1..=count)
                .map(|i| Landed {
                    at: 16,
                    change: Change::ReleaseAll,
                    label: format!("Edit step {i}"),
                })
                .collect()
        };

        let description = app.playback().landing_message(&make_batch(3)).unwrap();
        assert_eq!(
            description,
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · Edit step 3"
        );

        let description = app.playback().landing_message(&make_batch(4)).unwrap();
        assert_eq!(
            description,
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · +2 more"
        );

        let description = app.playback().landing_message(&make_batch(16)).unwrap();
        assert_eq!(
            description,
            "Landed at 002.1.1 · Edit step 1 · Edit step 2 · +14 more"
        );
        assert!(
            description.len() < 80,
            "summarized landed status must stay compact, got {} chars: {}",
            description.len(),
            description
        );
    }
}
