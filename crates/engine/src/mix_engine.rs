//! Bounded native mixer runtime operating directly on `ScoreWindow`.
//! Prepared storage and fixed routing tables keep processing zero-alloc and
//! independent of frontend, filesystem, and audio-device APIs.
use cadence_core::dsp::{
    apply_fader_gain, duck_recovery_gain, limiter_lookahead_frames, one_pole_coeff_ms,
    one_pole_decay_ms, pan_stereo_balance, peak_follower_step, sanitize_frame, sanitize_sample,
    smooth_step_f32, Chorus, Compressor, Delay, DelayLine, Drive, Eq, Limiter, ModularEnv,
    PeakHold, PhaseClock, Reverb, RhythmicFilter, StereoEffect, StereoMeterBallistics, XorShift32,
    AUDIO_SUB_BLOCK_FRAMES, SECONDARY_WEYL_SALT_32,
};
use cadence_core::mixer::{
    CompiledMixerTarget, EffectKind, EffectKindTag, MixerParamTarget, OutParam, RackModKind,
    RackModLink, RackModTarget, RackRef, RackRole, MAX_CHAIN_EFFECTS, MAX_DUCKS,
    MAX_EFFECT_DEVICES, MAX_RACKS, MAX_RACK_MODULATORS, MAX_RACK_MOD_LINKS, MAX_RACK_SLOTS,
    MAX_SENDS,
};
use cadence_core::rack::LfoModule;
use cadence_core::runtime::{EffectMeter, RackMeter, RackModOutput};
use cadence_core::score::ScoreWindow;

const MASTER: usize = MAX_RACKS;
/// Gain-reduction meter hold snap floor in dB (`0.0001 dB`).
const GR_HOLD_ZERO_FLOOR_DB: f32 = 1e-4;

const _: () = {
    assert!(MAX_RACK_SLOTS <= u8::MAX as usize);
    assert!(MAX_EFFECT_DEVICES <= u8::MAX as usize);
};

/// Collect `(device_id, EffectKindTag)` pairs for every chain effect device in `score`
/// (capped at [`MAX_EFFECT_DEVICES`]). Off-RT helper used for effect preparation.
pub(crate) fn score_effect_specs(score: &ScoreWindow) -> Vec<(u64, EffectKindTag)> {
    score
        .all_effects()
        .take(MAX_EFFECT_DEVICES)
        .map(|d| (d.id, d.kind.tag()))
        .collect()
}

/// Off-RT helper: construct a [`PreparedEffect`] for every insert device in `score`.
pub(crate) fn prepare_effects_for_score(
    score: &ScoreWindow,
    sample_rate: u32,
) -> Vec<PreparedEffect> {
    score_effect_specs(score)
        .into_iter()
        .map(|(id, tag)| PreparedEffect::new(id, tag, sample_rate))
        .collect()
}

#[derive(Clone, Copy, Default)]
struct MeterState {
    input: [f32; 2],
    input_hold: [PeakHold; 2],
    input_max: [f32; 2],
    output: [f32; 2],
    output_hold: [PeakHold; 2],
    output_max: [f32; 2],
    ballistics: StereoMeterBallistics,
    hot: bool,
    non_finite: bool,
}

impl MeterState {
    fn clipped(&self, rack: RackRef) -> bool {
        self.non_finite
            || (rack == RackRef::Master && self.output_max.iter().any(|&peak| peak > 1.0))
    }

    fn observe(
        &mut self,
        input: [f32; 2],
        output: [f32; 2],
        decay: f32,
        hold_frames: u32,
        hold_decay: f32,
    ) {
        for channel in 0..2 {
            let raw_in = input[channel];
            let raw_out = output[channel];
            let finite = raw_in.is_finite() && raw_out.is_finite();
            let before = if raw_in.is_finite() {
                raw_in.abs()
            } else {
                0.0
            };
            let after = if raw_out.is_finite() {
                raw_out.abs()
            } else {
                0.0
            };
            self.input[channel] = peak_follower_step(self.input[channel], before, decay);
            self.output[channel] = peak_follower_step(self.output[channel], after, decay);

            self.input_hold[channel].observe(
                before,
                self.input[channel],
                hold_frames,
                hold_decay,
                PeakHold::DEFAULT_ZERO_FLOOR,
            );
            self.output_hold[channel].observe(
                after,
                self.output[channel],
                hold_frames,
                hold_decay,
                PeakHold::DEFAULT_ZERO_FLOOR,
            );

            self.input_max[channel] = self.input_max[channel].max(before);
            self.output_max[channel] = self.output_max[channel].max(after);
            self.hot |= before > 1.0 || after > 1.0;
            self.non_finite |= !finite;
        }
        self.ballistics.observe(output, decay);
    }

    #[inline]
    fn output_rms(&self) -> [f32; 2] {
        self.ballistics.rms()
    }

    #[inline]
    fn stereo_correlation(&self) -> f32 {
        self.ballistics.correlation()
    }

    #[inline]
    fn render_output_rms(&self) -> [f32; 2] {
        self.ballistics.render_rms()
    }

    #[inline]
    fn render_stereo_correlation(&self) -> f32 {
        self.ballistics.render_correlation()
    }

    #[inline]
    fn is_settled_zero(&self) -> bool {
        self.input[0] == 0.0
            && self.input[1] == 0.0
            && self.output[0] == 0.0
            && self.output[1] == 0.0
            && self.ballistics.is_settled_zero()
            && self.input_hold[0].value() == 0.0
            && self.input_hold[1].value() == 0.0
            && self.output_hold[0].value() == 0.0
            && self.output_hold[1].value() == 0.0
    }

