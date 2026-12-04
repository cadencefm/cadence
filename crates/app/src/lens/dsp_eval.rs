//! Authoritative analytical DSP & synth response evaluators composing `cadence_core::dsp::*`.
//!
//! All transfer curves, Bode plots, rhythmic groove sweeps, modal spectra, decay envelopes,
//! handle coordinates, and formatted readout strings are computed here in `cadence-app` so
//! `cadence-gui` remains a pure presentation layer with zero `cadence-core` dependency.

use crate::nav::body_domain;
use crate::param_ops::format_param_value_with_grooves;
use crate::score_walk::resolve_live_param_norm;
use crate::view::{
    meter_level_to_norm, AudioTelemetry, DspHandleView, DspParamRowView, DspPlotKind, DspPlotView,
};
use cadence_core::dsp::{
    clamp_freq_hz, drive_transfer_sample,
    env::RhythmicEnv,
    eq_response_db, eval_lfo_shape_f64, eval_modular_env_curve, filter_magnitude_db,
    filter_mix_magnitude_db, ideal_waveform, lofi_transfer_sample,
    math::{lin_to_db_f64, log_to_norm, norm_to_log, octaves_to_ratio_f64},
    resonator_mode_descriptors, reverb_hf_rt60_envelope, reverb_rt60_envelope, soft_knee_gr_db,
    COMPRESSOR_KNEE_DB, LIMITER_KNEE_DB,
};
use cadence_core::eval::{resolve_signal_wire_payload, ControlEvalCtx};
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::graph::{
    resolve_effective_param, InPort, IncomingControlWire, NodeBody, NodeId, ParamId, ParamTarget,
    Project, SignalKind, UpdatePolicy,
};
use cadence_core::mixer::{DelayMode, DrivePatch};
use cadence_core::rack::{
    scale_wire_to_cable_amount, FilterMode, FilterModule, InPort as RackInPort, ModuleKindTag,
    NoiseColor,
};

const DEFAULT_PLOT_SR: f64 = 48_000.0;
const FILTER_CUTOFF_PARAM: ParamId = FilterModule::PARAM_CUTOFF;
const FILTER_CUTOFF_FALLBACK_HZ: f64 = 1_000.0;
const FILTER_CV_OCTAVE_BOUND: f64 = 12.0;
const FILTER_MOD_VISIBLE_DELTA_HZ: f32 = 1.0;

/// Minimum analytical Bode / spectrum frequency axis bound (Hz).
pub const BODE_MIN_HZ: f32 = 20.0;
/// Maximum analytical Bode / spectrum frequency axis bound (Hz).
pub const BODE_MAX_HZ: f32 = 20_000.0;
/// Canonical low-shelf probe frequency for 3-band EQ handle placement (Hz).
pub const EQ_LOW_SHELF_HANDLE_HZ: f32 = 120.0;
/// Canonical high-shelf probe frequency for 3-band EQ handle placement (Hz).
pub const EQ_HIGH_SHELF_HANDLE_HZ: f32 = 8_000.0;
/// Lower dB axis bound for the 3-band EQ Bode response (`-18 dB .. +18 dB`).
pub const EQ_PLOT_DB_MIN: f32 = -18.0;
/// Total vertical dB span for the 3-band EQ Bode response (`36 dB`).
pub const EQ_PLOT_DB_SPAN: f32 = 36.0;
/// Lower dB axis bound for the ZDF Filter Bode response (`-36 dB .. +18 dB`).
pub const FILTER_PLOT_DB_MIN: f32 = -36.0;
/// Total vertical dB span for the ZDF Filter Bode response (`54 dB`).
pub const FILTER_PLOT_DB_SPAN: f32 = 54.0;
/// Lower dB axis bound for the Compressor soft-knee transfer curve (`-60 dB .. 0 dB`).
pub const COMPRESSOR_PLOT_DB_MIN: f32 = -60.0;
/// Total dB span for the Compressor soft-knee transfer curve (`60 dB`).
pub const COMPRESSOR_PLOT_DB_SPAN: f32 = 60.0;
/// Lower dB axis bound for the Limiter brickwall transfer curve (`-48 dB .. +12 dB`).
pub const LIMITER_PLOT_DB_MIN: f32 = -48.0;
/// Total dB span for the Limiter brickwall transfer curve (`60 dB`).
pub const LIMITER_PLOT_DB_SPAN: f32 = 60.0;
/// Lower dB axis bound for the Noise filtered spectral contour (`-36 dB .. +12 dB`).
pub const NOISE_PLOT_DB_MIN: f32 = -36.0;
/// Total dB span for the Noise filtered spectral contour (`48 dB`).
pub const NOISE_PLOT_DB_SPAN: f32 = 48.0;
/// Symmetric amplitude axis limit for the Drive waveshaper transfer plot (`±1.5`).
pub const DRIVE_PLOT_AMP_LIMIT: f32 = 1.5;
/// Symmetric amplitude axis limit for the Lo-Fi quantizer staircase transfer plot (`±1.1`).
pub const LOFI_PLOT_AMP_LIMIT: f32 = 1.1;
/// Default bin resolution for analytical DSP response curves.
pub const DEFAULT_CURVE_PLOT_BINS: usize = 96;
/// Minimum bin resolution enforced by curve evaluators.
pub const MIN_CURVE_PLOT_BINS: usize = 8;
/// Minimum fallback audio sample rate used when telemetry reports 0 Hz.
pub const FALLBACK_AUDIO_SAMPLE_RATE_HZ: u32 = 44_100;

/// Map a frequency in Hz onto `[0.0, 1.0]` along the logarithmic Bode axis (`20 Hz .. 20 kHz`).
#[inline]
pub fn bode_freq_to_norm(hz: f32) -> f32 {
    log_to_norm(hz.clamp(BODE_MIN_HZ, BODE_MAX_HZ), BODE_MIN_HZ, BODE_MAX_HZ)
}

/// Map a normalized `[0.0, 1.0]` horizontal Bode coordinate back into Hz (`20 Hz .. 20 kHz`).
#[inline]
pub fn bode_norm_to_freq(norm: f32) -> f32 {
    norm_to_log(norm.clamp(0.0, 1.0), BODE_MIN_HZ, BODE_MAX_HZ)
}

/// Map a Filter Bode magnitude (dB) onto `[0.0, 1.0]` (`-36 dB .. +18 dB`).
#[inline]
pub fn filter_db_to_norm(db: f32) -> f32 {
    ((db - FILTER_PLOT_DB_MIN) / FILTER_PLOT_DB_SPAN).clamp(0.0, 1.0)
}

/// Map an EQ Bode magnitude (dB) onto `[0.0, 1.0]` (`-18 dB .. +18 dB`).
#[inline]
pub fn eq_db_to_norm(db: f32) -> f32 {
    ((db - EQ_PLOT_DB_MIN) / EQ_PLOT_DB_SPAN).clamp(0.0, 1.0)
}

