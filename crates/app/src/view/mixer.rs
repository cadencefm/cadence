//! Semantic Mixer deck view: Sound Rack Out strips, trim/pan, M/S, live stereo meters, routing, sends, FX, ducks.
use super::format_db;
use cadence_core::dsp::{format_db_fixed, lin_to_db};
use cadence_core::mixer::{EffectDevice, EffectKindTag, OutParam, RackRef, RackRole};
use cadence_core::params::{format_pan, ParamRef};
use cadence_core::runtime::{AudioSnapshot, RackMeter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerRole {
    Master,
    Voice,
    Bus,
    Return,
}

impl From<RackRole> for MixerRole {
    fn from(role: RackRole) -> Self {
        match role {
            RackRole::Master => Self::Master,
            RackRole::Voice => Self::Voice,
            RackRole::Bus => Self::Bus,
            RackRole::Return => Self::Return,
        }
    }
}

impl MixerRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Master => "MASTER",
            Self::Voice => "VOICE",
            Self::Bus => "BUS",
            Self::Return => "RETURN",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Master => "MST",
            Self::Voice => "VOX",
            Self::Bus => "BUS",
            Self::Return => "RET",
        }
    }
}

/// Select by the unrounded reduction in dB, then by the held peak.
/// A limiter wins an exact tie, including an idle chain.
pub(super) fn strip_dynamics_gr(
    inserts: &[EffectDevice],
    snapshot: &AudioSnapshot,
) -> (f32, f32, Option<&'static str>) {
    use EffectKindTag::*;
    inserts
        .iter()
        .filter(|dev| !dev.bypassed)
        .filter_map(|dev| {
            let kind = dev.kind.tag();
            match kind {
                Compressor | Limiter => Some((
                    snapshot.effect_gain_reduction_db(dev.id),
                    snapshot.effect_gr_hold_db(dev.id),
                    kind,
                )),
                Delay | Reverb | Eq | Chorus | Drive | Filter => None,
            }
        })
        .max_by(|(gr, hold, kind), (other_gr, other_hold, other_kind)| {
            gr.total_cmp(other_gr)
                .then_with(|| hold.total_cmp(other_hold))
                .then_with(|| (*kind == Limiter).cmp(&(*other_kind == Limiter)))
        })
        .map_or((0.0, 0.0, None), |(gr, hold, kind)| {
            (gr, hold, Some(kind.short_tag()))
        })
}

// Meter labels show tenths of a decibel. Activate above half a display step.
const HALF_READOUT_STEP_DB: f32 = 0.1 / 2.0;

/// Whether a current or held reduction warrants an active meter readout.
pub fn visible_gain_reduction_db(db: f32) -> bool {
    db.is_finite() && db > HALF_READOUT_STEP_DB
}

fn strip_meter_labels(
    meter: Option<&RackMeter>,
    gr_db: f32,
    gr_hold_db: f32,
    gr_tag: Option<&str>,
) -> (String, Option<String>) {
    let Some(meter) = meter else {
        return ("HOT".into(), None);
    };
    let in_hold = meter.input_peak_hold[0].max(meter.input_peak_hold[1]);
    let out_hold = meter.output_peak_hold[0].max(meter.output_peak_hold[1]);
    let peak_db = lin_to_db(in_hold.max(out_hold));
    // The wide badge has room for two integral digits. The engine owns the hot flag.
    let badge = if peak_db > HALF_READOUT_STEP_DB {
        format!("HOT +{:.1}", peak_db.min(99.9))
    } else {
        "HOT".into()
    };
    let flag = if meter.clipped {
        " · !CLIP"
    } else if meter.hot {
        " · HOT (32f)"
    } else {
        ""
    };
    let reduction = match gr_tag {
        Some(tag) if visible_gain_reduction_db(gr_db.max(gr_hold_db)) => {
            format!(" · {tag} -{gr_db:4.1} (pk -{gr_hold_db:4.1}) dB")
        }
        _ => String::new(),
    };
    let summary = format!(
        "pre {} · L {} / R {} · hold {} dBFS{flag}{reduction}",
        format_db_fixed(in_hold),
        format_db_fixed(meter.output_peak[0]),
        format_db_fixed(meter.output_peak[1]),
        format_db_fixed(out_hold),
    );
    (badge, Some(summary))
}

/// Reserve a neighbor on either side only when the selection can still move
/// between two interior strips without scrolling. A pinned Master has no bank index.
pub fn mixer_bank_scroll_window(
    selected_bank_idx: Option<usize>,
    bank_len: usize,
    visible_slots: usize,
    prev_first: usize,
) -> usize {
    const MIN_STRIPS_WITH_NEIGHBORS: usize = 4;
    let margin = usize::from(visible_slots >= MIN_STRIPS_WITH_NEIGHBORS);
    follow_window(
        selected_bank_idx,
        bank_len,
        visible_slots,
        prev_first,
        margin,
    )
}

