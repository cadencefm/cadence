//! Composition Graph: the Graph deck's second view (`v`).
//!
//! Where the Signal Graph follows sound from parts to the master, this view follows music
//! from where it is written to where it is played. Columns run left to right: `SOURCES`,
//! one `STAGE` per level of transforms, `PARTS`, `LANES` and `INSTRUMENTS`. A cable is a
//! main input, a side input, a per-note control, a part on a lane, or a lane on an
//! instrument. Rows follow lane order, so each lane's chain reads across the deck.
use super::graph::connected_path;
use crate::{App, ChainSite};
use cadence_core::material::{Id, Lane, Pattern, Project};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompositionTarget {
    Pattern(Id),
    Part(Id),
    Lane(Id),
    Instrument(Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositionEdgeKind {
    /// What a transform passes through, or the pattern a part plays.
    Main,
    /// A side input: a harmony, a mask, a velocity curve, an alternative.
    Side,
    /// A per-note control curve on a part.
    Control,
    /// A part placed on a lane, or launchable from it.
    Placed,
    /// An instrument that a lane's parts play.
    Sound,
}

#[derive(Clone, Debug)]
pub struct CompositionNode {
    pub target: CompositionTarget,
    pub name: String,
    pub badge: String,
    pub detail: String,
    pub color_index: usize,
    /// True while the node is part of what is sounding at the playhead.
    pub sounding: bool,
    /// True for material that nothing reads and for parts on no lane.
    pub unused: bool,
    pub selected: bool,
    pub in_path: bool,
}

#[derive(Clone, Debug)]
pub struct CompositionColumn {
    pub title: String,
    pub nodes: Vec<CompositionNode>,
}

#[derive(Clone, Copy, Debug)]
pub struct CompositionEdge {
    pub from_col: usize,
    pub from_row: usize,
    pub to_col: usize,
    pub to_row: usize,
    pub kind: CompositionEdgeKind,
    pub highlighted: bool,
    pub color_index: usize,
}

#[derive(Clone, Debug)]
pub struct CompositionDeckView {
    pub columns: Vec<CompositionColumn>,
    pub edges: Vec<CompositionEdge>,
    pub selected_col: usize,
    pub selected_row: usize,
    pub selected_summary: String,
}

/// The parts a lane places, in time order, followed by the ones it can only launch.
fn lane_parts(lane: &Lane) -> Vec<Id> {
    let mut placed: Vec<_> = lane.placements.iter().collect();
    placed.sort_by_key(|placement| placement.start_step);
    let mut parts = Vec::new();
    for part in placed
        .into_iter()
        .map(|placement| placement.part)
        .chain(lane.parts.iter().map(|entry| entry.part))
    {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts
}

/// How many transforms deep a pattern sits: 0 for a source, otherwise one more than its
/// deepest input, so every cable runs left to right.
fn stage(project: &Project, id: Id, memo: &mut HashMap<Id, usize>, guard: &mut Vec<Id>) -> usize {
    if let Some(&known) = memo.get(&id) {
        return known;
    }
    if guard.contains(&id) {
        return 0;
    }
    guard.push(id);
    let depth = project.pattern(id).map_or(0, |pattern| {
        pattern
            .kind
            .sources()
            .into_iter()
            .map(|source| stage(project, source, memo, guard) + 1)
            .max()
            .unwrap_or(0)
    });
    guard.pop();
    memo.insert(id, depth);
    depth
}

/// The part sounding on each lane at `step`: its live override, otherwise its placement.
fn sounding_parts(app: &App, step: u64) -> Vec<(Id, Id)> {
    app.project()
        .lanes
        .iter()
        .filter_map(|lane| {
            let part = app
                .live
                .lane_state(lane.id)
                .map(|state| state.part.part)
                .or_else(|| {
                    lane.placements
                        .iter()
                        .find(|placement| {
                            (u64::from(placement.start_step)
                                ..u64::from(placement.start_step)
                                    + u64::from(placement.length_steps))
                                .contains(&step)
                        })
                        .map(|placement| placement.part)
                })?;
            Some((lane.id, part))
        })
        .collect()
}

impl App {
    /// The Composition Graph's columns: sources, one column per stage of transforms, parts,
    /// lanes and instruments. Rows follow lane order; what no lane reaches comes last.
    pub(crate) fn composition_columns(&self) -> Vec<Vec<CompositionTarget>> {
        let project = self.project();
        let mut memo = HashMap::new();
        let stages = project
            .patterns
            .iter()
            .map(|pattern| stage(project, pattern.id, &mut memo, &mut Vec::new()))
            .max()
            .unwrap_or(0);
        let mut patterns: Vec<Vec<CompositionTarget>> = vec![Vec::new(); stages + 1];
        let mut seen = HashSet::new();
        // Depth-first from each pattern, main input first, so a chain's rows line up.
        fn visit(
            project: &Project,
            id: Id,
            memo: &HashMap<Id, usize>,
            seen: &mut HashSet<Id>,
            out: &mut [Vec<CompositionTarget>],
        ) {
            if !seen.insert(id) {
                return;
            }
            let Some(pattern) = project.pattern(id) else {
                return;
            };
            out[memo.get(&id).copied().unwrap_or(0)].push(CompositionTarget::Pattern(id));
            for source in pattern.kind.sources() {
                visit(project, source, memo, seen, out);
            }
        }
        let mut parts = Vec::new();
        let mut instruments = Vec::new();
        let reach_part = |part_id: Id,
                          parts: &mut Vec<CompositionTarget>,
                          instruments: &mut Vec<CompositionTarget>,
                          seen: &mut HashSet<Id>,
                          patterns: &mut [Vec<CompositionTarget>]| {
            let target = CompositionTarget::Part(part_id);
            if parts.contains(&target) {
                return;
            }
            let Some(part) = project.part(part_id) else {
                return;
            };
            parts.push(target);
            visit(project, part.pattern, &memo, seen, patterns);
            for link in &part.parameter_links {
                visit(project, link.pattern, &memo, seen, patterns);
            }
            let instrument = CompositionTarget::Instrument(part.instrument);
            if !instruments.contains(&instrument) {
                instruments.push(instrument);
            }
        };
        for lane in &project.lanes {
            for part in lane_parts(lane) {
                reach_part(part, &mut parts, &mut instruments, &mut seen, &mut patterns);
            }
        }
        for part in &project.parts {
            reach_part(
                part.id,
                &mut parts,
                &mut instruments,
                &mut seen,
                &mut patterns,
            );
        }
        for pattern in &project.patterns {
            visit(project, pattern.id, &memo, &mut seen, &mut patterns);
        }
        for instrument in &project.instruments {
            let target = CompositionTarget::Instrument(instrument.id);
            if !instruments.contains(&target) {
                instruments.push(target);
            }
        }
        let lanes = project
            .lanes
            .iter()
            .map(|lane| CompositionTarget::Lane(lane.id))
            .collect();
        let mut columns = patterns;
        columns.extend([parts, lanes, instruments]);
        columns
    }

    /// The node under the Composition Graph's cursor.
    pub(crate) fn selected_composition_target(&self) -> Option<CompositionTarget> {
        let columns = self.composition_columns();
        let col = self
            .view_state
            .composition_col
            .min(columns.len().saturating_sub(1));
        let rows = columns.get(col)?;
        if rows.is_empty() {
            return columns.iter().find_map(|column| column.first().copied());
        }
        Some(rows[self.view_state.composition_row.min(rows.len() - 1)])
    }

    /// Where a transform can be added above `pattern`, or the transform removed: the one
    /// thing that reads it as its main input. `Err` says why there is no single place.
    pub(crate) fn sole_reader_site(&self, pattern: Id) -> Result<ChainSite, String> {
        let project = self.project();
        let name = project
            .pattern(pattern)
            .map_or_else(|| format!("pattern {pattern}"), |p| p.name.clone());
        let mut sites: Vec<ChainSite> = project
            .parts
            .iter()
            .filter(|part| part.pattern == pattern)
            .map(|part| ChainSite::Part(part.id))
            .collect();
        sites.extend(
            project
                .patterns
                .iter()
                .filter(|reader| reader.kind.main_source() == Some(pattern))
                .map(|reader| ChainSite::Pattern(reader.id)),
        );
        match sites.as_slice() {
            [site] => Ok(*site),
            [] if project.consumers(pattern).is_empty() => Err(format!("Nothing reads {name} yet")),
            [] => Err(format!(
                "{name} is only a side input; change it from the transform that reads it"
            )),
            many => Err(format!(
                "{} things read {name}; do this from the part or the pattern that should change",
                many.len()
            )),
        }
    }

    pub(super) fn build_composition_view(&self) -> CompositionDeckView {
        let project = self.project();
        let raw_columns = self.composition_columns();
        let stages = raw_columns.len().saturating_sub(4);
        let mut titles = vec!["SOURCES".to_string()];
        titles.extend((1..=stages).map(|n| format!("STAGE {n}")));
        titles.extend(["PARTS".into(), "LANES".into(), "INSTRUMENTS".into()]);

        let mut selected_col = self
            .view_state
            .composition_col
            .min(raw_columns.len().saturating_sub(1));
        if raw_columns[selected_col].is_empty() {
            selected_col = raw_columns
                .iter()
                .position(|column| !column.is_empty())
                .unwrap_or(0);
        }
        let selected_row = self
            .view_state
            .composition_row
            .min(raw_columns[selected_col].len().saturating_sub(1));
        let selected = raw_columns[selected_col].get(selected_row).copied();

        let position: HashMap<CompositionTarget, (usize, usize)> = raw_columns
            .iter()
            .enumerate()
            .flat_map(|(col, column)| {
                column
                    .iter()
                    .enumerate()
                    .map(move |(row, &target)| (target, (col, row)))
            })
            .collect();

        let mut raw_edges: Vec<(CompositionTarget, CompositionTarget, CompositionEdgeKind)> =
            Vec::new();
        for pattern in &project.patterns {
            let to = CompositionTarget::Pattern(pattern.id);
            for (index, source) in pattern.kind.sources().into_iter().enumerate() {
                let kind = if index == 0 {
                    CompositionEdgeKind::Main
                } else {
                    CompositionEdgeKind::Side
                };
                raw_edges.push((CompositionTarget::Pattern(source), to, kind));
            }
        }
        for part in &project.parts {
            let to = CompositionTarget::Part(part.id);
            raw_edges.push((
                CompositionTarget::Pattern(part.pattern),
                to,
                CompositionEdgeKind::Main,
            ));
            for link in &part.parameter_links {
                raw_edges.push((
                    CompositionTarget::Pattern(link.pattern),
                    to,
                    CompositionEdgeKind::Control,
                ));
            }
        }
        // The song harmony reaches every part that plays degree notes and does not follow a
        // harmony of its own.
        if let Some(harmony) = project.harmony {
            for part in &project.parts {
                if project.inheritance(part.pattern).harmony
                    && project.plays_degree_notes(part.pattern)
                {
                    raw_edges.push((
                        CompositionTarget::Pattern(harmony),
                        CompositionTarget::Part(part.id),
                        CompositionEdgeKind::Side,
                    ));
                }
            }
        }
        for lane in &project.lanes {
            let to = CompositionTarget::Lane(lane.id);
            let mut instruments = Vec::new();
            for part in lane_parts(lane) {
                raw_edges.push((
                    CompositionTarget::Part(part),
                    to,
                    CompositionEdgeKind::Placed,
                ));
                if let Some(instrument) = project.part(part).map(|p| p.instrument) {
                    if !instruments.contains(&instrument) {
                        instruments.push(instrument);
                    }
                }
            }
            for instrument in instruments {
                raw_edges.push((
                    to,
                    CompositionTarget::Instrument(instrument),
                    CompositionEdgeKind::Sound,
                ));
            }
        }

        let readers = project.reader_counts();
        let colors = self.composition_colors();
        let unreached = project.lanes.len();
        let color = |target: CompositionTarget| colors.get(&target).copied().unwrap_or(unreached);
        let pairs: Vec<_> = raw_edges.iter().map(|&(from, to, _)| (from, to)).collect();
        let path = selected.map_or_else(HashSet::new, |target| connected_path(target, &pairs));

        // What is sounding at the playhead, traced back through every input.
        let mut sounding: HashSet<CompositionTarget> = HashSet::new();
        if self.transport.playing {
            for (lane, part_id) in sounding_parts(self, self.song_step_heard()) {
                let Some(part) = project.part(part_id) else {
                    continue;
                };
                sounding.insert(CompositionTarget::Lane(lane));
                sounding.insert(CompositionTarget::Instrument(part.instrument));
                let part_target = CompositionTarget::Part(part_id);
                let upstream: Vec<_> = pairs
                    .iter()
                    .copied()
                    .filter(|(_, to)| !matches!(to, CompositionTarget::Lane(_)))
                    .collect();
                let mut pending = vec![part_target];
                while let Some(current) = pending.pop() {
                    if sounding.insert(current) {
                        pending.extend(
                            upstream
                                .iter()
                                .filter(|(_, to)| *to == current)
                                .map(|(from, _)| *from),
                        );
                    }
                }
            }
        }

        let edges = raw_edges
            .iter()
            .filter_map(|&(from, to, kind)| {
                let (&(from_col, from_row), &(to_col, to_row)) =
                    (position.get(&from)?, position.get(&to)?);
                Some(CompositionEdge {
                    from_col,
                    from_row,
                    to_col,
                    to_row,
                    kind,
                    highlighted: path.contains(&from) && path.contains(&to),
                    color_index: color(from),
                })
            })
            .collect();

        let columns = raw_columns
            .iter()
            .zip(titles)
            .enumerate()
            .map(|(col, (targets, title))| CompositionColumn {
                title,
                nodes: targets
                    .iter()
                    .enumerate()
                    .map(|(row, &target)| {
                        let (name, badge, detail, unused) =
                            self.describe_composition_node(target, &readers);
                        CompositionNode {
                            target,
                            name,
                            badge,
                            detail,
                            color_index: color(target),
                            sounding: sounding.contains(&target),
                            unused,
                            selected: col == selected_col && row == selected_row,
                            in_path: path.contains(&target),
                        }
                    })
                    .collect(),
            })
            .collect();

        CompositionDeckView {
            columns,
            edges,
            selected_col,
            selected_row,
            selected_summary: selected.map_or_else(String::new, |target| {
                self.composition_summary(target, &readers)
            }),
        }
    }

    /// The colour of every node: the lane it first appears on, walking lanes top to bottom
    /// and each part's chain through all of its inputs, so a lane's chain reads as one
    /// colour across the deck. What no lane reaches takes the colour after the last lane.
    fn composition_colors(&self) -> HashMap<CompositionTarget, usize> {
        let project = self.project();
        let mut colors = HashMap::new();
        for (index, lane) in project.lanes.iter().enumerate() {
            colors.insert(CompositionTarget::Lane(lane.id), index);
            for part_id in lane_parts(lane) {
                let Some(part) = project.part(part_id) else {
                    continue;
                };
                // A part on several lanes keeps the colour of the first.
                if colors.contains_key(&CompositionTarget::Part(part_id)) {
                    continue;
                }
                colors.insert(CompositionTarget::Part(part_id), index);
                colors
                    .entry(CompositionTarget::Instrument(part.instrument))
                    .or_insert(index);
                let mut pending: Vec<Id> = vec![part.pattern];
                pending.extend(part.parameter_links.iter().map(|link| link.pattern));
                while let Some(pattern) = pending.pop() {
                    if colors.contains_key(&CompositionTarget::Pattern(pattern)) {
                        continue;
                    }
                    colors.insert(CompositionTarget::Pattern(pattern), index);
                    if let Some(found) = project.pattern(pattern) {
                        pending.extend(found.kind.sources());
                    }
                }
            }
        }
        colors
    }

    /// A node's name, badge, detail line and whether nothing uses it.
    fn describe_composition_node(
        &self,
        target: CompositionTarget,
        readers: &HashMap<Id, usize>,
    ) -> (String, String, String, bool) {
        let project = self.project();
        match target {
            CompositionTarget::Pattern(id) => {
                let Some(pattern) = project.pattern(id) else {
                    return (format!("Pattern {id}"), String::new(), String::new(), true);
                };
                let readers = readers.get(&id).copied().unwrap_or(0);
                let detail = pattern_detail(self, pattern, readers);
                (
                    pattern.name.clone(),
                    pattern.kind.label().to_uppercase(),
                    detail,
                    readers == 0,
                )
            }
            CompositionTarget::Part(id) => {
                let Some(part) = project.part(id) else {
                    return (format!("Part {id}"), String::new(), String::new(), true);
                };
                let live = project.lanes.iter().any(|lane| {
                    self.live
                        .lane_state(lane.id)
                        .is_some_and(|s| s.part.part == id)
                });
                let mut settings = Vec::new();
                if part.transpose != 0 {
                    settings.push(format!("{:+}st", part.transpose));
                }
                if (part.velocity_scale - 1.0).abs() > f32::EPSILON {
                    settings.push(format!("{:.0}%", part.velocity_scale * 100.0));
                }
                let in_use = project.part_in_use(id);
                if !in_use {
                    settings.push("on no lane".into());
                }
                (
                    part.name.clone(),
                    if live { "LIVE" } else { "PART" }.into(),
                    settings.join(" · "),
                    !in_use,
                )
            }
            CompositionTarget::Lane(id) => {
                let Some(lane) = project.lane(id) else {
                    return (format!("Lane {id}"), String::new(), String::new(), true);
                };
                let badge = if self.flags().lane_muted(id) {
                    "MUTED"
                } else {
                    "LANE"
                };
                (
                    lane.name.clone(),
                    badge.into(),
                    format!(
                        "{} placed · {} launch",
                        lane.placements.len(),
                        lane.parts.len()
                    ),
                    false,
                )
            }
            CompositionTarget::Instrument(id) => {
                let Some(instrument) = project.instrument(id) else {
                    return (
                        format!("Instrument {id}"),
                        String::new(),
                        String::new(),
                        true,
                    );
                };
                let lanes = project
                    .lanes
                    .iter()
                    .filter(|lane| project.lane_plays(lane, id))
                    .count();
                (
                    instrument.name.clone(),
                    if instrument.rack.is_kit() {
                        "KIT"
                    } else {
                        "RACK"
                    }
                    .into(),
                    match lanes {
                        0 => "no lane".into(),
                        1 => "1 lane".into(),
                        n => format!("{n} lanes"),
                    },
                    lanes == 0,
                )
            }
        }
    }

    fn composition_summary(
        &self,
        target: CompositionTarget,
        readers: &HashMap<Id, usize>,
    ) -> String {
        let project = self.project();
        let (name, _, detail, _) = self.describe_composition_node(target, readers);
        match target {
            CompositionTarget::Pattern(id) => project.pattern(id).map_or(name.clone(), |p| {
                format!(
                    "{name} · {} · {} steps",
                    p.kind.summary(),
                    self.pattern_period(id)
                )
            }),
            CompositionTarget::Part(id) => project.part(id).map_or(name.clone(), |part| {
                format!(
                    "{name} plays {} on {}",
                    project
                        .pattern(part.pattern)
                        .map_or("?", |p| p.name.as_str()),
                    project
                        .instrument(part.instrument)
                        .map_or("?", |i| i.name.as_str())
                )
            }),
            CompositionTarget::Lane(_) | CompositionTarget::Instrument(_) => {
                format!("{name} · {detail}")
            }
        }
    }
}

/// A pattern card's detail line: a transform's settings, a source's length, and how many
/// things read it when that is not one.
fn pattern_detail(app: &App, pattern: &Pattern, readers: usize) -> String {
    let settings = pattern.kind.summary();
    let label = pattern.kind.label();
    let mut detail = match settings.strip_prefix(label).map(str::trim) {
        Some(rest) if !rest.is_empty() => rest.to_string(),
        _ => format!("{} steps", app.pattern_period(pattern.id)),
    };
    let project = app.project();
    if project.harmony == Some(pattern.id) {
        detail.push_str(" · song harmony");
    }
    for section in &project.sections {
        if section.harmony == Some(pattern.id) {
            detail.push_str(&format!(" · {} harmony", section.name));
        }
    }
    match readers {
        0 => detail.push_str(" · unused"),
        1 => {}
        n => detail.push_str(&format!(" · {n} readers")),
    }
    detail
}
