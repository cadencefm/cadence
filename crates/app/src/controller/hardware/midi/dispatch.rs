//! Map hardware gestures onto typed musical operations and their controller feedback.
use super::{Surface, RELATIVE_STEP};
use crate::live_session::{MixFlag, SwitchIntent};
use crate::*;
use cadence_core::midi_map::{
    MidiFeedback, MidiMapping, MidiSource, MidiTarget, MidiTransportAction as Transport,
    MidiValueMode,
};
use cadence_core::runtime::MidiMessage;
use std::time::Instant;

/// Narrow transport/performance operations a hardware MIDI transport button can trigger.
pub(in crate::controller) enum MidiTransportOp {
    Play,
    PlayPause,
    Stop,
    ToggleRecord,
    ClearLoop,
    LoopSection,
    KeepAllOverrides,
}

/// Narrow outcomes emitted by [`Hardware::resolve_midi_input`].
/// `Hardware` never commits document transactions or mutates workspace state directly.
pub(in crate::controller) enum MidiInputOutcome {
    Lost {
        outcome: Outcome,
        warning: Option<String>,
    },
    Device(super::super::devices::DeviceUpdate),
    Done(Outcome),
    Steps {
        source: String,
        value: String,
        steps: Vec<MidiStep>,
    },
}

/// One resolved hardware MIDI gesture ready for the session facade to dispatch.
pub(in crate::controller) enum MidiStep {
    Unmapped,
    Immediate {
        outcome: Outcome,
        status: Option<String>,
        display: Option<(String, String)>,
        log_label: String,
    },
    Live {
        op: LiveOp,
        line1: String,
        line2: String,
    },
    Switch {
        lane: Id,
        flag: MixFlag,
        intent: SwitchIntent,
    },
    Transport {
        op: MidiTransportOp,
        label: &'static str,
    },
    Author {
        op: SongOp,
        status: String,
        line1: String,
        line2: String,
    },
    Navigate(isize),
    ConfirmLearn,
    ConfirmDevice,
    ConfirmOpenCurrent,
    ConfirmPlayOrStopPreview,
    Control {
        source: MidiSource,
        change: ControlMove,
    },
    Note {
        outcome: Outcome,
        note: u8,
        velocity: cadence_core::domain::Velocity,
        lane: Option<Id>,
        record: bool,
    },
}

/// Narrow outcome emitted by [`Hardware::request_midi_learn`].
pub(in crate::controller) enum MidiLearnOutcome {
    Cancelled {
        outcome: Box<Outcome>,
        status: &'static str,
    },
    Notice(&'static str),
    Start(super::super::devices::DeviceChoice),
}

/// Narrow outcome emitted by [`Hardware::request_unlearn_midi`].
pub(in crate::controller) enum MidiUnlearnOutcome {
    NoneSelected(&'static str),
    Updated(Box<super::super::devices::DeviceUpdate>),
}

pub(in crate::controller) enum Operation {
    Launch {
        lane: Id,
        entry: cadence_core::material::Launchable,
    },
    Transport {
        op: MidiTransportOp,
        label: &'static str,
    },
    Section(usize),
    Switch {
        lane: Id,
        flag: MixFlag,
        intent: SwitchIntent,
    },
    Note {
        channel: u8,
        note: u8,
        velocity: cadence_core::domain::Velocity,
    },
    Navigate(isize),
    Confirm,
    Tap,
    Control {
        mapping: MidiMapping,
        address: ParamRef,
        raw: u8,
        continuous: bool,
    },
    Unmapped,
}

#[derive(Clone, Copy)]
pub(in crate::controller) struct ControlMove {
    pub address: ParamRef,
    pub position: f32,
    pub continuous: bool,
}

impl Surface<'_> {
    pub(super) fn mapping(&self, mapping: &MidiMapping, message: MidiMessage) -> Option<Operation> {
        let raw = match message {
            MidiMessage::Control { value, .. } => value,
            MidiMessage::NoteOn { velocity, .. } => velocity,
            MidiMessage::NoteOff { .. } => 0,
            MidiMessage::PitchBend { value, .. } => {
                (((i32::from(value) + 8192) * 127) / 16383).clamp(0, 127) as u8
            }
            _ => return None,
        };
        Some(match mapping.target {
            MidiTarget::Transport { action } => return self.transport(mapping, action, raw),
            MidiTarget::LaunchSection { index } if raw != 0 => Operation::Section(index),
            MidiTarget::LaunchLaneSlot {
                lane_index,
                slot_index,
            } if raw != 0 => {
                let lane = self.project.lanes.get(lane_index)?;
                let entry = *lane.launch.get(slot_index)?;
                Operation::Launch {
                    lane: lane.id,
                    entry,
                }
            }
            MidiTarget::LaunchSection { .. } | MidiTarget::LaunchLaneSlot { .. } => return None,
            MidiTarget::MuteLane { lane_index } | MidiTarget::SoloLane { lane_index } => {
                let lane = self.project.lanes.get(lane_index)?.id;
                let flag = if matches!(mapping.target, MidiTarget::MuteLane { .. }) {
                    MixFlag::Mute
                } else {
                    MixFlag::Solo
                };
                let intent = match mapping.mode {
                    MidiValueMode::Momentary => SwitchIntent::Set(raw > 0),
                    _ if raw > 0 => SwitchIntent::Toggle,
                    _ => return None,
                };
                Operation::Switch { lane, flag, intent }
            }
            target => Operation::Control {
                mapping: mapping.clone(),
                address: self.resolve_target_param(target)?,
                raw,
                continuous: matches!(
                    message,
                    MidiMessage::Control { .. } | MidiMessage::PitchBend { .. }
                ),
            },
        })
    }

