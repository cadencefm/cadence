//! Hardware observations and lifecycle transitions for the MIDI controller.
use super::CaptureSession;
use crate::midi::{MidiDeckRow, MidiLogEntry};
use crate::{Id, RackNoteOff};
use crate::{MidiConnectRequest, MidiPort};
use cadence_core::midi_map::{MidiProfile, MidiSource, MidiTarget};
use cadence_core::runtime::{MidiMessage, MidiPortScan};
use std::collections::{HashSet, VecDeque};
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

const LOG_CAPACITY: usize = 12;

#[derive(Default)]
struct Feedback {
    greeted: bool,
    pads: [Option<(u8, u8, u8)>; 8],
    transport: [Option<bool>; 5],
}

/// The loss count belongs to one recording arm or input connection.
struct InputLoss {
    dropped: u64,
    message: String,
}

/// A quantized chord belongs to one occurrence of a particular recording
/// target. Losing controller messages interrupts gates, not accepted edits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct MidiRecordingStep {
    pub document: u64,
    pub node: Id,
    pub pass: u64,
    pub transport: u64,
    pub song: u64,
}

/// Read-only snapshot of connected MIDI devices, controller activity and recording arms.
pub struct MidiState {
    loss: Option<InputLoss>,
    port: MidiPort,
    out_port: MidiPort,
    in_ports: Vec<String>,
    out_ports: Vec<String>,
    custom_profile: Option<MidiProfile>,
    custom_profile_error: Option<String>,
    learn: Option<MidiTarget>,
    record: bool,
    last_rec_step: Option<MidiRecordingStep>,
    last_target_label: Option<String>,
    last_gesture_tick: Option<Instant>,
    cursor: usize,
    scroll_offset: Option<usize>,
    log: VecDeque<MidiLogEntry>,
    cc_live: [Option<u8>; 128],
    pickup_latched: HashSet<u64>,
    tap_instants: VecDeque<Instant>,
    feedback: Feedback,
    last: Option<String>,
}

impl Default for MidiState {
    fn default() -> Self {
        Self {
            loss: None,
            port: MidiPort::Off,
            out_port: MidiPort::Off,
            in_ports: Vec::new(),
            out_ports: Vec::new(),
            custom_profile: None,
            custom_profile_error: None,
            learn: None,
            record: false,
            last_rec_step: None,
            last_target_label: None,
            last_gesture_tick: None,
            cursor: 0,
            scroll_offset: None,
            log: VecDeque::with_capacity(LOG_CAPACITY),
            cc_live: [None; 128],
            pickup_latched: HashSet::new(),
            tap_instants: VecDeque::new(),
            feedback: Feedback::default(),
            last: None,
        }
    }
}

impl MidiState {
    pub fn input_warning(&self) -> Option<&str> {
        self.loss.as_ref().map(|loss| loss.message.as_str())
    }

    pub(crate) fn recording_warning(&self) -> Option<&str> {
        self.input_warning().filter(|_| self.record)
    }

    pub fn input_port(&self) -> Option<&str> {
        self.port.active()
    }
    pub fn output_port(&self) -> Option<&str> {
        self.out_port.active()
    }
    pub fn input_ports(&self) -> &[String] {
        &self.in_ports
    }
    pub fn output_ports(&self) -> &[String] {
        &self.out_ports
    }
    pub fn custom_profile(&self) -> Option<&MidiProfile> {
        self.custom_profile.as_ref()
    }

    /// What went wrong the last time the custom profile's file was read.
    pub fn custom_profile_error(&self) -> Option<&str> {
        self.custom_profile_error.as_deref()
    }
    pub fn learn_target(&self) -> Option<MidiTarget> {
        self.learn
    }
    pub fn recording(&self) -> bool {
        self.record
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn scroll_offset(&self) -> Option<usize> {
        self.scroll_offset
    }
    pub fn log(&self) -> impl Iterator<Item = &MidiLogEntry> {
        self.log.iter()
    }
    pub fn last_message(&self) -> Option<&str> {
        self.last.as_deref()
    }
    pub fn cc_value(&self, cc: u8) -> Option<u8> {
        self.cc_live.get(usize::from(cc)).copied().flatten()
    }
    pub(crate) fn tapping(&self) -> bool {
        !self.tap_instants.is_empty()
    }
    pub(crate) fn last_recorded_target(&self) -> Option<&str> {
        self.last_target_label.as_deref()
    }
    pub(crate) fn recorded_step(&self) -> Option<MidiRecordingStep> {
        self.last_rec_step
    }
    pub(crate) fn last_gesture_tick(&self) -> Option<Instant> {
        self.last_gesture_tick
    }
    pub(crate) fn should_coalesce(&self, now: Instant) -> bool {
        const GESTURE_WINDOW: Duration = Duration::from_millis(1500);
        self.last_gesture_tick()
            .is_some_and(|prev| now.duration_since(prev) <= GESTURE_WINDOW)
    }
}

impl CaptureSession {
    pub(crate) fn midi(&self) -> &MidiState {
        &self.midi
    }

