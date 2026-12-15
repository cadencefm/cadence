//! Song-Mode automation compilation: Master & channel gain/mute, Delay, TB-303 knobs,
//! pan/send, Compressor, Distortion, TR-808/TR-909 per-zone drum controls, and PCF.

use crate::calibration::{
    channel_gain, clamp_spec, delay_feedback, delay_steps, dist_drive, dist_output_db,
    dist_tone_hz, echo_send, ensure_zone_decay_env_in_draft, ensure_zone_filter_in_draft,
    find_drum_zone_id, find_zone_sampler, master_gain, mixer_pan, pcf_cutoff_hz, pcf_decay_ms,
    pcf_env_amount, pcf_env_pattern, pcf_filter_mode_value, pcf_resonance, presence_cutoff_hz,
    resolve_tb303_targets, tb303_waveform_value, CompControl, DrumSdPairSpec, DrumZoneControlSpec,
    DrumZoneParamKind, PcfControl, Tb303Control, Tb303ControlSpec, Tb303PanelState, COMP_CONTROLS,
    ECHO_RETURN_GAIN, PCF_CONTROLS, TB303_CONTROLS, TR808_SD_PAIR, TR808_ZONE_CONTROLS,
    TR909_SD_PAIR, TR909_ZONE_CONTROLS,
};
use crate::patterns::alloc_unique_node_name;
use crate::song::{
    Channel, CompTarget, DelayEvent, DelayGrid, DelaySteps, Knob, MixerEvent, PcfMode, PcfTarget,
    RbsSong, Tb303Event, Tr808Event, Tr808Knob, Tr909Event, Tr909Knob, Waveform303,
};
use cadence_id::{EffectId, ModulationId, NodeId, RackId};
use cadence_model::address::{Address, Target};
use cadence_model::material::kind::ValueUnit;
use cadence_model::material::node::{Body, Node, NodeName};
use cadence_model::material::nodes::{self, MAX_NODES};
use cadence_model::modulation::{self, Modulation, ModulationName, MAX_MODULATIONS};
use cadence_model::project::{Draft, Edit};
use cadence_music::curve::{Point, ValueMode};
use cadence_notation::name;
use cadence_sound::control::InstrumentParam;
use cadence_sound::instrument::{self, drum_keys, ModuleParam, ZoneParam};
use cadence_sound::mixer::{self, EffectParam, MixerParam, RackSend, StripParam, StripRef};
use std::collections::{BTreeMap, HashSet};

pub(crate) fn series_val<T: Copy>(map: &BTreeMap<u32, T>, step: u32, fallback: T) -> T {
    map.range(..=step).next_back().map_or(fallback, |(_, &v)| v)
}

pub(crate) fn series_varies<T: PartialEq>(map: &BTreeMap<u32, T>) -> bool {
    let mut iter = map.values();
    let Some(first) = iter.next() else {
        return false;
    };
    iter.any(|v| v != first)
}

pub(crate) fn union_step_keys<A, B>(
    a: &BTreeMap<u32, A>,
    b: &BTreeMap<u32, B>,
    include_zero: bool,
) -> Vec<u32> {
    let mut steps: Vec<u32> = a.keys().chain(b.keys()).copied().collect();
    if include_zero {
        steps.push(0);
    }
    steps.sort_unstable();
    steps.dedup();
    steps
}

/// Classify whether a `(prev -> next)` breakpoint transition with step gap `dt` and normalized
/// jump `dv` is a stepped jump (requiring a pre-step hold anchor at `next.step - 1`) vs a
/// smooth continuous knob sweep.
#[inline]
fn needs_hold_anchor(dt: u32, dv: f32) -> bool {
    if dt <= 1 {
        return false;
    }
    if dv >= 0.20 {
        return true;
    }
    if dv <= 0.05 && dt <= 16 {
        return false;
    }
    dt > 4
}

/// Douglas-Peucker vertical-error simplification for `ValueMode::Ramp` curves.
fn simplify_ramp_points(pts: &[Point], tol: f32) -> Vec<Point> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    if let Some(first) = keep.first_mut() {
        *first = true;
    }
    if let Some(last) = keep.last_mut() {
        *last = true;
    }
    let mut stack = vec![(0usize, pts.len() - 1)];

    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let (Some(&a), Some(&b)) = (pts.get(lo), pts.get(hi)) else {
            continue;
        };
        let span = f64::from(b.step.saturating_sub(a.step)).max(1.0);
        let mut worst_idx = None;
        let mut worst_err = tol;
        for (idx, pt) in pts.iter().enumerate().take(hi).skip(lo + 1) {
            let t = f64::from(pt.step.saturating_sub(a.step)) / span;
            let interp = a.value + (b.value - a.value) * (t as f32);
            let err = (pt.value - interp).abs();
            if err > worst_err {
                worst_err = err;
                worst_idx = Some(idx);
            }
        }
        if let Some(split) = worst_idx {
            if let Some(flag) = keep.get_mut(split) {
                *flag = true;
            }
            stack.push((lo, split));
            stack.push((split, hi));
        }
    }

    pts.iter()
        .zip(keep)
        .filter_map(|(&pt, k)| k.then_some(pt))
        .collect()
}

