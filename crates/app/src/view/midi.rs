//! Semantic view model for the unified GPU Devices Deck (`Audio | MIDI`).
use super::live_params::LiveParamCache;
use crate::devices::{
    auto_buffer_label, format_buffer_latency, format_sample_rate, AudioDeckRow, DevicesTab,
};
use crate::midi::MidiDeckRow;
use crate::{App, MidiLogEntry};
use cadence_core::midi_map::{MidiSource, MidiTarget};
use cadence_core::mixer::OutParam;
use cadence_core::params::ParamRef;
use cadence_core::runtime::{
    default_auto_buffer_frames, AudioHealth, AudioInputStatus, AudioInventory, AudioSnapshot,
    AudioStreamStatus, CapturePhase, InputMonitorMode,
};

/// Header readout of the observed output stream. No requested device settings or host diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceSummary {
    pub name: String,
    pub details: String,
    pub compact: String,
}

struct ActiveOutput<'a> {
    name: Option<&'a str>,
    sample_rate: u32,
    buffer_frames: u32,
    latency_ms: Option<f32>,
    channels: u16,
    format_label: &'a str,
    silent_mode: bool,
    status: AudioStreamStatus,
}

impl<'a> ActiveOutput<'a> {
    fn observed(inv: &'a AudioInventory, snapshot: &AudioSnapshot) -> Self {
        let health = snapshot.health;
        let name = inv
            .active_output
            .as_deref()
            .filter(|s| !s.trim().is_empty() && !inv.silent_mode);
        let silent_mode = inv.silent_mode
            || (health.status == AudioStreamStatus::Silent
                && name.is_none()
                && !health.failed
                && !health.overloaded);
        let status = if health.failed {
            AudioStreamStatus::Failed
        } else if health.overloaded {
            AudioStreamStatus::Overloaded
        } else if silent_mode {
            AudioStreamStatus::Silent
        } else if health.status == AudioStreamStatus::Silent {
            AudioStreamStatus::Running
        } else {
            health.status
        };
        let sample_rate = if snapshot.sample_rate > 0 {
            snapshot.sample_rate
        } else {
            inv.active_sample_rate
        };
        // An inventory from a different stream cannot supply the current buffer or format.
        let matching = !inv.silent_mode
            && (inv.active_sample_rate == 0 || inv.active_sample_rate == sample_rate);
        let buffer_frames = if health.buffer_frames > 0 || !matching {
            health.buffer_frames
        } else {
            inv.active_buffer_frames
        };
        let channels = if health.channels > 0 || !matching {
            health.channels
        } else {
            inv.active_channels
        };
        let format_label =
            if health.bit_depth > 0 || !matching || inv.active_format_label.is_empty() {
                health.format_label()
            } else {
                &inv.active_format_label
            };
        let latency_ms = AudioHealth {
            buffer_frames,
            ..health
        }
        .buffer_latency_ms(sample_rate);
        Self {
            name,
            sample_rate,
            buffer_frames,
            latency_ms,
            channels,
            format_label,
            silent_mode,
            status,
        }
    }