    /// Each connection starts a new gesture, even on reopening the same port.
    pub(crate) fn replace_midi_input(&mut self, port: MidiPort) -> Vec<RackNoteOff> {
        self.midi.port = port;
        if !self.midi.record {
            self.midi.loss = None;
        }
        self.interrupt_midi_input()
    }

    pub(crate) fn lost_midi_events(&mut self, count: NonZeroU64) -> Vec<RackNoteOff> {
        let released = self.interrupt_midi_input();
        let dropped = self
            .midi
            .loss
            .as_ref()
            .map_or(0, |l| l.dropped)
            .saturating_add(count.get());
        let noun = if dropped == 1 { "event" } else { "events" };
        let impact = if self.midi.record {
            " · recording incomplete"
        } else {
            ""
        };
        let message = format!("MIDI IN lost {dropped} {noun}{impact}");
        self.push_midi_log("MIDI IN".into(), format!("{count} lost"), message.clone());
        self.midi.loss = Some(InputLoss { dropped, message });
        released
    }

    /// An interrupted sequence cannot carry a held key, pick-up latch or
    /// record gesture into the next sequence. Recording itself remains armed.
    fn interrupt_midi_input(&mut self) -> Vec<RackNoteOff> {
        self.reset_midi_pickup();
        self.midi.cc_live.fill(None);
        self.midi.last = None;
        self.midi.last_target_label = None;
        self.midi.tap_instants.clear();
        self.end_midi_gesture();
        self.release_midi_notes()
    }

    pub(crate) fn connect_midi_output(&mut self, port: MidiPort) {
        self.midi.out_port = port;
        self.reset_midi_feedback();
    }

    pub(crate) fn discover_midi_ports(
        &mut self,
        inputs: MidiPortScan,
        outputs: MidiPortScan,
    ) -> MidiConnectRequest {
        let request = MidiConnectRequest {
            input: self.midi.port.reconcile(&inputs),
            output: self.midi.out_port.reconcile(&outputs),
        };
        self.midi.in_ports = inputs.names;
        self.midi.out_ports = outputs.names;
        request
    }

    pub(crate) fn activate_midi_profile(&mut self, profile: Option<MidiProfile>) {
        self.midi.custom_profile = profile;
        self.midi.custom_profile_error = None;
        self.midi_profile_changed();
    }

    /// Take what the custom profile's file holds now. Until it can be read again, what it last
    /// held stays in use.
    pub(crate) fn reread_custom_midi_profile(&mut self, read: Result<MidiProfile, String>) {
        self.midi.custom_profile_error = match read {
            Ok(profile) => {
                self.midi.custom_profile = Some(profile);
                None
            }
            Err(err) => Some(err),
        };
    }

    /// Forget what the knobs have picked up and what the lights show, now that another profile
    /// decides both.
    pub(crate) fn midi_profile_changed(&mut self) {
        self.reset_midi_pickup();
        self.reset_midi_feedback();
    }

    pub(crate) fn reset_midi_pickup(&mut self) {
        self.midi.pickup_latched.clear();
    }

    pub(crate) fn midi_pickup_ready(&mut self, mapping: u64, mapped: f32, current: f32) -> bool {
        const TOLERANCE: f32 = 0.04;
        if (mapped - current).abs() <= TOLERANCE {
            self.midi.pickup_latched.insert(mapping);
        }
        self.midi.pickup_latched.contains(&mapping)
    }

    pub(crate) fn push_midi_log(&mut self, source: String, value: String, action: String) {
        if self.midi.log.len() == LOG_CAPACITY {
            self.midi.log.pop_back();
        }
        self.midi.log.push_front(MidiLogEntry {
            source,
            value,
            action,
        });
    }

