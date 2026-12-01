//! Song-Mode automation compiler for Compressor, Distortion, PCF, and per-zone TR-808/TR-909 drums.

use super::compress::{series_val, series_varies, union_step_keys, AutoEmitter, FxTimelines};
use crate::rbs::calibration::{
    norm_node_param, norm_wire_amount, rbs_dist_drive, rbs_dist_output_db, rbs_dist_tone_hz,
    rbs_pcf_env_wire_amount, rbs_presence_cutoff_hz,
};
use crate::rbs::controls::{
    comp_sample_body, DrumSdPairSpec, DrumZoneControlSpec, InterpMode, COMP_CONTROLS,
    COMP_PARAM_MIX, DRIVE_PARAM_DRIVE, DRIVE_PARAM_MIX, DRIVE_PARAM_OUTPUT, DRIVE_PARAM_TONE,
    FILTER_PARAM_CUTOFF, FILTER_PARAM_MIX, NOISE_PARAM_LEVEL, PCF_CTRL_AMOUNT, PCF_NODE_CONTROLS,
    SAMPLER_PARAM_COARSE, TR808_SD_PAIR, TR808_ZONE_CONTROLS, TR909_SD_PAIR, TR909_ZONE_CONTROLS,
    TRACK_808, TRACK_909, VCO_PARAM_TUNE,
};
use crate::rbs::drums::{ensure_zone_filter_node, resolve_drum_zone_targets, KitSubgraphRig};
use crate::rbs::mixer_fx::MixerRig;
use crate::rbs::model::RbsSong;
use cadence_core::graph::{NodeBody, NodeId, ParamTarget, WIRE_PARAM_AMOUNT};
use cadence_core::rack::{drum_midi, DriveModule, FilterModule, NoiseModule};
use std::collections::BTreeMap;

struct DrumAutoSpec<'a> {
    track: usize,
    prefix: &'a str,
    init_params: &'a [u8],
    controls: &'static [DrumZoneControlSpec],
    sd_pair: DrumSdPairSpec,
}

