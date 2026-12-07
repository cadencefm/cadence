//! Lock-free shared audio state, command mailboxes, SPSC stereo rings, and atomic score publication.
use super::*;
use crate::mix_engine::{score_effect_specs, ActiveEffect, PreparedEffect};
use cadence_core::mixer::{EffectKindTag, EffectParam, MAX_EFFECT_DEVICES};
use cadence_core::music::{DEFAULT_BPM, MAX_MIDI_NOTE};
use cadence_core::rack::{
    CompiledZoneGraph, ModuleParam, RackPatch, RackZone, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE,
};
use cadence_core::runtime::{
    AudioErrorCode, AudioHealth, AudioInputMode, AudioInputStatus, AudioInputTelemetry,
    AudioStreamStatus, CapturePhase, EffectMeter, InputMonitorMode, LiveParamPatch,
    RackActivityTelemetry, DEFAULT_SAMPLE_RATE_HZ, MAX_AUDIO_SAMPLE_RATE, MIN_AUDIO_SAMPLE_RATE,
};
use std::ptr;
use std::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU16, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering,
};
use std::sync::{Arc, Mutex};

pub(super) const VOICES: usize = 256;
/// Number of downsampled oscilloscope frames published per Master, track, and input ring.
pub const SCOPE_SAMPLES: usize = 256;
pub(super) const WAVE_SAMPLES: usize = SCOPE_SAMPLES;
/// Target oscilloscope downsampling cadence (`1_500 Hz`:
/// `32` frames @ 44.1/48 kHz, `64` @ 96 kHz, `128` @ 192 kHz).
pub(super) const WAVE_DOWNSAMPLE_TARGET_HZ: f64 = 1_500.0;
pub(super) const MAILBOXES: usize = 64;
pub(super) const TRANSPORT_MAILBOXES: usize = 16;
pub(super) const SILENT_RATE: u32 = DEFAULT_SAMPLE_RATE_HZ;
pub(super) const SILENT_BLOCK: usize = 256;
/// Sustained bit-for-bit `0.0` input duration (`0.25 s`) before flagging `digital_silence`.
pub(super) const INPUT_DIGITAL_SILENCE_SEC: f64 = 0.25;
pub(super) const PREVIEW_TRACK: u8 = 254;
pub(super) const EVENT_RESERVED: u64 = 1 << 63;
/// Transport positions are unbounded; 40 bits is millennia of music at 300 BPM.
pub(super) const TRANSPORT_STEP_MASK: u64 = (1 << 40) - 1;
/// Packed `(step: 48 bits, frac_u16: 16 bits)` for tear-free snapshot reads.
pub(super) const STEP_POS_MASK: u64 = (1 << 48) - 1;
pub(super) const EVENT_HAS_BINDING: u64 = 1 << 62;
const EVENT_PAYLOAD_MASK: u64 = !(EVENT_RESERVED | EVENT_HAS_BINDING);
/// Power-of-two stereo audio tap ring capacity (`262_144` frames ≈ 5.46 s @ 48 kHz, ~2 MiB heap-boxed).
pub const AUDIO_TAP_CAPACITY: usize = 1 << 18;
/// Power-of-two stereo live audio input capture ring capacity (`262_144` frames ≈ 5.46 s @ 48 kHz).
pub const AUDIO_CAPTURE_CAPACITY: usize = 1 << 18;
/// Power-of-two stereo software input monitor ring capacity (`32_768` frames ≈ 170 ms @ 192 kHz,
/// `85 ms @ 384 kHz`, 256 KiB heap-boxed).
pub(super) const AUDIO_MONITOR_CAPACITY: usize = 1 << 15;
/// Power-of-two lock-free SPSC ring capacity for Tier-0 (`Continuous`) RT parameter pushes.
pub(super) const LIVE_PARAM_CAPACITY: usize = 128;
pub(super) const LIVE_PARAM_MASK: usize = LIVE_PARAM_CAPACITY - 1;

/// Lock-free error category stored in the input audio callback's atomic slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum AudioInputErrorCode {
    #[default]
    None = 0,
    DeviceUnavailable = 1,
    BackendError = 2,
}

impl AudioInputErrorCode {
    #[inline]
    pub(super) const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::DeviceUnavailable,
            2 => Self::BackendError,
            _ => Self::None,
        }
    }

    #[inline]
    pub(super) const fn message(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::DeviceUnavailable => Some("Audio input device disconnected or unavailable"),
            Self::BackendError => Some("Audio input stream error"),
        }
    }
}

/// Authoritative binary tag for [`ChannelRef`] across lock-free meters and parameter rings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum PackedChannelKind {
    Empty = 0,
    Master = 1,
    Channel = 2,
}

impl PackedChannelKind {
    #[inline]
    pub(super) const fn encode_ref(channel: ChannelRef) -> (u8, u64) {
        match channel {
            ChannelRef::Master => (Self::Master as u8, 0),
            ChannelRef::Channel(id) => (Self::Channel as u8, id),
        }
    }

    #[inline]
    pub(super) const fn decode_ref(raw: u8, id: u64) -> Option<ChannelRef> {
        match raw {
            1 => Some(ChannelRef::Master),
            2 => Some(ChannelRef::Channel(id)),
            _ => None,
        }
    }
}

const LIVE_PARAM_TAG_MASK: u64 = 0b111;
const LIVE_PARAM_CH_SHIFT: u64 = 3;
const LIVE_PARAM_CH_MASK: u64 = 0b11;

fn pack_live_param(patch: LiveParamPatch) -> [u64; 3] {
    match patch {
        LiveParamPatch::MixerGain { channel, gain } => {
            let (kind, id) = PackedChannelKind::encode_ref(channel);
            [
                1 | (u64::from(kind) << LIVE_PARAM_CH_SHIFT),
                id,
                u64::from(gain.to_bits()),
            ]
        }
        LiveParamPatch::MixerPan { channel, pan } => {
            let (kind, id) = PackedChannelKind::encode_ref(channel);
            [
                2 | (u64::from(kind) << LIVE_PARAM_CH_SHIFT),
                id,
                u64::from(pan.to_bits()),
            ]
        }
        LiveParamPatch::MixerSend {
            channel,
            target,
            amount,
        } => {
            let (kind, id) = PackedChannelKind::encode_ref(channel);
            [
                3 | (u64::from(kind) << LIVE_PARAM_CH_SHIFT) | (u64::from(amount.to_bits()) << 32),
                id,
                target,
            ]
        }
        LiveParamPatch::EffectParam {
            device_id,
            param,
            norm,
        } => [
            4 | (u64::from(param as u8) << 8) | (u64::from(norm.to_bits()) << 32),
            device_id,
            0,
        ],
        LiveParamPatch::VoiceModuleParam {
            inst_id,
            zone_id,
            module_id,
            param,
            norm,
        } => [
            5 | (u64::from(param as u8) << 8) | (u64::from(norm.to_bits()) << 32),
            inst_id,
            u64::from(zone_id) | (u64::from(module_id) << 16),
        ],
        LiveParamPatch::VoiceCableAmount {
            inst_id,
            zone_id,
            cable_id,
            norm,
        } => [
            6 | (u64::from(norm.to_bits()) << 32),
            inst_id,
            u64::from(zone_id) | (u64::from(cable_id) << 16),
        ],
    }
}

fn unpack_live_param(words: [u64; 3]) -> Option<LiveParamPatch> {
    let w0 = words[0];
    let tag = w0 & LIVE_PARAM_TAG_MASK;
    let decode_ch = |bits: u64, id: u64| -> Option<ChannelRef> {
        let raw_kind = ((bits >> LIVE_PARAM_CH_SHIFT) & LIVE_PARAM_CH_MASK) as u8;
        PackedChannelKind::decode_ref(raw_kind, id)
    };
    match tag {
        1 => Some(LiveParamPatch::MixerGain {
            channel: decode_ch(w0, words[1])?,
            gain: f32::from_bits(words[2] as u32),
        }),
        2 => Some(LiveParamPatch::MixerPan {
            channel: decode_ch(w0, words[1])?,
            pan: f32::from_bits(words[2] as u32),
        }),
        3 => Some(LiveParamPatch::MixerSend {
            channel: decode_ch(w0, words[1])?,
            target: words[2],
            amount: f32::from_bits((w0 >> 32) as u32),
        }),
        4 => {
            let param_idx = ((w0 >> 8) & 0xFF) as usize;
            let param = *EffectParam::ALL.get(param_idx)?;
            Some(LiveParamPatch::EffectParam {
                device_id: words[1],
                param,
                norm: f32::from_bits((w0 >> 32) as u32),
            })
        }
        5 => {
            let param_idx = ((w0 >> 8) & 0xFF) as usize;
            let param = *ModuleParam::ALL.get(param_idx)?;
            Some(LiveParamPatch::VoiceModuleParam {
                inst_id: words[1],
                zone_id: (words[2] & 0xFFFF) as u16,
                module_id: ((words[2] >> 16) & 0xFFFF) as u16,
                param,
                norm: f32::from_bits((w0 >> 32) as u32),
            })
        }
        6 => Some(LiveParamPatch::VoiceCableAmount {
            inst_id: words[1],
            zone_id: (words[2] & 0xFFFF) as u16,
            cable_id: ((words[2] >> 16) & 0xFFFF) as u16,
            norm: f32::from_bits((w0 >> 32) as u32),
        }),
        _ => None,
    }
}

