//! Conversion from a parsed [`RbsSong`] into a whole Cadence [`Project`] built strictly
//! through `cadence-model` and `cadence-sound` public constructors and edits.

use crate::automation::{
    apply_song_automations, series_val, series_varies, union_step_keys, AutomationRouting,
    FxTimelines,
};
use crate::calibration::{
    build_comp_effect, build_delay_effect, build_drive_effect, build_pcf_effect,
    build_tb303_instrument, build_tr808_instrument, build_tr909_instrument, channel_gain,
    clamp_spec, echo_send, master_gain, mixer_name, mixer_pan, SelectorMode808, Tb303PanelState,
    ECHO_RETURN_GAIN, TR808_SELECTORS,
};
use crate::patterns::{
    tb303_pattern_non_empty, tb303_pattern_to_written, tb303_step_to_note,
    tr808_pattern_has_accent, tr808_pattern_non_empty, tr808_pattern_to_written,
    tr909_pattern_has_accent, tr909_pattern_has_flam, tr909_pattern_non_empty,
    tr909_pattern_to_written, NodeCatalog, Tb303NextStep,
};
use crate::sections::apply_musical_sections;
use crate::song::{
    Channel, CompEvent, CompTarget, DelayEvent, DistEvent, Knob, MixerEvent, PatternSlot, PcfEvent,
    PcfTarget, RbsSong, Selector808, SelectorChoice, Tb303Event, Tb303Knob, Tr808Event, Tr808Knob,
    Tr909Event, Tr909Knob, PATTERN_COUNT, STEPS_PER_BAR,
};
use crate::Fault;
use cadence_id::{EffectId, InstanceId, ItemId, LaneId, ModulationId, NodeId, RackId, SectionId};
use cadence_model::arrangement::context::ConductorParam;
use cadence_model::arrangement::item::{Item, Phase, Play, What};
use cadence_model::arrangement::lane::{self, Lane, LaneName, Launch, MAX_LANE_LAUNCHES};
use cadence_model::arrangement::{self, Limit, SheetRef};
use cadence_model::material::node::NodeName;
use cadence_model::material::nodes::MAX_NODES;
use cadence_model::modulation::MAX_MODULATIONS;
use cadence_model::project::{Draft, Edit, Project};
use cadence_model::song::{self, SongName};
use cadence_music::key::Key;
use cadence_music::note::{Offset, Written};
use cadence_music::scale::Scale;
use cadence_music::tempo::BarCount;
use cadence_music::time::{EndRule, TimeSignature};
use cadence_notation::name;
use cadence_notation::note::MidiNote;
use cadence_sound::instrument::drum_keys;
use cadence_sound::mixer::{self, MixerParam, Rack, StripParam, StripRef};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Quantizes a varying discrete drum parameter (Global Accent or 909 Flam Interval)
/// for Song-Mode segment variant keying:
/// - Preserves exact `Knob` values whenever `<= 8` distinct values appear across the song.
/// - Snaps denser continuous sweeps into `<= 9` buckets so node budgets remain bounded.
struct DiscreteVariantQuantizer {
    exact: bool,
    preserve_zero: bool,
}

impl DiscreteVariantQuantizer {
    fn from_series(series: &BTreeMap<u32, Knob>, preserve_zero: bool) -> Self {
        let distinct: HashSet<u8> = series.values().map(|k| k.get()).collect();
        Self {
            exact: distinct.len() <= 8,
            preserve_zero,
        }
    }

