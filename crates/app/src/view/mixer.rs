//! Semantic Mixer deck view: channels, trim/pan, M/S, live stereo meters, routing, sends, FX, ducks.
use super::format_db;
use crate::App;
use cadence_core::mixer::{ChannelKind, ChannelParam, ChannelRef, EffectDevice, EffectKind};
use cadence_core::params::{format_pan, ParamAddress};
use cadence_core::runtime::{AudioSnapshot, ChannelMeter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerRole {
    Master,
    Audio,
    Group,
    Return,
}

impl MixerRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Master => "MASTER",
            Self::Audio => "AUDIO",
            Self::Group => "GROUP",
            Self::Return => "RETURN",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Master => "MST",
            Self::Audio => "CH",
            Self::Group => "GRP",
            Self::Return => "RET",
        }
    }
}

/// Inspect active non-bypassed Compressor/Limiter inserts on one mixer bus and return
/// `(gr_db, gr_hold_db, tag)` for the primary/heaviest-reducing dynamics device.
pub(super) fn strip_dynamics_gr(
    inserts: &[EffectDevice],
    snapshot: &AudioSnapshot,
) -> (f32, f32, Option<&'static str>) {
    let mut best: Option<(f32, f32, &'static str)> = None;
    for dev in inserts {
        if dev.bypassed {
            continue;
        }
        let tag = match dev.kind {
            EffectKind::Compressor(_) => "CMP",
            EffectKind::Limiter(_) => "LIM",
            _ => continue,
        };
        let gr = snapshot.effect_gain_reduction_db(dev.id);
        let hold = snapshot.effect_gr_hold_db(dev.id);
        let replace = match best {
            None => true,
            Some((best_gr, best_hold, best_tag)) => {
                gr > best_gr + 1e-4
                    || ((gr - best_gr).abs() <= 1e-4 && hold > best_hold + 1e-4)
                    || ((gr - best_gr).abs() <= 1e-4
                        && (hold - best_hold).abs() <= 1e-4
                        && tag == "LIM"
                        && best_tag != "LIM")
            }
        };
        if replace {
            best = Some((gr, hold, tag));
        }
    }
    match best {
        Some((gr, hold, tag)) => (gr, hold, Some(tag)),
        None => (0.0, 0.0, None),
    }
}

/// Compute the leftmost visible bank strip index for smooth horizontal Mixer scrolling.
///
/// - When `bank_len <= visible_slots`, returns `0`.
/// - When `selected_bank_idx` is `Some(sel)`, shifts the viewport minimally so `sel` stays
///   within the `[first + scrolloff, first + visible_slots - scrolloff)` band (`scrolloff = 1`
///   whenever `visible_slots >= 4`, `0` otherwise).
/// - When `selected_bank_idx` is `None` (e.g. pinned `Master` is focused via `$`/`G`), preserves
///   `prev_first` clamped to `bank_len - visible_slots` so the bank doesn't jump unexpectedly.
pub fn mixer_bank_scroll_window(
    selected_bank_idx: Option<usize>,
    bank_len: usize,
    visible_slots: usize,
    prev_first: usize,
) -> usize {
    if visible_slots == 0 || bank_len <= visible_slots {
        return 0;
    }
    let max_first = bank_len - visible_slots;
    let mut first = prev_first.min(max_first);
    if let Some(sel) = selected_bank_idx {
        let sel = sel.min(bank_len - 1);
        let scrolloff = if visible_slots >= 4 { 1 } else { 0 };
        if sel < first + scrolloff {
            first = sel.saturating_sub(scrolloff);
        } else if sel + scrolloff >= first + visible_slots {
            first = (sel + scrolloff + 1)
                .saturating_sub(visible_slots)
                .min(max_first);
        }
    }
    first
}

/// Compute the top visible row index for smooth edge-following vertical scrolling inside the
/// Mixer's fixed-height channel detail stack (`FX / SND / OUT / DUCK`).
pub fn mixer_detail_scroll_window(
    focused_row: Option<usize>,
    total_rows: usize,
    visible_rows: usize,
    prev_first: usize,
) -> usize {
    if visible_rows == 0 || total_rows <= visible_rows {
        return 0;
    }
    let max_first = total_rows - visible_rows;
    let mut first = prev_first.min(max_first);
    if let Some(idx) = focused_row {
        let idx = idx.min(total_rows - 1);
        if idx < first {
            first = idx;
        } else if idx >= first + visible_rows {
            first = (idx + 1).saturating_sub(visible_rows).min(max_first);
        }
    }
    first
}

/// Fixed visible row count for the bottom channel detail stack from Mixer inner height.
pub fn mixer_detail_visible_rows_for_height(inner_h: f32) -> usize {
    if !inner_h.is_finite() || inner_h < 220.0 {
        0
    } else if inner_h < 300.0 {
        2
    } else if inner_h < 380.0 {
        3
    } else if inner_h < 460.0 {
        4
    } else if inner_h < 580.0 {
        5
    } else {
        6
    }
}

/// Number of scrollable bank strips visible in a Mixer pane of logical width `inner_w`.
pub fn mixer_bank_capacity_for_width(
    inner_w: f32,
    total_channels: usize,
    has_master: bool,
) -> usize {
    const MIN_STRIP_W: f32 = 88.0;
    const STRIP_GAP: f32 = 4.0;
    const MASTER_DIVIDER_W: f32 = 10.0;
    const OVERFLOW_RAIL_W: f32 = 20.0;
    const OVERFLOW_RAIL_NARROW_W: f32 = 16.0;
    const OVERFLOW_RAIL_GAP: f32 = 4.0;
    const MAX_CONSOLE_BANK_SLOTS: usize = 24;

    let area_w = if inner_w.is_finite() {
        inner_w.max(0.0)
    } else {
        0.0
    };
    let can_pin_master =
        has_master && total_channels >= 2 && area_w >= 2.0 * MIN_STRIP_W + MASTER_DIVIDER_W;

    if can_pin_master {
        let bank_len = total_channels - 1;
        let unscrolled_w = (area_w - MASTER_DIVIDER_W).max(0.0);
        let max_unscrolled_bank = (((unscrolled_w - MIN_STRIP_W + STRIP_GAP)
            / (MIN_STRIP_W + STRIP_GAP))
            .floor() as usize)
            .clamp(1, MAX_CONSOLE_BANK_SLOTS);
        if bank_len <= max_unscrolled_bank {
            return bank_len;
        }
        let rail_w = if area_w < 360.0 {
            OVERFLOW_RAIL_NARROW_W
        } else {
            OVERFLOW_RAIL_W
        };
        let chrome_w = 2.0 * (rail_w + OVERFLOW_RAIL_GAP) + MASTER_DIVIDER_W;
        let avail = (area_w - chrome_w).max(MIN_STRIP_W);
        return (((avail - MIN_STRIP_W + STRIP_GAP) / (MIN_STRIP_W + STRIP_GAP)).floor() as usize)
            .clamp(1, MAX_CONSOLE_BANK_SLOTS.min(bank_len));
    }

    let bank_len = total_channels.max(1);
    let max_unscrolled = (((area_w + STRIP_GAP) / (MIN_STRIP_W + STRIP_GAP)).floor() as usize)
        .clamp(1, MAX_CONSOLE_BANK_SLOTS);
    if bank_len <= max_unscrolled {
        return bank_len;
    }
    let rail_w = if area_w < 360.0 {
        OVERFLOW_RAIL_NARROW_W
    } else {
        OVERFLOW_RAIL_W
    };
    let chrome_w = 2.0 * (rail_w + OVERFLOW_RAIL_GAP);
    let avail = (area_w - chrome_w).max(64.0);
    (((avail + STRIP_GAP) / (MIN_STRIP_W + STRIP_GAP)).floor() as usize)
        .clamp(1, MAX_CONSOLE_BANK_SLOTS.min(bank_len))
}

#[derive(Clone, Debug)]
pub struct MixerDeckView {
    pub channels: Vec<MixerChannelView>,
    pub selected_index: usize,
    pub hovered_channel: Option<ChannelRef>,
    pub focused_slot: crate::MixerSlot,
    /// Leftmost visible non-Master bank strip index (smoothly tracked across frames).
    pub bank_scroll: usize,
    /// Top visible row index inside the fixed-height bottom channel detail stack.
    pub detail_scroll: usize,
    pub pending: bool,
    pub solo_audition: bool,
}

#[derive(Clone, Debug)]
pub struct MixerChannelView {
    pub channel: ChannelRef,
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
    /// Output destination bus (`None` for Master).
    pub output_target: Option<ChannelRef>,
    pub sends: Vec<(String, f32)>,
    /// 1:1 with `sends`: destination return/group bus reference and live send level (`0.0..=1.0`).
    pub send_targets: Vec<(ChannelRef, f32)>,
    /// 1:1 with `sends`: parameter address for each send slot.
    pub send_addresses: Vec<ParamAddress>,
    /// 1:1 with `sends`: true when modulated or bound to a Project Macro.
    pub send_controlled: Vec<bool>,
    pub inserts: Vec<(String, bool)>,
    pub ducks: Vec<String>,
    /// 1:1 with `ducks`: `(depth, recovery_ms, source_lane_name)` for the vertical detail stack.
    pub duck_details: Vec<(f32, f32, String)>,
    /// Unique mixer channels driving sidechain ducks onto this channel.
    pub duck_sources: Vec<ChannelRef>,
    pub level_modulators: Vec<String>,
    /// Live automated gain scale (`0.0..=1.0`) when a direct `ParamAddress::Channel { Gain }`
    /// modulation is active.
    pub automated_gain_scale: Option<f32>,
    /// Live effective automated gain (`strip.gain * gain_scale`) when modulated.
    pub effective_gain: Option<f32>,
    /// Formatted dB string for `effective_gain` when modulated.
    pub effective_gain_db: Option<String>,
    pub pan_modulators: Vec<String>,
    /// Live automated pan (`-1.0..=1.0`) when `ParamAddress::Channel { Pan }` is driven.
    pub effective_pan: Option<f32>,
    /// Formatted pan string for `effective_pan` when modulated.
    pub effective_pan_label: Option<String>,
    pub meter: Option<ChannelMeter>,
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
    /// Primary active dynamics tag (`Some("CMP")` or `Some("LIM")`), if any non-bypassed dynamics insert exists.
    pub gr_tag: Option<&'static str>,
}

impl App {
    pub(super) fn build_mixer_view(&self, snapshot: &AudioSnapshot) -> MixerDeckView {
        let project = self.project();
        let all = self.channels();
        let solo_audition = self.is_solo_auditioning();
        let selected_index = all
            .iter()
            .position(|c| *c == self.selected_channel)
            .unwrap_or(0);
        let query_time = self.live_query_time(snapshot);

        let channels: Vec<MixerChannelView> = all
            .iter()
            .enumerate()
            .map(|(index, &ch)| {
                let (
                    strip,
                    role,
                    route_name,
                    output_target,
                    sends,
                    send_targets_view,
                    send_addresses,
                    send_controlled,
                    inserts,
                    raw_inserts,
                ) = match ch {
                    ChannelRef::Master => (
                        project.mixer.master.strip,
                        MixerRole::Master,
                        "DAC / WAV output".into(),
                        None,
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        project
                            .mixer
                            .master
                            .inserts
                            .iter()
                            .map(|d| (d.name.clone(), d.bypassed))
                            .collect(),
                        project.mixer.master.inserts.as_slice(),
                    ),
                    ChannelRef::Channel(id) => self.channel(id).map_or_else(
                        || {
                            (
                                Default::default(),
                                MixerRole::Audio,
                                String::new(),
                                None,
                                Vec::new(),
                                Vec::new(),
                                Vec::new(),
                                Vec::new(),
                                Vec::new(),
                                &[][..],
                            )
                        },
                        |c| {
                            let role = match c.kind {
                                ChannelKind::Audio => MixerRole::Audio,
                                ChannelKind::Group => MixerRole::Group,
                                ChannelKind::Return => MixerRole::Return,
                            };
                            let route = self.channel_name(c.output).to_string();
                            let output_target = Some(c.output);
                            let send_targets = self.channel_send_targets(id);
                            let mut sends = Vec::with_capacity(send_targets.len());
                            let mut send_targets_view = Vec::with_capacity(send_targets.len());
                            let mut send_addresses = Vec::with_capacity(send_targets.len());
                            let mut send_controlled = Vec::with_capacity(send_targets.len());
                            for (target, explicit) in send_targets {
                                let addr = ParamAddress::Send {
                                    channel: ch,
                                    target,
                                };
                                let amount = self
                                    .evaluate_live_param_at(addr, query_time)
                                    .unwrap_or_else(|| explicit.unwrap_or(0.0));
                                sends.push((
                                    self.channel_name(ChannelRef::Channel(target)).to_string(),
                                    amount,
                                ));
                                send_targets_view.push((ChannelRef::Channel(target), amount));
                                send_addresses.push(addr);
                                send_controlled.push(self.param_is_controlled(addr));
                            }
                            let inserts = c
                                .inserts
                                .iter()
                                .map(|d| (d.name.clone(), d.bypassed))
                                .collect();
                            (
                                c.strip,
                                role,
                                route,
                                output_target,
                                sends,
                                send_targets_view,
                                send_addresses,
                                send_controlled,
                                inserts,
                                c.inserts.as_slice(),
                            )
                        },
                    ),
                };

                let gain_addr = ParamAddress::Channel {
                    channel: ch,
                    param: ChannelParam::Gain,
                };
                let level_modulators = self.channel_modulator_labels(gain_addr, query_time);
                let (eff_gain_val, automated_gain_scale, gain_dynamic) =
                    self.evaluate_effective_channel_gain_at(ch, strip.gain, query_time);
                let effective_gain = gain_dynamic.then_some(eff_gain_val);
                let effective_gain_db = effective_gain.map(format_db);

                let pan_addr = ParamAddress::Channel {
                    channel: ch,
                    param: ChannelParam::Pan,
                };
                let pan_modulators = self.channel_modulator_labels(pan_addr, query_time);
                let effective_pan = self
                    .evaluate_live_param_at(pan_addr, query_time)
                    .map(|v| ChannelParam::Pan.denormalize(v));
                let effective_pan_label = effective_pan.map(format_pan);

                let mut ducks = Vec::new();
                let mut duck_details = Vec::new();
                let mut duck_sources = Vec::new();
                for d in project.ducks.iter().filter(|d| d.target == ch) {
                    ducks.push(d.name.clone());
                    let lane = self.lane(d.source_lane);
                    let src_name = lane.map_or("Missing", |l| l.name.as_str()).to_string();
                    duck_details.push((d.depth, d.recovery_ms, src_name));
                    if let Some(src_ch) = lane
                        .and_then(|l| self.instrument(l.instrument))
                        .map(|inst| ChannelRef::Channel(inst.channel))
                    {
                        if !duck_sources.contains(&src_ch) {
                            duck_sources.push(src_ch);
                        }
                    }
                }

                let meter = if solo_audition {
                    None
                } else {
                    snapshot.channel_meter(ch).copied()
                };
                let (gr_db, gr_hold_db, gr_tag) = if solo_audition {
                    (0.0, 0.0, None)
                } else {
                    strip_dynamics_gr(raw_inserts, snapshot)
                };
                let meter_norms = meter
                    .as_ref()
                    .map(super::StereoMeterNorms::from_channel_meter);
                let gain_meter_norm = cadence_core::dsp::lin_to_meter_norm(strip.gain);
                let effective_gain_meter_norm =
                    effective_gain.map(cadence_core::dsp::lin_to_meter_norm);
                let hot_peak = meter.map_or(0.0, |m| {
                    m.input_peak_hold[0]
                        .max(m.input_peak_hold[1])
                        .max(m.output_peak_hold[0])
                        .max(m.output_peak_hold[1])
                });
                let hot_badge_wide = if hot_peak > 1.005 {
                    format!(
                        "HOT +{:.1}",
                        cadence_core::dsp::lin_to_db(hot_peak).clamp(0.1, 99.9)
                    )
                } else {
                    "HOT".into()
                };
                let meter_detail_summary = meter.map(|m| {
                    use cadence_core::dsp::format_db_fixed;
                    let in_hold = m.input_peak_hold[0].max(m.input_peak_hold[1]);
                    let out_hold = m.output_peak_hold[0].max(m.output_peak_hold[1]);
                    let flag = if m.clipped {
                        " · !CLIP"
                    } else if m.hot {
                        " · HOT (32f)"
                    } else {
                        ""
                    };
                    let gr_str = match gr_tag {
                        Some(tag) if gr_db > 0.05 || gr_hold_db > 0.05 => {
                            format!(" · {tag} -{gr_db:4.1} (pk -{gr_hold_db:4.1}) dB")
                        }
                        _ => String::new(),
                    };
                    format!(
                        "pre {} · L {} / R {} · hold {} dBFS{flag}{gr_str}",
                        format_db_fixed(in_hold),
                        format_db_fixed(m.output_peak[0]),
                        format_db_fixed(m.output_peak[1]),
                        format_db_fixed(out_hold),
                    )
                });

                MixerChannelView {
                    channel: ch,
                    index,
                    name: self.channel_name(ch).to_string(),
                    role,
                    selected: ch == self.selected_channel,
                    gain: strip.gain,
                    gain_db: format_db(strip.gain),
                    pan: strip.pan,
                    pan_label: format_pan(strip.pan),
                    muted: self.flags().channel_muted(ch),
                    solo: self.flags().channel_solo(ch),
                    route_name,
                    output_target,
                    sends,
                    send_targets: send_targets_view,
                    send_addresses,
                    send_controlled,
                    inserts,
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

        let valid_slots = self.mixer_slots_for(self.selected_channel);
        let focused_slot = if valid_slots.contains(&self.view_state.mixer_slot) {
            self.view_state.mixer_slot
        } else {
            crate::MixerSlot::Fader
        };

        // Smooth horizontal bank scroll (non-Master channels live in `0..bank_len`, Master is last).
        let has_master = channels
            .last()
            .is_some_and(|ch| ch.role == MixerRole::Master);
        let bank_len = if has_master {
            channels.len().saturating_sub(1)
        } else {
            channels.len()
        };
        let selected_bank_idx = if !self.view_state.mixer_bank_follow_selection
            || (has_master && selected_index >= bank_len)
        {
            None
        } else {
            Some(selected_index)
        };
        let bank_scroll = mixer_bank_scroll_window(
            selected_bank_idx,
            bank_len,
            self.view_state.mixer_page_size.max(1),
            self.view_state.mixer_scroll,
        );

        // Smooth vertical detail scroll (reset whenever switching selected channel).
        let prev_detail_scroll =
            if self.view_state.mixer_detail_channel == Some(self.selected_channel) {
                self.view_state.mixer_detail_scroll
            } else {
                0
            };
        let detail_scroll = if let Some(sel_ch) = channels.get(selected_index) {
            let has_out = !matches!(sel_ch.role, MixerRole::Master | MixerRole::Return);
            let ins = sel_ch.inserts.len();
            let snd = sel_ch.sends.len();
            let out = usize::from(has_out);
            let total_rows = ins + snd + out + sel_ch.ducks.len();
            let focused_row = if !self.view_state.mixer_detail_follow_selection {
                None
            } else {
                match focused_slot {
                    crate::MixerSlot::Fader | crate::MixerSlot::Pan => None,
                    crate::MixerSlot::Insert(i) => (i < ins).then_some(i),
                    crate::MixerSlot::Send(i) => (i < snd).then_some(ins + i),
                    crate::MixerSlot::Output => has_out.then_some(ins + snd),
                    crate::MixerSlot::Duck(i) => {
                        (i < sel_ch.ducks.len()).then_some(ins + snd + out + i)
                    }
                }
            };
            mixer_detail_scroll_window(
                focused_row,
                total_rows,
                self.view_state.mixer_detail_rows.max(1),
                prev_detail_scroll,
            )
        } else {
            0
        };

        let hovered_channel = self.hovered_context().and_then(|h| match h.entity {
            Some(crate::pointer::HoveredEntity::MixerChannel { channel, .. }) => Some(channel),
            _ => None,
        });

        MixerDeckView {
            channels,
            selected_index,
            hovered_channel,
            focused_slot,
            bank_scroll,
            detail_scroll,
            pending: snapshot.pending,
            solo_audition,
        }
    }

    /// Commit Mixer horizontal bank scroll and vertical detail scroll anchors in `&mut self`.
    pub(crate) fn sync_mixer_scroll(&mut self) {
        let all = self.channels();
        if all.is_empty() {
            self.view_state.mixer_scroll = 0;
            self.view_state.mixer_detail_scroll = 0;
            self.view_state.mixer_detail_channel = None;
            return;
        }
        let selected_index = all
            .iter()
            .position(|c| *c == self.selected_channel)
            .unwrap_or(0);
        let has_master = all.last() == Some(&ChannelRef::Master);
        let bank_len = if has_master {
            all.len().saturating_sub(1)
        } else {
            all.len()
        };
        let selected_bank_idx = if !self.view_state.mixer_bank_follow_selection
            || (has_master && selected_index >= bank_len)
        {
            None
        } else {
            Some(selected_index)
        };
        self.view_state.mixer_scroll = mixer_bank_scroll_window(
            selected_bank_idx,
            bank_len,
            self.view_state.mixer_page_size.max(1),
            self.view_state.mixer_scroll,
        );
        if self.view_state.mixer_detail_channel != Some(self.selected_channel) {
            self.view_state.mixer_detail_channel = Some(self.selected_channel);
            self.view_state.mixer_detail_scroll = 0;
            self.view_state.mixer_detail_follow_selection = true;
        }
        let sel_ch = all[selected_index];
        let ducks = self
            .project()
            .ducks
            .iter()
            .filter(|d| d.target == sel_ch)
            .count();
        let (has_out, ins, snd) = match sel_ch {
            ChannelRef::Master => (false, self.project().mixer.master.inserts.len(), 0usize),
            ChannelRef::Channel(id) => match self.channel(id) {
                Some(c) => (
                    c.kind != ChannelKind::Return,
                    c.inserts.len(),
                    self.channel_send_targets(id).len(),
                ),
                None => (false, 0, 0),
            },
        };
        let out = usize::from(has_out);
        let total_rows = ins + snd + out + ducks;
        let focused_row = if !self.view_state.mixer_detail_follow_selection {
            None
        } else {
            match self.view_state.mixer_slot {
                crate::MixerSlot::Fader | crate::MixerSlot::Pan => None,
                crate::MixerSlot::Insert(i) => (i < ins).then_some(i),
                crate::MixerSlot::Send(i) => (i < snd).then_some(ins + i),
                crate::MixerSlot::Output => has_out.then_some(ins + snd),
                crate::MixerSlot::Duck(i) => (i < ducks).then_some(ins + snd + out + i),
            }
        };
        self.view_state.mixer_detail_scroll = mixer_detail_scroll_window(
            focused_row,
            total_rows,
            self.view_state.mixer_detail_rows.max(1),
            self.view_state.mixer_detail_scroll,
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::view::DeckView;
    use crate::App;
    use cadence_core::material::{Modulation, Node, NodeBody, Project, ValuePoint, ValueUnit};
    use cadence_core::mixer::{ChannelParam, ChannelRef};
    use cadence_core::params::{ParamAddress, ValueMode};
    use cadence_core::runtime::AudioSnapshot;

    #[test]
    fn mixer_view_projects_live_automated_effective_gain() {
        let mut project = Project::demo();
        let target_ch = project.mixer.channels[0].id;
        project.mixer.channels[0].strip.gain = 0.8;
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
            name: "Ch0 Fade".into(),
            node: pat_id,
            target: ParamAddress::Channel {
                channel: ChannelRef::Channel(target_ch),
                param: ChannelParam::Gain,
            },
        });

        let mut app = App::new_in_memory(project, "demo.json".into()).unwrap();
        app.open_deck(crate::layout::DeckKind::Mixer).unwrap();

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
        let ch = mixer
            .channels
            .iter()
            .find(|c| c.channel == ChannelRef::Channel(target_ch))
            .expect("target channel");
        // Midpoint of 0.25 -> 0.75 ramp at step 4 is 0.50; 0.8 * 0.50 = 0.40!
        assert!((ch.automated_gain_scale.unwrap() - 0.5).abs() < 1e-3);
        assert!((ch.effective_gain.unwrap() - 0.4).abs() < 1e-3);
        assert!(ch.effective_gain_db.is_some());

        // Unmodulated channel has None for automated gain fields.
        let master = mixer
            .channels
            .iter()
            .find(|c| c.channel == ChannelRef::Master)
            .expect("master channel");
        assert!(master.automated_gain_scale.is_none());
        assert!(master.effective_gain.is_none());
    }

    #[test]
    fn mixer_view_preserves_plus_6db_headroom_for_macro_and_scaled_boosted_strips() {
        use cadence_core::dsp::{db_to_lin, MAX_CHANNEL_GAIN};
        use cadence_core::macros::{MacroBinding, MacroControl};
        use cadence_core::mixer::ChannelParam;
        use cadence_core::params::ParamAddress;

        let mut project = Project::demo();
        let ch0_id = project.mixer.channels[0].id;
        let ch1_id = project.mixer.channels[1].id;
        let ch0_ref = ChannelRef::Channel(ch0_id);
        let ch1_ref = ChannelRef::Channel(ch1_id);

        // ch0: boosted strip (+3.5 dB = ~1.496) * ChannelGain scale (0.9) = ~1.347 > 1.0 (never clamped at 1.0!)
        let boost = db_to_lin(3.5);
        project.mixer.channels[0].strip.gain = boost;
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
            name: "Ch0 Scale".into(),
            node: pat_id,
            target: ParamAddress::Channel {
                channel: ch0_ref,
                param: ChannelParam::Gain,
            },
        });

        // ch1: static Macro driving ChannelParam::Gain to norm 1.0 (+6.02 dB = 2.0) without ChannelGain scale.
        project.macros.push(MacroControl {
            index: 0,
            name: "HotBoost".into(),
            value: 1.0,
            bindings: vec![MacroBinding::new(
                ParamAddress::Channel {
                    channel: ch1_ref,
                    param: ChannelParam::Gain,
                },
                0.0,
                1.0,
            )],
        });

        let mut app = App::new_in_memory(project, "headroom.json".into()).unwrap();
        app.open_deck(crate::layout::DeckKind::Mixer).unwrap();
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

        let v0 = mixer
            .channels
            .iter()
            .find(|c| c.channel == ch0_ref)
            .unwrap();
        assert!((v0.effective_gain.unwrap() - boost * 0.9).abs() < 1e-3);
        assert!(v0.effective_gain.unwrap() > 1.3);

        let v1 = mixer
            .channels
            .iter()
            .find(|c| c.channel == ch1_ref)
            .unwrap();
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

        // Detail vertical scroll slides smoothly edge-by-edge.
        assert_eq!(mixer_detail_scroll_window(None, 6, 3, 0), 0);
        assert_eq!(mixer_detail_scroll_window(Some(2), 6, 3, 0), 0);
        assert_eq!(mixer_detail_scroll_window(Some(3), 6, 3, 0), 1);
        assert_eq!(mixer_detail_scroll_window(Some(5), 6, 3, 1), 3);
        assert_eq!(mixer_detail_scroll_window(Some(3), 6, 3, 3), 3);
        assert_eq!(mixer_detail_scroll_window(Some(2), 6, 3, 3), 2);
    }

    #[test]
    fn mixer_view_tracks_smooth_bank_scroll_and_resets_detail_scroll_on_channel_switch() {
        let mut project = Project::demo();
        // Add 6 extra audio channels so we have > 6 bank channels + Master.
        for i in 0..6 {
            let id = project.max_id() + 1;
            project
                .mixer
                .channels
                .push(cadence_core::mixer::Channel::new(
                    id,
                    cadence_core::mixer::ChannelKind::Audio,
                    format!("Aux {i}"),
                ));
        }
        // Add 4 FX inserts onto channel 0 (+ OUT = 5 detail rows > 3 visible).
        let ch0_id = project.mixer.channels[0].id;
        project.mixer.channels[0].inserts.clear();
        for _ in 0..4 {
            let dev_id = project.max_id() + 1;
            project.mixer.channels[0]
                .inserts
                .push(cadence_core::mixer::EffectDevice::eq(dev_id));
        }

        let mut app = App::new_in_memory(project, "scroll.json".into()).unwrap();
        app.open_deck(crate::layout::DeckKind::Mixer).unwrap();
        app.view_state.mixer_page_size = 5;
        app.view_state.mixer_detail_rows = 3;
        app.selected_channel = ChannelRef::Channel(ch0_id);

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
        // scrolls `detail_scroll` smoothly across the 3-row chip bay and resets on channel switch.
        assert_eq!(app.view_state.mixer_slot, crate::MixerSlot::Fader);
        assert_eq!(get_mixer(&app).detail_scroll, 0);
        app.apply_pointer_op(crate::PointerOp::SelectMixerSlot(crate::MixerSlot::Pan))
            .unwrap();
        assert_eq!(app.view_state.mixer_slot, crate::MixerSlot::Pan);

        // Select Output (row 4 in chip bay), scrolling the 3-row chip window to offset 2.
        app.apply_pointer_op(crate::PointerOp::SelectMixerSlot(crate::MixerSlot::Output))
            .unwrap();
        assert_eq!(app.view_state.mixer_slot, crate::MixerSlot::Output);
        assert_eq!(get_mixer(&app).detail_scroll, 2);

        // Select FX0 (row 0) -> chip window scrolls smoothly back to 0.
        app.apply_pointer_op(crate::PointerOp::SelectMixerSlot(crate::MixerSlot::Insert(
            0,
        )))
        .unwrap();
        assert_eq!(app.view_state.mixer_slot, crate::MixerSlot::Insert(0));
        assert_eq!(get_mixer(&app).detail_scroll, 0);
        app.apply_pointer_op(crate::PointerOp::SelectMixerSlot(crate::MixerSlot::Insert(
            2,
        )))
        .unwrap();
        assert_eq!(get_mixer(&app).detail_scroll, 0);
        app.apply_pointer_op(crate::PointerOp::SelectMixerSlot(crate::MixerSlot::Output))
            .unwrap();
        assert_eq!(get_mixer(&app).detail_scroll, 2);

        // Select Master directly: bank_scroll stays 0 while Master is selected, detail_scroll resets!
        app.apply_pointer_op(crate::PointerOp::SelectMixerChannel(
            cadence_core::mixer::ChannelRef::Master,
        ))
        .unwrap();
        let m_master = get_mixer(&app);
        assert_eq!(
            m_master.channels[m_master.selected_index].role,
            super::MixerRole::Master
        );
        assert_eq!(m_master.bank_scroll, 0);
        assert_eq!(m_master.detail_scroll, 0);

        // Select last non-Master strip: slides bank to the right end!
        let m_before_end = get_mixer(&app);
        let first_ch_ref = m_before_end.channels[0].channel;
        let last_non_master_ref = m_before_end.channels[m_before_end.channels.len() - 2].channel;
        app.apply_pointer_op(crate::PointerOp::SelectMixerChannel(last_non_master_ref))
            .unwrap();
        let m_end = get_mixer(&app);
        let bank_len = m_end.channels.len() - 1;
        assert_eq!(m_end.selected_index, bank_len - 1);
        assert_eq!(m_end.bank_scroll, bank_len - 5);

        // Select first strip -> bank_scroll returns cleanly to 0.
        app.apply_pointer_op(crate::PointerOp::SelectMixerChannel(first_ch_ref))
            .unwrap();
        let m_start = get_mixer(&app);
        assert_eq!(m_start.selected_index, 0);
        assert_eq!(m_start.bank_scroll, 0);
    }
}