/// Map a dynamics transfer value (dB) onto `[0.0, 1.0]` over `[min_db, min_db + span_db]`.
#[inline]
pub fn dynamics_db_to_norm(db: f32, min_db: f32, span_db: f32) -> f32 {
    ((db - min_db) / span_db).clamp(0.0, 1.0)
}

/// Compute the peak modulation cutoff frequency (Hz) for a [`FilterModule`] from connected
/// `InPort::Cv` / `InPort::Param(Cutoff)` wires (without groove catalog context).
pub fn compute_filter_mod_peak_hz(
    project: &Project,
    node_id: NodeId,
    flt: &FilterModule,
    eval_ctx: &ControlEvalCtx<'_>,
    sr: f64,
) -> Option<f32> {
    compute_filter_mod_peak_hz_with_grooves(project, node_id, flt, eval_ctx, None, sr)
}

/// Compute the true peak modulation cutoff frequency (Hz) for a [`FilterModule`] from all
/// connected `InPort::Cv` (octave-domain via [`scale_wire_to_cable_amount`]),
/// `InPort::Param(Cutoff)` (parameter-domain via [`resolve_effective_param`]), AND rhythmic
/// groove envelope modulation (`FilterGrooveCatalog` / `InPort::TrigIn` when `env_amount.abs() > 1e-6`).
pub fn compute_filter_mod_peak_hz_with_grooves(
    project: &Project,
    node_id: NodeId,
    flt: &FilterModule,
    eval_ctx: &ControlEvalCtx<'_>,
    grooves: Option<&FilterGrooveCatalog>,
    sr: f64,
) -> Option<f32> {
    let source_excursion = |src_id: NodeId| -> (f32, f32) {
        let Some(src_node) = project.graph.node(src_id) else {
            return (0.0, 0.0);
        };
        if src_node.muted {
            return (0.0, 0.0);
        }
        match &src_node.body {
            NodeBody::Lfo(lfo) if lfo.bipolar => (-1.0, 1.0),
            NodeBody::Macro(mac) if mac.bipolar => (-1.0, 1.0),
            NodeBody::Curve(curve) => {
                if curve.points.is_empty() {
                    (0.0, 0.0)
                } else {
                    let mut lo = f32::INFINITY;
                    let mut hi = f32::NEG_INFINITY;
                    for pt in &curve.points {
                        lo = lo.min(pt.value);
                        hi = hi.max(pt.value);
                    }
                    (lo.clamp(-1.0, 1.0), hi.clamp(-1.0, 1.0))
                }
            }
            _ => (0.0, 1.0),
        }
    };

    let mut cv_min_oct = 0.0_f64;
    let mut cv_max_oct = 0.0_f64;
    let mut param_wires_lo: Vec<IncomingControlWire> = Vec::new();
    let mut param_wires_hi: Vec<IncomingControlWire> = Vec::new();
    let mut any_mod = false;
    let mut has_trig_wire = false;

    for (&wire_id, wire) in project.graph.wires() {
        if wire.muted || wire.to.0 != node_id {
            continue;
        }
        if wire.to.1 == InPort::TrigIn {
            has_trig_wire = true;
            continue;
        }
        let Some((mode, amount, range, curve)) =
            resolve_signal_wire_payload(&project.graph, wire, eval_ctx)
        else {
            continue;
        };
        let (src_lo, src_hi) = source_excursion(wire.from.0);
        if src_lo == 0.0 && src_hi == 0.0 {
            continue;
        }
        match wire.to.1 {
            InPort::Cv => {
                any_mod = true;
                let oct_scale = f64::from(scale_wire_to_cable_amount(
                    ModuleKindTag::Filter,
                    RackInPort::Cv,
                    amount,
                ));
                let a = f64::from(src_lo) * oct_scale;
                let b = f64::from(src_hi) * oct_scale;
                cv_min_oct += a.min(b);
                cv_max_oct += a.max(b);
            }
            InPort::Param(p) if p == FILTER_CUTOFF_PARAM => {
                any_mod = true;
                let (sig_lo, sig_hi) = if amount >= 0.0 {
                    (src_lo, src_hi)
                } else {
                    (src_hi, src_lo)
                };
                param_wires_lo.push(IncomingControlWire {
                    wire_id,
                    signal: sig_lo,
                    mode,
                    amount,
                    range,
                    curve,
                });
                param_wires_hi.push(IncomingControlWire {
                    wire_id,
                    signal: sig_hi,
                    mode,
                    amount,
                    range,
                    curve,
                });
            }
            _ => {}
        }
    }

    if flt.env_amount.abs() > 1e-6 {
        let groove_peak = grooves
            .map(|cat| {
                let pat = cat.compiled(flt.env_pattern);
                let len = usize::from(pat.length).min(pat.steps.len());
                f64::from(pat.steps[..len].iter().copied().max().unwrap_or(0)) / 127.0
            })
            .unwrap_or(0.0);
        let peak_env = if has_trig_wire {
            groove_peak.max(1.0)
        } else {
            groove_peak
        };
        if peak_env > 1e-4 {
            any_mod = true;
            let env_oct = f64::from(flt.env_amount) * peak_env;
            cv_min_oct += env_oct.min(0.0);
            cv_max_oct += env_oct.max(0.0);
        }
    }

    if !any_mod {
        return None;
    }

    let cutoff_target = ParamTarget::node(node_id, FILTER_CUTOFF_PARAM);
    let base_norm = project
        .graph
        .node(node_id)
        .and_then(|n| n.body.read_param_norm(FILTER_CUTOFF_PARAM))
        .unwrap_or_else(|| bode_freq_to_norm(flt.cutoff_hz));
    let section_pin = eval_ctx.pins.and_then(|m| m.get(&cutoff_target).copied());
    let live_value = eval_ctx.live.and_then(|m| m.get(&cutoff_target).copied());

    let eff_lo_norm = resolve_effective_param(base_norm, section_pin, live_value, &param_wires_lo);
    let eff_hi_norm = resolve_effective_param(base_norm, section_pin, live_value, &param_wires_hi);

    let lo_param_hz = f64::from(bode_norm_to_freq(eff_lo_norm));
    let hi_param_hz = f64::from(bode_norm_to_freq(eff_hi_norm));

    let low_hz = clamp_freq_hz(
        lo_param_hz
            * octaves_to_ratio_f64(
                cv_min_oct.clamp(-FILTER_CV_OCTAVE_BOUND, FILTER_CV_OCTAVE_BOUND),
            ),
        f64::from(BODE_MIN_HZ),
        sr,
        FILTER_CUTOFF_FALLBACK_HZ,
    ) as f32;
    let high_hz = clamp_freq_hz(
        hi_param_hz
            * octaves_to_ratio_f64(
                cv_max_oct.clamp(-FILTER_CV_OCTAVE_BOUND, FILTER_CV_OCTAVE_BOUND),
            ),
        f64::from(BODE_MIN_HZ),
        sr,
        FILTER_CUTOFF_FALLBACK_HZ,
    ) as f32;

    let up_dist = (high_hz - flt.cutoff_hz).abs();
    let down_dist = (flt.cutoff_hz - low_hz).abs();
    let peak_hz = if up_dist >= down_dist {
        high_hz
    } else {
        low_hz
    };
    ((peak_hz - flt.cutoff_hz).abs() > FILTER_MOD_VISIBLE_DELTA_HZ).then_some(peak_hz)
}