/// Compress a step-indexed normalized automation timeline into [`Point`]s guaranteed valid
/// for `Curve::new(total_steps, &points)`.
pub(crate) fn compress_points(
    series: &BTreeMap<u32, f32>,
    mode: ValueMode,
    total_steps: u32,
    forced_steps: Option<&HashSet<u32>>,
) -> Vec<Point> {
    let mut raw: Vec<Point> = Vec::new();
    for (&step, &val) in series {
        if step >= total_steps {
            break;
        }
        let v = if val.is_finite() {
            val.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if raw.last().is_none_or(|prev| (prev.value - v).abs() > 1e-4) {
            raw.push(Point { step, value: v });
        }
    }
    if raw.len() < 2 || mode == ValueMode::Hold {
        return raw;
    }

    let Some((&first, rest)) = raw.split_first() else {
        return raw;
    };
    let mut anchored: Vec<Point> = Vec::with_capacity(raw.len() + 4);
    let mut prev = first;
    anchored.push(prev);
    for &pt in rest {
        let dt = pt.step.saturating_sub(prev.step);
        let dv = (pt.value - prev.value).abs();
        let is_forced = forced_steps.is_some_and(|set| set.contains(&pt.step));
        if dt > 1 && (is_forced || needs_hold_anchor(dt, dv)) {
            anchored.push(Point {
                step: pt.step - 1,
                value: prev.value,
            });
        }
        anchored.push(pt);
        prev = pt;
    }
    if let Some(&last) = anchored.last() {
        if last.step + 1 < total_steps {
            anchored.push(Point {
                step: total_steps - 1,
                value: last.value,
            });
        }
    }
    simplify_ramp_points(&anchored, 1.5e-3)
}

/// Pre-extracted Song-Mode initial states and shared FX/mixer timelines.
pub(crate) struct FxTimelines {
    pub total_steps: u32,
    pub init_303: [Tb303PanelState; 2],
    pub init_808_knobs: [Knob; Tr808Knob::COUNT],
    pub init_909_knobs: [Knob; Tr909Knob::COUNT],
    pub init_delay_en: bool,
    pub init_delay_steps: DelaySteps,
    pub init_delay_grid: DelayGrid,
    pub init_delay_fb: Knob,
    pub init_delay_pan: Knob,
    pub init_dist_en: bool,
    pub init_dist_amt: Knob,
    pub init_dist_shape: Knob,
    pub init_pcf_en: bool,
    pub init_pcf_cutoff: Knob,
    pub init_pcf_res: Knob,
    pub init_pcf_env_amt: Knob,
    pub init_pcf_env_pat: Knob,
    pub init_pcf_env_decay: Knob,
    pub init_pcf_mode: PcfMode,
    pub init_comp_en: bool,
    pub init_comp_amt: Knob,
    pub init_comp_thresh: Knob,
    pub init_master_lvl: Knob,
    pub master_lvl_series: BTreeMap<u32, Knob>,
    pub init_comp_target: CompTarget,
    pub init_pcf_target: PcfTarget,
    pub comp_tgt: BTreeMap<u32, CompTarget>,
    pub comp_en: BTreeMap<u32, bool>,
    pub comp_amt: BTreeMap<u32, Knob>,
    pub comp_thresh: BTreeMap<u32, Knob>,
    pub pcf_tgt: BTreeMap<u32, PcfTarget>,
    pub pcf_en: BTreeMap<u32, bool>,
    pub pcf_cutoff: BTreeMap<u32, Knob>,
    pub pcf_res: BTreeMap<u32, Knob>,
    pub pcf_env_amt: BTreeMap<u32, Knob>,
    pub pcf_env_pat: BTreeMap<u32, Knob>,
    pub pcf_env_decay: BTreeMap<u32, Knob>,
    pub pcf_mode: BTreeMap<u32, PcfMode>,
    pub dist_en: BTreeMap<u32, bool>,
    pub dist_amt: BTreeMap<u32, Knob>,
    pub dist_shape: BTreeMap<u32, Knob>,
    pub ch_init_en: [bool; 4],
    pub ch_en_series: [BTreeMap<u32, bool>; 4],
    pub ch_init_lvl: [Knob; 4],
    pub ch_lvl_series: [BTreeMap<u32, Knob>; 4],
    pub ch_init_pan: [Knob; 4],
    pub ch_send_series: [BTreeMap<u32, Knob>; 4],
    pub ch_init_dist: [bool; 4],
    pub ch_dist_series: [BTreeMap<u32, bool>; 4],
    pub dist_activity_steps: [Vec<u32>; 4],
    pub del_pan_series: BTreeMap<u32, Knob>,
}

impl FxTimelines {
    pub(crate) fn first_active_dist(&self, ch: Channel) -> Option<u32> {
        let c = ch.index();
        let steps = self.dist_activity_steps.get(c)?;
        let ch_series = self.ch_dist_series.get(c)?;
        let ch_init = self.ch_init_dist.get(c).copied().unwrap_or(false);
        steps
            .iter()
            .copied()
            .chain(std::iter::once(0))
            .filter(|&s| {
                s < self.total_steps
                    && series_val(ch_series, s, ch_init)
                    && series_val(&self.dist_en, s, self.init_dist_en)
            })
            .min()
    }

    pub(crate) fn first_active_pcf(&self, ch: Channel) -> Option<u32> {
        union_step_keys(&self.pcf_tgt, &self.pcf_en, true)
            .into_iter()
            .find(|&s| {
                s < self.total_steps
                    && series_val(&self.pcf_en, s, self.init_pcf_en)
                    && series_val(&self.pcf_tgt, s, self.init_pcf_target) == PcfTarget::Channel(ch)
            })
    }

    pub(crate) fn first_active_comp(&self, target: CompTarget) -> Option<u32> {
        union_step_keys(&self.comp_tgt, &self.comp_en, true)
            .into_iter()
            .find(|&s| {
                s < self.total_steps
                    && series_val(&self.comp_en, s, self.init_comp_en)
                    && series_val(&self.comp_tgt, s, self.init_comp_target) == target
            })
    }
}

pub(crate) struct AutomationRouting<'a> {
    pub channels: &'a [Channel],
    pub rack_ids: &'a [RackId],
    pub echo_id: RackId,
    pub delay_dev_id: EffectId,
    pub drive_dev_ids: [Option<EffectId>; 4],
    pub pcf_dev_ids: [Option<EffectId>; 4],
    pub comp_dev_ids: [Option<EffectId>; 4],
    pub master_comp_id: Option<EffectId>,
}

