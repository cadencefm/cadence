//! Universal Lens-Local `f`-Flash tag allocation, target discovery across all 11 [`LensKind`]s,
//! view badge projection, and instant jump/dive dispatch with zero leakage to Map mode.

use super::{
    collect_bus_mix_targets, collect_master_mix_targets, expand_note_span_midi_pitches,
    lens_kind_for_body, BusMixTarget, LensController, LensKeyOutcome, LensKind, MasterMixTarget,
    LENS_HANDLE_2D_POINT, LENS_HANDLE_BUS_CORE, LENS_HANDLE_BUS_DESTINATION,
    LENS_HANDLE_BUS_FEEDER, LENS_HANDLE_BUS_INSERT, LENS_HANDLE_BUS_STRIP, LENS_HANDLE_CORNER_MOON,
    LENS_HANDLE_EUCLID_STEP, LENS_HANDLE_FILTER_MODE, LENS_HANDLE_LOOP_REGION,
    LENS_HANDLE_MACRO_TARGET, LENS_HANDLE_NOTE_EVENT, LENS_HANDLE_ORBIT_PART,
    LENS_HANDLE_ORBIT_STANDBY, LENS_HANDLE_PAD_ZONE, LENS_HANDLE_PARAM_ROW, LENS_HANDLE_SEND_BAR,
    LENS_HANDLE_SLICE, LENS_HANDLE_ZERO_SNAP, MASTER_INSERT_HANDLE_STRIDE,
};
use crate::action::Action;
use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
use crate::leaf::LeafController;
use crate::radial::{FLASH_SINGLE_CHAR_CAP, FLASH_TWO_CHAR_PREFIXES};
use crate::starfield::MoonCorner;
use crate::view::LensFlashBadgeView;
use cadence_core::graph::{
    BusRole, InPort, NodeBody, NodeId, Project, SafeTag, SafeTagAllocator, SectionDelta,
};
use cadence_core::music::{analyze_chord, note_name};
use cadence_core::sampler::SampleLoopMode;
use std::collections::BTreeSet;

/// Action executed when selecting a Lens-Local `f`-Flash target.
#[derive(Clone, Debug, PartialEq)]
pub enum LensFlashAction {
    /// Select a slot in `SoundstageMacro` (`Bus`).
    SelectMixSlot {
        slot_index: usize,
        dive_node: Option<NodeId>,
    },
    /// Jump straight to the destination Bus of a `Group`/`Return` Bus.
    FocusDestinationBus(NodeId),
    /// Select a Split pad zone (`0..N`).
    SelectSplitZone {
        zone_index: usize,
        dive_node: Option<NodeId>,
    },
    /// Select a Macro fan-out target (`0..N`).
    SelectMacroTarget {
        target_index: usize,
        dive_node: Option<NodeId>,
    },
    /// Focus a `PhraseBloom` note/chord span (`0..N`).
    FocusPhraseSpan {
        span_index: usize,
        start_tick: u32,
        primary_midi: u8,
    },
    /// Focus an active `ConductorOrbit` part ring (`0..N`).
    SelectOrbitPart {
        part_index: usize,
        part_node: NodeId,
    },
    /// Activate (or dive with Shift) a Standby part in `ConductorOrbit`.
    ActivateStandbyPart {
        section_id: NodeId,
        part_node: NodeId,
    },
    /// Select a `WaveformSlice` marker (`0..N`).
    SelectWaveformSlice { slice_index: usize },
    /// Toggle `WaveformSlice` loop region mode (`Off <-> Forward`).
    ToggleSamplerLoop {
        node: NodeId,
        sample_start: usize,
        sample_end: usize,
        next_mode: SampleLoopMode,
        loop_start: usize,
        loop_end: usize,
        loop_xfade_ms: f32,
    },
    /// Toggle `WaveformSlice` Zero-Snap.
    ToggleZeroSnap,
    /// Select a Curve breakpoint (`0..N`).
    SelectCurveBreakpoint { point_index: usize },
    /// Select a parameter pill (`0..N`).
    SelectParam { param_index: usize },
    /// Select a Filter / Drive mode pill (`0..N`).
    SetDiscreteMode {
        node: NodeId,
        mode_index: usize,
        mode_count: usize,
    },
    /// Focus a Euclidean step (`0..steps`) — toggles pulse count / rotation focus.
    SelectEuclidStep { step_index: u8 },
    /// Focus one of the 4 Corner Moons (`1..4`).
    FocusCornerMoon(MoonCorner),
}

