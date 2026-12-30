//! Unified heap-boxed [`ModularVoice`] pool entry with Rack-bus SVF, stereo balance
//! pan, unclamped bus headroom gain, and live held-note stack.
use super::*;
use crate::modular_voice::ModularVoice;
use cadence_core::dsp::{
    flush_denormal_f32, pan_stereo_balance_f64, sanitize_sample, sanitize_sample_rate,
    stereo_mid_f32, RackLowPass, Smoother, AUDIO_SUB_BLOCK_FRAMES,
};
use cadence_core::rack::RackParam;
use cadence_core::runtime::RackActivityTelemetry;
use cadence_core::sampler::SampleData;
use std::sync::Arc;

/// Origin of an active voice slot, separating off-timeline audition/preview
/// voices from timeline sequencer notes and live performance notes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum VoiceOrigin {
    #[default]
    Sequencer,
    Live,
    Audition,
}

/// Unified polyphonic/monophonic Rack voice slot.
///
/// Pre-allocates its `Box<ModularVoice>` once at `Engine::new` and reuses it
/// strictly in-place so real-time triggering, retargeting, and reset perform
/// zero heap operations and keep debug stacks compact.
pub(super) struct Voice {
    pub(super) active: bool,
    pub(super) origin: VoiceOrigin,
    pub(super) audition_stopped: bool,
    pub(super) track: u8,
    pub(super) track_id: u64,
    pub(super) zone_id: u16,
    pub(super) modular: Box<ModularVoice>,
    /// Bitmask of P-locked [`cadence_core::rack::RackParam`]s (`1 << param.id()`).
    pub(super) rack_locks: u8,
    /// Bitmask of P-locked [`cadence_core::rack::ZoneParam`]s (`1 << (param as u8)`).
    pub(super) zone_locks: u8,
    /// Trigger-time Rack bus snapshots preserved for locked parameters.
    pub(super) rack_gain_db: f32,
    pub(super) rack_pan: f32,
    pub(super) rack_tune: f32,
    pub(super) rack_cutoff_hz: f32,
    pub(super) rack_resonance: f32,
    /// Trigger-time Zone bus snapshots preserved for locked parameters.
    pub(super) zone_gain_db: f32,
    pub(super) zone_pan: f32,
    /// Smoothed unclamped bus gain (`db_to_lin(rack_gain_db + zone_gain_db)`).
    pub(super) gain_scale: Smoother,
    /// Smoothed Rack bus stereo balance pan (`pan_stereo_balance_f64`).
    pub(super) rack_pan_sm: Smoother,
    pub(super) cached_rack_pan_bits: u64,
    pub(super) cached_rack_pan_lr: [f64; 2],
    pub(super) rack_filter: RackLowPass,
    pub(super) live_key: Option<u8>,
    pub(super) choke_group: u8,
    pub(super) age: u32,
    pub(super) gate: u32,
    pub(super) last_output: [f32; 2],
}

#[derive(Clone, Copy)]
pub(super) struct VoiceActivation {
    pub(super) origin: VoiceOrigin,
    pub(super) track: u8,
    pub(super) track_id: u64,
    pub(super) zone_id: u16,
    pub(super) rack_locks: u8,
    pub(super) zone_locks: u8,
    pub(super) rack_gain_db: f32,
    pub(super) rack_pan: f32,
    pub(super) rack_tune: f32,
    pub(super) rack_cutoff_hz: f32,
    pub(super) rack_resonance: f32,
    pub(super) zone_gain_db: f32,
    pub(super) zone_pan: f32,
    pub(super) live_key: Option<u8>,
    pub(super) choke_group: u8,
    pub(super) gate: u32,
    pub(super) preserve_last_output: bool,
}

impl Voice {
    /// Allocate an inactive voice slot with its heap-boxed [`ModularVoice`].
    pub(super) fn new_inactive(sample_rate: f64) -> Self {
        let sr = sanitize_sample_rate(sample_rate);
        let max_cut = RackParam::Cutoff.range().1;
        Self {
            active: false,
            origin: VoiceOrigin::Sequencer,
            audition_stopped: false,
            track: u8::MAX,
            track_id: 0,
            zone_id: 0,
            modular: ModularVoice::new_boxed_inactive(sr),
            rack_locks: 0,
            zone_locks: 0,
            rack_gain_db: 0.0,
            rack_pan: 0.0,
            rack_tune: 0.0,
            rack_cutoff_hz: max_cut,
            rack_resonance: 0.0,
            zone_gain_db: 0.0,
            zone_pan: 0.0,
            gain_scale: Smoother::new(1.0, 4.0, sr),
            rack_pan_sm: Smoother::new(0.0, 4.0, sr),
            cached_rack_pan_bits: 0.0_f64.to_bits(),
            cached_rack_pan_lr: [1.0, 1.0],
            rack_filter: RackLowPass::new(sr, max_cut, 0.0),
            live_key: None,
            choke_group: 0,
            age: 0,
            gate: 1,
            last_output: [0.0; 2],
        }
    }