/// Compute the top visible row index for smooth edge-following vertical scrolling inside the
/// Mixer's fixed-height channel detail stack (`FX / SND / OUT / DUCK`).
pub fn mixer_detail_scroll_window(
    focused_row: Option<usize>,
    total_rows: usize,
    visible_rows: usize,
    prev_first: usize,
) -> usize {
    follow_window(focused_row, total_rows, visible_rows, prev_first, 0)
}

/// Move only as far as needed to reveal the selection. Without a selection,
/// preserve the existing position within the bounds of the resized window.
fn follow_window(
    selected: Option<usize>,
    total: usize,
    visible: usize,
    prev_first: usize,
    margin: usize,
) -> usize {
    if visible == 0 || total <= visible {
        return 0;
    }
    let max_first = total - visible;
    let Some(index) = selected else {
        return prev_first.min(max_first);
    };
    let index = index.min(total - 1);
    let earliest = index.saturating_sub(visible - margin - 1);
    let latest = index.saturating_sub(margin);
    prev_first.clamp(earliest, latest).min(max_first)
}

/// Capacity measured in strips and rows by the frontend for one Mixer tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerCapacity {
    pub(crate) strips: usize,
    pub(crate) detail_rows: usize,
    pub(crate) master_pinned: bool,
}

impl MixerCapacity {
    pub fn new(strips: usize, detail_rows: usize, master_pinned: bool) -> Self {
        Self {
            strips: strips.max(1),
            detail_rows,
            master_pinned,
        }
    }

    pub(crate) fn bank_len(self, project: &cadence_core::material::Project) -> usize {
        project.racks.len() + usize::from(!self.master_pinned)
    }
}

#[derive(Clone, Debug)]
pub struct MixerDeckView {
    pub zoom: super::ListZoom,
    pub racks: Vec<MixerRackView>,
    pub selected_index: usize,
    pub hovered_rack: Option<RackRef>,
    pub bank_follow_selection: bool,
    pub detail_follow_selection: bool,
    pub hovered_chip_scroll: Option<(RackRef, usize)>,
    pub focused_slot: crate::MixerSlot,
    /// Leftmost visible non-Master bank strip index (smoothly tracked across frames).
    pub bank_scroll: usize,
    /// Top visible row index inside the fixed-height bottom strip detail stack.
    pub detail_scroll: usize,
    pub pending: bool,
    pub solo_audition: bool,
}

#[derive(Clone, Debug)]
pub struct MixerRackView {
    pub rack: RackRef,
    pub index: usize,
    pub name: String,
    pub role: MixerRole,
    pub selected: bool,
    pub gain: f32,
    pub gain_db: String,
    pub pan: f32,
    pub pan_label: String,
    pub muted: bool,
    pub solo: bool,
    pub route_name: String,
    /// Output destination Rack (`None` for Master).
    pub output_target: Option<RackRef>,
    pub sends: Vec<(String, f32)>,
    /// 1:1 with `sends`: destination Return Rack reference and live send level (`0.0..=1.0`).
    pub send_targets: Vec<(RackRef, f32)>,
    /// 1:1 with `sends`: parameter address for each send slot.
    pub send_addresses: Vec<ParamRef>,
    /// 1:1 with `sends`: true when modulated or bound to a Project Macro.
    pub send_controlled: Vec<bool>,
    pub chain: Vec<(String, bool)>,
    pub ducks: Vec<String>,
    /// 1:1 with `ducks`: `(depth, recovery_ms, source_lane_name)` for the vertical detail stack.
    pub duck_details: Vec<(f32, f32, String)>,
    /// Unique Voice Racks driving sidechain ducks onto this Rack.
    pub duck_sources: Vec<RackRef>,
    pub level_modulators: Vec<String>,
    /// Live automated gain scale (`0.0..=1.0`) when a direct `ParamRef::Out { Gain }`
    /// modulation is active.
    pub automated_gain_scale: Option<f32>,
    /// Live effective automated gain (`out.gain * gain_scale`) when modulated.
    pub effective_gain: Option<f32>,
    /// Formatted dB string for `effective_gain` when modulated.
    pub effective_gain_db: Option<String>,
    pub pan_modulators: Vec<String>,
    /// Live automated pan (`-1.0..=1.0`) when `ParamRef::Out { Pan }` is driven.
    pub effective_pan: Option<f32>,
    /// Formatted pan string for `effective_pan` when modulated.
    pub effective_pan_label: Option<String>,
    pub meter: Option<RackMeter>,
    pub meter_norms: Option<super::StereoMeterNorms>,
    pub gain_meter_norm: f32,
    pub effective_gain_meter_norm: Option<f32>,
    /// Pre-formatted wide hot badge label (e.g. `"HOT +1.8"` or `"HOT"`).
    pub hot_badge_wide: String,
    /// Pre-formatted bottom-stack meter readout line (eliminating `lin_to_db` / `format_db_fixed` in GUI).
    pub meter_detail_summary: Option<String>,
    /// Live dynamics gain reduction in dB (`>= 0.0`) from the primary active Compressor/Limiter.
    pub gr_db: f32,
    /// Peak-held dynamics gain reduction in dB (`>= 0.0`).
    pub gr_hold_db: f32,
    /// Primary active dynamics tag (`Some("CMP")` or `Some("LIM")`), if any non-bypassed dynamics FX exists.
    pub gr_tag: Option<&'static str>,
}