/// Evaluate the live-modulated effective [`NodeBody`] for `node_id` under `eval_ctx`.
pub fn resolve_effective_body(
    project: &Project,
    node_id: NodeId,
    eval_ctx: &ControlEvalCtx<'_>,
) -> Option<NodeBody> {
    let node = project.graph.node(node_id)?;
    let mut effective_body = node.body.clone();
    for spec in effective_body.param_specs() {
        if spec.policy != UpdatePolicy::Structural {
            if let Some(eff) = resolve_live_param_norm(
                &project.graph,
                ParamTarget::node(node_id, spec.id),
                eval_ctx,
            ) {
                let _ = effective_body.write_param_norm(spec.id, eff);
            }
        }
    }
    Some(effective_body)
}

/// Build the studio [`DspParamRowView`] list for `node_id` with live modulation and Groove Bank labels.
pub fn build_node_param_rows(
    project: &Project,
    node_id: NodeId,
    selected_param: usize,
    eval_ctx: &ControlEvalCtx<'_>,
    grooves: &FilterGrooveCatalog,
) -> Vec<DspParamRowView> {
    let Some(node) = project.graph.node(node_id) else {
        return Vec::new();
    };
    let specs = node.body.param_specs();
    let sel_idx = selected_param.min(specs.len().saturating_sub(1));
    specs
        .iter()
        .enumerate()
        .map(|(i, spec)| {
            let target = ParamTarget::node(node_id, spec.id);
            let base = node
                .body
                .read_param_norm(spec.id)
                .unwrap_or(spec.default_norm);
            let eff = if spec.policy != UpdatePolicy::Structural {
                resolve_live_param_norm(&project.graph, target, eval_ctx).unwrap_or(base)
            } else {
                base
            };
            DspParamRowView {
                tag: spec.tag.as_upper_char().to_string(),
                label: spec.name.to_string(),
                value_label: format_param_value_with_grooves(
                    project, target, spec.scale, eff, grooves,
                ),
                base_norm: base,
                effective_norm: eff,
                default_norm: spec.default_norm,
                bipolar: spec.scale.is_bipolar(),
                modulated: (eff - base).abs() > 1e-3,
                selected: i == sel_idx,
            }
        })
        .collect()
}

/// Primary analytical curve `[x_norm, y_norm]` for any node body under `eval_ctx`.
pub fn eval_primary_curve(
    project: &Project,
    node_id: NodeId,
    bins: usize,
    eval_ctx: &ControlEvalCtx<'_>,
) -> Vec<[f32; 2]> {
    let n_bins = bins.max(MIN_CURVE_PLOT_BINS);
    let Some(effective_body) = resolve_effective_body(project, node_id, eval_ctx) else {
        return Vec::new();
    };
    eval_body_curve(&effective_body, n_bins, DEFAULT_PLOT_SR)
}

/// Compact 1D `[0.0, 1.0]` faceplate sparkline curve for resting/Hero Starfield cards.
pub fn eval_faceplate_sparkline(
    project: &Project,
    node_id: NodeId,
    bins: usize,
    eval_ctx: &ControlEvalCtx<'_>,
) -> Vec<f32> {
    eval_primary_curve(project, node_id, bins, eval_ctx)
        .into_iter()
        .map(|[_, y]| y.clamp(0.0, 1.0))
        .collect()
}