    /// Cohesive trigger/retarget metadata commit onto an allocated voice slot.
    #[inline]
    pub(super) fn activate(&mut self, spec: VoiceActivation) {
        self.active = true;
        self.origin = spec.origin;
        self.audition_stopped = false;
        self.track = spec.track;
        self.track_id = spec.track_id;
        self.zone_id = spec.zone_id;
        self.rack_locks = spec.rack_locks;
        self.zone_locks = spec.zone_locks;
        self.rack_gain_db = spec.rack_gain_db;
        self.rack_pan = spec.rack_pan;
        self.rack_tune = spec.rack_tune;
        self.rack_cutoff_hz = spec.rack_cutoff_hz;
        self.rack_resonance = spec.rack_resonance;
        self.zone_gain_db = spec.zone_gain_db;
        self.zone_pan = spec.zone_pan;
        self.live_key = spec.live_key;
        self.choke_group = spec.choke_group;
        self.age = 0;
        self.gate = spec.gate;
        if !spec.preserve_last_output {
            self.last_output = [0.0; 2];
        }
    }

    /// Zero-allocation deactivation preserving the heap-boxed [`ModularVoice`].
    #[inline]
    pub(super) fn deactivate(&mut self) {
        self.active = false;
        self.origin = VoiceOrigin::Sequencer;
        self.audition_stopped = false;
        self.track = u8::MAX;
        self.track_id = 0;
        self.zone_id = 0;
        self.live_key = None;
        self.choke_group = 0;
        self.rack_locks = 0;
        self.zone_locks = 0;
        self.age = 0;
        self.last_output = [0.0; 2];
        self.modular.deactivate();
    }

    #[inline]
    pub(super) fn is_releasing(&self) -> bool {
        !self.active || self.modular.is_releasing()
    }

    #[inline]
    pub(super) fn current_level(&self) -> f32 {
        let g = self.gain_scale.current() as f32;
        self.modular.current_level() * g
    }

    /// Snap Rack-bus gain, stereo balance pan, and bus SVF immediately on fresh trigger.
    #[inline]
    pub(super) fn snap_rack_bus(
        &mut self,
        gain_lin: f32,
        rack_pan: f32,
        cutoff_hz: f32,
        resonance: f32,
        sample_rate: f64,
    ) {
        let sr = sanitize_sample_rate(sample_rate);
        let g = f64::from(sanitize_sample(gain_lin).max(0.0));
        let pan = f64::from(sanitize_sample(rack_pan).clamp(-1.0, 1.0));
        self.gain_scale = Smoother::new(g, 4.0, sr);
        self.rack_pan_sm = Smoother::new(pan, 4.0, sr);
        self.set_pan(pan);
        self.rack_filter = RackLowPass::new(sr, cutoff_hz, resonance);
    }

    /// Smoothly retarget Rack-bus gain, stereo balance pan, and bus SVF on continuous updates
    /// or mono/legato retargets without resetting filter integrators.
    #[inline]
    pub(super) fn set_rack_bus_targets(
        &mut self,
        gain_lin: f32,
        rack_pan: f32,
        cutoff_hz: f32,
        resonance: f32,
    ) {
        let g = f64::from(sanitize_sample(gain_lin).max(0.0));
        let pan = f64::from(sanitize_sample(rack_pan).clamp(-1.0, 1.0));
        self.gain_scale.set_target(g);
        self.rack_pan_sm.set_target(pan);
        self.rack_filter.set_target(cutoff_hz, resonance);
    }

    #[inline]
    pub(super) fn begin_release(&mut self) {
        if self.active {
            self.modular.note_off();
        }
    }

    #[inline]
    pub(super) fn force_release(&mut self) {
        if self.active {
            self.modular.force_release();
        }
        self.live_key = None;
    }

    #[inline]
    pub(super) fn end_sources(&mut self) {
        if self.active {
            self.modular.end_sources();
        }
        self.audition_stopped = true;
        self.live_key = None;
    }