    #[inline]
    fn observe_silent_block(
        &mut self,
        frames: usize,
        decay: f32,
        hold_frames: u32,
        hold_decay: f32,
    ) {
        self.ballistics.add_silent_render_frames(frames);
        if self.is_settled_zero() {
            return;
        }
        for _ in 0..frames {
            for channel in 0..2 {
                self.input[channel] = peak_follower_step(self.input[channel], 0.0, decay);
                self.output[channel] = peak_follower_step(self.output[channel], 0.0, decay);
                self.input_hold[channel].observe(
                    0.0,
                    self.input[channel],
                    hold_frames,
                    hold_decay,
                    PeakHold::DEFAULT_ZERO_FLOOR,
                );
                self.output_hold[channel].observe(
                    0.0,
                    self.output[channel],
                    hold_frames,
                    hold_decay,
                    PeakHold::DEFAULT_ZERO_FLOOR,
                );
            }
            self.ballistics.observe_silent_frame(decay);
            if self.is_settled_zero() {
                break;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RackSlotRole {
    #[default]
    Inactive,
    Voice,
    Bus,
    Return,
    Master,
}

impl RackSlotRole {
    #[inline]
    fn is_bus_source(self) -> bool {
        matches!(self, Self::Voice | Self::Bus)
    }
}

#[derive(Clone, Copy, Default)]
struct SendPlan {
    /// Target Return rack slot index in `0..MAX_RACKS`, or `None` when unused.
    target: Option<u8>,
    target_rack_id: u64,
    amount: f32,
    target_amount: f32,
    pdc_delay: usize,
}

#[derive(Clone, Copy)]
struct RackPlan {
    rack: Option<RackRef>,
    role: RackSlotRole,
    source_enabled: bool,
    muted: bool,
    solo: bool,
    /// Downstream rack slot index in `0..MAX_RACK_SLOTS`, or `None` for Inactive / Master.
    output: Option<u8>,
    /// Packed indices into `MixerEngine::effects`, with unused trailing entries `None`.
    chain: [Option<u8>; MAX_CHAIN_EFFECTS],
    /// Packed send entries, with unused trailing entries having `target: None`.
    sends: [SendPlan; MAX_SENDS],
    gain: f32,
    pan: f32,
    cached_pan_bits: u32,
    cached_pan_lr: [f32; 2],
    target_gain: f32,
    target_pan: f32,
    scale: f32,
    target_scale: f32,
    pdc_delay: usize,
    max_pdc_delay: usize,
    meter: MeterState,
}

impl Default for RackPlan {
    fn default() -> Self {
        Self {
            rack: None,
            role: RackSlotRole::Inactive,
            source_enabled: true,
            muted: false,
            solo: false,
            output: None,
            chain: [None; MAX_CHAIN_EFFECTS],
            sends: [SendPlan::default(); MAX_SENDS],
            gain: 1.0,
            pan: 0.0,
            cached_pan_bits: 0.0_f32.to_bits(),
            cached_pan_lr: [1.0, 1.0],
            target_gain: 1.0,
            target_pan: 0.0,
            scale: 1.0,
            target_scale: 1.0,
            pdc_delay: 0,
            max_pdc_delay: 0,
            meter: MeterState::default(),
        }
    }
}

impl RackPlan {
    #[inline]
    fn refresh_pan_cache(&mut self) {
        let bits = self.pan.to_bits();
        if bits != self.cached_pan_bits {
            self.cached_pan_bits = bits;
            self.cached_pan_lr = if self.pan == 0.0 {
                [1.0, 1.0]
            } else {
                pan_stereo_balance(self.pan)
            };
        }
    }

    #[inline]
    fn has_smoothers_unsettled(&self) -> bool {
        if self.gain != self.target_gain
            || self.pan != self.target_pan
            || self.scale != self.target_scale
        {
            return true;
        }
        for send in &self.sends {
            if send.target.is_none() {
                break;
            }
            if send.amount != send.target_amount {
                return true;
            }
        }
        false
    }

    #[inline]
    fn chain_quiet(&self, effects: &[EffectSlot]) -> bool {
        for &slot in self.chain.iter().flatten() {
            if let Some(effect) = effects.get(usize::from(slot)) {
                if !effect.is_quiet() {
                    return false;
                }
            }
        }
        true
    }

    #[inline]
    fn output_slot(self) -> Option<usize> {
        self.output.map(usize::from)
    }

    #[inline]
    fn output_rack_index(self) -> Option<usize> {
        self.output_slot().filter(|&slot| slot < MASTER)
    }

    #[inline]
    fn routes_to_master(self) -> bool {
        self.output_slot() == Some(MASTER)
    }
}

macro_rules! dispatch_active_effect {
    (&$eff:expr, $method:ident ( $($arg:expr),* )) => {
        match &$eff {
            ActiveEffect::Delay(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
            ActiveEffect::Reverb(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
            ActiveEffect::Eq(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
            ActiveEffect::Chorus(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
            ActiveEffect::Drive(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
            ActiveEffect::Filter(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
            ActiveEffect::Compressor(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
            ActiveEffect::Limiter(fx) => StereoEffect::$method(fx.as_ref(), $($arg),*),
        }
    };
    (&mut $eff:expr, $method:ident ( $($arg:expr),* )) => {
        match &mut $eff {
            ActiveEffect::Delay(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
            ActiveEffect::Reverb(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
            ActiveEffect::Eq(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
            ActiveEffect::Chorus(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
            ActiveEffect::Drive(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
            ActiveEffect::Filter(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
            ActiveEffect::Compressor(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
            ActiveEffect::Limiter(fx) => StereoEffect::$method(fx.as_mut(), $($arg),*),
        }
    };
}

/// Heap-boxed active stereo insert processor owned by one [`EffectSlot`].
///
/// Unused mixer slots hold `None` (`0` bytes of idle effect buffers across all
/// `MAX_EFFECT_DEVICES` slots). Live additions and kind swaps construct new
/// instances off the real-time thread as [`PreparedEffect`] and retire replaced
/// instances into a pre-sized queue dropped off-RT, guaranteeing strictly zero
/// RT allocations and zero RT drops.
pub(crate) enum ActiveEffect {
    Delay(Box<Delay>),
    Reverb(Box<Reverb>),
    Eq(Box<Eq>),
    Chorus(Box<Chorus>),
    Drive(Box<Drive>),
    Filter(Box<RhythmicFilter>),
    Compressor(Box<Compressor>),
    Limiter(Box<Limiter>),
}

impl ActiveEffect {
    /// Off-RT constructor for a single boxed effect instance at `sample_rate` Hz.
    pub(crate) fn new(tag: EffectKindTag, sample_rate: u32) -> Self {
        let sr = f64::from(sample_rate);
        match tag {
            EffectKindTag::Delay => Self::Delay(Box::new(Delay::new(sr))),
            EffectKindTag::Reverb => Self::Reverb(Box::new(Reverb::new(sr))),
            EffectKindTag::Eq => Self::Eq(Box::new(Eq::new(sr))),
            EffectKindTag::Chorus => Self::Chorus(Box::new(Chorus::new(sr))),
            EffectKindTag::Drive => Self::Drive(Box::new(Drive::new(sr))),
            EffectKindTag::Filter => Self::Filter(Box::new(RhythmicFilter::new(sr))),
            EffectKindTag::Compressor => Self::Compressor(Box::new(Compressor::new(sr))),
            EffectKindTag::Limiter => Self::Limiter(Box::new(Limiter::new(sr))),
        }
    }

    #[inline]
    fn tag(&self) -> EffectKindTag {
        match self {
            Self::Delay(_) => EffectKindTag::Delay,
            Self::Reverb(_) => EffectKindTag::Reverb,
            Self::Eq(_) => EffectKindTag::Eq,
            Self::Chorus(_) => EffectKindTag::Chorus,
            Self::Drive(_) => EffectKindTag::Drive,
            Self::Filter(_) => EffectKindTag::Filter,
            Self::Compressor(_) => EffectKindTag::Compressor,
            Self::Limiter(_) => EffectKindTag::Limiter,
        }
    }

    #[inline]
    fn reset(&mut self) {
        dispatch_active_effect!(&mut *self, reset());
    }

    #[inline]
    fn process_block_with_gr(
        &mut self,
        buf: &mut [[f32; 2]],
        bypassed: bool,
        gr_out: &mut [f32],
    ) -> bool {
        dispatch_active_effect!(&mut *self, process_block_with_gr(buf, bypassed, gr_out))
    }

    #[inline]
    fn latency_frames(&self) -> usize {
        dispatch_active_effect!(&*self, latency_frames())
    }

    #[inline]
    fn gain_reduction_db(&self) -> Option<f32> {
        dispatch_active_effect!(&*self, gain_reduction_db())
    }

    #[inline]
    fn is_quiet(&self, bypassed: bool) -> bool {
        dispatch_active_effect!(&*self, is_quiet(bypassed))
    }

    #[inline]
    fn advance_silent_frames(&mut self, frames: usize, bypassed: bool) {
        dispatch_active_effect!(&mut *self, advance_silent_frames(frames, bypassed));
    }

    fn set_parameters(
        &mut self,
        id: u64,
        kind: EffectKind,
        score: &ScoreWindow,
        clock_pos: f64,
        bpm: f64,
    ) {
        match (self, kind) {
            (Self::Delay(fx), EffectKind::Delay(patch)) => fx.set_parameters(patch, bpm),
            (Self::Reverb(fx), EffectKind::Reverb(patch)) => fx.set_parameters(patch),
            (Self::Eq(fx), EffectKind::Eq(patch)) => fx.set_parameters(patch),
            (Self::Chorus(fx), EffectKind::Chorus(patch)) => fx.set_parameters(patch),
            (Self::Drive(fx), EffectKind::Drive(patch)) => fx.set_parameters(patch),
            (Self::Filter(fx), EffectKind::Filter(patch)) => {
                let compiled = patch
                    .env_node_id
                    .and_then(|_| score.mixer.filter_env_trigger(id))
                    .unwrap_or_else(|| score.mixer.resolve_filter_groove(patch.env_pattern));
                fx.set_parameters_with_clock(patch, compiled, clock_pos, bpm);
            }
            (Self::Compressor(fx), EffectKind::Compressor(patch)) => fx.set_parameters(patch),
            (Self::Limiter(fx), EffectKind::Limiter(patch)) => fx.set_parameters(patch),
            _ => {}
        }
    }
}

/// Control-thread pre-allocated effect awaiting zero-alloc/zero-drop RT handoff
/// in [`MixerEngine::adopt_prepared`].
pub(crate) struct PreparedEffect {
    pub(crate) id: u64,
    pub(crate) tag: EffectKindTag,
    pub(crate) effect: Option<ActiveEffect>,
}

impl PreparedEffect {
    pub(crate) fn new(id: u64, tag: EffectKindTag, sample_rate: u32) -> Self {
        Self {
            id,
            tag,
            effect: Some(ActiveEffect::new(tag, sample_rate)),
        }
    }
}

/// Fixed-capacity heap-boxed retirement sink for evicted [`ActiveEffect`] instances.
///
/// Pre-allocated strictly off the audio thread to `MAX_EFFECT_DEVICES` slots so
/// [`MixerEngine::adopt_prepared`] moves evicted effects off-RT with zero heap
/// allocations and zero audio-thread drops.
pub(crate) struct RetiredEffectSink {
    slots: Box<[Option<ActiveEffect>]>,
    len: usize,
}

impl RetiredEffectSink {
    pub(crate) fn new() -> Self {
        let mut slots = Vec::with_capacity(MAX_EFFECT_DEVICES);
        slots.resize_with(MAX_EFFECT_DEVICES, || None);
        Self {
            slots: slots.into_boxed_slice(),
            len: 0,
        }
    }

    pub(crate) fn empty() -> Self {
        Self {
            slots: Box::new([]),
            len: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Store `effect` for off-RT reclamation without allocating.
    /// Returns `Err(effect)` untouched if every slot is already occupied so the RT
    /// thread never allocates and never drops an effect on the audio callback.
    #[inline]
    pub(crate) fn try_push(&mut self, effect: ActiveEffect) -> Result<(), ActiveEffect> {
        if let Some(slot) = self.slots.get_mut(self.len) {
            *slot = Some(effect);
            self.len += 1;
            Ok(())
        } else {
            Err(effect)
        }
    }
}

struct EffectSlot {
    id: Option<u64>,
    effect: Option<ActiveEffect>,
    bypassed: bool,
    gr_hold: PeakHold,
    render_gr_max_db: f32,
    render_gr_sum_db: f64,
    render_gr_frames: u64,
}

impl EffectSlot {
    fn empty() -> Self {
        Self {
            id: None,
            effect: None,
            bypassed: false,
            gr_hold: PeakHold::new(),
            render_gr_max_db: 0.0,
            render_gr_sum_db: 0.0,
            render_gr_frames: 0,
        }
    }

    #[inline]
    fn tag(&self) -> Option<EffectKindTag> {
        self.effect.as_ref().map(ActiveEffect::tag)
    }

    fn reset(&mut self) {
        if let Some(effect) = self.effect.as_mut() {
            effect.reset();
        }
        self.clear_gr_meters();
    }

    fn clear_gr_meters(&mut self) {
        self.gr_hold.reset();
        self.render_gr_max_db = 0.0;
        self.render_gr_sum_db = 0.0;
        self.render_gr_frames = 0;
    }

    #[inline]
    fn latency_frames(&self) -> usize {
        if self.id.is_some() {
            self.effect.as_ref().map_or(0, ActiveEffect::latency_frames)
        } else {
            0
        }
    }

    fn process_block(
        &mut self,
        buf: &mut [[f32; 2]],
        hold_frames: u32,
        hold_decay: f32,
        gr_scratch: &mut [f32; AUDIO_SUB_BLOCK_FRAMES],
    ) {
        let Some(effect) = self.effect.as_mut() else {
            return;
        };
        let n = buf.len();
        let has_gr = effect.process_block_with_gr(buf, self.bypassed, &mut gr_scratch[..n]);
        if has_gr {
            if self.bypassed {
                self.gr_hold.reset();
            } else {
                for &raw_gr in &gr_scratch[..n] {
                    let gr = if raw_gr.is_finite() {
                        raw_gr.max(0.0)
                    } else {
                        0.0
                    };
                    self.gr_hold
                        .observe(gr, gr, hold_frames, hold_decay, GR_HOLD_ZERO_FLOOR_DB);
                    self.render_gr_max_db = self.render_gr_max_db.max(gr);
                    self.render_gr_sum_db += f64::from(gr);
                    self.render_gr_frames += 1;
                }
            }
        }
    }

    #[inline]
    fn gain_reduction_db(&self) -> f32 {
        if self.bypassed {
            return 0.0;
        }
        self.effect
            .as_ref()
            .and_then(ActiveEffect::gain_reduction_db)
            .unwrap_or(0.0)
    }

    #[inline]
    fn gr_hold_db(&self) -> f32 {
        if self.bypassed {
            0.0
        } else {
            self.gr_hold.value()
        }
    }

    #[inline]
    fn is_quiet(&self) -> bool {
        self.id.is_none()
            || self
                .effect
                .as_ref()
                .is_none_or(|fx| fx.is_quiet(self.bypassed))
    }

    #[inline]
    fn observe_silent_block(&mut self, frames: usize, hold_frames: u32, hold_decay: f32) {
        let Some(effect) = self.effect.as_mut() else {
            return;
        };
        if self.id.is_none() {
            return;
        }
        effect.advance_silent_frames(frames, self.bypassed);
        if self.bypassed {
            return;
        }
        if effect.gain_reduction_db().is_some() {
            if self.gr_hold.value() > 0.0 {
                for _ in 0..frames {
                    self.gr_hold
                        .observe(0.0, 0.0, hold_frames, hold_decay, GR_HOLD_ZERO_FLOOR_DB);
                    if self.gr_hold.value() == 0.0 {
                        break;
                    }
                }
            }
            self.render_gr_frames += frames as u64;
        }
    }
}

/// Maximum concurrent pending PDC-aligned duck triggers per duck state (zero-alloc).
const DUCK_PENDING_CAPACITY: usize = 4;

#[derive(Clone, Copy)]
struct DuckState {
    id: Option<u64>,
    source_lane: u64,
    /// Target channel slot index in `0..MAX_CHANNELS`, or `None` when inactive.
    target: Option<u8>,
    depth: f32,
    recovery_frames: f64,
    elapsed: f64,
    gain: f32,
    pdc_delay: u32,
    pending_delays: [u32; DUCK_PENDING_CAPACITY],
    pending_len: u8,
}

impl Default for DuckState {
    fn default() -> Self {
        Self {
            id: None,
            source_lane: 0,
            target: None,
            depth: 0.0,
            recovery_frames: 1.0,
            elapsed: f64::INFINITY,
            gain: 1.0,
            pdc_delay: 0,
            pending_delays: [0; DUCK_PENDING_CAPACITY],
            pending_len: 0,
        }
    }
}

/// Heap-boxed sub-block scratch buffers owned by [`MixerEngine`] so debug stacks
/// stay compact and block mixing performs strictly zero heap allocations.
struct MixerBlockScratch {
    // Read only slots in scope_mask. Sleeping racks never expose stale buffers.
    post_scopes: Box<[[f32; AUDIO_SUB_BLOCK_FRAMES]]>,
    scope_mask: u32,
    buses: Box<[[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]]>,
    returns: Box<[[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]]>,
    master: [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    work: [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    post_fader: [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    factors: Box<[[f32; AUDIO_SUB_BLOCK_FRAMES]]>,
    gr_scratch: [f32; AUDIO_SUB_BLOCK_FRAMES],
    gain_buf: [f32; AUDIO_SUB_BLOCK_FRAMES],
    scale_buf: [f32; AUDIO_SUB_BLOCK_FRAMES],
    pan_lr_buf: [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    send_amt_buf: [[f32; AUDIO_SUB_BLOCK_FRAMES]; MAX_SENDS],
}

impl MixerBlockScratch {
    fn new_boxed() -> Box<Self> {
        Box::new(Self {
            post_scopes: vec![[0.0; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS].into_boxed_slice(),
            scope_mask: 0,
            buses: vec![[[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS].into_boxed_slice(),
            returns: vec![[[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS].into_boxed_slice(),
            master: [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
            work: [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
            post_fader: [[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
            factors: vec![[1.0; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACK_SLOTS].into_boxed_slice(),
            gr_scratch: [0.0; AUDIO_SUB_BLOCK_FRAMES],
            gain_buf: [0.0; AUDIO_SUB_BLOCK_FRAMES],
            scale_buf: [0.0; AUDIO_SUB_BLOCK_FRAMES],
            pan_lr_buf: [[1.0; 2]; AUDIO_SUB_BLOCK_FRAMES],
            send_amt_buf: [[0.0; AUDIO_SUB_BLOCK_FRAMES]; MAX_SENDS],
        })
    }
}

#[derive(Clone, Copy)]
struct RackModSlot {
    id: u16,
    kind: RackModKind,
    bypassed: bool,
    trigger_lane: Option<u64>,
    clock: PhaseClock,
    rng: XorShift32,
    hold: f64,
    env: ModularEnv,
    gate_remaining_frames: u32,
    env_level: f32,
    output: f32,
}

impl RackModSlot {
    fn empty(sr: f64) -> Self {
        let mut rng = XorShift32::new(0xa511_e9b3);
        let hold = rng.next_bipolar_f64();
        Self {
            id: 0,
            kind: RackModKind::Lfo(LfoModule::default()),
            bypassed: true,
            trigger_lane: None,
            clock: PhaseClock::default(),
            rng,
            hold,
            env: ModularEnv::new_idle(sr, cadence_core::rack::EnvModule::default().to_dsp_params()),
            gate_remaining_frames: 0,
            env_level: 0.0,
            output: 0.0,
        }
    }

    fn seed_for(rack: RackRef, mod_id: u16) -> u32 {
        let rack_bits = rack.id().unwrap_or(0x55aa) as u32;
        rack_bits
            .wrapping_mul(0x9e37_79b9)
            .wrapping_add(u32::from(mod_id).wrapping_mul(SECONDARY_WEYL_SALT_32))
            .wrapping_add(0xa511_e9b3)
    }

    fn reset(&mut self, rack: RackRef, sr: f64) {
        self.clock = PhaseClock::default();
        let mut rng = XorShift32::new(Self::seed_for(rack, self.id));
        self.hold = rng.next_bipolar_f64();
        self.rng = rng;
        self.gate_remaining_frames = 0;
        self.env_level = 0.0;
        if let RackModKind::Env(env_mod) = self.kind {
            self.env = ModularEnv::new_idle(sr, env_mod.to_dsp_params());
        }
        self.refresh_output();
    }

    #[inline]
    fn refresh_output(&mut self) {
        if self.bypassed || self.id == 0 {
            self.output = 0.0;
            return;
        }
        self.output = match self.kind {
            RackModKind::Lfo(lfo) => lfo.eval_sample(self.clock.phase(), self.hold) as f32,
            RackModKind::Env(_) => self.env_level.clamp(0.0, 1.0),
        };
    }

    #[inline]
    fn trigger(&mut self, sr: f64, gate_frames: u32) {
        if self.bypassed || self.id == 0 {
            return;
        }
        match self.kind {
            RackModKind::Env(env_mod) => {
                self.env.retrigger(sr, env_mod.to_dsp_params());
                self.gate_remaining_frames = gate_frames.max(1);
                // Advance 1 sample on zero-delay HoldDecay/fast attack so initial sub-block responds immediately.
                self.env_level = self.env.next(env_mod.sustain).clamp(0.0, 1.0) as f32;
                self.output = self.env_level;
            }
            RackModKind::Lfo(lfo) => {
                if lfo.retrigger {
                    self.clock = PhaseClock::default();
                    self.refresh_output();
                }
            }
        }
    }

    #[inline]
    fn advance(&mut self, frames: usize, sr: f64, bpm: f64) {
        if self.id == 0 || frames == 0 {
            return;
        }
        match self.kind {
            RackModKind::Lfo(lfo) => {
                let wraps = self.clock.advance(frames, lfo.effective_hz(bpm), sr);
                for _ in 0..wraps {
                    self.hold = self.rng.next_bipolar_f64();
                }
            }
            RackModKind::Env(env_mod) => {
                let mut level = f64::from(self.env_level);
                for _ in 0..frames {
                    if self.gate_remaining_frames > 0 {
                        self.gate_remaining_frames -= 1;
                        if self.gate_remaining_frames == 0 {
                            self.env.release();
                        }
                    }
                    level = self.env.next(env_mod.sustain);
                }
                self.env_level = if level.is_finite() {
                    level.clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
            }
        }
        self.refresh_output();
    }
}

#[derive(Clone, Copy)]
struct RackModBank {
    rack: Option<RackRef>,
    mods: [RackModSlot; MAX_RACK_MODULATORS],
    mod_count: usize,
    links: [RackModLink; MAX_RACK_MOD_LINKS],
    link_count: usize,
    base_gain: f32,
    base_pan: f32,
    base_sends: [f32; MAX_SENDS],
}

impl RackModBank {
    fn empty(sr: f64) -> Self {
        Self {
            rack: None,
            mods: [RackModSlot::empty(sr); MAX_RACK_MODULATORS],
            mod_count: 0,
            links: [RackModLink::new(
                0,
                0,
                RackModTarget::Out {
                    param: OutParam::Gain,
                },
                0.0,
            ); MAX_RACK_MOD_LINKS],
            link_count: 0,
            base_gain: 1.0,
            base_pan: 0.0,
            base_sends: [0.0; MAX_SENDS],
        }
    }

    fn outputs(&self) -> [Option<RackModOutput>; MAX_RACK_MODULATORS] {
        let mut outputs = [None; MAX_RACK_MODULATORS];
        for (output, slot) in outputs
            .iter_mut()
            .zip(self.mods.iter().take(self.mod_count))
        {
            if !slot.bypassed {
                *output = RackModOutput::new(slot.id, slot.output);
            }
        }
        outputs
    }

    #[inline]
    fn has_active_links(&self) -> bool {
        self.mod_count > 0 && self.link_count > 0
    }

    #[inline]
    fn targets_out_or_send(&self) -> bool {
        self.links[..self.link_count].iter().any(|l| {
            matches!(
                l.target,
                RackModTarget::Out { .. } | RackModTarget::Send { .. }
            )
        })
    }

    #[inline]
    fn targets_device(&self, device_id: u64) -> bool {
        self.links[..self.link_count].iter().any(
            |l| matches!(l.target, RackModTarget::Effect { device, .. } if device == device_id),
        )
    }

    #[inline]
    fn sum_delta(&self, target: RackModTarget) -> f32 {
        let mut sum = 0.0_f32;
        for link in &self.links[..self.link_count] {
            if link.target != target || link.amount == 0.0 {
                continue;
            }
            if let Some(m) = self.mods[..self.mod_count]
                .iter()
                .find(|m| m.id == link.from_mod && !m.bypassed)
            {
                let d = m.output * link.amount;
                if d.is_finite() {
                    sum += d;
                }
            }
        }
        sum
    }
}

pub(crate) struct MixerEngine {
    racks: Box<[RackPlan]>,
    previous_racks: Box<[RackPlan]>,
    rack_mods: Box<[RackModBank]>,
    previous_rack_mods: Box<[RackModBank]>,
    active_mod_slots: [usize; MAX_RACK_SLOTS],
    active_mod_slot_count: usize,
    effects: Box<[EffectSlot]>,
    pdc_lines: Box<[DelayLine]>,
    pdc_active_frames: [usize; MAX_RACKS],
    scratch: Box<MixerBlockScratch>,
    active_voices: [usize; MAX_RACKS],
    active_voice_count: usize,
    active_returns: [usize; MAX_RACKS],
    active_return_count: usize,
    automated_rack_slots: [usize; MAX_RACK_SLOTS],
    automated_rack_slot_count: usize,
    bus_order: [usize; MAX_RACKS],
    bus_count: usize,
    ducks: Box<[DuckState]>,
    previous_ducks: Box<[DuckState]>,
    active_ducks: [usize; MAX_DUCKS],
    active_duck_count: usize,
    active_effects: [usize; MAX_EFFECT_DEVICES],
    active_effect_count: usize,
    dynamic_effects: [usize; MAX_EFFECT_DEVICES],
    dynamic_effect_count: usize,
    controls_dirty: bool,
    last_bpm: f64,
    total_output_latency: usize,
    sample_rate: f64,
    envelope_smoothing: f32,
    wet_only: bool,
    smoothing: f32,
    meter_decay: f32,
    hold_frames: u32,
    hold_decay: f32,
    #[cfg(test)]
    disable_sleep: bool,
    #[cfg(test)]
    test_sources: Box<[[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]]>,
}

impl MixerEngine {
    pub(crate) fn new(score: &ScoreWindow, sample_rate: u32) -> Box<Self> {
        let sr = f64::from(sample_rate);
        // Accommodate stacked limiters across chained Bus -> Bus -> Master paths without truncating PDC.
        let pdc_cap = limiter_lookahead_frames(sr).saturating_mul(MAX_EFFECT_DEVICES);
        let effects = (0..MAX_EFFECT_DEVICES)
            .map(|_| EffectSlot::empty())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let pdc_lines = (0..MAX_RACKS)
            .map(|_| DelayLine::new(pdc_cap))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let mut mixer = Box::new(Self {
            racks: vec![RackPlan::default(); MAX_RACK_SLOTS].into_boxed_slice(),
            previous_racks: vec![RackPlan::default(); MAX_RACK_SLOTS].into_boxed_slice(),
            rack_mods: vec![RackModBank::empty(sr); MAX_RACK_SLOTS].into_boxed_slice(),
            previous_rack_mods: vec![RackModBank::empty(sr); MAX_RACK_SLOTS].into_boxed_slice(),
            active_mod_slots: [0; MAX_RACK_SLOTS],
            active_mod_slot_count: 0,
            effects,
            pdc_lines,
            pdc_active_frames: [0; MAX_RACKS],
            scratch: MixerBlockScratch::new_boxed(),
            active_voices: [0; MAX_RACKS],
            active_voice_count: 0,
            active_returns: [0; MAX_RACKS],
            active_return_count: 0,
            automated_rack_slots: [0; MAX_RACK_SLOTS],
            automated_rack_slot_count: 0,
            bus_order: [0; MAX_RACKS],
            bus_count: 0,
            ducks: vec![DuckState::default(); MAX_DUCKS].into_boxed_slice(),
            previous_ducks: vec![DuckState::default(); MAX_DUCKS].into_boxed_slice(),
            active_ducks: [0; MAX_DUCKS],
            active_duck_count: 0,
            active_effects: [0; MAX_EFFECT_DEVICES],
            active_effect_count: 0,
            dynamic_effects: [0; MAX_EFFECT_DEVICES],
            dynamic_effect_count: 0,
            controls_dirty: true,
            last_bpm: 0.0,
            total_output_latency: 0,
            sample_rate: sr,
            envelope_smoothing: one_pole_coeff_ms(1.0, sr) as f32,
            wet_only: false,
            smoothing: one_pole_coeff_ms(10.0, sr) as f32,
            meter_decay: one_pole_decay_ms(300.0, sr) as f32,
            hold_frames: (1.5 * sr).round().max(1.0) as u32,
            hold_decay: one_pole_decay_ms(300.0, sr) as f32,
            #[cfg(test)]
            disable_sleep: false,
            #[cfg(test)]
            test_sources: vec![[[0.0; 2]; AUDIO_SUB_BLOCK_FRAMES]; MAX_RACKS].into_boxed_slice(),
        });
        let mut prepared = prepare_effects_for_score(score, sample_rate);
        let mut retired = RetiredEffectSink::empty();
        mixer.adopt_prepared(score, true, &mut prepared, &mut retired);
        mixer
    }

    /// Total cumulative output Plugin Delay Compensation (PDC) latency in frames
    /// (`max_master_in + master_insert_latency`).
    #[inline]
    pub(crate) fn total_output_latency_frames(&self) -> usize {
        self.total_output_latency
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn set_disable_sleep(&mut self, disable: bool) {
        self.disable_sleep = disable;
    }

    #[inline]
    fn sleep_enabled(&self) -> bool {
        #[cfg(test)]
        {
            !self.disable_sleep
        }
        #[cfg(not(test))]
        {
            true
        }
    }

    #[inline]
    fn rack_chain_quiet(&self, slot: usize) -> bool {
        self.sleep_enabled() && self.racks[slot].chain_quiet(&self.effects)
    }

    /// Current Master decayed stereo output peaks (300 ms release, observing the exact
    /// final summed DAC/WAV output including audition preview and software input monitor).
    #[inline]
    pub(crate) fn master_output_peaks(&self) -> [f32; 2] {
        self.racks[MASTER].meter.output
    }

    /// Number of effect slots that currently own a live boxed [`ActiveEffect`].
    #[cfg(test)]
    pub(crate) fn allocated_effect_count(&self) -> usize {
        self.effects.iter().filter(|s| s.effect.is_some()).count()
    }

    #[cfg(test)]
    pub(crate) fn adopt(&mut self, score: &ScoreWindow, boundary: bool) {
        let evicting = self.effects.iter().any(|slot| {
            slot.id.is_some_and(|id| {
                !score
                    .all_effects()
                    .any(|d| d.id == id && slot.tag() == Some(d.kind.tag()))
            })
        });
        let mut retired = if evicting {
            RetiredEffectSink::new()
        } else {
            RetiredEffectSink::empty()
        };
        self.adopt_prepared(score, boundary, &mut [], &mut retired);
    }

    /// Zero-alloc, zero-drop RT adoption of a new `ScoreWindow`: keeps unchanged
    /// live effects in place, moves newly prepared [`ActiveEffect`] instances out of
    /// `prepared`, and moves evicted instances into fixed-capacity `retired` for off-RT
    /// deallocation.
    pub(crate) fn adopt_prepared(
        &mut self,
        score: &ScoreWindow,
        boundary: bool,
        prepared: &mut [PreparedEffect],
        retired: &mut RetiredEffectSink,
    ) {
        let mut wanted = [(None::<u64>, EffectKindTag::Eq); MAX_EFFECT_DEVICES];
        let mut wanted_count = 0usize;
        for device in score.all_effects().take(MAX_EFFECT_DEVICES) {
            wanted[wanted_count] = (Some(device.id), device.kind.tag());
            wanted_count += 1;
        }

        // Pass 1: keep live matching `(id, tag)` slots unless a freshly prepared
        // replacement is provided (resetting on boundary), and retire removed,
        // re-typed, or freshly replaced slots.
        for slot in self.effects.iter_mut() {
            let Some(id) = slot.id else {
                continue;
            };
            let matches_wanted = wanted[..wanted_count]
                .iter()
                .any(|&(wid, wtag)| wid == Some(id) && slot.tag() == Some(wtag));
            let has_fresh_replacement = slot.tag().is_some_and(|tag| {
                prepared
                    .iter()
                    .any(|p| p.id == id && p.tag == tag && p.effect.is_some())
            });
            if matches_wanted && !has_fresh_replacement {
                if boundary {
                    slot.reset();
                }
            } else {
                if let Some(old) = slot.effect.take() {
                    if let Err(kept) = retired.try_push(old) {
                        // Retirement sink is full (e.g. uncollected prior publication): keep
                        // the existing effect in place rather than allocating or dropping on RT.
                        slot.effect = Some(kept);
                        continue;
                    }
                }
                slot.id = None;
                slot.bypassed = false;
                slot.clear_gr_meters();
            }
        }

        // Pass 2: install newly added, kind-swapped, or freshly replaced effects from `prepared`.
        for &(id_opt, tag) in &wanted[..wanted_count] {
            let Some(id) = id_opt else {
                continue;
            };
            if self.effects.iter().any(|slot| slot.id == Some(id)) {
                continue;
            }
            let Some(prep) = prepared
                .iter_mut()
                .find(|p| p.id == id && p.tag == tag && p.effect.is_some())
            else {
                continue;
            };
            let Some(idx) = self.effects.iter().position(|s| s.id.is_none()) else {
                break;
            };
            let slot = &mut self.effects[idx];
            slot.id = Some(id);
            slot.effect = prep.effect.take();
            slot.bypassed = false;
            slot.clear_gr_meters();
        }

        std::mem::swap(&mut self.racks, &mut self.previous_racks);
        self.racks.fill(RackPlan::default());
        let flags = &score.mixer.flags;
        let visible_racks = &score.racks[..score.racks.len().min(MAX_RACKS)];
        let rack_slot = |id: u64| {
            visible_racks
                .iter()
                .position(|sr| sr.rack.id == id)
                .unwrap_or(MASTER)
        };
        let source_solo = visible_racks.iter().any(|sr| {
            sr.rack.role() != RackRole::Return && flags.rack_solo(RackRef::Rack(sr.rack.id))
        });

        // Slots 0..MAX_RACKS map 1:1 to `score.racks`, and slot MASTER maps to `score.master`.
        for (slot, sr) in visible_racks.iter().enumerate() {
            let rref = RackRef::Rack(sr.rack.id);
            let role = match sr.rack.role() {
                RackRole::Voice => RackSlotRole::Voice,
                RackRole::Bus => RackSlotRole::Bus,
                RackRole::Return => RackSlotRole::Return,
                RackRole::Master => RackSlotRole::Master,
            };
            if let Some(mut plan) = Self::build_rack_plan(
                score,
                &self.effects,
                rref,
                role,
                &self.previous_racks,
                boundary,
            ) {
                plan.output = Some(match sr.rack.out.output {
                    RackRef::Rack(id) => {
                        let target = rack_slot(id);
                        if target == slot {
                            MASTER as u8
                        } else {
                            target as u8
                        }
                    }
                    RackRef::Master => MASTER as u8,
                });
                self.racks[slot] = plan;
            }
        }
        if let Some(plan) = Self::build_rack_plan(
            score,
            &self.effects,
            RackRef::Master,
            RackSlotRole::Master,
            &self.previous_racks,
            boundary,
        ) {
            self.racks[MASTER] = plan;
        }

        // Compute topological ordering for Bus Racks so chained buses (Bus A -> Bus B)
        // always sum in causal order with zero allocation and cycle-safe fallback.
        let rack_count = visible_racks.len();
        let mut bus_in_degree = [0usize; MAX_RACKS];
        let mut is_bus = [false; MAX_RACKS];
        let mut total_buses = 0usize;
        for (slot, flag) in is_bus.iter_mut().enumerate().take(rack_count) {
            if self.racks[slot].role == RackSlotRole::Bus {
                *flag = true;
                total_buses += 1;
            }
        }
        for (slot, &flag) in is_bus.iter().enumerate().take(rack_count) {
            if !flag {
                continue;
            }
            if let Some(target_idx) = self.racks[slot].output_rack_index() {
                if target_idx < MAX_RACKS && is_bus[target_idx] {
                    bus_in_degree[target_idx] += 1;
                }
            }
        }
        let mut visited = [false; MAX_RACKS];
        self.bus_count = 0;
        for _ in 0..total_buses {
            let next = (0..rack_count)
                .find(|&idx| is_bus[idx] && !visited[idx] && bus_in_degree[idx] == 0)
                .or_else(|| (0..rack_count).find(|&idx| is_bus[idx] && !visited[idx]));
            let Some(idx) = next else {
                break;
            };
            visited[idx] = true;
            self.bus_order[self.bus_count] = idx;
            self.bus_count += 1;
            if let Some(target_idx) = self.racks[idx].output_rack_index() {
                if target_idx < MAX_RACKS && is_bus[target_idx] {
                    bus_in_degree[target_idx] = bus_in_degree[target_idx].saturating_sub(1);
                }
            }
        }

        // Compute ancestor-aware mute/solo `source_enabled` for Voice and Bus Racks.
        let mut bus_has_solo_descendant = [false; MAX_RACKS];
        for slot in 0..rack_count {
            let plan = self.racks[slot];
            if !plan.role.is_bus_source() || !plan.solo {
                continue;
            }
            let mut cur = plan.output_slot();
            for _ in 0..MAX_RACKS {
                let Some(cur_slot) = cur.filter(|&s| s < MASTER) else {
                    break;
                };
                if self.racks[cur_slot].role != RackSlotRole::Bus {
                    break;
                }
                bus_has_solo_descendant[cur_slot] = true;
                cur = self.racks[cur_slot].output_slot();
            }
        }
        for (slot, &has_solo_desc) in bus_has_solo_descendant.iter().enumerate().take(rack_count) {
            let plan = self.racks[slot];
            if !plan.role.is_bus_source() {
                continue;
            }
            let mut ancestor_muted = false;
            let mut ancestor_solo = false;
            let mut cur = plan.output_slot();
            for _ in 0..MAX_RACKS {
                let Some(cur_slot) = cur.filter(|&s| s < MASTER) else {
                    break;
                };
                if self.racks[cur_slot].role != RackSlotRole::Bus {
                    break;
                }
                ancestor_muted |= self.racks[cur_slot].muted;
                ancestor_solo |= self.racks[cur_slot].solo;
                cur = self.racks[cur_slot].output_slot();
            }
            let solo_ok = !source_solo
                || plan.solo
                || ancestor_solo
                || (plan.role == RackSlotRole::Bus && has_solo_desc);
            self.racks[slot].source_enabled = !plan.muted && !ancestor_muted && solo_ok;
        }

        // Compute parallel-path Plugin Delay Compensation (PDC) so Limiters on Voice/Bus/Return
        // Racks align phase-accurately without comb filtering. When no non-Master Limiter exists,
        // every `pdc_delay` is 0 (zero extra latency, zero DelayLine overhead).
        let mut chain_lat = [0usize; MAX_RACKS];
        let mut branch_lat = [0usize; MAX_RACKS];
        for slot in 0..rack_count {
            let plan = self.racks[slot];
            let mut lat = 0usize;
            for &eff_slot in plan.chain.iter().flatten() {
                if let Some(effect) = self.effects.get(usize::from(eff_slot)) {
                    lat = lat.saturating_add(effect.latency_frames());
                }
            }
            chain_lat[slot] = lat;
            if plan.role == RackSlotRole::Voice {
                branch_lat[slot] = lat;
            }
        }
        let bus_order = self.bus_order;
        for &b_slot in bus_order.iter().take(self.bus_count) {
            let mut max_in = 0usize;
            for (c_slot, &lat) in branch_lat.iter().enumerate().take(rack_count) {
                let plan = self.racks[c_slot];
                if plan.role.is_bus_source() && plan.output_slot() == Some(b_slot) {
                    max_in = max_in.max(lat);
                }
            }
            for (c_slot, &lat) in branch_lat.iter().enumerate().take(rack_count) {
                let plan = self.racks[c_slot];
                if plan.role.is_bus_source() && plan.output_slot() == Some(b_slot) {
                    self.racks[c_slot].pdc_delay = max_in.saturating_sub(lat);
                }
            }
            branch_lat[b_slot] = max_in.saturating_add(chain_lat[b_slot]);
        }
        let mut return_max_send = [0usize; MAX_RACKS];
        for r_slot in 0..rack_count {
            if self.racks[r_slot].role != RackSlotRole::Return {
                continue;
            }
            let r_tag = Some(r_slot as u8);
            let mut max_send = 0usize;
            for (c_slot, &lat) in branch_lat.iter().enumerate().take(rack_count) {
                let plan = self.racks[c_slot];
                if plan.role.is_bus_source() && plan.sends.iter().any(|s| s.target == r_tag) {
                    max_send = max_send.max(lat);
                }
            }
            return_max_send[r_slot] = max_send;
            for (c_slot, &lat) in branch_lat.iter().enumerate().take(rack_count) {
                if !self.racks[c_slot].role.is_bus_source() {
                    continue;
                }
                let max_cap = self.pdc_lines[c_slot].capacity();
                for send in &mut self.racks[c_slot].sends {
                    if send.target == r_tag {
                        send.pdc_delay = return_max_send[r_slot].saturating_sub(lat).min(max_cap);
                    }
                }
            }
            branch_lat[r_slot] = return_max_send[r_slot].saturating_add(chain_lat[r_slot]);
        }
        let mut max_master_in = 0usize;
        for (c_slot, &lat) in branch_lat.iter().enumerate().take(rack_count) {
            let plan = self.racks[c_slot];
            if plan.role == RackSlotRole::Return
                || (plan.role.is_bus_source() && plan.routes_to_master())
            {
                max_master_in = max_master_in.max(lat);
            }
        }
        for (c_slot, &lat) in branch_lat.iter().enumerate().take(rack_count) {
            let plan = self.racks[c_slot];
            if plan.role == RackSlotRole::Return
                || (plan.role.is_bus_source() && plan.routes_to_master())
            {
                self.racks[c_slot].pdc_delay = max_master_in.saturating_sub(lat);
            }
            let max_cap = self.pdc_lines[c_slot].capacity();
            self.racks[c_slot].pdc_delay = self.racks[c_slot].pdc_delay.min(max_cap);
            let mut max_pdc = self.racks[c_slot].pdc_delay;
            for send in &self.racks[c_slot].sends {
                if send.target.is_some() {
                    max_pdc = max_pdc.max(send.pdc_delay);
                }
            }
            self.racks[c_slot].max_pdc_delay = max_pdc;
            let slot_changed = self.previous_racks[c_slot].rack != self.racks[c_slot].rack;
            if boundary || slot_changed || max_pdc == 0 {
                self.pdc_lines[c_slot].reset();
                self.pdc_active_frames[c_slot] = 0;
            } else if max_pdc > self.previous_racks[c_slot].max_pdc_delay {
                // Conservatively drain existing PDC history when delay grows without a reset.
                self.pdc_active_frames[c_slot] = self.pdc_active_frames[c_slot].max(max_pdc);
            }
        }
        for (c_slot, line) in self.pdc_lines.iter_mut().enumerate().skip(rack_count) {
            line.reset();
            self.pdc_active_frames[c_slot] = 0;
        }
        let mut master_chain_lat = 0usize;
        for &eff_slot in self.racks[MASTER].chain.iter().flatten() {
            if let Some(effect) = self.effects.get(usize::from(eff_slot)) {
                master_chain_lat = master_chain_lat.saturating_add(effect.latency_frames());
            }
        }
        self.total_output_latency = max_master_in.saturating_add(master_chain_lat);

        std::mem::swap(&mut self.ducks, &mut self.previous_ducks);
        self.ducks.fill(DuckState::default());
        self.active_duck_count = 0;
        for (index, definition) in score.mixer.ducks.iter().take(MAX_DUCKS).enumerate() {
            let Some(target) = self
                .racks
                .iter()
                .position(|p| p.rack == Some(definition.target))
            else {
                continue;
            };
            let pdc_delay = if target == MASTER {
                self.total_output_latency
            } else {
                branch_lat[target]
            };
            let mut state = DuckState {
                id: Some(definition.id),
                source_lane: definition.source_lane,
                target: Some(target as u8),
                depth: definition.depth,
                recovery_frames: (f64::from(definition.recovery_ms) * 0.001 * self.sample_rate)
                    .max(1.0),
                pdc_delay: pdc_delay.min(u32::MAX as usize) as u32,
                ..DuckState::default()
            };
            if !boundary {
                if let Some(old) = self.previous_ducks.iter().find(|e| e.id == state.id) {
                    state.elapsed = old.elapsed;
                    state.gain = old.gain;
                    state.pending_delays = old.pending_delays;
                    state.pending_len = old.pending_len;
                }
            }
            self.ducks[index] = state;
            self.active_ducks[self.active_duck_count] = index;
            self.active_duck_count += 1;
        }

        // Populate per-rack control-rate modulator banks (`Lfo` / `Env`) preserving live phase/env
        // state across non-boundary edits with zero heap allocation.
        std::mem::swap(&mut self.rack_mods, &mut self.previous_rack_mods);
        let sr = self.sample_rate;
        self.active_mod_slot_count = 0;
        for slot in 0..MAX_RACK_SLOTS {
            let rack_ref = self.racks[slot].rack;
            let mut bank = RackModBank::empty(sr);
            if let Some(rref) = rack_ref {
                if let Some(rack) = score.rack_ref(rref) {
                    bank.rack = Some(rref);
                    bank.base_gain = rack.out.gain;
                    bank.base_pan = rack.out.pan;
                    for (s_idx, send) in self.racks[slot].sends.iter().enumerate() {
                        if send.target.is_none() {
                            break;
                        }
                        bank.base_sends[s_idx] = send.target_amount;
                    }
                    let old_bank = if !boundary {
                        self.previous_rack_mods
                            .iter()
                            .find(|b| b.rack == Some(rref))
                    } else {
                        None
                    };
                    for m in rack.modulators.iter().take(MAX_RACK_MODULATORS) {
                        let mut mslot = RackModSlot::empty(sr);
                        mslot.id = m.id;
                        mslot.kind = m.kind;
                        mslot.bypassed = m.bypassed;
                        mslot.trigger_lane = m.trigger_lane;
                        let preserved = old_bank.and_then(|ob| {
                            ob.mods[..ob.mod_count]
                                .iter()
                                .find(|om| om.id == m.id && om.kind.tag() == m.kind.tag())
                        });
                        if let Some(old) = preserved {
                            mslot.clock = old.clock;
                            mslot.rng = old.rng;
                            mslot.hold = old.hold;
                            mslot.env = old.env;
                            mslot.gate_remaining_frames = old.gate_remaining_frames;
                            mslot.env_level = old.env_level;
                            mslot.refresh_output();
                        } else {
                            mslot.reset(rref, sr);
                        }
                        bank.mods[bank.mod_count] = mslot;
                        bank.mod_count += 1;
                    }
                    for &link in rack.mod_links.iter().take(MAX_RACK_MOD_LINKS) {
                        bank.links[bank.link_count] = link;
                        bank.link_count += 1;
                    }
                }
            }
            let has_mods = bank.mod_count > 0;
            self.rack_mods[slot] = bank;
            if has_mods {
                self.active_mod_slots[self.active_mod_slot_count] = slot;
                self.active_mod_slot_count += 1;
            }
        }

        // Pre-build dense active Voice, Return, automation, and effect index lists so
        // real-time processing and control updates never scan unused fixed-capacity slots.
        self.active_voice_count = 0;
        self.active_return_count = 0;
        self.automated_rack_slot_count = 0;
        for slot in 0..rack_count {
            match self.racks[slot].role {
                RackSlotRole::Voice => {
                    self.active_voices[self.active_voice_count] = slot;
                    self.active_voice_count += 1;
                }
                RackSlotRole::Return => {
                    self.active_returns[self.active_return_count] = slot;
                    self.active_return_count += 1;
                }
                _ => {}
            }
            if Self::rack_has_automation(&self.racks[slot], score)
                || self.rack_mods[slot].targets_out_or_send()
            {
                self.automated_rack_slots[self.automated_rack_slot_count] = slot;
                self.automated_rack_slot_count += 1;
            }
        }
        if Self::rack_has_automation(&self.racks[MASTER], score)
            || self.rack_mods[MASTER].targets_out_or_send()
        {
            self.automated_rack_slots[self.automated_rack_slot_count] = MASTER;
            self.automated_rack_slot_count += 1;
        }

        self.active_effect_count = 0;
        self.dynamic_effect_count = 0;
        for (slot_idx, slot) in self.effects.iter().enumerate() {
            let Some(id) = slot.id else {
                continue;
            };
            self.active_effects[self.active_effect_count] = slot_idx;
            self.active_effect_count += 1;
            let modulated_by_rack = self.active_mod_slots[..self.active_mod_slot_count]
                .iter()
                .any(|&ms| self.rack_mods[ms].targets_device(id));
            let is_dynamic = modulated_by_rack
                || score.find_device(id).is_some_and(|(_, device)| {
                    matches!(device.kind, EffectKind::Filter(_))
                        || device.params().iter().any(|&param| {
                            score.has_mixer_automation(MixerParamTarget::Device {
                                device_id: id,
                                param,
                            })
                        })
                });
            if is_dynamic {
                self.dynamic_effects[self.dynamic_effect_count] = slot_idx;
                self.dynamic_effect_count += 1;
            }
        }
        self.controls_dirty = true;

        // Ignore muted returns when deciding whether soloed returns isolate wet-only monitoring.
        self.wet_only = visible_racks.iter().any(|sr| {
            let rref = RackRef::Rack(sr.rack.id);
            sr.rack.role() == RackRole::Return && flags.rack_solo(rref) && !flags.rack_muted(rref)
        });
    }

    fn rack_has_automation(plan: &RackPlan, score: &ScoreWindow) -> bool {
        let Some(rack) = plan.rack else {
            return false;
        };
        if score.has_mixer_automation(MixerParamTarget::Out {
            rack,
            param: OutParam::Gain,
        }) || score.has_mixer_automation(MixerParamTarget::Out {
            rack,
            param: OutParam::Pan,
        }) || score.has_mixer_automation(CompiledMixerTarget::OutGainScale { rack })
        {
            return true;
        }
        for send in &plan.sends {
            if send.target.is_none() {
                break;
            }
            if score.has_mixer_automation(MixerParamTarget::Send {
                rack,
                target: send.target_rack_id,
            }) {
                return true;
            }
        }
        false
    }

    fn build_rack_plan(
        score: &ScoreWindow,
        effects: &[EffectSlot],
        rack: RackRef,
        role: RackSlotRole,
        previous: &[RackPlan],
        boundary: bool,
    ) -> Option<RackPlan> {
        let r = score.rack_ref(rack)?;
        let out = &r.out;
        let chain = r.chain.as_slice();
        let sends_slice = out.sends.as_slice();
        let muted = score.mixer.flags.rack_muted(rack);
        let solo = score.mixer.flags.rack_solo(rack);
        let mut plan = RackPlan {
            rack: Some(rack),
            role,
            gain: out.gain,
            pan: out.pan,
            target_gain: out.gain,
            target_pan: out.pan,
            muted,
            solo,
            ..RackPlan::default()
        };
        let old_plan = if !boundary {
            previous.iter().find(|old| old.rack == Some(rack))
        } else {
            None
        };
        if let Some(old) = old_plan {
            plan.gain = old.gain;
            plan.pan = old.pan;
            plan.meter = old.meter;
            plan.scale = old.scale;
        }
        plan.refresh_pan_cache();
        let mut chain_count = 0usize;
        for device in chain.iter().take(MAX_CHAIN_EFFECTS) {
            if let Some(slot) = effects.iter().position(|slot| slot.id == Some(device.id)) {
                if chain_count < MAX_CHAIN_EFFECTS {
                    plan.chain[chain_count] = Some(slot as u8);
                    chain_count += 1;
                }
            }
        }
        let visible_racks = &score.racks[..score.racks.len().min(MAX_RACKS)];
        let mut send_count = 0usize;
        for send in sends_slice {
            if send_count >= MAX_SENDS {
                break;
            }
            if let Some(target) = visible_racks
                .iter()
                .position(|sr| sr.rack.id == send.target && sr.rack.role() == RackRole::Return)
            {
                let target_tag = Some(target as u8);
                let prev_amount = old_plan
                    .and_then(|old| {
                        old.sends
                            .iter()
                            .find(|s| s.target == target_tag)
                            .map(|s| s.amount)
                    })
                    .unwrap_or(send.amount);
                plan.sends[send_count] = SendPlan {
                    target: target_tag,
                    target_rack_id: send.target,
                    amount: prev_amount,
                    target_amount: send.amount,
                    pdc_delay: 0,
                };
                send_count += 1;
            }
        }
        Some(plan)
    }

    /// True when audio routed from Voice Rack slot `rack_idx` reaches `Master` audibly
    /// (neither `Master`, the Voice Rack itself, nor any intermediate `Bus` Rack is muted,
    /// non-soloed, or fader-zeroed, and mixer is not in Return-only solo mode).
    pub(crate) fn is_rack_audible(&self, rack_idx: usize) -> bool {
        if self.wet_only || self.racks[MASTER].muted || self.racks[MASTER].target_gain <= 1e-6 {
            return false;
        }
        if rack_idx >= MAX_RACKS || self.racks[rack_idx].role != RackSlotRole::Voice {
            return false;
        }
        let mut cur = Some(rack_idx);
        for _ in 0..MAX_RACK_SLOTS {
            let Some(slot) = cur else {
                return false;
            };
            if slot == MASTER {
                return true;
            }
            let Some(plan) = self.racks.get(slot) else {
                return false;
            };
            if !plan.source_enabled || plan.muted || plan.target_gain <= 1e-6 {
                return false;
            }
            cur = plan.output_slot();
        }
        false
    }

    /// Snap all Rack output strip, send, and effect smoothers immediately to their current targets
    /// (eliminates startup slew when starting a mid-song render at `start_step > 0`).
    pub(crate) fn snap_smoothers(&mut self) {
        for plan in &mut self.racks {
            plan.gain = plan.target_gain;
            plan.pan = plan.target_pan;
            plan.refresh_pan_cache();
            plan.scale = plan.target_scale;
            for send in &mut plan.sends {
                if send.target.is_some() {
                    send.amount = send.target_amount;
                }
            }
        }
        for slot in self.effects.iter_mut() {
            if slot.id.is_some() {
                slot.reset();
            }
        }
    }

    pub(crate) fn update_controls(
        &mut self,
        score: &ScoreWindow,
        auto_pos: f64,
        clock_pos: f64,
        bpm: f64,
    ) {
        // 1. Refresh rack-level modulator params/links (applying any RackMod/RackModLink automation).
        let mod_slots = self.active_mod_slots;
        for &slot in &mod_slots[..self.active_mod_slot_count] {
            let bank = &mut self.rack_mods[slot];
            let Some(rack_ref) = bank.rack else {
                continue;
            };
            let Some(rack_def) = score.rack_ref(rack_ref) else {
                continue;
            };
            for mslot in &mut bank.mods[..bank.mod_count] {
                if let Some(mdef) = rack_def.modulator(mslot.id) {
                    let mut kind = mdef.kind;
                    for &param in kind.params() {
                        let target = MixerParamTarget::RackMod {
                            rack: rack_ref,
                            modulator: mslot.id,
                            param,
                        };
                        if score.has_mixer_automation(target) {
                            let val = score.resolve_mixer_param(target, auto_pos);
                            let _ = kind.write_normalized(param, val);
                        }
                    }
                    mslot.kind = kind;
                    mslot.bypassed = mdef.bypassed;
                }
                mslot.refresh_output();
            }
            for link in &mut bank.links[..bank.link_count] {
                let target = MixerParamTarget::RackModLink {
                    rack: rack_ref,
                    link: link.id,
                };
                if score.has_mixer_automation(target) {
                    let val = score.resolve_mixer_param(target, auto_pos);
                    link.amount = RackModLink::denormalize_amount(val);
                } else if let Some(ldef) = rack_def.mod_link(link.id) {
                    link.amount = ldef.amount;
                }
            }
        }

        // 2. Apply Out strip & Send automation + rack-level modulation offsets.
        let auto_slots = self.automated_rack_slots;
        for &slot in &auto_slots[..self.automated_rack_slot_count] {
            let plan = &mut self.racks[slot];
            let Some(rack) = plan.rack else {
                continue;
            };
            let bank = &self.rack_mods[slot];
            let has_mod = bank.has_active_links();
            let gain_target = MixerParamTarget::Out {
                rack,
                param: OutParam::Gain,
            };
            let gain_delta = if has_mod {
                bank.sum_delta(RackModTarget::Out {
                    param: OutParam::Gain,
                })
            } else {
                0.0
            };
            if score.has_mixer_automation(gain_target) {
                let norm =
                    (score.resolve_mixer_param(gain_target, auto_pos) + gain_delta).clamp(0.0, 1.0);
                plan.target_gain = OutParam::Gain.denormalize(norm);
            } else if has_mod {
                let base_norm = OutParam::Gain.normalize(bank.base_gain);
                plan.target_gain =
                    OutParam::Gain.denormalize((base_norm + gain_delta).clamp(0.0, 1.0));
            }
            let pan_target = MixerParamTarget::Out {
                rack,
                param: OutParam::Pan,
            };
            let pan_delta = if has_mod {
                bank.sum_delta(RackModTarget::Out {
                    param: OutParam::Pan,
                })
            } else {
                0.0
            };
            if score.has_mixer_automation(pan_target) {
                let norm =
                    (score.resolve_mixer_param(pan_target, auto_pos) + pan_delta).clamp(0.0, 1.0);
                plan.target_pan = OutParam::Pan.denormalize(norm);
            } else if has_mod {
                let base_norm = OutParam::Pan.normalize(bank.base_pan);
                plan.target_pan =
                    OutParam::Pan.denormalize((base_norm + pan_delta).clamp(0.0, 1.0));
            }
            let scale_target = CompiledMixerTarget::OutGainScale { rack };
            if score.has_mixer_automation(scale_target) {
                plan.target_scale = score.resolve_mixer_param(scale_target, auto_pos);
            }
            for (s_idx, send) in plan.sends.iter_mut().enumerate() {
                if send.target.is_none() {
                    break;
                }
                let send_target = MixerParamTarget::Send {
                    rack,
                    target: send.target_rack_id,
                };
                let send_delta = if has_mod {
                    bank.sum_delta(RackModTarget::Send {
                        target: send.target_rack_id,
                    })
                } else {
                    0.0
                };
                if score.has_mixer_automation(send_target) {
                    send.target_amount = (score.resolve_mixer_param(send_target, auto_pos)
                        + send_delta)
                        .clamp(0.0, 1.0);
                } else if has_mod {
                    send.target_amount = (bank.base_sends[s_idx] + send_delta).clamp(0.0, 1.0);
                }
            }
        }

        let bpm_changed = (bpm - self.last_bpm).abs() > 1e-9 || !self.last_bpm.is_finite();
        if bpm_changed {
            self.last_bpm = bpm;
        }
        let (effect_indices, effect_count) = if self.controls_dirty || bpm_changed {
            self.controls_dirty = false;
            (self.active_effects, self.active_effect_count)
        } else {
            (self.dynamic_effects, self.dynamic_effect_count)
        };
        for &slot_idx in &effect_indices[..effect_count] {
            let slot = &mut self.effects[slot_idx];
            let Some(id) = slot.id else {
                continue;
            };
            let Some((owner_rack, device)) = score.find_device(id) else {
                continue;
            };
            let mod_bank = self.active_mod_slots[..self.active_mod_slot_count]
                .iter()
                .find_map(|&ms| {
                    let b = &self.rack_mods[ms];
                    (b.rack == Some(owner_rack) && b.has_active_links()).then_some(b)
                });
            let mut kind = device.kind;
            for &param in device.params() {
                let target = MixerParamTarget::Device {
                    device_id: id,
                    param,
                };
                let delta = mod_bank
                    .map(|b| b.sum_delta(RackModTarget::Effect { device: id, param }))
                    .unwrap_or(0.0);
                if score.has_mixer_automation(target) {
                    let value =
                        (score.resolve_mixer_param(target, auto_pos) + delta).clamp(0.0, 1.0);
                    param.write_kind(&mut kind, value);
                } else if delta != 0.0 {
                    if let Some(base_norm) = device.read_normalized(param) {
                        param.write_kind(&mut kind, (base_norm + delta).clamp(0.0, 1.0));
                    }
                }
            }
            if let Some(effect) = slot.effect.as_mut() {
                effect.set_parameters(id, kind, score, clock_pos, bpm);
            }
            slot.bypassed = device.bypassed;
            if slot.bypassed {
                slot.gr_hold.reset();
            }
        }
    }

    pub(crate) fn reset(&mut self) {
        for effect in self.effects.iter_mut() {
            effect.reset();
        }
        for line in self.pdc_lines.iter_mut() {
            line.reset();
        }
        self.pdc_active_frames.fill(0);
        for duck in &mut self.ducks {
            duck.elapsed = f64::INFINITY;
            duck.gain = 1.0;
            duck.pending_delays = [0; DUCK_PENDING_CAPACITY];
            duck.pending_len = 0;
        }
        let sr = self.sample_rate;
        let mod_slots = self.active_mod_slots;
        for &slot in &mod_slots[..self.active_mod_slot_count] {
            let bank = &mut self.rack_mods[slot];
            if let Some(rref) = bank.rack {
                for mslot in &mut bank.mods[..bank.mod_count] {
                    mslot.reset(rref, sr);
                }
            }
        }
        self.clear_meters(None);
    }

    pub(crate) fn clear_meters(&mut self, rack: Option<RackRef>) {
        for plan in &mut self.racks {
            if rack.is_none() || plan.rack == rack {
                plan.meter = MeterState::default();
                if rack.is_some() {
                    for &slot in plan.chain.iter().flatten() {
                        if let Some(effect) = self.effects.get_mut(usize::from(slot)) {
                            effect.clear_gr_meters();
                        }
                    }
                }
            }
        }
        if rack.is_none() {
            for effect in self.effects.iter_mut() {
                effect.clear_gr_meters();
            }
        }
    }

    pub(crate) fn meters(&self) -> impl Iterator<Item = RackMeter> + '_ {
        self.racks
            .iter()
            .zip(self.rack_mods.iter())
            .filter_map(|(plan, bank)| {
                plan.rack.map(|rack| RackMeter {
                    rack,
                    modulators: bank.outputs(),
                    input_peak: plan.meter.input,
                    input_peak_hold: [
                        plan.meter.input_hold[0].value(),
                        plan.meter.input_hold[1].value(),
                    ],
                    output_peak: plan.meter.output,
                    output_peak_hold: [
                        plan.meter.output_hold[0].value(),
                        plan.meter.output_hold[1].value(),
                    ],
                    output_rms: plan.meter.output_rms(),
                    stereo_correlation: plan.meter.stereo_correlation(),
                    hot: plan.meter.hot,
                    clipped: plan.meter.clipped(rack),
                })
            })
    }

    /// Session-wide exact maxima for offline `RenderReport` (never loses peaks to 1.5s hold decay).
    pub(crate) fn render_rack_meters(&self) -> impl Iterator<Item = (RackMeter, bool)> + '_ {
        self.racks
            .iter()
            .zip(self.rack_mods.iter())
            .filter_map(|(plan, bank)| {
                plan.rack.map(|rack| {
                    (
                        RackMeter {
                            rack,
                            modulators: bank.outputs(),
                            input_peak: plan.meter.input,
                            input_peak_hold: plan.meter.input_max,
                            output_peak: plan.meter.output,
                            output_peak_hold: plan.meter.output_max,
                            output_rms: plan.meter.render_output_rms(),
                            stereo_correlation: plan.meter.render_stereo_correlation(),
                            hot: plan.meter.hot,
                            clipped: plan.meter.clipped(rack),
                        },
                        plan.meter.non_finite,
                    )
                })
            })
    }

    pub(crate) fn effect_meters(&self) -> impl Iterator<Item = EffectMeter> + '_ {
        self.active_effects[..self.active_effect_count]
            .iter()
            .filter_map(|&idx| {
                let slot = &self.effects[idx];
                slot.id.map(|device_id| EffectMeter {
                    device_id,
                    gain_reduction_db: slot.gain_reduction_db(),
                    gr_hold_db: slot.gr_hold_db(),
                })
            })
    }

    /// Session-wide dynamics gain reduction stats `(device_id, max_gr_db, avg_gr_db)` for active
    /// insert devices that report gain reduction via [`StereoEffect::gain_reduction_db`].
    pub(crate) fn render_effect_stats(&self) -> impl Iterator<Item = (u64, f32, f32)> + '_ {
        self.active_effects[..self.active_effect_count]
            .iter()
            .filter_map(|&idx| {
                let slot = &self.effects[idx];
                let id = slot.id?;
                slot.effect.as_ref()?.gain_reduction_db()?;
                if slot.bypassed && slot.render_gr_frames == 0 {
                    return None;
                }
                let avg_gr_db = if slot.render_gr_frames > 0 {
                    (slot.render_gr_sum_db / slot.render_gr_frames as f64) as f32
                } else {
                    0.0
                };
                Some((id, slot.render_gr_max_db, avg_gr_db))
            })
    }
}

/// Post-recovery grace window (`10 ms`) after which an idle duck envelope snaps to `1.0`.
const DUCK_TAIL_SETTLE_SEC: f64 = 0.01;

#[inline]
fn slice_has_audio(buf: &[[f32; 2]]) -> bool {
    buf.iter().any(|&[l, r]| l != 0.0 || r != 0.0)
}

/// Advance unsettled strip & send smoothers in place for a silent/sleeping Rack
/// without writing per-frame scratch buffers.
#[inline]
fn step_rack_smoothers_silent(rack: &mut RackPlan, sm: f32, frames: usize) {
    if !rack.has_smoothers_unsettled() {
        return;
    }
    if rack.gain != rack.target_gain
        || rack.pan != rack.target_pan
        || rack.scale != rack.target_scale
    {
        for _ in 0..frames {
            smooth_step_f32(&mut rack.gain, rack.target_gain, sm);
            smooth_step_f32(&mut rack.pan, rack.target_pan, sm);
            smooth_step_f32(&mut rack.scale, rack.target_scale, sm);
        }
        rack.refresh_pan_cache();
    }
    for send in &mut rack.sends {
        if send.target.is_none() {
            break;
        }
        if send.amount != send.target_amount {
            for _ in 0..frames {
                smooth_step_f32(&mut send.amount, send.target_amount, sm);
            }
        }
    }
}

/// Step one Rack's output strip (`gain`, `pan`, `scale`) and active aux-send smoothers
/// across `frames` frames, returning `true` when strip smoothers were already settled.
#[inline]
fn step_rack_smoothers(
    rack: &mut RackPlan,
    sm: f32,
    frames: usize,
    gain_buf: &mut [f32; AUDIO_SUB_BLOCK_FRAMES],
    scale_buf: &mut [f32; AUDIO_SUB_BLOCK_FRAMES],
    pan_lr_buf: &mut [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    send_amt_buf: &mut [[f32; AUDIO_SUB_BLOCK_FRAMES]; MAX_SENDS],
) -> bool {
    let strip_settled = rack.gain == rack.target_gain
        && rack.pan == rack.target_pan
        && rack.scale == rack.target_scale;
    if strip_settled {
        rack.refresh_pan_cache();
    } else {
        for i in 0..frames {
            smooth_step_f32(&mut rack.gain, rack.target_gain, sm);
            smooth_step_f32(&mut rack.pan, rack.target_pan, sm);
            rack.refresh_pan_cache();
            smooth_step_f32(&mut rack.scale, rack.target_scale, sm);
            gain_buf[i] = rack.gain;
            scale_buf[i] = rack.scale;
            pan_lr_buf[i] = rack.cached_pan_lr;
        }
    }
    for (s_idx, send) in rack.sends.iter_mut().enumerate() {
        if send.target.is_none() {
            break;
        }
        if send.amount == send.target_amount {
            send_amt_buf[s_idx][..frames].fill(send.amount);
        } else {
            for amt in &mut send_amt_buf[s_idx][..frames] {
                smooth_step_f32(&mut send.amount, send.target_amount, sm);
                *amt = send.amount;
            }
        }
    }
    strip_settled
}

#[inline]
fn route_output_block(
    wet_only: bool,
    plan: RackPlan,
    output: &[[f32; 2]],
    buses: &mut [[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]],
    bus_active: &mut [bool; MAX_RACKS],
    master: &mut [[f32; 2]; AUDIO_SUB_BLOCK_FRAMES],
    master_active: &mut bool,
) {
    let n = output.len();
    match plan.output_slot() {
        Some(MASTER) => {
            if !wet_only {
                if !*master_active {
                    master[..n].copy_from_slice(output);
                    *master_active = true;
                } else {
                    for (dst, &src) in master[..n].iter_mut().zip(output) {
                        dst[0] += src[0];
                        dst[1] += src[1];
                    }
                }
            }
        }
        Some(idx) if idx < MASTER && idx < buses.len() => {
            if !bus_active[idx] {
                buses[idx][..n].copy_from_slice(output);
                bus_active[idx] = true;
            } else {
                for (dst, &src) in buses[idx][..n].iter_mut().zip(output) {
                    dst[0] += src[0];
                    dst[1] += src[1];
                }
            }
        }
        _ => {}
    }
}

fn run_chain_block(
    chain: [Option<u8>; MAX_CHAIN_EFFECTS],
    effects: &mut [EffectSlot],
    buf: &mut [[f32; 2]],
    hold_frames: u32,
    hold_decay: f32,
    gr_scratch: &mut [f32; AUDIO_SUB_BLOCK_FRAMES],
) -> bool {
    let mut any_non_finite = false;
    for frame in buf.iter_mut() {
        if !frame[0].is_finite() || !frame[1].is_finite() {
            any_non_finite = true;
            *frame = sanitize_frame(*frame);
        }
    }
    for &slot in chain.iter().flatten() {
        if let Some(effect) = effects.get_mut(usize::from(slot)) {
            effect.process_block(buf, hold_frames, hold_decay, gr_scratch);
            for frame in buf.iter_mut() {
                if !frame[0].is_finite() || !frame[1].is_finite() {
                    any_non_finite = true;
                    *frame = sanitize_frame(*frame);
                }
            }
        }
    }
    any_non_finite
}

#[inline]
fn observe_silent_chain(
    chain: [Option<u8>; MAX_CHAIN_EFFECTS],
    effects: &mut [EffectSlot],
    frames: usize,
    hold_frames: u32,
    hold_decay: f32,
) {
    for &slot in chain.iter().flatten() {
        if let Some(effect) = effects.get_mut(usize::from(slot)) {
            effect.observe_silent_block(frames, hold_frames, hold_decay);
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn process_rack_chain_block(
    chain: [Option<u8>; MAX_CHAIN_EFFECTS],
    effects: &mut [EffectSlot],
    input: Option<&[[f32; 2]]>,
    chain_quiet: bool,
    work: &mut [[f32; 2]],
    hold_frames: u32,
    hold_decay: f32,
    gr_scratch: &mut [f32; AUDIO_SUB_BLOCK_FRAMES],
) -> bool {
    if let Some(src) = input {
        work.copy_from_slice(src);
        run_chain_block(chain, effects, work, hold_frames, hold_decay, gr_scratch)
    } else if !chain_quiet {
        work.fill([0.0; 2]);
        run_chain_block(chain, effects, work, hold_frames, hold_decay, gr_scratch)
    } else {
        work.fill([0.0; 2]);
        observe_silent_chain(chain, effects, work.len(), hold_frames, hold_decay);
        false
    }
}

#[inline]
fn apply_pan_lr(input: [f32; 2], pan_lr: [f32; 2]) -> [f32; 2] {
    [
        sanitize_sample(input[0]) * pan_lr[0],
        sanitize_sample(input[1]) * pan_lr[1],
    ]
}

impl MixerEngine {
    /// Trigger lane-bound ducks AND rack-level `Env` / retriggering `Lfo` modulators reachable from
    /// a note event on `source_rack_slot` (and optional `lane`). Strictly zero-alloc.
    pub(crate) fn trigger_rack_modulators(
        &mut self,
        source_rack_slot: Option<usize>,
        lane: Option<u64>,
        gate_frames: u32,
    ) {
        if self.active_mod_slot_count == 0 {
            return;
        }
        let mut reachable = [false; MAX_RACK_SLOTS];
        if let Some(start) = source_rack_slot.filter(|&s| s < MAX_RACKS) {
            let mut cur = Some(start);
            for _ in 0..MAX_RACK_SLOTS {
                let Some(slot) = cur else {
                    break;
                };
                if reachable[slot] {
                    break;
                }
                reachable[slot] = true;
                if slot < MAX_RACKS {
                    for send in &self.racks[slot].sends {
                        let Some(ret_slot) = send.target.map(usize::from) else {
                            break;
                        };
                        if ret_slot < MAX_RACKS && send.target_amount > 0.0 {
                            reachable[ret_slot] = true;
                        }
                    }
                    cur = self.racks[slot].output_slot();
                } else {
                    break;
                }
            }
        }
        let sr = self.sample_rate;
        let mod_slots = self.active_mod_slots;
        for &slot in &mod_slots[..self.active_mod_slot_count] {
            let bank = &mut self.rack_mods[slot];
            for mslot in &mut bank.mods[..bank.mod_count] {
                let should_fire = match mslot.trigger_lane {
                    Some(req_lane) => lane == Some(req_lane),
                    None => reachable[slot],
                };
                if should_fire {
                    mslot.trigger(sr, gate_frames);
                }
            }
        }
    }

    fn advance_rack_modulators(&mut self, frames: usize) {
        if self.active_mod_slot_count == 0 || frames == 0 {
            return;
        }
        let sr = self.sample_rate;
        let bpm = if self.last_bpm.is_finite() && self.last_bpm > 0.0 {
            self.last_bpm
        } else {
            120.0
        };
        let mod_slots = self.active_mod_slots;
        for &slot in &mod_slots[..self.active_mod_slot_count] {
            let bank = &mut self.rack_mods[slot];
            for mslot in &mut bank.mods[..bank.mod_count] {
                mslot.advance(frames, sr, bpm);
            }
        }
    }

    pub(crate) fn trigger_lane(&mut self, lane: u64) {
        let active_ducks = self.active_ducks;
        for &duck_idx in &active_ducks[..self.active_duck_count] {
            let duck = &mut self.ducks[duck_idx];
            if duck.id.is_some() && duck.source_lane == lane {
                if duck.pdc_delay == 0 {
                    duck.elapsed = 0.0;
                } else {
                    let len = usize::from(duck.pending_len).min(DUCK_PENDING_CAPACITY);
                    if len < DUCK_PENDING_CAPACITY {
                        duck.pending_delays[len] = duck.pdc_delay;
                        duck.pending_len = (len + 1) as u8;
                    } else {
                        duck.pending_delays.copy_within(1..DUCK_PENDING_CAPACITY, 0);
                        duck.pending_delays[DUCK_PENDING_CAPACITY - 1] = duck.pdc_delay;
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_bus_rack_block(
        &mut self,
        slot: usize,
        frames: usize,
        duck_dirty: &[bool; MAX_RACK_SLOTS],
        bus_active: &mut [bool; MAX_RACKS],
        return_active: &mut [bool; MAX_RACKS],
        master_active: &mut bool,
    ) {
        let sm = self.smoothing;
        let decay = self.meter_decay;
        let hold_frames = self.hold_frames;
        let hold_decay = self.hold_decay;
        let wet_only = self.wet_only;

        let has_input = bus_active[slot];
        let sleep_enabled = self.sleep_enabled();
        let chain_quiet = self.rack_chain_quiet(slot);
        let was_pdc_active = self.pdc_active_frames[slot] > 0;
        let source_enabled = self.racks[slot].source_enabled;

        // Fast sleep: completely silent input, drained chain, and drained PDC line.
        if !has_input && chain_quiet && !was_pdc_active {
            step_rack_smoothers_silent(&mut self.racks[slot], sm, frames);
            let chain = self.racks[slot].chain;
            observe_silent_chain(chain, &mut self.effects, frames, hold_frames, hold_decay);
            self.racks[slot]
                .meter
                .observe_silent_block(frames, decay, hold_frames, hold_decay);
            return;
        }

        let scratch = &mut *self.scratch;
        // Muted / non-soloed Rack: keep pre-chain input metering live, drain chain FX
        // with silence until quiet, then skip chain DSP cleanly.
        if !source_enabled {
            let meter = &mut self.racks[slot].meter;
            if has_input {
                for &inp in &scratch.buses[slot][..frames] {
                    meter.observe(inp, [0.0; 2], decay, hold_frames, hold_decay);
                }
            } else {
                meter.observe_silent_block(frames, decay, hold_frames, hold_decay);
            }
            let chain = self.racks[slot].chain;
            if chain_quiet {
                observe_silent_chain(chain, &mut self.effects, frames, hold_frames, hold_decay);
            } else {
                scratch.work[..frames].fill([0.0; 2]);
                if run_chain_block(
                    chain,
                    &mut self.effects,
                    &mut scratch.work[..frames],
                    hold_frames,
                    hold_decay,
                    &mut scratch.gr_scratch,
                ) {
                    self.racks[slot].meter.non_finite = true;
                }
            }
            if !was_pdc_active {
                step_rack_smoothers_silent(&mut self.racks[slot], sm, frames);
                return;
            }
            let strip_settled = step_rack_smoothers(
                &mut self.racks[slot],
                sm,
                frames,
                &mut scratch.gain_buf,
                &mut scratch.scale_buf,
                &mut scratch.pan_lr_buf,
                &mut scratch.send_amt_buf,
            );
            let plan = self.racks[slot];
            let const_pan = plan.cached_pan_lr;
            self.pdc_active_frames[slot] = self.pdc_active_frames[slot].saturating_sub(frames);
            if let Some(line) = self.pdc_lines.get_mut(slot) {
                for i in 0..frames {
                    for (s_idx, send) in plan.sends.iter().enumerate() {
                        let Some(target) = send.target.map(usize::from) else {
                            break;
                        };
                        let amt = scratch.send_amt_buf[s_idx][i];
                        if target < MAX_RACKS && amt > 0.0 && send.pdc_delay > 0 {
                            let tapped = line.read_integer(send.pdc_delay);
                            if tapped[0] != 0.0 || tapped[1] != 0.0 {
                                if !return_active[target] {
                                    scratch.returns[target][..frames].fill([0.0; 2]);
                                    return_active[target] = true;
                                }
                                scratch.returns[target][i][0] += tapped[0] * amt;
                                scratch.returns[target][i][1] += tapped[1] * amt;
                            }
                        }
                    }
                    let main_pf = if plan.pdc_delay == 0 {
                        [0.0; 2]
                    } else {
                        line.read_integer(plan.pdc_delay)
                    };
                    line.write([0.0; 2]);
                    let pan_lr = if strip_settled {
                        const_pan
                    } else {
                        scratch.pan_lr_buf[i]
                    };
                    scratch.work[i] = apply_pan_lr(main_pf, pan_lr);
                }
                if self.pdc_active_frames[slot] == 0 {
                    line.reset();
                }
                if slice_has_audio(&scratch.work[..frames]) {
                    route_output_block(
                        wet_only,
                        plan,
                        &scratch.work[..frames],
                        &mut scratch.buses,
                        bus_active,
                        &mut scratch.master,
                        master_active,
                    );
                }
            }
            return;
        }

        let strip_settled = step_rack_smoothers(
            &mut self.racks[slot],
            sm,
            frames,
            &mut scratch.gain_buf,
            &mut scratch.scale_buf,
            &mut scratch.pan_lr_buf,
            &mut scratch.send_amt_buf,
        );
        let plan = self.racks[slot];
        let mut chain_non_finite = process_rack_chain_block(
            plan.chain,
            &mut self.effects,
            has_input.then_some(&scratch.buses[slot][..frames]),
            chain_quiet,
            &mut scratch.work[..frames],
            hold_frames,
            hold_decay,
            &mut scratch.gr_scratch,
        );

        let has_duck = duck_dirty[slot];
        let mut post_has_audio = false;
        let meter = &mut self.racks[slot].meter;
        let const_gain = plan.gain;
        let const_scale = plan.scale;
        let const_pan = plan.cached_pan_lr;
        for i in 0..frames {
            let inp = if has_input {
                scratch.buses[slot][i]
            } else {
                [0.0; 2]
            };
            let processed = scratch.work[i];
            if !processed[0].is_finite() || !processed[1].is_finite() {
                chain_non_finite = true;
            }
            let duck = if has_duck {
                scratch.factors[slot][i]
            } else {
                1.0
            };
            let (g, sc, pan_lr) = if strip_settled {
                (const_gain, const_scale, const_pan)
            } else {
                (
                    scratch.gain_buf[i],
                    scratch.scale_buf[i],
                    scratch.pan_lr_buf[i],
                )
            };
            let pf = apply_fader_gain(processed, g, sc, duck);
            let out = apply_pan_lr(pf, pan_lr);
            let safe_pf = sanitize_frame(pf);
            if safe_pf[0] != 0.0 || safe_pf[1] != 0.0 {
                post_has_audio = true;
            }
            scratch.post_fader[i] = safe_pf;
            if plan.role == RackSlotRole::Bus {
                scratch.post_scopes[slot][i] =
                    cadence_core::dsp::stereo_mid_f32(sanitize_frame(out));
            }
            meter.observe(inp, out, decay, hold_frames, hold_decay);
        }
        if chain_non_finite {
            meter.non_finite = true;
        }

        if plan.role == RackSlotRole::Bus && post_has_audio {
            scratch.scope_mask |= 1 << slot;
        }
        // Reuse the Rack's single PDC delay line (holding sanitized post-fader, pre-pan audio)
        // to tap both Return-aligned sends and main output before writing once per frame.
        let needs_pdc_write = plan.max_pdc_delay > 0;
        if needs_pdc_write {
            if !post_has_audio && !was_pdc_active && sleep_enabled {
                return;
            }
            if post_has_audio {
                self.pdc_active_frames[slot] = plan.max_pdc_delay;
            } else {
                self.pdc_active_frames[slot] = self.pdc_active_frames[slot].saturating_sub(frames);
            }
            if let Some(line) = self.pdc_lines.get_mut(slot) {
                for i in 0..frames {
                    let safe_pf = scratch.post_fader[i];
                    for (s_idx, send) in plan.sends.iter().enumerate() {
                        let Some(target) = send.target.map(usize::from) else {
                            break;
                        };
                        let amt = scratch.send_amt_buf[s_idx][i];
                        if target < MAX_RACKS && amt > 0.0 {
                            let tapped = if send.pdc_delay == 0 {
                                safe_pf
                            } else {
                                line.read_integer(send.pdc_delay)
                            };
                            if tapped[0] != 0.0 || tapped[1] != 0.0 {
                                if !return_active[target] {
                                    scratch.returns[target][..frames].fill([0.0; 2]);
                                    return_active[target] = true;
                                }
                                scratch.returns[target][i][0] += tapped[0] * amt;
                                scratch.returns[target][i][1] += tapped[1] * amt;
                            }
                        }
                    }
                    let main_pf = if plan.pdc_delay == 0 {
                        safe_pf
                    } else {
                        line.read_integer(plan.pdc_delay)
                    };
                    line.write(safe_pf);
                    let pan_lr = if strip_settled {
                        const_pan
                    } else {
                        scratch.pan_lr_buf[i]
                    };
                    scratch.work[i] = apply_pan_lr(main_pf, pan_lr);
                }
                if self.pdc_active_frames[slot] == 0 && !post_has_audio {
                    line.reset();
                }
                if slice_has_audio(&scratch.work[..frames]) {
                    route_output_block(
                        wet_only,
                        plan,
                        &scratch.work[..frames],
                        &mut scratch.buses,
                        bus_active,
                        &mut scratch.master,
                        master_active,
                    );
                }
                return;
            }
        }

        if !post_has_audio {
            return;
        }
        for (s_idx, send) in plan.sends.iter().enumerate() {
            let Some(target) = send.target.map(usize::from) else {
                break;
            };
            if target < MAX_RACKS {
                let any_amt = scratch.send_amt_buf[s_idx][..frames]
                    .iter()
                    .any(|&a| a > 0.0);
                if any_amt {
                    if !return_active[target] {
                        scratch.returns[target][..frames].fill([0.0; 2]);
                        return_active[target] = true;
                    }
                    for i in 0..frames {
                        let amt = scratch.send_amt_buf[s_idx][i];
                        if amt > 0.0 {
                            scratch.returns[target][i][0] += scratch.post_fader[i][0] * amt;
                            scratch.returns[target][i][1] += scratch.post_fader[i][1] * amt;
                        }
                    }
                }
            }
        }
        if strip_settled {
            for i in 0..frames {
                scratch.work[i] = apply_pan_lr(scratch.post_fader[i], const_pan);
            }
        } else {
            for i in 0..frames {
                scratch.work[i] = apply_pan_lr(scratch.post_fader[i], scratch.pan_lr_buf[i]);
            }
        }
        route_output_block(
            wet_only,
            plan,
            &scratch.work[..frames],
            &mut scratch.buses,
            bus_active,
            &mut scratch.master,
            master_active,
        );
    }

    /// Process a contiguous sub-block (`1..=AUDIO_SUB_BLOCK_FRAMES`) through the unified
    /// Rack routing DAG (`Voice -> Bus* -> Master`, `Voice/Bus -> Return -> Master`),
    /// chain effects, PDC lines, sends, ducking, and metering.
    pub(crate) fn process_block(
        &mut self,
        sources: &[[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]],
        source_active_mask: u32,
        preview: &[[f32; 2]],
        monitor: &[[f32; 2]],
        out: &mut [[f32; 2]],
    ) {
        let frames = out.len().min(AUDIO_SUB_BLOCK_FRAMES);
        if frames == 0 {
            return;
        }
        self.process_block_inner(sources, source_active_mask, preview, monitor, out, frames);
        self.advance_rack_modulators(frames);
    }

    pub(crate) fn post_fader_scopes(&self) -> (u32, &[[f32; AUDIO_SUB_BLOCK_FRAMES]]) {
        (self.scratch.scope_mask, &self.scratch.post_scopes)
    }

    fn process_block_inner(
        &mut self,
        sources: &[[[f32; 2]; AUDIO_SUB_BLOCK_FRAMES]],
        source_active_mask: u32,
        preview: &[[f32; 2]],
        monitor: &[[f32; 2]],
        out: &mut [[f32; 2]],
        frames: usize,
    ) {
        self.scratch.scope_mask = 0;
        let mut duck_dirty = [false; MAX_RACK_SLOTS];
        let env_sm = self.envelope_smoothing;
        let settle_margin = self.sample_rate * DUCK_TAIL_SETTLE_SEC;
        let active_ducks = self.active_ducks;
        for &duck_idx in &active_ducks[..self.active_duck_count] {
            let duck = &mut self.ducks[duck_idx];
            if duck.id.is_none() {
                continue;
            }
            if duck.pending_len == 0
                && duck.gain == 1.0
                && duck.elapsed > duck.recovery_frames + settle_margin
            {
                duck.elapsed += frames as f64;
                continue;
            }
            let target_slot = duck.target.map(usize::from).filter(|&s| s < MAX_RACK_SLOTS);
            let mut target_factors = target_slot.map(|ts| {
                if !duck_dirty[ts] {
                    self.scratch.factors[ts][..frames].fill(1.0);
                    duck_dirty[ts] = true;
                }
                self.scratch.factors[ts][..frames].iter_mut()
            });
            for _ in 0..frames {
                let target = duck_recovery_gain(duck.depth, duck.elapsed, duck.recovery_frames);
                smooth_step_f32(&mut duck.gain, target, env_sm);
                if duck.elapsed > duck.recovery_frames + settle_margin {
                    duck.gain = 1.0;
                }
                duck.elapsed += 1.0;
                if let Some(factor) = target_factors.as_mut().and_then(Iterator::next) {
                    *factor *= duck.gain;
                }
                // Advance pending PDC-aligned duck countdowns after evaluating this frame so
                // a delay of `N` frames arms `elapsed = 0.0` on exact frame `N`.
                let mut triggered = false;
                let mut j = 0usize;
                let mut len = usize::from(duck.pending_len).min(DUCK_PENDING_CAPACITY);
                while j < len {
                    if duck.pending_delays[j] <= 1 {
                        triggered = true;
                        len -= 1;
                        duck.pending_delays.copy_within(j + 1..len + 1, j);
                        duck.pending_delays[len] = 0;
                    } else {
                        duck.pending_delays[j] -= 1;
                        j += 1;
                    }
                }
                duck.pending_len = len as u8;
                if triggered {
                    duck.elapsed = 0.0;
                }
            }
        }

        // Lazy bus/return/master activity flags avoid clearing unused scratch buffers
        // and let silent downstream Racks skip chain DSP completely.
        let mut bus_active = [false; MAX_RACKS];
        let mut return_active = [false; MAX_RACKS];
        let mut master_active = false;

        // Sanitize active Voice Rack inputs straight into their 1:1 Rack slots (`0..MAX_RACKS`).
        let mut mask = source_active_mask;
        while mask != 0 {
            let slot = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            if slot >= MAX_RACKS || slot >= sources.len() {
                break;
            }
            if self.racks[slot].role != RackSlotRole::Voice {
                continue;
            }
            let mut source_non_finite = false;
            let mut source_has_audio = false;
            let src = &sources[slot][..frames];
            for (dst, &raw) in self.scratch.buses[slot][..frames].iter_mut().zip(src) {
                if !raw[0].is_finite() || !raw[1].is_finite() {
                    source_non_finite = true;
                }
                let safe = sanitize_frame(raw);
                if safe[0] != 0.0 || safe[1] != 0.0 {
                    source_has_audio = true;
                }
                *dst = safe;
            }
            if source_non_finite {
                self.racks[slot].meter.non_finite = true;
            }
            bus_active[slot] = source_has_audio;
        }

        // Process active Voice Racks (dense list precomputed in `adopt_prepared`).
        let active_voices = self.active_voices;
        for &slot in &active_voices[..self.active_voice_count] {
            self.process_bus_rack_block(
                slot,
                frames,
                &duck_dirty,
                &mut bus_active,
                &mut return_active,
                &mut master_active,
            );
        }

        // Process Bus Racks in causal topological order (supports chained Bus -> Bus).
        let bus_order = self.bus_order;
        for &slot in bus_order.iter().take(self.bus_count) {
            self.process_bus_rack_block(
                slot,
                frames,
                &duck_dirty,
                &mut bus_active,
                &mut return_active,
                &mut master_active,
            );
        }

        // Process active Return Racks (dense list precomputed in `adopt_prepared`).
        let sm = self.smoothing;
        let decay = self.meter_decay;
        let hold_frames = self.hold_frames;
        let hold_decay = self.hold_decay;
        let active_returns = self.active_returns;
        for &slot in &active_returns[..self.active_return_count] {
            let has_input = return_active[slot];
            let sleep_enabled = self.sleep_enabled();
            let chain_quiet = self.rack_chain_quiet(slot);
            let was_pdc_active = self.pdc_active_frames[slot] > 0;
            let enabled = !self.racks[slot].muted && (!self.wet_only || self.racks[slot].solo);

            if !has_input && chain_quiet && !was_pdc_active {
                step_rack_smoothers_silent(&mut self.racks[slot], sm, frames);
                let chain = self.racks[slot].chain;
                observe_silent_chain(chain, &mut self.effects, frames, hold_frames, hold_decay);
                self.racks[slot]
                    .meter
                    .observe_silent_block(frames, decay, hold_frames, hold_decay);
                continue;
            }

            let scratch = &mut *self.scratch;
            if !enabled {
                step_rack_smoothers_silent(&mut self.racks[slot], sm, frames);
                let meter = &mut self.racks[slot].meter;
                if has_input {
                    for &inp in &scratch.returns[slot][..frames] {
                        meter.observe(inp, [0.0; 2], decay, hold_frames, hold_decay);
                    }
                } else {
                    meter.observe_silent_block(frames, decay, hold_frames, hold_decay);
                }
                let chain = self.racks[slot].chain;
                if chain_quiet {
                    observe_silent_chain(chain, &mut self.effects, frames, hold_frames, hold_decay);
                } else {
                    scratch.work[..frames].fill([0.0; 2]);
                    if run_chain_block(
                        chain,
                        &mut self.effects,
                        &mut scratch.work[..frames],
                        hold_frames,
                        hold_decay,
                        &mut scratch.gr_scratch,
                    ) {
                        self.racks[slot].meter.non_finite = true;
                    }
                }
                if was_pdc_active {
                    let pdc_delay = self.racks[slot].pdc_delay;
                    self.pdc_active_frames[slot] =
                        self.pdc_active_frames[slot].saturating_sub(frames);
                    if let Some(line) = self.pdc_lines.get_mut(slot) {
                        for i in 0..frames {
                            let aligned = line.read_integer(pdc_delay);
                            line.write([0.0; 2]);
                            if aligned[0] != 0.0 || aligned[1] != 0.0 {
                                if !master_active {
                                    scratch.master[..frames].fill([0.0; 2]);
                                    master_active = true;
                                }
                                scratch.master[i][0] += aligned[0];
                                scratch.master[i][1] += aligned[1];
                            }
                        }
                        if self.pdc_active_frames[slot] == 0 {
                            line.reset();
                        }
                    }
                }
                continue;
            }

            let strip_settled = step_rack_smoothers(
                &mut self.racks[slot],
                sm,
                frames,
                &mut scratch.gain_buf,
                &mut scratch.scale_buf,
                &mut scratch.pan_lr_buf,
                &mut scratch.send_amt_buf,
            );
            let plan = self.racks[slot];
            let mut chain_non_finite = process_rack_chain_block(
                plan.chain,
                &mut self.effects,
                has_input.then_some(&scratch.returns[slot][..frames]),
                chain_quiet,
                &mut scratch.work[..frames],
                hold_frames,
                hold_decay,
                &mut scratch.gr_scratch,
            );

            let has_duck = duck_dirty[slot];
            let mut post_has_audio = false;
            let meter = &mut self.racks[slot].meter;
            let const_gain = plan.gain;
            let const_scale = plan.scale;
            let const_pan = plan.cached_pan_lr;
            for i in 0..frames {
                let inp = if has_input {
                    scratch.returns[slot][i]
                } else {
                    [0.0; 2]
                };
                let processed = scratch.work[i];
                if !processed[0].is_finite() || !processed[1].is_finite() {
                    chain_non_finite = true;
                }
                let duck = if has_duck {
                    scratch.factors[slot][i]
                } else {
                    1.0
                };
                let (g, sc, pan_lr) = if strip_settled {
                    (const_gain, const_scale, const_pan)
                } else {
                    (
                        scratch.gain_buf[i],
                        scratch.scale_buf[i],
                        scratch.pan_lr_buf[i],
                    )
                };
                let output = apply_pan_lr(apply_fader_gain(processed, g, sc, duck), pan_lr);
                meter.observe(inp, output, decay, hold_frames, hold_decay);
                let safe = sanitize_frame(output);
                if safe[0] != 0.0 || safe[1] != 0.0 {
                    post_has_audio = true;
                }
                scratch.post_fader[i] = safe;
                scratch.post_scopes[slot][i] = cadence_core::dsp::stereo_mid_f32(safe);
            }
            if post_has_audio {
                scratch.scope_mask |= 1 << slot;
            }
            if chain_non_finite {
                meter.non_finite = true;
            }
            if plan.pdc_delay > 0 {
                if !post_has_audio && !was_pdc_active && sleep_enabled {
                    continue;
                }
                if post_has_audio {
                    self.pdc_active_frames[slot] = plan.pdc_delay;
                } else {
                    self.pdc_active_frames[slot] =
                        self.pdc_active_frames[slot].saturating_sub(frames);
                }
                if let Some(line) = self.pdc_lines.get_mut(slot) {
                    for i in 0..frames {
                        let aligned = line.read_integer(plan.pdc_delay);
                        line.write(scratch.post_fader[i]);
                        if aligned[0] != 0.0 || aligned[1] != 0.0 {
                            if !master_active {
                                scratch.master[..frames].fill([0.0; 2]);
                                master_active = true;
                            }
                            scratch.master[i][0] += aligned[0];
                            scratch.master[i][1] += aligned[1];
                        }
                    }
                    if self.pdc_active_frames[slot] == 0 && !post_has_audio {
                        line.reset();
                    }
                    continue;
                }
            }
            if post_has_audio {
                if !master_active {
                    scratch.master[..frames].copy_from_slice(&scratch.post_fader[..frames]);
                    master_active = true;
                } else {
                    for i in 0..frames {
                        scratch.master[i][0] += scratch.post_fader[i][0];
                        scratch.master[i][1] += scratch.post_fader[i][1];
                    }
                }
            }
        }

        // Process Master Rack.
        let master_chain_quiet = self.rack_chain_quiet(MASTER);
        let has_preview = !preview.is_empty();
        let has_monitor = !monitor.is_empty();
        if !master_active && master_chain_quiet && !has_preview && !has_monitor {
            step_rack_smoothers_silent(&mut self.racks[MASTER], sm, frames);
            let chain = self.racks[MASTER].chain;
            observe_silent_chain(chain, &mut self.effects, frames, hold_frames, hold_decay);
            self.racks[MASTER]
                .meter
                .observe_silent_block(frames, decay, hold_frames, hold_decay);
            out[..frames].fill([0.0; 2]);
            return;
        }

        let scratch = &mut *self.scratch;
        let master_muted = self.racks[MASTER].muted;
        if master_muted {
            step_rack_smoothers_silent(&mut self.racks[MASTER], sm, frames);
            let chain = self.racks[MASTER].chain;
            if master_chain_quiet {
                observe_silent_chain(chain, &mut self.effects, frames, hold_frames, hold_decay);
            } else {
                scratch.work[..frames].fill([0.0; 2]);
                if run_chain_block(
                    chain,
                    &mut self.effects,
                    &mut scratch.work[..frames],
                    hold_frames,
                    hold_decay,
                    &mut scratch.gr_scratch,
                ) {
                    self.racks[MASTER].meter.non_finite = true;
                }
            }
            let meter = &mut self.racks[MASTER].meter;
            if !master_active && !has_preview && !has_monitor {
                meter.observe_silent_block(frames, decay, hold_frames, hold_decay);
                out[..frames].fill([0.0; 2]);
                return;
            }
            let mut master_non_finite = false;
            for (i, dst) in out[..frames].iter_mut().enumerate() {
                let prev = preview.get(i).copied().unwrap_or([0.0; 2]);
                let mon = monitor.get(i).copied().unwrap_or([0.0; 2]);
                if !prev[0].is_finite()
                    || !prev[1].is_finite()
                    || !mon[0].is_finite()
                    || !mon[1].is_finite()
                {
                    master_non_finite = true;
                }
                let inp = if master_active {
                    scratch.master[i]
                } else {
                    [0.0; 2]
                };
                let final_raw = [
                    sanitize_sample(prev[0]) + sanitize_sample(mon[0]),
                    sanitize_sample(prev[1]) + sanitize_sample(mon[1]),
                ];
                meter.observe(inp, final_raw, decay, hold_frames, hold_decay);
                *dst = sanitize_frame(final_raw);
            }
            if master_non_finite {
                meter.non_finite = true;
            }
            return;
        }

        let strip_settled = step_rack_smoothers(
            &mut self.racks[MASTER],
            sm,
            frames,
            &mut scratch.gain_buf,
            &mut scratch.scale_buf,
            &mut scratch.pan_lr_buf,
            &mut scratch.send_amt_buf,
        );
        let master_plan = self.racks[MASTER];
        let mut master_non_finite = process_rack_chain_block(
            master_plan.chain,
            &mut self.effects,
            master_active.then_some(&scratch.master[..frames]),
            master_chain_quiet,
            &mut scratch.work[..frames],
            hold_frames,
            hold_decay,
            &mut scratch.gr_scratch,
        );

        let has_duck = duck_dirty[MASTER];
        let meter = &mut self.racks[MASTER].meter;
        let const_gain = master_plan.gain;
        let const_scale = master_plan.scale;
        let const_pan = master_plan.cached_pan_lr;
        for (i, dst) in out[..frames].iter_mut().enumerate() {
            let processed = scratch.work[i];
            if !processed[0].is_finite() || !processed[1].is_finite() {
                master_non_finite = true;
            }
            let duck = if has_duck {
                scratch.factors[MASTER][i]
            } else {
                1.0
            };
            let (g, sc, pan_lr) = if strip_settled {
                (const_gain, const_scale, const_pan)
            } else {
                (
                    scratch.gain_buf[i],
                    scratch.scale_buf[i],
                    scratch.pan_lr_buf[i],
                )
            };
            let strip_out = apply_pan_lr(apply_fader_gain(processed, g, sc, duck), pan_lr);
            let prev = preview.get(i).copied().unwrap_or([0.0; 2]);
            let mon = monitor.get(i).copied().unwrap_or([0.0; 2]);
            if !prev[0].is_finite()
                || !prev[1].is_finite()
                || !mon[0].is_finite()
                || !mon[1].is_finite()
            {
                master_non_finite = true;
            }
            // Preview audition and live software input monitoring sum after Master chain/mute
            // so muting Master never silences them, while Master meters observe the exact final
            // stereo frame sent to DAC/WAV.
            let final_raw = [
                strip_out[0] + sanitize_sample(prev[0]) + sanitize_sample(mon[0]),
                strip_out[1] + sanitize_sample(prev[1]) + sanitize_sample(mon[1]),
            ];
            let inp = if master_active {
                scratch.master[i]
            } else {
                [0.0; 2]
            };
            meter.observe(inp, final_raw, decay, hold_frames, hold_decay);
            *dst = sanitize_frame(final_raw);
        }
        if master_non_finite {
            meter.non_finite = true;
        }
    }

    #[cfg(test)]
    pub(crate) fn process(
        &mut self,
        sources: &[[f32; 2]],
        preview: [f32; 2],
        monitor: [f32; 2],
    ) -> [f32; 2] {
        let mut src_block = std::mem::take(&mut self.test_sources);
        let mut active_mask = 0u32;
        for (i, &frame) in sources.iter().take(MAX_RACKS).enumerate() {
            if frame[0] != 0.0 || frame[1] != 0.0 || !frame[0].is_finite() || !frame[1].is_finite()
            {
                src_block[i][0] = frame;
                active_mask |= 1u32 << i;
            }
        }
        let preview_slice: &[[f32; 2]] = if preview[0] != 0.0
            || preview[1] != 0.0
            || !preview[0].is_finite()
            || !preview[1].is_finite()
        {
            std::slice::from_ref(&preview)
        } else {
            &[]
        };
        let monitor_slice: &[[f32; 2]] = if monitor[0] != 0.0
            || monitor[1] != 0.0
            || !monitor[0].is_finite()
            || !monitor[1].is_finite()
        {
            std::slice::from_ref(&monitor)
        } else {
            &[]
        };
        let mut out = [[0.0_f32; 2]; 1];
        self.process_block(
            &src_block,
            active_mask,
            preview_slice,
            monitor_slice,
            &mut out,
        );
        self.test_sources = src_block;
        out[0]
    }
}

#[cfg(test)]
pub(crate) mod tests;