pub(crate) fn eval_body_curve(body: &NodeBody, n_bins: usize, sr: f64) -> Vec<[f32; 2]> {
    let n = n_bins.max(MIN_CURVE_PLOT_BINS);
    match body {
        NodeBody::Curve(spec) => {
            let len = f32::from(spec.length_steps.max(1));
            let (vmin, vmax) = spec.domain.value_bounds();
            let span = (vmax - vmin).max(1e-4);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    [t, ((spec.sample(t * len) - vmin) / span).clamp(0.0, 1.0)]
                })
                .collect()
        }
        NodeBody::Env(env) => eval_modular_env_curve(env.to_dsp_params(), n)
            .into_iter()
            .map(|(x, y)| [x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)])
            .collect(),
        NodeBody::Filter(flt) => (0..n)
            .map(|i| {
                let t = i as f32 / (n - 1) as f32;
                let freq = f64::from(bode_norm_to_freq(t));
                let db = filter_mix_magnitude_db(
                    flt.mode,
                    flt.cutoff_hz,
                    flt.resonance,
                    flt.mix,
                    freq,
                    sr,
                ) as f32;
                [t, filter_db_to_norm(db)]
            })
            .collect(),
        NodeBody::Eq(eq) => (0..n)
            .map(|i| {
                let t = i as f32 / (n - 1) as f32;
                let freq = f64::from(bode_norm_to_freq(t));
                let db = eq_response_db(eq, freq, sr) as f32;
                [t, eq_db_to_norm(db)]
            })
            .collect(),
        NodeBody::Compressor(comp) => {
            let mix = comp.mix.clamp(0.0, 1.0);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let in_db = COMPRESSOR_PLOT_DB_MIN + t * COMPRESSOR_PLOT_DB_SPAN;
                    let gr =
                        soft_knee_gr_db(in_db, comp.threshold_db, comp.ratio, COMPRESSOR_KNEE_DB);
                    let wet_db = in_db - gr + comp.makeup_db;
                    let out_db = in_db * (1.0 - mix) + wet_db * mix;
                    [
                        t,
                        dynamics_db_to_norm(
                            out_db,
                            COMPRESSOR_PLOT_DB_MIN,
                            COMPRESSOR_PLOT_DB_SPAN,
                        ),
                    ]
                })
                .collect()
        }
        NodeBody::Limiter(lim) => {
            let mix = lim.mix.clamp(0.0, 1.0);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let in_db = LIMITER_PLOT_DB_MIN + t * LIMITER_PLOT_DB_SPAN;
                    let driven = in_db + lim.input_drive_db;
                    let gr =
                        soft_knee_gr_db(driven, lim.ceiling_db, f32::INFINITY, LIMITER_KNEE_DB);
                    let wet_db = driven - gr;
                    let out_db = in_db * (1.0 - mix) + wet_db * mix;
                    [
                        t,
                        dynamics_db_to_norm(out_db, LIMITER_PLOT_DB_MIN, LIMITER_PLOT_DB_SPAN),
                    ]
                })
                .collect()
        }
        NodeBody::Drive(drv) => {
            let patch = DrivePatch {
                mode: drv.mode,
                drive: drv.drive,
                asymmetry: drv.asymmetry,
                tone_hz: drv.tone_hz,
                output_db: drv.output_db,
                mix: drv.mix,
            };
            let span = DRIVE_PLOT_AMP_LIMIT * 2.0;
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let x = t * 2.0 - 1.0;
                    let y = drive_transfer_sample(x, &patch);
                    [
                        t,
                        ((y.clamp(-DRIVE_PLOT_AMP_LIMIT, DRIVE_PLOT_AMP_LIMIT)
                            + DRIVE_PLOT_AMP_LIMIT)
                            / span)
                            .clamp(0.0, 1.0),
                    ]
                })
                .collect()
        }
        NodeBody::LoFi(lofi) => {
            let span = LOFI_PLOT_AMP_LIMIT * 2.0;
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let x = t * 2.0 - 1.0;
                    let y = lofi_transfer_sample(x, lofi.bits, lofi.mix);
                    [
                        t,
                        ((y.clamp(-LOFI_PLOT_AMP_LIMIT, LOFI_PLOT_AMP_LIMIT)
                            + LOFI_PLOT_AMP_LIMIT)
                            / span)
                            .clamp(0.0, 1.0),
                    ]
                })
                .collect()
        }
        NodeBody::Delay(del) => {
            let tap_count = 7_usize;
            let fb = del.feedback.clamp(0.0, 0.96);
            let mix = del.mix.clamp(0.0, 1.0);
            let dry = 1.0 - mix * 0.5;
            let spacing = (del.steps.clamp(0.5, 16.0) / 16.0).clamp(0.08, 0.22);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let mut amp = dry * (-((t - 0.03) / 0.018).powi(2)).exp();
                    for k in 1..=tap_count {
                        let center = 0.03 + (k as f32) * spacing;
                        if center > 0.98 {
                            break;
                        }
                        let tap_amp = mix * fb.powi((k - 1) as i32);
                        let width = 0.016;
                        amp = amp.max(tap_amp * (-((t - center) / width).powi(2)).exp());
                    }
                    [t, amp.clamp(0.0, 1.0)]
                })
                .collect()
        }
        NodeBody::Reverb(rev) => {
            let horizon = (rev.decay_seconds.clamp(0.2, 12.0) * 1.15).max(1.0);
            let pre_s = rev.predelay_ms.clamp(0.0, 200.0) / 1000.0;
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let t_sec = t * horizon;
                    let env = if t_sec < pre_s {
                        0.0
                    } else {
                        reverb_rt60_envelope(rev.decay_seconds, t_sec - pre_s)
                    };
                    [t, env.clamp(0.0, 1.0)]
                })
                .collect()
        }
        NodeBody::Chorus(ch) => {
            let depth = ch.depth.clamp(0.0, 1.0);
            let cycles = (ch.rate_hz.clamp(0.1, 6.0) * 0.85).clamp(1.0, 3.0);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let ph = t * cycles * std::f32::consts::TAU;
                    let y = 0.5 + 0.42 * depth * ph.sin();
                    [t, y.clamp(0.0, 1.0)]
                })
                .collect()
        }
        NodeBody::Vco(vco) => {
            let phase_off = vco.phase_deg / 360.0;
            let amp = (0.35 + 0.65 * vco.level.clamp(0.0, 1.0)).min(1.0);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let ph = (t * 2.0 + phase_off).rem_euclid(1.0);
                    let s = ideal_waveform(vco.waveform, ph, vco.pulse_width) * amp;
                    [t, (0.5 + s * 0.45).clamp(0.0, 1.0)]
                })
                .collect()
        }
        NodeBody::Resonator(res) => {
            let base_hz = f64::from(res.fixed_hz.clamp(40.0, 4_000.0));
            let modes = resonator_mode_descriptors(
                res.mode,
                base_hz,
                res.structure,
                res.decay_ms,
                res.brightness,
                res.position,
                sr,
            );
            let max_gain = modes
                .iter()
                .filter(|m| m.active)
                .map(|m| m.gain as f32)
                .fold(0.0_f32, f32::max)
                .max(1e-4);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let mut peak = 0.0_f32;
                    for m in &modes {
                        if !m.active
                            || m.freq_hz < f64::from(BODE_MIN_HZ)
                            || m.freq_hz > f64::from(BODE_MAX_HZ)
                        {
                            continue;
                        }
                        let mx = bode_freq_to_norm(m.freq_hz as f32);
                        let dx = (t - mx) / 0.011;
                        let height = (m.gain as f32 / max_gain).clamp(0.0, 1.0);
                        peak = peak.max(height * (-dx * dx).exp());
                    }
                    [t, peak.clamp(0.0, 1.0)]
                })
                .collect()
        }
        NodeBody::Noise(ns) => {
            let slope_db_per_oct = match ns.color {
                NoiseColor::White => 0.0_f64,
                NoiseColor::Pink => -3.0_f64,
            };
            let lvl_db = lin_to_db_f64(f64::from(ns.level.clamp(0.02, 1.0)));
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let freq = f64::from(bode_norm_to_freq(t));
                    let oct_from_1k = (freq / 1000.0).log2();
                    let color_db = slope_db_per_oct * oct_from_1k;
                    let hp_db = if ns.highpass_hz > 22.0 {
                        filter_magnitude_db(FilterMode::HighPass, ns.highpass_hz, 0.0, freq, sr)
                    } else {
                        0.0
                    };
                    let lp_db = if ns.lowpass_hz < 19_500.0 {
                        filter_magnitude_db(FilterMode::LowPass, ns.lowpass_hz, 0.0, freq, sr)
                    } else {
                        0.0
                    };
                    let total_db = (color_db + hp_db + lp_db + lvl_db) as f32;
                    [
                        t,
                        dynamics_db_to_norm(total_db, NOISE_PLOT_DB_MIN, NOISE_PLOT_DB_SPAN),
                    ]
                })
                .collect()
        }
        NodeBody::Lfo(lfo) => {
            const SH_PREVIEW_STEPS: [f64; 8] = [0.65, -0.42, 0.90, 0.12, -0.84, 0.35, -0.18, 0.72];
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let ph = f64::from((t * 2.0).rem_euclid(1.0));
                    let sh = SH_PREVIEW_STEPS[((ph * 4.0).floor() as usize + (i / 16)) % 8];
                    let raw = eval_lfo_shape_f64(lfo.shape, ph, sh) as f32;
                    let y = if lfo.bipolar {
                        0.5 + raw * 0.44
                    } else {
                        0.08 + ((raw + 1.0) * 0.5) * 0.84
                    };
                    [t, y.clamp(0.0, 1.0)]
                })
                .collect()
        }
        NodeBody::Vca(vca) => {
            let gain = vca.gain.clamp(0.0, 2.0);
            let bias = vca.bias.clamp(0.0, 1.0);
            (0..n)
                .map(|i| {
                    let t = i as f32 / (n - 1) as f32;
                    let y = ((bias + t * (1.0 - bias)) * gain * 0.5).clamp(0.0, 1.0);
                    [t, y]
                })
                .collect()
        }
        _ => (0..n).map(|i| [i as f32 / (n - 1) as f32, 0.5]).collect(),
    }
}

