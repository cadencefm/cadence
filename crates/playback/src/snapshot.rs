//! What the audio side reports back each frame: transport, meters and activity.
use crate::capture::{AudioInputTelemetry, CapturePhase};
use crate::device::{AudioHealth, AudioInputStatus};
use cadence_sound::mixer::{RackRef, MAX_EFFECT_DEVICES, MAX_RACKS, MAX_RACK_MODULATORS};
use cadence_sound::rack::{MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE};

/// One transport gesture, published atomically and ordered with live key events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportIntent {
    Play {
        playing: bool,
    },
    /// Seek transport position without cutting ringing voices or effect tails.
    Seek {
        step: u64,
    },
    /// Stop and silence voices/mixer, seeking to `step` (document boundary / shutdown).
    Reset {
        step: u64,
    },
}

/// A rack-local control signal. Silence is a valid sample, distinct from a missing or bypassed source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackModOutput {
    id: std::num::NonZeroU16,
    signal: f32,
}

impl RackModOutput {
    pub fn new(id: u16, signal: f32) -> Option<Self> {
        let id = std::num::NonZeroU16::new(id)?;
        signal.is_finite().then_some(Self { id, signal })
    }

    pub const fn id(self) -> u16 {
        self.id.get()
    }

    pub const fn signal(self) -> f32 {
        self.signal
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackMeter {
    pub rack: RackRef,
    /// Current LFO and envelope outputs, addressed by stable rack-local ID, before link depth.
    pub modulators: [Option<RackModOutput>; MAX_RACK_MODULATORS],
    pub input_peak: [f32; 2],
    pub input_peak_hold: [f32; 2],
    pub output_peak: [f32; 2],
    pub output_peak_hold: [f32; 2],
    /// Smoothed post-fader stereo RMS (`[left, right]`, linear `0.0..`).
    pub output_rms: [f32; 2],
    /// Smoothed stereo phase correlation (`-1.0` inverted, `0.0` uncorrelated, `+1.0` mono/in-phase).
    pub stereo_correlation: f32,
    /// Informational 32-bit float headroom flag: true when an internal float bus
    /// exceeds 0 dBFS (`> 1.0`) on input or output (does NOT mean audible clipping!).
    pub hot: bool,
    /// True digital clipping flag: strictly true when non-finite occurs anywhere OR
    /// Master post-chain post-fader output exceeds `1.0` (0 dBFS DAC/WAV ceiling).
    pub clipped: bool,
}

impl RackMeter {
    pub fn modulator_output(&self, id: u16) -> Option<f32> {
        self.modulators
            .iter()
            .flatten()
            .find(|sample| sample.id() == id)
            .map(|sample| sample.signal())
    }
}

impl Default for RackMeter {
    fn default() -> Self {
        Self {
            rack: RackRef::Master,
            modulators: [None; MAX_RACK_MODULATORS],
            input_peak: [0.0; 2],
            input_peak_hold: [0.0; 2],
            output_peak: [0.0; 2],
            output_peak_hold: [0.0; 2],
            output_rms: [0.0; 2],
            stereo_correlation: 0.0,
            hot: false,
            clipped: false,
        }
    }
}

/// Live zero-alloc telemetry for one active rack-chain effect device.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectMeter {
    pub device_id: u64,
    /// Current dynamics gain reduction in dB (`>= 0.0`, `0.0` when inactive/bypassed).
    pub gain_reduction_db: f32,
    /// Peak-held dynamics gain reduction in dB (`>= 0.0`, 1.5s hold + decay).
    pub gr_hold_db: f32,
}

/// Live zero-alloc per-module and per-cable peak telemetry for one watched Eurorack
/// Modular Rack zone (`(rack_id, zone_id)`), published on [`AudioSnapshot`].
///
/// Audio modules and `InPort::In` cables report unclamped 32-bit float linear peaks
/// (`> 1.0` indicates internal float headroom); CV/Env/LFO modules and non-audio
/// modulation cables report normalized `0.0..=1.0` activity magnitudes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RackActivityTelemetry {
    /// Watched Voice Rack ID (`0` when inactive / no Patchbay target is watched).
    pub rack_id: u64,
    /// Watched zone ID inside `rack_id`.
    pub zone_id: u16,
    pub module_count: u8,
    pub module_ids: [u16; MAX_MODULES_PER_ZONE],
    pub module_peaks: [f32; MAX_MODULES_PER_ZONE],
    pub cable_count: u8,
    pub cable_ids: [u16; MAX_CABLES_PER_ZONE],
    pub cable_peaks: [f32; MAX_CABLES_PER_ZONE],
}