/// Discovered interactive element inside the active Option A Lens with deterministic Flash tag.
#[derive(Clone, Debug, PartialEq)]
pub struct LensFlashTarget {
    pub tag: String,
    pub target_kind: u16,
    pub target_index: u32,
    pub label: String,
    pub action: LensFlashAction,
}

/// Authoritative SPOT allocating prefix-free 1-char and 2-char ergonomic lowercase Flash tags.
pub fn allocate_flash_tags(labels: &[&str], reserve_f: bool) -> Vec<String> {
    let mut alloc = SafeTagAllocator::new();
    if reserve_f {
        alloc.reserve(SafeTag::F);
    }
    let single_limit = if reserve_f {
        FLASH_SINGLE_CHAR_CAP.min(SafeTag::ALL.len() - 1)
    } else {
        FLASH_SINGLE_CHAR_CAP
    };
    let needs_two_char = labels.len() > single_limit;
    if needs_two_char {
        for lead in FLASH_TWO_CHAR_PREFIXES {
            if let Some(st) = SafeTag::from_char(lead) {
                alloc.reserve(st);
            }
        }
    }

    let mut pair_iter = FLASH_TWO_CHAR_PREFIXES.into_iter().flat_map(|lead| {
        SafeTag::ALL.into_iter().filter_map(move |second| {
            let b = second.as_char();
            (!(reserve_f && lead == 'f')).then(|| format!("{lead}{b}"))
        })
    });

    let mut out = Vec::with_capacity(labels.len());
    for (idx, &label) in labels.iter().enumerate() {
        if !needs_two_char
            || idx < FLASH_SINGLE_CHAR_CAP.saturating_sub(FLASH_TWO_CHAR_PREFIXES.len())
        {
            if let Some(single) = alloc.allocate(label) {
                out.push(single.as_char().to_string());
                continue;
            }
        }
        if let Some(pair) = pair_iter.next() {
            out.push(pair);
        } else {
            break;
        }
    }
    out
}

