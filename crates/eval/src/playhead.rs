//! Observational playback coordinates for retained authored material.
//!
//! These are clocks of active uses, including rests, rather than a reconstruction
//! from note-on events. The UI supplies the engine's observed position; this module
//! never extrapolates wall time, moves an edit cursor, or changes authored data.
use cadence_model::material::{
    Audition, Id, Override, Project, MAX_GLOBAL_MODULATIONS, MAX_LANES, MAX_NODES, MAX_PLACEMENTS,
};
use cadence_sound::mixer::{EffectKind, LiveFlags};
use cadence_playback::timeline::Segment;
use anyhow::{ensure, Context, Result};
use std::collections::{HashMap, HashSet, VecDeque};

mod clocks;
use clocks::ClockMap;
pub use clocks::SourcePass;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlaybackClock {
    Song {
        step: f64,
    },
    /// Solo audition root and finite loop length. Arrangement uses
    /// and song-global modulations are not active in this clock domain.
    Audition {
        node: Id,
        step: f64,
        length: usize,
    },
    /// Transport is past a continuing or stopped song end: no arrangement uses wrap.
    PastEnd,
}

/// Optional live performance context layered onto node playback projection.
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveProjection<'a> {
    pub transport_step: u64,
    pub segment: Option<Segment>,
    pub active: &'a [Override],
    pub live_values: &'a [(cadence_model::params::ParamRef, f32)],
    pub audition: Option<Audition>,
}

