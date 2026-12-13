//! Semantic Bank deck view: sections strip, lane launchpad, and material library.
use crate::workspace::is_bank_material;
use crate::SECTION_KEYS;
use cadence_core::live::Change;
use cadence_core::material::{Id, Node, PhaseMode};

#[derive(Clone, Debug)]
pub struct BankDeckView {
    pub zoom: super::ListZoom,
    pub jam_active: bool,
    pub zoomed: bool,
    pub staging_count: Option<usize>,
    pub selected_lane_idx: usize,
    pub selected_launch_idx: usize,
    pub section_scroll: usize,
    pub section_follow_active: bool,
    pub part_scroll: usize,
    pub part_follow_selection: bool,
    pub material_scroll: usize,
    pub material_follow_selection: bool,
    pub lane_scroll: usize,
    pub lane_follow_selection: bool,
    pub search_query: Option<String>,
    pub section_bank: usize,
    pub section_bank_count: usize,
    pub sections: Vec<BankSectionItem>,
    pub lanes: Vec<BankLaneGroup>,
    pub patterns: Vec<BankPatternItem>,
    pub total_patterns: usize,
}

#[derive(Clone, Debug)]
pub struct BankSectionItem {
    pub instance: Option<Id>,
    pub key_char: Option<char>,
    pub name: String,
    /// The bar of the section's first instance, or `None` when it is not placed.
    pub start_bar: Option<usize>,
    /// How many times the section is placed on the song.
    pub placed: usize,
    pub bars: usize,
    pub active: bool,
    pub queued: bool,
    pub staged: bool,
}

/// Number of launch cards in the sliding window projected for each Bank lane.
pub const BANK_VISIBLE_LAUNCH_SLOTS: usize = 9;

#[derive(Clone, Debug)]
pub struct BankLaneGroup {
    pub lane_id: Id,
    pub lane_name: String,
    pub rack_id: Id,
    pub rack_name: String,
    pub key_char: Option<char>,
    pub muted: bool,
    pub solo: bool,
    pub staged_mute: Option<bool>,
    pub staged_solo: Option<bool>,
    pub staged_release: bool,
    pub total_launches: usize,
    pub launch_window_start: usize,
    pub launches: Vec<BankLaunchEntry>,
}

#[derive(Clone, Debug)]
pub struct BankLaunchEntry {
    pub slot_num: usize,
    pub node_id: Id,
    pub node_name: String,
    pub phase: PhaseMode,
    pub offset_steps: i32,
    pub status: BankLaunchStatus,
    pub staged_launch: bool,
    pub staged_release: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankLaunchStatus {
    Idle,
    Arranged,
    Overriding,
    PendingLaunch { bar: u64 },
}

#[derive(Clone, Debug)]
pub struct BankPatternItem {
    pub normalized_values: bool,
    pub id: Id,
    pub name: String,
    /// True when the node carries an explicit author-assigned name.
    pub named: bool,
    /// Kind and scalar parameters, such as `Swing 18%` (with bypass indicator when bypassed).
    pub kind_label: String,
    /// Clean kind summary without trailing bypass suffix.
    pub kind_summary: String,
    pub bypassed: bool,
    pub period: usize,
    /// Live incoming pointer count across placements, launch slots, nodes, harmony, modulations,
    /// filter envelopes, and launch cycle boundaries.
    pub pointer_count: usize,
    /// Compact shared-pointer badge (`Some("×2")` when `pointer_count >= 2`).
    pub pointer_badge: Option<String>,
    pub selected: bool,
    /// True for a named node with zero incoming pointers.
    pub unused: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct BankViewportContext {
    pub zoom: super::ListZoom,
    pub lanes: usize,
    pub slots: usize,
    pub has_material: bool,
    pub section_scroll: Option<usize>,
}

/// Counts measured from this tile's actual sections, launch cards and library rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BankCapacity {
    pub(crate) lanes: usize,
    pub(crate) material: usize,
    pub(crate) slots: usize,
    pub(crate) section_rows: usize,
    pub(crate) visible_sections: usize,
    pub(crate) section_start: usize,
}

impl BankCapacity {
    pub fn new(
        lanes: usize,
        material: usize,
        slots: usize,
        section_rows: usize,
        visible_sections: usize,
        section_start: usize,
    ) -> Self {
        Self {
            lanes: lanes.max(1),
            material: material.max(1),
            slots: slots.max(1),
            section_rows,
            visible_sections: visible_sections.max(1),
            section_start,
        }
    }
}

impl crate::view::FrameProjection<'_> {
    pub(super) fn bank_query<'a>(
        &'a self,
        bank: &'a crate::BankUiState,
        focused: bool,
    ) -> &'a crate::input::MaterialQuery {
        self.overlays
            .search_query()
            .filter(|_| focused)
            .unwrap_or_else(|| bank.query())
    }
}
impl crate::commands::performance::PerformanceBank<'_> {
    pub(crate) fn section_items(self, playback: &crate::Playback) -> Vec<BankSectionItem> {
        let project = playback.document().project();
        let heard = playback.song_step_heard();
        let heard_section = playback.document().section_heard_at(heard);
        let queued_section_start: Option<u64> =
            playback
                .performance()
                .pending()
                .iter()
                .find_map(|p| match p.change {
                    Change::Timeline { segment } => Some(segment.song),
                    _ => None,
                });
        let queued_section =
            queued_section_start.and_then(|start| playback.document().section_starting_at(start));
        let staged_section = playback.stage().staged_section();
        let bar_map = project.bar_map();
        self.sections()
            .enumerate()
            .filter_map(|(i, id)| {
                let s = project.section(id)?;
                let instances = project.instances_of(id);
                let sec_spb = s
                    .conductor
                    .time_signature
                    .unwrap_or(project.time_signature)
                    .steps_per_bar();
                Some(BankSectionItem {
                    instance: playback
                        .document()
                        .resolve_placed_section_for_id(id)
                        .map(|placed| placed.instance),
                    key_char: SECTION_KEYS.get(i).copied(),
                    name: s.name.clone(),
                    start_bar: instances.first().map(|instance| {
                        bar_map.bar_at_step(u64::from(instance.start_step)).bar + 1
                    }),
                    placed: instances.len(),
                    bars: (s.length_steps as usize).div_ceil(sec_spb).max(1),
                    active: heard_section == Some(id),
                    queued: queued_section == Some(id),
                    staged: staged_section == Some(s.id),
                })
            })
            .collect()
    }
}