/// Collect all interactive Flash targets inside the active Lens (`node_id`) plus `1..4` Corner Moons.
pub fn collect_lens_flash_targets(
    project: &Project,
    active_section: NodeId,
    _lens: &LensController,
    node_id: NodeId,
) -> Vec<LensFlashTarget> {
    let Some(node) = project.graph.node(node_id) else {
        return Vec::new();
    };
    let kind = lens_kind_for_body(&node.body);
    let mut raw: Vec<(u16, u32, String, LensFlashAction)> = Vec::new();

    match kind {
        LensKind::SoundstageMacro => match &node.body {
            NodeBody::Bus(bus) if bus.role == BusRole::Master => {
                let slots = collect_master_mix_targets(project, node_id);
                for (slot_index, slot) in slots.into_iter().enumerate() {
                    match slot {
                        MasterMixTarget::UpstreamBus {
                            bus_id,
                            strip_index,
                        } => {
                            let name = project
                                .graph
                                .node(bus_id)
                                .map_or_else(|| format!("Bus {bus_id}"), |n| n.name.clone());
                            raw.push((
                                LENS_HANDLE_BUS_STRIP,
                                strip_index as u32,
                                name,
                                LensFlashAction::SelectMixSlot {
                                    slot_index,
                                    dive_node: Some(bus_id),
                                },
                            ));
                        }
                        MasterMixTarget::InlineInsert {
                            insert_id,
                            strip_index,
                            insert_index,
                            ..
                        } => {
                            let name = project
                                .graph
                                .node(insert_id)
                                .map_or_else(|| format!("Insert {insert_id}"), |n| n.name.clone());
                            let packed =
                                (strip_index * MASTER_INSERT_HANDLE_STRIDE + insert_index) as u32;
                            raw.push((
                                LENS_HANDLE_BUS_INSERT,
                                packed,
                                name,
                                LensFlashAction::SelectMixSlot {
                                    slot_index,
                                    dive_node: Some(insert_id),
                                },
                            ));
                        }
                        MasterMixTarget::MasterSelf {
                            master_id,
                            strip_index,
                        } => {
                            let name = project
                                .graph
                                .node(master_id)
                                .map_or_else(|| "Master Out".into(), |n| n.name.clone());
                            raw.push((
                                LENS_HANDLE_BUS_STRIP,
                                strip_index as u32,
                                name,
                                LensFlashAction::SelectMixSlot {
                                    slot_index,
                                    dive_node: None,
                                },
                            ));
                        }
                    }
                }
            }
            NodeBody::Bus(_) => {
                let slots = collect_bus_mix_targets(project, node_id);
                let mut feeder_ord = 0u32;
                let mut send_ord = 0u32;
                let mut last_insert = None;
                for (slot_index, slot) in slots.into_iter().enumerate() {
                    match slot {
                        BusMixTarget::Feeder { source_node, .. } => {
                            let name = project.graph.node(source_node).map_or_else(
                                || format!("Feeder {source_node}"),
                                |n| n.name.clone(),
                            );
                            raw.push((
                                LENS_HANDLE_BUS_FEEDER,
                                feeder_ord,
                                name,
                                LensFlashAction::SelectMixSlot {
                                    slot_index,
                                    dive_node: Some(source_node),
                                },
                            ));
                            feeder_ord += 1;
                        }
                        BusMixTarget::BusSelf(bid) => {
                            raw.push((
                                LENS_HANDLE_BUS_CORE,
                                0,
                                node.name.clone(),
                                LensFlashAction::SelectMixSlot {
                                    slot_index,
                                    dive_node: Some(bid).filter(|&b| b != node_id),
                                },
                            ));
                        }
                        BusMixTarget::InlineInsert { insert_id, index } => {
                            last_insert = Some(insert_id);
                            let name = project
                                .graph
                                .node(insert_id)
                                .map_or_else(|| format!("Insert {insert_id}"), |n| n.name.clone());
                            raw.push((
                                LENS_HANDLE_BUS_INSERT,
                                index as u32,
                                name,
                                LensFlashAction::SelectMixSlot {
                                    slot_index,
                                    dive_node: Some(insert_id),
                                },
                            ));
                        }
                        BusMixTarget::AuxSend { target_node, .. } => {
                            let name = project
                                .graph
                                .node(target_node)
                                .map_or_else(|| format!("Send {target_node}"), |n| n.name.clone());
                            raw.push((
                                LENS_HANDLE_SEND_BAR,
                                send_ord,
                                name,
                                LensFlashAction::SelectMixSlot {
                                    slot_index,
                                    dive_node: Some(target_node),
                                },
                            ));
                            send_ord += 1;
                        }
                    }
                }
                let tail_id = last_insert.unwrap_or(node_id);
                let dest_bus = project
                    .graph
                    .wires()
                    .values()
                    .find_map(|w| {
                        (!w.muted
                            && w.from.0 == tail_id
                            && matches!(w.to.1, InPort::AudioIn | InPort::MainIn)
                            && matches!(
                                project.graph.node(w.to.0).map(|n| &n.body),
                                Some(NodeBody::Bus(_))
                            ))
                        .then_some(w.to.0)
                    })
                    .or_else(|| project.graph.master_bus_id());
                if let Some(dest_id) = dest_bus.filter(|&d| d != node_id) {
                    let dname = project
                        .graph
                        .node(dest_id)
                        .map_or_else(|| "Master Out".into(), |n| n.name.clone());
                    raw.push((
                        LENS_HANDLE_BUS_DESTINATION,
                        0,
                        dname,
                        LensFlashAction::FocusDestinationBus(dest_id),
                    ));
                }
            }
            NodeBody::Split(_) => {
                for (idx, wid) in LeafController::ordered_split_zones(project, node_id)
                    .into_iter()
                    .enumerate()
                {
                    let (label, dive_node) = project
                        .graph
                        .wire(wid)
                        .and_then(|w| {
                            project
                                .graph
                                .node(w.to.0)
                                .map(|n| (n.name.clone(), Some(n.id)))
                        })
                        .unwrap_or_else(|| (format!("Zone {}", idx + 1), None));
                    raw.push((
                        LENS_HANDLE_PAD_ZONE,
                        idx as u32,
                        label,
                        LensFlashAction::SelectSplitZone {
                            zone_index: idx,
                            dive_node,
                        },
                    ));
                }
            }
            NodeBody::Macro(_) => {
                let mut idx = 0usize;
                for w in project.graph.wires().values() {
                    if w.from.0 != node_id {
                        continue;
                    }
                    let Some(dst) = project.graph.node(w.to.0) else {
                        continue;
                    };
                    raw.push((
                        LENS_HANDLE_MACRO_TARGET,
                        idx as u32,
                        dst.name.clone(),
                        LensFlashAction::SelectMacroTarget {
                            target_index: idx,
                            dive_node: Some(dst.id),
                        },
                    ));
                    idx += 1;
                }
            }
            _ => {}
        },
        LensKind::PhraseBloom => {
            if let NodeBody::Notes(ns) = &node.body {
                let scale = project
                    .resolve_section(active_section)
                    .map(|r| r.scale)
                    .unwrap_or_else(|_| project.meta.scale.clone());
                for (idx, ev) in ns.events.iter().enumerate() {
                    let pitches = expand_note_span_midi_pitches(ev, &scale);
                    let primary_midi = pitches.first().copied().unwrap_or(60);
                    let lbl = if pitches.len() >= 2 {
                        analyze_chord(&pitches)
                            .map(|c| c.name())
                            .unwrap_or_else(|| note_name(primary_midi))
                    } else {
                        note_name(primary_midi)
                    };
                    raw.push((
                        LENS_HANDLE_NOTE_EVENT,
                        idx as u32,
                        lbl,
                        LensFlashAction::FocusPhraseSpan {
                            span_index: idx,
                            start_tick: ev.start_tick,
                            primary_midi,
                        },
                    ));
                }
            }
        }
        LensKind::ConductorOrbit => {
            if let NodeBody::Section(sec) = &node.body {
                let resolved = project.resolve_section_orchestration(node_id).ok();
                let suppressed: BTreeSet<NodeId> = sec
                    .deltas
                    .iter()
                    .filter_map(|d| match *d {
                        SectionDelta::Suppress { node } => Some(node),
                        _ => None,
                    })
                    .collect();
                let mut all_ids: BTreeSet<NodeId> =
                    resolved.map(|r| r.active_nodes).unwrap_or_default();
                all_ids.extend(suppressed);
                for (idx, &pid) in all_ids.iter().enumerate() {
                    let name = project
                        .graph
                        .node(pid)
                        .map_or_else(|| format!("Part {pid}"), |n| n.name.clone());
                    raw.push((
                        LENS_HANDLE_ORBIT_PART,
                        idx as u32,
                        name,
                        LensFlashAction::SelectOrbitPart {
                            part_index: idx,
                            part_node: pid,
                        },
                    ));
                }
                let mut sb_idx = 0u32;
                for (&nid, n) in project.graph.nodes() {
                    if all_ids.contains(&nid) {
                        continue;
                    }
                    if matches!(
                        n.body,
                        NodeBody::Notes(_)
                            | NodeBody::Euclidean(_)
                            | NodeBody::Transform(_)
                            | NodeBody::Curve(_)
                    ) {
                        raw.push((
                            LENS_HANDLE_ORBIT_STANDBY,
                            sb_idx,
                            format!("+ {}", n.name),
                            LensFlashAction::ActivateStandbyPart {
                                section_id: node_id,
                                part_node: nid,
                            },
                        ));
                        sb_idx += 1;
                    }
                }
            }
        }
        LensKind::WaveformSlice => {
            if let NodeBody::Sampler(sm) = &node.body {
                for (idx, sl) in sm.slices.iter().enumerate() {
                    let lbl = sl.label.clone().unwrap_or_else(|| format!("S{}", idx + 1));
                    raw.push((
                        LENS_HANDLE_SLICE,
                        idx as u32,
                        lbl,
                        LensFlashAction::SelectWaveformSlice { slice_index: idx },
                    ));
                }
                let next_mode = match sm.loop_mode {
                    SampleLoopMode::Off => SampleLoopMode::Forward,
                    SampleLoopMode::Forward | SampleLoopMode::PingPong => SampleLoopMode::Off,
                };
                raw.push((
                    LENS_HANDLE_LOOP_REGION,
                    0,
                    "Loop Region".into(),
                    LensFlashAction::ToggleSamplerLoop {
                        node: node_id,
                        sample_start: sm.sample_start,
                        sample_end: sm.sample_end,
                        next_mode,
                        loop_start: sm.loop_start,
                        loop_end: sm.loop_end,
                        loop_xfade_ms: sm.loop_xfade_ms,
                    },
                ));
                raw.push((
                    LENS_HANDLE_ZERO_SNAP,
                    0,
                    "Zero-Snap".into(),
                    LensFlashAction::ToggleZeroSnap,
                ));
            }
        }
        LensKind::PolyrhythmMatrix => {
            if let NodeBody::Euclidean(eu) = &node.body {
                let steps = eu.steps.max(1);
                for s in 0..steps {
                    raw.push((
                        LENS_HANDLE_EUCLID_STEP,
                        u32::from(s),
                        format!("Step {}", s + 1),
                        LensFlashAction::SelectEuclidStep { step_index: s },
                    ));
                }
            }
        }
        LensKind::AdsrCurve => {
            if let NodeBody::Curve(c) = &node.body {
                for (idx, _) in c.points.iter().enumerate() {
                    raw.push((
                        LENS_HANDLE_2D_POINT,
                        idx as u32,
                        format!("Point {}", idx + 1),
                        LensFlashAction::SelectCurveBreakpoint { point_index: idx },
                    ));
                }
            } else {
                append_param_flash_targets(&node.body, node_id, &mut raw);
            }
        }
        LensKind::BodeEq
        | LensKind::Oscilloscope
        | LensKind::TransferGr
        | LensKind::SpaceTapModal
        | LensKind::TransformDiff => {
            if matches!(node.body, NodeBody::Filter(_) | NodeBody::Drive(_)) {
                if let Some(cadence_core::graph::ValueScale::Choice(choices)) = node
                    .body
                    .param_spec(cadence_core::graph::ParamId(0))
                    .map(|s| s.scale)
                {
                    let count = choices.len();
                    for (m_idx, &lbl) in choices.iter().enumerate() {
                        raw.push((
                            LENS_HANDLE_FILTER_MODE,
                            m_idx as u32,
                            lbl.to_string(),
                            LensFlashAction::SetDiscreteMode {
                                node: node_id,
                                mode_index: m_idx,
                                mode_count: count,
                            },
                        ));
                    }
                }
            }
            append_param_flash_targets(&node.body, node_id, &mut raw);
        }
    }

    let label_refs: Vec<&str> = raw.iter().map(|(_, _, l, _)| l.as_str()).collect();
    let tags = allocate_flash_tags(&label_refs, true);
    let mut targets: Vec<LensFlashTarget> = raw
        .into_iter()
        .zip(tags)
        .map(
            |((target_kind, target_index, label, action), tag)| LensFlashTarget {
                tag,
                target_kind,
                target_index,
                label,
                action,
            },
        )
        .collect();

    // Always append `1..4` Corner Moon quick-jump badges.
    for (idx, corner) in MoonCorner::ALL.into_iter().enumerate() {
        targets.push(LensFlashTarget {
            tag: (idx + 1).to_string(),
            target_kind: LENS_HANDLE_CORNER_MOON,
            target_index: idx as u32,
            label: format!("{} · {}", corner.short_label(), corner.title()),
            action: LensFlashAction::FocusCornerMoon(corner),
        });
    }

    targets
}