pub(super) fn pack_step_position(step: u64, frac: f64) -> u64 {
    let frac_u16 = (frac.clamp(0.0, 0.99998) * 65_536.0) as u64;
    (step & STEP_POS_MASK) | (frac_u16 << 48)
}

pub(super) fn unpack_step_position(bits: u64) -> (u64, f32) {
    (bits & STEP_POS_MASK, (bits >> 48) as f32 / 65_536.0)
}

fn pack_transport_intent(intent: TransportIntent) -> u64 {
    match intent {
        TransportIntent::Play { playing } => 1 | (u64::from(playing) << 2),
        TransportIntent::Seek { step } => 2 | ((step & TRANSPORT_STEP_MASK) << 2),
        TransportIntent::Reset { step } => 3 | ((step & TRANSPORT_STEP_MASK) << 2),
    }
}

fn unpack_transport_intent(bits: u64) -> Option<TransportIntent> {
    match bits & 0b11 {
        1 => Some(TransportIntent::Play {
            playing: bits & 4 != 0,
        }),
        2 => Some(TransportIntent::Seek {
            step: (bits >> 2) & TRANSPORT_STEP_MASK,
        }),
        3 => Some(TransportIntent::Reset {
            step: (bits >> 2) & TRANSPORT_STEP_MASK,
        }),
        _ => None,
    }
}

const RT_EVENT_TAG_MASK: u64 = 0b111;
const RT_TAG_LIVE_HELD: u64 = 1;
const RT_TAG_LIVE_ONESHOT: u64 = 2;
const RT_TAG_LIVE_OFF: u64 = 3;
const RT_TAG_TRANSPORT: u64 = 4;
const RT_TAG_AUDITION_SLOT: u64 = 5;
const RT_TRACK_SHIFT: u64 = 3;
const RT_TRACK_MASK: u64 = 0xFF;
const RT_MIDI_SHIFT: u64 = 11;
const RT_MIDI_MASK: u64 = 0x7F;
const RT_VEL_SHIFT: u64 = 18;
const RT_VEL_MASK: u64 = 0xFFFF;
const RT_VEL_U16_SCALE: f32 = 65_535.0;

/// Single source of truth for lock-free real-time mailbox event bit-packing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PackedRtEvent {
    LiveNoteOn {
        track_index: usize,
        midi: u8,
        velocity: f32,
        sustain: bool,
    },
    LiveNoteOff {
        track_index: usize,
        midi: u8,
    },
    Transport(TransportIntent),
    AuditionSlot,
}

impl PackedRtEvent {
    #[inline]
    pub(super) fn encode(self) -> u64 {
        match self {
            Self::LiveNoteOn {
                track_index,
                midi,
                velocity,
                sustain,
            } => {
                let tag = if sustain {
                    RT_TAG_LIVE_HELD
                } else {
                    RT_TAG_LIVE_ONESHOT
                };
                let trk = (track_index as u64) & RT_TRACK_MASK;
                let note = u64::from(midi.min(MAX_MIDI_NOTE)) & RT_MIDI_MASK;
                let vel = if velocity.is_finite() {
                    (velocity.clamp(0.0, 1.0) * RT_VEL_U16_SCALE).round() as u64
                } else {
                    0
                } & RT_VEL_MASK;
                tag | (trk << RT_TRACK_SHIFT) | (note << RT_MIDI_SHIFT) | (vel << RT_VEL_SHIFT)
            }
            Self::LiveNoteOff { track_index, midi } => {
                let trk = (track_index as u64) & RT_TRACK_MASK;
                let note = u64::from(midi.min(MAX_MIDI_NOTE)) & RT_MIDI_MASK;
                RT_TAG_LIVE_OFF | (trk << RT_TRACK_SHIFT) | (note << RT_MIDI_SHIFT)
            }
            Self::Transport(intent) => {
                RT_TAG_TRANSPORT | (pack_transport_intent(intent) << RT_TRACK_SHIFT)
            }
            Self::AuditionSlot => RT_TAG_AUDITION_SLOT,
        }
    }

    #[inline]
    pub(super) fn decode(raw_bits: u64) -> Option<Self> {
        let bits = raw_bits & EVENT_PAYLOAD_MASK;
        let tag = bits & RT_EVENT_TAG_MASK;
        let track_index = ((bits >> RT_TRACK_SHIFT) & RT_TRACK_MASK) as usize;
        let midi = ((bits >> RT_MIDI_SHIFT) & RT_MIDI_MASK) as u8;
        let velocity = ((bits >> RT_VEL_SHIFT) & RT_VEL_MASK) as f32 / RT_VEL_U16_SCALE;
        match tag {
            RT_TAG_LIVE_HELD => Some(Self::LiveNoteOn {
                track_index,
                midi,
                velocity,
                sustain: true,
            }),
            RT_TAG_LIVE_ONESHOT => Some(Self::LiveNoteOn {
                track_index,
                midi,
                velocity,
                sustain: false,
            }),
            RT_TAG_LIVE_OFF => Some(Self::LiveNoteOff { track_index, midi }),
            RT_TAG_TRANSPORT => Some(Self::Transport(unpack_transport_intent(
                bits >> RT_TRACK_SHIFT,
            )?)),
            RT_TAG_AUDITION_SLOT => Some(Self::AuditionSlot),
            _ => None,
        }
    }

    #[inline]
    pub(super) const fn is_transport_bits(raw_bits: u64) -> bool {
        (raw_bits & EVENT_PAYLOAD_MASK & RT_EVENT_TAG_MASK) == RT_TAG_TRANSPORT
    }
}

/// Lock-free single-producer / single-consumer latest-value pointer cell with
/// two retirement slots so the audio callback never drops heap allocations.
pub(super) struct AtomicBoxSlot<T> {
    pending: AtomicPtr<T>,
    retired: [AtomicPtr<T>; 2],
}

impl<T> AtomicBoxSlot<T> {
    pub(super) fn new() -> Self {
        Self {
            pending: AtomicPtr::new(ptr::null_mut()),
            retired: std::array::from_fn(|_| AtomicPtr::new(ptr::null_mut())),
        }
    }

    pub(super) fn reclaim(&self) {
        for slot in &self.retired {
            let old = slot.swap(ptr::null_mut(), Ordering::AcqRel);
            if !old.is_null() {
                // SAFETY: exclusive ownership transferred back from audio callback.
                unsafe { drop(Box::from_raw(old)) };
            }
        }
    }

    pub(super) fn publish(&self, value: T) {
        self.reclaim();
        let new = Box::into_raw(Box::new(value));
        let superseded = self.pending.swap(new, Ordering::AcqRel);
        if !superseded.is_null() {
            // SAFETY: never observed by callback; unique ownership obtained by swap.
            unsafe { drop(Box::from_raw(superseded)) };
        }
    }

    /// SPSC publication with control-thread inheritance from a superseded value.
    /// The callback sees either complete value, never the intermediate merge.
    pub(super) fn publish_merged(&self, mut value: T, merge: impl FnOnce(&mut T, &mut T)) {
        self.reclaim();
        let superseded = self.pending.swap(ptr::null_mut(), Ordering::AcqRel);
        if !superseded.is_null() {
            // SAFETY: swap removed the pointer before the callback could own it.
            let mut previous = unsafe { Box::from_raw(superseded) };
            merge(&mut value, &mut previous);
        }
        self.pending
            .store(Box::into_raw(Box::new(value)), Ordering::Release);
    }

    pub(super) fn commit_into(&self, target: &mut Box<T>) -> bool {
        let Some(retire_idx) = self
            .retired
            .iter()
            .position(|slot| slot.load(Ordering::Acquire).is_null())
        else {
            return false;
        };
        let pending = self.pending.swap(ptr::null_mut(), Ordering::AcqRel);
        if pending.is_null() {
            return false;
        }
        // SAFETY: produced by Box::into_raw in publish(); exclusively owned here.
        let next = unsafe { Box::from_raw(pending) };
        let old = std::mem::replace(target, next);
        self.retired[retire_idx].store(Box::into_raw(old), Ordering::Release);
        true
    }