    /// Observe every input, consuming the Learn arm only for bindable messages.
    pub(crate) fn observe_midi_message(
        &mut self,
        message: MidiMessage,
        source: &str,
        value: &str,
    ) -> Option<(MidiTarget, MidiSource)> {
        self.midi.last = Some(format!("{source} = {value}"));
        let binding = match message {
            MidiMessage::Control {
                channel,
                controller,
                value,
            } => {
                if let Some(slot) = self.midi.cc_live.get_mut(usize::from(controller)) {
                    *slot = Some(value);
                }
                MidiSource::Cc {
                    channel: Some(channel),
                    cc: controller,
                }
            }
            MidiMessage::NoteOn { channel, note, .. } => MidiSource::Note {
                channel: Some(channel),
                note,
            },
            MidiMessage::PitchBend { channel, .. } => MidiSource::PitchBend {
                channel: Some(channel),
            },
            MidiMessage::NoteOff { .. }
            | MidiMessage::ProgramChange { .. }
            | MidiMessage::Mmc { .. } => return None,
        };
        self.take_midi_learn().map(|target| (target, binding))
    }

    pub(crate) fn arm_midi_learn(&mut self, target: MidiTarget) {
        self.midi.learn = Some(target);
    }

    pub(crate) fn take_midi_learn(&mut self) -> Option<MidiTarget> {
        self.midi.learn.take()
    }

    pub(crate) fn toggle_midi_record(&mut self) -> bool {
        self.midi.record = !self.midi.record;
        if self.midi.record {
            self.midi.loss = None;
        }
        self.midi.last_rec_step = None;
        self.midi.last_gesture_tick = None;
        self.midi.last_target_label = None;
        self.midi.record
    }

    pub(crate) fn end_midi_gesture(&mut self) {
        self.midi.last_gesture_tick = None;
    }
    pub(crate) fn accept_midi_gesture(&mut self, now: Instant, target: Option<String>) {
        self.midi.last_gesture_tick = Some(now);
        if self.midi.record && target.is_some() {
            self.midi.last_target_label = target;
        }
    }
    pub(crate) fn record_midi_step(&mut self, step: Option<MidiRecordingStep>) {
        self.midi.last_rec_step = step;
    }

    pub(crate) fn select_midi_row(&mut self, row: usize, mappings: usize) {
        let last = MidiDeckRow::last_index(mappings);
        let next = row.min(last);
        if next != self.midi.cursor {
            self.midi.cursor = next;
            self.midi.scroll_offset = None;
        }
    }

    pub(crate) fn constrain_midi_rows(&mut self, mappings: usize) {
        self.select_midi_row(self.midi.cursor, mappings);
        if let Some(row) = self.midi.scroll_offset.as_mut() {
            *row = (*row).min(MidiDeckRow::last_index(mappings));
        }
    }

    pub(crate) fn scroll_midi_rows(&mut self, delta: isize, mappings: usize) {
        let current = self.midi.scroll_offset.unwrap_or(self.midi.cursor);
        self.midi.scroll_offset = Some(
            current
                .saturating_add_signed(delta)
                .min(MidiDeckRow::last_index(mappings)),
        );
    }

    pub(crate) fn tap_tempo(&mut self, now: Instant) -> &[Instant] {
        let taps = &mut self.midi.tap_instants;
        if taps
            .back()
            .is_some_and(|&prev| now.duration_since(prev) > Duration::from_millis(2500))
        {
            taps.clear();
        }
        if taps.len() == 5 {
            taps.pop_front();
        }
        taps.push_back(now);
        taps.make_contiguous()
    }

    /// Whether the controller has yet to be told that Cadence is there, which this call does.
    pub(crate) fn greet_midi_controller(&mut self) -> bool {
        !std::mem::replace(&mut self.midi.feedback.greeted, true)
    }

    pub(crate) fn midi_pad_changed(&mut self, index: usize, rgb: (u8, u8, u8)) -> bool {
        self.midi
            .feedback
            .pads
            .get_mut(index)
            .is_some_and(|pad| pad.replace(rgb) != Some(rgb))
    }

    pub(crate) fn midi_transport_changed(&mut self, index: usize, active: bool) -> bool {
        self.midi
            .feedback
            .transport
            .get_mut(index)
            .is_some_and(|led| led.replace(active) != Some(active))
    }

    pub(crate) fn reset_midi_feedback(&mut self) {
        self.midi.feedback = Feedback::default();
    }
}