fn append_param_flash_targets(
    body: &NodeBody,
    _node_id: NodeId,
    raw: &mut Vec<(u16, u32, String, LensFlashAction)>,
) {
    for (idx, spec) in body.param_specs().iter().enumerate() {
        raw.push((
            LENS_HANDLE_PARAM_ROW,
            idx as u32,
            spec.name.to_string(),
            LensFlashAction::SelectParam { param_index: idx },
        ));
    }
}

/// Project `LensView.flash_badges` when `lens.flash_open` is active.
pub fn build_lens_flash_badges(
    project: &Project,
    active_section: NodeId,
    lens: &LensController,
    node_id: NodeId,
) -> Vec<LensFlashBadgeView> {
    if !lens.flash_open {
        return Vec::new();
    }
    collect_lens_flash_targets(project, active_section, lens, node_id)
        .into_iter()
        .map(|t| {
            let prefix_matched = lens
                .flash_prefix
                .is_some_and(|p| t.tag.len() > 1 && t.tag.starts_with(p));
            LensFlashBadgeView {
                tag: t.tag,
                target_kind: t.target_kind,
                target_index: t.target_index,
                label: t.label,
                prefix_matched,
            }
        })
        .collect()
}

/// Handle a key event while `lens.flash_open` is active inside an Option A Lens.
pub fn handle_lens_flash_key(
    lens: &mut LensController,
    key: KeyEvent,
    project: &Project,
    active_section: NodeId,
    node_id: NodeId,
) -> LensKeyOutcome {
    if matches!(key.code, KeyCode::Esc | KeyCode::Backspace) {
        lens.close_flash();
        return LensKeyOutcome::Consumed;
    }

    let KeyCode::Char(ch) = key.code else {
        lens.close_flash();
        return LensKeyOutcome::Consumed;
    };

    if matches!(ch, '1' | '2' | '3' | '4') && lens.flash_prefix.is_none() {
        lens.close_flash();
        if let Some(corner) = MoonCorner::from_alt_digit(ch) {
            return LensKeyOutcome::FocusCornerMoon(corner);
        }
        return LensKeyOutcome::Consumed;
    }

    let lower = ch.to_ascii_lowercase();
    let shifted = ch.is_ascii_uppercase() || key.modifiers.contains(KeyModifiers::SHIFT);

    if lower == 'f' && !shifted && lens.flash_prefix.is_none() {
        lens.close_flash();
        return LensKeyOutcome::Consumed;
    }

    let targets = collect_lens_flash_targets(project, active_section, lens, node_id);
    if let Some(prefix) = lens.flash_prefix {
        let full_tag = format!("{prefix}{lower}");
        let dive = lens.flash_dive || shifted;
        lens.close_flash();
        if let Some(found) = targets.into_iter().find(|t| t.tag == full_tag) {
            return execute_flash_target(lens, found, dive, project);
        }
        return LensKeyOutcome::Consumed;
    }

    if targets
        .iter()
        .any(|t| t.tag.len() == 2 && t.tag.starts_with(lower))
    {
        lens.flash_prefix = Some(lower);
        lens.flash_dive = shifted;
        return LensKeyOutcome::Consumed;
    }

    let single_tag = lower.to_string();
    lens.close_flash();
    if let Some(found) = targets.into_iter().find(|t| t.tag == single_tag) {
        return execute_flash_target(lens, found, shifted, project);
    }
    LensKeyOutcome::Consumed
}