    pub(super) fn has_pending(&self) -> bool {
        !self.pending.load(Ordering::Acquire).is_null()
    }

    /// Off-RT only: drop pending and retired values while no audio callback is running.
    #[cfg(any(feature = "audio", test))]
    pub(super) fn clear(&self) {
        for slot in std::iter::once(&self.pending).chain(self.retired.iter()) {
            let ptr = slot.swap(ptr::null_mut(), Ordering::AcqRel);
            if !ptr.is_null() {
                // SAFETY: called strictly off-RT after the audio stream/worker has stopped.
                unsafe { drop(Box::from_raw(ptr)) };
            }
        }
    }
}

impl<T> Drop for AtomicBoxSlot<T> {
    fn drop(&mut self) {
        for slot in std::iter::once(&self.pending).chain(self.retired.iter()) {
            let ptr = slot.swap(ptr::null_mut(), Ordering::AcqRel);
            if !ptr.is_null() {
                unsafe { drop(Box::from_raw(ptr)) };
            }
        }
    }
}

pub(super) enum AuditionKind {
    Sample {
        sample: Arc<SampleData>,
        zone: RackZone,
        graph: CompiledZoneGraph,
    },
    Rack {
        patch: RackPatch,
        compiled_zones: Vec<CompiledZoneGraph>,
        midi: u8,
        velocity: f32,
    },
    Stop,
}
pub(super) struct AuditionRequest {
    pub(super) kind: AuditionKind,
    pub(super) sequence: u64,
    pub(super) project_generation: u64,
    pub(super) audition_generation: u64,
}

#[derive(Clone, Copy, Default)]
pub(super) struct LiveEvent {
    pub(super) packed: u64,
    pub(super) track_id: u64,
    pub(super) sequence: u64,
    pub(super) project_generation: u64,
    pub(super) source_lane: Option<u64>,
}

/// The identity boundary travels with the score; coalescing publications cannot
/// lose it and the callback retires the replaced score and evicted effects on the
/// control thread.
pub(super) struct ProjectPublication {
    pub(super) project: Option<Box<ScoreWindow>>,
    pub(super) samples: Option<Box<SampleBank>>,
    /// Control-thread pre-allocated insert effects handed into `MixerEngine::adopt_prepared`
    /// with zero RT allocations and zero RT drops.
    pub(super) prepared_effects: Vec<PreparedEffect>,
    /// Pre-sized (`capacity >= MAX_EFFECT_DEVICES`) retirement sink filled by the RT thread
    /// with evicted [`ActiveEffect`] instances and dropped off-RT via `AtomicBoxSlot::reclaim`.
    pub(super) retired_effects: Vec<ActiveEffect>,
    pub(super) generation: u64,
    /// Optional audition-mode switch traveling atomically with the published score.
    pub(super) audition_mode: Option<bool>,
    /// Optional monotonic audition generation echoed onto `AudioSnapshot` once committed.
    pub(super) audition_generation: Option<u64>,
}

impl ProjectPublication {
    /// Merge an unadopted previous publication into `self` off the RT thread,
    /// carrying forward any sample bank and still-needed prepared effects.
    pub(super) fn merge_from_previous(&mut self, previous: &mut Self) {
        if self.samples.is_none() && self.generation == previous.generation {
            self.samples = previous.samples.take();
        }
        if self.audition_mode.is_none() {
            self.audition_mode = previous.audition_mode;
        }
        if self.audition_generation.is_none() {
            self.audition_generation = previous.audition_generation;
        }
        if !previous.prepared_effects.is_empty() {
            if let Some(score) = self.project.as_deref() {
                let wanted = crate::mix_engine::score_effect_specs(score);
                for mut item in previous.prepared_effects.drain(..) {
                    if item.effect.is_some()
                        && wanted.contains(&(item.id, item.tag))
                        && !self
                            .prepared_effects
                            .iter()
                            .any(|p| p.id == item.id && p.tag == item.tag)
                    {
                        self.prepared_effects.push(item);
                    } else {
                        let _ = item.effect.take();
                    }
                }
            }
        }
    }
}

pub(super) struct SharedChannelMeter {
    pub(super) kind: AtomicU8,
    pub(super) id: AtomicU64,
    pub(super) input: [AtomicU32; 2],
    pub(super) input_hold: [AtomicU32; 2],
    pub(super) output: [AtomicU32; 2],
    pub(super) output_hold: [AtomicU32; 2],
    pub(super) output_rms: [AtomicU32; 2],
    pub(super) stereo_correlation: AtomicU32,
    pub(super) hot: AtomicBool,
    pub(super) clipped: AtomicBool,
}
impl SharedChannelMeter {
    pub(super) fn new() -> Self {
        Self {
            kind: AtomicU8::new(PackedChannelKind::Empty as u8),
            id: AtomicU64::new(0),
            input: std::array::from_fn(|_| AtomicU32::new(0)),
            input_hold: std::array::from_fn(|_| AtomicU32::new(0)),
            output: std::array::from_fn(|_| AtomicU32::new(0)),
            output_hold: std::array::from_fn(|_| AtomicU32::new(0)),
            output_rms: std::array::from_fn(|_| AtomicU32::new(0)),
            stereo_correlation: AtomicU32::new(0.0_f32.to_bits()),
            hot: AtomicBool::new(false),
            clipped: AtomicBool::new(false),
        }
    }
    pub(super) fn clear(&self) {
        self.kind
            .store(PackedChannelKind::Empty as u8, Ordering::Relaxed);
    }
    pub(super) fn write(&self, meter: ChannelMeter) {
        let (kind, id) = PackedChannelKind::encode_ref(meter.channel);
        self.id.store(id, Ordering::Relaxed);
        for channel in 0..2 {
            self.input[channel].store(meter.input_peak[channel].to_bits(), Ordering::Relaxed);
            self.input_hold[channel]
                .store(meter.input_peak_hold[channel].to_bits(), Ordering::Relaxed);
            self.output[channel].store(meter.output_peak[channel].to_bits(), Ordering::Relaxed);
            self.output_hold[channel]
                .store(meter.output_peak_hold[channel].to_bits(), Ordering::Relaxed);
            self.output_rms[channel].store(meter.output_rms[channel].to_bits(), Ordering::Relaxed);
        }
        self.stereo_correlation
            .store(meter.stereo_correlation.to_bits(), Ordering::Relaxed);
        self.hot.store(meter.hot, Ordering::Relaxed);
        self.clipped.store(meter.clipped, Ordering::Relaxed);
        self.kind.store(kind, Ordering::Relaxed);
    }
    pub(super) fn read(&self) -> Option<ChannelMeter> {
        let id = self.id.load(Ordering::Relaxed);
        let channel = PackedChannelKind::decode_ref(self.kind.load(Ordering::Relaxed), id)?;
        Some(ChannelMeter {
            channel,
            input_peak: std::array::from_fn(|i| {
                f32::from_bits(self.input[i].load(Ordering::Relaxed))
            }),
            input_peak_hold: std::array::from_fn(|i| {
                f32::from_bits(self.input_hold[i].load(Ordering::Relaxed))
            }),
            output_peak: std::array::from_fn(|i| {
                f32::from_bits(self.output[i].load(Ordering::Relaxed))
            }),
            output_peak_hold: std::array::from_fn(|i| {
                f32::from_bits(self.output_hold[i].load(Ordering::Relaxed))
            }),
            output_rms: std::array::from_fn(|i| {
                f32::from_bits(self.output_rms[i].load(Ordering::Relaxed))
            }),
            stereo_correlation: f32::from_bits(self.stereo_correlation.load(Ordering::Relaxed)),
            hot: self.hot.load(Ordering::Relaxed),
            clipped: self.clipped.load(Ordering::Relaxed),
        })
    }
}

pub(super) struct SharedEffectMeter {
    pub(super) valid: AtomicBool,
    pub(super) device_id: AtomicU64,
    pub(super) gain_reduction_db: AtomicU32,
    pub(super) gr_hold_db: AtomicU32,
}
impl SharedEffectMeter {
    pub(super) fn new() -> Self {
        Self {
            valid: AtomicBool::new(false),
            device_id: AtomicU64::new(0),
            gain_reduction_db: AtomicU32::new(0.0_f32.to_bits()),
            gr_hold_db: AtomicU32::new(0.0_f32.to_bits()),
        }
    }
    pub(super) fn write(&self, meter: EffectMeter) {
        self.device_id.store(meter.device_id, Ordering::Relaxed);
        self.gain_reduction_db
            .store(meter.gain_reduction_db.to_bits(), Ordering::Relaxed);
        self.gr_hold_db
            .store(meter.gr_hold_db.to_bits(), Ordering::Relaxed);
        self.valid.store(true, Ordering::Relaxed);
    }
    pub(super) fn clear(&self) {
        self.valid.store(false, Ordering::Relaxed);
    }
    pub(super) fn read(&self) -> Option<EffectMeter> {
        if !self.valid.load(Ordering::Relaxed) {
            return None;
        }
        Some(EffectMeter {
            device_id: self.device_id.load(Ordering::Relaxed),
            gain_reduction_db: f32::from_bits(self.gain_reduction_db.load(Ordering::Relaxed)),
            gr_hold_db: f32::from_bits(self.gr_hold_db.load(Ordering::Relaxed)),
        })
    }
}