impl Default for RackActivityTelemetry {
    fn default() -> Self {
        Self {
            rack_id: 0,
            zone_id: 0,
            module_count: 0,
            module_ids: [0; MAX_MODULES_PER_ZONE],
            module_peaks: [0.0; MAX_MODULES_PER_ZONE],
            cable_count: 0,
            cable_ids: [0; MAX_CABLES_PER_ZONE],
            cable_peaks: [0.0; MAX_CABLES_PER_ZONE],
        }
    }
}

impl RackActivityTelemetry {
    /// Create a zeroed telemetry snapshot bound to `(rack_id, zone_id)`.
    #[inline]
    pub fn for_zone(rack_id: u64, zone_id: u16) -> Self {
        Self {
            rack_id,
            zone_id,
            ..Self::default()
        }
    }

    #[inline]
    pub const fn is_active(&self) -> bool {
        self.rack_id != 0
    }

    #[inline]
    pub const fn is_for(&self, rack_id: u64, zone_id: u16) -> bool {
        self.rack_id != 0 && self.rack_id == rack_id && self.zone_id == zone_id
    }

    /// Peak output magnitude for `module_id` (`0.0` if absent or non-finite).
    #[inline]
    pub fn module_peak(&self, module_id: u16) -> f32 {
        lookup_tracked_peak(
            &self.module_ids,
            &self.module_peaks,
            self.module_count,
            MAX_MODULES_PER_ZONE,
            module_id,
        )
    }

    /// Peak signal magnitude carried on `cable_id` (`0.0` if absent or non-finite).
    #[inline]
    pub fn cable_peak(&self, cable_id: u16) -> f32 {
        lookup_tracked_peak(
            &self.cable_ids,
            &self.cable_peaks,
            self.cable_count,
            MAX_CABLES_PER_ZONE,
            cable_id,
        )
    }

    /// Record or raise `module_id`'s peak magnitude in place (zero allocations).
    #[inline]
    pub fn merge_module_peak(&mut self, module_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.module_ids,
            &mut self.module_peaks,
            &mut self.module_count,
            MAX_MODULES_PER_ZONE,
            module_id,
            peak,
            true,
        );
    }

    /// Record or raise `cable_id`'s peak magnitude in place (zero allocations).
    #[inline]
    pub fn merge_cable_peak(&mut self, cable_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.cable_ids,
            &mut self.cable_peaks,
            &mut self.cable_count,
            MAX_CABLES_PER_ZONE,
            cable_id,
            peak,
            true,
        );
    }

    /// Set `module_id`'s peak magnitude directly (overwriting any existing value).
    #[inline]
    pub fn set_module_peak(&mut self, module_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.module_ids,
            &mut self.module_peaks,
            &mut self.module_count,
            MAX_MODULES_PER_ZONE,
            module_id,
            peak,
            false,
        );
    }

    /// Set `cable_id`'s peak magnitude directly (overwriting any existing value).
    #[inline]
    pub fn set_cable_peak(&mut self, cable_id: u16, peak: f32) {
        upsert_tracked_peak(
            &mut self.cable_ids,
            &mut self.cable_peaks,
            &mut self.cable_count,
            MAX_CABLES_PER_ZONE,
            cable_id,
            peak,
            false,
        );
    }

    /// Apply uniform exponential decay across all tracked module and cable peaks,
    /// snapping sub-floor tails strictly to `0.0`.
    #[inline]
    pub fn decay_all(&mut self, factor: f32, floor: f32) {
        let f = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mc = usize::from(self.module_count).min(MAX_MODULES_PER_ZONE);
        decay_tracked_peaks(&mut self.module_peaks[..mc], f, floor);
        let cc = usize::from(self.cable_count).min(MAX_CABLES_PER_ZONE);
        decay_tracked_peaks(&mut self.cable_peaks[..cc], f, floor);
    }

    /// Merge all module and cable peaks from `other` (preserving max per ID) when
    /// both track the same `(rack_id, zone_id)`.
    pub fn merge_from(&mut self, other: &Self) {
        if !other.is_for(self.rack_id, self.zone_id) {
            return;
        }
        let mc = usize::from(other.module_count).min(MAX_MODULES_PER_ZONE);
        for i in 0..mc {
            self.merge_module_peak(other.module_ids[i], other.module_peaks[i]);
        }
        let cc = usize::from(other.cable_count).min(MAX_CABLES_PER_ZONE);
        for i in 0..cc {
            self.merge_cable_peak(other.cable_ids[i], other.cable_peaks[i]);
        }
    }
}