    fn transport(&self, mapping: &MidiMapping, action: Transport, raw: u8) -> Option<Operation> {
        use Transport::*;
        if raw == 0 && action != NavigateControl {
            return None;
        }
        let op = match action {
            NavigateControl => {
                let delta = match mapping.mode {
                    MidiValueMode::RelativeSigned | MidiValueMode::RelativeOffset64 => {
                        mapping.mode.decode_relative_delta(raw)?
                    }
                    _ => {
                        if raw >= 64 {
                            1
                        } else {
                            -1
                        }
                    }
                };
                return Some(Operation::Navigate(
                    isize::from(delta) * if mapping.invert { -1 } else { 1 },
                ));
            }
            PlayPause => MidiTransportOp::PlayPause,
            Stop => MidiTransportOp::Stop,
            Record => MidiTransportOp::ToggleRecord,
            LoopToggle if self.playback.playing_loop().is_some() => MidiTransportOp::ClearLoop,
            LoopToggle => MidiTransportOp::LoopSection,
            TapTempo => return Some(Operation::Tap),
            PrevSection | NextSection => {
                let count = self.project.sections.len();
                if count == 0 {
                    return None;
                }
                let current = self.current_section_index().unwrap_or_default();
                return Some(Operation::Section(if action == NextSection {
                    (current + 1) % count
                } else {
                    (current + count - 1) % count
                }));
            }
            ConfirmControl => return Some(Operation::Confirm),
            KeepLive => MidiTransportOp::KeepAllOverrides,
        };
        Some(Operation::Transport {
            op,
            label: action.label(),
        })
    }

    pub(in crate::controller) fn controller_label(
        &self,
        address: ParamRef,
        position: f32,
        recorded: bool,
    ) -> Result<(String, String)> {
        if let ParamRef::Macro { index } = address {
            let name = self.project.macro_control(index).map_or_else(
                || cadence_core::macros::MacroControl::default_name(index),
                |m| m.name.clone(),
            );
            return Ok((
                format!("M{} {name}", index + 1),
                format!("{:.0}%", position * 100.),
            ));
        }
        let (_, name, display) = self
            .parameters
            .resolve_param_normalized_display(address, position)?;
        Ok((
            name,
            if recorded && address.is_out_gain() {
                format!("{:.0}%", position * 100.)
            } else {
                display
            },
        ))
    }

    pub(in crate::controller) fn selection_display(&self, status: &str) -> (String, String) {
        if self.editor.devices_focused() {
            return self.hardware.selected_device_label();
        }
        if self.editor.macros_focused() {
            let index = self.workspace.macros().slot();
            let name = self.project.macro_control(index).map_or_else(
                || cadence_core::macros::MacroControl::default_name(index),
                |m| m.name.clone(),
            );
            return (
                format!("M{} {name}", index + 1),
                format!("{:.0}%", self.parameters.macro_position(index) * 100.),
            );
        }
        if self.editor.deck_focused() {
            if let Some(row) = self.controls().selected() {
                return (row.label, row.display);
            }
        }
        (
            self.workspace
                .layout()
                .focused()
                .map_or_else(|| "Navigate".into(), |deck| deck.label(self.project)),
            status.to_owned(),
        )
    }