pub(super) struct SharedRackActivity {
    pub(super) instrument_id: AtomicU64,
    pub(super) zone_id: AtomicU16,
    pub(super) module_count: AtomicU8,
    pub(super) cable_count: AtomicU8,
    pub(super) module_ids: [AtomicU16; MAX_MODULES_PER_ZONE],
    pub(super) module_peaks: [AtomicU32; MAX_MODULES_PER_ZONE],
    pub(super) cable_ids: [AtomicU16; MAX_CABLES_PER_ZONE],
    pub(super) cable_peaks: [AtomicU32; MAX_CABLES_PER_ZONE],
}

impl SharedRackActivity {
    pub(super) fn new() -> Self {
        Self {
            instrument_id: AtomicU64::new(0),
            zone_id: AtomicU16::new(0),
            module_count: AtomicU8::new(0),
            cable_count: AtomicU8::new(0),
            module_ids: std::array::from_fn(|_| AtomicU16::new(0)),
            module_peaks: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
            cable_ids: std::array::from_fn(|_| AtomicU16::new(0)),
            cable_peaks: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
        }
    }

    pub(super) fn write(&self, telemetry: &RackActivityTelemetry) {
        if !telemetry.is_active() {
            if self.instrument_id.load(Ordering::Relaxed) != 0 {
                self.clear();
            }
            return;
        }
        let mc = usize::from(telemetry.module_count).min(MAX_MODULES_PER_ZONE);
        let cc = usize::from(telemetry.cable_count).min(MAX_CABLES_PER_ZONE);
        self.instrument_id
            .store(telemetry.instrument_id, Ordering::Relaxed);
        self.zone_id.store(telemetry.zone_id, Ordering::Relaxed);
        self.module_count.store(mc as u8, Ordering::Relaxed);
        self.cable_count.store(cc as u8, Ordering::Relaxed);
        for i in 0..mc {
            self.module_ids[i].store(telemetry.module_ids[i], Ordering::Relaxed);
            self.module_peaks[i].store(telemetry.module_peaks[i].to_bits(), Ordering::Relaxed);
        }
        for i in 0..cc {
            self.cable_ids[i].store(telemetry.cable_ids[i], Ordering::Relaxed);
            self.cable_peaks[i].store(telemetry.cable_peaks[i].to_bits(), Ordering::Relaxed);
        }
    }

    pub(super) fn clear(&self) {
        self.instrument_id.store(0, Ordering::Relaxed);
        self.zone_id.store(0, Ordering::Relaxed);
        self.module_count.store(0, Ordering::Relaxed);
        self.cable_count.store(0, Ordering::Relaxed);
    }

    pub(super) fn read(&self) -> RackActivityTelemetry {
        let instrument_id = self.instrument_id.load(Ordering::Relaxed);
        if instrument_id == 0 {
            return RackActivityTelemetry::default();
        }
        let zone_id = self.zone_id.load(Ordering::Relaxed);
        let mc = usize::from(self.module_count.load(Ordering::Relaxed)).min(MAX_MODULES_PER_ZONE);
        let cc = usize::from(self.cable_count.load(Ordering::Relaxed)).min(MAX_CABLES_PER_ZONE);
        let mut out = RackActivityTelemetry::for_zone(instrument_id, zone_id);
        out.module_count = mc as u8;
        out.cable_count = cc as u8;
        for i in 0..mc {
            out.module_ids[i] = self.module_ids[i].load(Ordering::Relaxed);
            out.module_peaks[i] = f32::from_bits(self.module_peaks[i].load(Ordering::Relaxed));
        }
        for i in 0..cc {
            out.cable_ids[i] = self.cable_ids[i].load(Ordering::Relaxed);
            out.cable_peaks[i] = f32::from_bits(self.cable_peaks[i].load(Ordering::Relaxed));
        }
        out
    }
}

/// Apple Silicon L1/L2 cache line size (also provides 2× isolation on 64-byte x86-64 lines).
const CACHE_LINE_BYTES: usize = 128;

/// Zero-sized 128-byte alignment boundary used inside `#[repr(C)]` [`Shared`] to
/// isolate hot thread-owned atomic groups and SPSC producer/consumer cursors.
#[repr(align(128))]
pub(super) struct CacheLineAlign;

/// Reusable cache-line-isolated lock-free SPSC stereo `f32` ring buffer (`[AtomicU32; 2]`)
/// shared by output audio tap, live input capture, and software input monitoring.
#[repr(C, align(128))]
pub(super) struct StereoSpscRing {
    buf: Box<[[AtomicU32; 2]]>,
    mask: usize,
    pub(super) write: AtomicU64,
    pub(super) dropped: AtomicU64,
    pub(super) total_written: AtomicU64,
    _pad_read: CacheLineAlign,
    pub(super) read: AtomicU64,
}

impl StereoSpscRing {
    pub(super) fn new(capacity: usize) -> Self {
        assert!(
            capacity.is_power_of_two(),
            "StereoSpscRing capacity must be a power of two"
        );
        let buf = (0..capacity)
            .map(|_| [AtomicU32::new(0), AtomicU32::new(0)])
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Self {
            buf,
            mask: capacity - 1,
            write: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            total_written: AtomicU64::new(0),
            _pad_read: CacheLineAlign,
            read: AtomicU64::new(0),
        }
    }

    #[inline]
    pub(super) fn capacity(&self) -> usize {
        self.mask + 1
    }

    /// Off-RT / consumer reset: align `read` with `write` and clear dropped/written counters.
    #[inline]
    pub(super) fn reset_consumer(&self) {
        let head = self.write.load(Ordering::Acquire);
        self.read.store(head, Ordering::Release);
        self.dropped.store(0, Ordering::Relaxed);
        self.total_written.store(0, Ordering::Release);
    }

    /// Consumer fast-skip: discard all currently unread frames without racing `write`.
    #[inline]
    pub(super) fn discard_unread(&self) {
        let head = self.write.load(Ordering::Acquire);
        if self.read.load(Ordering::Relaxed) != head {
            self.read.store(head, Ordering::Release);
        }
    }

    /// Producer batch push for a contiguous stereo slice, recording any dropped overflow frames.
    #[inline]
    pub(super) fn push_slice(&self, frames: &[[f32; 2]]) -> usize {
        if frames.is_empty() {
            return 0;
        }
        let mut write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        let free = (self.capacity() as u64).saturating_sub(write.wrapping_sub(read)) as usize;
        let to_write = frames.len().min(free);
        for &[l, r] in &frames[..to_write] {
            let slot = (write as usize) & self.mask;
            self.buf[slot][0].store(l.to_bits(), Ordering::Relaxed);
            self.buf[slot][1].store(r.to_bits(), Ordering::Relaxed);
            write = write.wrapping_add(1);
        }
        if to_write > 0 {
            self.write.store(write, Ordering::Release);
            self.total_written
                .fetch_add(to_write as u64, Ordering::Release);
        }
        if to_write < frames.len() {
            self.dropped
                .fetch_add((frames.len() - to_write) as u64, Ordering::Relaxed);
        }
        to_write
    }

    /// Open a hoisted single-pass block producer session (amortizing cursor atomics across a callback).
    #[inline]
    pub(super) fn writer(&self) -> StereoSpscWriter<'_> {
        StereoSpscWriter {
            ring: self,
            write: self.write.load(Ordering::Relaxed),
            read: self.read.load(Ordering::Acquire),
            cap: self.capacity() as u64,
            written_delta: 0,
            dropped_delta: 0,
        }
    }

    /// Open a hoisted single-pass block consumer session (amortizing cursor atomics across a sub-block).
    #[inline]
    pub(super) fn reader(&self) -> StereoSpscReader<'_> {
        StereoSpscReader {
            ring: self,
            read: self.read.load(Ordering::Relaxed),
            write: self.write.load(Ordering::Acquire),
        }
    }

    /// Consumer drain appending up to `max_frames` into `out` and returning `(drained, dropped_since_last)`.
    pub(super) fn drain_into_vec(
        &self,
        out: &mut Vec<[f32; 2]>,
        max_frames: usize,
    ) -> (usize, u64) {
        let write = self.write.load(Ordering::Acquire);
        let read = self.read.load(Ordering::Relaxed);
        let available = (write.wrapping_sub(read) as usize)
            .min(self.capacity())
            .min(max_frames);
        if available > 0 {
            out.reserve(available);
            for offset in 0..available {
                let slot = (read.wrapping_add(offset as u64) as usize) & self.mask;
                let left = f32::from_bits(self.buf[slot][0].load(Ordering::Relaxed));
                let right = f32::from_bits(self.buf[slot][1].load(Ordering::Relaxed));
                out.push([left, right]);
            }
            self.read
                .store(read.wrapping_add(available as u64), Ordering::Release);
        }
        let dropped = if self.dropped.load(Ordering::Relaxed) != 0 {
            self.dropped.swap(0, Ordering::Relaxed)
        } else {
            0
        };
        (available, dropped)
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn queued_frames(&self) -> u64 {
        self.write
            .load(Ordering::Acquire)
            .wrapping_sub(self.read.load(Ordering::Relaxed))
    }
}