fn execute_flash_target(
    lens: &mut LensController,
    target: LensFlashTarget,
    dive: bool,
    project: &Project,
) -> LensKeyOutcome {
    match target.action {
        LensFlashAction::SelectMixSlot {
            slot_index,
            dive_node,
        } => {
            lens.selected_send = slot_index;
            if dive {
                if let Some(nid) = dive_node {
                    return LensKeyOutcome::DiveLens(nid);
                }
            }
            LensKeyOutcome::StatusToast(format!("Focused {}", target.label))
        }
        LensFlashAction::FocusDestinationBus(dest_id) => LensKeyOutcome::DiveLens(dest_id),
        LensFlashAction::SelectSplitZone {
            zone_index,
            dive_node,
        } => {
            lens.selected_zone = zone_index;
            if dive {
                if let Some(nid) = dive_node {
                    return LensKeyOutcome::DiveLens(nid);
                }
            }
            LensKeyOutcome::StatusToast(format!("Focused {}", target.label))
        }
        LensFlashAction::SelectMacroTarget {
            target_index,
            dive_node,
        } => {
            lens.selected_send = target_index;
            if dive {
                if let Some(nid) = dive_node {
                    return LensKeyOutcome::DiveLens(nid);
                }
            }
            LensKeyOutcome::StatusToast(format!("Focused {}", target.label))
        }
        LensFlashAction::FocusPhraseSpan {
            start_tick,
            primary_midi,
            ..
        } => {
            lens.phrase_cursor_tick = start_tick;
            lens.phrase_cursor_midi = primary_midi;
            LensKeyOutcome::StatusToast(format!("Focused {}", target.label))
        }
        LensFlashAction::SelectOrbitPart {
            part_index,
            part_node,
        } => {
            lens.orbit_selected_part = part_index;
            if dive {
                return LensKeyOutcome::DiveLens(part_node);
            }
            LensKeyOutcome::StatusToast(format!("Focused {}", target.label))
        }
        LensFlashAction::ActivateStandbyPart {
            section_id,
            part_node,
        } => {
            if dive {
                return LensKeyOutcome::DiveLens(part_node);
            }
            // Activate standby part in the section via `Activate` wire or removing `Suppress` delta!
            if let Some(NodeBody::Section(sec)) = project.graph.node(section_id).map(|n| &n.body) {
                if sec
                    .deltas
                    .iter()
                    .any(|d| *d == SectionDelta::suppress(part_node))
                {
                    return LensKeyOutcome::DispatchAction(Action::SetSectionDelta {
                        section: section_id,
                        delta: SectionDelta::suppress(part_node),
                        remove: true,
                    });
                }
            }
            LensKeyOutcome::DispatchAction(Action::ConnectWire {
                from: (section_id, cadence_core::graph::OutPort::Activate),
                to: (part_node, InPort::ScoreActivate),
                payload: cadence_core::graph::WirePayload::Activate,
            })
        }
        LensFlashAction::SelectWaveformSlice { slice_index } => {
            lens.selected_slice = slice_index;
            LensKeyOutcome::StatusToast(format!("Selected {}", target.label))
        }
        LensFlashAction::ToggleSamplerLoop {
            node,
            sample_start,
            sample_end,
            next_mode,
            loop_start,
            loop_end,
            loop_xfade_ms,
        } => LensKeyOutcome::DispatchAction(Action::SetSamplerRegion {
            node,
            sample_start,
            sample_end,
            loop_mode: next_mode,
            loop_start,
            loop_end: if loop_end == 0 && sample_end > 0 {
                sample_end
            } else {
                loop_end
            },
            loop_xfade_ms,
        }),
        LensFlashAction::ToggleZeroSnap => {
            let on = lens.toggle_zero_snap();
            LensKeyOutcome::StatusToast(if on {
                "Zero-Snap: ON".into()
            } else {
                "Zero-Snap: OFF".into()
            })
        }
        LensFlashAction::SelectCurveBreakpoint { point_index } => {
            lens.selected_breakpoint = point_index;
            LensKeyOutcome::StatusToast(format!("Selected {}", target.label))
        }
        LensFlashAction::SelectParam { param_index } => {
            lens.selected_param = param_index;
            LensKeyOutcome::StatusToast(format!("Focused {}", target.label))
        }
        LensFlashAction::SetDiscreteMode {
            node,
            mode_index,
            mode_count,
        } => {
            let pid = match project.graph.node(node).map(|n| &n.body) {
                Some(NodeBody::Filter(_)) => cadence_core::graph::ParamId(0),
                Some(NodeBody::Drive(_)) => cadence_core::graph::ParamId(0),
                _ => return LensKeyOutcome::Consumed,
            };
            let denom = mode_count.saturating_sub(1).max(1) as f32;
            let norm = (mode_index as f32 / denom).clamp(0.0, 1.0);
            LensKeyOutcome::DispatchAction(Action::SetParam {
                target: cadence_core::graph::ParamTarget::node(node, pid),
                value: crate::action::ParamValueInput::Norm(norm),
            })
        }
        LensFlashAction::SelectEuclidStep { step_index } => {
            LensKeyOutcome::StatusToast(format!("Step {}", step_index + 1))
        }
        LensFlashAction::FocusCornerMoon(corner) => LensKeyOutcome::FocusCornerMoon(corner),
    }
}