#[inline]
fn lookup_tracked_peak(ids: &[u16], peaks: &[f32], count: u8, cap: usize, target_id: u16) -> f32 {
    let n = usize::from(count).min(cap);
    for i in 0..n {
        if ids[i] == target_id {
            let peak = peaks[i];
            return if peak.is_finite() { peak.max(0.0) } else { 0.0 };
        }
    }
    0.0
}

#[inline]
fn upsert_tracked_peak(
    ids: &mut [u16],
    peaks: &mut [f32],
    count: &mut u8,
    cap: usize,
    target_id: u16,
    peak: f32,
    merge_max: bool,
) {
    let sanitized = if peak.is_finite() { peak.max(0.0) } else { 0.0 };
    let n = usize::from(*count).min(cap);
    for i in 0..n {
        if ids[i] == target_id {
            if !merge_max || sanitized > peaks[i] {
                peaks[i] = sanitized;
            }
            return;
        }
    }
    if n < cap {
        ids[n] = target_id;
        peaks[n] = sanitized;
        *count = (n + 1) as u8;
    }
}

#[inline]
fn decay_tracked_peaks(peaks: &mut [f32], factor: f32, floor: f32) {
    for peak in peaks {
        let next = *peak * factor;
        *peak = if next < floor || !next.is_finite() {
            0.0
        } else {
            next
        };
    }
}

#[derive(Clone, Debug)]
pub struct AudioSnapshot {
    pub playing: bool,
    pub absolute_step: u64,
    /// Sub-step progress in `[0.0, 1.0)`, published tear-free with `absolute_step`
    /// every control block (~1.3 ms at 48 kHz) for smooth 60/120fps playheads.
    pub step_fraction: f32,
    pub peak: f32,
    pub peak_left: f32,
    pub peak_right: f32,
    pub waveform: Vec<f32>,
    pub sample_rate: u32,
    pub track_ids: [u64; MAX_RACKS],
    pub track_count: usize,
    /// Dry voice signals and post-fader Bus and Return signals, keyed by rack ID.
    pub track_waveforms: Vec<Vec<f32>>,
    pub event_overflows: u64,
    pub rack_meters: Vec<RackMeter>,
    /// Fixed-size zero-alloc live effect metering (e.g. dynamics gain reduction dB).
    pub effect_meters: [EffectMeter; MAX_EFFECT_DEVICES],
    pub effect_meter_count: usize,
    /// Fixed-size zero-alloc live Eurorack Patchbay per-module and per-cable telemetry.
    pub rack_activity: RackActivityTelemetry,
    pub pending: bool,
    /// The step the transport triggers next; live boundaries are computed from it.
    pub next_step: u64,
    /// Live stream health, callback CPU budget utilization, and xrun/overload state.
    pub health: AudioHealth,
    /// Live hardware audio input metering, software monitoring, and capture gate telemetry.
    pub input: AudioInputTelemetry,
    /// Live hardware audio input oscilloscope trace (populated when input stream is running).
    pub input_waveform: Vec<f32>,
    /// True while any off-timeline preview/audition voice is active (including natural release tail).
    pub audition_active: bool,
    /// Monotonic generation echoed by the audio thread once an audition request is observed,
    /// preventing async `observe_snapshot` races from prematurely clearing UI preview state.
    pub audition_generation: u32,
}

impl Default for AudioSnapshot {
    fn default() -> Self {
        Self {
            playing: false,
            absolute_step: 0,
            step_fraction: 0.0,
            peak: 0.0,
            peak_left: 0.0,
            peak_right: 0.0,
            waveform: Vec::new(),
            sample_rate: 0,
            track_ids: [0; MAX_RACKS],
            track_count: 0,
            track_waveforms: Vec::new(),
            event_overflows: 0,
            rack_meters: Vec::new(),
            effect_meters: [EffectMeter::default(); MAX_EFFECT_DEVICES],
            effect_meter_count: 0,
            rack_activity: RackActivityTelemetry::default(),
            pending: false,
            next_step: 0,
            health: AudioHealth::default(),
            input: AudioInputTelemetry::default(),
            input_waveform: Vec::new(),
            audition_active: false,
            audition_generation: 0,
        }
    }
}