    fn quantize(&self, raw: Knob) -> Knob {
        let v = raw.get();
        if self.exact || (self.preserve_zero && v == 0) {
            return raw;
        }
        if self.preserve_zero {
            Knob::clamped((((v - 1) / 16 + 1) * 16).min(127))
        } else {
            Knob::clamped(((v / 16) * 16 + 8).min(127))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SegmentState {
    slot: PatternSlot,
    sel_mask: u8,
    accent: Knob,
    flam: Knob,
}

#[derive(Clone, Copy, Debug)]
struct ResolvedSegment {
    start_step: u32,
    end_step: u32,
    state: Option<SegmentState>,
    phase: Phase,
    offset: i32,
}

struct DevicePatternBuild {
    length_steps: u32,
    written: Written,
    shuffle: bool,
}

#[inline]
fn pattern_time_at(phase: Phase, start_step: u32, offset: i32, song_step: u32) -> i64 {
    i64::from(match phase {
        Phase::Song | Phase::Section => song_step,
        Phase::Restart => song_step.saturating_sub(start_step),
    }) + i64::from(offset)
}

fn device_pattern_len(song: &RbsSong, ch: Channel, slot: PatternSlot) -> usize {
    match ch {
        Channel::SynthA => song.tb303[0].pattern(slot).length.len(),
        Channel::SynthB => song.tb303[1].pattern(slot).length.len(),
        Channel::Drum808 => song.tr808.pattern(slot).length.len(),
        Channel::Drum909 => song
            .tr909
            .as_ref()
            .map_or(STEPS_PER_BAR, |d| d.pattern(slot).length.len()),
    }
}

fn build_device_pattern(
    song: &RbsSong,
    ch: Channel,
    state: SegmentState,
    song_bpm: f64,
) -> DevicePatternBuild {
    match ch {
        Channel::SynthA => {
            let pat = song.tb303[0].pattern(state.slot);
            let (length_steps, written) = tb303_pattern_to_written(pat);
            DevicePatternBuild {
                length_steps,
                written,
                shuffle: pat.shuffle,
            }
        }
        Channel::SynthB => {
            let pat = song.tb303[1].pattern(state.slot);
            let (length_steps, written) = tb303_pattern_to_written(pat);
            DevicePatternBuild {
                length_steps,
                written,
                shuffle: pat.shuffle,
            }
        }
        Channel::Drum808 => {
            let pat = song.tr808.pattern(state.slot);
            let (length_steps, written) =
                tr808_pattern_to_written(pat, state.sel_mask, state.accent);
            DevicePatternBuild {
                length_steps,
                written,
                shuffle: pat.shuffle,
            }
        }
        Channel::Drum909 => {
            let Some(dev) = song.tr909.as_ref() else {
                return DevicePatternBuild {
                    length_steps: STEPS_PER_BAR as u32,
                    written: Written::new(),
                    shuffle: false,
                };
            };
            let pat = dev.pattern(state.slot);
            let (length_steps, written) =
                tr909_pattern_to_written(pat, state.accent, state.flam, song_bpm);
            DevicePatternBuild {
                length_steps,
                written,
                shuffle: pat.shuffle,
            }
        }
    }
}

/// Convert a parsed [`RbsSong`] into a whole Cadence [`Project`].
pub(crate) fn into_project(song: &RbsSong) -> Result<Project, Fault> {
    let mut next_rack = Some(RackId::FIRST);
    let mut alloc_rack = || -> Option<RackId> {
        let cur = next_rack?;
        next_rack = cur.next();
        Some(cur)
    };
    let mut next_effect = Some(EffectId::FIRST);
    let mut alloc_effect = || -> Option<EffectId> {
        let cur = next_effect?;
        next_effect = cur.next();
        Some(cur)
    };
    let mut next_node = Some(NodeId::FIRST);
    let mut alloc_node = || -> Option<NodeId> {
        let cur = next_node?;
        next_node = cur.next();
        Some(cur)
    };
    let mut next_lane = Some(LaneId::FIRST);
    let mut alloc_lane = || -> Option<LaneId> {
        let cur = next_lane?;
        next_lane = cur.next();
        Some(cur)
    };
    let mut next_item = Some(ItemId::FIRST);
    let mut alloc_item = || -> Option<ItemId> {
        let cur = next_item?;
        next_item = cur.next();
        Some(cur)
    };
    let mut next_section = Some(SectionId::FIRST);
    let mut alloc_section = || -> Option<SectionId> {
        let cur = next_section?;
        next_section = cur.next();
        Some(cur)
    };
    let mut next_instance = Some(InstanceId::FIRST);
    let mut alloc_instance = || -> Option<InstanceId> {
        let cur = next_instance?;
        next_instance = cur.next();
        Some(cur)
    };
    let mut next_mod = Some(ModulationId::FIRST);
    let mut alloc_mod = || -> Option<ModulationId> {
        let cur = next_mod?;
        next_mod = cur.next();
        Some(cur)
    };

    // 1. Song settings (title, C2 Chromatic key, clamped BPM, 4/4, bar count, end rule).
    let bars = song.song_bars();
    let total_steps = (bars * STEPS_PER_BAR) as u32;
    let raw_bpm = (f64::from(song.bpm_millis) / 1000.0) as f32;
    let song_bpm_f32 = clamp_spec(ConductorParam::Tempo.spec(), raw_bpm);
    let song_bpm = f64::from(song_bpm_f32);

    let title = SongName::salvaged(&song.title).unwrap_or(name!("ReBirth Song"));
    let mut draft = Project::titled(title).draft();
    draft.apply(Edit::Song(song::Edit::Key(Key::new(
        MidiNote::nearest(i32::from(drum_keys::BD)),
        Scale::CHROMATIC,
    ))))?;
    draft.apply(Edit::Song(song::Edit::TimeSignature(TimeSignature::COMMON)))?;
    draft.apply(Edit::Song(song::Edit::Tempo(song_bpm_f32)))?;
    let bar_count = BarCount::new(bars).unwrap_or_default();
    draft.apply(Edit::Song(song::Edit::Bars(bar_count)))?;
    draft.apply(Edit::Song(song::Edit::End(if song.loop_on {
        EndRule::Loop
    } else {
        EndRule::Stop
    })))?;

    // 2. Gather effective tick-0 states and shared FX / mixer timelines.
    let fx = build_fx_timelines(song, total_steps);

    // Resolve TR-808 voice selector modes across the song.
    let sel_series_808: [BTreeMap<u32, SelectorChoice>; 5] = std::array::from_fn(|i| {
        let [first_sel, ..] = Selector808::ALL;
        let sel = Selector808::ALL.get(i).copied().unwrap_or(first_sel);
        let fallback = song.tr808.selector(sel);
        let init = song.initial_of(&song.tracks.tr808, fallback, |e| match *e {
            Tr808Event::Selector(s, choice) if s == sel => Some(choice),
            _ => None,
        });
        song.series_of(&song.tracks.tr808, init, total_steps, |e| match *e {
            Tr808Event::Selector(s, choice) if s == sel => Some(choice),
            _ => None,
        })
    });
    let sel_modes_808: [SelectorMode808; 5] = std::array::from_fn(|i| {
        let Some(series) = sel_series_808.get(i) else {
            return SelectorMode808::PrimaryOnly;
        };
        let has_primary = series.values().any(|&v| v == SelectorChoice::Primary);
        let has_alt = series.values().any(|&v| v == SelectorChoice::Alt);
        match (has_primary, has_alt) {
            (false, true) => SelectorMode808::AltOnly,
            (true, true) => SelectorMode808::Dynamic,
            _ => SelectorMode808::PrimaryOnly,
        }
    });

    // Gather TR-808 & TR-909 Global Accent and TR-909 Flam Interval timelines.
    let init_808_accent = song.initial_of(&song.tracks.tr808, song.tr808.accent, |e| match *e {
        Tr808Event::Accent(v) => Some(v),
        _ => None,
    });
    let accent_series_808 =
        song.series_of(
            &song.tracks.tr808,
            init_808_accent,
            total_steps,
            |e| match *e {
                Tr808Event::Accent(v) => Some(v),
                _ => None,
            },
        );
    let accent_quant_808 = DiscreteVariantQuantizer::from_series(&accent_series_808, true);
    let accent_moves_808 = series_varies(&accent_series_808);

    let init_909_accent = song.tr909.as_ref().map_or(Knob::ZERO, |dev| {
        song.initial_of(&song.tracks.tr909, dev.accent, |e| match *e {
            Tr909Event::Accent(v) => Some(v),
            _ => None,
        })
    });
    let accent_series_909 =
        song.series_of(
            &song.tracks.tr909,
            init_909_accent,
            total_steps,
            |e| match *e {
                Tr909Event::Accent(v) => Some(v),
                _ => None,
            },
        );
    let accent_quant_909 = DiscreteVariantQuantizer::from_series(&accent_series_909, true);
    let accent_moves_909 = series_varies(&accent_series_909);

    let init_909_flam = song.tr909.as_ref().map_or(Knob::CENTER, |dev| {
        song.initial_of(&song.tracks.tr909, dev.flam, |e| match *e {
            Tr909Event::Flam(v) => Some(v),
            _ => None,
        })
    });
    let flam_series_909 =
        song.series_of(
            &song.tracks.tr909,
            init_909_flam,
            total_steps,
            |e| match *e {
                Tr909Event::Flam(v) => Some(v),
                _ => None,
            },
        );
    let flam_quant_909 = DiscreteVariantQuantizer::from_series(&flam_series_909, false);
    let flam_moves_909 = series_varies(&flam_series_909);

    // 3. Build Mixer Racks: Voice Racks -> Synths / Drums Groups + Echo Return -> Master.
    let channels = song.channels();
    let mut rack_ids: Vec<RackId> = Vec::with_capacity(channels.len());
    for &ch in channels {
        let Some(rid) = alloc_rack() else {
            break;
        };
        let inst = match ch {
            Channel::SynthA => build_tb303_instrument(&fx.init_303[0], song.vintage),
            Channel::SynthB => build_tb303_instrument(&fx.init_303[1], song.vintage),
            Channel::Drum808 => build_tr808_instrument(&fx.init_808_knobs, sel_modes_808),
            Channel::Drum909 => build_tr909_instrument(&fx.init_909_knobs),
        };
        let rack = Rack::playing(rid, mixer_name(ch.rack_name()), inst);
        draft.apply(Edit::Mixer(mixer::Edit::AddRack(rack)))?;
        rack_ids.push(rid);
    }

    let Some(synths_bus_id) = alloc_rack() else {
        return Ok(draft.finish()?);
    };
    let Some(drums_bus_id) = alloc_rack() else {
        return Ok(draft.finish()?);
    };
    let Some(echo_id) = alloc_rack() else {
        return Ok(draft.finish()?);
    };
    let Some(delay_dev_id) = alloc_effect() else {
        return Ok(draft.finish()?);
    };

    draft.apply(Edit::Mixer(mixer::Edit::AddRack(Rack::empty(
        synths_bus_id,
        mixer_name("Synths"),
    ))))?;
    draft.apply(Edit::Mixer(mixer::Edit::AddRack(Rack::empty(
        drums_bus_id,
        mixer_name("Drums"),
    ))))?;
    draft.apply(Edit::Mixer(mixer::Edit::AddRack(Rack::empty(
        echo_id,
        mixer_name("Echo"),
    ))))?;
    draft.apply(Edit::Mixer(mixer::Edit::Set {
        param: MixerParam::Strip {
            strip: StripRef::Rack(echo_id),
            param: StripParam::Gain,
        },
        value: if fx.init_delay_en {
            ECHO_RETURN_GAIN
        } else {
            0.0
        },
    }))?;
    draft.apply(Edit::Mixer(mixer::Edit::Set {
        param: MixerParam::Strip {
            strip: StripRef::Rack(echo_id),
            param: StripParam::Pan,
        },
        value: mixer_pan(fx.init_delay_pan),
    }))?;
    let delay_dev = build_delay_effect(
        delay_dev_id,
        fx.init_delay_steps,
        fx.init_delay_grid,
        fx.init_delay_fb,
    );
    draft.apply(Edit::Mixer(mixer::Edit::AddEffect {
        strip: StripRef::Rack(echo_id),
        effect: delay_dev,
        slot: None,
    }))?;

    // Route voice racks, set strip gain/pan/sends, and attach dynamic insert effects.
    let mut drive_dev_ids: [Option<EffectId>; 4] = [None; 4];
    let mut pcf_dev_ids: [Option<EffectId>; 4] = [None; 4];
    let mut comp_dev_ids: [Option<EffectId>; 4] = [None; 4];

    for &ch in channels {
        let c = ch.index();
        let Some(&rid) = rack_ids.get(c) else {
            continue;
        };
        let target_bus = if ch.is_synth() {
            synths_bus_id
        } else {
            drums_bus_id
        };
        draft.apply(Edit::Mixer(mixer::Edit::Output {
            rack: rid,
            to: StripRef::Rack(target_bus),
        }))?;

        let init_en = fx.ch_init_en.get(c).copied().unwrap_or(true);
        let init_lvl = fx.ch_init_lvl.get(c).copied().unwrap_or(Knob::CENTER);
        let init_pan = fx.ch_init_pan.get(c).copied().unwrap_or(Knob::CENTER);
        draft.apply(Edit::Mixer(mixer::Edit::Set {
            param: MixerParam::Strip {
                strip: StripRef::Rack(rid),
                param: StripParam::Gain,
            },
            value: channel_gain(ch, init_lvl, init_en),
        }))?;
        draft.apply(Edit::Mixer(mixer::Edit::Set {
            param: MixerParam::Strip {
                strip: StripRef::Rack(rid),
                param: StripParam::Pan,
            },
            value: mixer_pan(init_pan),
        }))?;

        let init_send_knob = fx
            .ch_send_series
            .get(c)
            .and_then(|s| s.get(&0).copied())
            .unwrap_or(Knob::ZERO);
        let send_amt = echo_send(init_send_knob);
        let send_varies = fx
            .ch_send_series
            .get(c)
            .is_some_and(|s| song.song_mode && series_varies(s));
        if send_amt > 0.0 || send_varies {
            draft.apply(Edit::Mixer(mixer::Edit::Set {
                param: MixerParam::Send {
                    rack: rid,
                    target: echo_id,
                },
                value: send_amt,
            }))?;
        }

        if let Some(first_s) = fx.first_active_dist(ch) {
            if let Some(did) = alloc_effect() {
                let amt0 = series_val(&fx.dist_amt, first_s, fx.init_dist_amt);
                let shp0 = series_val(&fx.dist_shape, first_s, fx.init_dist_shape);
                let ch_dist0 = fx.ch_init_dist.get(c).copied().unwrap_or(false);
                let active_at_0 = ch_dist0 && fx.init_dist_en;
                let drv = build_drive_effect(did, amt0, shp0, active_at_0);
                draft.apply(Edit::Mixer(mixer::Edit::AddEffect {
                    strip: StripRef::Rack(rid),
                    effect: drv,
                    slot: None,
                }))?;
                if let Some(slot) = drive_dev_ids.get_mut(c) {
                    *slot = Some(did);
                }
            }
        }

        if let Some(first_s) = fx.first_active_pcf(ch) {
            if let Some(pid) = alloc_effect() {
                let active_at_0 = fx.init_pcf_en && fx.init_pcf_target == PcfTarget::Channel(ch);
                let flt = build_pcf_effect(
                    pid,
                    series_val(&fx.pcf_cutoff, first_s, fx.init_pcf_cutoff),
                    series_val(&fx.pcf_res, first_s, fx.init_pcf_res),
                    series_val(&fx.pcf_env_amt, first_s, fx.init_pcf_env_amt),
                    series_val(&fx.pcf_env_pat, first_s, fx.init_pcf_env_pat),
                    series_val(&fx.pcf_env_decay, first_s, fx.init_pcf_env_decay),
                    series_val(&fx.pcf_mode, first_s, fx.init_pcf_mode),
                    active_at_0,
                );
                draft.apply(Edit::Mixer(mixer::Edit::AddEffect {
                    strip: StripRef::Rack(rid),
                    effect: flt,
                    slot: None,
                }))?;
                if let Some(slot) = pcf_dev_ids.get_mut(c) {
                    *slot = Some(pid);
                }
            }
        }

        if let Some(first_s) = fx.first_active_comp(CompTarget::Channel(ch)) {
            if let Some(cid) = alloc_effect() {
                let active_at_0 = fx.init_comp_en && fx.init_comp_target == CompTarget::Channel(ch);
                let cmp = build_comp_effect(
                    cid,
                    series_val(&fx.comp_amt, first_s, fx.init_comp_amt),
                    series_val(&fx.comp_thresh, first_s, fx.init_comp_thresh),
                    active_at_0,
                    1.2,
                    90.0,
                );
                draft.apply(Edit::Mixer(mixer::Edit::AddEffect {
                    strip: StripRef::Rack(rid),
                    effect: cmp,
                    slot: None,
                }))?;
                if let Some(slot) = comp_dev_ids.get_mut(c) {
                    *slot = Some(cid);
                }
            }
        }
    }

    // Master static gain & optional Master Compressor.
    draft.apply(Edit::Mixer(mixer::Edit::Set {
        param: MixerParam::Strip {
            strip: StripRef::Master,
            param: StripParam::Gain,
        },
        value: master_gain(fx.init_master_lvl),
    }))?;
    let mut master_comp_id: Option<EffectId> = None;
    if let Some(first_s) = fx.first_active_comp(CompTarget::Master) {
        if let Some(cid) = alloc_effect() {
            let active_at_0 = fx.init_comp_en && fx.init_comp_target == CompTarget::Master;
            let cmp = build_comp_effect(
                cid,
                series_val(&fx.comp_amt, first_s, fx.init_comp_amt),
                series_val(&fx.comp_thresh, first_s, fx.init_comp_thresh),
                active_at_0,
                8.0,
                95.0,
            );
            draft.apply(Edit::Mixer(mixer::Edit::AddEffect {
                strip: StripRef::Master,
                effect: cmp,
                slot: None,
            }))?;
            master_comp_id = Some(cid);
        }
    }

    // 4. Build Lanes, Nodes, Launch Slots, and Event-Driven Placements.
    let mut used_names: HashSet<NodeName> = HashSet::new();
    let mut lane_ids: Vec<LaneId> = Vec::with_capacity(channels.len());
    let mut total_items = 0usize;
    let max_items = Limit::Items.most();
    let swing_amount = song.shuffle.unit() * 0.36;
    let mut catalog = NodeCatalog::new(swing_amount, MAX_NODES - MAX_MODULATIONS);

    let mut all_bar_states: [Vec<Option<(PatternSlot, u8)>>; 4] =
        std::array::from_fn(|_| Vec::new());
    let mut placed_slots: [HashSet<PatternSlot>; 4] = std::array::from_fn(|_| HashSet::new());

    let default_state_for_slot = |ch: Channel, slot: PatternSlot| -> SegmentState {
        match ch {
            Channel::SynthA | Channel::SynthB => SegmentState {
                slot,
                sel_mask: 0,
                accent: Knob::ZERO,
                flam: Knob::ZERO,
            },
            Channel::Drum808 => {
                let pat = song.tr808.pattern(slot);
                let len = pat.length.len();
                let mut mask = 0u8;
                for spec in TR808_SELECTORS {
                    let i = spec.selector.index();
                    let is_dyn = sel_modes_808.get(i).copied() == Some(SelectorMode808::Dynamic);
                    let voice_col = spec.selector.pattern_voice();
                    let voice_used = pat.steps.get(..len).is_some_and(|steps| {
                        steps
                            .iter()
                            .any(|s| s.voices.get(voice_col).is_some_and(|v| v.is_hit()))
                    });
                    let init_alt = sel_series_808
                        .get(i)
                        .and_then(|s| s.get(&0).copied())
                        .is_some_and(|c| c == SelectorChoice::Alt);
                    if is_dyn && voice_used && init_alt {
                        mask |= 1 << i;
                    }
                }
                let accent = if tr808_pattern_has_accent(pat) {
                    accent_quant_808.quantize(init_808_accent)
                } else {
                    Knob::ZERO
                };
                SegmentState {
                    slot,
                    sel_mask: mask,
                    accent,
                    flam: Knob::ZERO,
                }
            }
            Channel::Drum909 => {
                let Some(dev) = song.tr909.as_ref() else {
                    return SegmentState {
                        slot,
                        sel_mask: 0,
                        accent: Knob::ZERO,
                        flam: Knob::ZERO,
                    };
                };
                let pat = dev.pattern(slot);
                let flam = if tr909_pattern_has_flam(pat) {
                    flam_quant_909.quantize(init_909_flam)
                } else {
                    Knob::ZERO
                };
                let accent = if tr909_pattern_has_accent(pat) {
                    accent_quant_909.quantize(init_909_accent)
                } else {
                    Knob::ZERO
                };
                SegmentState {
                    slot,
                    sel_mask: 0,
                    accent,
                    flam,
                }
            }
        }
    };

    // Pass 1: Song-Mode / Pattern-Mode placed segments.
    for &ch in channels {
        let c = ch.index();
        let Some(&rid) = rack_ids.get(c) else {
            continue;
        };
        let Some(lid) = alloc_lane() else {
            break;
        };
        let lane = Lane::new(lid, LaneName::fixed(ch.rack_name()), rid);
        draft.apply(Edit::Arrangement(arrangement::Edit::AddLane(lane)))?;
        lane_ids.push(lid);

        let (init_en, init_pat, en_series, pat_series) =
            device_enable_and_pattern(song, ch, total_steps);

        let mut boundaries: Vec<u32> = Vec::with_capacity(16);
        boundaries.push(0);
        boundaries.push(total_steps);
        boundaries.extend(en_series.keys().copied().filter(|&s| s < total_steps));
        boundaries.extend(pat_series.keys().copied().filter(|&s| s < total_steps));
        match ch {
            Channel::Drum808 => {
                for i in 0..5 {
                    if sel_modes_808.get(i).copied() == Some(SelectorMode808::Dynamic) {
                        if let Some(series) = sel_series_808.get(i) {
                            boundaries.extend(series.keys().copied().filter(|&s| s < total_steps));
                        }
                    }
                }
                if accent_moves_808 {
                    boundaries.extend(
                        accent_series_808
                            .keys()
                            .copied()
                            .filter(|&s| s < total_steps),
                    );
                }
            }
            Channel::Drum909 => {
                if flam_moves_909 {
                    boundaries.extend(flam_series_909.keys().copied().filter(|&s| s < total_steps));
                }
                if accent_moves_909 {
                    boundaries.extend(
                        accent_series_909
                            .keys()
                            .copied()
                            .filter(|&s| s < total_steps),
                    );
                }
            }
            Channel::SynthA | Channel::SynthB => {}
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let mut coalesced: Vec<(u32, u32, Option<SegmentState>)> = Vec::new();
        for win in boundaries.windows(2) {
            let [start_step, end_step] = *win else {
                continue;
            };
            if start_step >= end_step {
                continue;
            }
            let en = series_val(&en_series, start_step, init_en);
            let state = if !en {
                None
            } else {
                let slot = series_val(&pat_series, start_step, init_pat);
                let seg = match ch {
                    Channel::SynthA | Channel::SynthB => SegmentState {
                        slot,
                        sel_mask: 0,
                        accent: Knob::ZERO,
                        flam: Knob::ZERO,
                    },
                    Channel::Drum808 => {
                        let pat = song.tr808.pattern(slot);
                        let len = pat.length.len();
                        let mut mask = 0u8;
                        for spec in TR808_SELECTORS {
                            let i = spec.selector.index();
                            let is_dyn =
                                sel_modes_808.get(i).copied() == Some(SelectorMode808::Dynamic);
                            let voice_col = spec.selector.pattern_voice();
                            let voice_used = pat.steps.get(..len).is_some_and(|steps| {
                                steps
                                    .iter()
                                    .any(|s| s.voices.get(voice_col).is_some_and(|v| v.is_hit()))
                            });
                            let cur_alt = sel_series_808.get(i).is_some_and(|series| {
                                let fallback = song.tr808.selector(spec.selector);
                                series_val(series, start_step, fallback) == SelectorChoice::Alt
                            });
                            if is_dyn && voice_used && cur_alt {
                                mask |= 1 << i;
                            }
                        }
                        let accent = if tr808_pattern_has_accent(pat) {
                            let raw = series_val(&accent_series_808, start_step, init_808_accent);
                            accent_quant_808.quantize(raw)
                        } else {
                            Knob::ZERO
                        };
                        SegmentState {
                            slot,
                            sel_mask: mask,
                            accent,
                            flam: Knob::ZERO,
                        }
                    }
                    Channel::Drum909 => {
                        let pat = song.tr909.as_ref().map(|d| d.pattern(slot));
                        let flam = if pat.is_some_and(tr909_pattern_has_flam) {
                            let raw = series_val(&flam_series_909, start_step, init_909_flam);
                            flam_quant_909.quantize(raw)
                        } else {
                            Knob::ZERO
                        };
                        let accent = if pat.is_some_and(tr909_pattern_has_accent) {
                            let raw = series_val(&accent_series_909, start_step, init_909_accent);
                            accent_quant_909.quantize(raw)
                        } else {
                            Knob::ZERO
                        };
                        SegmentState {
                            slot,
                            sel_mask: 0,
                            accent,
                            flam,
                        }
                    }
                };
                Some(seg)
            };
            if let Some(last) = coalesced.last_mut() {
                if last.2 == state {
                    last.1 = end_step;
                    continue;
                }
            }
            coalesced.push((start_step, end_step, state));
        }

        // Resolve exact phase & offset per segment.
        let mut resolved: Vec<ResolvedSegment> = Vec::with_capacity(coalesced.len());
        let mut last_odd_slot: Option<PatternSlot> = None;
        let mut odd_anchor: u32 = 0;
        for (start_step, end_step, state) in coalesced {
            let (phase, offset) = match state {
                None => (Phase::Song, 0),
                Some(st) => {
                    let pat_len = device_pattern_len(song, ch, st.slot);
                    if pat_len == STEPS_PER_BAR {
                        last_odd_slot = None;
                        (Phase::Song, 0)
                    } else {
                        let full_period = (if pat_len.is_multiple_of(2) {
                            pat_len
                        } else {
                            pat_len * 2
                        }) as u32;
                        if last_odd_slot != Some(st.slot) {
                            odd_anchor = start_step - (start_step % STEPS_PER_BAR as u32);
                            last_odd_slot = Some(st.slot);
                        }
                        let elapsed = start_step.saturating_sub(odd_anchor);
                        (Phase::Restart, (elapsed % full_period) as i32)
                    }
                }
            };
            resolved.push(ResolvedSegment {
                start_step,
                end_step,
                state,
                phase,
                offset,
            });
        }

        let mut state_node_map: HashMap<SegmentState, NodeId> = HashMap::new();
        let mut slot_variant_counts: HashMap<PatternSlot, usize> = HashMap::new();

        for (seg_idx, &seg) in resolved.iter().enumerate() {
            let Some(state) = seg.state else {
                continue;
            };
            if total_items >= max_items {
                break;
            }
            let node_id = if let Some(&existing) = state_node_map.get(&state) {
                existing
            } else {
                let slot_lbl = state.slot.label();
                let seen = slot_variant_counts.entry(state.slot).or_insert(0);
                let pat_name = if *seen == 0 {
                    format!("{} {slot_lbl}", ch.prefix())
                } else {
                    format!("{} {slot_lbl} v{}", ch.prefix(), *seen + 1)
                };
                let built = build_device_pattern(song, ch, state, song_bpm);
                let Some(nid) = catalog.materialize(
                    ch.is_synth(),
                    &pat_name,
                    built.length_steps,
                    built.written,
                    built.shuffle,
                    &mut draft,
                    &mut used_names,
                    &mut alloc_node,
                ) else {
                    continue;
                };
                add_lane_launch(&mut draft, lid, nid);
                *seen += 1;
                state_node_map.insert(state, nid);
                if let Some(set) = placed_slots.get_mut(c) {
                    set.insert(state.slot);
                }
                nid
            };

            let seg_len = seg.end_step.saturating_sub(seg.start_step);
            if seg_len == 0 {
                continue;
            }

            let mut play = Play::of(node_id);
            play.phase = seg.phase;
            play.offset = seg.offset;

            // Cross-bar / cross-segment TB-303 slide lookahead via `Play.exceptions`.
            if ch.is_synth() {
                let synth_idx = ch.index();
                if let Some(dev) = song.tb303.get(synth_idx) {
                    let pat = dev.pattern(state.slot);
                    let pat_len = pat.length.len();
                    let last_song_step = seg.end_step - 1;
                    let last_pat_time =
                        pattern_time_at(seg.phase, seg.start_step, seg.offset, last_song_step);
                    let pat_step_idx = last_pat_time.rem_euclid(pat_len as i64) as usize;
                    if let Some(&last_303) = pat.steps.get(pat_step_idx) {
                        if !last_303.rest && last_303.slide {
                            let assumed_next = if pat
                                .steps
                                .get((pat_step_idx + 1) % pat_len)
                                .is_none_or(|s| s.rest)
                            {
                                Tb303NextStep::Rest
                            } else {
                                Tb303NextStep::Note
                            };
                            let actual_next = if seg.end_step < total_steps {
                                resolved
                                    .get(seg_idx + 1)
                                    .and_then(|ns| ns.state.map(|st| (ns, st)))
                                    .map_or(Tb303NextStep::Stop, |(next_seg, ns)| {
                                        let npat = dev.pattern(ns.slot);
                                        let nlen = npat.length.len();
                                        let ntime = pattern_time_at(
                                            next_seg.phase,
                                            next_seg.start_step,
                                            next_seg.offset,
                                            seg.end_step,
                                        );
                                        let idx = ntime.rem_euclid(nlen as i64) as usize;
                                        if npat.steps.get(idx).is_none_or(|s| s.rest) {
                                            Tb303NextStep::Rest
                                        } else {
                                            Tb303NextStep::Note
                                        }
                                    })
                            } else if !song.song_mode || song.loop_on {
                                resolved
                                    .first()
                                    .and_then(|s0| s0.state.map(|st| (s0, st)))
                                    .map_or(Tb303NextStep::Stop, |(s0, st0)| {
                                        let pat0 = dev.pattern(st0.slot);
                                        let len0 = pat0.length.len();
                                        let t0 = pattern_time_at(s0.phase, 0, s0.offset, 0);
                                        let idx = t0.rem_euclid(len0 as i64) as usize;
                                        if pat0.steps.get(idx).is_none_or(|s| s.rest) {
                                            Tb303NextStep::Rest
                                        } else {
                                            Tb303NextStep::Note
                                        }
                                    })
                            } else {
                                Tb303NextStep::Stop
                            };

                            if actual_next != assumed_next {
                                let is_swung = pat.shuffle
                                    && catalog.swing_amount() > 0.01
                                    && last_pat_time.rem_euclid(2) == 1;
                                if let Some(mut adjusted) =
                                    tb303_step_to_note(last_303, actual_next)
                                {
                                    if is_swung {
                                        adjusted.offset = Offset::clamped(catalog.swing_amount());
                                    }
                                    play.exceptions.write(seg_len - 1, Some(&[adjusted]));
                                }
                            }
                        }
                    }
                }
            }

            let Some(item_id) = alloc_item() else {
                break;
            };
            if let Ok(item) = Item::new(
                item_id,
                lid,
                seg.start_step as i32,
                seg_len,
                What::Play(play),
            ) {
                if draft
                    .apply(Edit::Arrangement(arrangement::Edit::AddItem {
                        at: SheetRef::Song,
                        item,
                    }))
                    .is_ok()
                {
                    total_items += 1;
                }
            }
        }

        // Summarize dominant active state per bar for section detection.
        let mut bar_state: Vec<Option<(PatternSlot, u8)>> = Vec::with_capacity(bars);
        for bar in 0..bars {
            let b_start = (bar * STEPS_PER_BAR) as u32;
            let b_end = b_start + STEPS_PER_BAR as u32;
            let mut best: Option<(u32, (PatternSlot, u8))> = None;
            for seg in &resolved {
                if seg.end_step <= b_start {
                    continue;
                }
                if seg.start_step >= b_end {
                    break;
                }
                if let Some(st) = seg.state {
                    let overlap = seg.end_step.min(b_end) - seg.start_step.max(b_start);
                    if best.is_none_or(|(best_ov, _)| overlap > best_ov) {
                        best = Some((overlap, (st.slot, st.sel_mask)));
                    }
                }
            }
            bar_state.push(best.map(|(_, key)| key));
        }
        if let Some(slot) = all_bar_states.get_mut(c) {
            *slot = bar_state;
        }
    }

    // Pass 2: Populate remaining authored non-empty bank slots (`A1..D8`) into lane launches.
    for &ch in channels {
        let c = ch.index();
        let Some(&lid) = lane_ids.get(c) else {
            continue;
        };
        for idx in 0..PATTERN_COUNT {
            let launch_count = draft
                .parts()
                .arrangement
                .lane(lid)
                .map_or(MAX_LANE_LAUNCHES, |l| l.launch.len());
            if launch_count >= MAX_LANE_LAUNCHES {
                break;
            }
            let Some(slot) = PatternSlot::try_new(idx as u8) else {
                break;
            };
            if placed_slots.get(c).is_some_and(|set| set.contains(&slot)) {
                continue;
            }
            let state = default_state_for_slot(ch, slot);
            let pat_name = format!("{} {}", ch.prefix(), slot.label());
            let built = build_device_pattern(song, ch, state, song_bpm);
            if let Some(nid) = catalog.materialize(
                ch.is_synth(),
                &pat_name,
                built.length_steps,
                built.written,
                built.shuffle,
                &mut draft,
                &mut used_names,
                &mut alloc_node,
            ) {
                add_lane_launch(&mut draft, lid, nid);
            }
        }
    }

    // 5. Emit Song-Mode automations in priority order.
    let routing = AutomationRouting {
        channels,
        rack_ids: &rack_ids,
        echo_id,
        delay_dev_id,
        drive_dev_ids,
        pcf_dev_ids,
        comp_dev_ids,
        master_comp_id,
    };
    apply_song_automations(
        song,
        &fx,
        &routing,
        &mut draft,
        &mut used_names,
        &mut alloc_node,
        &mut alloc_mod,
    );

    // 6. Detect musical form sections and lift section-varying placements.
    let pat_non_empty: [Vec<bool>; 4] = [
        song.tb303[0]
            .patterns
            .iter()
            .map(tb303_pattern_non_empty)
            .collect(),
        song.tb303[1]
            .patterns
            .iter()
            .map(tb303_pattern_non_empty)
            .collect(),
        song.tr808
            .patterns
            .iter()
            .map(tr808_pattern_non_empty)
            .collect(),
        song.tr909
            .as_ref()
            .map(|dev| dev.patterns.iter().map(tr909_pattern_non_empty).collect())
            .unwrap_or_default(),
    ];
    apply_musical_sections(
        song,
        bars,
        &rack_ids,
        &lane_ids,
        &all_bar_states,
        &pat_non_empty,
        &mut draft,
        &mut alloc_item,
        &mut alloc_section,
        &mut alloc_instance,
    );

    Ok(draft.finish()?)
}

fn add_lane_launch(draft: &mut Draft, lane: LaneId, node: NodeId) {
    let can_add = draft.parts().arrangement.lane(lane).is_some_and(|l| {
        l.launch.len() < MAX_LANE_LAUNCHES && !l.launch.iter().any(|entry| entry.node == node)
    });
    if can_add {
        let _ = draft.apply(Edit::Arrangement(arrangement::Edit::Lane {
            lane,
            edit: lane::Edit::Launch(Launch {
                node,
                phase: Phase::Restart,
                offset: 0,
            }),
        }));
    }
}

fn device_enable_and_pattern(
    song: &RbsSong,
    ch: Channel,
    total_steps: u32,
) -> (
    bool,
    PatternSlot,
    BTreeMap<u32, bool>,
    BTreeMap<u32, PatternSlot>,
) {
    match ch {
        Channel::SynthA => {
            let init_en =
                song.initial_of(&song.tracks.tb303[0], song.tb303[0].enabled, |e| match *e {
                    Tb303Event::Enable(v) => Some(v),
                    _ => None,
                });
            let init_pat =
                song.initial_of(&song.tracks.tb303[0], song.tb303[0].pattern, |e| match *e {
                    Tb303Event::Pattern(v) => Some(v),
                    _ => None,
                });
            let en_series =
                song.series_of(&song.tracks.tb303[0], init_en, total_steps, |e| match *e {
                    Tb303Event::Enable(v) => Some(v),
                    _ => None,
                });
            let pat_series =
                song.series_of(&song.tracks.tb303[0], init_pat, total_steps, |e| match *e {
                    Tb303Event::Pattern(v) => Some(v),
                    _ => None,
                });
            (init_en, init_pat, en_series, pat_series)
        }
        Channel::SynthB => {
            let init_en =
                song.initial_of(&song.tracks.tb303[1], song.tb303[1].enabled, |e| match *e {
                    Tb303Event::Enable(v) => Some(v),
                    _ => None,
                });
            let init_pat =
                song.initial_of(&song.tracks.tb303[1], song.tb303[1].pattern, |e| match *e {
                    Tb303Event::Pattern(v) => Some(v),
                    _ => None,
                });
            let en_series =
                song.series_of(&song.tracks.tb303[1], init_en, total_steps, |e| match *e {
                    Tb303Event::Enable(v) => Some(v),
                    _ => None,
                });
            let pat_series =
                song.series_of(&song.tracks.tb303[1], init_pat, total_steps, |e| match *e {
                    Tb303Event::Pattern(v) => Some(v),
                    _ => None,
                });
            (init_en, init_pat, en_series, pat_series)
        }
        Channel::Drum808 => {
            let init_en = song.initial_of(&song.tracks.tr808, song.tr808.enabled, |e| match *e {
                Tr808Event::Enable(v) => Some(v),
                _ => None,
            });
            let init_pat = song.initial_of(&song.tracks.tr808, song.tr808.pattern, |e| match *e {
                Tr808Event::Pattern(v) => Some(v),
                _ => None,
            });
            let en_series =
                song.series_of(&song.tracks.tr808, init_en, total_steps, |e| match *e {
                    Tr808Event::Enable(v) => Some(v),
                    _ => None,
                });
            let pat_series =
                song.series_of(&song.tracks.tr808, init_pat, total_steps, |e| match *e {
                    Tr808Event::Pattern(v) => Some(v),
                    _ => None,
                });
            (init_en, init_pat, en_series, pat_series)
        }
        Channel::Drum909 => {
            let (fb_en, fb_pat) = song
                .tr909
                .as_ref()
                .map_or((false, PatternSlot::FIRST), |d| (d.enabled, d.pattern));
            let init_en = song.initial_of(&song.tracks.tr909, fb_en, |e| match *e {
                Tr909Event::Enable(v) => Some(v),
                _ => None,
            });
            let init_pat = song.initial_of(&song.tracks.tr909, fb_pat, |e| match *e {
                Tr909Event::Pattern(v) => Some(v),
                _ => None,
            });
            let en_series =
                song.series_of(&song.tracks.tr909, init_en, total_steps, |e| match *e {
                    Tr909Event::Enable(v) => Some(v),
                    _ => None,
                });
            let pat_series =
                song.series_of(&song.tracks.tr909, init_pat, total_steps, |e| match *e {
                    Tr909Event::Pattern(v) => Some(v),
                    _ => None,
                });
            (init_en, init_pat, en_series, pat_series)
        }
    }
}

pub(crate) fn build_fx_timelines(song: &RbsSong, total_steps: u32) -> FxTimelines {
    let init_303: [Tb303PanelState; 2] = std::array::from_fn(|i| {
        let [first_dev, _] = &song.tb303;
        let dev = song.tb303.get(i).unwrap_or(first_dev);
        let [first_ev, _] = &song.tracks.tb303;
        let evs = song.tracks.tb303.get(i).unwrap_or(first_ev);
        let init_knob = |k: Tb303Knob| {
            song.initial_of(evs, dev.knob(k), |e| match *e {
                Tb303Event::Knob(ek, v) if ek == k => Some(v),
                _ => None,
            })
        };
        Tb303PanelState {
            tune: init_knob(Tb303Knob::Tune),
            cutoff: init_knob(Tb303Knob::Cutoff),
            resonance: init_knob(Tb303Knob::Resonance),
            env_mod: init_knob(Tb303Knob::EnvMod),
            decay: init_knob(Tb303Knob::Decay),
            accent: init_knob(Tb303Knob::Accent),
            waveform: song.initial_of(evs, dev.waveform, |e| match *e {
                Tb303Event::Waveform(w) => Some(w),
                _ => None,
            }),
        }
    });

    const ALL_808_KNOBS: [Tr808Knob; Tr808Knob::COUNT] = [
        Tr808Knob::BdLevel,
        Tr808Knob::BdTone,
        Tr808Knob::BdDecay,
        Tr808Knob::SdLevel,
        Tr808Knob::SdTone,
        Tr808Knob::SdSnappy,
        Tr808Knob::LtLevel,
        Tr808Knob::LtTune,
        Tr808Knob::MtLevel,
        Tr808Knob::MtTune,
        Tr808Knob::HtLevel,
        Tr808Knob::HtTune,
        Tr808Knob::RsLevel,
        Tr808Knob::CpLevel,
        Tr808Knob::CbLevel,
        Tr808Knob::CyLevel,
        Tr808Knob::CyTone,
        Tr808Knob::CyDecay,
        Tr808Knob::OhLevel,
        Tr808Knob::OhDecay,
        Tr808Knob::ChLevel,
    ];
    let mut init_808_knobs = song.tr808.knobs;
    for k in ALL_808_KNOBS {
        let v = song.initial_of(&song.tracks.tr808, song.tr808.knob(k), |e| match *e {
            Tr808Event::Knob(ek, val) if ek == k => Some(val),
            _ => None,
        });
        if let Some(slot) = init_808_knobs.get_mut(k.index()) {
            *slot = v;
        }
    }

    const ALL_909_KNOBS: [Tr909Knob; Tr909Knob::COUNT] = [
        Tr909Knob::BdLevel,
        Tr909Knob::BdTune,
        Tr909Knob::BdAttack,
        Tr909Knob::BdDecay,
        Tr909Knob::SdLevel,
        Tr909Knob::SdTune,
        Tr909Knob::SdTone,
        Tr909Knob::SdSnappy,
        Tr909Knob::LtLevel,
        Tr909Knob::LtTune,
        Tr909Knob::LtDecay,
        Tr909Knob::MtLevel,
        Tr909Knob::MtTune,
        Tr909Knob::MtDecay,
        Tr909Knob::HtLevel,
        Tr909Knob::HtTune,
        Tr909Knob::HtDecay,
        Tr909Knob::RsLevel,
        Tr909Knob::CpLevel,
        Tr909Knob::HhLevel,
        Tr909Knob::ChDecay,
        Tr909Knob::OhDecay,
        Tr909Knob::CrLevel,
        Tr909Knob::CrTune,
        Tr909Knob::RdLevel,
        Tr909Knob::RdTune,
    ];
    let mut init_909_knobs = song
        .tr909
        .as_ref()
        .map_or([Knob::CENTER; Tr909Knob::COUNT], |d| d.knobs);
    if let Some(dev) = song.tr909.as_ref() {
        for k in ALL_909_KNOBS {
            let v = song.initial_of(&song.tracks.tr909, dev.knob(k), |e| match *e {
                Tr909Event::Knob(ek, val) if ek == k => Some(val),
                _ => None,
            });
            if let Some(slot) = init_909_knobs.get_mut(k.index()) {
                *slot = v;
            }
        }
    }

    let init_delay_en = song.initial_of(&song.tracks.delay, song.delay.enabled, |e| match *e {
        DelayEvent::Enable(v) => Some(v),
        _ => None,
    });
    let init_delay_steps = song.initial_of(&song.tracks.delay, song.delay.steps, |e| match *e {
        DelayEvent::Steps(v) => Some(v),
        _ => None,
    });
    let init_delay_grid = song.initial_of(&song.tracks.delay, song.delay.grid, |e| match *e {
        DelayEvent::Grid(v) => Some(v),
        _ => None,
    });
    let init_delay_fb = song.initial_of(&song.tracks.delay, song.delay.feedback, |e| match *e {
        DelayEvent::Feedback(v) => Some(v),
        _ => None,
    });
    let init_delay_pan = song.initial_of(&song.tracks.delay, song.delay.pan, |e| match *e {
        DelayEvent::Pan(v) => Some(v),
        _ => None,
    });
    let del_pan_series =
        song.series_of(
            &song.tracks.delay,
            init_delay_pan,
            total_steps,
            |e| match *e {
                DelayEvent::Pan(v) => Some(v),
                _ => None,
            },
        );

    let init_dist_en = song.initial_of(&song.tracks.dist, song.dist.enabled, |e| match *e {
        DistEvent::Enable(v) => Some(v),
        _ => None,
    });
    let init_dist_amt = song.initial_of(&song.tracks.dist, song.dist.amount, |e| match *e {
        DistEvent::Amount(v) => Some(v),
        _ => None,
    });
    let init_dist_shape = song.initial_of(&song.tracks.dist, song.dist.shape, |e| match *e {
        DistEvent::Shape(v) => Some(v),
        _ => None,
    });
    let dist_en = song.series_of(&song.tracks.dist, init_dist_en, total_steps, |e| match *e {
        DistEvent::Enable(v) => Some(v),
        _ => None,
    });
    let dist_amt = song.series_of(
        &song.tracks.dist,
        init_dist_amt,
        total_steps,
        |e| match *e {
            DistEvent::Amount(v) => Some(v),
            _ => None,
        },
    );
    let dist_shape = song.series_of(
        &song.tracks.dist,
        init_dist_shape,
        total_steps,
        |e| match *e {
            DistEvent::Shape(v) => Some(v),
            _ => None,
        },
    );

    let init_pcf_en = song.initial_of(&song.tracks.pcf, song.pcf.enabled, |e| match *e {
        PcfEvent::Enable(v) => Some(v),
        _ => None,
    });
    let init_pcf_cutoff = song.initial_of(&song.tracks.pcf, song.pcf.cutoff, |e| match *e {
        PcfEvent::Cutoff(v) => Some(v),
        _ => None,
    });
    let init_pcf_res = song.initial_of(&song.tracks.pcf, song.pcf.resonance, |e| match *e {
        PcfEvent::Resonance(v) => Some(v),
        _ => None,
    });
    let init_pcf_env_amt = song.initial_of(&song.tracks.pcf, song.pcf.env_amount, |e| match *e {
        PcfEvent::EnvAmount(v) => Some(v),
        _ => None,
    });
    let init_pcf_env_pat = song.initial_of(&song.tracks.pcf, song.pcf.env_pattern, |e| match *e {
        PcfEvent::EnvPattern(v) => Some(v),
        _ => None,
    });
    let init_pcf_env_decay = song.initial_of(&song.tracks.pcf, song.pcf.env_decay, |e| match *e {
        PcfEvent::EnvDecay(v) => Some(v),
        _ => None,
    });
    let init_pcf_mode = song.initial_of(&song.tracks.pcf, song.pcf.mode, |e| match *e {
        PcfEvent::Mode(v) => Some(v),
        _ => None,
    });

    let pcf_en = song.series_of(&song.tracks.pcf, init_pcf_en, total_steps, |e| match *e {
        PcfEvent::Enable(v) => Some(v),
        _ => None,
    });
    let pcf_cutoff = song.series_of(
        &song.tracks.pcf,
        init_pcf_cutoff,
        total_steps,
        |e| match *e {
            PcfEvent::Cutoff(v) => Some(v),
            _ => None,
        },
    );
    let pcf_res = song.series_of(&song.tracks.pcf, init_pcf_res, total_steps, |e| match *e {
        PcfEvent::Resonance(v) => Some(v),
        _ => None,
    });
    let pcf_env_amt = song.series_of(
        &song.tracks.pcf,
        init_pcf_env_amt,
        total_steps,
        |e| match *e {
            PcfEvent::EnvAmount(v) => Some(v),
            _ => None,
        },
    );
    let pcf_env_pat = song.series_of(
        &song.tracks.pcf,
        init_pcf_env_pat,
        total_steps,
        |e| match *e {
            PcfEvent::EnvPattern(v) => Some(v),
            _ => None,
        },
    );
    let pcf_env_decay =
        song.series_of(
            &song.tracks.pcf,
            init_pcf_env_decay,
            total_steps,
            |e| match *e {
                PcfEvent::EnvDecay(v) => Some(v),
                _ => None,
            },
        );
    let pcf_mode = song.series_of(&song.tracks.pcf, init_pcf_mode, total_steps, |e| match *e {
        PcfEvent::Mode(v) => Some(v),
        _ => None,
    });

    let init_comp_en = song.initial_of(&song.tracks.comp, song.comp.enabled, |e| match *e {
        CompEvent::Enable(v) => Some(v),
        _ => None,
    });
    let init_comp_amt = song.initial_of(&song.tracks.comp, song.comp.amount, |e| match *e {
        CompEvent::Amount(v) => Some(v),
        _ => None,
    });
    let init_comp_thresh = song.initial_of(&song.tracks.comp, song.comp.threshold, |e| match *e {
        CompEvent::Threshold(v) => Some(v),
        _ => None,
    });
    let comp_en = song.series_of(&song.tracks.comp, init_comp_en, total_steps, |e| match *e {
        CompEvent::Enable(v) => Some(v),
        _ => None,
    });
    let comp_amt = song.series_of(
        &song.tracks.comp,
        init_comp_amt,
        total_steps,
        |e| match *e {
            CompEvent::Amount(v) => Some(v),
            _ => None,
        },
    );
    let comp_thresh = song.series_of(
        &song.tracks.comp,
        init_comp_thresh,
        total_steps,
        |e| match *e {
            CompEvent::Threshold(v) => Some(v),
            _ => None,
        },
    );

    let init_master_lvl =
        song.initial_of(&song.tracks.mixer, song.mixer.master_level, |e| match *e {
            MixerEvent::MasterLevel(v) => Some(v),
            _ => None,
        });
    let master_lvl_series =
        song.series_of(
            &song.tracks.mixer,
            init_master_lvl,
            total_steps,
            |e| match *e {
                MixerEvent::MasterLevel(v) => Some(v),
                _ => None,
            },
        );

    let init_comp_target =
        song.initial_of(&song.tracks.mixer, song.mixer.comp_target, |e| match *e {
            MixerEvent::CompTarget(v) => Some(v),
            _ => None,
        });
    let comp_tgt = song.series_of(
        &song.tracks.mixer,
        init_comp_target,
        total_steps,
        |e| match *e {
            MixerEvent::CompTarget(v) => Some(v),
            _ => None,
        },
    );

    let init_pcf_target =
        song.initial_of(&song.tracks.mixer, song.mixer.pcf_target, |e| match *e {
            MixerEvent::PcfTarget(v) => Some(v),
            _ => None,
        });
    let pcf_tgt = song.series_of(
        &song.tracks.mixer,
        init_pcf_target,
        total_steps,
        |e| match *e {
            MixerEvent::PcfTarget(v) => Some(v),
            _ => None,
        },
    );

    let ch_init_en: [bool; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        song.initial_of(
            &song.tracks.mixer,
            song.mixer.channel(ch).enabled,
            |e| match *e {
                MixerEvent::ChannelEnable(c, v) if c == ch => Some(v),
                _ => None,
            },
        )
    });
    let ch_en_series: [BTreeMap<u32, bool>; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        let init = ch_init_en.get(i).copied().unwrap_or(true);
        song.series_of(&song.tracks.mixer, init, total_steps, |e| match *e {
            MixerEvent::ChannelEnable(c, v) if c == ch => Some(v),
            _ => None,
        })
    });

    let ch_init_lvl: [Knob; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        song.initial_of(
            &song.tracks.mixer,
            song.mixer.channel(ch).level,
            |e| match *e {
                MixerEvent::ChannelLevel(c, v) if c == ch => Some(v),
                _ => None,
            },
        )
    });
    let ch_lvl_series: [BTreeMap<u32, Knob>; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        let init = ch_init_lvl.get(i).copied().unwrap_or(Knob::CENTER);
        song.series_of(&song.tracks.mixer, init, total_steps, |e| match *e {
            MixerEvent::ChannelLevel(c, v) if c == ch => Some(v),
            _ => None,
        })
    });

