//! Modular stereo sample-player voice node backed by [`SamplerParams`] and [`SamplerCursor`].

use super::{NodeInputs, ProcessCtx, TriggerCtx, TriggerState, VoiceModule, TRIG_THRESHOLD};
use cadence_dsp::math::{
    decay_coeff_60db_ms, semitones_to_ratio_f64, smooth_step_f32, smooth_step_f64, FAST_RELEASE_MS,
    TAIL_SILENCE_FLOOR_F64,
};
use cadence_dsp::sampler_voice::{SampleLoopMode, SamplerCursor};
use cadence_sound::instrument::{FrameControls, SamplerParams};
use cadence_sound::sample::{ModuleSampleKey, SampleData};

/// Where a sampler's sample comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::modular_voice) enum Source {
    /// The song's sample bank, under the sampler's key. `place` is where the sample
    /// lay in the bank when it was last found, which saves finding it again.
    Bank {
        key: ModuleSampleKey,
        place: Option<usize>,
    },
    /// The sample being auditioned by itself.
    Preview,
}

impl Source {
    /// The song's bank, for a sampler not yet looked up in it.
    pub(in crate::modular_voice) const fn bank(key: ModuleSampleKey) -> Self {
        Self::Bank { key, place: None }
    }

    fn same_sample(self, other: Self) -> bool {
        match (self, other) {
            (Self::Preview, Self::Preview) => true,
            (Self::Bank { key, .. }, Self::Bank { key: other, .. }) => key == other,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::modular_voice) struct SamplerNode {
    current: SamplerParams,
    target: SamplerParams,
    cursor: SamplerCursor,
    releasing: bool,
    stopped: bool,
    release_gain: f64,
    release_coeff: f64,
    coarse_smooth: f64,
    prev_trig: f64,
    has_trig_in: bool,
    source: Source,
    last_step_ratio: f64,
    cached_ratio_key: (u64, u32, u64),
}

impl SamplerNode {
    #[inline]
    pub(super) fn new(params: SamplerParams, sample_rate: f64, source: Source) -> Self {
        Self {
            current: params,
            target: params,
            cursor: SamplerCursor::new(params.sample_start, false),
            releasing: false,
            stopped: false,
            release_gain: 1.0,
            release_coeff: decay_coeff_60db_ms(FAST_RELEASE_MS, sample_rate),
            coarse_smooth: f64::from(params.coarse_semitones),
            prev_trig: 0.0,
            has_trig_in: false,
            source,
            last_step_ratio: 1.0,
            cached_ratio_key: (u64::MAX, u32::MAX, u64::MAX),
        }
    }

    /// Says where its sample comes from. What it knew of where the sample lies in a
    /// bank is kept while it is the same sampler's.
    #[inline]
    pub(super) fn play_from(&mut self, source: Source) {
        if !self.source.same_sample(source) {
            self.source = source;
        }
    }

    /// Moves, for the note about to start, the key its sample is tuned against, by as
    /// many keys as the note moves its zone's root.
    #[inline]
    pub(in crate::modular_voice) fn move_root(&mut self, keys: i16) {
        self.target.move_root(keys);
    }

    /// Sets, for the note about to start, what is counted in frames of its sample.
    #[inline]
    pub(in crate::modular_voice) fn set_frames(&mut self, controls: FrameControls, frames: usize) {
        self.target.apply_frame_controls(controls, frames);
    }

    /// Whether the note about to start plays its sample through once whatever the
    /// key does.
    #[inline]
    pub(in crate::modular_voice) fn plays_once(&self) -> bool {
        self.target.one_shot && self.target.loop_mode == SampleLoopMode::Off
    }

    #[inline]
    pub(in crate::modular_voice) fn is_playing(&self) -> bool {
        self.cursor.is_playing()
    }

    #[inline]
    pub(in crate::modular_voice) fn is_releasing(&self) -> bool {
        !self.cursor.is_playing() || self.releasing
    }

    /// How loud its release has left it: nothing once it has stopped.
    #[inline]
    pub(in crate::modular_voice) fn level(&self) -> f64 {
        if self.cursor.is_playing() {
            self.release_gain
        } else {
            0.0
        }
    }
}

impl VoiceModule for SamplerNode {
    type Settings = SamplerParams;

    #[inline]
    fn target(&mut self) -> &mut SamplerParams {
        &mut self.target
    }

    #[inline]
    fn on_trigger(&mut self, ctx: &TriggerCtx, _state: &mut TriggerState<'_>) {
        self.stopped = false;
        let smp = self.target;
        self.release_coeff = decay_coeff_60db_ms(FAST_RELEASE_MS, ctx.sample_rate);
        if ctx.eff_legato {
            self.current.root_midi = smp.root_midi;
            self.current.sample_start = smp.sample_start;
            self.current.sample_end = smp.sample_end;
            self.current.loop_mode = smp.loop_mode;
            self.current.loop_start = smp.loop_start;
            self.current.loop_end = smp.loop_end;
            self.current.loop_xfade_ms = smp.loop_xfade_ms;
            self.current.one_shot = smp.one_shot;
            self.has_trig_in = ctx.has_trig_in;
            self.releasing = false;
            self.release_gain = 1.0;
        } else {
            self.current = smp;
            self.cursor = SamplerCursor::new(smp.sample_start, !ctx.has_trig_in);
            self.releasing = false;
            self.release_gain = 1.0;
            self.coarse_smooth = f64::from(smp.coarse_semitones);
            self.prev_trig = 0.0;
            self.has_trig_in = ctx.has_trig_in;
            self.last_step_ratio = 1.0;
            self.cached_ratio_key = (u64::MAX, u32::MAX, u64::MAX);
        }
    }

    #[inline]
    fn smooth_step(&mut self, s64: f64) {
        let s32 = s64 as f32;
        smooth_step_f64(
            &mut self.coarse_smooth,
            f64::from(self.target.coarse_semitones),
            s64,
        );
        self.current.coarse_semitones = self.target.coarse_semitones;
        smooth_step_f32(&mut self.current.fine_cents, self.target.fine_cents, s32);
        smooth_step_f32(&mut self.current.level, self.target.level, s32);
    }

    #[inline]
    fn process(&mut self, inputs: &NodeInputs, ctx: &mut ProcessCtx<'_>) -> [f64; 2] {
        let smp = self.current;
        if self.has_trig_in && !self.stopped {
            if self.prev_trig < TRIG_THRESHOLD && inputs.trig_in >= TRIG_THRESHOLD {
                self.cursor.retrigger(smp.sample_start);
                self.releasing = false;
                self.release_gain = 1.0;
            }
            self.prev_trig = inputs.trig_in;
        }
        let sample = match &mut self.source {
            Source::Preview => ctx.preview,
            Source::Bank { key, place } => {
                let held = place.and_then(|place| ctx.bank.at(place, *key));
                let found = held.map(|sample| (*place, sample)).or_else(|| {
                    let (place, sample) = ctx.bank.find(*key)?;
                    Some((Some(place), sample))
                });
                *place = found.and_then(|(place, _)| place);
                found.map(|(_, sample)| &**sample)
            }
        };
        if !self.cursor.is_playing() {
            return [0.0, 0.0];
        }
        let Some(sample) = sample.map(SampleData::audio) else {
            self.cursor.stop();
            return [0.0, 0.0];
        };

        let sr = ctx.sample_rate;
        let semis = ((ctx.note_pitch - f64::from(smp.root_midi))
            + ctx.rack_tune
            + self.coarse_smooth
            + f64::from(smp.fine_cents) * 0.01
            + inputs.pitch_cv)
            .clamp(-96.0, 96.0);
        let ratio_key = (semis.to_bits(), sample.sample_rate(), sr.to_bits());
        if ratio_key != self.cached_ratio_key {
            self.cached_ratio_key = ratio_key;
            self.last_step_ratio =
                (f64::from(sample.sample_rate()) / sr) * semitones_to_ratio_f64(semis);
        }
        let step_ratio = self.last_step_ratio;
        let raw = self.cursor.step(sample, smp.region(), step_ratio, sr);
        let mut gain = f64::from(smp.level);
        if self.releasing {
            gain *= self.release_gain;
            self.release_gain *= self.release_coeff;
            if self.release_gain < TAIL_SILENCE_FLOOR_F64 {
                self.release_gain = 0.0;
                self.cursor.stop();
            }
        }
        [raw[0] * gain, raw[1] * gain]
    }

    #[inline]
    fn on_note_off(&mut self, has_lifetime_envs: bool) {
        if !has_lifetime_envs
            && !(self.current.one_shot && self.current.loop_mode == SampleLoopMode::Off)
        {
            self.releasing = true;
        }
    }

    #[inline]
    fn on_force_release(&mut self, _sample_rate: f64, rel_coeff: f64) {
        self.stopped = true;
        self.releasing = true;
        self.release_coeff = rel_coeff;
    }

    #[inline]
    fn on_choke(&mut self, _sample_rate: f64, choke_coeff: f64) {
        self.stopped = true;
        self.releasing = true;
        self.release_coeff = choke_coeff;
    }
}