struct ModSink<'a> {
    total_steps: u32,
    draft: &'a mut Draft,
    used_names: &'a mut HashSet<NodeName>,
    next_node: &'a mut dyn FnMut() -> Option<NodeId>,
    next_mod: &'a mut dyn FnMut() -> Option<ModulationId>,
}

impl ModSink<'_> {
    fn has_budget(&self) -> bool {
        let parts = self.draft.parts();
        parts.nodes.len() < MAX_NODES && parts.modulations.len() < MAX_MODULATIONS
    }

    fn push(&mut self, label: &str, target: Target, mode: ValueMode, points: Vec<Point>) -> bool {
        if points.len() < 2 {
            return false;
        }
        let parts = self.draft.parts();
        if parts.nodes.len() >= MAX_NODES
            || parts.modulations.len() >= MAX_MODULATIONS
            || parts.modulations.moving(target).is_some()
            || parts.drivable(target).is_err()
        {
            return false;
        }
        let Some(node_id) = (self.next_node)() else {
            return false;
        };
        let Some(mod_id) = (self.next_mod)() else {
            return false;
        };
        let node_name = alloc_unique_node_name(self.used_names, label);
        let mod_name = ModulationName::salvaged(label).unwrap_or(name!("Modulation"));
        let Ok(node) = Node::new(
            node_id,
            Some(node_name),
            Body::Values {
                unit: ValueUnit::Normalized,
                period: self.total_steps,
                mode,
                points,
            },
        ) else {
            return false;
        };
        if self
            .draft
            .apply(Edit::Nodes(nodes::Edit::Add(node)))
            .is_err()
        {
            return false;
        }
        let modulation = Modulation {
            id: mod_id,
            name: mod_name,
            target,
            node: node_id,
        };
        if self
            .draft
            .apply(Edit::Modulations(modulation::Edit::Add(modulation)))
            .is_err()
        {
            let _ = self.draft.apply(Edit::Nodes(nodes::Edit::Remove(node_id)));
            return false;
        }
        true
    }
}

struct ActiveWindow<'a> {
    first_active: u32,
    total_steps: u32,
    activity_steps: &'a [u32],
    active_at: &'a dyn Fn(u32) -> bool,
}

/// Sample a shared FX unit's parameter over active windows on one destination, capturing
/// rising-edge snapshots whenever the effect re-routes back to this destination.
fn active_effect_points<T: Copy>(
    param_series: &BTreeMap<u32, T>,
    param_init: T,
    mode: ValueMode,
    window: &ActiveWindow<'_>,
    map_fn: &dyn Fn(T) -> f32,
) -> Vec<Point> {
    let mut mapped: BTreeMap<u32, f32> = BTreeMap::new();
    let init_v = series_val(param_series, window.first_active, param_init);
    mapped.insert(0, map_fn(init_v));
    let mut prev_active = (window.active_at)(0);
    for &s in window.activity_steps {
        if s >= window.total_steps {
            break;
        }
        let is_active = (window.active_at)(s);
        if is_active && !prev_active {
            let v = series_val(param_series, s, param_init);
            mapped.insert(s, map_fn(v));
        }
        prev_active = is_active;
    }
    for (&s, &v) in param_series {
        if s < window.total_steps && (window.active_at)(s) {
            mapped.insert(s, map_fn(v));
        }
    }
    compress_points(&mapped, mode, window.total_steps, None)
}