pub(super) struct StereoSpscWriter<'a> {
    ring: &'a StereoSpscRing,
    write: u64,
    read: u64,
    cap: u64,
    written_delta: u64,
    dropped_delta: u64,
}

impl StereoSpscWriter<'_> {
    #[inline]
    pub(super) fn try_push(&mut self, stereo: [f32; 2]) -> bool {
        if self.write.wrapping_sub(self.read) < self.cap {
            let slot = (self.write as usize) & self.ring.mask;
            self.ring.buf[slot][0].store(stereo[0].to_bits(), Ordering::Relaxed);
            self.ring.buf[slot][1].store(stereo[1].to_bits(), Ordering::Relaxed);
            self.write = self.write.wrapping_add(1);
            self.written_delta += 1;
            true
        } else {
            self.dropped_delta += 1;
            false
        }
    }

    #[inline]
    pub(super) fn commit(self) {
        if self.written_delta > 0 {
            self.ring.write.store(self.write, Ordering::Release);
            self.ring
                .total_written
                .fetch_add(self.written_delta, Ordering::Release);
        }
        if self.dropped_delta > 0 {
            self.ring
                .dropped
                .fetch_add(self.dropped_delta, Ordering::Relaxed);
        }
    }
}

pub(super) struct StereoSpscReader<'a> {
    ring: &'a StereoSpscRing,
    read: u64,
    write: u64,
}

impl StereoSpscReader<'_> {
    #[inline]
    pub(super) fn available(&self) -> u64 {
        self.write.wrapping_sub(self.read)
    }

    #[inline]
    pub(super) fn trim_to_depth(&mut self, high_water: u64, target_depth: u64) -> bool {
        if self.available() > high_water {
            self.read = self.write.wrapping_sub(target_depth);
            true
        } else {
            false
        }
    }

    #[inline]
    pub(super) fn pop(&mut self) -> Option<[f32; 2]> {
        if self.available() == 0 {
            return None;
        }
        let slot = (self.read as usize) & self.ring.mask;
        let l = f32::from_bits(self.ring.buf[slot][0].load(Ordering::Relaxed));
        let r = f32::from_bits(self.ring.buf[slot][1].load(Ordering::Relaxed));
        self.read = self.read.wrapping_add(1);
        Some([l, r])
    }

    #[inline]
    pub(super) fn skip_all(&mut self) {
        self.read = self.write;
    }

    #[inline]
    pub(super) fn commit(self) {
        self.ring.read.store(self.read, Ordering::Release);
    }
}

/// Control-thread written flags, mailboxes, stream configuration, and heap-boxed rings.
#[repr(C, align(128))]
pub(super) struct ControlShared {
    pub(super) playing: AtomicBool,
    pub(super) alive: AtomicBool,
    pub(super) failed: AtomicBool,
    pub(super) is_silent: AtomicBool,
    pub(super) clear_clips: AtomicBool,
    pub(super) release_all_requested: AtomicBool,
    pub(super) tap_enabled: AtomicBool,
    pub(super) rack_watch_inst_id: AtomicU64,
    pub(super) rack_watch_zone_id: AtomicU16,
    pub(super) sample_format_is_float: AtomicBool,
    pub(super) channels: AtomicU16,
    pub(super) bit_depth: AtomicU16,
    pub(super) sample_rate: AtomicU32,
    pub(super) input_mode: AtomicU8,
    pub(super) input_monitor_mode: AtomicU8,
    pub(super) capture_phase: AtomicU8,
    pub(super) capture_quantized: AtomicBool,
    pub(super) capture_has_punch_out: AtomicBool,
    pub(super) capture_tail_frames: AtomicU32,
    pub(super) capture_punch_in_step: AtomicU64,
    pub(super) capture_punch_out_step: AtomicU64,
    pub(super) input_generation: AtomicU64,
    pub(super) audition_request_generation: AtomicU64,
    pub(super) event_sequence: AtomicU64,
    pub(super) transport_pending: AtomicUsize,
    pub(super) input_track_count: AtomicUsize,
    pub(super) input_track_ids: [AtomicU64; MAX_INSTRUMENTS],
    pub(super) transport_events: [AtomicU64; TRANSPORT_MAILBOXES],
    pub(super) transport_sequences: [AtomicU64; TRANSPORT_MAILBOXES],
    pub(super) transport_generations: [AtomicU64; TRANSPORT_MAILBOXES],
    /// Packed live event mailboxes encoded/decoded via [`PackedRtEvent`].
    pub(super) events: [AtomicU64; MAILBOXES],
    pub(super) event_track_ids: [AtomicU64; MAILBOXES],
    pub(super) event_bindings: [AtomicU64; MAILBOXES],
    pub(super) event_sequences: [AtomicU64; MAILBOXES],
    pub(super) event_generations: [AtomicU64; MAILBOXES],
    pub(super) track_ids: [AtomicU64; MAX_INSTRUMENTS],
    pub(super) mixer_meters: Box<[SharedChannelMeter]>,
    pub(super) effect_meters: Box<[SharedEffectMeter]>,
    pub(super) rack_activity: Box<SharedRackActivity>,
    pub(super) track_waveform: Box<[[AtomicU32; WAVE_SAMPLES]]>,
    pub(super) note_owners: Box<[[AtomicU64; 128]]>,
    pub(super) note_owned: Box<[[AtomicBool; 128]]>,
    pub(super) waveform: Box<[AtomicU32]>,
    pub(super) input_waveform: Box<[AtomicU32]>,
    pub(super) live_param_ring: Box<[[AtomicU64; 3]]>,
    pub(super) project_slot: AtomicBoxSlot<ProjectPublication>,
    pub(super) audition_slot: AtomicBoxSlot<Option<AuditionRequest>>,
}

/// Output audio-thread written telemetry, transport clock, meters, and overload state.
#[repr(C, align(128))]
pub(super) struct OutputTelemetryShared {
    pub(super) step_position: AtomicU64,
    pub(super) next_step: AtomicU64,
    pub(super) active_bpm_bits: AtomicU64,
    pub(super) audition_generation: AtomicU64,
    pub(super) wave_write: AtomicUsize,
    pub(super) peak: AtomicU32,
    pub(super) peak_left: AtomicU32,
    pub(super) peak_right: AtomicU32,
    pub(super) mixer_meter_generation: AtomicU64,
    pub(super) track_count: AtomicUsize,
    pub(super) scope_generation: AtomicU64,
    pub(super) track_wave_write: AtomicUsize,
    pub(super) event_overflows: AtomicU64,
    pub(super) cpu_load_permille: AtomicU32,
    pub(super) peak_cpu_permille: AtomicU32,
    pub(super) xrun_count: AtomicU64,
    pub(super) overload_tripped: AtomicBool,
    pub(super) error_code: AtomicU8,
    pub(super) buffer_frames: AtomicU32,
    pub(super) pdc_latency_frames: AtomicU32,
    pub(super) capture_start_step: AtomicU64,
    pub(super) capture_end_step: AtomicU64,
}

/// Input audio-thread written status, error code, and live input metering.
#[repr(C, align(128))]
pub(super) struct InputRtShared {
    pub(super) input_status: AtomicU8,
    pub(super) input_error_code: AtomicU8,
    pub(super) input_monitoring_active: AtomicBool,
    pub(super) input_clipped: AtomicBool,
    pub(super) input_clear_clips: AtomicBool,
    pub(super) input_nonzero_seen: AtomicBool,
    pub(super) input_channels: AtomicU16,
    pub(super) input_sample_rate: AtomicU32,
    pub(super) input_buffer_frames: AtomicU32,
    pub(super) input_peak: [AtomicU32; 2],
    pub(super) input_peak_hold: [AtomicU32; 2],
    pub(super) input_wave_write: AtomicUsize,
    pub(super) input_frames_seen: AtomicU64,
}

