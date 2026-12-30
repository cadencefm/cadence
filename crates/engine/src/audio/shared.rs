//! Lock-free shared audio state, command mailboxes, and atomic score publication.
use super::*;
use crate::mix_engine::{score_effect_specs, ActiveEffect, PreparedEffect};
use cadence_core::mixer::{EffectKindTag, MAX_EFFECT_DEVICES, MAX_RACK_MODULATORS};
use cadence_core::rack::{
    CompiledZoneGraph, RackPatch, RackZone, MAX_CABLES_PER_ZONE, MAX_MODULES_PER_ZONE,
};
use cadence_core::runtime::{
    AudioErrorCode, AudioHealth, AudioInputMode, AudioInputStatus, AudioInputTelemetry,
    AudioStreamStatus, CapturePhase, EffectMeter, InputMonitorMode, RackActivityTelemetry,
    RackModOutput, MAX_AUDIO_SAMPLE_RATE, MIN_AUDIO_SAMPLE_RATE,
};
use std::ptr;
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicPtr, AtomicU16, AtomicU32, AtomicU64, AtomicU8, AtomicUsize,
    Ordering,
};
use std::sync::{Arc, Mutex};

pub(super) const VOICES: usize = 256;
pub(super) const WAVE_SAMPLES: usize = 256;
/// Target oscilloscope downsampling cadence (`1_500 Hz`:
/// `32` frames @ 44.1/48 kHz, `64` @ 96 kHz, `128` @ 192 kHz).
pub(super) const WAVE_DOWNSAMPLE_TARGET_HZ: f64 = 1_500.0;
pub(super) const MAILBOXES: usize = 64;
pub(super) const TRANSPORT_MAILBOXES: usize = 16;
pub(super) const SILENT_RATE: u32 = 48_000;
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
/// Power-of-two stereo audio tap ring capacity (`262_144` frames ≈ 5.46 s @ 48 kHz, ~2 MiB heap-boxed).
pub const AUDIO_TAP_CAPACITY: usize = 1 << 18;
pub(super) const AUDIO_TAP_MASK: usize = AUDIO_TAP_CAPACITY - 1;
/// Power-of-two stereo live audio input capture ring capacity (`262_144` frames ≈ 5.46 s @ 48 kHz).
pub const AUDIO_CAPTURE_CAPACITY: usize = 1 << 18;
pub(super) const AUDIO_CAPTURE_MASK: usize = AUDIO_CAPTURE_CAPACITY - 1;
/// Power-of-two stereo software input monitor ring capacity (`32_768` frames ≈ 170 ms @ 192 kHz,
/// `85 ms @ 384 kHz`, 256 KiB heap-boxed).
pub(super) const AUDIO_MONITOR_CAPACITY: usize = 1 << 15;
pub(super) const AUDIO_MONITOR_MASK: usize = AUDIO_MONITOR_CAPACITY - 1;

pub(super) fn pack_step_position(step: u64, frac: f64) -> u64 {
    let frac_u16 = (frac.clamp(0.0, 0.99998) * 65_536.0) as u64;
    (step & STEP_POS_MASK) | (frac_u16 << 48)
}

pub(super) fn unpack_step_position(bits: u64) -> (u64, f32) {
    (bits & STEP_POS_MASK, (bits >> 48) as f32 / 65_536.0)
}

pub(super) fn pack_transport_intent(intent: TransportIntent) -> u64 {
    match intent {
        TransportIntent::Play { playing } => 1 | (u64::from(playing) << 2),
        TransportIntent::Seek { step } => 2 | ((step & TRANSPORT_STEP_MASK) << 2),
        TransportIntent::Reset { step } => 3 | ((step & TRANSPORT_STEP_MASK) << 2),
        TransportIntent::FadeSources { or_rings } => u64::from(or_rings) << 2,
    }
}

pub(super) fn unpack_transport_intent(bits: u64) -> TransportIntent {
    match bits & 0b11 {
        1 => TransportIntent::Play {
            playing: bits & 4 != 0,
        },
        2 => TransportIntent::Seek {
            step: (bits >> 2) & TRANSPORT_STEP_MASK,
        },
        3 => TransportIntent::Reset {
            step: (bits >> 2) & TRANSPORT_STEP_MASK,
        },
        _ => TransportIntent::FadeSources {
            or_rings: bits & 4 != 0,
        },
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
        samples: SampleBank,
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
    pub(super) audition_generation: u32,
}

/// The rack ID and optional lane travel in their own atomics. Keep the
/// incoming f32 intact so a note on a velocity boundary cannot change layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyAction {
    Cue(RackAudition),
    Press,
    Release,
    Hit,
}

const _: () = assert!(KeyAction::ZONE_SHIFT + u16::BITS <= EVENT_HAS_BINDING.trailing_zeros());

impl KeyAction {
    const KEY_SHIFT: u32 = 3;
    const VELOCITY_SHIFT: u32 = Self::KEY_SHIFT + 7;
    const ZONE_SHIFT: u32 = Self::VELOCITY_SHIFT + u32::BITS;