impl RbsSong {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn emit_fx_and_drum_automations(
        &self,
        em: &mut AutoEmitter<'_>,
        fx: &FxTimelines,
        dev_count: usize,
        has_909: bool,
        prefixes: &[&str; 4],
        tr808_rig: &mut KitSubgraphRig,
        tr909_rig: Option<&mut KitSubgraphRig>,
        mixer: &MixerRig,
    ) {
        let total_steps = fx.total_steps;
        let drive_sample = NodeBody::Drive(DriveModule::default());
        let filter_sample = NodeBody::Filter(FilterModule::default());
        let comp_sample = comp_sample_body();

        let active_fx_map = |param_series: &BTreeMap<u32, u8>,
                             param_init: u8,
                             first_active: u32,
                             activity_steps: &[u32],
                             active_at: &dyn Fn(u32) -> bool,
                             map_fn: &dyn Fn(u8) -> f32|
         -> BTreeMap<u32, f32> {
            let mut mapped = BTreeMap::new();
            let init_v = series_val(param_series, first_active, param_init);
            mapped.insert(0, map_fn(init_v));
            let mut prev_active = active_at(0);
            for &s in activity_steps {
                if s >= total_steps {
                    break;
                }
                let is_active = active_at(s);
                if is_active && !prev_active {
                    mapped.insert(s, map_fn(series_val(param_series, s, param_init)));
                }
                prev_active = is_active;
            }
            for (&s, &v) in param_series {
                if s < total_steps && active_at(s) {
                    mapped.insert(s, map_fn(v));
                }
            }
            mapped
        };

        // 1. Compressor SMF track 8 automation (Master & per-channel).
        let comp_activity = union_step_keys(&fx.comp_tgt, &fx.comp_en, false);
        let mut emit_comp = |label: &str, cid: NodeId, target_id: u8, first_s: u32| {
            let mut mix_map = BTreeMap::from([(
                0,
                if fx.init_comp[0] != 0 && fx.init_comp_target == target_id {
                    1.0
                } else {
                    0.0
                },
            )]);
            for &s in &comp_activity {
                if s < total_steps {
                    let t = series_val(&fx.comp_tgt, s, fx.init_comp_target);
                    let e = series_val(&fx.comp_en, s, fx.init_comp[0]);
                    mix_map.insert(s, if e != 0 && t == target_id { 1.0 } else { 0.0 });
                }
            }
            em.emit_norm_series(
                format!("{label} Comp On"),
                ParamTarget::node(cid, COMP_PARAM_MIX),
                InterpMode::Hold,
                &mix_map,
                None,
            );
            let active_here = |s: u32| {
                series_val(&fx.comp_en, s, fx.init_comp[0]) != 0
                    && series_val(&fx.comp_tgt, s, fx.init_comp_target) == target_id
            };
            for (i, spec) in COMP_CONTROLS.into_iter().enumerate() {
                let mapped = active_fx_map(
                    &fx.comp_params[i],
                    fx.init_comp[usize::from(spec.ctrl)],
                    first_s,
                    &comp_activity,
                    &active_here,
                    &|v| spec.normalized(&comp_sample, v),
                );
                em.emit_norm_series(
                    format!("{label} {}", spec.label),
                    ParamTarget::node(cid, spec.param),
                    spec.mode,
                    &mapped,
                    None,
                );
            }
        };
        if let (Some(cid), Some(first_s)) = (mixer.master_comp_id, fx.first_active_comp(1)) {
            emit_comp("Master", cid, 1, first_s);
        }
        for c in 0..dev_count {
            if let (Some(cid), Some(first_s)) = (
                mixer.channels[c].comp_id,
                fx.first_active_comp((c + 2) as u8),
            ) {
                emit_comp(prefixes[c], cid, (c + 2) as u8, first_s);
            }
        }

        // 2. Distortion SMF track 6 (`Dist On`, `Drive`, synced `Output`, `Tone` Shape).
        for c in 0..dev_count {
            let (Some(did), Some(first_s)) = (mixer.channels[c].dist_id, fx.first_active_dist(c))
            else {
                continue;
            };
            let mut mix_map = BTreeMap::from([(
                0,
                if fx.ch_init_dist[c] != 0 && fx.init_dist[0] != 0 {
                    1.0
                } else {
                    0.0
                },
            )]);
            for &s in &fx.dist_activity_steps[c] {
                if s < total_steps {
                    let ch_on = series_val(&fx.ch_dist_series[c], s, fx.ch_init_dist[c]) != 0;
                    let gl_on = series_val(&fx.dist_en, s, fx.init_dist[0]) != 0;
                    mix_map.insert(s, if ch_on && gl_on { 1.0 } else { 0.0 });
                }
            }
            em.emit_norm_series(
                format!("{} Dist On", prefixes[c]),
                ParamTarget::node(did, DRIVE_PARAM_MIX),
                InterpMode::Hold,
                &mix_map,
                None,
            );

            let active_here = |s: u32| {
                series_val(&fx.ch_dist_series[c], s, fx.ch_init_dist[c]) != 0
                    && series_val(&fx.dist_en, s, fx.init_dist[0]) != 0
            };
            let init_amt = series_val(&fx.dist_amt, first_s, fx.init_dist[1]);
            let init_shp = series_val(&fx.dist_shape, first_s, fx.init_dist[2]);
            let init_drv = rbs_dist_drive(init_amt, init_shp);
            let mut drv_map = BTreeMap::from([(0, init_drv)]);
            let mut out_map = BTreeMap::from([(
                0,
                norm_node_param(
                    &drive_sample,
                    DRIVE_PARAM_OUTPUT,
                    rbs_dist_output_db(init_drv),
                ),
            )]);
            let mut drv_steps = union_step_keys(&fx.dist_amt, &fx.dist_shape, false);
            drv_steps.extend(&fx.dist_activity_steps[c]);
            drv_steps.sort_unstable();
            drv_steps.dedup();
            for s in drv_steps {
                if s < total_steps && active_here(s) {
                    let amt = series_val(&fx.dist_amt, s, fx.init_dist[1]);
                    let shp = series_val(&fx.dist_shape, s, fx.init_dist[2]);
                    let drv = rbs_dist_drive(amt, shp);
                    drv_map.insert(s, drv);
                    out_map.insert(
                        s,
                        norm_node_param(&drive_sample, DRIVE_PARAM_OUTPUT, rbs_dist_output_db(drv)),
                    );
                }
            }
            em.emit_norm_series(
                format!("{} Dist", prefixes[c]),
                ParamTarget::node(did, DRIVE_PARAM_DRIVE),
                InterpMode::Linear,
                &drv_map,
                None,
            );
            em.emit_norm_series(
                format!("{} Dist Out", prefixes[c]),
                ParamTarget::node(did, DRIVE_PARAM_OUTPUT),
                InterpMode::Linear,
                &out_map,
                None,
            );
            let tone_map = active_fx_map(
                &fx.dist_shape,
                fx.init_dist[2],
                first_s,
                &fx.dist_activity_steps[c],
                &active_here,
                &|v| norm_node_param(&drive_sample, DRIVE_PARAM_TONE, rbs_dist_tone_hz(v)),
            );
            em.emit_norm_series(
                format!("{} Dist Shape", prefixes[c]),
                ParamTarget::node(did, DRIVE_PARAM_TONE),
                InterpMode::Linear,
                &tone_map,
                None,
            );
        }

        // 3. TR-808 & TR-909 per-zone drum voice CC automation.
        self.emit_drum_kit_automations(
            em,
            &DrumAutoSpec {
                track: TRACK_808,
                prefix: prefixes[2],
                init_params: &fx.init_808,
                controls: TR808_ZONE_CONTROLS,
                sd_pair: TR808_SD_PAIR,
            },
            tr808_rig,
        );
        if has_909 {
            if let Some(rig909) = tr909_rig {
                self.emit_drum_kit_automations(
                    em,
                    &DrumAutoSpec {
                        track: TRACK_909,
                        prefix: prefixes[3],
                        init_params: &fx.init_909,
                        controls: TR909_ZONE_CONTROLS,
                        sd_pair: TR909_SD_PAIR,
                    },
                    rig909,
                );
            }
        }

        // 4. PCF SMF track 7 (`PCF Mix`, `PCF Freq`, `PCF Res`, `PCF Mode`, and `PCF Amt` WireParam).
        let pcf_activity = union_step_keys(&fx.pcf_tgt, &fx.pcf_en, false);
        for c in 0..dev_count {
            let (Some(pid), Some(first_s)) = (mixer.channels[c].pcf_id, fx.first_active_pcf(c))
            else {
                continue;
            };
            let mut mix_map = BTreeMap::from([(
                0,
                if fx.init_pcf[0] != 0 && fx.init_pcf_target == (c + 1) as u8 {
                    1.0
                } else {
                    0.0
                },
            )]);
            for &s in &pcf_activity {
                if s < total_steps {
                    let t = series_val(&fx.pcf_tgt, s, fx.init_pcf_target);
                    let e = series_val(&fx.pcf_en, s, fx.init_pcf[0]);
                    mix_map.insert(
                        s,
                        if e != 0 && t == (c + 1) as u8 {
                            1.0
                        } else {
                            0.0
                        },
                    );
                }
            }
            em.emit_norm_series(
                format!("{} PCF Mix", prefixes[c]),
                ParamTarget::node(pid, FILTER_PARAM_MIX),
                InterpMode::Hold,
                &mix_map,
                None,
            );

            let active_here = |s: u32| {
                series_val(&fx.pcf_en, s, fx.init_pcf[0]) != 0
                    && series_val(&fx.pcf_tgt, s, fx.init_pcf_target) == (c + 1) as u8
            };
            for spec in PCF_NODE_CONTROLS {
                let p_idx = match spec.ctrl {
                    1 => 0,
                    2 => 1,
                    _ => 5,
                };
                let mapped = active_fx_map(
                    &fx.pcf_params[p_idx],
                    fx.init_pcf[usize::from(spec.ctrl)],
                    first_s,
                    &pcf_activity,
                    &active_here,
                    &|v| spec.normalized(&filter_sample, v),
                );
                em.emit_norm_series(
                    format!("{} {}", prefixes[c], spec.label),
                    ParamTarget::node(pid, spec.param),
                    spec.mode,
                    &mapped,
                    None,
                );
            }
            if let Some(gwid) = mixer.channels[c].pcf_groove_wire_id {
                let amt_map = active_fx_map(
                    &fx.pcf_params[2],
                    fx.init_pcf[usize::from(PCF_CTRL_AMOUNT)],
                    first_s,
                    &pcf_activity,
                    &active_here,
                    &|v| norm_wire_amount(rbs_pcf_env_wire_amount(v)),
                );
                em.emit_norm_series(
                    format!("{} PCF Amt", prefixes[c]),
                    ParamTarget::wire(gwid, WIRE_PARAM_AMOUNT),
                    InterpMode::Linear,
                    &amt_map,
                    None,
                );
            }
        }
    }

