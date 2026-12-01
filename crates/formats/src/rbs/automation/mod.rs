//! Song-Mode automation compiler across Master/channel gain+mute, Echo Delay, TB-303,
//! channel pan/sends, Compressor, Distortion, TR-808/TR-909 per-zone drums, and PCF.

mod compress;
mod fx_drums;

#[cfg(test)]
pub(super) use compress::compress_curve_points;
pub(super) use compress::{series_val, series_varies, union_step_keys, FxTimelines};

use super::calibration::{
    norm_node_param, norm_wire_amount, rbs_channel_gain_scale, rbs_delay_feedback, rbs_delay_steps,
    rbs_level, rbs_master_gain, rbs_pan, RBS_ECHO_RETURN_GAIN, RBS_ECHO_SEND_SCALE,
};
use super::controls::{
    mixer_ch_pan_ctrl, InterpMode, BUS_PARAM_GAIN, BUS_PARAM_PAN, DELAY_CTRL_ENABLE,
    DELAY_CTRL_FEEDBACK, DELAY_CTRL_MODE, DELAY_CTRL_STEPS, DELAY_PARAM_FEEDBACK, DELAY_PARAM_TIME,
    TB303_CONTROLS, TRACK_303_A, TRACK_DELAY, TRACK_MIXER,
};
use super::drums::KitSubgraphRig;
use super::mixer_fx::MixerRig;
use super::model::RbsSong;
use super::sections::ArrangedSpan;
use super::tb303::Tb303Rig;
use cadence_core::graph::{BusSpec, NodeBody, ParamTarget, ProjectGraph, WIRE_PARAM_AMOUNT};
use cadence_core::mixer::DelayPatch;
use compress::AutoEmitter;
use std::collections::{BTreeMap, HashSet};