    /// Fade what this voice's sources left ringing.
    pub(super) fn end_ring(&mut self) {
        if self.active {
            self.modular.end_ring();
        }
    }

    #[inline]
    pub(super) fn choke(&mut self, sample_rate: f64) {
        if self.active {
            self.modular.choke(sample_rate);
        }
        self.live_key = None;
    }

    /// Render up to `out_src.len()` (`<= AUDIO_SUB_BLOCK_FRAMES`) consecutive stereo frames
    /// for this voice while keeping its `Box<ModularVoice>` hot in L1D cache, accumulating
    /// into `out_src` and optional mono `out_scope`.
    pub(super) fn render_block(
        &mut self,
        bank: &SampleBank,
        preview: Option<&Arc<SampleData>>,
        out_src: &mut [[f32; 2]],
        mut out_scope: Option<&mut [f32]>,
        rack_activity: Option<&mut RackActivityTelemetry>,
    ) {
        let frames = out_src.len().min(AUDIO_SUB_BLOCK_FRAMES);
        if !self.active || frames == 0 {
            return;
        }

        let mut raw_buf = [[0.0_f32; 2]; AUDIO_SUB_BLOCK_FRAMES];
        let mod_frames = self.modular.render_block_with_activity(
            bank,
            preview,
            &mut raw_buf[..frames],
            rack_activity,
        );

        let fixed_levels = (self.gain_scale.is_settled() && self.rack_pan_sm.is_settled())
            .then(|| self.next_levels());
        let bypassed = self.rack_filter.is_open();
        // An open filter has no tail. Otherwise run until both sources and
        // integrators have settled, even if the last oscillator has stopped.
        let count = if bypassed { mod_frames.max(1) } else { frames };
        for i in 0..count {
            let input = raw_buf[i].map(f64::from);
            let stereo = if bypassed {
                input
            } else {
                self.rack_filter.process(input)
            };
            let [left, right] = fixed_levels.unwrap_or_else(|| self.next_levels());
            let output = [
                flush_denormal_f32(sanitize_sample((stereo[0] * left) as f32)),
                flush_denormal_f32(sanitize_sample((stereo[1] * right) as f32)),
            ];
            out_src[i][0] += output[0];
            out_src[i][1] += output[1];
            if let Some(scope) = out_scope.as_deref_mut() {
                scope[i] += stereo_mid_f32(output);
            }
            self.last_output = output;
            self.age = self.age.saturating_add(1);
            if i + 1 >= mod_frames && !self.modular.is_active() && self.rack_filter.quiet() {
                self.active = false;
                break;
            }
        }
    }

    #[inline]
    fn next_levels(&mut self) -> [f64; 2] {
        let gain = self.gain_scale.next();
        let pan = self.rack_pan_sm.next();
        self.set_pan(pan);
        self.cached_rack_pan_lr.map(|scale| scale * gain)
    }

    #[inline]
    fn set_pan(&mut self, pan: f64) {
        if pan.to_bits() != self.cached_rack_pan_bits {
            self.cached_rack_pan_bits = pan.to_bits();
            self.cached_rack_pan_lr = if pan == 0.0 {
                [1.0; 2]
            } else {
                pan_stereo_balance_f64(pan)
            };
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct HeldNotes {
    pub(super) track_id: Option<u64>,
    pub(super) keys: [u8; 128],
    pub(super) velocities: [f32; 128],
    pub(super) len: usize,
}

impl Default for HeldNotes {
    fn default() -> Self {
        Self {
            track_id: None,
            keys: [0; 128],
            velocities: [0.0; 128],
            len: 0,
        }
    }
}

impl HeldNotes {
    pub(super) fn remove(&mut self, midi: u8) -> bool {
        let Some(index) = self.keys[..self.len].iter().position(|&key| key == midi) else {
            return false;
        };
        let was_last = index + 1 == self.len;
        self.keys.copy_within(index + 1..self.len, index);
        self.velocities.copy_within(index + 1..self.len, index);
        self.len -= 1;
        was_last
    }

    pub(super) fn press(&mut self, midi: u8, velocity: f32) {
        self.remove(midi);
        if self.len < self.keys.len() {
            self.keys[self.len] = midi;
            self.velocities[self.len] = velocity;
            self.len += 1;
        }
    }

    pub(super) fn last_matching(&self, pred: impl Fn(u8, f32) -> bool) -> Option<(u8, f32)> {
        (0..self.len).rev().find_map(|index| {
            let key = self.keys[index];
            let velocity = self.velocities[index];
            pred(key, velocity).then_some((key, velocity))
        })
    }
}