/// Build the full [`DspPlotView`] + primary curve + isolated dry/bus scope waveform
/// for any DSP / synth / modulation node.
pub fn build_dsp_plot_view(
    project: &Project,
    node_id: NodeId,
    selected_param: usize,
    eval_ctx: &ControlEvalCtx<'_>,
    grooves: &FilterGrooveCatalog,
    telemetry: &AudioTelemetry,
    audition_active: bool,
) -> Option<(Vec<[f32; 2]>, Vec<f32>, DspPlotView)> {
    let node = project.graph.node(node_id)?;
    let mut eff_body = resolve_effective_body(project, node_id, eval_ctx)?;
    let sr = f64::from(telemetry.sample_rate.max(FALLBACK_AUDIO_SAMPLE_RATE_HZ));
    let n_bins = DEFAULT_CURVE_PLOT_BINS;

    // Apply live rhythmic groove envelope modulation to `eff_body` when playing so the primary
    // Bode curve & handle sweep smoothly in sync with the active Groove Bank slot!
    if telemetry.playing {
        if let NodeBody::Filter(flt) = &mut eff_body {
            if flt.env_amount.abs() > 1e-6 {
                let pat = grooves.compiled(flt.env_pattern);
                if pat.length > 0 {
                    let (_, env_lvl) = RhythmicEnv::eval_at(
                        &pat,
                        eval_ctx.song_step,
                        eval_ctx.bpm,
                        flt.env_decay_ms,
                    );
                    if env_lvl > 1e-4 {
                        let oct = (f64::from(flt.env_amount) * f64::from(env_lvl))
                            .clamp(-FILTER_CV_OCTAVE_BOUND, FILTER_CV_OCTAVE_BOUND);
                        flt.cutoff_hz = clamp_freq_hz(
                            f64::from(flt.cutoff_hz) * octaves_to_ratio_f64(oct),
                            f64::from(BODE_MIN_HZ),
                            sr,
                            FILTER_CUTOFF_FALLBACK_HZ,
                        ) as f32;
                    }
                }
            }
        }
    }

    let primary = eval_body_curve(&eff_body, n_bins, sr);
    let specs = node.body.param_specs();
    let sel_idx = selected_param.min(specs.len().saturating_sub(1));
    let params = build_node_param_rows(project, node_id, selected_param, eval_ctx, grooves);

    let dyn_meter = telemetry
        .dynamics_meters
        .get(&node_id)
        .copied()
        .unwrap_or_default();

    let is_voice_or_mod_node = matches!(
        &node.body,
        NodeBody::Vco(_)
            | NodeBody::Resonator(_)
            | NodeBody::Noise(_)
            | NodeBody::Env(_)
            | NodeBody::Lfo(_)
            | NodeBody::Vca(_)
            | NodeBody::Filter(_)
            | NodeBody::Drive(_)
            | NodeBody::LoFi(_)
    );
    let is_audio_in = matches!(&node.body, NodeBody::AudioIn(_));
    let (live_waveform, scope_label) = if is_audio_in {
        (telemetry.input_waveform.clone(), "INPUT SCOPE".to_string())
    } else if let Some(dry) = telemetry.node_waveforms.get(&node_id) {
        (dry.clone(), "DRY VOICE SCOPE".to_string())
    } else if is_voice_or_mod_node {
        (Vec::new(), "DRY VOICE SCOPE".to_string())
    } else if telemetry.playing || audition_active {
        (telemetry.master_waveform.clone(), "BUS SCOPE".to_string())
    } else {
        (Vec::new(), "BUS SCOPE".to_string())
    };

    let node_act = telemetry
        .node_activity
        .get(&node_id)
        .copied()
        .unwrap_or(0.0)
        .abs();
    let act_norm = meter_level_to_norm(node_act);
    let (level_norm, level_hold_norm, show_level_meter) = if is_audio_in {
        (
            [
                meter_level_to_norm(telemetry.input.peak[0]),
                meter_level_to_norm(telemetry.input.peak[1]),
            ],
            [
                meter_level_to_norm(telemetry.input.peak_hold[0]),
                meter_level_to_norm(telemetry.input.peak_hold[1]),
            ],
            true,
        )
    } else if matches!(body_domain(&node.body), SignalKind::Audio) {
        ([act_norm, act_norm], [act_norm, act_norm], true)
    } else {
        ([0.0, 0.0], [0.0, 0.0], false)
    };

    let (
        kind,
        badge,
        subtitle,
        x_axis_label,
        y_axis_label,
        reference_samples,
        reference_label,
        handles,
        readouts,
        show_gr_meter,
        show_scope,
    ) = match &eff_body {
        NodeBody::Eq(eq) => {
            let flat = vec![[0.0, 0.5], [1.0, 0.5]];
            let hpf_x = bode_freq_to_norm(eq.hpf_hz);
            let low_x = bode_freq_to_norm(EQ_LOW_SHELF_HANDLE_HZ);
            let mid_x = bode_freq_to_norm(eq.mid_hz);
            let hi_x = bode_freq_to_norm(EQ_HIGH_SHELF_HANDLE_HZ);
            let handles = vec![
                DspHandleView {
                    x_norm: hpf_x,
                    y_norm: eq_db_to_norm(eq_response_db(eq, f64::from(eq.hpf_hz), sr) as f32),
                    label: format!("HPF {:.0}Hz", eq.hpf_hz),
                    selected: sel_idx == 0,
                },
                DspHandleView {
                    x_norm: low_x,
                    y_norm: eq_db_to_norm(
                        eq_response_db(eq, f64::from(EQ_LOW_SHELF_HANDLE_HZ), sr) as f32,
                    ),
                    label: format!("LOW {:+.1}dB", eq.low_db),
                    selected: sel_idx == 1,
                },
                DspHandleView {
                    x_norm: mid_x,
                    y_norm: eq_db_to_norm(eq_response_db(eq, f64::from(eq.mid_hz), sr) as f32),
                    label: format!("MID {:+.1}dB @ {:.0}Hz", eq.mid_db, eq.mid_hz),
                    selected: sel_idx == 2 || sel_idx == 3 || sel_idx == 4,
                },
                DspHandleView {
                    x_norm: hi_x,
                    y_norm: eq_db_to_norm(
                        eq_response_db(eq, f64::from(EQ_HIGH_SHELF_HANDLE_HZ), sr) as f32,
                    ),
                    label: format!("HIGH {:+.1}dB", eq.high_db),
                    selected: sel_idx == 5,
                },
            ];
            let readouts = vec![
                format!("HPF {:.0}Hz", eq.hpf_hz),
                format!("Low {:+.1}dB", eq.low_db),
                format!("Mid {:+.1}dB (Q {:.2})", eq.mid_db, eq.mid_q),
                format!("High {:+.1}dB", eq.high_db),
            ];
            (
                DspPlotKind::Eq,
                "3-BAND EQ",
                "Bode Magnitude Response".to_string(),
                "20 Hz · 100 Hz · 1 kHz · 10 kHz · 20 kHz".to_string(),
                "+18 dB / 0 dB / -18 dB".to_string(),
                flat,
                Some("0 dB".to_string()),
                handles,
                readouts,
                false,
                true,
            )
        }
        NodeBody::Filter(flt) => {
            let cutoff_x = bode_freq_to_norm(flt.cutoff_hz);
            let cutoff_db = filter_mix_magnitude_db(
                flt.mode,
                flt.cutoff_hz,
                flt.resonance,
                flt.mix,
                f64::from(flt.cutoff_hz),
                sr,
            ) as f32;
            let cutoff_y = filter_db_to_norm(cutoff_db);

            let base_flt = match &node.body {
                NodeBody::Filter(bf) => *bf,
                _ => *flt,
            };
            let (ref_curve, ref_lbl) =
                if (base_flt.cutoff_hz - flt.cutoff_hz).abs() > FILTER_MOD_VISIBLE_DELTA_HZ {
                    (
                        eval_body_curve(&NodeBody::Filter(base_flt), n_bins, sr),
                        Some(format!("Base {:.0}Hz", base_flt.cutoff_hz)),
                    )
                } else if let Some(peak_hz) = compute_filter_mod_peak_hz_with_grooves(
                    project,
                    node_id,
                    flt,
                    eval_ctx,
                    Some(grooves),
                    sr,
                ) {
                    let mut mod_flt = *flt;
                    mod_flt.cutoff_hz = peak_hz;
                    (
                        eval_body_curve(&NodeBody::Filter(mod_flt), n_bins, sr),
                        Some(format!("Mod Peak {:.0}Hz", peak_hz)),
                    )
                } else {
                    (Vec::new(), None)
                };

            let handles = vec![DspHandleView {
                x_norm: cutoff_x,
                y_norm: cutoff_y,
                label: format!("{:.0}Hz · Q {:.0}%", flt.cutoff_hz, flt.resonance * 100.0),
                selected: true,
            }];
            let mut readouts = vec![
                format!("{:?}", flt.mode),
                format!("Cut {:.0}Hz", flt.cutoff_hz),
                format!("Res {:.0}%", flt.resonance * 100.0),
                format!("Mix {:.0}%", flt.mix * 100.0),
            ];
            if flt.env_amount.abs() > 1e-4 {
                if let Some(g) = grooves.get(flt.env_pattern) {
                    readouts.push(format!(
                        "[{:02}] {} {:+.1}oct",
                        flt.env_pattern, g.name, flt.env_amount
                    ));
                } else {
                    readouts.push(format!("Env {:+.1}oct", flt.env_amount));
                }
            }
            (
                DspPlotKind::Filter,
                "ZDF FILTER",
                "Magnitude Response".to_string(),
                "20 Hz · 100 Hz · 1 kHz · 10 kHz · 20 kHz".to_string(),
                "+18 dB / 0 dB / -36 dB".to_string(),
                ref_curve,
                ref_lbl,
                handles,
                readouts,
                false,
                true,
            )
        }
        NodeBody::Compressor(comp) => {
            let unity = vec![[0.0, 0.0], [1.0, 1.0]];
            let thr_x = dynamics_db_to_norm(
                comp.threshold_db,
                COMPRESSOR_PLOT_DB_MIN,
                COMPRESSOR_PLOT_DB_SPAN,
            );
            let gr_at_thr = soft_knee_gr_db(
                comp.threshold_db,
                comp.threshold_db,
                comp.ratio,
                COMPRESSOR_KNEE_DB,
            );
            let out_at_thr = comp.threshold_db - gr_at_thr * comp.mix + comp.makeup_db * comp.mix;
            let thr_y =
                dynamics_db_to_norm(out_at_thr, COMPRESSOR_PLOT_DB_MIN, COMPRESSOR_PLOT_DB_SPAN);
            let handles = vec![DspHandleView {
                x_norm: thr_x,
                y_norm: thr_y,
                label: format!("Thr {:.1}dB · {:.1}:1", comp.threshold_db, comp.ratio),
                selected: true,
            }];
            let readouts = vec![
                format!("Thr {:.1}dB", comp.threshold_db),
                format!("Ratio {:.1}:1", comp.ratio),
                format!("Knee {:.0}dB", COMPRESSOR_KNEE_DB),
                format!("GR -{:.1}dB", dyn_meter.gain_reduction_db),
            ];
            (
                DspPlotKind::Compressor,
                "COMPRESSOR",
                "Soft-Knee Gain Transfer".to_string(),
                "Input -60 dB ──────────── 0 dB".to_string(),
                "Out 0 dB / -60 dB".to_string(),
                unity,
                Some("1:1".to_string()),
                handles,
                readouts,
                true,
                false,
            )
        }
        NodeBody::Limiter(lim) => {
            let unity = vec![[0.0, 0.0], [1.0, 1.0]];
            let ceil_x = dynamics_db_to_norm(
                lim.ceiling_db - lim.input_drive_db,
                LIMITER_PLOT_DB_MIN,
                LIMITER_PLOT_DB_SPAN,
            );
            let ceil_y =
                dynamics_db_to_norm(lim.ceiling_db, LIMITER_PLOT_DB_MIN, LIMITER_PLOT_DB_SPAN);
            let handles = vec![DspHandleView {
                x_norm: ceil_x,
                y_norm: ceil_y,
                label: format!("Ceil {:.1}dB", lim.ceiling_db),
                selected: true,
            }];
            let readouts = vec![
                format!("Ceil {:.1}dB", lim.ceiling_db),
                format!("Drive {:+.1}dB", lim.input_drive_db),
                format!("Rel {:.0}ms", lim.release_ms),
                format!("GR -{:.1}dB", dyn_meter.gain_reduction_db),
            ];
            (
                DspPlotKind::Limiter,
                "LIMITER",
                "Brickwall Gain Transfer".to_string(),
                "Input -48 dB ────────── +12 dB".to_string(),
                "Out +12 dB / -48 dB".to_string(),
                unity,
                Some("1:1".to_string()),
                handles,
                readouts,
                true,
                false,
            )
        }
        NodeBody::Drive(drv) => {
            let span = DRIVE_PLOT_AMP_LIMIT * 2.0;
            let dry_diag = vec![
                [0.0, (DRIVE_PLOT_AMP_LIMIT - 1.0) / span],
                [1.0, (DRIVE_PLOT_AMP_LIMIT + 1.0) / span],
            ];
            let readouts = vec![
                format!("{:?}", drv.mode),
                format!("Drive {:.0}%", drv.drive * 100.0),
                format!("Asym {:+.0}%", drv.asymmetry * 100.0),
                format!(
                    "Wet {:.0}% / Dry {:.0}%",
                    drv.mix * 100.0,
                    (1.0 - drv.mix) * 100.0
                ),
            ];
            (
                DspPlotKind::Drive,
                "WAVESHAPER",
                "Transfer Curve".to_string(),
                "Input -1.0 ────── 0.0 ────── +1.0".to_string(),
                "Out +1.5 / 0 / -1.5".to_string(),
                dry_diag,
                Some("Dry 1:1".to_string()),
                Vec::new(),
                readouts,
                false,
                true,
            )
        }
        NodeBody::LoFi(lofi) => {
            let span = LOFI_PLOT_AMP_LIMIT * 2.0;
            let dry_diag = vec![
                [0.0, (LOFI_PLOT_AMP_LIMIT - 1.0) / span],
                [1.0, (LOFI_PLOT_AMP_LIMIT + 1.0) / span],
            ];
            let readouts = vec![
                format!("{:.1} bit", lofi.bits),
                format!("{:.1} kHz", lofi.rate_hz / 1000.0),
                format!(
                    "Wet {:.0}% / Dry {:.0}%",
                    lofi.mix * 100.0,
                    (1.0 - lofi.mix) * 100.0
                ),
            ];
            (
                DspPlotKind::LoFi,
                "LO-FI",
                "Quantizer Staircase Transfer".to_string(),
                "Input -1.0 ────── 0.0 ────── +1.0".to_string(),
                "Out +1.0 / 0 / -1.0".to_string(),
                dry_diag,
                Some("Dry 1:1".to_string()),
                Vec::new(),
                readouts,
                false,
                true,
            )
        }
        NodeBody::Delay(del) => {
            let spacing = (del.steps.clamp(0.5, 16.0) / 16.0).clamp(0.08, 0.22);
            let fb = del.feedback.clamp(0.0, 0.96);
            let mix = del.mix.clamp(0.0, 1.0);
            let mut handles = Vec::new();
            for k in 1..=5_usize {
                let x = 0.03 + (k as f32) * spacing;
                if x > 0.96 {
                    break;
                }
                let y = (mix * fb.powi((k - 1) as i32)).clamp(0.0, 1.0);
                let side = match del.mode {
                    DelayMode::PingPong => {
                        if k % 2 == 1 {
                            "L"
                        } else {
                            "R"
                        }
                    }
                    DelayMode::Stereo => "LR",
                };
                handles.push(DspHandleView {
                    x_norm: x,
                    y_norm: y,
                    label: format!("T{k} {side}"),
                    selected: k == 1,
                });
            }
            let steps_txt = if (del.steps - 1.0).abs() < 0.05 {
                "1.0 step".to_string()
            } else {
                format!("{:.1} steps", del.steps)
            };
            let readouts = vec![
                format!("{:?}", del.mode),
                steps_txt,
                format!("FB {:.0}%", del.feedback * 100.0),
                format!("Mix {:.0}%", del.mix * 100.0),
            ];
            (
                DspPlotKind::Delay,
                "DELAY",
                "Tap & Feedback Decay".to_string(),
                "Dry ────── Echo Taps ────── Tail".to_string(),
                "Level 100% / 0%".to_string(),
                Vec::new(),
                None,
                handles,
                readouts,
                false,
                true,
            )
        }
        NodeBody::Reverb(rev) => {
            let horizon = (rev.decay_seconds.clamp(0.2, 12.0) * 1.15).max(1.0);
            let pre_s = rev.predelay_ms.clamp(0.0, 200.0) / 1000.0;
            let hf_curve: Vec<[f32; 2]> = (0..n_bins)
                .map(|i| {
                    let t = i as f32 / (n_bins - 1) as f32;
                    let t_sec = t * horizon;
                    let env = if t_sec < pre_s {
                        0.0
                    } else {
                        reverb_hf_rt60_envelope(rev.decay_seconds, rev.damping_hz, t_sec - pre_s)
                    };
                    [t, env.clamp(0.0, 1.0)]
                })
                .collect();
            let pre_x = (pre_s / horizon).clamp(0.0, 0.95);
            let handles = vec![DspHandleView {
                x_norm: pre_x,
                y_norm: 0.98,
                label: format!("Pre {:.0}ms", rev.predelay_ms),
                selected: true,
            }];
            let readouts = vec![
                format!("RT60 {:.2}s", rev.decay_seconds),
                format!("Damp {:.1}kHz", rev.damping_hz / 1000.0),
                format!("Size {:.0}%", rev.size * 100.0),
                format!("Mix {:.0}%", rev.mix * 100.0),
            ];
            (
                DspPlotKind::Reverb,
                "REVERB",
                "RT60 & HF Damping Envelope".to_string(),
                format!("0.0s ────────── {:.1}s", horizon),
                "0 dB / -60 dB".to_string(),
                hf_curve,
                Some("HF Damped".to_string()),
                handles,
                readouts,
                false,
                true,
            )
        }
        NodeBody::Chorus(ch) => {
            let depth = ch.depth.clamp(0.0, 1.0);
            let width = ch.width.clamp(0.0, 1.0);
            let cycles = (ch.rate_hz.clamp(0.1, 6.0) * 0.85).clamp(1.0, 3.0);
            let phase_shift = width * std::f32::consts::FRAC_PI_2;
            let right_lfo: Vec<[f32; 2]> = (0..n_bins)
                .map(|i| {
                    let t = i as f32 / (n_bins - 1) as f32;
                    let ph = t * cycles * std::f32::consts::TAU + phase_shift;
                    [t, (0.5 + 0.42 * depth * ph.sin()).clamp(0.0, 1.0)]
                })
                .collect();
            let readouts = vec![
                format!("Rate {:.2}Hz", ch.rate_hz),
                format!("Depth {:.0}%", ch.depth * 100.0),
                format!("Width {:.0}%", ch.width * 100.0),
                format!("Mix {:.0}%", ch.mix * 100.0),
            ];
            (
                DspPlotKind::Chorus,
                "CHORUS",
                "Quadrature LFO Phase / Depth".to_string(),
                "LFO Cycle (L primary · R phase-shifted)".to_string(),
                "+Depth / 0 / -Depth".to_string(),
                right_lfo,
                Some("R Phase".to_string()),
                Vec::new(),
                readouts,
                false,
                true,
            )
        }
        NodeBody::Vco(vco) => {
            let ref_wave = if vco.unison_voices > 1 {
                let phase_off = (vco.phase_deg / 360.0) + 0.08;
                let amp = (0.35 + 0.65 * vco.level.clamp(0.0, 1.0)).min(1.0);
                (0..n_bins)
                    .map(|i| {
                        let t = i as f32 / (n_bins - 1) as f32;
                        let ph = (t * 2.04 + phase_off).rem_euclid(1.0);
                        let s = ideal_waveform(vco.waveform, ph, vco.pulse_width) * amp;
                        [t, (0.5 + s * 0.45).clamp(0.0, 1.0)]
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let readouts = vec![
                format!("{:?}", vco.waveform),
                format!("PW {:.0}%", vco.pulse_width * 100.0),
                format!("Uni {}×", vco.unison_voices.max(1)),
                format!("Lvl {:.0}%", vco.level * 100.0),
            ];
            (
                DspPlotKind::Vco,
                "VCO",
                "Oscillator Cycle & Dry Scope".to_string(),
                "0° ────── 360° ────── 720°".to_string(),
                "+1.0 / 0.0 / -1.0".to_string(),
                ref_wave,
                (vco.unison_voices > 1).then(|| format!("Unison {}×", vco.unison_voices)),
                Vec::new(),
                readouts,
                false,
                true,
            )
        }
        NodeBody::Resonator(res) => {
            let base_hz = f64::from(res.fixed_hz.clamp(40.0, 4_000.0));
            let modes = resonator_mode_descriptors(
                res.mode,
                base_hz,
                res.structure,
                res.decay_ms,
                res.brightness,
                res.position,
                sr,
            );
            let max_gain = modes
                .iter()
                .filter(|m| m.active)
                .map(|m| m.gain as f32)
                .fold(0.0_f32, f32::max)
                .max(1e-4);
            let mut active_modes: Vec<(usize, f32, f32)> = modes
                .iter()
                .enumerate()
                .filter(|(_, m)| {
                    m.active
                        && m.freq_hz >= f64::from(BODE_MIN_HZ)
                        && m.freq_hz <= f64::from(BODE_MAX_HZ)
                })
                .map(|(idx, m)| {
                    (
                        idx + 1,
                        bode_freq_to_norm(m.freq_hz as f32),
                        (m.gain as f32 / max_gain).clamp(0.0, 1.0),
                    )
                })
                .collect();
            active_modes.sort_by(|a, b| b.2.total_cmp(&a.2));
            let handles = active_modes
                .into_iter()
                .take(4)
                .enumerate()
                .map(|(rank, (mode_num, xn, yn))| DspHandleView {
                    x_norm: xn,
                    y_norm: yn,
                    label: format!("M{mode_num}"),
                    selected: rank == 0,
                })
                .collect();
            let readouts = vec![
                format!("{:?}", res.mode),
                format!("Decay {:.0}ms", res.decay_ms),
                format!("Struc {:.0}%", res.structure * 100.0),
                format!("Bright {:.0}%", res.brightness * 100.0),
            ];
            (
                DspPlotKind::Resonator,
                "RESONATOR",
                "32-Mode Physical Spectrum".to_string(),
                "20 Hz · 100 Hz · 1 kHz · 10 kHz · 20 kHz".to_string(),
                "Modal Energy".to_string(),
                Vec::new(),
                None,
                handles,
                readouts,
                false,
                true,
            )
        }
        NodeBody::Noise(ns) => {
            let hp_x = bode_freq_to_norm(ns.highpass_hz);
            let lp_x = bode_freq_to_norm(ns.lowpass_hz);
            let handles = vec![
                DspHandleView {
                    x_norm: hp_x,
                    y_norm: 0.65,
                    label: format!("HP {:.0}Hz", ns.highpass_hz),
                    selected: sel_idx == 1,
                },
                DspHandleView {
                    x_norm: lp_x,
                    y_norm: 0.65,
                    label: format!("LP {:.0}Hz", ns.lowpass_hz),
                    selected: sel_idx == 2,
                },
            ];
            let readouts = vec![
                format!("{:?}", ns.color),
                format!("HP {:.0}Hz", ns.highpass_hz),
                format!("LP {:.0}Hz", ns.lowpass_hz),
                format!("Lvl {:.0}%", ns.level * 100.0),
            ];
            (
                DspPlotKind::Noise,
                "NOISE",
                "Filtered Spectral Contour".to_string(),
                "20 Hz · 100 Hz · 1 kHz · 10 kHz · 20 kHz".to_string(),
                "Spectral dB".to_string(),
                Vec::new(),
                None,
                handles,
                readouts,
                false,
                true,
            )
        }
        NodeBody::Env(env) => {
            let total_ms =
                (env.delay_ms + env.attack_ms + env.hold_ms + env.decay_ms + env.release_ms)
                    .max(1.0);
            let atk_x = ((env.delay_ms + env.attack_ms) / total_ms).clamp(0.02, 0.92);
            let dec_x = ((env.delay_ms + env.attack_ms + env.hold_ms + env.decay_ms) / total_ms)
                .clamp(atk_x, 0.96);
            let handles = vec![
                DspHandleView {
                    x_norm: atk_x,
                    y_norm: 1.0,
                    label: format!("A {:.0}ms", env.attack_ms),
                    selected: sel_idx == 1,
                },
                DspHandleView {
                    x_norm: dec_x,
                    y_norm: env.sustain.clamp(0.0, 1.0),
                    label: format!("S {:.0}%", env.sustain * 100.0),
                    selected: sel_idx == 3 || sel_idx == 4,
                },
            ];
            let readouts = vec![
                format!("{:?}", env.mode),
                format!("A {:.0}ms", env.attack_ms),
                format!("D {:.0}ms", env.decay_ms),
                format!("S {:.0}% · R {:.0}ms", env.sustain * 100.0, env.release_ms),
            ];
            (
                DspPlotKind::Env,
                "ENVELOPE",
                "Modular ADSR Contour".to_string(),
                format!("0 ms ────────── {:.0} ms", total_ms),
                "100% / 50% / 0%".to_string(),
                Vec::new(),
                None,
                handles,
                readouts,
                false,
                !live_waveform.is_empty(),
            )
        }
        NodeBody::Lfo(lfo) => {
            let rate_txt = if lfo.sync {
                format!("Sync 1/{:.0}", lfo.division_steps)
            } else {
                format!("{:.2} Hz", lfo.rate_hz)
            };
            let readouts = vec![
                format!("{:?}", lfo.shape),
                rate_txt,
                if lfo.bipolar { "Bipolar" } else { "Unipolar" }.to_string(),
                if lfo.retrigger { "Retrig" } else { "Free" }.to_string(),
            ];
            (
                DspPlotKind::Lfo,
                "LFO",
                "Modulation Cycle".to_string(),
                "0° ────── 360° ────── 720°".to_string(),
                if lfo.bipolar {
                    "+1.0 / 0.0 / -1.0"
                } else {
                    "1.0 / 0.5 / 0.0"
                }
                .to_string(),
                Vec::new(),
                None,
                Vec::new(),
                readouts,
                false,
                !live_waveform.is_empty(),
            )
        }
        _ => (
            DspPlotKind::Generic,
            "DSP / MODULE",
            format!("{} Transfer", node.body.kind_label()),
            "Normalized Domain".to_string(),
            "Output".to_string(),
            Vec::new(),
            None,
            Vec::new(),
            vec![node.body.kind_label().to_string()],
            false,
            true,
        ),
    };

    Some((
        primary,
        live_waveform,
        DspPlotView {
            kind,
            badge,
            subtitle,
            x_axis_label,
            y_axis_label,
            reference_samples,
            reference_label,
            handles,
            readouts,
            params,
            gr_db: dyn_meter.gain_reduction_db,
            gr_hold_db: dyn_meter.gr_hold_db,
            show_gr_meter,
            show_scope,
            scope_label,
            level_norm,
            level_hold_norm,
            show_level_meter,
        },
    ))
}
