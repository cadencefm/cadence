//! Composition Graph: the Graph deck's second view (`v`).
//!
//! Where the Signal Graph follows sound from parts to the master, this view follows music
//! from where it is written to where it is played. Columns run left to right: `SOURCES`,
//! one `STAGE` per level of transforms, `PARTS`, `LANES` and `INSTRUMENTS`. A cable is a
//! main input, a side input, a per-note control, a part on a lane, or a lane on an
//! instrument. Rows follow lane order, so each lane's chain reads across the deck.
use super::graph::connected_path;
use crate::{App, ChainSite};
use cadence_core::material::{Id, InstanceAt, Lane, Pattern, Project, Sheet, Sheets};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CompositionTarget {
    Pattern(Id),
    Part(Id),
    Lane(Id),
    Instrument(Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// The parts a lane plays on the song (in time order across all sheets), followed by any
/// other parts placed on its sheets or launchable from it.
fn lane_parts(project: &Project, sheets: &Sheets<'_>, lane: &Lane) -> Vec<Id> {
    let mut parts = Vec::new();
    for part in sheets
        .lane(lane.id)
        .iter()
        .filter_map(|played| played.as_play().map(|placement| placement.part))
        .chain(project.lane_parts(lane))
    {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts
}

/// Number of distinct audible placements (Song placements and Section/Instance `Play` items)
/// sounding on `lane_id` across the arrangement sheets.
fn lane_placed_count(sheets: &Sheets<'_>, lane_id: Id) -> usize {
    let mut seen = HashSet::new();
    for played in sheets.lane(lane_id) {
        let Some(placement) = played.as_play() else {
            continue;
        };
        let sheet_tag = match played.sheet {
            Sheet::Song => 0u8,
            Sheet::Section => 1,
            Sheet::Instance => 2,
        };
        seen.insert((sheet_tag, played.instance.map(|i| i.id), placement.id));
    }
    seen.len()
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

/// What is sounding on each lane at `step`: its live override, otherwise what plays on
/// the lane's sheets (`Instance > Section > Song`), along with the owning section instance
/// when the sounding block belongs to a section or instance sheet.
fn sounding_parts(app: &App, sheets: &Sheets<'_>, step: u64) -> Vec<(Id, Id, Option<InstanceAt>)> {
    let project = app.project();
    project
        .lanes
        .iter()
        .filter_map(|lane| {
            let (part, owner) = app
                .live
                .lane_state(lane.id)
                .map(|state| (state.part.part, None))
                .or_else(|| {
                    let played = sheets.at(lane.id, step)?;
                    let placement = played.as_play()?;
                    Some((placement.part, played.instance))
                })?;
            Some((lane.id, part, owner))
        })
        .collect()
}

impl App {
    /// The Composition Graph's columns: sources, one column per stage of transforms, parts,
    /// lanes and instruments. Rows follow lane order; what no lane reaches comes last.
    pub(crate) fn composition_columns(&self) -> Vec<Vec<CompositionTarget>> {
        let sheets = self.project().sheets();
        self.composition_columns_with(&sheets)
    }

    fn composition_columns_with(&self, sheets: &Sheets<'_>) -> Vec<Vec<CompositionTarget>> {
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
            for part in lane_parts(project, sheets, lane) {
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
        let sheets = project.sheets();
        let raw_columns = self.composition_columns_with(&sheets);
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
        let mut seen_edges: HashSet<(CompositionTarget, CompositionTarget, CompositionEdgeKind)> =
            HashSet::new();
        let mut push_edge =
            |from: CompositionTarget, to: CompositionTarget, kind: CompositionEdgeKind| {
                if seen_edges.insert((from, to, kind)) {
                    raw_edges.push((from, to, kind));
                }
            };
        for pattern in &project.patterns {
            let to = CompositionTarget::Pattern(pattern.id);
            for (index, source) in pattern.kind.sources().into_iter().enumerate() {
                let kind = if index == 0 {
                    CompositionEdgeKind::Main
                } else {
                    CompositionEdgeKind::Side
                };
                push_edge(CompositionTarget::Pattern(source), to, kind);
            }
        }
        for part in &project.parts {
            let to = CompositionTarget::Part(part.id);
            push_edge(
                CompositionTarget::Pattern(part.pattern),
                to,
                CompositionEdgeKind::Main,
            );
            for link in &part.parameter_links {
                push_edge(
                    CompositionTarget::Pattern(link.pattern),
                    to,
                    CompositionEdgeKind::Control,
                );
            }
        }
        // The song harmony reaches every part that plays degree notes and does not follow a
        // harmony of its own.
        if let Some(harmony) = project.harmony {
            for part in &project.parts {
                if project.inheritance(part.pattern).harmony
                    && project.plays_degree_notes(part.pattern)
                {
                    push_edge(
                        CompositionTarget::Pattern(harmony),
                        CompositionTarget::Part(part.id),
                        CompositionEdgeKind::Side,
                    );
                }
            }
        }
        // Each section harmony reaches every degree-note part played in that section's items
        // or any of its instances' overrides that inherits harmony.
        for section in &project.sections {
            let Some(harmony) = section.harmony else {
                continue;
            };
            let section_parts = section
                .items
                .iter()
                .chain(
                    project
                        .instances
                        .iter()
                        .filter(|instance| instance.section == section.id)
                        .flat_map(|instance| instance.overrides.iter()),
                )
                .filter_map(|item| item.as_play().map(|placement| placement.part));
            for part_id in section_parts {
                let Some(part) = project.part(part_id) else {
                    continue;
                };
                if project.inheritance(part.pattern).harmony
                    && project.plays_degree_notes(part.pattern)
                {
                    push_edge(
                        CompositionTarget::Pattern(harmony),
                        CompositionTarget::Part(part.id),
                        CompositionEdgeKind::Side,
                    );
                }
            }
        }
        for lane in &project.lanes {
            let to = CompositionTarget::Lane(lane.id);
            let mut instruments = Vec::new();
            for part in lane_parts(project, &sheets, lane) {
                push_edge(
                    CompositionTarget::Part(part),
                    to,
                    CompositionEdgeKind::Placed,
                );
                if let Some(instrument) = project.part(part).map(|p| p.instrument) {
                    if !instruments.contains(&instrument) {
                        instruments.push(instrument);
                    }
                }
            }
            for instrument in instruments {
                push_edge(
                    to,
                    CompositionTarget::Instrument(instrument),
                    CompositionEdgeKind::Sound,
                );
            }
        }

        let readers = project.reader_counts();
        let colors = self.composition_colors(&sheets);
        let unreached = project.lanes.len();
        let color = |target: CompositionTarget| colors.get(&target).copied().unwrap_or(unreached);
        let pairs: Vec<_> = raw_edges.iter().map(|&(from, to, _)| (from, to)).collect();
        let path = selected.map_or_else(HashSet::new, |target| connected_path(target, &pairs));

        // What is sounding at the playhead, traced back through every active input.
        let mut sounding: HashSet<CompositionTarget> = HashSet::new();
        if self.transport.playing {
            let heard = self.song_step_heard();
            for (lane, part_id, owner) in sounding_parts(self, &sheets, heard) {
                let Some(part) = project.part(part_id) else {
                    continue;
                };
                sounding.insert(CompositionTarget::Lane(lane));
                sounding.insert(CompositionTarget::Instrument(part.instrument));
                sounding.insert(CompositionTarget::Part(part_id));

                let mut pending = vec![part.pattern];
                pending.extend(part.parameter_links.iter().map(|link| link.pattern));
                if project.inheritance(part.pattern).harmony
                    && project.plays_degree_notes(part.pattern)
                {
                    if let Some((harmony, _)) = project.harmony_for(heard, owner) {
                        pending.push(harmony);
                    }
                }
                while let Some(pattern_id) = pending.pop() {
                    if sounding.insert(CompositionTarget::Pattern(pattern_id)) {
                        if let Some(pattern) = project.pattern(pattern_id) {
                            pending.extend(pattern.kind.sources());
                        }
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
                            self.describe_composition_node(target, &readers, &sheets);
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
                self.composition_summary(target, &readers, &sheets)
            }),
        }
    }

    /// The colour of every node: the lane it first appears on, walking lanes top to bottom
    /// and each part's chain through all of its inputs, so a lane's chain reads as one
    /// colour across the deck. What no lane reaches takes the colour after the last lane.
    fn composition_colors(&self, sheets: &Sheets<'_>) -> HashMap<CompositionTarget, usize> {
        let project = self.project();
        let mut colors = HashMap::new();
        for (index, lane) in project.lanes.iter().enumerate() {
            colors.insert(CompositionTarget::Lane(lane.id), index);
            for part_id in lane_parts(project, sheets, lane) {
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
        sheets: &Sheets<'_>,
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
                let placed = lane_placed_count(sheets, id);
                (
                    lane.name.clone(),
                    badge.into(),
                    format!("{} placed · {} launch", placed, lane.parts.len()),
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
        sheets: &Sheets<'_>,
    ) -> String {
        let project = self.project();
        let (name, _, detail, _) = self.describe_composition_node(target, readers, sheets);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drafts::SoundChoice;
    use crate::{load_project, Action, PlacedSound};
    use cadence_core::material::{
        Item, Part, PatternKind, PhaseMode, Placement, Section, SectionInstance, ValuePoint,
        ValueUnit,
    };
    use cadence_core::music::{Pitch, Step};
    use cadence_core::params::ValueMode;
    use cadence_core::rack::RackTemplate;
    use std::path::Path;

    fn degree_steps(degrees: &[Option<i16>]) -> Vec<Step> {
        degrees
            .iter()
            .map(|deg| match deg {
                Some(d) => Step {
                    active: true,
                    pitch: Pitch::degree(*d),
                    ..Step::default()
                },
                None => Step::default(),
            })
            .collect()
    }

    fn midi_steps(notes: &[Option<u8>]) -> Vec<Step> {
        notes
            .iter()
            .map(|midi| match midi {
                Some(m) => Step {
                    active: true,
                    pitch: Pitch::Midi(*m),
                    ..Step::default()
                },
                None => Step::default(),
            })
            .collect()
    }

    fn side_targets_from<'a>(
        view: &'a CompositionDeckView,
        source_name: &str,
    ) -> Vec<&'a CompositionNode> {
        let (from_col, from_row) = view
            .columns
            .iter()
            .enumerate()
            .find_map(|(col, column)| {
                column
                    .nodes
                    .iter()
                    .position(|n| n.name == source_name)
                    .map(|row| (col, row))
            })
            .unwrap_or_else(|| panic!("missing node '{source_name}'"));
        view.edges
            .iter()
            .filter(|e| {
                e.from_col == from_col
                    && e.from_row == from_row
                    && e.kind == CompositionEdgeKind::Side
            })
            .map(|e| &view.columns[e.to_col].nodes[e.to_row])
            .collect()
    }

    #[test]
    fn shared_ground_composition_graph_counts_section_placements_and_wires_section_harmony() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shared-ground/project.json");
        let project = load_project(&path).expect("load shared-ground fixture");
        let app = App::new_in_memory(project, path).expect("init app");
        let view = app.build_composition_view();

        let lanes_col = view
            .columns
            .iter()
            .find(|c| c.title == "LANES")
            .expect("LANES column");
        assert_eq!(lanes_col.nodes.len(), 6);
        for lane in &lanes_col.nodes {
            assert!(
                !lane.detail.starts_with("0 placed"),
                "section-driven lane '{}' must not report 0 placed: {}",
                lane.name,
                lane.detail
            );
            assert_eq!(
                lane.detail, "4 placed · 1 launch",
                "lane '{}' plays in 2 Verse + 2 Chorus instances",
                lane.name
            );
        }

        // Chorus's section harmony (`Lift`) connects via deduplicated `Side` wires to every
        // degree-note part played in Chorus (Bass, Pad, Lead), excluding fixed-MIDI kit parts.
        let lift_targets: Vec<&str> = side_targets_from(&view, "Lift")
            .into_iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(lift_targets, vec!["Bass", "Pad", "Lead"]);

        // Song harmony (`Progression`) reaches Bass, Pad, Lead; `Answer` feeds Lead's Every alt.
        let prog_targets: Vec<&str> = side_targets_from(&view, "Progression")
            .into_iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(prog_targets, vec!["Bass", "Pad", "Lead"]);
        let total_side = view
            .edges
            .iter()
            .filter(|e| e.kind == CompositionEdgeKind::Side)
            .count();
        assert_eq!(total_side, 7);
    }

    #[test]
    fn composition_graph_sounding_and_section_harmony_follow_sheets_overrides_and_silence() {
        let mut app = App::new_in_memory(Project::empty(), "comp-sheets.json".into()).unwrap();
        app.apply(Action::SetBars { bars: 12 }).unwrap();

        // Song harmony and Section harmony curves.
        app.apply(Action::CreatePattern {
            name: "SongHarm".into(),
            kind: PatternKind::Values {
                unit: ValueUnit::Degrees,
                period: 32,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 0.0,
                }],
            },
        })
        .unwrap();
        let song_harm = app.selected_pattern.unwrap();
        app.apply(Action::SetSongHarmony {
            pattern: Some(song_harm),
        })
        .unwrap();

        app.apply(Action::CreatePattern {
            name: "SecHarm".into(),
            kind: PatternKind::Values {
                unit: ValueUnit::Degrees,
                period: 32,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 3.0,
                }],
            },
        })
        .unwrap();
        let sec_harm = app.selected_pattern.unwrap();

        // Lead lane with Song placement (bars 1-2), then captured into section / overridden.
        app.apply(Action::PlacedPart {
            name: "LeadA".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            notes: degree_steps(&[Some(1), None, Some(3), None]),
            start_step: 0,
            length_steps: Some(32),
            transpose: None,
            velocity_scale: None,
        })
        .unwrap();
        let lead_lane = app.project().lanes[0].id;
        let lead_inst = app.project().instruments[0].id;
        let lead_a_part = app.project().parts[0].id;

        // Drum lane (fixed MIDI notes) — must not receive harmony wires.
        app.apply(Action::PlacedPart {
            name: "Kick".into(),
            sound: PlacedSound::New(SoundChoice::Template(RackTemplate::Synth)),
            notes: midi_steps(&[Some(36), None, None, None]),
            start_step: 0,
            length_steps: Some(32),
            transpose: None,
            velocity_scale: None,
        })
        .unwrap();
        let kick_lane = app.project().lanes[1].id;
        let kick_part = app.project().parts[1].id;

        // Second degree-note part `LeadB` used only as an instance override, plus `OwnHarmPart`
        // whose `AddDegrees` overrides inherited harmony (must not receive `SecHarm` wire).
        let mut project = app.project().clone();
        let mut next_id = project.max_id() + 1;
        let mut alloc = || {
            let id = next_id;
            next_id += 1;
            id
        };

        let lead_b_pat = alloc();
        project.patterns.push(Pattern {
            id: lead_b_pat,
            name: "LeadB motif".into(),
            kind: PatternKind::Notes {
                steps: degree_steps(&[Some(5), None, Some(7), None]),
            },
        });
        let lead_b_part = alloc();
        project
            .parts
            .push(Part::new(lead_b_part, "LeadB", lead_b_pat, lead_inst));

        let own_harm_src = alloc();
        project.patterns.push(Pattern {
            id: own_harm_src,
            name: "OwnHarm curve".into(),
            kind: PatternKind::Values {
                unit: ValueUnit::Degrees,
                period: 16,
                mode: ValueMode::Hold,
                points: vec![ValuePoint {
                    step: 0,
                    value: 2.0,
                }],
            },
        });
        let own_notes = alloc();
        project.patterns.push(Pattern {
            id: own_notes,
            name: "Solo motif".into(),
            kind: PatternKind::Notes {
                steps: degree_steps(&[Some(1), Some(2), Some(3), Some(5)]),
            },
        });
        let own_add = alloc();
        project.patterns.push(Pattern {
            id: own_add,
            name: "Solo degrees".into(),
            kind: PatternKind::AddDegrees {
                notes: own_notes,
                values: own_harm_src,
            },
        });
        let solo_part = alloc();
        project
            .parts
            .push(Part::new(solo_part, "Solo", own_add, lead_inst));
        let solo_lane_id = alloc();
        project.lanes.push(Lane::new(solo_lane_id, "Solo"));

        // Section `Chorus` (32 steps, harmony = SecHarm): plays LeadA, Kick, and Solo.
        let chorus_id = alloc();
        let mut chorus = Section::new(chorus_id, "Chorus", 32);
        chorus.harmony = Some(sec_harm);
        chorus.items.push(Item::Play {
            lane: lead_lane,
            placement: Placement {
                id: alloc(),
                part: lead_a_part,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        });
        chorus.items.push(Item::Play {
            lane: kick_lane,
            placement: Placement {
                id: alloc(),
                part: kick_part,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        });
        chorus.items.push(Item::Play {
            lane: solo_lane_id,
            placement: Placement {
                id: alloc(),
                part: solo_part,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        });
        project.sections.push(chorus);

        // Two instances of Chorus: instance 1 @ step 32 (plays LeadA), instance 2 @ step 64
        // (overrides Lead lane with LeadB!).
        project
            .instances
            .push(SectionInstance::new(alloc(), chorus_id, 32));
        let mut chorus_inst_2 = SectionInstance::new(alloc(), chorus_id, 64);
        chorus_inst_2.overrides.push(Item::Play {
            lane: lead_lane,
            placement: Placement {
                id: alloc(),
                part: lead_b_part,
                start_step: 0,
                length_steps: 32,
                phase: PhaseMode::Section,
                offset_steps: 0,
                exceptions: Vec::new(),
            },
        });
        project.instances.push(chorus_inst_2);

        // Section `Break` @ step 96: silences Lead lane.
        let break_id = alloc();
        let mut brk = Section::new(break_id, "Break", 32);
        brk.items.push(Item::Silence {
            id: alloc(),
            lane: lead_lane,
            start_step: 0,
            length_steps: 32,
        });
        project.sections.push(brk);
        project
            .instances
            .push(SectionInstance::new(alloc(), break_id, 96));

        let mut app = App::new_in_memory(project, "comp-sheets.json".into()).unwrap();
        let view = app.build_composition_view();

        // Lead lane has 1 Song placement + Chorus inst 1 (LeadA) + Chorus inst 2 override (LeadB);
        // Break's Item::Silence does not add to placed count.
        let lead_lane_node = view
            .columns
            .iter()
            .find(|c| c.title == "LANES")
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.target == CompositionTarget::Lane(lead_lane))
            .unwrap();
        assert_eq!(lead_lane_node.detail, "3 placed · 1 launch");

        // SecHarm connects via deduplicated `Side` edges to LeadA (from Chorus.items) and LeadB
        // (from Chorus instance 2's override), excluding fixed-MIDI Kick and OwnHarm Solo.
        let sec_targets: Vec<&str> = side_targets_from(&view, "SecHarm")
            .into_iter()
            .map(|n| n.name.as_str())
            .collect();
        assert_eq!(sec_targets, vec!["LeadA", "LeadB"]);

        // Verify live `sounding` highlighting across Song -> Chorus -> Override -> Silence.
        let is_sounding = |app: &App, target: CompositionTarget| -> bool {
            app.build_composition_view()
                .columns
                .iter()
                .flat_map(|c| &c.nodes)
                .find(|n| n.target == target)
                .unwrap()
                .sounding
        };

        app.apply(Action::Play { playing: true }).unwrap();
        // Step 0: Song placement (LeadA + SongHarm sounding; SecHarm & LeadB quiet).
        assert!(is_sounding(&app, CompositionTarget::Part(lead_a_part)));
        assert!(is_sounding(&app, CompositionTarget::Pattern(song_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Pattern(sec_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Part(lead_b_part)));

        // Step 32 (`advance(33)` sets heard step = 32): Chorus instance 1 (section-driven
        // LeadA + SecHarm sounding; SongHarm quiet).
        app.advance(33);
        assert_eq!(app.song_step_heard(), 32);
        assert!(is_sounding(&app, CompositionTarget::Part(lead_a_part)));
        assert!(is_sounding(&app, CompositionTarget::Pattern(sec_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Pattern(song_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Part(lead_b_part)));

        // Step 64: Chorus instance 2 override (LeadB + SecHarm sounding; LeadA quiet).
        app.advance(32);
        assert_eq!(app.song_step_heard(), 64);
        assert!(is_sounding(&app, CompositionTarget::Part(lead_b_part)));
        assert!(is_sounding(&app, CompositionTarget::Pattern(sec_harm)));
        assert!(!is_sounding(&app, CompositionTarget::Part(lead_a_part)));

        // Step 96: Break (Item::Silence on Lead lane — Lead lane & parts quiet).
        app.advance(32);
        assert_eq!(app.song_step_heard(), 96);
        assert!(!is_sounding(&app, CompositionTarget::Lane(lead_lane)));
        assert!(!is_sounding(&app, CompositionTarget::Part(lead_a_part)));
        assert!(!is_sounding(&app, CompositionTarget::Part(lead_b_part)));
    }
}