impl<'a> LiveProjection<'a> {
    /// Capture overrides and parameter rides from the same performance and transport step.
    pub fn at(performance: &'a cadence_model::live::Performance, transport_step: u64) -> Self {
        Self {
            transport_step,
            segment: Some(performance.timeline().segment_at(transport_step)),
            active: performance.active(),
            live_values: performance.live_values(),
            audition: performance.audition,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackScope {
    Definition,
    Placement(Id),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaybackRequest {
    pub node: Id,
    pub scope: PlaybackScope,
    pub preferred_placement: Option<Id>,
    pub clock: PlaybackClock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackUse {
    Placement,
    /// Active live lane override playing a node by value.
    Override,
    Modulation,
    Audition,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaybackMarker {
    /// Wrapped source/editor coordinate, suitable for plotting at ordinary sizes.
    pub position: f64,
    /// Exact integer coordinate, retained for very long derived periods and labels.
    pub step: usize,
    pub fraction: f64,
    /// Unwrapped clock before the selected source's own period is applied.
    pub source_time: f64,
    /// Zero-based source pass; negative offsets may produce negative passes.
    pub cycle: i64,
    pub lane: Option<Id>,
    pub placement: Option<Id>,
    pub modulation: Option<Id>,
    pub effect: Option<Id>,
    pub kind: PlaybackUse,
    pub preferred: bool,
    /// The placement replaces its source note at this position. Its underlying
    /// clock still progresses, but this badge prevents implying an unmodified use.
    pub local_exception: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatternPlayback {
    /// Literal editors use stored length; derivations use their full repeat period.
    pub period: usize,
    /// Preferred active placement first, then other active uses in authored order.
    /// Coincident markers retain separate provenance rather than hiding uses.
    pub markers: Vec<PlaybackMarker>,
}

/// Project the observed transport into one selected authored node/editor.
///
/// Propagates incoming placement/override/modulation clocks through temporal
/// transform operators (`Shift`, `Reverse`, `TimeScale`, `Concat`, `Every`) to
/// match their evaluation semantics.
pub fn pattern_playback(
    project: &Project,
    flags: &LiveFlags,
    request: PlaybackRequest,
) -> Result<PatternPlayback> {
    pattern_playback_live(project, flags, LiveProjection::default(), request)
}

/// Project observed transport plus active live overrides and layered audition
/// into one selected authored node/editor.
pub fn pattern_playback_live(
    project: &Project,
    flags: &LiveFlags,
    live: LiveProjection<'_>,
    request: PlaybackRequest,
) -> Result<PatternPlayback> {
    ensure!(
        project.nodes.len() <= MAX_NODES
            && project.lanes.len() <= MAX_LANES
            && project
                .lanes
                .iter()
                .map(|l| l.placements.len())
                .sum::<usize>()
                <= MAX_PLACEMENTS
            && project.modulations.len() <= MAX_GLOBAL_MODULATIONS,
        "Playback projection exceeds authoring bounds"
    );
    let period = match request.scope {
        PlaybackScope::Definition => project.editor_period(request.node)?,
        PlaybackScope::Placement(id) => {
            let block = project.block(id, None).context("Placement missing")?;
            let placement = block.as_play().context("Placement missing")?;
            ensure!(
                placement.node == request.node,
                "Local editor node does not match its placement"
            );
            ensure!(
                placement.length_steps > 0,
                "Placement length must be positive"
            );
            placement.length_steps as usize
        }
    };
    let mut result = PatternPlayback {
        period,
        markers: Vec::new(),
    };
    let clocks = ClockMap::new(project, request.node, live.live_values);
    let mut projected = Vec::with_capacity(4);
    match request.clock {
        PlaybackClock::Audition { node, step, length } => {
            ensure!(
                step.is_finite() && step >= 0.0,
                "Invalid observed audition position"
            );
            ensure!(
                length > 0 && length <= cadence_music::tempo::MAX_SONG_STEPS,
                "Invalid audition length"
            );
            project.node(node).context("Audition node missing")?;
            if request.scope == PlaybackScope::Definition && clocks.reads(node) {
                let time = step.rem_euclid(length as f64);
                clocks.positions(node, time, None, None, &mut projected)?;
                for &pt in &projected {
                    result
                        .markers
                        .push(marker(pt, period, PlaybackUse::Audition));
                }
            }
        }
        PlaybackClock::Song { .. } | PlaybackClock::PastEnd => {
            let (song_time, sub_frac) = match request.clock {
                PlaybackClock::Song { step } => {
                    ensure!(
                        step.is_finite() && step >= 0.0,
                        "Invalid observed song position"
                    );
                    let frac = step - step.floor();
                    (
                        Some(step.rem_euclid(project.arrangement_steps() as f64)),
                        frac,
                    )
                }
                PlaybackClock::PastEnd => (None, 0.0),
                PlaybackClock::Audition { .. } => unreachable!(),
            };
            let sheets = project.sheets();
            for lane in &project.lanes {
                if !flags.lane_enabled(lane.id) {
                    continue;
                }
                if let Some(ov) = live.active.iter().find(|a| a.lane == lane.id) {
                    if request.scope == PlaybackScope::Definition
                        && project.node(ov.entry.node).is_some()
                    {
                        if let Some(pattern_time) =
                            ov.pattern_time_in(project, live.transport_step, live.segment)
                        {
                            let pt = pattern_time as f64 + sub_frac;
                            if clocks.reads(ov.entry.node) {
                                let at = song_time.map(|st| st.floor() as u64);
                                let scope = at.and_then(|s| project.override_scope_at(s));
                                clocks.positions(ov.entry.node, pt, at, scope, &mut projected)?;
                                for &clock in &projected {
                                    let mut point = marker(clock, period, PlaybackUse::Override);
                                    point.lane = Some(lane.id);
                                    result.markers.push(point);
                                }
                            }
                        }
                    }
                    continue;
                }
                let Some(time) = song_time else {
                    continue;
                };
                for played in sheets.lane(lane.id) {
                    let Some(place) = played.as_play() else {
                        continue;
                    };
                    if time < f64::from(played.from) || time >= f64::from(played.until) {
                        continue;
                    }
                    if matches!(request.scope, PlaybackScope::Placement(id) if id != place.id) {
                        continue;
                    }
                    project.node(place.node).context("Placement node missing")?;
                    let local_time = time - f64::from(place.start_step);
                    let pattern_time = place.pattern_time(time.floor() as i64) as f64 + sub_frac;
                    let local_exception = place
                        .exceptions
                        .iter()
                        .any(|o| f64::from(o.step) == local_time.floor());
                    let mut add_use = |kind, clock| {
                        let mut point = marker(clock, period, kind);
                        point.lane = Some(lane.id);
                        point.placement = Some(place.id);
                        point.preferred = request.preferred_placement == Some(place.id)
                            || matches!(request.scope, PlaybackScope::Placement(_));
                        point.local_exception = local_exception;
                        result.markers.push(point);
                    };
                    if matches!(request.scope, PlaybackScope::Placement(_)) {
                        add_use(PlaybackUse::Placement, local_time);
                    } else if clocks.reads(place.node) {
                        let at_step = time.floor() as u64;
                        let scope = project.override_scope_for(project.conductor_owner(
                            at_step,
                            place.context,
                            played.instance,
                        ));
                        clocks.positions(
                            place.node,
                            pattern_time,
                            Some(at_step),
                            scope,
                            &mut projected,
                        )?;
                        for &clock in &projected {
                            add_use(PlaybackUse::Placement, clock);
                        }
                    }
                }
            }
            if request.scope == PlaybackScope::Definition {
                if let Some(aud) = live
                    .audition
                    .filter(|a| !a.solo && live.transport_step >= a.anchor)
                {
                    if clocks.reads(aud.node) {
                        let aud_time =
                            ((live.transport_step - aud.anchor) % aud.length.max(1) as u64) as f64
                                + sub_frac;
                        clocks.positions(aud.node, aud_time, None, None, &mut projected)?;
                        for &clock in &projected {
                            result
                                .markers
                                .push(marker(clock, period, PlaybackUse::Audition));
                        }
                    }
                }
                if let Some(time) = song_time {
                    let at_step = Some(time.floor() as u64);
                    let at_scope = at_step.and_then(|s| project.override_scope_at(s));
                    if let Some((harmony_node, h_step)) = project.harmony_at(time.floor() as u64) {
                        if clocks.reads(harmony_node) {
                            let h_time = h_step as f64 + (time - time.floor());
                            clocks.positions(
                                harmony_node,
                                h_time,
                                at_step,
                                at_scope,
                                &mut projected,
                            )?;
                            for &clock in &projected {
                                result
                                    .markers
                                    .push(marker(clock, period, PlaybackUse::Modulation));
                            }
                        }
                    }
                    for modulation in &project.modulations {
                        if clocks.reads(modulation.node) {
                            clocks.positions(
                                modulation.node,
                                time,
                                at_step,
                                at_scope,
                                &mut projected,
                            )?;
                            for &clock in &projected {
                                let mut point = marker(clock, period, PlaybackUse::Modulation);
                                point.modulation = Some(modulation.id);
                                result.markers.push(point);
                            }
                        }
                    }
                    for dev in project.all_effects() {
                        if let EffectKind::Filter(patch) = dev.kind {
                            if let Some(env_pat) = patch.env_node_id {
                                if clocks.reads(env_pat) {
                                    clocks.positions(
                                        env_pat,
                                        time,
                                        at_step,
                                        at_scope,
                                        &mut projected,
                                    )?;
                                    for &clock in &projected {
                                        let mut point =
                                            marker(clock, period, PlaybackUse::Modulation);
                                        point.effect = Some(dev.id);
                                        result.markers.push(point);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Stable ordering retains authored lane/use order among equal priorities.
    result.markers.sort_by_key(|point| !point.preferred);
    Ok(result)
}

/// Reverse dependency traversal visits each node once, including shared DAG branches.
/// Returns `selected` plus every derived node that transitively consumes it.
pub fn consuming_nodes(project: &Project, selected: Id) -> HashSet<Id> {
    let mut consumers: HashMap<Id, Vec<Id>> = HashMap::new();
    for node in &project.nodes {
        for source in node.body.source_ids() {
            consumers.entry(source).or_default().push(node.id);
        }
    }
    for section in &project.sections {
        for &(target, replacement) in &section.node_overrides {
            consumers.entry(replacement).or_default().push(target);
        }
    }
    for instance in &project.instances {
        for &(target, replacement) in &instance.node_overrides {
            consumers.entry(replacement).or_default().push(target);
        }
    }
    let mut roots = HashSet::from([selected]);
    let mut pending = VecDeque::from([selected]);
    while let Some(source) = pending.pop_front() {
        if let Some(parents) = consumers.get(&source) {
            for &parent in parents {
                if roots.insert(parent) {
                    pending.push_back(parent);
                }
            }
        }
    }
    roots
}

fn marker(time: f64, period: usize, kind: PlaybackUse) -> PlaybackMarker {
    let integer = time.floor() as i128;
    let fraction = time - time.floor();
    let step = integer.rem_euclid(period as i128) as usize;
    PlaybackMarker {
        position: step as f64 + fraction,
        step,
        fraction,
        source_time: time,
        cycle: integer.div_euclid(period as i128) as i64,
        lane: None,
        placement: None,
        modulation: None,
        effect: None,
        kind,
        preferred: false,
        local_exception: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadence_model::material::{Launchable, Modulation, Node, NodeBody, TransformOp};
    use cadence_sound::control::InstrumentParam;
    use cadence_model::params::ParamRef;

    #[test]
    fn playback_accepts_over_32_modulations_projects_temporal_ops_and_substep_overrides() {
        let mut project = Project::demo();
        let flags = LiveFlags::default();
        // Add 40 global modulations across Rack module/cable params.
        let val_node = project.nodes[6].id;
        let mut next_id = project.max_id() + 1;
        let targets: Vec<(Id, InstrumentParam)> = project
            .voice_racks()
            .flat_map(|rack| {
                let rack_id = rack.id;
                rack.voice_patch()
                    .into_iter()
                    .flat_map(move |voice| voice.zones().iter())
                    .flat_map(move |z| {
                        let z_id = z.id();
                        let mod_targets = z.modules().iter().flat_map(move |m| {
                            let m_id = m.id;
                            m.kind
                                .tag()
                                .params()
                                .iter()
                                .copied()
                                .filter(|p| p.is_automatable())
                                .map(move |param| {
                                    (
                                        rack_id,
                                        InstrumentParam::Module {
                                            zone: z_id,
                                            module: m_id,
                                            param,
                                        },
                                    )
                                })
                        });
                        let cable_targets = z.cables().iter().map(move |c| {
                            (
                                rack_id,
                                InstrumentParam::Cable {
                                    zone: z_id,
                                    cable: c.id,
                                },
                            )
                        });
                        mod_targets.chain(cable_targets)
                    })
            })
            .collect();
        for (rack_id, parameter) in targets {
            if project.modulations.len() >= 40 {
                break;
            }
            let target = ParamRef::from_voice(rack_id, parameter);
            if project.modulations.iter().any(|m| m.target == target) {
                continue;
            }
            project.modulations.push(Modulation {
                id: next_id,
                name: format!("Mod {next_id}"),
                target,
                node: val_node,
            });
            next_id += 1;
        }
        assert!(project.modulations.len() >= 40);
        project.validate().unwrap();

        let res = pattern_playback(
            &project,
            &flags,
            PlaybackRequest {
                node: 1,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 4.5 },
            },
        )
        .unwrap();
        assert_eq!(res.markers.len(), 1);

        // Temporal Shift/Reverse/TimeScale project exact transformed coordinates into source.
        let shift_id = next_id;
        next_id += 1;
        project.nodes.push(Node::named(
            shift_id,
            "ShiftedMotif",
            NodeBody::Apply {
                op: TransformOp::Shift { steps: 2 },
                bypassed: false,
                main: 1,
                side: Vec::new(),
            },
        ));
        let bypassed_shift_id = next_id;
        next_id += 1;
        project.nodes.push(Node::named(
            bypassed_shift_id,
            "BypassedShift",
            NodeBody::Apply {
                op: TransformOp::Shift { steps: 2 },
                bypassed: true,
                main: 1,
                side: Vec::new(),
            },
        ));
        let rev_id = next_id;
        next_id += 1;
        project.nodes.push(Node::named(
            rev_id,
            "ReversedMotif",
            NodeBody::Apply {
                op: TransformOp::Reverse,
                bypassed: false,
                main: 1,
                side: Vec::new(),
            },
        ));
        let fast_id = next_id;
        project.nodes.push(Node::named(
            fast_id,
            "DoubleMotif",
            NodeBody::Apply {
                op: TransformOp::TimeScale { num: 2, den: 1 },
                bypassed: false,
                main: 1,
                side: Vec::new(),
            },
        ));

        project.lanes[0].placements[0].node = shift_id;
        let shifted = pattern_playback(
            &project,
            &flags,
            PlaybackRequest {
                node: 1,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 4.25 },
            },
        )
        .unwrap();
        assert!((shifted.markers[0].position - 2.25).abs() < 1e-6);

        // Bypassed Shift passes the clock straight through to source without shifting.
        project.lanes[0].placements[0].node = bypassed_shift_id;
        let bypassed = pattern_playback(
            &project,
            &flags,
            PlaybackRequest {
                node: 1,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 4.25 },
            },
        )
        .unwrap();
        assert!((bypassed.markers[0].position - 4.25).abs() < 1e-6);

        project.lanes[0].placements[0].node = rev_id;
        let reversed = pattern_playback(
            &project,
            &flags,
            PlaybackRequest {
                node: 1,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 0.25 },
            },
        )
        .unwrap();
        // Reversing 5-step Motif at step 0.25 plays source step 4 (4.25)!
        assert!((reversed.markers[0].position - 4.25).abs() < 1e-6);

        project.lanes[0].placements[0].node = fast_id;
        let doubled = pattern_playback(
            &project,
            &flags,
            PlaybackRequest {
                node: 1,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 1.25 },
            },
        )
        .unwrap();
        assert!((doubled.markers[0].position - 2.5).abs() < 1e-6);

        // Live Override preserves fractional sub-step playhead.
        project.lanes[0].placements[0].node = 1;
        let active = [Override {
            lane: 1,
            entry: Launchable::new(1),
            anchor: 0,
        }];
        let ov_proj = pattern_playback_live(
            &project,
            &flags,
            LiveProjection {
                transport_step: 6,
                segment: None,
                active: &active,
                live_values: &[],
                audition: None,
            },
            PlaybackRequest {
                node: 1,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 6.375 },
            },
        )
        .unwrap();
        assert_eq!(ov_proj.markers.len(), 1);
        assert_eq!(ov_proj.markers[0].kind, PlaybackUse::Override);
        assert!((ov_proj.markers[0].fraction - 0.375).abs() < 1e-6);
    }

    #[test]
    fn filter_env_pattern_projects_modulation_markers_for_direct_and_derived_sources() {
        use cadence_sound::mixer::{EffectDevice, EffectKind};

        let mut project = Project::demo();
        let mut flags = LiveFlags::default();
        let mut next_id = project.max_id() + 1;

        // Add an unplaced Rhythm node and a double-speed derived TimeScale node.
        let base_rhythm_id = next_id;
        next_id += 1;
        project.nodes.push(Node::named(
            base_rhythm_id,
            "FilterTrigBase",
            NodeBody::Rhythm {
                steps: (0..16).map(|i| i % 4 == 0).collect(),
            },
        ));
        let fast_rhythm_id = next_id;
        next_id += 1;
        project.nodes.push(Node::named(
            fast_rhythm_id,
            "FilterTrigFast",
            NodeBody::Apply {
                op: TransformOp::TimeScale { num: 2, den: 1 },
                bypassed: false,
                main: base_rhythm_id,
                side: Vec::new(),
            },
        ));

        // Attach channel Filter driven by direct node and Master Filter driven by derived node.
        let ch_filter_id = next_id;
        next_id += 1;
        let mut ch_filter = EffectDevice::filter(ch_filter_id);
        if let EffectKind::Filter(ref mut fp) = ch_filter.kind {
            fp.env_node_id = Some(base_rhythm_id);
        }
        project.racks[0].chain.push(ch_filter);

        let master_filter_id = next_id;
        let mut master_filter = EffectDevice::filter(master_filter_id);
        if let EffectKind::Filter(ref mut fp) = master_filter.kind {
            fp.env_node_id = Some(fast_rhythm_id);
        }
        project.master.chain.push(master_filter);
        project.validate().unwrap();

        // Mute all lanes to verify Filter envelope clock follows song time independently of lanes.
        for lane in &project.lanes {
            flags.set_lane_muted(lane.id, true);
        }

        // Direct node is consumed both directly by channel filter (step 3.25) and via 2x TimeScale
        // by master filter (step 6.5).
        let base_res = pattern_playback(
            &project,
            &flags,
            PlaybackRequest {
                node: base_rhythm_id,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 3.25 },
            },
        )
        .unwrap();
        assert_eq!(base_res.markers.len(), 2);
        assert!(base_res
            .markers
            .iter()
            .all(|m| m.kind == PlaybackUse::Modulation));
        let ch_marker = base_res
            .markers
            .iter()
            .find(|m| m.effect == Some(ch_filter_id))
            .expect("channel filter marker");
        assert!((ch_marker.position - 3.25).abs() < 1e-6);
        let master_marker = base_res
            .markers
            .iter()
            .find(|m| m.effect == Some(master_filter_id))
            .expect("master filter derived marker");
        assert!((master_marker.position - 6.5).abs() < 1e-6);

        // PastEnd emits zero filter-envelope markers.
        let past_end = pattern_playback(
            &project,
            &flags,
            PlaybackRequest {
                node: base_rhythm_id,
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::PastEnd,
            },
        )
        .unwrap();
        assert!(past_end.markers.is_empty());
    }

    #[test]
    fn clock_map_respects_placement_context_own_vs_instance_on_pickups() {
        use cadence_model::material::{
            ContextMode, Item, Lane, Node, NodeBody, Placement, Section, SectionInstance,
        };
        use cadence_music::event::NoteEvent;
        use cadence_sound::rack::RackPatch;

        let mut p = Project::empty();
        p.bars = cadence_music::tempo::BarCount::new(4).unwrap(); // 64 steps: Verse 0..32, Chorus 32..64
        p.racks.push(cadence_sound::mixer::Rack::voice(
            10,
            "Lead",
            RackPatch::default_synth(),
        ));
        p.nodes.push(Node::named(
            1,
            "Base",
            NodeBody::Notes {
                length_steps: 8,
                events: vec![NoteEvent::degree(0, 1)],
            },
        ));
        p.nodes.push(Node::named(
            2,
            "VerseAlt",
            NodeBody::Notes {
                length_steps: 8,
                events: vec![NoteEvent::degree(0, 5)],
            },
        ));
        p.nodes.push(Node::named(
            3,
            "ChorusAlt",
            NodeBody::Notes {
                length_steps: 8,
                events: vec![NoteEvent::degree(0, 7)],
            },
        ));
        p.lanes.push(Lane::new(20, "Lead", 10));

        // Verse (0..32) overrides node 1 -> VerseAlt (2).
        let mut verse = Section::new(30, "Verse", 32);
        verse.node_overrides.push((1, 2));
        // Chorus (32..64) overrides node 1 -> ChorusAlt (3), and has a pickup starting at -4 (song step 28, inside Verse!)
        // with ContextMode::Own so the pickup uses Chorus's override (ChorusAlt = 3), NOT Verse's (VerseAlt = 2).
        let mut chorus = Section::new(31, "Chorus", 32);
        chorus.node_overrides.push((1, 3));
        let mut pickup = Placement::in_section(90, 1, -4, 12);
        pickup.context = ContextMode::Own;
        chorus.items.push(Item::Play {
            lane: 20,
            placement: pickup,
        });
        p.sections.push(verse);
        p.sections.push(chorus);
        p.instances.push(SectionInstance::new(40, 30, 0));
        p.instances.push(SectionInstance::new(41, 31, 32));
        p.validate().unwrap();

        let flags = LiveFlags::default();
        // At song step 29 (inside Verse's span, covered by Chorus's ContextMode::Own pickup):
        let chorus_alt = pattern_playback(
            &p,
            &flags,
            PlaybackRequest {
                node: 3, // ChorusAlt
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 29.0 },
            },
        )
        .unwrap();
        let verse_alt = pattern_playback(
            &p,
            &flags,
            PlaybackRequest {
                node: 2, // VerseAlt
                scope: PlaybackScope::Definition,
                preferred_placement: None,
                clock: PlaybackClock::Song { step: 29.0 },
            },
        )
        .unwrap();
        assert_eq!(
            chorus_alt.markers.len(),
            1,
            "ContextMode::Own pickup at step 29 must follow Chorus's override (ChorusAlt)"
        );
        assert!(
            verse_alt.markers.is_empty(),
            "ContextMode::Own pickup at step 29 must not resolve Verse's override (VerseAlt)"
        );
    }
}