impl crate::view::FrameProjection<'_> {
    pub(super) fn build_mixer_view(&self, tile: &crate::layout::Tile) -> MixerDeckView {
        let snapshot = self.snapshot;
        let project = self.playback.document().project();
        let solo_audition = self.playback.is_solo_auditioning();
        let (selected_index, window) = self.workspace.mixer_window(tile, project);
        let query_time = self.query_time;
        let mut live_cache = super::live_params::LiveParamCache::for_snapshot(snapshot);

        let racks: Vec<MixerRackView> = crate::workspace::mixer::strips(project)
            .enumerate()
            .map(|(index, channel)| {
                let rack = channel.rack_ref();
                let gain = channel.out().gain();
                let pan = channel.out().pan();
                let chain = channel
                    .chain
                    .iter()
                    .map(|d| (d.name.clone(), d.bypassed))
                    .collect();
                let output_target = (!rack.is_master()).then_some(channel.out().output());
                let route_name = output_target
                    .map_or("DAC / WAV output", |target| {
                        crate::workspace::mixer::label(self.playback.document().project(), target)
                    })
                    .to_owned();
                let send_targets = rack
                    .id()
                    .map(|id| {
                        crate::workspace::mixer::send_targets(
                            self.playback.document().project(),
                            id,
                        )
                    })
                    .unwrap_or_default();
                let mut sends = Vec::with_capacity(send_targets.len());
                let mut send_targets_view = Vec::with_capacity(send_targets.len());
                let mut send_addresses = Vec::with_capacity(send_targets.len());
                let mut send_controlled = Vec::with_capacity(send_targets.len());
                for (target, explicit) in send_targets {
                    let addr = ParamRef::Send { rack, target };
                    let amount = self
                        .evaluate_live_param_cached(addr, query_time, &mut live_cache)
                        .or(explicit)
                        .unwrap_or_default();
                    let target = RackRef::Rack(target);
                    sends.push((
                        crate::workspace::mixer::label(self.playback.document().project(), target)
                            .to_owned(),
                        amount,
                    ));
                    send_targets_view.push((target, amount));
                    send_addresses.push(addr);
                    send_controlled.push(self.parameters.param_is_controlled(addr));
                }

                let gain_addr = ParamRef::Out {
                    rack,
                    param: OutParam::Gain,
                };
                let level_modulators = self.rack_modulator_labels(gain_addr, query_time);
                let (eff_gain_val, automated_gain_scale, gain_dynamic) =
                    self.evaluate_effective_rack_gain_at(rack, gain, query_time, &mut live_cache);
                let effective_gain = gain_dynamic.then_some(eff_gain_val);
                let effective_gain_db = effective_gain.map(format_db);

                let pan_addr = ParamRef::Out {
                    rack,
                    param: OutParam::Pan,
                };
                let pan_modulators = self.rack_modulator_labels(pan_addr, query_time);
                let effective_pan = self
                    .evaluate_live_param_cached(pan_addr, query_time, &mut live_cache)
                    .map(|v| OutParam::Pan.denormalize(v));
                let effective_pan_label = effective_pan.map(format_pan);

                let mut ducks = Vec::new();
                let mut duck_details = Vec::new();
                let mut duck_sources = Vec::new();
                for d in project.ducks.iter().filter(|d| d.target() == rack) {
                    ducks.push(d.name().to_string());
                    let lane = self.playback.document().project().lane(d.source_lane());
                    let src_name = lane.map_or("Missing", |l| l.name.as_str()).to_string();
                    duck_details.push((d.depth(), d.recovery_ms(), src_name));
                    if let Some(src_rack) = lane.map(|l| RackRef::Rack(l.rack)) {
                        if !duck_sources.contains(&src_rack) {
                            duck_sources.push(src_rack);
                        }
                    }
                }

                let meter = if solo_audition {
                    None
                } else {
                    snapshot.rack_meter(rack).copied()
                };
                let (gr_db, gr_hold_db, gr_tag) = if solo_audition {
                    (0.0, 0.0, None)
                } else {
                    strip_dynamics_gr(&channel.chain, snapshot)
                };
                let meter_norms = meter.as_ref().map(super::StereoMeterNorms::from_rack_meter);
                let gain_meter_norm = cadence_core::dsp::lin_to_meter_norm(gain);
                let effective_gain_meter_norm =
                    effective_gain.map(cadence_core::dsp::lin_to_meter_norm);
                let (hot_badge_wide, meter_detail_summary) =
                    strip_meter_labels(meter.as_ref(), gr_db, gr_hold_db, gr_tag);

                MixerRackView {
                    rack,
                    index,
                    name: channel.name.clone(),
                    role: channel.role().into(),
                    selected: index == selected_index,
                    gain,
                    gain_db: format_db(gain),
                    pan,
                    pan_label: format_pan(pan),
                    muted: self.playback.document().flags().rack_muted(rack),
                    solo: self.playback.document().flags().rack_solo(rack),
                    route_name,
                    output_target,
                    sends,
                    send_targets: send_targets_view,
                    send_addresses,
                    send_controlled,
                    chain,
                    ducks,
                    duck_details,
                    duck_sources,
                    level_modulators,
                    automated_gain_scale,
                    effective_gain,
                    effective_gain_db,
                    pan_modulators,
                    effective_pan,
                    effective_pan_label,
                    meter,
                    meter_norms,
                    gain_meter_norm,
                    effective_gain_meter_norm,
                    hot_badge_wide,
                    meter_detail_summary,
                    gr_db,
                    gr_hold_db,
                    gr_tag,
                }
            })
            .collect();

        MixerDeckView {
            zoom: window.zoom(),
            racks,
            selected_index,
            hovered_rack: self.workspace.hovered_mixer_rack(tile.id),
            bank_follow_selection: window.bank_follow(),
            detail_follow_selection: window.detail_follow(),
            hovered_chip_scroll: window.hovered_chip_scroll(),
            focused_slot: window.slot(),
            bank_scroll: window.bank_scroll(),
            detail_scroll: window.detail_scroll(),
            pending: snapshot.pending,
            solo_audition,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::view::DeckView;
    use crate::App;
    use crate::StudioCommand;
    use cadence_core::material::{Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit};
    use cadence_core::mixer::{OutParam, Rack, RackRef};
    use cadence_core::params::{ParamRef, ValueMode};
    use cadence_core::runtime::AudioSnapshot;

    #[test]
    fn dynamics_follow_the_strongest_current_reduction_then_hold_then_limiter() {
        use super::strip_dynamics_gr;
        use cadence_core::mixer::EffectDevice;

        let mut chain = [EffectDevice::compressor(1), EffectDevice::limiter(2)];
        let mut snapshot = AudioSnapshot::default();
        snapshot.set_effect_meter(1, 2.000_01, 3.0);
        snapshot.set_effect_meter(2, 2.0, 4.0);
        for _ in 0..2 {
            assert_eq!(
                strip_dynamics_gr(&chain, &snapshot),
                (2.000_01, 3.0, Some("CMP"))
            );
            chain.reverse();
        }
        snapshot.set_effect_meter(1, 2.0, 5.0);
        assert_eq!(
            strip_dynamics_gr(&chain, &snapshot),
            (2.0, 5.0, Some("CMP"))
        );
        snapshot.set_effect_meter(1, 2.0, 4.0);
        assert_eq!(
            strip_dynamics_gr(&chain, &snapshot),
            (2.0, 4.0, Some("LIM"))
        );
        chain[1].bypassed = true;
        assert_eq!(
            strip_dynamics_gr(&chain, &snapshot),
            (2.0, 4.0, Some("CMP"))
        );
    }

    #[test]
    fn strip_labels_show_excess_and_reduction_at_tenth_db_precision() {
        use super::strip_meter_labels;
        use cadence_core::dsp::db_to_lin;
        use cadence_core::runtime::RackMeter;

        let mut meter = RackMeter {
            input_peak_hold: [db_to_lin(0.049), 0.0],
            hot: true,
            ..RackMeter::default()
        };
        let (badge, summary) = strip_meter_labels(Some(&meter), 0.0, 0.05, Some("CMP"));
        assert_eq!(badge, "HOT");
        assert!(summary.unwrap().ends_with(" · HOT (32f)"));

        meter.output_peak_hold[1] = db_to_lin(0.051);
        let (badge, summary) = strip_meter_labels(Some(&meter), 0.0, 0.051, Some("CMP"));
        assert_eq!(badge, "HOT +0.1");
        assert!(summary.unwrap().contains(" · CMP"));
    }

    #[test]
    fn mixer_view_projects_live_automated_effective_gain() {
        let mut project = Project::demo();
        let target_rack = project.racks[0].id;
        project.racks[0].set_out_gain(0.8).unwrap();
        let pat_id = project.max_id() + 1;
        project.nodes.push(Node::named(
            pat_id,
            "Fade In",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Ramp,
                points: vec![
                    ValuePoint {
                        step: 0,
                        value: 0.25,
                    },
                    ValuePoint {
                        step: 8,
                        value: 0.75,
                    },
                ],
            },
        ));
        let mod_id = project.max_id() + 1;
        project.modulations.push(Modulation {
            id: mod_id,
            name: "Rack0 Fade".into(),
            node: pat_id,
            target: ParamRef::Out {
                rack: RackRef::Rack(target_rack),
                param: OutParam::Gain,
            },
        });

        let mut app = App::new_in_memory(project, "demo.json".into()).unwrap();
        app.studio(StudioCommand::GoDeck(crate::layout::DeckKind::Mixer))
            .unwrap();

        let snap_mid = AudioSnapshot {
            playing: true,
            absolute_step: 4,
            step_fraction: 0.0,
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap_mid, "silent");
        let mixer = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Mixer(m) => Some(m),
                _ => None,
            })
            .expect("MixerDeckView");
        let r = mixer
            .racks
            .iter()
            .find(|c| c.rack == RackRef::Rack(target_rack))
            .expect("target rack");
        // Midpoint of 0.25 -> 0.75 ramp at step 4 is 0.50; 0.8 * 0.50 = 0.40!
        assert!((r.automated_gain_scale.unwrap() - 0.5).abs() < 1e-3);
        assert!((r.effective_gain.unwrap() - 0.4).abs() < 1e-3);
        assert!(r.effective_gain_db.is_some());

        // Unmodulated Rack has None for automated gain fields.
        let master = mixer
            .racks
            .iter()
            .find(|c| c.rack == RackRef::Master)
            .expect("master rack");
        assert!(master.automated_gain_scale.is_none());
        assert!(master.effective_gain.is_none());
    }

    #[test]
    fn mixer_view_preserves_plus_6db_headroom_for_macro_and_scaled_boosted_strips() {
        use cadence_core::dsp::{db_to_lin, MAX_CHANNEL_GAIN};
        use cadence_core::macros::{MacroBinding, MacroControl};
        use cadence_core::mixer::OutParam;
        use cadence_core::params::ParamRef;

        let mut project = Project::demo();
        let r0_id = project.racks[0].id;
        let r1_id = project.racks[1].id;
        let r0_ref = RackRef::Rack(r0_id);
        let r1_ref = RackRef::Rack(r1_id);

        // r0: boosted strip (+3.5 dB = ~1.496) * OutGainScale (0.9) = ~1.347 > 1.0 (never clamped at 1.0!)
        let boost = db_to_lin(3.5);
        project.racks[0].set_out_gain(boost).unwrap();
        let pat_id = project.max_id() + 1;
        project.nodes.push(Node::named(
            pat_id,
            "Scale90",
            NodeBody::Values {
                unit: ValueUnit::Normalized,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.9,
                }],
            },
        ));
        let mod_id = project.max_id() + 2;
        project.modulations.push(Modulation {
            id: mod_id,
            name: "Rack0 Scale".into(),
            node: pat_id,
            target: ParamRef::Out {
                rack: r0_ref,
                param: OutParam::Gain,
            },
        });

        // r1: static Macro driving OutParam::Gain to norm 1.0 (+6.02 dB = 2.0) without OutGainScale.
        project.macros.push(MacroControl {
            index: 0,
            name: "HotBoost".into(),
            value: 1.0,
            bindings: vec![MacroBinding::new(
                ParamRef::Out {
                    rack: r1_ref,
                    param: OutParam::Gain,
                },
                0.0,
                1.0,
            )],
        });

        let mut app = App::new_in_memory(project, "headroom.json".into()).unwrap();
        app.studio(StudioCommand::GoDeck(crate::layout::DeckKind::Mixer))
            .unwrap();
        let snap = AudioSnapshot {
            playing: true,
            absolute_step: 2,
            step_fraction: 0.0,
            sample_rate: 48_000,
            ..AudioSnapshot::default()
        };
        let fv = app.frame_view(&snap, "silent");
        let mixer = fv
            .decks
            .iter()
            .find_map(|d| match &d.view {
                DeckView::Mixer(m) => Some(m),
                _ => None,
            })
            .expect("MixerDeckView");

        let v0 = mixer.racks.iter().find(|c| c.rack == r0_ref).unwrap();
        assert!((v0.effective_gain.unwrap() - boost * 0.9).abs() < 1e-3);
        assert!(v0.effective_gain.unwrap() > 1.3);

        let v1 = mixer.racks.iter().find(|c| c.rack == r1_ref).unwrap();
        assert!(v1.automated_gain_scale.is_none());
        assert!((v1.effective_gain.unwrap() - MAX_CHANNEL_GAIN).abs() < 1e-4);
        assert_eq!(v1.effective_gain_db.as_deref(), Some("+6.0"));
    }

    #[test]
    fn mixer_bank_scroll_window_slides_smoothly_with_scrolloff_and_preserves_master_jump() {
        use super::{mixer_bank_scroll_window, mixer_detail_scroll_window};

        // 13 bank strips, 6 visible slots -> scrolloff = 1 (since visible_slots >= 4).
        assert_eq!(mixer_bank_scroll_window(Some(0), 13, 6, 0), 0);
        assert_eq!(mixer_bank_scroll_window(Some(4), 13, 6, 0), 0);
        // Reaching index 5 (rightmost visible slot) slides by 1 to expose lookahead index 6.
        assert_eq!(mixer_bank_scroll_window(Some(5), 13, 6, 0), 1);
        assert_eq!(mixer_bank_scroll_window(Some(6), 13, 6, 1), 2);
        // Stepping back keeps scroll until hitting leading scrolloff margin (first + 1).
        assert_eq!(mixer_bank_scroll_window(Some(4), 13, 6, 2), 2);
        assert_eq!(mixer_bank_scroll_window(Some(3), 13, 6, 2), 2);
        assert_eq!(mixer_bank_scroll_window(Some(2), 13, 6, 2), 1);
        // Clamped at max_first = 13 - 6 = 7 when at end of bank.
        assert_eq!(mixer_bank_scroll_window(Some(12), 13, 6, 2), 7);
        // Focusing pinned Master (`None`) preserves the current bank scroll without jumping.
        assert_eq!(mixer_bank_scroll_window(None, 13, 6, 2), 2);
        // Narrow viewport (< 4 visible slots) uses 0 scrolloff (strict edge-following).
        assert_eq!(mixer_bank_scroll_window(Some(2), 10, 3, 0), 0);
        assert_eq!(mixer_bank_scroll_window(Some(3), 10, 3, 0), 1);
        assert_eq!(mixer_bank_scroll_window(Some(3), 10, 4, 0), 1);
        assert_eq!(mixer_bank_scroll_window(None, 10, 4, 8), 6);
        assert_eq!(mixer_bank_scroll_window(Some(3), 10, 0, 1), 0);

        // Detail vertical scroll slides smoothly edge-by-edge.
        assert_eq!(mixer_detail_scroll_window(None, 6, 3, 0), 0);
        assert_eq!(mixer_detail_scroll_window(Some(2), 6, 3, 0), 0);
        assert_eq!(mixer_detail_scroll_window(Some(3), 6, 3, 0), 1);
        assert_eq!(mixer_detail_scroll_window(Some(5), 6, 3, 1), 3);
        assert_eq!(mixer_detail_scroll_window(Some(3), 6, 3, 3), 3);
        assert_eq!(mixer_detail_scroll_window(Some(2), 6, 3, 3), 2);
    }

    fn mixer_project() -> Project {
        let mut project = Project::demo();
        // Add 6 extra Voice Racks so we have > 6 bank strips + Master.
        for i in 0..6 {
            let id = project.max_id() + 1;
            project.racks.push(Rack::voice(
                id,
                format!("Aux {i}"),
                cadence_core::rack::RackPatch::default_synth(),
            ));
        }
        // Four FX plus the output row exceed a compact strip's capacity.
        project.racks[0].chain.clear();
        for _ in 0..4 {
            let dev_id = project.max_id() + 1;
            project.racks[0]
                .chain
                .push(cadence_core::mixer::EffectDevice::eq(dev_id));
        }

        project
    }

    #[test]
    fn mixer_twins_keep_their_strip_cursor_hover_and_viewport_across_focus_changes() {
        use crate::layout::{DeckKind, SplitAxis};
        use crate::pointer::{HoveredContext, HoveredEntity, MixerOp, WorkspaceOp};
        use crate::MixerSlot;

        let mut app = App::new_in_memory(mixer_project(), "mixers.json".into()).unwrap();
        app.studio(StudioCommand::GoDeck(DeckKind::Mixer)).unwrap();
        let first = app.layout().focus();
        let strip = app.controls().mixer_racks().next().unwrap();
        app.pointer_mixer(MixerOp::SelectMixerRack(strip)).unwrap();
        app.view(crate::Cursor::Mixer(MixerSlot::Pan)).unwrap();
        app.view(WorkspaceOp::ToggleTilePin(first)).unwrap();
        app.view(WorkspaceOp::SplitTile {
            tile: first,
            axis: SplitAxis::Horizontal,
            kind: Some(DeckKind::Mixer),
        })
        .unwrap();
        let second = app.layout().focus();
        app.observe_panes(
            Default::default(),
            [(
                first,
                crate::view::PaneCapacity::Mixer(super::MixerCapacity::new(1, 2, false)),
            )],
        );
        app.observe_panes(
            Default::default(),
            [(
                second,
                crate::view::PaneCapacity::Mixer(super::MixerCapacity::new(5, 4, true)),
            )],
        );
        app.pointer_mixer(MixerOp::SelectMixerRack(RackRef::Master))
            .unwrap();
        app.view(WorkspaceOp::ToggleTilePin(second)).unwrap();

        let mixer = |app: &App, id| {
            let frame = app.frame_view(&AudioSnapshot::default(), "");
            let tile = frame.decks.into_iter().find(|d| d.id == id).unwrap();
            let DeckView::Mixer(view) = tile.view else {
                panic!("Mixer tile")
            };
            view
        };
        let hover = |tile| HoveredContext {
            tile: Some(tile),
            deck: Some(DeckKind::Mixer),
            entity: Some(HoveredEntity::MixerRack {
                rack: strip,
                slot: None,
            }),
            param: None,
            radial_target: None,
            cursor_pos: [0.0; 2],
        };
        let pan = |app: &mut App, tile, delta_x, delta_y| {
            use crate::pointer::{ViewportOp, ViewportTarget};
            app.view(ViewportOp::ScrollDeck {
                target: ViewportTarget::at(&hover(tile)).unwrap(),
                delta_x,
                delta_y,
            })
            .unwrap();
        };
        app.observe_pointer(crate::pointer::PointerObservation::Contact(hover(first)));
        pan(&mut app, first, 0.0, 9.0);
        let a = mixer(&app, first);
        let b = mixer(&app, second);
        assert_eq!(app.layout().focus(), second);
        assert_eq!(app.editor().workspace().selection().rack(), RackRef::Master);
        assert_eq!(a.selected_index, 0);
        assert!(a.racks[0].selected);
        assert!(b.racks.last().unwrap().selected);
        assert_eq!(
            (a.focused_slot, b.focused_slot),
            (MixerSlot::Pan, MixerSlot::Fader)
        );
        assert_eq!((a.detail_scroll, b.detail_scroll), (3, 0));
        assert_eq!((a.hovered_rack, b.hovered_rack), (Some(strip), None));
        pan(&mut app, first, 100.0, 0.0);
        assert_eq!(
            mixer(&app, first).bank_scroll,
            app.controls().mixer_racks().count() - 1
        );
        assert_eq!(mixer(&app, second).bank_scroll, 0);

        app.view(WorkspaceOp::FocusTile(first)).unwrap();
        assert_eq!(app.editor().workspace().selection().rack(), strip);
        assert_eq!(app.editor().workspace().mixer().page_size(), 1);
        assert_eq!(app.editor().workspace().mixer().slot(), MixerSlot::Pan);
        app.observe_pointer(crate::pointer::PointerObservation::Contact(hover(second)));
        pan(&mut app, second, 0.0, 8.0);
        assert_eq!(mixer(&app, second).hovered_chip_scroll, Some((strip, 1)));
        assert_eq!(mixer(&app, first).hovered_chip_scroll, None);
        assert_eq!(mixer(&app, first).detail_scroll, 3);
        app.view(WorkspaceOp::ToggleTilePin(second)).unwrap();
        assert_eq!(mixer(&app, second).selected_index, 0);
        assert_eq!(mixer(&app, second).focused_slot, MixerSlot::Fader);
        app.view(WorkspaceOp::CloseTile(second)).unwrap();
        let before = *app.editor().workspace().mixer();
        app.observe_pointer(crate::pointer::PointerObservation::Contact(hover(first)));
        pan(&mut app, second, -2.0, -2.0);
        app.observe_panes(
            Default::default(),
            [(
                second,
                crate::view::PaneCapacity::Mixer(super::MixerCapacity::new(8, 8, true)),
            )],
        );
        assert_eq!(*app.editor().workspace().mixer(), before);
    }

    #[test]
    fn mixer_view_tracks_smooth_bank_scroll_and_resets_detail_scroll_on_rack_switch() {
        let project = mixer_project();
        let r0_id = project.racks[0].id;
        let mut app = App::new_in_memory(project, "scroll.json".into()).unwrap();
        app.studio(StudioCommand::GoDeck(crate::layout::DeckKind::Mixer))
            .unwrap();
        app.observe_panes(
            Default::default(),
            [(
                app.layout().focus(),
                crate::view::PaneCapacity::Mixer(super::MixerCapacity::new(5, 3, true)),
            )],
        );
        assert_eq!(app.editor().workspace().mixer().page_size(), 5);
        assert_eq!(app.editor().workspace().mixer().detail_rows(), 3);
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerRack(RackRef::Rack(
            r0_id,
        )))
        .unwrap();

        let snap = AudioSnapshot::default();
        let get_mixer = |a: &App| -> super::MixerDeckView {
            a.frame_view(&snap, "silent")
                .decks
                .into_iter()
                .find_map(|d| match d.view {
                    DeckView::Mixer(m) => Some(m),
                    _ => None,
                })
                .expect("MixerDeckView")
        };

        // Visual top-to-bottom slot focus (`FX0 -> FX1 -> FX2 -> FX3 -> OUT -> Fader -> Pan`)
        // scrolls `detail_scroll` smoothly across the 3-row chip bay and resets on Rack switch.
        assert_eq!(
            app.editor().workspace().mixer().slot(),
            crate::MixerSlot::Fader
        );
        assert_eq!(get_mixer(&app).detail_scroll, 0);
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerSlot(
            crate::MixerSlot::Pan,
        ))
        .unwrap();
        assert_eq!(
            app.editor().workspace().mixer().slot(),
            crate::MixerSlot::Pan
        );

        // Select Output (row 4 in chip bay), scrolling the 3-row chip window to offset 2.
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerSlot(
            crate::MixerSlot::Output,
        ))
        .unwrap();
        assert_eq!(
            app.editor().workspace().mixer().slot(),
            crate::MixerSlot::Output
        );
        assert_eq!(get_mixer(&app).detail_scroll, 2);

        // Select FX0 (row 0) -> chip window scrolls smoothly back to 0.
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerSlot(
            crate::MixerSlot::Insert(0),
        ))
        .unwrap();
        assert_eq!(
            app.editor().workspace().mixer().slot(),
            crate::MixerSlot::Insert(0)
        );
        assert_eq!(get_mixer(&app).detail_scroll, 0);
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerSlot(
            crate::MixerSlot::Insert(2),
        ))
        .unwrap();
        assert_eq!(get_mixer(&app).detail_scroll, 0);
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerSlot(
            crate::MixerSlot::Output,
        ))
        .unwrap();
        assert_eq!(get_mixer(&app).detail_scroll, 2);

        // Select Master directly: bank_scroll stays 0 while Master is selected, detail_scroll resets!
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerRack(RackRef::Master))
            .unwrap();
        let m_master = get_mixer(&app);
        assert_eq!(
            m_master.racks[m_master.selected_index].role,
            super::MixerRole::Master
        );
        assert_eq!(m_master.bank_scroll, 0);
        assert_eq!(m_master.detail_scroll, 0);

        // Select last non-Master strip: slides bank to the right end!
        let m_before_end = get_mixer(&app);
        let first_ref = m_before_end.racks[0].rack;
        let last_non_master_ref = m_before_end.racks[m_before_end.racks.len() - 2].rack;
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerRack(
            last_non_master_ref,
        ))
        .unwrap();
        let m_end = get_mixer(&app);
        let bank_len = m_end.racks.len() - 1;
        assert_eq!(m_end.selected_index, bank_len - 1);
        assert_eq!(m_end.bank_scroll, bank_len - 5);

        // Select first strip -> bank_scroll returns cleanly to 0.
        app.pointer_mixer(crate::pointer::MixerOp::SelectMixerRack(first_ref))
            .unwrap();
        let m_start = get_mixer(&app);
        assert_eq!(m_start.selected_index, 0);
        assert_eq!(m_start.bank_scroll, 0);
    }
}
