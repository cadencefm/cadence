//! Top-level conversion orchestrator from parsed [`RbsSong`] into a validated [`cadence_core::graph::Project`].

use super::automation::{series_varies, union_step_keys, FxTimelines};
use super::controls::{
    mixer_ch_dist_ctrl, mixer_ch_enable_ctrl, mixer_ch_level_ctrl, mixer_ch_pan_ctrl,
    mixer_ch_send_ctrl, COMP_CONTROLS, COMP_CTRL_ENABLE, DELAY_CTRL_PAN, DIST_CTRL_AMOUNT,
    DIST_CTRL_ENABLE, DIST_CTRL_SHAPE, DRUM_CTRL_ACCENT, MIXER_CTRL_COMP_TARGET,
    MIXER_CTRL_MASTER_LEVEL, MIXER_CTRL_PCF_TARGET, PCF_CTRL_AMOUNT, PCF_CTRL_DECAY,
    PCF_CTRL_ENABLE, PCF_CTRL_FREQ, PCF_CTRL_MODE, PCF_CTRL_RES, PCF_CTRL_WAVE,
    TR808_SELECTOR_SPECS, TR909_CTRL_FLAM, TRACK_808, TRACK_909, TRACK_COMP, TRACK_DELAY,
    TRACK_DIST, TRACK_MIXER, TRACK_PCF,
};
use super::drums::{
    build_tr808_subgraph, build_tr909_subgraph, wire_events_to_kit, Tr808SelectorMode,
};
use super::mixer_fx::build_mixer_and_fx;
use super::model::RbsSong;
use super::patterns::DevicePatternCatalog;
use super::sections::DiscreteVariantQuantizer;
use super::tb303::build_tb303_subgraph;
use super::{clamp_bpm, sanitize_title, RBS_STEPS_PER_BAR as STEPS_PER_BAR};
use crate::presets::SubgraphPresetCatalog;
use anyhow::{Context, Result};
use cadence_core::config::UserConfig;
use cadence_core::filter_patterns::FilterGrooveCatalog;
use cadence_core::graph::{
    InPort, NodeId, OutPort, Project, ProjectMeta, ScaleSpec, WirePayload, MAX_NODES, VERSION,
};
use cadence_core::music::{EndRule, TimeSignature};
use cadence_core::rack::drum_midi;
use std::collections::{BTreeMap, HashSet};

impl RbsSong {
    /// Convert this parsed ReBirth song into a validated native [`Project`]
    /// using the default discovered [`SubgraphPresetCatalog`].
    pub fn to_cadence_project(&self, fallback_title: &str) -> Result<Project> {
        let catalog =
            SubgraphPresetCatalog::discover_default(&[], None, &UserConfig::load_default());
        Ok(self
            .to_cadence_project_with_presets(fallback_title, &catalog)?
            .0)
    }

    /// Convert this parsed ReBirth song into a validated native [`Project`],
    /// resolving `acid-303`, `tr-808`, `tr-909`, and TR-808 alt voices from `presets`.
    /// Missing presets fall back gracefully to synthesized sub-graphs with non-fatal notices.
    pub fn to_cadence_project_with_presets(
        &self,
        fallback_title: &str,
        presets: &SubgraphPresetCatalog,
    ) -> Result<(Project, Vec<String>)> {
        let (project, _, notices) = self.to_cadence_project_inner(fallback_title, presets)?;
        Ok((project, notices))
    }