    pub(in crate::controller) fn switch_display(
        &self,
        lane: Id,
        flag: MixFlag,
    ) -> (String, String) {
        let name = self
            .project
            .lane(lane)
            .map_or_else(|| "Lane".into(), |l| l.name.clone());
        let active =
            self.playback
                .stage()
                .effective_lane_flag(self.playback.document(), lane, flag);
        let label = match (flag, active) {
            (MixFlag::Mute, true) => "Muted",
            (MixFlag::Mute, false) => "Unmuted",
            (MixFlag::Solo, true) => "Solo ON",
            (MixFlag::Solo, false) => "Solo OFF",
        };
        (name, label.to_string())
    }
}

pub(in crate::controller) enum Turn {
    Ignore,
    PickupWait(MidiFeedback, String),
    Apply(f32),
}

impl Turn {
    pub(in crate::controller::hardware) fn decode(
        capture: &mut CaptureSession,
        pickup: bool,
        mapping: &MidiMapping,
        raw_u8: u8,
        current: f32,
        macro_name: Option<(u8, &str)>,
    ) -> Self {
        let (label, display) = match macro_name {
            Some((i, name)) => (format!("M{} {name}", i + 1), name),
            None => (mapping.label.clone(), mapping.label.as_str()),
        };
        match mapping.mode {
            MidiValueMode::RelativeSigned | MidiValueMode::RelativeOffset64 => {
                let Some(delta) = mapping.mode.decode_relative_delta(raw_u8) else {
                    return Turn::Ignore;
                };
                let sign = if mapping.invert { -1.0 } else { 1.0 };
                let next = (current + f32::from(delta) * RELATIVE_STEP * sign)
                    .clamp(mapping.min.min(mapping.max), mapping.min.max(mapping.max))
                    .clamp(0.0, 1.0);
                Turn::Apply(next)
            }
            MidiValueMode::Toggle => {
                if raw_u8 == 0 {
                    return Turn::Ignore;
                }
                Turn::Apply(if current < 0.5 {
                    mapping.max
                } else {
                    mapping.min
                })
            }
            MidiValueMode::Momentary => {
                Turn::Apply(if raw_u8 > 0 { mapping.max } else { mapping.min })
            }
            MidiValueMode::Trigger => {
                if raw_u8 == 0 {
                    return Turn::Ignore;
                }
                Turn::Apply(mapping.max)
            }
            MidiValueMode::Absolute => {
                let raw_norm = f32::from(raw_u8) / 127.0;
                let mapped = mapping.map_normalized(raw_norm);
                if mapping.pickup
                    && pickup
                    && !capture.midi_pickup_ready(mapping.id, mapped, current)
                {
                    let arrow = if mapped < current { "->" } else { "<-" };
                    let hint = format!("Pickup {label} {arrow} {:.0}%", current * 100.0);
                    let fb = MidiFeedback::Display {
                        line1: format!("Pickup {display}"),
                        line2: format!("{arrow} {:.0}%", current * 100.0),
                        value_bar: Some((current * 127.0).round() as u8),
                    };
                    return Turn::PickupWait(fb, hint);
                }
                Turn::Apply(mapped)
            }
        }
    }
}

impl ControlMove {
    pub(in crate::controller) fn echo(
        self,
        source: MidiSource,
        display: (String, String),
        out: &mut Outcome,
    ) -> String {
        let (name, value) = display;
        let label = format!("{name} = {value}");
        let bar = (self.position.clamp(0., 1.) * 127.).round() as u8;
        out.midi_feedback.push(MidiFeedback::Display {
            line1: name,
            line2: value,
            value_bar: Some(bar),
        });
        if let MidiSource::Cc { channel, cc } = source {
            out.midi_feedback.push(MidiFeedback::CcValue {
                channel: channel.unwrap_or_default(),
                cc,
                value: bar,
            })
        }
        label
    }
}

pub(in crate::controller::hardware) fn tapped_tempo(taps: &[Instant]) -> Option<f64> {
    let intervals = taps
        .windows(2)
        .map(|w| w[1].duration_since(w[0]).as_secs_f64())
        .filter(|dt| (0.2..=2.0).contains(dt));
    let (sum, count) = intervals.fold((0., 0), |(sum, count), dt| (sum + dt, count + 1));
    (count != 0).then(|| {
        ((60. * f64::from(count) / sum * 2.).round() / 2.).clamp(
            cadence_core::dsp::MIN_TEMPO_BPM,
            cadence_core::dsp::MAX_TEMPO_BPM,
        )
    })
}