impl AudioSnapshot {
    /// True when any live audio visual (transport, audition voice, master/dry/input scopes,
    /// decaying channel peak/RMS/hold meters, effect gain-reduction holds, or watched
    /// Rack Patchbay LEDs) is above silence and requires active UI refresh.
    pub fn has_visual_activity(&self) -> bool {
        const EPS: f32 = 1e-4;
        if self.playing || self.audition_active {
            return true;
        }
        if self.peak > EPS || self.peak_left > EPS || self.peak_right > EPS {
            return true;
        }
        if self.input.status == AudioInputStatus::Running
            && (self.input.peak[0] > EPS
                || self.input.peak[1] > EPS
                || self.input.peak_hold[0] > EPS
                || self.input.peak_hold[1] > EPS
                || self.input.capture_phase != CapturePhase::Idle)
        {
            return true;
        }
        if self
            .waveform
            .iter()
            .any(|&s| s.is_finite() && s.abs() > EPS)
        {
            return true;
        }
        if self
            .track_waveforms
            .iter()
            .any(|w| w.iter().any(|&s| s.is_finite() && s.abs() > EPS))
        {
            return true;
        }
        if self
            .input_waveform
            .iter()
            .any(|&s| s.is_finite() && s.abs() > EPS)
        {
            return true;
        }
        if self.rack_meters.iter().any(|m| {
            m.input_peak[0] > EPS
                || m.input_peak[1] > EPS
                || m.input_peak_hold[0] > EPS
                || m.input_peak_hold[1] > EPS
                || m.output_peak[0] > EPS
                || m.output_peak[1] > EPS
                || m.output_peak_hold[0] > EPS
                || m.output_peak_hold[1] > EPS
                || m.output_rms[0] > EPS
                || m.output_rms[1] > EPS
        }) {
            return true;
        }
        let em_count = self.effect_meter_count.min(MAX_EFFECT_DEVICES);
        if self.effect_meters[..em_count]
            .iter()
            .any(|m| m.gain_reduction_db > EPS || m.gr_hold_db > EPS)
        {
            return true;
        }
        if self.rack_activity.is_active() {
            let mc = usize::from(self.rack_activity.module_count).min(MAX_MODULES_PER_ZONE);
            if self.rack_activity.module_peaks[..mc]
                .iter()
                .any(|&p| p.is_finite() && p > EPS)
            {
                return true;
            }
            let cc = usize::from(self.rack_activity.cable_count).min(MAX_CABLES_PER_ZONE);
            if self.rack_activity.cable_peaks[..cc]
                .iter()
                .any(|&p| p.is_finite() && p > EPS)
            {
                return true;
            }
        }
        false
    }
    pub fn rack_meter(&self, rack: RackRef) -> Option<&RackMeter> {
        self.rack_meters.iter().find(|meter| meter.rack == rack)
    }

    pub fn rack_mod_output(&self, rack: RackRef, id: u16) -> Option<f32> {
        self.rack_meter(rack)?.modulator_output(id)
    }

    pub fn effect_meter(&self, device_id: u64) -> Option<&EffectMeter> {
        self.effect_meters
            .iter()
            .take(self.effect_meter_count.min(MAX_EFFECT_DEVICES))
            .find(|meter| meter.device_id == device_id)
    }

    pub fn effect_gain_reduction_db(&self, device_id: u64) -> f32 {
        self.effect_meter(device_id).map_or(0.0, |m| {
            if m.gain_reduction_db.is_finite() {
                m.gain_reduction_db.max(0.0)
            } else {
                0.0
            }
        })
    }

    pub fn effect_gr_hold_db(&self, device_id: u64) -> f32 {
        self.effect_meter(device_id).map_or(0.0, |m| {
            if m.gr_hold_db.is_finite() {
                m.gr_hold_db.max(0.0)
            } else {
                0.0
            }
        })
    }

    pub fn set_effect_meter(&mut self, device_id: u64, gain_reduction_db: f32, gr_hold_db: f32) {
        let gr = if gain_reduction_db.is_finite() {
            gain_reduction_db.max(0.0)
        } else {
            0.0
        };
        let hold = if gr_hold_db.is_finite() {
            gr_hold_db.max(gr)
        } else {
            gr
        };
        let count = self.effect_meter_count.min(MAX_EFFECT_DEVICES);
        if let Some(existing) = self.effect_meters[..count]
            .iter_mut()
            .find(|m| m.device_id == device_id)
        {
            existing.gain_reduction_db = gr;
            existing.gr_hold_db = hold;
            return;
        }
        if count < MAX_EFFECT_DEVICES {
            self.effect_meters[count] = EffectMeter {
                device_id,
                gain_reduction_db: gr,
                gr_hold_db: hold,
            };
            self.effect_meter_count = count + 1;
        }
    }