/// Cache-line-isolated SPSC stereo rings and live-parameter ring cursors.
#[repr(C, align(128))]
pub(super) struct SpscCursors {
    pub(super) tap: StereoSpscRing,
    pub(super) capture: StereoSpscRing,
    pub(super) monitor: StereoSpscRing,
    _pad_live_param_write: CacheLineAlign,
    pub(super) live_param_write: AtomicU64,
    _pad_live_param_read: CacheLineAlign,
    pub(super) live_param_read: AtomicU64,
}

/// Strictly off-RT synchronization state (NEVER touched from audio callback threads).
#[repr(C, align(128))]
pub(super) struct OffRtShared {
    /// Off-RT-only mirror of `(sample_rate, [(device_id, tag)])` currently prepared for
    /// the live `MixerEngine`.
    pub(super) prepared_effects_state: Mutex<(u32, Vec<(u64, EffectKindTag)>)>,
}

/// Partitioned cache-line-isolated shared state between control, output-RT, input-RT,
/// SPSC ring threads, and off-RT management.
#[repr(C)]
pub(super) struct Shared {
    pub(super) ctrl: ControlShared,
    pub(super) out: OutputTelemetryShared,
    pub(super) inp: InputRtShared,
    pub(super) spsc: SpscCursors,
    pub(super) off_rt: OffRtShared,
}

const _: () = {
    assert!(std::mem::align_of::<Shared>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<ControlShared>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<OutputTelemetryShared>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<InputRtShared>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<StereoSpscRing>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<SpscCursors>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<OffRtShared>() >= CACHE_LINE_BYTES);

    // Distinct ownership domains must occupy distinct 128-byte cache lines.
    assert!(
        std::mem::offset_of!(Shared, out) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, ctrl) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(Shared, inp) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, out) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(Shared, inp) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, ctrl) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(Shared, spsc) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, inp) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(Shared, off_rt) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, spsc) / CACHE_LINE_BYTES
    );

    // Producer and consumer cursors of every SPSC ring must occupy distinct cache lines.
    assert!(
        std::mem::offset_of!(StereoSpscRing, write) / CACHE_LINE_BYTES
            != std::mem::offset_of!(StereoSpscRing, read) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(SpscCursors, live_param_write) / CACHE_LINE_BYTES
            != std::mem::offset_of!(SpscCursors, live_param_read) / CACHE_LINE_BYTES
    );
};