    let ch_init_pan: [Knob; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        song.initial_of(
            &song.tracks.mixer,
            song.mixer.channel(ch).pan,
            |e| match *e {
                MixerEvent::ChannelPan(c, v) if c == ch => Some(v),
                _ => None,
            },
        )
    });

    let ch_send_series: [BTreeMap<u32, Knob>; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        let init =
            song.initial_of(
                &song.tracks.mixer,
                song.mixer.channel(ch).delay_send,
                |e| match *e {
                    MixerEvent::ChannelSend(c, v) if c == ch => Some(v),
                    _ => None,
                },
            );
        song.series_of(&song.tracks.mixer, init, total_steps, |e| match *e {
            MixerEvent::ChannelSend(c, v) if c == ch => Some(v),
            _ => None,
        })
    });

    let ch_init_dist: [bool; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        song.initial_of(
            &song.tracks.mixer,
            song.mixer.channel(ch).dist_on,
            |e| match *e {
                MixerEvent::ChannelDist(c, v) if c == ch => Some(v),
                _ => None,
            },
        )
    });
    let ch_dist_series: [BTreeMap<u32, bool>; 4] = std::array::from_fn(|i| {
        let ch = Channel::from_index(i).unwrap_or(Channel::SynthA);
        let init = ch_init_dist.get(i).copied().unwrap_or(false);
        song.series_of(&song.tracks.mixer, init, total_steps, |e| match *e {
            MixerEvent::ChannelDist(c, v) if c == ch => Some(v),
            _ => None,
        })
    });
    let dist_activity_steps: [Vec<u32>; 4] = std::array::from_fn(|i| {
        ch_dist_series
            .get(i)
            .map(|s| union_step_keys(s, &dist_en, false))
            .unwrap_or_default()
    });

    FxTimelines {
        total_steps,
        init_303,
        init_808_knobs,
        init_909_knobs,
        init_delay_en,
        init_delay_steps,
        init_delay_grid,
        init_delay_fb,
        init_delay_pan,
        init_dist_en,
        init_dist_amt,
        init_dist_shape,
        init_pcf_en,
        init_pcf_cutoff,
        init_pcf_res,
        init_pcf_env_amt,
        init_pcf_env_pat,
        init_pcf_env_decay,
        init_pcf_mode,
        init_comp_en,
        init_comp_amt,
        init_comp_thresh,
        init_master_lvl,
        master_lvl_series,
        init_comp_target,
        init_pcf_target,
        comp_tgt,
        comp_en,
        comp_amt,
        comp_thresh,
        pcf_tgt,
        pcf_en,
        pcf_cutoff,
        pcf_res,
        pcf_env_amt,
        pcf_env_pat,
        pcf_env_decay,
        pcf_mode,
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
    }
}