impl super::FrameProjection<'_> {
    pub(super) fn build_bank_view(&self, bank: &crate::BankUiState, focused: bool) -> BankDeckView {
        let project = self.playback.document().project();
        let heard = self.playback.song_step_heard();
        let sections = self.bank.section_items(self.playback);
        let bar_map = project.bar_map();
        let window = BANK_VISIBLE_LAUNCH_SLOTS.max(bank.projected_slots());
        let selected_lane_idx = bank.lane_index();
        let mut lanes = Vec::with_capacity(project.lanes.len());
        let sheets = project.sheets();
        for (index, lane) in project.lanes.iter().enumerate() {
            let lane_id = lane.id;
            let key_char = self.bank.lane_key(lane_id);
            let rack_name = self
                .playback
                .document()
                .project()
                .rack(lane.rack)
                .map_or_else(|| "?".into(), |r| r.name.clone());
            let overriding = self
                .playback
                .performance()
                .lane_state(lane_id)
                .map(|s| s.entry);
            let staged_launch_entry = self.playback.stage().staged_launch(lane_id);
            let staged_release = self.playback.stage().staged_release(lane_id);
            let arranged = sheets
                .at(lane_id, heard)
                .and_then(|played| played.as_play().map(|p| p.node))
                .filter(|_| {
                    overriding.is_none()
                        && self.playback.playing()
                        && !self.playback.is_solo_auditioning()
                });
            let all_launch = &lane.launch;
            let total_launches = all_launch.len();
            let launch_window_start = if total_launches <= window {
                0
            } else if !bank.follows_parts() {
                bank.part_scroll().min(total_launches - window)
            } else if index == selected_lane_idx {
                bank.slot_index()
                    .saturating_sub(window / 2)
                    .min(total_launches - window)
            } else {
                let pending_idx = all_launch.iter().position(|slot| {
                    self.playback.performance().pending().iter().any(|p| {
                        matches!(p.change, Change::Launch { lane, entry } if lane == lane_id && entry == *slot)
                    })
                });
                let focus_idx = pending_idx
                    .or_else(|| overriding.and_then(|ov| all_launch.iter().position(|e| *e == ov)))
                    .or_else(|| {
                        staged_launch_entry.and_then(|st| all_launch.iter().position(|e| *e == st))
                    })
                    .or_else(|| {
                        arranged.and_then(|arr| all_launch.iter().position(|e| e.node == arr))
                    });
                focus_idx.map_or(0, |idx| {
                    idx.saturating_sub(window / 2).min(total_launches - window)
                })
            };
            let parts = all_launch
                .iter()
                .enumerate()
                .skip(launch_window_start)
                .take(window)
                .map(|(n, slot)| {
                    let pending = self.playback.performance().pending().iter().find(|p| {
                        matches!(p.change, Change::Launch { lane, entry } if lane == lane_id && entry == *slot)
                    });
                    let status = if let Some(p) = pending {
                        BankLaunchStatus::PendingLaunch {
                            bar: bar_map.bar_at_step(self.playback.song_position(p.at)).bar as u64 + 1,
                        }
                    } else if overriding == Some(*slot) {
                        BankLaunchStatus::Overriding
                    } else if arranged == Some(slot.node) {
                        BankLaunchStatus::Arranged
                    } else {
                        BankLaunchStatus::Idle
                    };
                    BankLaunchEntry {
                        slot_num: n + 1,
                        node_id: slot.node,
                        node_name: self.playback.document().project().node(slot.node)
                            .map_or_else(|| "?".into(), Node::display_name),
                        phase: slot.phase,
                        offset_steps: slot.offset_steps,
                        status,
                        staged_launch: staged_launch_entry == Some(*slot),
                        staged_release: staged_release && overriding == Some(*slot),
                    }
                })
                .collect();
            lanes.push(BankLaneGroup {
                lane_id,
                lane_name: lane.name.clone(),
                rack_id: lane.rack,
                rack_name,
                key_char,
                muted: self.playback.document().flags().lane_muted(lane_id),
                solo: self.playback.document().flags().lane_solo(lane_id),
                staged_mute: self
                    .playback
                    .stage()
                    .staged_flag(lane_id, crate::live_session::MixFlag::Mute),
                staged_solo: self
                    .playback
                    .stage()
                    .staged_flag(lane_id, crate::live_session::MixFlag::Solo),
                staged_release,
                total_launches,
                launch_window_start,
                launches: parts,
            });
        }

        let pointers = project.pointer_counts();
        let query = self.bank_query(bank, focused);
        let eligible = project
            .nodes
            .iter()
            .filter(|node| is_bank_material(node, &pointers));
        let total_patterns = eligible.clone().count();
        let patterns = eligible
            .filter(|node| query.matches(node))
            .map(|n| {
                let pointer_count = pointers.get(&n.id).copied().unwrap_or(0);
                let kind_summary = n.body.summary();
                let bypassed = n.body.is_bypassed();
                let mut kind_label = kind_summary.clone();
                if bypassed {
                    kind_label.push_str(" (bypassed)");
                }
                BankPatternItem {
                    normalized_values: matches!(
                        project.node_type(n.id),
                        Ok(crate::NodeType::Values(crate::ValueUnit::Normalized))
                    ),
                    id: n.id,
                    name: n.display_name(),
                    named: n.is_named(),
                    kind_label,
                    kind_summary,
                    bypassed,
                    period: self
                        .playback
                        .document()
                        .project()
                        .editor_period(n.id)
                        .unwrap_or(1),
                    pointer_count,
                    pointer_badge: (pointer_count >= 2).then(|| format!("×{pointer_count}")),
                    selected: Some(n.id) == bank.selected_node(),
                    unused: pointer_count == 0,
                }
            })
            .collect();

        let section_bank_count = self.bank.section_count();
        let section_bank = self.bank.section_index();

        BankDeckView {
            zoom: bank.zoom(),
            jam_active: self.jam,
            zoomed: self.workspace.layout().zoomed(),
            staging_count: self.playback.stage().changes().map(<[_]>::len),
            selected_lane_idx,
            selected_launch_idx: bank.slot_index(),
            section_scroll: bank.section_scroll(),
            section_follow_active: bank.follows_sections(),
            part_scroll: bank.part_scroll(),
            part_follow_selection: bank.follows_parts(),
            material_scroll: bank.material_scroll(),
            material_follow_selection: bank.follows_material(),
            lane_scroll: bank.lane_scroll(),
            lane_follow_selection: bank.follows_lanes(),
            search_query: (focused && self.overlays.search_query().is_some()
                || !query.as_str().is_empty())
            .then(|| query.as_str().to_owned()),
            section_bank,
            section_bank_count,
            sections,
            lanes,
            patterns,
            total_patterns,
        }
    }
}