impl Shared {
    /// Allocate `Shared` directly on the heap with boxed inner arrays so debug
    /// stack frames stay small.
    pub(super) fn new_arc() -> Arc<Self> {
        let mixer_meters = (0..MAX_CHANNELS)
            .map(|_| SharedChannelMeter::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let effect_meters = (0..MAX_EFFECT_DEVICES)
            .map(|_| SharedEffectMeter::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let rack_activity = Box::new(SharedRackActivity::new());
        let track_waveform = (0..MAX_INSTRUMENTS)
            .map(|_| std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let note_owners = (0..MAX_INSTRUMENTS)
            .map(|_| std::array::from_fn(|_| AtomicU64::new(0)))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let note_owned = (0..MAX_INSTRUMENTS)
            .map(|_| std::array::from_fn(|_| AtomicBool::new(false)))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let waveform = (0..WAVE_SAMPLES)
            .map(|_| AtomicU32::new(0.0_f32.to_bits()))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let input_waveform = (0..WAVE_SAMPLES)
            .map(|_| AtomicU32::new(0.0_f32.to_bits()))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let live_param_ring = (0..LIVE_PARAM_CAPACITY)
            .map(|_| [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)])
            .collect::<Vec<_>>()
            .into_boxed_slice();

        Arc::new(Self {
            ctrl: ControlShared {
                playing: AtomicBool::new(false),
                alive: AtomicBool::new(true),
                failed: AtomicBool::new(false),
                is_silent: AtomicBool::new(false),
                clear_clips: AtomicBool::new(false),
                release_all_requested: AtomicBool::new(false),
                tap_enabled: AtomicBool::new(false),
                rack_watch_inst_id: AtomicU64::new(0),
                rack_watch_zone_id: AtomicU16::new(0),
                sample_format_is_float: AtomicBool::new(false),
                channels: AtomicU16::new(0),
                bit_depth: AtomicU16::new(0),
                sample_rate: AtomicU32::new(SILENT_RATE),
                input_mode: AtomicU8::new(AudioInputMode::Stereo.to_u8()),
                input_monitor_mode: AtomicU8::new(InputMonitorMode::Off.to_u8()),
                capture_phase: AtomicU8::new(CapturePhase::Idle as u8),
                capture_quantized: AtomicBool::new(true),
                capture_has_punch_out: AtomicBool::new(false),
                capture_tail_frames: AtomicU32::new(0),
                capture_punch_in_step: AtomicU64::new(0),
                capture_punch_out_step: AtomicU64::new(0),
                input_generation: AtomicU64::new(0),
                audition_request_generation: AtomicU64::new(0),
                event_sequence: AtomicU64::new(0),
                transport_pending: AtomicUsize::new(0),
                input_track_count: AtomicUsize::new(0),
                input_track_ids: std::array::from_fn(|_| AtomicU64::new(0)),
                transport_events: std::array::from_fn(|_| AtomicU64::new(0)),
                transport_sequences: std::array::from_fn(|_| AtomicU64::new(0)),
                transport_generations: std::array::from_fn(|_| AtomicU64::new(0)),
                events: std::array::from_fn(|_| AtomicU64::new(0)),
                event_track_ids: std::array::from_fn(|_| AtomicU64::new(0)),
                event_bindings: std::array::from_fn(|_| AtomicU64::new(0)),
                event_sequences: std::array::from_fn(|_| AtomicU64::new(0)),
                event_generations: std::array::from_fn(|_| AtomicU64::new(0)),
                track_ids: std::array::from_fn(|_| AtomicU64::new(0)),
                mixer_meters,
                effect_meters,
                rack_activity,
                track_waveform,
                note_owners,
                note_owned,
                waveform,
                input_waveform,
                live_param_ring,
                project_slot: AtomicBoxSlot::new(),
                audition_slot: AtomicBoxSlot::new(),
            },
            out: OutputTelemetryShared {
                step_position: AtomicU64::new(0),
                next_step: AtomicU64::new(0),
                active_bpm_bits: AtomicU64::new(DEFAULT_BPM.to_bits()),
                audition_generation: AtomicU64::new(0),
                wave_write: AtomicUsize::new(0),
                peak: AtomicU32::new(0.0_f32.to_bits()),
                peak_left: AtomicU32::new(0.0_f32.to_bits()),
                peak_right: AtomicU32::new(0.0_f32.to_bits()),
                mixer_meter_generation: AtomicU64::new(0),
                track_count: AtomicUsize::new(0),
                scope_generation: AtomicU64::new(0),
                track_wave_write: AtomicUsize::new(0),
                event_overflows: AtomicU64::new(0),
                cpu_load_permille: AtomicU32::new(0),
                peak_cpu_permille: AtomicU32::new(0),
                xrun_count: AtomicU64::new(0),
                overload_tripped: AtomicBool::new(false),
                error_code: AtomicU8::new(AudioErrorCode::None as u8),
                buffer_frames: AtomicU32::new(0),
                pdc_latency_frames: AtomicU32::new(0),
                capture_start_step: AtomicU64::new(0),
                capture_end_step: AtomicU64::new(0),
            },
            inp: InputRtShared {
                input_status: AtomicU8::new(AudioInputStatus::Inactive as u8),
                input_error_code: AtomicU8::new(AudioInputErrorCode::None as u8),
                input_monitoring_active: AtomicBool::new(false),
                input_clipped: AtomicBool::new(false),
                input_clear_clips: AtomicBool::new(false),
                input_nonzero_seen: AtomicBool::new(false),
                input_channels: AtomicU16::new(0),
                input_sample_rate: AtomicU32::new(0),
                input_buffer_frames: AtomicU32::new(0),
                input_peak: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
                input_peak_hold: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
                input_wave_write: AtomicUsize::new(0),
                input_frames_seen: AtomicU64::new(0),
            },
            spsc: SpscCursors {
                tap: StereoSpscRing::new(AUDIO_TAP_CAPACITY),
                capture: StereoSpscRing::new(AUDIO_CAPTURE_CAPACITY),
                monitor: StereoSpscRing::new(AUDIO_MONITOR_CAPACITY),
                _pad_live_param_write: CacheLineAlign,
                live_param_write: AtomicU64::new(0),
                _pad_live_param_read: CacheLineAlign,
                live_param_read: AtomicU64::new(0),
            },
            off_rt: OffRtShared {
                prepared_effects_state: Mutex::new((0, Vec::new())),
            },
        })
    }

    /// Lock-free Tier-0 parameter push from control thread to audio thread (zero heap allocations).
    pub(super) fn push_live_param(&self, patch: LiveParamPatch) -> bool {
        if !self.ctrl.alive.load(Ordering::Acquire) {
            return false;
        }
        let write = self.spsc.live_param_write.load(Ordering::Relaxed);
        let read = self.spsc.live_param_read.load(Ordering::Acquire);
        if write.wrapping_sub(read) >= LIVE_PARAM_CAPACITY as u64 {
            return false;
        }
        let slot = (write as usize) & LIVE_PARAM_MASK;
        let words = pack_live_param(patch);
        self.ctrl.live_param_ring[slot][0].store(words[0], Ordering::Relaxed);
        self.ctrl.live_param_ring[slot][1].store(words[1], Ordering::Relaxed);
        self.ctrl.live_param_ring[slot][2].store(words[2], Ordering::Relaxed);
        self.spsc
            .live_param_write
            .store(write.wrapping_add(1), Ordering::Release);
        true
    }

    /// Strictly RT-safe SPSC drain of one queued Tier-0 parameter patch.
    #[inline]
    pub(super) fn pop_live_param(&self) -> Option<LiveParamPatch> {
        let read = self.spsc.live_param_read.load(Ordering::Relaxed);
        let write = self.spsc.live_param_write.load(Ordering::Acquire);
        if read == write {
            return None;
        }
        let slot = (read as usize) & LIVE_PARAM_MASK;
        let words = [
            self.ctrl.live_param_ring[slot][0].load(Ordering::Relaxed),
            self.ctrl.live_param_ring[slot][1].load(Ordering::Relaxed),
            self.ctrl.live_param_ring[slot][2].load(Ordering::Relaxed),
        ];
        self.spsc
            .live_param_read
            .store(read.wrapping_add(1), Ordering::Release);
        unpack_live_param(words)
    }

    /// Allocate the next monotonic audition generation token on the control thread.
    #[inline]
    pub(super) fn next_audition_generation(&self) -> u64 {
        self.ctrl
            .audition_request_generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }

    /// Lock-free read of the input callback's atomic error code message, if any.
    #[inline]
    pub(super) fn input_rt_error_message(&self) -> Option<String> {
        AudioInputErrorCode::from_u8(self.inp.input_error_code.load(Ordering::Acquire))
            .message()
            .map(str::to_owned)
    }

    /// Lock-free atomic snapshot of live hardware audio input metering, monitoring,
    /// and capture gate state.
    pub(super) fn read_input_telemetry(&self) -> AudioInputTelemetry {
        let status = AudioInputStatus::from_u8(self.inp.input_status.load(Ordering::Acquire));
        let sample_rate = self.inp.input_sample_rate.load(Ordering::Relaxed);
        let silence_threshold_frames = (f64::from(sample_rate) * INPUT_DIGITAL_SILENCE_SEC)
            .round()
            .max(1.0) as u64;
        AudioInputTelemetry {
            status,
            sample_rate,
            channels: self.inp.input_channels.load(Ordering::Relaxed),
            buffer_frames: self.inp.input_buffer_frames.load(Ordering::Relaxed),
            peak: [
                f32::from_bits(self.inp.input_peak[0].load(Ordering::Relaxed)),
                f32::from_bits(self.inp.input_peak[1].load(Ordering::Relaxed)),
            ],
            peak_hold: [
                f32::from_bits(self.inp.input_peak_hold[0].load(Ordering::Relaxed)),
                f32::from_bits(self.inp.input_peak_hold[1].load(Ordering::Relaxed)),
            ],
            clipped: self.inp.input_clipped.load(Ordering::Relaxed),
            digital_silence: status == AudioInputStatus::Running
                && sample_rate > 0
                && self.inp.input_frames_seen.load(Ordering::Relaxed) >= silence_threshold_frames
                && !self.inp.input_nonzero_seen.load(Ordering::Relaxed),
            mode: AudioInputMode::from_u8(self.ctrl.input_mode.load(Ordering::Relaxed)),
            monitor_mode: InputMonitorMode::from_u8(
                self.ctrl.input_monitor_mode.load(Ordering::Relaxed),
            ),
            monitoring: self.inp.input_monitoring_active.load(Ordering::Acquire),
            capture_phase: CapturePhase::from_u8(self.ctrl.capture_phase.load(Ordering::Acquire)),
            capture_start_step: self.out.capture_start_step.load(Ordering::Acquire),
            capture_end_step: self.out.capture_end_step.load(Ordering::Acquire),
            captured_frames: self.spsc.capture.total_written.load(Ordering::Acquire),
            dropped_frames: self.spsc.capture.dropped.load(Ordering::Relaxed),
        }
    }

    /// Off-RT only: clear live audio input metering & status when closing the input stream.
    pub(super) fn reset_input_stream_state(&self) {
        self.inp
            .input_status
            .store(AudioInputStatus::Inactive as u8, Ordering::Release);
        self.inp
            .input_error_code
            .store(AudioInputErrorCode::None as u8, Ordering::Release);
        self.inp.input_sample_rate.store(0, Ordering::Relaxed);
        self.inp.input_channels.store(0, Ordering::Relaxed);
        self.inp.input_buffer_frames.store(0, Ordering::Relaxed);
        self.inp
            .input_monitoring_active
            .store(false, Ordering::Release);
        for slot in &self.inp.input_peak {
            slot.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        for slot in &self.inp.input_peak_hold {
            slot.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        self.inp.input_clipped.store(false, Ordering::Relaxed);
        self.inp.input_clear_clips.store(false, Ordering::Relaxed);
        self.inp.input_frames_seen.store(0, Ordering::Relaxed);
        self.inp.input_nonzero_seen.store(false, Ordering::Relaxed);
        self.inp.input_wave_write.store(0, Ordering::Release);
        for slot in self.ctrl.input_waveform.iter() {
            slot.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
    }

    /// Copy a `WAVE_SAMPLES` oscilloscope ring in chronological order (oldest -> newest)
    /// into `dst` starting from write cursor `write_pos % len`.
    pub(super) fn read_wave_ring(ring: &[AtomicU32], write_pos: usize, dst: &mut [f32]) {
        let len = ring.len().min(dst.len());
        if len == 0 {
            return;
        }
        let end = write_pos % len;
        for (i, sample) in dst.iter_mut().take(len).enumerate() {
            *sample = f32::from_bits(ring[(end + i) % len].load(Ordering::Relaxed));
        }
    }

    /// Lock-free snapshot of the live hardware input oscilloscope ring (`WAVE_SAMPLES` frames),
    /// returning an empty `Vec` when no hardware input stream is running.
    pub(super) fn read_input_waveform(&self, input_status: AudioInputStatus) -> Vec<f32> {
        if input_status != AudioInputStatus::Running {
            return Vec::new();
        }
        let mut out = vec![0.0_f32; WAVE_SAMPLES];
        let end = self.inp.input_wave_write.load(Ordering::Acquire);
        Self::read_wave_ring(&self.ctrl.input_waveform, end, &mut out);
        out
    }

    /// Recompute `input_monitoring_active` from current monitor policy, stream status, and capture phase.
    #[inline]
    pub(super) fn refresh_monitoring_active(&self) -> bool {
        let status = AudioInputStatus::from_u8(self.inp.input_status.load(Ordering::Acquire));
        let active = if status != AudioInputStatus::Running {
            false
        } else {
            let mode =
                InputMonitorMode::from_u8(self.ctrl.input_monitor_mode.load(Ordering::Acquire));
            match mode {
                InputMonitorMode::Off => false,
                InputMonitorMode::On => true,
                InputMonitorMode::Auto => {
                    let phase =
                        CapturePhase::from_u8(self.ctrl.capture_phase.load(Ordering::Acquire));
                    matches!(
                        phase,
                        CapturePhase::Armed | CapturePhase::Recording | CapturePhase::Finishing
                    )
                }
            }
        };
        self.inp
            .input_monitoring_active
            .store(active, Ordering::Release);
        active
    }

    /// Lock-free atomic snapshot of live stream health & callback budget telemetry.
    pub(super) fn read_health(&self) -> AudioHealth {
        let failed = self.ctrl.failed.load(Ordering::Acquire);
        let overloaded = self.out.overload_tripped.load(Ordering::Acquire);
        let is_silent = self.ctrl.is_silent.load(Ordering::Acquire);
        let status = if failed {
            AudioStreamStatus::Failed
        } else if overloaded {
            AudioStreamStatus::Overloaded
        } else if is_silent {
            AudioStreamStatus::Silent
        } else {
            AudioStreamStatus::Running
        };
        let error_code = AudioErrorCode::from_u8(self.out.error_code.load(Ordering::Acquire));
        AudioHealth {
            status,
            cpu_load: self.out.cpu_load_permille.load(Ordering::Relaxed) as f32 / 1000.0,
            peak_cpu_load: self.out.peak_cpu_permille.load(Ordering::Relaxed) as f32 / 1000.0,
            xrun_count: self.out.xrun_count.load(Ordering::Relaxed),
            buffer_frames: self.out.buffer_frames.load(Ordering::Relaxed),
            pdc_latency_frames: self.out.pdc_latency_frames.load(Ordering::Relaxed),
            channels: self.ctrl.channels.load(Ordering::Relaxed),
            bit_depth: self.ctrl.bit_depth.load(Ordering::Relaxed),
            sample_format_is_float: self.ctrl.sample_format_is_float.load(Ordering::Relaxed),
            overloaded,
            failed,
            error_code,
        }
    }

    /// Strictly RT-safe: clear a latched overload circuit breaker and its matching error code.
    #[inline]
    pub(super) fn clear_overload_latch(&self) {
        if self.out.overload_tripped.swap(false, Ordering::AcqRel) {
            let _ = self.out.error_code.compare_exchange(
                AudioErrorCode::OverloadCircuitBreaker as u8,
                AudioErrorCode::None as u8,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
    }

    /// Off-RT only: drain pending mailboxes and publication slots while no callback is active,
    /// preserving the resolved transport step across stream rebuilds and failed retries.
    #[cfg(any(feature = "audio", test))]
    pub(super) fn reset_for_reconfigure(&self, start_step: u64) {
        for slot in &self.ctrl.events {
            slot.store(0, Ordering::Release);
        }
        for slot in &self.ctrl.transport_events {
            slot.store(0, Ordering::Release);
        }
        self.ctrl.transport_pending.store(0, Ordering::Release);
        self.ctrl
            .release_all_requested
            .store(false, Ordering::Release);
        self.ctrl.clear_clips.store(false, Ordering::Release);
        for track in self.ctrl.note_owned.iter() {
            for owned in track {
                owned.store(false, Ordering::Release);
            }
        }
        self.spsc.live_param_write.store(0, Ordering::Release);
        self.spsc.live_param_read.store(0, Ordering::Release);
        self.ctrl.project_slot.clear();
        self.ctrl.audition_slot.clear();
        {
            let mut guard = self
                .off_rt
                .prepared_effects_state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.0 = 0;
            guard.1.clear();
        }
        self.out.cpu_load_permille.store(0, Ordering::Relaxed);
        self.out.peak_cpu_permille.store(0, Ordering::Relaxed);
        self.out.xrun_count.store(0, Ordering::Relaxed);
        self.out.pdc_latency_frames.store(0, Ordering::Relaxed);
        self.out.peak.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.out
            .peak_left
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.out
            .peak_right
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.ctrl.rack_activity.clear();
        self.out.wave_write.store(0, Ordering::Release);
        self.out.track_wave_write.store(0, Ordering::Release);
        for sample in self.ctrl.waveform.iter() {
            sample.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        for track in self.ctrl.track_waveform.iter() {
            for sample in track {
                sample.store(0.0_f32.to_bits(), Ordering::Relaxed);
            }
        }
        self.out
            .step_position
            .store(pack_step_position(start_step, 0.0), Ordering::Release);
        self.out.next_step.store(start_step, Ordering::Release);
        self.out.overload_tripped.store(false, Ordering::Release);
        self.ctrl.failed.store(false, Ordering::Release);
        self.out
            .error_code
            .store(AudioErrorCode::None as u8, Ordering::Release);
        self.ctrl.playing.store(false, Ordering::Release);
        self.ctrl.alive.store(true, Ordering::Release);
    }

    /// Off-RT helper: record the initial `(sample_rate, effect_specs)` installed by `Engine::new`.
    pub(super) fn sync_prepared_effects(&self, project: &ScoreWindow, sample_rate: u32) {
        let mut guard = self
            .off_rt
            .prepared_effects_state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.0 = sample_rate;
        guard.1 = score_effect_specs(project);
    }

    /// Off-RT helper: allocate [`PreparedEffect`] instances for every insert device in `project`
    /// that is newly added, kind-swapped, or replaced across a project/sample-rate boundary.
    pub(super) fn prepare_effects(
        &self,
        project: &ScoreWindow,
        boundary: bool,
    ) -> Vec<PreparedEffect> {
        let sr = self
            .ctrl
            .sample_rate
            .load(Ordering::Acquire)
            .clamp(MIN_AUDIO_SAMPLE_RATE, MAX_AUDIO_SAMPLE_RATE);
        let wanted = score_effect_specs(project);
        let mut guard = self
            .off_rt
            .prepared_effects_state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let force_all = boundary || guard.0 != sr;
        let prepared: Vec<PreparedEffect> = wanted
            .iter()
            .filter(|&&(id, tag)| force_all || !guard.1.contains(&(id, tag)))
            .map(|&(id, tag)| PreparedEffect::new(id, tag, sr))
            .collect();
        guard.0 = sr;
        guard.1 = wanted;
        prepared
    }

    pub(super) fn reclaim_all(&self) {
        self.ctrl.project_slot.reclaim();
        self.ctrl.audition_slot.reclaim();
    }

    pub(super) fn publish_input_tracks(&self, project: &ScoreWindow) {
        // The control thread publishes desired identities before its score. Live
        // events can then target an existing instrument across a queued reordering.
        for (index, slot) in self.ctrl.input_track_ids.iter().enumerate() {
            slot.store(
                project.instruments.get(index).map_or(0, |t| t.id),
                Ordering::Relaxed,
            );
        }
        self.ctrl
            .input_track_count
            .store(project.instruments.len(), Ordering::Release);
    }

    pub(super) fn input_track_id(&self, track: usize) -> Option<u64> {
        (track
            < self
                .ctrl
                .input_track_count
                .load(Ordering::Acquire)
                .min(MAX_INSTRUMENTS))
        .then(|| self.ctrl.input_track_ids[track].load(Ordering::Relaxed))
    }

    pub(super) fn push_event_for_id(&self, event: PackedRtEvent, track_id: u64) -> bool {
        self.push_bound_event(event, track_id, None)
    }

    pub(super) fn push_bound_event(
        &self,
        event: PackedRtEvent,
        track_id: u64,
        binding: Option<u64>,
    ) -> bool {
        let packed = event.encode()
            | if binding.is_some() {
                EVENT_HAS_BINDING
            } else {
                0
            };
        if !self.ctrl.alive.load(Ordering::Acquire) {
            return false;
        }
        for (index, slot) in self.ctrl.events.iter().enumerate() {
            if slot
                .compare_exchange(0, EVENT_RESERVED, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                self.ctrl.event_track_ids[index].store(track_id, Ordering::Relaxed);
                self.ctrl.event_bindings[index].store(binding.unwrap_or(0), Ordering::Relaxed);
                self.ctrl.event_generations[index].store(
                    self.ctrl.input_generation.load(Ordering::Acquire),
                    Ordering::Relaxed,
                );
                let sequence = self
                    .ctrl
                    .event_sequence
                    .fetch_add(1, Ordering::AcqRel)
                    .wrapping_add(1);
                self.ctrl.event_sequences[index].store(sequence, Ordering::Relaxed);
                slot.store(packed, Ordering::Release);
                return true;
            }
        }
        self.out.event_overflows.fetch_add(1, Ordering::Relaxed);
        false
    }

    pub(super) fn request_release_all(&self) {
        self.ctrl
            .release_all_requested
            .store(true, Ordering::Release);
        for track in self.ctrl.note_owned.iter() {
            for owned in track {
                owned.store(false, Ordering::Release);
            }
        }
    }

    pub(super) fn push_transport(&self, intent: TransportIntent) -> bool {
        if !self.ctrl.alive.load(Ordering::Acquire) || self.ctrl.failed.load(Ordering::Acquire) {
            return false;
        }
        for (index, slot) in self.ctrl.transport_events.iter().enumerate() {
            if slot
                .compare_exchange(0, EVENT_RESERVED, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                let sequence = self
                    .ctrl
                    .event_sequence
                    .fetch_add(1, Ordering::AcqRel)
                    .wrapping_add(1);
                self.ctrl.transport_sequences[index].store(sequence, Ordering::Relaxed);
                self.ctrl.transport_generations[index].store(
                    self.ctrl.input_generation.load(Ordering::Acquire),
                    Ordering::Relaxed,
                );
                self.ctrl.transport_pending.fetch_add(1, Ordering::AcqRel);
                slot.store(PackedRtEvent::Transport(intent).encode(), Ordering::Release);
                return true;
            }
        }
        false
    }
}