    fn pack(self, midi: u8, velocity: f32) -> u64 {
        let tag = match self {
            Self::Cue(RackAudition::Note) => 1,
            Self::Cue(RackAudition::Zone(id)) => 1 | (u64::from(id.get()) << Self::ZONE_SHIFT),
            Self::Press => 2,
            Self::Release => 3,
            Self::Hit => 7,
        };
        tag | (u64::from(midi) << Self::KEY_SHIFT)
            | (u64::from(velocity.to_bits()) << Self::VELOCITY_SHIFT)
    }

    pub(super) fn unpack(word: u64) -> Option<(Self, u8, f32)> {
        let tag = word & 0b111;
        let action = match tag {
            1 => Self::Cue(
                std::num::NonZeroU16::new((word >> Self::ZONE_SHIFT) as u16)
                    .map_or(RackAudition::Note, RackAudition::Zone),
            ),
            2 => Self::Press,
            3 => Self::Release,
            7 => Self::Hit,
            _ => return None,
        };
        let midi = ((word >> Self::KEY_SHIFT) & 0x7f) as u8;
        let velocity = f32::from_bits((word >> Self::VELOCITY_SHIFT) as u32);
        Some((action, midi, velocity))
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct LiveEvent {
    pub(super) packed: u64,
    pub(super) track_id: u64,
    pub(super) sequence: u64,
    pub(super) project_generation: u64,
    pub(super) source_lane: Option<u64>,
    pub(super) audition_generation: u32,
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
}

impl ProjectPublication {
    /// Merge an unadopted previous publication into `self` off the RT thread,
    /// carrying forward any sample bank and still-needed prepared effects.
    pub(super) fn merge_from_previous(&mut self, previous: &mut Self) {
        if self.samples.is_none() && self.generation == previous.generation {
            self.samples = previous.samples.take();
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

/// Keep the source identity and its signed f32 signal in one atomic word. A zero ID clears the slot.
#[derive(Default)]
struct SharedRackModOutput(AtomicU64);

impl SharedRackModOutput {
    fn write(&self, sample: Option<RackModOutput>) {
        let bits = sample.map_or(0, |s| {
            (u64::from(s.id()) << 32) | u64::from(s.signal().to_bits())
        });
        self.0.store(bits, Ordering::Relaxed);
    }

    fn read(&self) -> Option<RackModOutput> {
        let bits = self.0.load(Ordering::Relaxed);
        RackModOutput::new((bits >> 32) as u16, f32::from_bits(bits as u32))
    }
}

pub(super) struct SharedRackMeter {
    modulators: [SharedRackModOutput; MAX_RACK_MODULATORS],
    pub(super) kind: AtomicU32,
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
impl SharedRackMeter {
    pub(super) fn new() -> Self {
        Self {
            kind: AtomicU32::new(0),
            id: AtomicU64::new(0),
            modulators: std::array::from_fn(|_| SharedRackModOutput::default()),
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
    pub(super) fn write(&self, meter: RackMeter) {
        let (kind, id) = match meter.rack {
            RackRef::Rack(id) => (2, id),
            RackRef::Master => (3, 0),
        };
        self.id.store(id, Ordering::Relaxed);
        for (slot, sample) in self.modulators.iter().zip(meter.modulators) {
            slot.write(sample);
        }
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
    pub(super) fn read(&self) -> Option<RackMeter> {
        let id = self.id.load(Ordering::Relaxed);
        let rack = match self.kind.load(Ordering::Relaxed) {
            2 => RackRef::Rack(id),
            3 => RackRef::Master,
            _ => return None,
        };
        Some(RackMeter {
            rack,
            modulators: std::array::from_fn(|index| self.modulators[index].read()),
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
    pub(super) rack_id: AtomicU64,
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
            rack_id: AtomicU64::new(0),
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
            if self.rack_id.load(Ordering::Relaxed) != 0 {
                self.clear();
            }
            return;
        }
        let mc = usize::from(telemetry.module_count).min(MAX_MODULES_PER_ZONE);
        let cc = usize::from(telemetry.cable_count).min(MAX_CABLES_PER_ZONE);
        self.rack_id.store(telemetry.rack_id, Ordering::Relaxed);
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
        self.rack_id.store(0, Ordering::Relaxed);
        self.zone_id.store(0, Ordering::Relaxed);
        self.module_count.store(0, Ordering::Relaxed);
        self.cable_count.store(0, Ordering::Relaxed);
    }

    pub(super) fn read(&self) -> RackActivityTelemetry {
        let rack_id = self.rack_id.load(Ordering::Relaxed);
        if rack_id == 0 {
            return RackActivityTelemetry::default();
        }
        let zone_id = self.zone_id.load(Ordering::Relaxed);
        let mc = usize::from(self.module_count.load(Ordering::Relaxed)).min(MAX_MODULES_PER_ZONE);
        let cc = usize::from(self.cable_count.load(Ordering::Relaxed)).min(MAX_CABLES_PER_ZONE);
        let mut out = RackActivityTelemetry::for_zone(rack_id, zone_id);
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

/// Cache-line-aligned SPSC producer cursor & counters.
#[repr(C, align(128))]
pub(super) struct SpscWriteLine {
    pub(super) write: AtomicU64,
    pub(super) dropped: AtomicU64,
    pub(super) frames_written: AtomicU64,
}

impl SpscWriteLine {
    const fn new() -> Self {
        Self {
            write: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            frames_written: AtomicU64::new(0),
        }
    }
}

/// Cache-line-aligned SPSC consumer cursor isolated from [`SpscWriteLine`].
#[repr(C, align(128))]
pub(super) struct SpscReadLine {
    pub(super) read: AtomicU64,
}

impl SpscReadLine {
    const fn new() -> Self {
        Self {
            read: AtomicU64::new(0),
        }
    }
}

/// Reusable cache-line-isolated SPSC cursor pair shared across `audio_tap`, `capture_ring`,
/// and `monitor_ring`.
#[repr(C)]
pub(super) struct SharedSpscCursors {
    pub(super) tx: SpscWriteLine,
    pub(super) rx: SpscReadLine,
}

impl SharedSpscCursors {
    const fn new() -> Self {
        Self {
            tx: SpscWriteLine::new(),
            rx: SpscReadLine::new(),
        }
    }

    /// Snap consumer `read` to current producer `write` and reset `dropped` / `frames_written`.
    #[inline]
    pub(super) fn reset_consumer_to_head(&self) {
        let head = self.tx.write.load(Ordering::Acquire);
        self.rx.read.store(head, Ordering::Release);
        self.tx.dropped.store(0, Ordering::Relaxed);
        self.tx.frames_written.store(0, Ordering::Release);
    }

    /// Swap and clear accumulated `dropped` frame count since the previous drain.
    #[inline]
    pub(super) fn take_dropped(&self) -> u64 {
        if self.tx.dropped.load(Ordering::Relaxed) != 0 {
            self.tx.dropped.swap(0, Ordering::Relaxed)
        } else {
            0
        }
    }
}

/// Control-thread written flags, mailboxes, shared heap buffers, and off-RT diagnostic mutexes.
#[repr(C, align(128))]
pub(super) struct SharedControlPlane {
    pub(super) playing: AtomicBool,
    pub(super) alive: AtomicBool,
    pub(super) failed: AtomicBool,
    pub(super) is_silent: AtomicBool,
    pub(super) clear_all_meters: AtomicBool,
    pub(super) release_all_requested: AtomicBool,
    pub(super) tap_enabled: AtomicBool,
    pub(super) rack_watch_id: AtomicU64,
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
    pub(super) capture_latency_trim_ms: AtomicU32,
    pub(super) capture_opened_frame: AtomicU64,
    pub(super) capture_punch_in_step: AtomicU64,
    pub(super) capture_punch_out_step: AtomicU64,
    pub(super) input_generation: AtomicU64,
    pub(super) event_sequence: AtomicU64,
    pub(super) transport_pending: AtomicUsize,
    pub(super) audition_generation: AtomicU32,
    pub(super) audition_pending: AtomicU32,
    pub(super) audition_pending_seq: AtomicU64,
    pub(super) input_track_count: AtomicUsize,
    pub(super) input_track_ids: [AtomicU64; MAX_VOICE_RACKS],
    pub(super) transport_events: [AtomicU64; TRANSPORT_MAILBOXES],
    pub(super) transport_sequences: [AtomicU64; TRANSPORT_MAILBOXES],
    pub(super) transport_generations: [AtomicU64; TRANSPORT_MAILBOXES],
    /// Packed live event mailboxes:
    /// tag 1 = Voice Rack audition (`VoiceOrigin::Audition`, attack-aware gate, post-mute cue)
    /// tag 2 = live Jam Key NoteOn (sustains until NoteOff)
    /// tag 3 = live Jam Key NoteOff
    /// tag 4 = clear single Rack meter
    /// tag 7 = live non-sustained NoteOn (`VoiceOrigin::Live`, polyphonic, no audition mutation)
    pub(super) events: [AtomicU64; MAILBOXES],
    pub(super) event_track_ids: [AtomicU64; MAILBOXES],
    pub(super) event_bindings: [AtomicU64; MAILBOXES],
    pub(super) event_sequences: [AtomicU64; MAILBOXES],
    pub(super) event_generations: [AtomicU64; MAILBOXES],
    pub(super) event_audition_generations: [AtomicU32; MAILBOXES],
    pub(super) track_ids: [AtomicU64; cadence_core::mixer::MAX_RACKS],
    pub(super) mixer_meters: Box<[SharedRackMeter]>,
    pub(super) effect_meters: Box<[SharedEffectMeter]>,
    pub(super) rack_activity: Box<SharedRackActivity>,
    pub(super) track_waveform: Box<[[AtomicU32; WAVE_SAMPLES]]>,
    pub(super) note_owners: Box<[[AtomicU64; 128]]>,
    pub(super) note_owned: Box<[[AtomicBool; 128]]>,
    pub(super) waveform: Box<[AtomicU32]>,
    pub(super) input_waveform: Box<[AtomicU32]>,
    pub(super) audio_tap: Box<[[AtomicU32; 2]]>,
    pub(super) capture_ring: Box<[[AtomicU32; 2]]>,
    pub(super) monitor_ring: Box<[[AtomicU32; 2]]>,
    pub(super) project_slot: AtomicBoxSlot<ProjectPublication>,
    pub(super) audition_slot: AtomicBoxSlot<Option<AuditionRequest>>,
    /// Off-RT-only diagnostic message (control-thread open/restart error or fallback warning).
    /// NEVER touched from any audio render or stream error callback thread.
    pub(super) last_error: Mutex<Option<String>>,
    /// Off-RT-only diagnostic message for control-thread audio input open/configure errors.
    /// NEVER touched from any audio input or stream error callback thread.
    pub(super) input_last_error: Mutex<Option<String>>,
    /// Off-RT-only mirror of `(sample_rate, [(device_id, tag)])` currently prepared for
    /// the live `MixerEngine`. NEVER touched from the audio render callback thread.
    pub(super) prepared_effects_state: Mutex<(u32, Vec<(u64, EffectKindTag)>)>,
}

/// Output-RT written telemetry, seqlock generations, CPU watchdog metrics, and transport counters.
#[repr(C, align(128))]
pub(super) struct SharedOutputRt {
    pub(super) step_position: AtomicU64,
    pub(super) next_step: AtomicU64,
    pub(super) active_bpm_bits: AtomicU64,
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
    pub(super) audition_active: AtomicBool,
    pub(super) error_code: AtomicU8,
    pub(super) buffer_frames: AtomicU32,
    pub(super) pdc_latency_frames: AtomicU32,
    pub(super) capture_start_step: AtomicU64,
    pub(super) capture_end_step: AtomicU64,
    pub(super) capture_latency_frames: AtomicI32,
    pub(super) capture_length_frames: AtomicU64,
}

/// Input-RT written status and live hardware input metering.
#[repr(C, align(128))]
pub(super) struct SharedInputRt {
    pub(super) status: AtomicU8,
    pub(super) error_code: AtomicU8,
    pub(super) monitoring_active: AtomicBool,
    pub(super) clipped: AtomicBool,
    pub(super) clear_meters: AtomicBool,
    pub(super) nonzero_seen: AtomicBool,
    pub(super) channels: AtomicU16,
    pub(super) sample_rate: AtomicU32,
    pub(super) buffer_frames: AtomicU32,
    pub(super) peak: [AtomicU32; 2],
    pub(super) peak_hold: [AtomicU32; 2],
    pub(super) wave_write: AtomicUsize,
    pub(super) frames_seen: AtomicU64,
}

#[repr(C, align(128))]
pub(super) struct Shared {
    pub(super) control: SharedControlPlane,
    pub(super) output: SharedOutputRt,
    pub(super) tap_spsc: SharedSpscCursors,
    pub(super) input: SharedInputRt,
    pub(super) capture_spsc: SharedSpscCursors,
    pub(super) monitor_spsc: SharedSpscCursors,
}

impl std::ops::Deref for Shared {
    type Target = SharedControlPlane;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.control
    }
}

const _: () = {
    assert!(std::mem::align_of::<Shared>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<SharedControlPlane>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<SharedOutputRt>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<SharedInputRt>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<SpscWriteLine>() >= CACHE_LINE_BYTES);
    assert!(std::mem::align_of::<SpscReadLine>() >= CACHE_LINE_BYTES);
    assert!(
        std::mem::offset_of!(Shared, output) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, control) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(SharedSpscCursors, tx) / CACHE_LINE_BYTES
            != std::mem::offset_of!(SharedSpscCursors, rx) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(Shared, input) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, output) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(Shared, input) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, monitor_spsc) / CACHE_LINE_BYTES
    );
    assert!(
        std::mem::offset_of!(Shared, monitor_spsc) / CACHE_LINE_BYTES
            != std::mem::offset_of!(Shared, output) / CACHE_LINE_BYTES
    );
};

impl Shared {
    /// Allocate `Shared` directly on the heap with boxed inner arrays so debug
    /// stack frames stay small.
    pub(super) fn new_arc() -> Arc<Self> {
        let mixer_meters = (0..MAX_RACK_SLOTS)
            .map(|_| SharedRackMeter::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let effect_meters = (0..MAX_EFFECT_DEVICES)
            .map(|_| SharedEffectMeter::new())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let rack_activity = Box::new(SharedRackActivity::new());
        let track_waveform = (0..cadence_core::mixer::MAX_RACKS)
            .map(|_| std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let note_owners = (0..MAX_VOICE_RACKS)
            .map(|_| std::array::from_fn(|_| AtomicU64::new(0)))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let note_owned = (0..MAX_VOICE_RACKS)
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
        let audio_tap = (0..AUDIO_TAP_CAPACITY)
            .map(|_| [AtomicU32::new(0), AtomicU32::new(0)])
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let capture_ring = (0..AUDIO_CAPTURE_CAPACITY)
            .map(|_| [AtomicU32::new(0), AtomicU32::new(0)])
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let monitor_ring = (0..AUDIO_MONITOR_CAPACITY)
            .map(|_| [AtomicU32::new(0), AtomicU32::new(0)])
            .collect::<Vec<_>>()
            .into_boxed_slice();

        Arc::new(Self {
            control: SharedControlPlane {
                playing: AtomicBool::new(false),
                alive: AtomicBool::new(true),
                failed: AtomicBool::new(false),
                is_silent: AtomicBool::new(false),
                clear_all_meters: AtomicBool::new(false),
                release_all_requested: AtomicBool::new(false),
                tap_enabled: AtomicBool::new(false),
                rack_watch_id: AtomicU64::new(0),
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
                capture_latency_trim_ms: AtomicU32::new(0),
                capture_opened_frame: AtomicU64::new(0),
                capture_punch_in_step: AtomicU64::new(0),
                capture_punch_out_step: AtomicU64::new(0),
                input_generation: AtomicU64::new(0),
                event_sequence: AtomicU64::new(0),
                transport_pending: AtomicUsize::new(0),
                audition_generation: AtomicU32::new(0),
                audition_pending: AtomicU32::new(0),
                audition_pending_seq: AtomicU64::new(0),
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
                event_audition_generations: std::array::from_fn(|_| AtomicU32::new(0)),
                track_ids: std::array::from_fn(|_| AtomicU64::new(0)),
                mixer_meters,
                effect_meters,
                rack_activity,
                track_waveform,
                note_owners,
                note_owned,
                waveform,
                input_waveform,
                audio_tap,
                capture_ring,
                monitor_ring,
                project_slot: AtomicBoxSlot::new(),
                audition_slot: AtomicBoxSlot::new(),
                last_error: Mutex::new(None),
                input_last_error: Mutex::new(None),
                prepared_effects_state: Mutex::new((0, Vec::new())),
            },
            output: SharedOutputRt {
                step_position: AtomicU64::new(0),
                next_step: AtomicU64::new(0),
                active_bpm_bits: AtomicU64::new(cadence_core::dsp::DEFAULT_TEMPO_BPM.to_bits()),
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
                audition_active: AtomicBool::new(false),
                error_code: AtomicU8::new(AudioErrorCode::None as u8),
                buffer_frames: AtomicU32::new(0),
                pdc_latency_frames: AtomicU32::new(0),
                capture_start_step: AtomicU64::new(0),
                capture_end_step: AtomicU64::new(0),
                capture_latency_frames: AtomicI32::new(0),
                capture_length_frames: AtomicU64::new(0),
            },
            tap_spsc: SharedSpscCursors::new(),
            input: SharedInputRt {
                status: AtomicU8::new(AudioInputStatus::Inactive as u8),
                error_code: AtomicU8::new(AudioErrorCode::None as u8),
                monitoring_active: AtomicBool::new(false),
                clipped: AtomicBool::new(false),
                clear_meters: AtomicBool::new(false),
                nonzero_seen: AtomicBool::new(false),
                channels: AtomicU16::new(0),
                sample_rate: AtomicU32::new(0),
                buffer_frames: AtomicU32::new(0),
                peak: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
                peak_hold: std::array::from_fn(|_| AtomicU32::new(0.0_f32.to_bits())),
                wave_write: AtomicUsize::new(0),
                frames_seen: AtomicU64::new(0),
            },
            capture_spsc: SharedSpscCursors::new(),
            monitor_spsc: SharedSpscCursors::new(),
        })
    }

    /// Off-RT only: record or clear the human-readable stream/device diagnostic.
    #[cfg_attr(not(feature = "audio"), allow(dead_code))]
    pub(super) fn set_last_error(&self, message: Option<String>) {
        let mut guard = self
            .last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = message;
    }

    /// Off-RT only: return the last recorded stream/device diagnostic, synthesizing a
    /// descriptive message from the lock-free atomic `output.error_code` when set by an
    /// RT callback without an explicit off-RT message.
    pub(super) fn last_error(&self) -> Option<String> {
        let code = AudioErrorCode::from_u8(self.output.error_code.load(Ordering::Acquire));
        if self.failed.load(Ordering::Acquire) {
            if let Some(msg) = code.message() {
                return Some(msg.to_owned());
            }
        }
        if let Some(err) = self
            .last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            return Some(err);
        }
        code.message().map(str::to_owned)
    }

    /// Off-RT only: record or clear the human-readable audio input stream diagnostic.
    pub(super) fn set_input_last_error(&self, message: Option<String>) {
        let mut guard = self
            .input_last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = message;
    }

    /// Off-RT only: return the last recorded audio input stream diagnostic, synthesizing a
    /// descriptive message from the lock-free atomic `input.error_code` when set by an
    /// RT callback without an explicit off-RT message.
    pub(super) fn input_last_error(&self) -> Option<String> {
        if let Some(err) = self
            .input_last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
        {
            return Some(err);
        }
        let code = AudioErrorCode::from_u8(self.input.error_code.load(Ordering::Acquire));
        match code {
            AudioErrorCode::None => None,
            AudioErrorCode::DeviceUnavailable => {
                Some("Audio input device disconnected or unavailable".into())
            }
            AudioErrorCode::BackendError => Some("OS audio input backend stream error".into()),
            AudioErrorCode::OverloadCircuitBreaker => code.message().map(str::to_owned),
        }
    }

    /// Lock-free atomic snapshot of live hardware audio input metering, monitoring,
    /// and capture gate state.
    pub(super) fn read_input_telemetry(&self) -> AudioInputTelemetry {
        let status = AudioInputStatus::from_u8(self.input.status.load(Ordering::Acquire));
        let sample_rate = self.input.sample_rate.load(Ordering::Relaxed);
        let silence_threshold_frames = (f64::from(sample_rate) * INPUT_DIGITAL_SILENCE_SEC)
            .round()
            .max(1.0) as u64;
        AudioInputTelemetry {
            status,
            sample_rate,
            channels: self.input.channels.load(Ordering::Relaxed),
            buffer_frames: self.input.buffer_frames.load(Ordering::Relaxed),
            peak: [
                f32::from_bits(self.input.peak[0].load(Ordering::Relaxed)),
                f32::from_bits(self.input.peak[1].load(Ordering::Relaxed)),
            ],
            peak_hold: [
                f32::from_bits(self.input.peak_hold[0].load(Ordering::Relaxed)),
                f32::from_bits(self.input.peak_hold[1].load(Ordering::Relaxed)),
            ],
            clipped: self.input.clipped.load(Ordering::Relaxed),
            digital_silence: status == AudioInputStatus::Running
                && sample_rate > 0
                && self.input.frames_seen.load(Ordering::Relaxed) >= silence_threshold_frames
                && !self.input.nonzero_seen.load(Ordering::Relaxed),
            mode: AudioInputMode::from_u8(self.input_mode.load(Ordering::Relaxed)),
            monitor_mode: InputMonitorMode::from_u8(
                self.input_monitor_mode.load(Ordering::Relaxed),
            ),
            monitoring: self.input.monitoring_active.load(Ordering::Acquire),
            capture_phase: self.capture_phase(),
            capture_start_step: self.output.capture_start_step.load(Ordering::Acquire),
            capture_end_step: self.output.capture_end_step.load(Ordering::Acquire),
            capture_span: self.capture_span(),
            captured_frames: self.capture_spsc.tx.frames_written.load(Ordering::Acquire),
            dropped_frames: self.capture_spsc.tx.dropped.load(Ordering::Relaxed),
        }
    }

    /// Off-RT only: clear live audio input metering & status when closing the input stream.
    pub(super) fn reset_input_stream_state(&self) {
        self.input
            .status
            .store(AudioInputStatus::Inactive as u8, Ordering::Release);
        self.input
            .error_code
            .store(AudioErrorCode::None as u8, Ordering::Release);
        self.input.sample_rate.store(0, Ordering::Relaxed);
        self.input.channels.store(0, Ordering::Relaxed);
        self.input.buffer_frames.store(0, Ordering::Relaxed);
        self.input.monitoring_active.store(false, Ordering::Release);
        for slot in &self.input.peak {
            slot.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        for slot in &self.input.peak_hold {
            slot.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        self.input.clipped.store(false, Ordering::Relaxed);
        self.input.frames_seen.store(0, Ordering::Relaxed);
        self.input.nonzero_seen.store(false, Ordering::Relaxed);
        self.input.wave_write.store(0, Ordering::Release);
        for slot in self.input_waveform.iter() {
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
        let end = self.input.wave_write.load(Ordering::Acquire);
        Self::read_wave_ring(&self.input_waveform, end, &mut out);
        out
    }

    /// Recompute `input.monitoring_active` from current monitor policy, stream status, and capture phase.
    #[inline]
    pub(super) fn refresh_monitoring_active(&self) -> bool {
        let status = AudioInputStatus::from_u8(self.input.status.load(Ordering::Acquire));
        let active = if status != AudioInputStatus::Running {
            false
        } else {
            let mode = InputMonitorMode::from_u8(self.input_monitor_mode.load(Ordering::Acquire));
            match mode {
                InputMonitorMode::Off => false,
                InputMonitorMode::On => true,
                InputMonitorMode::Auto => {
                    let phase = CapturePhase::from_u8(self.capture_phase.load(Ordering::Acquire));
                    matches!(
                        phase,
                        CapturePhase::Armed | CapturePhase::Recording | CapturePhase::Finishing
                    )
                }
            }
        };
        self.input
            .monitoring_active
            .store(active, Ordering::Release);
        active
    }

    /// Lock-free atomic snapshot of live stream health & callback budget telemetry.
    pub(super) fn read_health(&self) -> AudioHealth {
        let failed = self.failed.load(Ordering::Acquire);
        let overloaded = self.output.overload_tripped.load(Ordering::Acquire);
        let is_silent = self.is_silent.load(Ordering::Acquire);
        let status = if failed {
            AudioStreamStatus::Failed
        } else if overloaded {
            AudioStreamStatus::Overloaded
        } else if is_silent {
            AudioStreamStatus::Silent
        } else {
            AudioStreamStatus::Running
        };
        let error_code = AudioErrorCode::from_u8(self.output.error_code.load(Ordering::Acquire));
        AudioHealth {
            status,
            cpu_load: self.output.cpu_load_permille.load(Ordering::Relaxed) as f32 / 1000.0,
            peak_cpu_load: self.output.peak_cpu_permille.load(Ordering::Relaxed) as f32 / 1000.0,
            xrun_count: self.output.xrun_count.load(Ordering::Relaxed),
            buffer_frames: self.output.buffer_frames.load(Ordering::Relaxed),
            pdc_latency_frames: self.output.pdc_latency_frames.load(Ordering::Relaxed),
            channels: self.channels.load(Ordering::Relaxed),
            bit_depth: self.bit_depth.load(Ordering::Relaxed),
            sample_format_is_float: self.sample_format_is_float.load(Ordering::Relaxed),
            overloaded,
            failed,
            error_code,
        }
    }

    #[inline]
    pub(super) fn next_event_sequence(&self) -> u64 {
        self.event_sequence
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }

    /// Increment the monotonic non-zero audition generation and mark it pending
    /// at global `sequence` before publishing the corresponding mailbox/slot request.
    #[inline]
    pub(super) fn mark_audition_pending_at(&self, sequence: u64) -> u32 {
        let mut cur = self.audition_generation.load(Ordering::Relaxed);
        let next = loop {
            let mut candidate = cur.wrapping_add(1);
            if candidate == 0 {
                candidate = 1;
            }
            match self.audition_generation.compare_exchange_weak(
                cur,
                candidate,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break candidate,
                Err(actual) => cur = actual,
            }
        };
        let mut prev_seq = self.audition_pending_seq.load(Ordering::Relaxed);
        while sequence > prev_seq {
            match self.audition_pending_seq.compare_exchange_weak(
                prev_seq,
                sequence,
                Ordering::AcqRel,
                Ordering::Relaxed,
            ) {
                Ok(_) => break,
                Err(actual) => prev_seq = actual,
            }
        }
        self.audition_pending.store(next, Ordering::Release);
        next
    }

    /// Clear `audition_pending` iff it still holds `generation` (so a newer queued
    /// audition is never prematurely cleared by an older request completing).
    #[inline]
    pub(super) fn clear_audition_pending_for(&self, generation: u32) {
        if generation != 0 {
            let _ = self.audition_pending.compare_exchange(
                generation,
                0,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
    }

    /// Clear `audition_pending` only if the latest pending audition was ordered at or
    /// before `max_sequence` (preserving post-Reset auditions queued with `seq > max_sequence`).
    #[inline]
    pub(super) fn clear_audition_pending_up_to(&self, max_sequence: u64) {
        loop {
            let gen = self.audition_pending.load(Ordering::Acquire);
            if gen == 0 {
                break;
            }
            let seq = self.audition_pending_seq.load(Ordering::Acquire);
            if seq > max_sequence {
                break;
            }
            if self
                .audition_pending
                .compare_exchange_weak(gen, 0, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                break;
            }
        }
    }

    /// Clear active audition and any pending audition ordered at or before `max_sequence`.
    #[inline]
    pub(super) fn clear_audition_state_up_to(&self, max_sequence: u64) {
        self.clear_audition_pending_up_to(max_sequence);
        self.output.audition_active.store(false, Ordering::Release);
    }

    /// Clear both pending and active audition indicators unconditionally (on emergency
    /// circuit-breaker silence or off-RT stream reconfigure).
    #[inline]
    pub(super) fn clear_audition_state(&self) {
        self.audition_pending.store(0, Ordering::Release);
        self.audition_pending_seq.store(0, Ordering::Release);
        self.output.audition_active.store(false, Ordering::Release);
    }

    #[inline]
    pub(super) fn audition_pending(&self) -> bool {
        self.audition_pending.load(Ordering::Acquire) != 0
    }

    #[inline]
    pub(super) fn audition_active(&self) -> bool {
        self.output.audition_active.load(Ordering::Acquire)
    }

    #[inline]
    pub(super) fn audition_generation(&self) -> u32 {
        self.audition_generation.load(Ordering::Acquire)
    }

    /// Strictly RT-safe: clear a latched overload circuit breaker and its matching error code.
    #[inline]
    pub(super) fn clear_overload_latch(&self) {
        if self.output.overload_tripped.swap(false, Ordering::AcqRel) {
            let _ = self.output.error_code.compare_exchange(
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
        for slot in &self.events {
            slot.store(0, Ordering::Release);
        }
        for slot in &self.transport_events {
            slot.store(0, Ordering::Release);
        }
        self.transport_pending.store(0, Ordering::Release);
        self.clear_audition_state();
        self.release_all_requested.store(false, Ordering::Release);
        self.clear_all_meters.store(false, Ordering::Release);
        for track in self.note_owned.iter() {
            for owned in track {
                owned.store(false, Ordering::Release);
            }
        }
        self.project_slot.clear();
        self.audition_slot.clear();
        {
            let mut guard = self
                .prepared_effects_state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.0 = 0;
            guard.1.clear();
        }
        self.output.cpu_load_permille.store(0, Ordering::Relaxed);
        self.output.peak_cpu_permille.store(0, Ordering::Relaxed);
        self.output.xrun_count.store(0, Ordering::Relaxed);
        self.output.pdc_latency_frames.store(0, Ordering::Relaxed);
        self.output.peak.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.output
            .peak_left
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.output
            .peak_right
            .store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.rack_activity.clear();
        self.output.wave_write.store(0, Ordering::Release);
        self.output.track_wave_write.store(0, Ordering::Release);
        for sample in self.waveform.iter() {
            sample.store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
        for track in self.track_waveform.iter() {
            for sample in track {
                sample.store(0.0_f32.to_bits(), Ordering::Relaxed);
            }
        }
        self.output
            .step_position
            .store(pack_step_position(start_step, 0.0), Ordering::Release);
        self.output.next_step.store(start_step, Ordering::Release);
        self.output.overload_tripped.store(false, Ordering::Release);
        self.failed.store(false, Ordering::Release);
        self.output
            .error_code
            .store(AudioErrorCode::None as u8, Ordering::Release);
        self.playing.store(false, Ordering::Release);
        self.alive.store(true, Ordering::Release);
        self.set_last_error(None);
    }

    /// Off-RT helper: record the initial `(sample_rate, effect_specs)` installed by `Engine::new`.
    pub(super) fn sync_prepared_effects(&self, project: &ScoreWindow, sample_rate: u32) {
        let mut guard = self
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
            .sample_rate
            .load(Ordering::Acquire)
            .clamp(MIN_AUDIO_SAMPLE_RATE, MAX_AUDIO_SAMPLE_RATE);
        let wanted = score_effect_specs(project);
        let mut guard = self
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
        self.project_slot.reclaim();
        self.audition_slot.reclaim();
    }

    pub(super) fn publish_input_tracks(&self, project: &ScoreWindow) {
        // The control thread publishes desired Voice Rack identities before its score.
        // Live events can then target an existing Voice Rack across a queued reordering.
        let mut count = 0usize;
        for sr in &project.racks {
            if sr.rack.role() == RackRole::Voice && count < MAX_VOICE_RACKS {
                self.input_track_ids[count].store(sr.rack.id, Ordering::Relaxed);
                count += 1;
            }
        }
        for slot in &self.input_track_ids[count..] {
            slot.store(0, Ordering::Relaxed);
        }
        self.input_track_count.store(count, Ordering::Release);
    }

    pub(super) fn input_track_id(&self, track: usize) -> Option<u64> {
        (track
            < self
                .input_track_count
                .load(Ordering::Acquire)
                .min(MAX_VOICE_RACKS))
        .then(|| self.input_track_ids[track].load(Ordering::Relaxed))
    }

    pub(super) fn push_note(
        &self,
        action: KeyAction,
        track_id: u64,
        midi: u8,
        velocity: f32,
        lane: Option<u64>,
    ) -> bool {
        if midi > 127 || !velocity.is_finite() {
            return false;
        }
        self.push_event_inner(
            action.pack(midi, velocity.clamp(0.0, 1.0)),
            track_id,
            lane,
            matches!(action, KeyAction::Cue(_)),
        )
    }

    pub(super) fn push_meter_clear(&self, rack: RackRef) -> bool {
        let (kind, id) = match rack {
            RackRef::Master => (0, 0),
            RackRef::Rack(id) => (2, id),
        };
        self.push_event_inner(4 | (kind << 3), id, None, false)
    }

    fn push_event_inner(
        &self,
        packed: u64,
        track_id: u64,
        binding: Option<u64>,
        is_audition: bool,
    ) -> bool {
        let packed = packed
            | if binding.is_some() {
                EVENT_HAS_BINDING
            } else {
                0
            };
        if packed == 0 || !self.alive.load(Ordering::Acquire) {
            return false;
        }
        for (index, slot) in self.events.iter().enumerate() {
            if slot
                .compare_exchange(0, EVENT_RESERVED, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                self.event_track_ids[index].store(track_id, Ordering::Relaxed);
                self.event_bindings[index].store(binding.unwrap_or(0), Ordering::Relaxed);
                self.event_generations[index].store(
                    self.input_generation.load(Ordering::Acquire),
                    Ordering::Relaxed,
                );
                let sequence = self.next_event_sequence();
                let audition_generation = if is_audition {
                    self.mark_audition_pending_at(sequence)
                } else {
                    0
                };
                self.event_audition_generations[index]
                    .store(audition_generation, Ordering::Relaxed);
                self.event_sequences[index].store(sequence, Ordering::Relaxed);
                slot.store(packed, Ordering::Release);
                return true;
            }
        }
        self.output.event_overflows.fetch_add(1, Ordering::Relaxed);
        false
    }

    pub(super) fn request_release_all(&self) {
        self.release_all_requested.store(true, Ordering::Release);
        for track in self.note_owned.iter() {
            for owned in track {
                owned.store(false, Ordering::Release);
            }
        }
    }

    pub(super) fn push_transport(&self, intent: TransportIntent) -> bool {
        if !self.alive.load(Ordering::Acquire) || self.failed.load(Ordering::Acquire) {
            return false;
        }
        for (index, slot) in self.transport_events.iter().enumerate() {
            if slot
                .compare_exchange(0, EVENT_RESERVED, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
            {
                let sequence = self
                    .event_sequence
                    .fetch_add(1, Ordering::AcqRel)
                    .wrapping_add(1);
                self.transport_sequences[index].store(sequence, Ordering::Relaxed);
                self.transport_generations[index].store(
                    self.input_generation.load(Ordering::Acquire),
                    Ordering::Relaxed,
                );
                self.transport_pending.fetch_add(1, Ordering::AcqRel);
                slot.store(5 | (pack_transport_intent(intent) << 3), Ordering::Release);
                return true;
            }
        }
        false
    }
}

/// Load every required sampler asset, returning track/path diagnostics on failure.
pub fn build_sample_bank(project: &ScoreWindow, library: &mut SampleLibrary) -> Result<SampleBank> {
    let report = load_project_samples(project, library);
    report.ensure_ready()?;
    Ok(report.bank)
}