    fn summary(self) -> AudioDeviceSummary {
        let name = self
            .name
            .unwrap_or(match self.status {
                AudioStreamStatus::Silent => "Silent",
                AudioStreamStatus::Failed => "Audio unavailable",
                AudioStreamStatus::Running | AudioStreamStatus::Overloaded => "Audio output",
            })
            .to_owned();
        let compact = match (self.sample_rate, self.buffer_frames) {
            (0, 0) => String::new(),
            (rate, 0) => format_sample_rate(rate),
            (0, frames) => format!("{frames} fr"),
            (rate, frames) => format!("{} · {frames} fr", format_sample_rate(rate)),
        };
        let details = self
            .latency_ms
            .map_or_else(|| compact.clone(), |ms| format!("{compact} · {ms:.1} ms"));
        AudioDeviceSummary {
            name,
            details,
            compact,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioInspectorGroup {
    Interface,
    InputRecording,
    EngineRecovery,
}

impl AudioInspectorGroup {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Interface => "AUDIO INTERFACE",
            Self::InputRecording => "AUDIO INPUT & RECORDING",
            Self::EngineRecovery => "ENGINE & RECOVERY",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioActionTone {
    #[default]
    Routing,
    Warning,
    Alert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiDeviceRowKind {
    Input,
    Output,
    Profile,
    Pads,
    Pickup,
}

#[derive(Clone, Debug)]
pub struct AudioInputView {
    pub status: AudioInputStatus,
    pub active_input: Option<String>,
    pub sample_rate: u32,
    pub channels: u16,
    pub buffer_frames: u32,
    pub peak: [f32; 2],
    pub peak_hold: [f32; 2],
    pub meter: super::StereoMeterNorms,
    pub peak_db_labels: [String; 2],
    pub clipped: bool,
    pub digital_silence: bool,
    pub mode_label: &'static str,
    pub monitor_label: &'static str,
    pub monitoring: bool,
    pub capture_phase: CapturePhase,
    pub captured_sec: f32,
    pub dropped_frames: u64,
    pub round_trip_latency_ms: Option<f32>,
    pub latency_trim_ms: f32,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AudioDeckRowView {
    pub group: &'static str,
    pub group_kind: AudioInspectorGroup,
    pub label: &'static str,
    pub value: String,
    pub detail: String,
    pub active: bool,
    pub selected: bool,
    pub active_edit: bool,
    pub actionable: bool,
    pub action_tone: AudioActionTone,
}

#[derive(Clone, Debug)]
pub struct AudioDeckView {
    pub rows: Vec<AudioDeckRowView>,
    pub cursor: usize,
    pub status: AudioStreamStatus,
    pub cpu_load: f32,
    pub peak_cpu_load: f32,
    pub xrun_count: u64,
    pub sample_rate: u32,
    pub buffer_frames: u32,
    pub latency_ms: Option<f32>,
    pub channels: u16,
    pub format_label: String,
    pub active_output: Option<String>,
    pub silent_mode: bool,
    pub overloaded: bool,
    pub failed: bool,
    pub last_error: Option<String>,
    pub input: AudioInputView,
}

#[derive(Clone, Debug)]
pub struct MidiDeviceRowView {
    pub kind: MidiDeviceRowKind,
    pub label: &'static str,
    pub value: String,
    pub detail: String,
    pub active: bool,
    pub selected: bool,
    pub alert: bool,
}

#[derive(Clone, Debug)]
pub struct MidiPadTileView {
    pub index: usize,
    pub label: String,
    pub note_badge: String,
    /// `0..=127` hardware RGB value mirrored directly in the pad LED tile.
    pub rgb: (u8, u8, u8),
    pub lit: bool,
}

#[derive(Clone, Debug)]
pub struct MidiMacroTileView {
    pub slot: usize,
    pub label: String,
    pub value_display: String,
    pub normalized: f32,
    pub cc_badge: Option<String>,
    pub is_project_macro: bool,
    pub binding_count: usize,
    pub automated: bool,
}

#[derive(Clone, Debug)]
pub struct MidiMappingRowView {
    pub source: String,
    pub mode: &'static str,
    pub target: String,
    pub flags: String,
    pub live_norm: Option<f32>,
    pub is_user: bool,
    pub selected: bool,
    pub learning: bool,
}

#[derive(Clone, Debug)]
pub struct MidiDeckView {
    pub active_tab: DevicesTab,
    pub tabs: [(DevicesTab, &'static str, bool); 2],
    pub audio: Box<AudioDeckView>,
    pub midi_out_error: Option<String>,
    pub in_port: Option<String>,
    pub out_port: Option<String>,
    pub in_count: usize,
    pub out_count: usize,
    pub profile_name: String,
    pub custom_profile_path: Option<String>,
    pub feedback_label: &'static str,
    pub pad_mode_label: &'static str,
    pub pickup: bool,
    pub recording: bool,
    pub cc_last_recorded: Option<String>,
    pub learn_target: Option<String>,
    pub user_mapping_count: usize,
    pub device_rows: Vec<MidiDeviceRowView>,
    pub pads: Vec<MidiPadTileView>,
    pub macros: Vec<MidiMacroTileView>,
    pub project_macro_count: usize,
    pub log: Vec<MidiLogEntry>,
    pub mappings: Vec<MidiMappingRowView>,
    /// Unified vertical row cursor across `device_rows` (`0..5`) and `mappings` (`5..`).
    pub cursor: usize,
}

impl AudioDeckView {
    /// Lightweight placeholder used while the `MIDI` tab is active so inactive Audio rows
    /// and telemetry strings are not rebuilt every frame.
    fn empty() -> Self {
        Self {
            rows: Vec::new(),
            cursor: 0,
            status: AudioStreamStatus::Silent,
            cpu_load: 0.0,
            peak_cpu_load: 0.0,
            xrun_count: 0,
            sample_rate: 0,
            buffer_frames: 0,
            latency_ms: None,
            channels: 0,
            format_label: String::new(),
            active_output: None,
            silent_mode: true,
            overloaded: false,
            failed: false,
            last_error: None,
            input: AudioInputView {
                status: AudioInputStatus::Inactive,
                active_input: None,
                sample_rate: 0,
                channels: 0,
                buffer_frames: 0,
                peak: [0.0; 2],
                peak_hold: [0.0; 2],
                meter: super::StereoMeterNorms::default(),
                peak_db_labels: [
                    super::UNOBSERVED_DB_FIXED.into(),
                    super::UNOBSERVED_DB_FIXED.into(),
                ],
                clipped: false,
                digital_silence: false,
                mode_label: "",
                monitor_label: "",
                monitoring: false,
                capture_phase: CapturePhase::Idle,
                captured_sec: 0.0,
                dropped_frames: 0,
                round_trip_latency_ms: None,
                latency_trim_ms: 0.0,
                last_error: None,
            },
        }
    }
}

impl App {
    fn resolve_midi_live_param_norm(
        &self,
        address: ParamRef,
        query_time: f64,
        cache: &mut LiveParamCache,
    ) -> (Option<f32>, bool) {
        if let ParamRef::Out {
            rack,
            param: OutParam::Gain,
        } = address
        {
            let Some(base_norm) = self.read_param_normalized(address) else {
                return (None, false);
            };
            let base_gain = OutParam::Gain.denormalize(base_norm);
            let (eff_gain, _, is_dynamic) =
                self.evaluate_effective_rack_gain_at(rack, base_gain, query_time, cache);
            return (Some(OutParam::Gain.normalize(eff_gain)), is_dynamic);
        }
        if let Some(live) = self.evaluate_live_param_cached(address, query_time, cache) {
            (Some(live), true)
        } else {
            (self.read_param_normalized(address), false)
        }
    }

    pub(super) fn build_midi_view(&self, snapshot: &AudioSnapshot) -> MidiDeckView {
        let active_tab = self.capture().devices().tab;
        let tabs = [
            (
                DevicesTab::Audio,
                DevicesTab::Audio.label(),
                active_tab == DevicesTab::Audio,
            ),
            (
                DevicesTab::Midi,
                DevicesTab::Midi.label(),
                active_tab == DevicesTab::Midi,
            ),
        ];

        if active_tab == DevicesTab::Audio {
            return MidiDeckView {
                active_tab,
                tabs,
                audio: Box::new(self.build_audio_deck_view(snapshot)),
                midi_out_error: None,
                in_port: None,
                out_port: None,
                in_count: self.midi().input_ports().len(),
                out_count: self.midi().output_ports().len(),
                profile_name: String::new(),
                custom_profile_path: None,
                feedback_label: "",
                pad_mode_label: self.config().midi_pad_mode.label(),
                pickup: self.config().midi_pickup,
                recording: self.midi().recording(),
                cc_last_recorded: None,
                learn_target: None,
                user_mapping_count: self.config().midi_mappings.len(),
                device_rows: Vec::new(),
                pads: Vec::new(),
                macros: Vec::new(),
                project_macro_count: 0,
                log: Vec::new(),
                mappings: Vec::new(),
                cursor: 0,
            };
        }

        let query_time = self.live_query_time(snapshot);
        let mut live_cache = LiveParamCache::for_snapshot(snapshot);
        let profile = self.active_midi_profile();
        let effective = self.effective_midi_mappings();
        let pad_states = self.compute_pad_states();
        let pads = pad_states
            .into_iter()
            .enumerate()
            .map(|(index, (label, rgb, lit))| MidiPadTileView {
                index,
                label,
                note_badge: format!("N{}", profile.pad_notes[index]),
                rgb,
                lit,
            })
            .collect();

        let macro_targets = self.focused_macro_targets();
        let mut project_macro_count = 0usize;
        let macros = (0..8)
            .map(|slot| {
                let cc_badge = effective
                    .iter()
                    .find(|(m, _)| m.target == MidiTarget::ProjectMacro { slot })
                    .or_else(|| {
                        effective
                            .iter()
                            .find(|(m, _)| m.target == MidiTarget::FocusedMacro { slot })
                    })
                    .map(|(m, _)| m.source.short_badge());
                if let Some(mac_idx) = self.focused_macro_resolves_project_macro(slot) {
                    if let Some(mac) = self.project().macro_control(mac_idx) {
                        project_macro_count += 1;
                        let live = self.live_macro_modulation_at(mac_idx, query_time);
                        let norm = live.as_ref().map_or(mac.value, |driven| driven.value);
                        return MidiMacroTileView {
                            slot,
                            label: mac.name.clone(),
                            value_display: format!("{:.0}%", norm * 100.0),
                            normalized: norm,
                            cc_badge,
                            is_project_macro: true,
                            binding_count: mac.bindings.len(),
                            automated: live.is_some(),
                        };
                    }
                }
                if let Some((label, address)) = macro_targets.get(slot) {
                    let (norm_opt, automated) =
                        self.resolve_midi_live_param_norm(*address, query_time, &mut live_cache);
                    let norm = norm_opt.unwrap_or(0.0);
                    let display = self.format_param_normalized_value(*address, norm);
                    MidiMacroTileView {
                        slot,
                        label: label.clone(),
                        value_display: display,
                        normalized: norm,
                        cc_badge,
                        is_project_macro: false,
                        binding_count: 0,
                        automated,
                    }
                } else {
                    MidiMacroTileView {
                        slot,
                        label: format!("Macro {}", slot + 1),
                        value_display: "—".into(),
                        normalized: 0.0,
                        cc_badge,
                        is_project_macro: false,
                        binding_count: 0,
                        automated: false,
                    }
                }
            })
            .collect();

        let cursor = self
            .midi()
            .cursor()
            .min(MidiDeckRow::last_index(effective.len()));
        let custom_profile_path = self
            .midi()
            .custom_profile()
            .and(self.config().midi_profile_path.as_ref())
            .map(|p| p.display().to_string());

        let in_value = match self.midi().input_port() {
            Some(p) => p.to_owned(),
            None => format!("Off ({} available)", self.midi().input_ports().len()),
        };
        let out_value = match self.midi().output_port() {
            Some(p) => p.to_owned(),
            None => format!("Off ({} available)", self.midi().output_ports().len()),
        };
        let profile_value = if self.midi().custom_profile().is_some() {
            format!("{} [CUSTOM]", profile.name)
        } else {
            profile.name.clone()
        };
        let profile_detail = match &custom_profile_path {
            Some(path) => format!("{} · {path}", profile.feedback.label()),
            None if profile.id != self.config().midi_profile => format!(
                "no profile '{}' in controllers · feedback: {}",
                self.config().midi_profile,
                profile.feedback.label()
            ),
            None => format!(
                "{} bindings · feedback: {}",
                profile.mappings.len(),
                profile.feedback.label()
            ),
        };
        let out_detail = match &self.capture().devices().midi_out_error {
            Some(err) => format!("OUT ERROR: {err}"),
            None => "LED/OLED feedback".into(),
        };
        let device_rows = vec![
            MidiDeviceRowView {
                kind: MidiDeviceRowKind::Input,
                label: "IN",
                value: in_value,
                detail: self
                    .midi()
                    .input_warning()
                    .unwrap_or("Choose the MIDI port")
                    .to_owned(),
                active: self.midi().input_port().is_some(),
                selected: cursor == MidiDeckRow::In.index(),
                alert: self.midi().input_warning().is_some(),
            },
            MidiDeviceRowView {
                kind: MidiDeviceRowKind::Output,
                label: "OUT",
                value: out_value,
                detail: out_detail,
                active: self.midi().output_port().is_some(),
                selected: cursor == MidiDeckRow::Out.index(),
                alert: self.capture().devices().midi_out_error.is_some(),
            },
            MidiDeviceRowView {
                kind: MidiDeviceRowKind::Profile,
                label: "Profile",
                value: profile_value,
                detail: profile_detail,
                active: true,
                selected: cursor == MidiDeckRow::Profile.index(),
                alert: false,
            },
            MidiDeviceRowView {
                kind: MidiDeviceRowKind::Pads,
                label: "Pads",
                value: self.config().midi_pad_mode.label().into(),
                detail: "Notes, sections or mutes".into(),
                active: self.config().midi_pad_mode != cadence_core::midi_map::MidiPadMode::Notes,
                selected: cursor == MidiDeckRow::Pads.index(),
                alert: false,
            },
            MidiDeviceRowView {
                kind: MidiDeviceRowKind::Pickup,
                label: "Pickup",
                value: if self.config().midi_pickup {
                    "On (Soft Takeover)".into()
                } else {
                    "Off (Immediate)".into()
                },
                detail: "Prevent parameter jumps on absolute knobs".into(),
                active: self.config().midi_pickup,
                selected: cursor == MidiDeckRow::Pickup.index(),
                alert: false,
            },
        ];

        let mappings = effective
            .iter()
            .enumerate()
            .map(|(i, (m, is_user))| {
                let target_live_norm = |cache: &mut LiveParamCache| {
                    self.resolve_target_project_macro(m.target)
                        .map(|idx| {
                            self.live_macro_modulation_at(idx, query_time)
                                .map(|driven| driven.value)
                                .unwrap_or_else(|| {
                                    self.project().macro_control(idx).map_or(0.0, |mc| mc.value)
                                })
                        })
                        .or_else(|| {
                            self.resolve_target_param(m.target).and_then(|addr| {
                                self.resolve_midi_live_param_norm(addr, query_time, cache).0
                            })
                        })
                };
                let live_norm = match m.source {
                    MidiSource::Cc { cc, .. } => self
                        .midi()
                        .cc_value(cc)
                        .map(|v| f32::from(v) / 127.0)
                        .or_else(|| target_live_norm(&mut live_cache)),
                    _ => target_live_norm(&mut live_cache),
                };
                let target_label = if let Some(idx) = self.resolve_target_project_macro(m.target) {
                    if let Some(mc) = self.project().macro_control(idx) {
                        format!("M{} · {}", usize::from(idx) + 1, mc.name)
                    } else {
                        m.label.clone()
                    }
                } else {
                    m.label.clone()
                };
                let mut flags = Vec::new();
                if m.invert {
                    flags.push("INV");
                }
                if m.pickup
                    && self.config().midi_pickup
                    && m.mode == cadence_core::midi_map::MidiValueMode::Absolute
                {
                    flags.push("PICKUP");
                }
                if *is_user {
                    flags.push("USER");
                } else {
                    flags.push("PROF");
                }
                MidiMappingRowView {
                    source: m.source.display_label(),
                    mode: m.mode.label(),
                    target: target_label,
                    flags: flags.join(" · "),
                    live_norm,
                    is_user: *is_user,
                    selected: cursor == MidiDeckRow::COUNT + i,
                    learning: self.midi().learn_target() == Some(m.target),
                }
            })
            .collect();

        MidiDeckView {
            active_tab,
            tabs,
            audio: Box::new(AudioDeckView::empty()),
            midi_out_error: self.capture().devices().midi_out_error.clone(),
            in_port: self.midi().input_port().map(str::to_owned),
            out_port: self.midi().output_port().map(str::to_owned),
            in_count: self.midi().input_ports().len(),
            out_count: self.midi().output_ports().len(),
            profile_name: profile.name,
            custom_profile_path,
            feedback_label: profile.feedback.label(),
            pad_mode_label: self.config().midi_pad_mode.label(),
            pickup: self.config().midi_pickup,
            recording: self.midi().recording(),
            cc_last_recorded: self.midi_cc_last_recorded().map(str::to_owned),
            learn_target: self.midi().learn_target().map(|t| t.default_label()),
            user_mapping_count: self.config().midi_mappings.len(),
            device_rows,
            pads,
            macros,
            project_macro_count,
            log: self.midi().log().cloned().collect(),
            mappings,
            cursor,
        }
    }

    pub(super) fn audio_device_summary(&self, snapshot: &AudioSnapshot) -> AudioDeviceSummary {
        ActiveOutput::observed(&self.capture().devices().inventory, snapshot).summary()
    }

    fn build_audio_deck_view(&self, snapshot: &AudioSnapshot) -> AudioDeckView {
        let inv = &self.capture().devices().inventory;
        let health = snapshot.health;
        let cursor = self
            .capture()
            .devices()
            .cursor
            .min(AudioDeckRow::ALL.len().saturating_sub(1));

        let ActiveOutput {
            name: active_output,
            sample_rate,
            buffer_frames,
            latency_ms,
            channels,
            format_label,
            silent_mode,
            status,
        } = ActiveOutput::observed(inv, snapshot);
        let last_error = inv
            .last_error
            .clone()
            .or_else(|| health.error_code.message().map(str::to_owned));
        let cpu_load = if health.cpu_load.is_finite() {
            health.cpu_load.max(0.0)
        } else {
            0.0
        };
        let peak_cpu_load = if health.peak_cpu_load.is_finite() {
            health.peak_cpu_load.max(0.0)
        } else {
            0.0
        };

        let latency_sr = self.effective_audio_sample_rate(snapshot.sample_rate);
        let active_out_info = self.active_output_device_info();
        let active_out_ch = if channels > 0 {
            channels
        } else {
            active_out_info.map_or(0, |d| d.channels)
        };

        let output_value = match &self.config().audio_output_device {
            Some(name) => name.clone(),
            None => "System Default".into(),
        };
        let output_detail = match (self.config().audio_output_device.as_deref(), active_output) {
            (None, Some(active)) => {
                if active_out_ch > 0 {
                    format!("Active: {active} · {active_out_ch} ch")
                } else {
                    format!("Active: {active}")
                }
            }
            (Some(pref), Some(active)) if pref == active => {
                if active_out_ch > 0 {
                    format!("Active · {active_out_ch} ch")
                } else {
                    "Active".into()
                }
            }
            (Some(_), Some(active)) => {
                format!("Fallback active: {active}")
            }
            (_, None) => {
                if inv.outputs.is_empty() {
                    "Using the system default. Rescan to find hardware outputs.".into()
                } else {
                    format!(
                        "{} output{} available",
                        inv.outputs.len(),
                        if inv.outputs.len() == 1 { "" } else { "s" }
                    )
                }
            }
        };

        let inp = snapshot.input;
        let in_sr = if inp.sample_rate > 0 {
            inp.sample_rate
        } else {
            inv.active_input_sample_rate
        };
        let in_ch = if inp.channels > 0 {
            inp.channels
        } else {
            inv.active_input_channels
        };
        let in_buf = if inp.buffer_frames > 0 {
            inp.buffer_frames
        } else {
            inv.active_input_buffer_frames
        };
        let input_status = if inp.status != AudioInputStatus::Inactive {
            inp.status
        } else if inv.input_last_error.is_some() {
            AudioInputStatus::Failed
        } else if inv.active_input.is_some() && !inv.silent_mode {
            AudioInputStatus::Running
        } else {
            AudioInputStatus::Inactive
        };
        let rt_latency_ms =
            inp.round_trip_latency_ms(health, sample_rate, self.config().audio_input_latency_ms);

        let input_value = self
            .config()
            .audio_input_device
            .clone()
            .unwrap_or_else(|| "None".into());
        let input_detail = if let Some(err) = &inv.input_last_error {
            format!("INPUT ERROR: {err}")
        } else if let Some(active) = &inv.active_input {
            if in_sr > 0 && in_ch > 0 {
                format!(
                    "Active: {active} · {in_ch} ch · {}",
                    format_sample_rate(in_sr)
                )
            } else {
                format!("Selected: {active}")
            }
        } else {
            format!(
                "{} input{} available",
                inv.inputs.len(),
                if inv.inputs.len() == 1 { "" } else { "s" }
            )
        };

        let input_mode_value = self.config().audio_input_mode.label().to_string();
        let input_mode_detail = "Stereo 1+2, mono channel 1 or mono channel 2".to_string();

        let input_monitor_value = self.config().audio_input_monitor.label().to_string();
        let input_monitor_detail = if inp.monitoring {
            "Live monitoring is active".to_string()
        } else {
            "Auto monitors the input only while armed".to_string()
        };

        let latency_trim_value = format!("{:+.1} ms", self.config().audio_input_latency_ms);
        let latency_trim_detail = match rt_latency_ms {
            Some(rt) => {
                format!("Est. round-trip {rt:.1} ms")
            }
            None => "Manual offset on top of hardware buffer latency".into(),
        };

        let rate_value = match self.config().audio_sample_rate {
            Some(sr) => format_sample_rate(sr),
            None => "Auto (Device)".into(),
        };
        let rate_detail = if sample_rate > 0 {
            format!("Active: {}", format_sample_rate(sample_rate))
        } else {
            "Uses hardware device default".into()
        };

        let effective_frames = self
            .config()
            .audio_buffer_size
            .or_else(|| (buffer_frames > 0).then_some(buffer_frames))
            .unwrap_or_else(|| default_auto_buffer_frames(latency_sr));
        let buffer_value = match self.config().audio_buffer_size {
            Some(frames) => format_buffer_latency(frames, latency_sr),
            None => format!(
                "Auto ({})",
                format_buffer_latency(effective_frames, latency_sr)
            ),
        };
        let buffer_detail =
            match active_out_info.and_then(|d| d.min_buffer_frames.zip(d.max_buffer_frames)) {
                Some((lo, hi)) => format!("{} · device {lo}–{hi} fr", auto_buffer_label()),
                None => auto_buffer_label().to_string(),
            };

        let editing_latency = self.is_editing_audio_latency_trim();
        let rows = AudioDeckRow::ALL
            .into_iter()
            .enumerate()
            .map(|(idx, row)| {
                let (value, detail, active) = match row {
                    AudioDeckRow::Output => (
                        output_value.clone(),
                        output_detail.clone(),
                        active_output.is_some() || self.config().audio_output_device.is_some(),
                    ),
                    AudioDeckRow::Input => (
                        input_value.clone(),
                        input_detail.clone(),
                        input_status == AudioInputStatus::Running
                            || self.config().audio_input_device.is_some(),
                    ),
                    AudioDeckRow::InputMode => (
                        input_mode_value.clone(),
                        input_mode_detail.clone(),
                        self.config().audio_input_device.is_some(),
                    ),
                    AudioDeckRow::InputMonitor => (
                        input_monitor_value.clone(),
                        input_monitor_detail.clone(),
                        inp.monitoring
                            || self.config().audio_input_monitor != InputMonitorMode::Off,
                    ),
                    AudioDeckRow::LatencyTrim => (
                        latency_trim_value.clone(),
                        latency_trim_detail.clone(),
                        self.config().audio_input_latency_ms.abs() > 0.01,
                    ),
                    AudioDeckRow::SampleRate => (
                        rate_value.clone(),
                        rate_detail.clone(),
                        sample_rate > 0 || self.config().audio_sample_rate.is_some(),
                    ),
                    AudioDeckRow::BufferSize => (
                        buffer_value.clone(),
                        buffer_detail.clone(),
                        buffer_frames > 0 || self.config().audio_buffer_size.is_some(),
                    ),
                    AudioDeckRow::AudioPanic => (
                        "Silence All".into(),
                        "Silence ringing voices & FX tails immediately · clears overload latch"
                            .into(),
                        health.overloaded,
                    ),
                    AudioDeckRow::RestartAudio => (
                        "Restart Stream".into(),
                        "Reopen active hardware audio stream with current device settings".into(),
                        health.failed || health.overloaded,
                    ),
                    AudioDeckRow::RescanDevices => (
                        "Rescan OS".into(),
                        format!(
                            "Re-enumerate hot-plugged devices ({} out · {} in · {} MIDI)",
                            inv.outputs.len(),
                            inv.inputs.len(),
                            self.midi().input_ports().len() + self.midi().output_ports().len()
                        ),
                        false,
                    ),
                };
                let group_kind = match row {
                    AudioDeckRow::Output | AudioDeckRow::SampleRate | AudioDeckRow::BufferSize => {
                        AudioInspectorGroup::Interface
                    }
                    AudioDeckRow::Input
                    | AudioDeckRow::InputMode
                    | AudioDeckRow::InputMonitor
                    | AudioDeckRow::LatencyTrim => AudioInspectorGroup::InputRecording,
                    AudioDeckRow::AudioPanic
                    | AudioDeckRow::RestartAudio
                    | AudioDeckRow::RescanDevices => AudioInspectorGroup::EngineRecovery,
                };
                let action_tone = match row {
                    AudioDeckRow::AudioPanic => AudioActionTone::Alert,
                    AudioDeckRow::RestartAudio => AudioActionTone::Warning,
                    _ => AudioActionTone::Routing,
                };
                AudioDeckRowView {
                    group: row.group(),
                    group_kind,
                    label: row.label(),
                    value,
                    detail,
                    active,
                    selected: idx == cursor,
                    active_edit: row == AudioDeckRow::LatencyTrim && editing_latency,
                    actionable: row.is_action(),
                    action_tone,
                }
            })
            .collect();

        let cap_phase = if self.capture().recording().phase != CapturePhase::Idle {
            self.capture().recording().phase
        } else {
            inp.capture_phase
        };
        let captured_frames = self
            .capture()
            .recording()
            .captured_frames
            .max(inp.captured_frames);
        let captured_sec = if in_sr > 0 {
            captured_frames as f32 / in_sr as f32
        } else {
            0.0
        };
        let input_view = AudioInputView {
            status: input_status,
            active_input: inv
                .active_input
                .clone()
                .or_else(|| self.config().audio_input_device.clone()),
            sample_rate: in_sr,
            channels: in_ch,
            buffer_frames: in_buf,
            peak: inp.peak,
            peak_hold: inp.peak_hold,
            meter: super::StereoMeterNorms::from_peaks_and_holds(inp.peak, inp.peak_hold),
            peak_db_labels: [
                cadence_core::dsp::format_db_fixed(inp.peak_hold[0].max(inp.peak[0])),
                cadence_core::dsp::format_db_fixed(inp.peak_hold[1].max(inp.peak[1])),
            ],
            clipped: inp.clipped,
            digital_silence: inp.digital_silence,
            mode_label: self.config().audio_input_mode.label(),
            monitor_label: self.config().audio_input_monitor.label(),
            monitoring: inp.monitoring,
            capture_phase: cap_phase,
            captured_sec,
            dropped_frames: self
                .capture()
                .recording()
                .dropped_frames
                .max(inp.dropped_frames),
            round_trip_latency_ms: rt_latency_ms,
            latency_trim_ms: self.config().audio_input_latency_ms,
            last_error: inv.input_last_error.clone(),
        };

        AudioDeckView {
            rows,
            cursor,
            status,
            cpu_load,
            peak_cpu_load,
            xrun_count: health.xrun_count,
            sample_rate,
            buffer_frames,
            latency_ms,
            channels,
            format_label: format_label.to_owned(),
            active_output: active_output.map(str::to_owned),
            silent_mode,
            overloaded: health.overloaded,
            failed: health.failed,
            last_error,
            input: input_view,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_core::material::Project;

    #[test]
    fn smart_macro_tiles_format_non_project_macros_with_native_parameter_units() {
        let mut app = App::new_in_memory(Project::demo(), "midi-unit.json".into()).unwrap();
        let rack_ref = app.selected_rack();
        app.open_rack(rack_ref).unwrap();
        let view = app.build_midi_view(&AudioSnapshot::default());
        let cutoff_tile = view
            .macros
            .iter()
            .find(|t| !t.is_project_macro && t.label.to_ascii_lowercase().contains("cutoff"))
            .expect("expected Cutoff Smart Macro tile for focused Rack instrument");
        assert!(
            cutoff_tile.value_display.contains("Hz"),
            "expected native Hz/kHz unit on Cutoff Smart Macro tile, got {:?}",
            cutoff_tile.value_display
        );
    }
}