    fn emit_drum_kit_automations(
        &self,
        em: &mut AutoEmitter<'_>,
        drum: &DrumAutoSpec<'_>,
        rig: &mut KitSubgraphRig,
    ) {
        let total_steps = em.total_steps;
        let filter_sample = NodeBody::Filter(FilterModule::default());
        let noise_sample = NodeBody::Noise(NoiseModule::default());
        let sd_pair = drum.sd_pair;

        if let Some(sd_zone) = rig.zones_by_midi.get_mut(&drum_midi::SD) {
            let tone_init = drum
                .init_params
                .get(usize::from(sd_pair.tone_ctrl))
                .copied()
                .unwrap_or(64);
            let snap_init = drum
                .init_params
                .get(usize::from(sd_pair.snappy_ctrl))
                .copied()
                .unwrap_or(64);
            let tone_series =
                self.ctrl_series(drum.track, sd_pair.tone_ctrl, tone_init, total_steps);
            let snap_series =
                self.ctrl_series(drum.track, sd_pair.snappy_ctrl, snap_init, total_steps);
            let tone_varies = series_varies(&tone_series);
            let snap_varies = series_varies(&snap_series);
            if tone_varies || snap_varies {
                if !sd_zone.is_sample {
                    let flt_opt = sd_zone.filter_id;
                    let ns_opt = sd_zone.noise_id;
                    if tone_varies {
                        if let Some(fid) = flt_opt {
                            let map: BTreeMap<u32, f32> = tone_series
                                .into_iter()
                                .map(|(s, v)| {
                                    (
                                        s,
                                        norm_node_param(
                                            &filter_sample,
                                            FILTER_PARAM_CUTOFF,
                                            (sd_pair.cutoff_fn)(v, false),
                                        ),
                                    )
                                })
                                .collect();
                            em.emit_norm_series(
                                format!("{} SD Cutoff", drum.prefix),
                                ParamTarget::node(fid, FILTER_PARAM_CUTOFF),
                                InterpMode::Linear,
                                &map,
                                None,
                            );
                        }
                    }
                    if snap_varies {
                        if let Some(nid) = ns_opt {
                            let map: BTreeMap<u32, f32> = snap_series
                                .into_iter()
                                .map(|(s, v)| {
                                    (
                                        s,
                                        norm_node_param(
                                            &noise_sample,
                                            NOISE_PARAM_LEVEL,
                                            (sd_pair.snappy_noise_fn)(v),
                                        ),
                                    )
                                })
                                .collect();
                            em.emit_norm_series(
                                format!("{} SD Snappy", drum.prefix),
                                ParamTarget::node(nid, NOISE_PARAM_LEVEL),
                                InterpMode::Linear,
                                &map,
                                None,
                            );
                        }
                    }
                } else if let Some(fid) =
                    ensure_zone_filter_node(em.graph, rig.group_id, sd_zone, "SD")
                {
                    let mut map = BTreeMap::new();
                    for s in union_step_keys(&tone_series, &snap_series, true) {
                        if s >= total_steps {
                            break;
                        }
                        let vt = series_val(&tone_series, s, tone_init);
                        let vs = series_val(&snap_series, s, snap_init);
                        let hz = (sd_pair.cutoff_fn)(vt, true).min(rbs_presence_cutoff_hz(vs));
                        map.insert(s, norm_node_param(&filter_sample, FILTER_PARAM_CUTOFF, hz));
                    }
                    em.emit_norm_series(
                        format!("{} SD Cutoff", drum.prefix),
                        ParamTarget::node(fid, FILTER_PARAM_CUTOFF),
                        InterpMode::Linear,
                        &map,
                        None,
                    );
                }
            }
        }

        for &spec in drum.controls {
            let candidates: [(Option<u8>, Option<&str>); 2] = [
                (Some(spec.midi), Some(spec.label)),
                (spec.alt_midi, spec.alt_label),
            ];
            for (midi_opt, lbl_opt) in candidates {
                let (Some(midi), Some(voice_label)) = (midi_opt, lbl_opt) else {
                    continue;
                };
                let init = drum
                    .init_params
                    .get(usize::from(spec.ctrl))
                    .copied()
                    .unwrap_or(64);
                let series = self.ctrl_series(drum.track, spec.ctrl, init, total_steps);
                if !series_varies(&series) {
                    continue;
                }
                let Some(zone) = rig.zones_by_midi.get_mut(&midi) else {
                    continue;
                };
                let is_sample = zone.is_sample;
                let targets = resolve_drum_zone_targets(em.graph, rig.group_id, zone, spec);
                if targets.is_empty() {
                    continue;
                }
                if targets.len() > 1 && targets[0].1 == VCO_PARAM_TUNE {
                    let init_native = spec.native_value(false, init);
                    let delta_map: BTreeMap<u32, f32> = series
                        .iter()
                        .map(|(&s, &v)| (s, (spec.native_value(false, v) - init_native) / 96.0))
                        .collect();
                    em.emit_bipolar_additive_fanout(
                        format!("{} {voice_label} {}", drum.prefix, spec.param_tag),
                        &targets,
                        &delta_map,
                    );
                } else {
                    let (nid, pid) = targets[0];
                    let Some(sample_body) = em.graph.node(nid).map(|n| n.body.clone()) else {
                        continue;
                    };
                    let mapped: BTreeMap<u32, f32> = series
                        .iter()
                        .map(|(&s, &v)| {
                            (
                                s,
                                norm_node_param(&sample_body, pid, spec.native_value(is_sample, v)),
                            )
                        })
                        .collect();
                    if em.emit_norm_series(
                        format!("{} {voice_label} {}", drum.prefix, spec.param_tag),
                        ParamTarget::node(nid, pid),
                        InterpMode::Linear,
                        &mapped,
                        None,
                    ) && pid == SAMPLER_PARAM_COARSE
                    {
                        if let Some(NodeBody::Sampler(smp)) =
                            em.graph.node_mut(nid).map(|n| &mut n.body)
                        {
                            smp.fine_cents = 0.0;
                        }
                    }
                }
            }
        }
    }
}