/// Emit Song-Mode automation curves into `draft` in strict priority order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_song_automations(
    song: &RbsSong,
    fx: &FxTimelines,
    routing: &AutomationRouting<'_>,
    draft: &mut Draft,
    used_names: &mut HashSet<NodeName>,
    next_node: &mut dyn FnMut() -> Option<NodeId>,
    next_mod: &mut dyn FnMut() -> Option<ModulationId>,
) {
    if !song.song_mode {
        return;
    }
    let total_steps = fx.total_steps;
    let mut sink = ModSink {
        total_steps,
        draft,
        used_names,
        next_node,
        next_mod,
    };

    // 1. Master Gain & Channel Gain/Mute (multiplicative `GainScale`: set static gain = 1.0).
    if series_varies(&fx.master_lvl_series) {
        let master_map: BTreeMap<u32, f32> = fx
            .master_lvl_series
            .iter()
            .map(|(&s, &v)| (s, master_gain(v)))
            .collect();
        let target = Target::Param(Address::Mixer(MixerParam::Strip {
            strip: StripRef::Master,
            param: StripParam::Gain,
        }));
        if sink.push(
            "Master Gain",
            target,
            ValueMode::Ramp,
            compress_points(&master_map, ValueMode::Ramp, total_steps, None),
        ) {
            let _ = sink.draft.apply(Edit::Mixer(mixer::Edit::Set {
                param: MixerParam::Strip {
                    strip: StripRef::Master,
                    param: StripParam::Gain,
                },
                value: 1.0,
            }));
        }
    }

    for &ch in routing.channels {
        let c = ch.index();
        let Some(&rack_id) = routing.rack_ids.get(c) else {
            continue;
        };
        let (Some(en_series), Some(lvl_series)) = (fx.ch_en_series.get(c), fx.ch_lvl_series.get(c))
        else {
            continue;
        };
        if en_series.values().all(|&v| !v) {
            continue;
        }
        let en_varies = series_varies(en_series);
        let lvl_varies = series_varies(lvl_series);
        if !en_varies && !lvl_varies {
            continue;
        }
        let init_en = fx.ch_init_en.get(c).copied().unwrap_or(true);
        let init_lvl = fx.ch_init_lvl.get(c).copied().unwrap_or(Knob::CENTER);
        let steps = union_step_keys(en_series, lvl_series, true);
        let mut gain_map: BTreeMap<u32, f32> = BTreeMap::new();
        for s in steps {
            if s >= total_steps {
                break;
            }
            let en = series_val(en_series, s, init_en);
            let lvl = series_val(lvl_series, s, init_lvl);
            gain_map.insert(s, channel_gain(ch, lvl, en));
        }
        let (mode, pts) = if !lvl_varies {
            (
                ValueMode::Hold,
                compress_points(&gain_map, ValueMode::Hold, total_steps, None),
            )
        } else {
            let forced: HashSet<u32> = if en_varies {
                let mut toggles = HashSet::new();
                let mut prev_en = init_en;
                for (&s, &cur_en) in en_series {
                    if s > 0 && cur_en != prev_en {
                        toggles.insert(s);
                    }
                    prev_en = cur_en;
                }
                toggles
            } else {
                HashSet::new()
            };
            let forced_ref = (!forced.is_empty()).then_some(&forced);
            (
                ValueMode::Ramp,
                compress_points(&gain_map, ValueMode::Ramp, total_steps, forced_ref),
            )
        };
        let param = MixerParam::Strip {
            strip: StripRef::Rack(rack_id),
            param: StripParam::Gain,
        };
        if sink.push(
            &format!("{} Gain", ch.prefix()),
            Target::Param(Address::Mixer(param)),
            mode,
            pts,
        ) {
            let _ = sink
                .draft
                .apply(Edit::Mixer(mixer::Edit::Set { param, value: 1.0 }));
        }
    }

    // 2. Delay automation: Enable (Echo Return Gain), Time (Steps + Grid), Feedback, Pan.
    let del_en_raw = song.series_of(
        &song.tracks.delay,
        fx.init_delay_en,
        total_steps,
        |e| match *e {
            DelayEvent::Enable(v) => Some(v),
            _ => None,
        },
    );
    let del_en_map: BTreeMap<u32, f32> = del_en_raw
        .into_iter()
        .map(|(s, v)| (s, if v { ECHO_RETURN_GAIN } else { 0.0 }))
        .collect();
    let echo_gain_param = MixerParam::Strip {
        strip: StripRef::Rack(routing.echo_id),
        param: StripParam::Gain,
    };
    if sink.push(
        "Echo On",
        Target::Param(Address::Mixer(echo_gain_param)),
        ValueMode::Hold,
        compress_points(&del_en_map, ValueMode::Hold, total_steps, None),
    ) {
        let _ = sink.draft.apply(Edit::Mixer(mixer::Edit::Set {
            param: echo_gain_param,
            value: 1.0,
        }));
    }

    let del_steps_raw =
        song.series_of(
            &song.tracks.delay,
            fx.init_delay_steps,
            total_steps,
            |e| match *e {
                DelayEvent::Steps(v) => Some(v),
                _ => None,
            },
        );
    let del_grid_raw =
        song.series_of(
            &song.tracks.delay,
            fx.init_delay_grid,
            total_steps,
            |e| match *e {
                DelayEvent::Grid(v) => Some(v),
                _ => None,
            },
        );
    let del_time_steps = union_step_keys(&del_steps_raw, &del_grid_raw, true);
    let mut del_time_map: BTreeMap<u32, f32> = BTreeMap::new();
    for s in del_time_steps {
        if s >= total_steps {
            break;
        }
        let st = series_val(&del_steps_raw, s, fx.init_delay_steps);
        let gd = series_val(&del_grid_raw, s, fx.init_delay_grid);
        del_time_map.insert(s, EffectParam::Time.spec().normalize(delay_steps(st, gd)));
    }
    sink.push(
        "Echo Time",
        Target::Param(Address::Mixer(MixerParam::Effect {
            device: routing.delay_dev_id,
            param: EffectParam::Time,
        })),
        ValueMode::Hold,
        compress_points(&del_time_map, ValueMode::Hold, total_steps, None),
    );

    let fb_raw = song.series_of(
        &song.tracks.delay,
        fx.init_delay_fb,
        total_steps,
        |e| match *e {
            DelayEvent::Feedback(v) => Some(v),
            _ => None,
        },
    );
    let fb_map: BTreeMap<u32, f32> = fb_raw
        .into_iter()
        .map(|(s, v)| (s, EffectParam::Feedback.spec().normalize(delay_feedback(v))))
        .collect();
    sink.push(
        "Echo Feedback",
        Target::Param(Address::Mixer(MixerParam::Effect {
            device: routing.delay_dev_id,
            param: EffectParam::Feedback,
        })),
        ValueMode::Ramp,
        compress_points(&fb_map, ValueMode::Ramp, total_steps, None),
    );

    let del_pan_map: BTreeMap<u32, f32> = fx
        .del_pan_series
        .iter()
        .map(|(&s, &v)| (s, StripParam::Pan.spec().normalize(mixer_pan(v))))
        .collect();
    sink.push(
        "Echo Pan",
        Target::Param(Address::Mixer(MixerParam::Strip {
            strip: StripRef::Rack(routing.echo_id),
            param: StripParam::Pan,
        })),
        ValueMode::Ramp,
        compress_points(&del_pan_map, ValueMode::Ramp, total_steps, None),
    );

    // 3. TB-303 A & B live knob automation from `TB303_CONTROLS`.
    for idx in 0..2usize {
        let Some(&rack_id) = routing.rack_ids.get(idx) else {
            continue;
        };
        let Some(targets) = sink
            .draft
            .parts()
            .mixer
            .instrument(rack_id)
            .and_then(resolve_tb303_targets)
        else {
            continue;
        };
        let Some(events) = song.tracks.tb303.get(idx) else {
            continue;
        };
        let Some(init_panel) = fx.init_303.get(idx) else {
            continue;
        };
        let prefix = if idx == 0 { "303A" } else { "303B" };
        for spec in TB303_CONTROLS {
            let param = spec.param(targets);
            let Some(pspec) = sink
                .draft
                .parts()
                .mixer
                .instrument(rack_id)
                .and_then(|inst| inst.spec(param))
            else {
                continue;
            };
            let mapped: BTreeMap<u32, f32> = match spec.control {
                Tb303Control::Knob(knob) => {
                    let raw =
                        song.series_of(events, init_panel.knob(knob), total_steps, |e| match *e {
                            Tb303Event::Knob(k, v) if k == knob => Some(v),
                            _ => None,
                        });
                    raw.into_iter()
                        .map(|(s, v)| {
                            let native = Tb303ControlSpec::native_knob(knob, v, song.vintage);
                            (s, pspec.normalize(clamp_spec(&pspec, native)))
                        })
                        .collect()
                }
                Tb303Control::Waveform => {
                    let raw: BTreeMap<u32, Waveform303> =
                        song.series_of(events, init_panel.waveform, total_steps, |e| match *e {
                            Tb303Event::Waveform(w) => Some(w),
                            _ => None,
                        });
                    raw.into_iter()
                        .map(|(s, w)| (s, pspec.normalize(tb303_waveform_value(w))))
                        .collect()
                }
            };
            let pts = compress_points(&mapped, spec.mode, total_steps, None);
            sink.push(
                &format!("{prefix} {}", spec.label),
                Target::Param(Address::Instrument {
                    rack: rack_id,
                    param,
                }),
                spec.mode,
                pts,
            );
        }
    }

    // 4. Channel Pan & post-insert Delay Send automation.
    for &ch in routing.channels {
        let c = ch.index();
        let Some(&rack_id) = routing.rack_ids.get(c) else {
            continue;
        };
        let init_pan = fx.ch_init_pan.get(c).copied().unwrap_or(Knob::CENTER);
        let pan_raw = song.series_of(&song.tracks.mixer, init_pan, total_steps, |e| match *e {
            MixerEvent::ChannelPan(target_ch, v) if target_ch == ch => Some(v),
            _ => None,
        });
        let pan_map: BTreeMap<u32, f32> = pan_raw
            .into_iter()
            .map(|(s, v)| (s, StripParam::Pan.spec().normalize(mixer_pan(v))))
            .collect();
        sink.push(
            &format!("{} Pan", ch.prefix()),
            Target::Param(Address::Mixer(MixerParam::Strip {
                strip: StripRef::Rack(rack_id),
                param: StripParam::Pan,
            })),
            ValueMode::Ramp,
            compress_points(&pan_map, ValueMode::Ramp, total_steps, None),
        );

        if let Some(send_series) = fx.ch_send_series.get(c) {
            let snd_map: BTreeMap<u32, f32> = send_series
                .iter()
                .map(|(&s, &v)| (s, RackSend::LEVEL.normalize(echo_send(v))))
                .collect();
            sink.push(
                &format!("{} Echo", ch.prefix()),
                Target::Param(Address::Mixer(MixerParam::Send {
                    rack: rack_id,
                    target: routing.echo_id,
                })),
                ValueMode::Ramp,
                compress_points(&snd_map, ValueMode::Ramp, total_steps, None),
            );
        }
    }

    // 5. Compressor automation (Enable/Routing Mix, Ratio, Threshold).
    let comp_activity_steps = union_step_keys(&fx.comp_tgt, &fx.comp_en, false);
    let mut emit_comp = |label: &str, cid: EffectId, target_dest: CompTarget, first_s: u32| {
        let mut mix_map: BTreeMap<u32, f32> = BTreeMap::new();
        for &s in &comp_activity_steps {
            if s >= total_steps {
                continue;
            }
            let t = series_val(&fx.comp_tgt, s, fx.init_comp_target);
            let e = series_val(&fx.comp_en, s, fx.init_comp_en);
            mix_map.insert(s, if e && t == target_dest { 1.0 } else { 0.0 });
        }
        sink.push(
            &format!("{label} Comp On"),
            Target::Param(Address::Mixer(MixerParam::Effect {
                device: cid,
                param: EffectParam::Mix,
            })),
            ValueMode::Hold,
            compress_points(&mix_map, ValueMode::Hold, total_steps, None),
        );

        let active_here = |s: u32| {
            series_val(&fx.comp_en, s, fx.init_comp_en)
                && series_val(&fx.comp_tgt, s, fx.init_comp_target) == target_dest
        };
        let window = ActiveWindow {
            first_active: first_s,
            total_steps,
            activity_steps: &comp_activity_steps,
            active_at: &active_here,
        };
        for spec in COMP_CONTROLS {
            let (series, init) = match spec.control {
                CompControl::Amount => (&fx.comp_amt, fx.init_comp_amt),
                CompControl::Threshold => (&fx.comp_thresh, fx.init_comp_thresh),
            };
            let pts = active_effect_points(series, init, spec.mode, &window, &|v| {
                spec.param.spec().normalize((spec.to_native)(v))
            });
            sink.push(
                &format!("{label} {}", spec.label),
                Target::Param(Address::Mixer(MixerParam::Effect {
                    device: cid,
                    param: spec.param,
                })),
                spec.mode,
                pts,
            );
        }
    };
    if let (Some(cid), Some(first_s)) = (
        routing.master_comp_id,
        fx.first_active_comp(CompTarget::Master),
    ) {
        emit_comp("Master", cid, CompTarget::Master, first_s);
    }
    for &ch in routing.channels {
        let c = ch.index();
        let cid = routing.comp_dev_ids.get(c).copied().flatten();
        if let (Some(cid), Some(first_s)) = (cid, fx.first_active_comp(CompTarget::Channel(ch))) {
            emit_comp(ch.prefix(), cid, CompTarget::Channel(ch), first_s);
        }
    }

    // 6. Distortion automation (Channel & Global Enable -> Mix, Drive Amount & synced Output).
    for &ch in routing.channels {
        let c = ch.index();
        let did = routing.drive_dev_ids.get(c).copied().flatten();
        let (Some(did), Some(first_s)) = (did, fx.first_active_dist(ch)) else {
            continue;
        };
        let (Some(ch_dist_series), Some(activity)) =
            (fx.ch_dist_series.get(c), fx.dist_activity_steps.get(c))
        else {
            continue;
        };
        let ch_init = fx.ch_init_dist.get(c).copied().unwrap_or(false);
        let mut mix_map: BTreeMap<u32, f32> = BTreeMap::new();
        for &s in activity {
            if s >= total_steps {
                continue;
            }
            let ch_on = series_val(ch_dist_series, s, ch_init);
            let gl_on = series_val(&fx.dist_en, s, fx.init_dist_en);
            mix_map.insert(s, if ch_on && gl_on { 1.0 } else { 0.0 });
        }
        sink.push(
            &format!("{} Dist On", ch.prefix()),
            Target::Param(Address::Mixer(MixerParam::Effect {
                device: did,
                param: EffectParam::Mix,
            })),
            ValueMode::Hold,
            compress_points(&mix_map, ValueMode::Hold, total_steps, None),
        );

        let active_here = |s: u32| {
            series_val(ch_dist_series, s, ch_init) && series_val(&fx.dist_en, s, fx.init_dist_en)
        };
        let mut drv_map: BTreeMap<u32, f32> = BTreeMap::new();
        let mut out_map: BTreeMap<u32, f32> = BTreeMap::new();
        let init_amt = series_val(&fx.dist_amt, first_s, fx.init_dist_amt);
        let init_shp = series_val(&fx.dist_shape, first_s, fx.init_dist_shape);
        let init_drv = dist_drive(init_amt, init_shp);
        drv_map.insert(0, EffectParam::Drive.spec().normalize(init_drv));
        out_map.insert(
            0,
            EffectParam::Output
                .spec()
                .normalize(dist_output_db(init_drv)),
        );
        let mut drv_steps = union_step_keys(&fx.dist_amt, &fx.dist_shape, false);
        drv_steps.extend(activity);
        drv_steps.sort_unstable();
        drv_steps.dedup();
        for s in drv_steps {
            if s >= total_steps {
                break;
            }
            if active_here(s) {
                let amt = series_val(&fx.dist_amt, s, fx.init_dist_amt);
                let shp = series_val(&fx.dist_shape, s, fx.init_dist_shape);
                let drv = dist_drive(amt, shp);
                drv_map.insert(s, EffectParam::Drive.spec().normalize(drv));
                out_map.insert(s, EffectParam::Output.spec().normalize(dist_output_db(drv)));
            }
        }
        sink.push(
            &format!("{} Dist", ch.prefix()),
            Target::Param(Address::Mixer(MixerParam::Effect {
                device: did,
                param: EffectParam::Drive,
            })),
            ValueMode::Ramp,
            compress_points(&drv_map, ValueMode::Ramp, total_steps, None),
        );
        sink.push(
            &format!("{} Dist Out", ch.prefix()),
            Target::Param(Address::Mixer(MixerParam::Effect {
                device: did,
                param: EffectParam::Output,
            })),
            ValueMode::Ramp,
            compress_points(&out_map, ValueMode::Ramp, total_steps, None),
        );
    }

    // 7. TR-808 & TR-909 per-zone drum automation.
    if let Some(&rack_808) = routing.rack_ids.get(Channel::Drum808.index()) {
        emit_drum_zone_automations(
            "808",
            rack_808,
            TR808_ZONE_CONTROLS,
            TR808_SD_PAIR,
            total_steps,
            &|k| {
                let init = fx
                    .init_808_knobs
                    .get(k.index())
                    .copied()
                    .unwrap_or(Knob::CENTER);
                song.series_of(&song.tracks.tr808, init, total_steps, |e| match *e {
                    Tr808Event::Knob(ek, v) if ek == k => Some(v),
                    _ => None,
                })
            },
            &|k| {
                fx.init_808_knobs
                    .get(k.index())
                    .copied()
                    .unwrap_or(Knob::CENTER)
            },
            &mut sink,
        );
    }
    if song.tr909.is_some() {
        if let Some(&rack_909) = routing.rack_ids.get(Channel::Drum909.index()) {
            emit_drum_zone_automations(
                "909",
                rack_909,
                TR909_ZONE_CONTROLS,
                TR909_SD_PAIR,
                total_steps,
                &|k| {
                    let init = fx
                        .init_909_knobs
                        .get(k.index())
                        .copied()
                        .unwrap_or(Knob::CENTER);
                    song.series_of(&song.tracks.tr909, init, total_steps, |e| match *e {
                        Tr909Event::Knob(ek, v) if ek == k => Some(v),
                        _ => None,
                    })
                },
                &|k| {
                    fx.init_909_knobs
                        .get(k.index())
                        .copied()
                        .unwrap_or(Knob::CENTER)
                },
                &mut sink,
            );
        }
    }

    // 8. PCF automation (Routing Mix & 6 Filter controls).
    let pcf_activity_steps = union_step_keys(&fx.pcf_tgt, &fx.pcf_en, false);
    for &ch in routing.channels {
        let c = ch.index();
        let pid = routing.pcf_dev_ids.get(c).copied().flatten();
        let (Some(pid), Some(first_s)) = (pid, fx.first_active_pcf(ch)) else {
            continue;
        };
        let mut mix_map: BTreeMap<u32, f32> = BTreeMap::new();
        for &s in &pcf_activity_steps {
            if s >= total_steps {
                continue;
            }
            let t = series_val(&fx.pcf_tgt, s, fx.init_pcf_target);
            let e = series_val(&fx.pcf_en, s, fx.init_pcf_en);
            mix_map.insert(
                s,
                if e && t == PcfTarget::Channel(ch) {
                    1.0
                } else {
                    0.0
                },
            );
        }
        sink.push(
            &format!("{} PCF Mix", ch.prefix()),
            Target::Param(Address::Mixer(MixerParam::Effect {
                device: pid,
                param: EffectParam::Mix,
            })),
            ValueMode::Hold,
            compress_points(&mix_map, ValueMode::Hold, total_steps, None),
        );

        let active_here = |s: u32| {
            series_val(&fx.pcf_en, s, fx.init_pcf_en)
                && series_val(&fx.pcf_tgt, s, fx.init_pcf_target) == PcfTarget::Channel(ch)
        };
        let window = ActiveWindow {
            first_active: first_s,
            total_steps,
            activity_steps: &pcf_activity_steps,
            active_at: &active_here,
        };
        for spec in PCF_CONTROLS {
            let pts = match spec.control {
                PcfControl::Cutoff => active_effect_points(
                    &fx.pcf_cutoff,
                    fx.init_pcf_cutoff,
                    spec.mode,
                    &window,
                    &|v| spec.param.spec().normalize(pcf_cutoff_hz(v)),
                ),
                PcfControl::Resonance => {
                    active_effect_points(&fx.pcf_res, fx.init_pcf_res, spec.mode, &window, &|v| {
                        spec.param.spec().normalize(pcf_resonance(v))
                    })
                }
                PcfControl::EnvAmount => active_effect_points(
                    &fx.pcf_env_amt,
                    fx.init_pcf_env_amt,
                    spec.mode,
                    &window,
                    &|v| spec.param.spec().normalize(pcf_env_amount(v)),
                ),
                PcfControl::EnvPattern => active_effect_points(
                    &fx.pcf_env_pat,
                    fx.init_pcf_env_pat,
                    spec.mode,
                    &window,
                    &|v| spec.param.spec().normalize(pcf_env_pattern(v)),
                ),
                PcfControl::EnvDecay => active_effect_points(
                    &fx.pcf_env_decay,
                    fx.init_pcf_env_decay,
                    spec.mode,
                    &window,
                    &|v| spec.param.spec().normalize(pcf_decay_ms(v)),
                ),
                PcfControl::Mode => {
                    active_effect_points(&fx.pcf_mode, fx.init_pcf_mode, spec.mode, &window, &|m| {
                        spec.param.spec().normalize(pcf_filter_mode_value(m))
                    })
                }
            };
            sink.push(
                &format!("{} {}", ch.prefix(), spec.label),
                Target::Param(Address::Mixer(MixerParam::Effect {
                    device: pid,
                    param: spec.param,
                })),
                spec.mode,
                pts,
            );
        }
    }

    // 9. Distortion Shape -> Drive Tone automation.
    for &ch in routing.channels {
        let c = ch.index();
        let did = routing.drive_dev_ids.get(c).copied().flatten();
        let (Some(did), Some(first_s)) = (did, fx.first_active_dist(ch)) else {
            continue;
        };
        let (Some(ch_dist_series), Some(activity)) =
            (fx.ch_dist_series.get(c), fx.dist_activity_steps.get(c))
        else {
            continue;
        };
        let ch_init = fx.ch_init_dist.get(c).copied().unwrap_or(false);
        let active_here = |s: u32| {
            series_val(ch_dist_series, s, ch_init) && series_val(&fx.dist_en, s, fx.init_dist_en)
        };
        let window = ActiveWindow {
            first_active: first_s,
            total_steps,
            activity_steps: activity,
            active_at: &active_here,
        };
        let tone_pts = active_effect_points(
            &fx.dist_shape,
            fx.init_dist_shape,
            ValueMode::Ramp,
            &window,
            &|v| EffectParam::Tone.spec().normalize(dist_tone_hz(v)),
        );
        sink.push(
            &format!("{} Dist Shape", ch.prefix()),
            Target::Param(Address::Mixer(MixerParam::Effect {
                device: did,
                param: EffectParam::Tone,
            })),
            ValueMode::Ramp,
            tone_pts,
        );
    }
}