    pub fn track_waveform(&self, rack_id: u64) -> &[f32] {
        self.track_ids
            .iter()
            .take(self.track_count.min(MAX_RACKS))
            .position(|&id| id == rack_id)
            .and_then(|index| self.track_waveforms.get(index))
            .map_or(&[], Vec::as_slice)
    }

    /// Live peak magnitude for `module_id` in `(rack_id, zone_id)` (`0.0` when unwatched/silent).
    #[inline]
    pub fn rack_module_peak(&self, rack_id: u64, zone_id: u16, module_id: u16) -> f32 {
        if self.rack_activity.is_for(rack_id, zone_id) {
            self.rack_activity.module_peak(module_id)
        } else {
            0.0
        }
    }

    /// Live peak magnitude for `cable_id` in `(rack_id, zone_id)` (`0.0` when unwatched/silent).
    #[inline]
    pub fn rack_cable_peak(&self, rack_id: u64, zone_id: u16, cable_id: u16) -> f32 {
        if self.rack_activity.is_for(rack_id, zone_id) {
            self.rack_activity.cable_peak(cable_id)
        } else {
            0.0
        }
    }

    /// Install a [`RackActivityTelemetry`] snapshot on this [`AudioSnapshot`].
    #[inline]
    pub fn set_rack_activity(&mut self, telemetry: RackActivityTelemetry) {
        self.rack_activity = telemetry;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi::MidiMessage;

    #[test]
    fn rack_activity_telemetry_merges_decays_and_sanitizes_non_finite() {
        let mut tel = RackActivityTelemetry::for_zone(7, 2);
        assert!(tel.is_for(7, 2));
        assert!(!tel.is_for(7, 3));
        assert!(!tel.is_for(8, 2));

        tel.merge_module_peak(1, 0.4);
        tel.merge_module_peak(1, 0.9);
        tel.merge_module_peak(1, 0.2); // lower value must not overwrite higher peak
        tel.merge_module_peak(2, f32::NAN);
        tel.merge_cable_peak(10, 0.65);
        tel.merge_cable_peak(11, -3.0);

        assert!((tel.module_peak(1) - 0.9).abs() < 1e-6);
        assert_eq!(tel.module_peak(2), 0.0);
        assert_eq!(tel.module_peak(99), 0.0);
        assert!((tel.cable_peak(10) - 0.65).abs() < 1e-6);
        assert_eq!(tel.cable_peak(11), 0.0);

        let mut snap = AudioSnapshot::default();
        snap.set_rack_activity(tel);
        assert!((snap.rack_module_peak(7, 2, 1) - 0.9).abs() < 1e-6);
        assert_eq!(snap.rack_module_peak(7, 1, 1), 0.0);
        assert!((snap.rack_cable_peak(7, 2, 10) - 0.65).abs() < 1e-6);

        tel.decay_all(0.5, 1e-4);
        assert!((tel.module_peak(1) - 0.45).abs() < 1e-6);
        assert!((tel.cable_peak(10) - 0.325).abs() < 1e-6);
        tel.decay_all(1e-6, 1e-4);
        assert_eq!(tel.module_peak(1), 0.0);
        assert_eq!(tel.cable_peak(10), 0.0);
    }

    #[test]
    fn audio_snapshot_visual_activity_audition_generation_and_stereo_meter_defaults() {
        let mut snap = AudioSnapshot::default();
        assert_eq!(snap.audition_generation, 0);
        assert!(!snap.audition_active);
        assert!(!snap.has_visual_activity());

        let meter = RackMeter::default();
        assert_eq!(meter.output_rms, [0.0, 0.0]);
        assert_eq!(meter.stereo_correlation, 0.0);

        snap.audition_active = true;
        assert!(snap.has_visual_activity());
        snap.audition_active = false;
        snap.peak = 0.05;
        assert!(snap.has_visual_activity());
        snap.peak = 0.0;
        snap.playing = true;
        assert!(snap.has_visual_activity());

        assert_eq!(AudioHealth::default().format_label(), "—");
        // MMC SysEx with invalid high-bit data byte must not parse as a transport command.
        assert!(MidiMessage::parse(&[0xF0, 0x7F, 0x80, 0x06, 0x02, 0xF7]).is_none());
        assert_eq!(
            MidiMessage::parse(&[0xF0, 0x7F, 0x7F, 0x06, 0x02, 0xF7]),
            Some(MidiMessage::Mmc { command: 0x02 })
        );
    }
}