    pub(super) fn to_cadence_project_inner(
        &self,
        fallback_title: &str,
        presets: &SubgraphPresetCatalog,
    ) -> Result<(Project, usize, Vec<String>)> {
        let mut notices: Vec<String> = Vec::new();
        let bars = self.song_bars();
        let total_steps = (bars * STEPS_PER_BAR) as u32;
        let song_bpm = clamp_bpm(f64::from(self.bpm_millis) / 1000.0);
        let swing_amount = (f32::from(self.shuffle.min(127)) / 127.0 * 0.36).clamp(0.0, 0.5);

        // Gather effective t=0 state for all devices & mixer.
        let mut init_303 = [self.tb303[0].params, self.tb303[1].params];
        for (idx, arr) in init_303.iter_mut().enumerate() {
            for (c, slot) in arr.iter_mut().enumerate() {
                *slot = self.initial_ctrl(1 + idx, c as u8, *slot);
            }
        }
        let mut init_808 = self.tr808.params;
        for (c, slot) in init_808.iter_mut().enumerate() {
            *slot = self.initial_ctrl(TRACK_808, c as u8, *slot);
        }
        let mut init_909 = self.tr909.params;
        for (c, slot) in init_909.iter_mut().enumerate() {
            *slot = self.initial_ctrl(TRACK_909, c as u8, *slot);
        }
        let mut init_delay = self.delay;
        for (c, slot) in init_delay.iter_mut().enumerate() {
            *slot = self.initial_ctrl(TRACK_DELAY, c as u8, *slot);
        }
        let mut init_dist = self.dist;
        for (c, slot) in init_dist.iter_mut().enumerate() {
            *slot = self.initial_ctrl(TRACK_DIST, c as u8, *slot);
        }
        let mut init_pcf = self.pcf;
        for (c, slot) in init_pcf.iter_mut().enumerate() {
            *slot = self.initial_ctrl(TRACK_PCF, c as u8, *slot);
        }
        let mut init_comp = self.comp;
        for (c, slot) in init_comp.iter_mut().enumerate() {
            *slot = self.initial_ctrl(TRACK_COMP, c as u8, *slot);
        }

        // TR-808 voice selector timelines (`0` UP = Alt `LC..MA`, `!= 0` DN = Primary `LT..CP`).
        let sel_series_808: [BTreeMap<u32, u8>; 5] = std::array::from_fn(|i| {
            let ctrl = TR808_SELECTOR_SPECS[i].ctrl;
            self.ctrl_series(TRACK_808, ctrl, init_808[usize::from(ctrl)], total_steps)
        });
        let sel_modes_808: [Tr808SelectorMode; 5] = std::array::from_fn(|i| {
            let has_primary = sel_series_808[i].values().any(|&v| v != 0);
            let has_alt = sel_series_808[i].values().any(|&v| v == 0);
            match (has_primary, has_alt) {
                (false, true) => Tr808SelectorMode::AltOnly,
                (true, true) => Tr808SelectorMode::Dynamic,
                _ => Tr808SelectorMode::PrimaryOnly,
            }
        });

        let accent_series_808 =
            self.ctrl_series(TRACK_808, DRUM_CTRL_ACCENT, init_808[2], total_steps);
        let accent_quant_808 = DiscreteVariantQuantizer::from_series(&accent_series_808, true);
        let accent_moves_808 = series_varies(&accent_series_808);

        let accent_series_909 =
            self.ctrl_series(TRACK_909, DRUM_CTRL_ACCENT, init_909[2], total_steps);
        let accent_quant_909 = DiscreteVariantQuantizer::from_series(&accent_series_909, true);
        let accent_moves_909 = series_varies(&accent_series_909);

        let flam_series_909 =
            self.ctrl_series(TRACK_909, TR909_CTRL_FLAM, init_909[29], total_steps);
        let flam_quant_909 = DiscreteVariantQuantizer::from_series(&flam_series_909, false);
        let flam_moves_909 = series_varies(&flam_series_909);

        let init_master_lvl = self.initial_ctrl(
            TRACK_MIXER,
            MIXER_CTRL_MASTER_LEVEL,
            self.mixer.master_level,
        );
        let master_lvl_series = self.ctrl_series(
            TRACK_MIXER,
            MIXER_CTRL_MASTER_LEVEL,
            init_master_lvl,
            total_steps,
        );
        let init_comp_target =
            self.initial_ctrl(TRACK_MIXER, MIXER_CTRL_COMP_TARGET, self.mixer.comp_target);
        let init_pcf_target =
            self.initial_ctrl(TRACK_MIXER, MIXER_CTRL_PCF_TARGET, self.mixer.pcf_target);
        let comp_tgt = self.ctrl_series(
            TRACK_MIXER,
            MIXER_CTRL_COMP_TARGET,
            init_comp_target,
            total_steps,
        );
        let comp_en = self.ctrl_series(TRACK_COMP, COMP_CTRL_ENABLE, init_comp[0], total_steps);
        let comp_params: [BTreeMap<u32, u8>; 2] = std::array::from_fn(|i| {
            let ctrl = COMP_CONTROLS[i].ctrl;
            self.ctrl_series(TRACK_COMP, ctrl, init_comp[usize::from(ctrl)], total_steps)
        });
        let pcf_tgt = self.ctrl_series(
            TRACK_MIXER,
            MIXER_CTRL_PCF_TARGET,
            init_pcf_target,
            total_steps,
        );
        let pcf_en = self.ctrl_series(TRACK_PCF, PCF_CTRL_ENABLE, init_pcf[0], total_steps);
        let pcf_ctrls = [
            PCF_CTRL_FREQ,
            PCF_CTRL_RES,
            PCF_CTRL_AMOUNT,
            PCF_CTRL_WAVE,
            PCF_CTRL_DECAY,
            PCF_CTRL_MODE,
        ];
        let pcf_params: [BTreeMap<u32, u8>; 6] = std::array::from_fn(|i| {
            let ctrl = pcf_ctrls[i];
            self.ctrl_series(TRACK_PCF, ctrl, init_pcf[usize::from(ctrl)], total_steps)
        });
        let dist_en = self.ctrl_series(TRACK_DIST, DIST_CTRL_ENABLE, init_dist[0], total_steps);
        let dist_amt = self.ctrl_series(TRACK_DIST, DIST_CTRL_AMOUNT, init_dist[1], total_steps);
        let dist_shape = self.ctrl_series(TRACK_DIST, DIST_CTRL_SHAPE, init_dist[2], total_steps);

        // ReBirth 1.x (`version.major < 4`) has 3 devices (omits TR-909); ReBirth 2.0 has 4.
        let has_909 = self.version.major >= 4;
        let dev_count = if has_909 { 4 } else { 3 };

        let ch_init_en: [u8; 4] = std::array::from_fn(|c| {
            self.initial_ctrl(
                TRACK_MIXER,
                mixer_ch_enable_ctrl(c),
                u8::from(self.mixer.channels[c].enabled),
            )
        });
        let ch_en_series: [BTreeMap<u32, u8>; 4] = std::array::from_fn(|c| {
            self.ctrl_series(
                TRACK_MIXER,
                mixer_ch_enable_ctrl(c),
                ch_init_en[c],
                total_steps,
            )
        });
        let ch_init_lvl: [u8; 4] = std::array::from_fn(|c| {
            self.initial_ctrl(
                TRACK_MIXER,
                mixer_ch_level_ctrl(c),
                self.mixer.channels[c].level,
            )
        });
        let ch_lvl_series: [BTreeMap<u32, u8>; 4] = std::array::from_fn(|c| {
            self.ctrl_series(
                TRACK_MIXER,
                mixer_ch_level_ctrl(c),
                ch_init_lvl[c],
                total_steps,
            )
        });
        let ch_init_pan: [u8; 4] = std::array::from_fn(|c| {
            self.initial_ctrl(
                TRACK_MIXER,
                mixer_ch_pan_ctrl(c),
                self.mixer.channels[c].pan,
            )
        });
        let ch_init_send: [u8; 4] = std::array::from_fn(|c| {
            self.initial_ctrl(
                TRACK_MIXER,
                mixer_ch_send_ctrl(c),
                self.mixer.channels[c].delay_send,
            )
        });
        let ch_send_series: [BTreeMap<u32, u8>; 4] = std::array::from_fn(|c| {
            self.ctrl_series(
                TRACK_MIXER,
                mixer_ch_send_ctrl(c),
                ch_init_send[c],
                total_steps,
            )
        });
        let ch_init_dist: [u8; 4] = std::array::from_fn(|c| {
            self.initial_ctrl(
                TRACK_MIXER,
                mixer_ch_dist_ctrl(c),
                u8::from(self.mixer.channels[c].dist_on),
            )
        });
        let ch_dist_series: [BTreeMap<u32, u8>; 4] = std::array::from_fn(|c| {
            self.ctrl_series(
                TRACK_MIXER,
                mixer_ch_dist_ctrl(c),
                ch_init_dist[c],
                total_steps,
            )
        });
        let dist_activity_steps: [Vec<u32>; 4] =
            std::array::from_fn(|c| union_step_keys(&ch_dist_series[c], &dist_en, false));
        let del_pan_series =
            self.ctrl_series(TRACK_DELAY, DELAY_CTRL_PAN, init_delay[4], total_steps);

        let fx = FxTimelines {
            total_steps,
            init_303,
            init_808,
            init_909,
            init_delay,
            init_dist,
            init_pcf,
            init_comp,
            init_master_lvl,
            master_lvl_series,
            init_comp_target,
            init_pcf_target,
            comp_tgt,
            comp_en,
            comp_params,
            pcf_tgt,
            pcf_en,
            pcf_params,
            dist_en,
            dist_amt,
            dist_shape,
            ch_init_en,
            ch_en_series,
            ch_init_lvl,
            ch_lvl_series,
            ch_init_pan,
            ch_send_series,
            ch_init_dist,
            ch_dist_series,
            dist_activity_steps,
            del_pan_series,
        };

        let title = sanitize_title(&self.title, fallback_title);
        let mut project = Project::new(title.clone());
        let placeholder_section = project.start_section;
        project.version = VERSION;
        project.meta = ProjectMeta {
            title,
            bpm: song_bpm,
            time_signature: TimeSignature::COMMON,
            scale: ScaleSpec::new(drum_midi::BD, (0..12).collect())?,
            swing: 0.0, // Shuffle is applied per-pattern via `TransformOp::Swing`
            end_rule: if self.loop_on {
                EndRule::Loop
            } else {
                EndRule::Stop
            },
            ..ProjectMeta::default()
        };

        let ch_names = ["TB-303 A", "TB-303 B", "TR-808", "TR-909"];
        let prefixes = ["303A", "303B", "808", "909"];
        let grooves = FilterGrooveCatalog::load_from_roots(presets.roots());

        // 1. Build Mixer & shared FX (`Synths`, `Drums`, `Echo` Delay + Return, `Dist`, `PCF`, `Comp`).
        let mixer = build_mixer_and_fx(
            &mut project.graph,
            self.song_mode,
            song_bpm,
            dev_count,
            &ch_names,
            &prefixes,
            &fx,
            &grooves,
        )?;

        // 2. Build TB-303 A/B `GroupScope::Poly` and TR-808/TR-909 `NodeBody::Split` + `GroupKind::Kit` sub-graphs.
        let rig_303_a = build_tb303_subgraph(
            &mut project.graph,
            "TB-303 A",
            &fx.init_303[0],
            self.vintage,
            presets,
            &mut notices,
        )?;
        let rig_303_b = build_tb303_subgraph(
            &mut project.graph,
            "TB-303 B",
            &fx.init_303[1],
            self.vintage,
            presets,
            &mut notices,
        )?;
        let tb303_rigs = [rig_303_a, rig_303_b];
        for idx in 0..2 {
            project.graph.connect_wire(
                tb303_rigs[idx].exit_port(),
                (mixer.channels[idx].entry_audio_node, InPort::AudioIn),
                WirePayload::signal_default(),
            )?;
        }

        let mut tr808_rig = build_tr808_subgraph(
            &mut project.graph,
            &fx.init_808,
            sel_modes_808,
            presets,
            &mut notices,
        )?;
        tr808_rig.connect_audio_to(
            &mut project.graph,
            (mixer.channels[2].entry_audio_node, InPort::AudioIn),
        )?;

        let mut tr909_rig = if has_909 {
            let rig =
                build_tr909_subgraph(&mut project.graph, &fx.init_909, presets, &mut notices)?;
            rig.connect_audio_to(
                &mut project.graph,
                (mixer.channels[3].entry_audio_node, InPort::AudioIn),
            )?;
            Some(rig)
        } else {
            None
        };

        let mut used_names: HashSet<String> = project
            .graph
            .nodes()
            .values()
            .map(|n| n.name.clone())
            .collect();
        let pcf_groove_curves: Vec<NodeId> = mixer
            .channels
            .iter()
            .filter_map(|c| c.pcf_groove_curve_id)
            .collect();

        // 3. Build Patterns (`Notes` + `Swing` + `Transpose`), Musical Sections, and `ScoreEdge`s.
        let pattern_node_budget = MAX_NODES.saturating_sub(192);
        let mut catalogs = [
            DevicePatternCatalog::new(swing_amount, pattern_node_budget),
            DevicePatternCatalog::new(swing_amount, pattern_node_budget),
            DevicePatternCatalog::new(swing_amount, pattern_node_budget),
            DevicePatternCatalog::new(swing_amount, pattern_node_budget),
        ];

        let (start_section, arranged) = self.build_sections_and_patterns(
            &mut project.graph,
            &mut used_names,
            bars,
            total_steps,
            song_bpm,
            swing_amount,
            dev_count,
            &prefixes,
            &fx,
            sel_modes_808,
            &sel_series_808,
            &accent_series_808,
            &accent_quant_808,
            accent_moves_808,
            &accent_series_909,
            &accent_quant_909,
            accent_moves_909,
            &flam_series_909,
            &flam_quant_909,
            flam_moves_909,
            &mut catalogs,
            &pcf_groove_curves,
        )?;

        project.start_section = start_section;
        let _ = project.remove_node(placeholder_section);

        // 4. Emit Song-Mode parameter automations (splicing any sampled pad Tone/Decay nodes).
        let automations = self.build_song_automations(
            &mut project.graph,
            &mut used_names,
            &fx,
            dev_count,
            has_909,
            &prefixes,
            &tb303_rigs,
            &mut tr808_rig,
            tr909_rig.as_mut(),
            &mixer,
            &arranged,
        );

        // 5. Connect all materialized device event terminals (`Notes` / `Swing` / `Transpose`)
        //    to their target `Poly` or `Kit` sub-graph entry ports!
        for idx in 0..2 {
            for tid in catalogs[idx].take_unwired_terminals() {
                for dst in tb303_rigs[idx].entry_ports() {
                    project.graph.connect_wire(
                        (tid, OutPort::Out),
                        dst,
                        WirePayload::signal_default(),
                    )?;
                }
            }
        }
        for tid in catalogs[2].take_unwired_terminals() {
            wire_events_to_kit(&mut project.graph, tid, &tr808_rig)?;
        }
        if let Some(rig909) = &tr909_rig {
            for tid in catalogs[3].take_unwired_terminals() {
                wire_events_to_kit(&mut project.graph, tid, rig909)?;
            }
        }

        project
            .validate()
            .context("Converted ReBirth song failed Cadence graph project validation")?;
        Ok((project, automations, notices))
    }
}