/// Emit per-zone drum voice automations onto `rack_id`, splicing `Tone Filter` or
/// `Decay VCA + Decay Env` through `Draft` graph edits (`ensure_zone_filter_in_draft` /
/// `ensure_zone_decay_env_in_draft`) only when a knob varies and budget permits.
#[allow(clippy::too_many_arguments)]
fn emit_drum_zone_automations<K: Copy>(
    prefix: &str,
    rack_id: RackId,
    controls: &[DrumZoneControlSpec<K>],
    sd_pair: DrumSdPairSpec<K>,
    total_steps: u32,
    knob_series: &dyn Fn(K) -> BTreeMap<u32, Knob>,
    knob_init: &dyn Fn(K) -> Knob,
    sink: &mut ModSink<'_>,
) {
    // 1. Coupled Snare Tone + Snappy pair -> shared Filter.Cutoff via `min`.
    let tone_series = knob_series(sd_pair.tone);
    let snap_series = knob_series(sd_pair.snappy);
    if series_varies(&tone_series) || series_varies(&snap_series) {
        let sd_zone = sink
            .draft
            .parts()
            .mixer
            .instrument(rack_id)
            .and_then(|kit| find_drum_zone_id(kit, drum_keys::SD));
        if let Some(sd_zone_id) = sd_zone {
            let tone_init = knob_init(sd_pair.tone);
            let snap_init = knob_init(sd_pair.snappy);
            let steps = union_step_keys(&tone_series, &snap_series, true);
            let mut mapped = BTreeMap::new();
            for s in steps {
                if s >= total_steps {
                    break;
                }
                let vt = series_val(&tone_series, s, tone_init);
                let vs = series_val(&snap_series, s, snap_init);
                let hz = (sd_pair.cutoff_fn)(vt).min(presence_cutoff_hz(vs));
                mapped.insert(s, ModuleParam::Cutoff.spec().normalize(hz));
            }
            let pts = compress_points(&mapped, ValueMode::Ramp, total_steps, None);
            if pts.len() >= 2 && sink.has_budget() {
                if let Some(flt_id) = ensure_zone_filter_in_draft(sink.draft, rack_id, sd_zone_id) {
                    sink.push(
                        &format!("{prefix} SD Cutoff"),
                        Target::Param(Address::Instrument {
                            rack: rack_id,
                            param: InstrumentParam::Module {
                                zone: sd_zone_id,
                                module: flt_id,
                                param: ModuleParam::Cutoff,
                            },
                        }),
                        ValueMode::Ramp,
                        pts,
                    );
                }
            }
        }
    }

    // 2. Single-knob per-zone controls in priority order (including dynamic 808 alt zones).
    for &spec in controls {
        let series = knob_series(spec.knob);
        if !series_varies(&series) {
            continue;
        }
        let pspec = spec.param_spec();
        let mapped: BTreeMap<u32, f32> = series
            .iter()
            .map(|(&s, &v)| {
                let native = clamp_spec(pspec, spec.native_value(v));
                (s, pspec.normalize(native))
            })
            .collect();
        let pts = compress_points(&mapped, ValueMode::Ramp, total_steps, None);
        if pts.len() < 2 {
            continue;
        }
        let targets: [(Option<u8>, Option<&'static str>); 2] = [
            (Some(spec.key), Some(spec.label)),
            (spec.alt_key, spec.alt_label),
        ];
        for (maybe_key, maybe_lbl) in targets {
            if !sink.has_budget() {
                return;
            }
            let (Some(key), Some(voice_label)) = (maybe_key, maybe_lbl) else {
                continue;
            };
            let Some(zone_id) = sink
                .draft
                .parts()
                .mixer
                .instrument(rack_id)
                .and_then(|kit| find_drum_zone_id(kit, key))
            else {
                continue;
            };
            let Some(param) = resolve_kit_zone_target(sink.draft, rack_id, zone_id, spec) else {
                continue;
            };
            if sink.push(
                &format!("{prefix} {voice_label} {}", spec.param_tag),
                Target::Param(Address::Instrument {
                    rack: rack_id,
                    param,
                }),
                ValueMode::Ramp,
                pts.clone(),
            ) {
                if let InstrumentParam::Module {
                    module,
                    param: ModuleParam::CoarseTune,
                    ..
                } = param
                {
                    let _ = sink.draft.apply(Edit::Mixer(mixer::Edit::Instrument {
                        rack: rack_id,
                        edit: instrument::Edit::Set {
                            param: InstrumentParam::Module {
                                zone: zone_id,
                                module,
                                param: ModuleParam::Fine,
                            },
                            value: 0.0,
                        },
                    }));
                }
            }
        }
    }
}

fn resolve_kit_zone_target<K: Copy>(
    draft: &mut Draft,
    rack_id: RackId,
    zone_id: cadence_id::ZoneId,
    spec: DrumZoneControlSpec<K>,
) -> Option<InstrumentParam> {
    match spec.kind {
        DrumZoneParamKind::Gain { .. } => Some(InstrumentParam::Zone {
            zone: zone_id,
            param: ZoneParam::Gain,
        }),
        DrumZoneParamKind::Cutoff { .. } | DrumZoneParamKind::Presence => {
            let flt = ensure_zone_filter_in_draft(draft, rack_id, zone_id)?;
            Some(InstrumentParam::Module {
                zone: zone_id,
                module: flt,
                param: ModuleParam::Cutoff,
            })
        }
        DrumZoneParamKind::Decay { .. } => {
            let env = ensure_zone_decay_env_in_draft(draft, rack_id, zone_id)?;
            Some(InstrumentParam::Module {
                zone: zone_id,
                module: env,
                param: ModuleParam::Decay,
            })
        }
        DrumZoneParamKind::Tune { .. } => {
            let smp = draft
                .parts()
                .mixer
                .instrument(rack_id)
                .and_then(|kit| kit.zone(zone_id))
                .and_then(find_zone_sampler)?;
            Some(InstrumentParam::Module {
                zone: zone_id,
                module: smp,
                param: ModuleParam::CoarseTune,
            })
        }
    }
}
