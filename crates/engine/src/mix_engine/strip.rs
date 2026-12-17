//! Output-strip controls. A score curve owns its frame. Hand edits and
//! generator offsets have their own causal responses.
use super::{MixerBlockScratch, RackPlan};
use cadence_core::dsp::{lerp_f32, pan_stereo_balance, smooth_step_f32, MonoDelayLine};
use cadence_core::mixer::MAX_SENDS;
use cadence_core::mixer::{CompiledMixerTarget, MixerAutomation, OutParam};
use cadence_core::score::ScoreWindow;

#[derive(Clone, Copy, Default)]
pub(crate) struct StripTime<'a> {
    lanes: &'a [MixerAutomation],
    positions: &'a [f64],
}
impl<'a> StripTime<'a> {
    pub(crate) fn new(score: &'a ScoreWindow, positions: &'a [f64]) -> Self {
        Self {
            lanes: &score.mixer.automations,
            positions,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Control {
    pub(super) current: f32,
    pub(super) target: f32,
    lane: Option<usize>,
    law: Option<OutParam>,
    offset: f32,
    target_offset: f32,
    // Crossfade from the last manual sample into the moving destination,
    // so releasing a ride never restarts the underlying curve.
    from: f32,
    blend: f32,
}

impl Control {
    pub(super) fn fixed(value: f32) -> Self {
        Self {
            current: value,
            target: value,
            blend: 1.,
            ..Default::default()
        }
    }
    pub(super) fn bind(
        score: &ScoreWindow,
        target: impl Into<CompiledMixerTarget>,
        value: f32,
        previous: Option<Self>,
    ) -> Self {
        let target = target.into();
        let law = match target {
            CompiledMixerTarget::Param(cadence_core::mixer::MixerParamTarget::Out {
                param,
                ..
            }) => Some(param),
            _ => None,
        };
        Self {
            target: value,
            law,
            lane: score
                .mixer
                .automations
                .iter()
                .position(|lane| lane.target == target),
            target_offset: 0.,
            ..previous.unwrap_or_else(|| Self::fixed(value))
        }
    }
    pub(super) fn automated(self) -> bool {
        self.lane.is_some()
    }

    fn native(self, base: f32, offset: f32) -> f32 {
        let v = (base + offset).clamp(0., 1.);
        self.law.map_or(v, |p| p.denormalize(v))
    }

    /// The control tick also supplies the held target for stopped playback.
    pub(super) fn update(&mut self, score: &ScoreWindow, pos: f64, base: f32, offset: f32) {
        self.target_offset = offset;
        let lane = self.lane.and_then(|i| score.mixer.automations.get(i));
        self.target = if let Some(lane) = lane {
            self.native(lane.evaluate(pos), offset)
        } else if offset == 0. {
            base
        } else {
            self.native(self.law.map_or(base, |p| p.normalize(base)), offset)
        };
    }

    pub(super) fn snap(&mut self) {
        self.current = self.target;
        self.offset = self.target_offset;
        self.blend = 1.;
    }

    fn settled(self, time: StripTime<'_>) -> bool {
        self.current == self.target && (self.lane.is_none() || time.positions.is_empty())
    }

    fn render(&mut self, time: StripTime<'_>, sm: f32, out: &mut [f32]) {
        let lane = self.lane.and_then(|i| time.lanes.get(i));
        if self.settled(time) {
            out.fill(self.current);
            return;
        }
        if self.blend == 1.
            && self.offset == 0.
            && self.target_offset == 0.
            && lane.is_some_and(|l| l.fill_written_step(time.positions, out))
        {
            if let Some(law) = self.law {
                for v in out.iter_mut() {
                    *v = law.denormalize(*v);
                }
            }
            if let Some(&v) = out.last() {
                self.current = v;
            }
            return;
        }
        for (i, sample) in out.iter_mut().enumerate() {
            smooth_step_f32(&mut self.offset, self.target_offset, sm);
            if let Some(written) = lane.and_then(|lane| lane.written_at(*time.positions.get(i)?)) {
                let target = self.native(written, self.offset);
                self.current = if self.blend == 1. {
                    target
                } else {
                    smooth_step_f32(&mut self.blend, 1., sm);
                    lerp_f32(self.from, target, self.blend)
                };
            } else {
                smooth_step_f32(&mut self.current, self.target, sm);
                if !time.positions.is_empty() {
                    self.from = self.current;
                    self.blend = 0.;
                }
            }
            *sample = self.current;
        }
    }
}

/// Keep the decisions for samples still inside a lookahead chain. The
/// audio taps can have different latencies even on the same source rack.
pub(super) struct History {
    gain: MonoDelayLine,
    scale: MonoDelayLine,
    pan: MonoDelayLine,
    sends: [MonoDelayLine; MAX_SENDS],
}
impl History {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            gain: MonoDelayLine::new(capacity),
            scale: MonoDelayLine::new(capacity),
            pan: MonoDelayLine::new(capacity),
            sends: std::array::from_fn(|_| MonoDelayLine::new(capacity)),
        }
    }
    pub(super) fn reset(&mut self) {
        self.gain.reset();
        self.scale.reset();
        self.pan.reset();
        for line in &mut self.sends {
            line.reset();
        }
    }
    pub(super) fn adopt(&mut self, old: &RackPlan, new: &RackPlan, boundary: bool) {
        if boundary || old.rack != new.rack || old.output_latency != new.output_latency {
            self.reset();
            return;
        }
        if old.pdc_delay != new.pdc_delay {
            self.pan.reset();
        }
        let mut previous = old.sends;
        for (i, send) in new.sends.iter().enumerate() {
            if send.target.is_none() {
                break;
            }
            if let Some(j) = previous
                .iter()
                .position(|p| p.target.is_some() && p.target_rack_id == send.target_rack_id)
            {
                previous.swap(i, j);
                self.sends.swap(i, j);
            }
        }
        for (i, send) in new.sends.iter().enumerate() {
            if send.target.is_none()
                || previous[i].target_rack_id != send.target_rack_id
                || previous[i].pdc_delay != send.pdc_delay
            {
                self.sends[i].reset();
            }
        }
    }
}

fn align(values: &mut [f32], delay: usize, line: &mut MonoDelayLine) {
    if delay > 0 {
        for v in values {
            let past = line.read_integer(delay);
            line.write(*v);
            *v = past;
        }
    }
}

impl RackPlan {
    /// Advance exactly the same controls for audible, muted and sleeping
    /// racks. Settled, undelayed strips can use their cached balance.
    #[inline]
    pub(super) fn render_controls(
        &mut self,
        time: StripTime<'_>,
        sm: f32,
        frames: usize,
        scratch: &mut MixerBlockScratch,
        history: &mut History,
    ) -> bool {
        let delay = self.output_latency;
        // Voice and Bus pan follows the post-fader tap, while the meter
        // sees the same signal before the differential routing delay.
        let main_delay = if self.role.is_bus_source() {
            self.pdc_delay
        } else {
            0
        };
        let settled = delay == 0
            && main_delay == 0
            && self.gain.settled(time)
            && self.pan.settled(time)
            && self.scale.settled(time);
        if !settled {
            let gain = &mut scratch.gain_buf[..frames];
            let scale = &mut scratch.scale_buf[..frames];
            self.gain.render(time, sm, gain);
            self.scale.render(time, sm, scale);
            align(gain, delay, &mut history.gain);
            align(scale, delay, &mut history.scale);
            self.pan.render(time, sm, &mut scratch.pan_buf[..frames]);
            for i in 0..frames {
                let pan = scratch.pan_buf[i];
                let meter = if delay == 0 {
                    pan
                } else {
                    history.pan.read_integer(delay)
                };
                self.refresh_pan_cache(meter);
                scratch.pan_lr_buf[i] = self.cached_pan_lr;
                if main_delay > 0 {
                    let p = history.pan.read_integer(delay + main_delay);
                    scratch.tap_pan_lr[i] = pan_stereo_balance(p);
                }
                if delay + main_delay > 0 {
                    history.pan.write(pan);
                }
            }
        }
        for (i, send) in self.sends.iter_mut().enumerate() {
            if send.target.is_none() {
                break;
            }
            let buf = &mut scratch.send_amt_buf[i][..frames];
            send.amount.render(time, sm, buf);
            align(buf, delay + send.pdc_delay, &mut history.sends[i]);
        }
        settled
    }
}