impl RbsSong {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_song_automations(
        &self,
        graph: &mut ProjectGraph,
        used_names: &mut HashSet<String>,
        fx: &FxTimelines,
        dev_count: usize,
        has_909: bool,
        prefixes: &[&str; 4],
        tb303_rigs: &[Tb303Rig; 2],
        tr808_rig: &mut KitSubgraphRig,
        tr909_rig: Option<&mut KitSubgraphRig>,
        mixer: &MixerRig,
        arranged: &[ArrangedSpan],
    ) -> usize {
        if !self.song_mode {
            return 0;
        }
        let total_steps = fx.total_steps;
        let mut em = AutoEmitter::new(graph, used_names, total_steps, arranged);
        let bus_sample = NodeBody::Bus(BusSpec::group());
        let delay_sample = NodeBody::Delay(DelayPatch::default());

        // 1. Master Bus Gain & Channel Bus Gain + Enable/Mute gating.
        if series_varies(&fx.master_lvl_series) {
            let map: BTreeMap<u32, f32> = fx
                .master_lvl_series
                .iter()
                .map(|(&s, &v)| {
                    (
                        s,
                        norm_node_param(&bus_sample, BUS_PARAM_GAIN, rbs_master_gain(v)),
                    )
                })
                .collect();
            em.emit_norm_series(
                "Master Gain".into(),
                ParamTarget::node(mixer.master_bus_id, BUS_PARAM_GAIN),
                InterpMode::Linear,
                &map,
                None,
            );
        }

        for c in 0..dev_count {
            if fx.ch_en_series[c].values().all(|&v| v == 0) {
                continue;
            }
            let en_varies = series_varies(&fx.ch_en_series[c]);
            let lvl_varies = series_varies(&fx.ch_lvl_series[c]);
            if !en_varies && !lvl_varies {
                continue;
            }
            let scale = rbs_channel_gain_scale(c);
            let steps = union_step_keys(&fx.ch_en_series[c], &fx.ch_lvl_series[c], true);
            let mut gain_map = BTreeMap::new();
            for s in steps {
                if s >= total_steps {
                    break;
                }
                let en = series_val(&fx.ch_en_series[c], s, fx.ch_init_en[c]) != 0;
                let lvl = series_val(&fx.ch_lvl_series[c], s, fx.ch_init_lvl[c]);
                let lin_gain = if en {
                    (rbs_level(lvl) * scale).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                gain_map.insert(s, norm_node_param(&bus_sample, BUS_PARAM_GAIN, lin_gain));
            }
            if !lvl_varies {
                em.emit_norm_series(
                    format!("{} Gain", prefixes[c]),
                    ParamTarget::node(mixer.channels[c].channel_bus_id, BUS_PARAM_GAIN),
                    InterpMode::Hold,
                    &gain_map,
                    None,
                );
            } else {
                let mut toggles = HashSet::new();
                if en_varies {
                    let mut prev = fx.ch_init_en[c] != 0;
                    for (&s, &v) in &fx.ch_en_series[c] {
                        let cur = v != 0;
                        if s > 0 && cur != prev {
                            toggles.insert(s);
                        }
                        prev = cur;
                    }
                }
                let f_ref = (!toggles.is_empty()).then_some(&toggles);
                em.emit_norm_series(
                    format!("{} Gain", prefixes[c]),
                    ParamTarget::node(mixer.channels[c].channel_bus_id, BUS_PARAM_GAIN),
                    InterpMode::Linear,
                    &gain_map,
                    f_ref,
                );
            }
        }

        // 2. Echo Delay SMF track 5 (`Echo On`, `Echo Time`, `Echo Feedback`, `Echo Pan`).
        let del_en_raw = self.ctrl_series(
            TRACK_DELAY,
            DELAY_CTRL_ENABLE,
            fx.init_delay[0],
            total_steps,
        );
        let del_en_map: BTreeMap<u32, f32> = del_en_raw
            .into_iter()
            .map(|(s, v)| {
                let g = if v != 0 { RBS_ECHO_RETURN_GAIN } else { 0.0 };
                (s, norm_node_param(&bus_sample, BUS_PARAM_GAIN, g))
            })
            .collect();
        em.emit_norm_series(
            "Echo On".into(),
            ParamTarget::node(mixer.echo_bus_id, BUS_PARAM_GAIN),
            InterpMode::Hold,
            &del_en_map,
            None,
        );

        let del_steps_raw =
            self.ctrl_series(TRACK_DELAY, DELAY_CTRL_STEPS, fx.init_delay[1], total_steps);
        let del_mode_raw =
            self.ctrl_series(TRACK_DELAY, DELAY_CTRL_MODE, fx.init_delay[2], total_steps);
        let mut del_time_map = BTreeMap::new();
        for s in union_step_keys(&del_steps_raw, &del_mode_raw, true) {
            if s >= total_steps {
                break;
            }
            let st = series_val(&del_steps_raw, s, fx.init_delay[1]);
            let md = series_val(&del_mode_raw, s, fx.init_delay[2]);
            del_time_map.insert(
                s,
                norm_node_param(&delay_sample, DELAY_PARAM_TIME, rbs_delay_steps(st, md)),
            );
        }
        em.emit_norm_series(
            "Echo Time".into(),
            ParamTarget::node(mixer.echo_delay_id, DELAY_PARAM_TIME),
            InterpMode::Hold,
            &del_time_map,
            None,
        );

        let fb_raw = self.ctrl_series(
            TRACK_DELAY,
            DELAY_CTRL_FEEDBACK,
            fx.init_delay[3],
            total_steps,
        );
        let fb_map: BTreeMap<u32, f32> = fb_raw
            .into_iter()
            .map(|(s, v)| {
                (
                    s,
                    norm_node_param(&delay_sample, DELAY_PARAM_FEEDBACK, rbs_delay_feedback(v)),
                )
            })
            .collect();
        em.emit_norm_series(
            "Echo Feedback".into(),
            ParamTarget::node(mixer.echo_delay_id, DELAY_PARAM_FEEDBACK),
            InterpMode::Linear,
            &fb_map,
            None,
        );

        let del_pan_map: BTreeMap<u32, f32> = fx
            .del_pan_series
            .iter()
            .map(|(&s, &v)| (s, norm_node_param(&bus_sample, BUS_PARAM_PAN, rbs_pan(v))))
            .collect();
        em.emit_norm_series(
            "Echo Pan".into(),
            ParamTarget::node(mixer.echo_bus_id, BUS_PARAM_PAN),
            InterpMode::Linear,
            &del_pan_map,
            None,
        );

        // 3. TB-303 A & B knob automation (including `EnvMod` via `WireParam`).
        for idx in 0..2 {
            let trk = TRACK_303_A + idx;
            for spec in TB303_CONTROLS {
                let raw = self.ctrl_series(
                    trk,
                    spec.ctrl,
                    fx.init_303[idx][usize::from(spec.ctrl)],
                    total_steps,
                );
                let mapped: BTreeMap<u32, f32> = raw
                    .into_iter()
                    .map(|(s, v)| (s, spec.normalized(v, self.vintage)))
                    .collect();
                em.emit_norm_series(
                    format!("{} {}", prefixes[idx], spec.label),
                    spec.resolve_target(&tb303_rigs[idx]),
                    spec.mode,
                    &mapped,
                    None,
                );
            }
        }

        // 4. Channel Pan & Echo Send (`WireParam` on `send_wire_id`).
        for c in 0..dev_count {
            let pan_raw = self.ctrl_series(
                TRACK_MIXER,
                mixer_ch_pan_ctrl(c),
                fx.ch_init_pan[c],
                total_steps,
            );
            let pan_map: BTreeMap<u32, f32> = pan_raw
                .into_iter()
                .map(|(s, v)| (s, norm_node_param(&bus_sample, BUS_PARAM_PAN, rbs_pan(v))))
                .collect();
            em.emit_norm_series(
                format!("{} Pan", prefixes[c]),
                ParamTarget::node(mixer.channels[c].channel_bus_id, BUS_PARAM_PAN),
                InterpMode::Linear,
                &pan_map,
                None,
            );

            if let Some(swid) = mixer.channels[c].send_wire_id {
                let snd_map: BTreeMap<u32, f32> = fx.ch_send_series[c]
                    .iter()
                    .map(|(&s, &v)| (s, norm_wire_amount(rbs_level(v) * RBS_ECHO_SEND_SCALE)))
                    .collect();
                em.emit_norm_series(
                    format!("{} Echo", prefixes[c]),
                    ParamTarget::wire(swid, WIRE_PARAM_AMOUNT),
                    InterpMode::Linear,
                    &snd_map,
                    None,
                );
            }
        }

        self.emit_fx_and_drum_automations(
            &mut em, fx, dev_count, has_909, prefixes, tr808_rig, tr909_rig, mixer,
        );

        em.count
    }
}
