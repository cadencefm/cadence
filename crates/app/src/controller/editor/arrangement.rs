//! Song-time event inspection and navigation; no authored material is created.
use super::*;
use cadence_core::arrangement_view::{
    self, ArrangementInspection, ArrangementNote, ArrangementProjection, ArrangementRequest,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrangeView {
    #[default]
    Placements,
    Overview,
    Roll,
}
impl ArrangeView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Placements => "Placements",
            Self::Overview => "Evaluated overview",
            Self::Roll => "Lane roll",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventSourceView {
    pub node: Id,
    pub name: String,
    pub kind: String,
    pub step: usize,
    pub period: usize,
    pub role: String,
    pub value: String,
    pub depth: usize,
}
#[derive(Clone, Debug, PartialEq)]
pub struct EventInspectionView {
    pub event: Option<ArrangementNote>,
    pub event_note_name: Option<String>,
    pub sources: Vec<EventSourceView>,
    pub selected: usize,
    pub scroll_offset: Option<usize>,
    pub summary: Vec<String>,
    pub error: Option<String>,
    pub hints: Vec<(String, String)>,
}

/// A visible row in Arrange after collapsing any folded shared-rack lane groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArrangeVisibleGroup {
    pub primary_lane_id: Id,
    pub primary_lane_index: usize,
    pub lane_ids: Vec<Id>,
    pub folded_rack: Option<Id>,
}

impl crate::workspace::Workspace {
    pub(in crate::controller::editor) fn toggle_fold_shared_lanes(
        &mut self,
        project: &Project,
    ) -> String {
        let (message, changed_lane) = self.toggle_score_fold(project);
        if changed_lane {
            self.select_at_cursor(project);
        }
        message
    }

    pub(in crate::controller) fn silence_lane_at_cursor(
        &self,
        doc: &Document,
    ) -> Result<ScoreEdit> {
        let lane = self.selection().lane().context("Create a lane first")?;
        let step = self.arrange().step;
        let project = doc.project();
        let sheets = project.sheets();
        let (start_step, length_steps) = if let Some(played) = sheets.at(lane, u64::from(step)) {
            match &played.kind {
                cadence_core::material::PlayedKind::Silence {
                    id,
                    start_step,
                    length_steps,
                } => {
                    if *start_step < 0 {
                        return Ok(ScoreEdit::DeletePlacement { placement: *id });
                    }
                    (*start_step as u32, *length_steps)
                }
                cadence_core::material::PlayedKind::Play(_) => {
                    if played.instance.is_some() {
                        (played.from, (played.until - played.from).max(1))
                    } else if let Some(sec) = doc.placed_section_at(step) {
                        let from = played.from.max(sec.start_step);
                        let until = played.until.min(sec.end_step());
                        if until > from {
                            (from, until - from)
                        } else {
                            (sec.start_step, sec.length_steps)
                        }
                    } else {
                        (played.from, (played.until - played.from).max(1))
                    }
                }
            }
        } else if let Some(sec) = doc.placed_section_at(step) {
            (sec.start_step, sec.length_steps)
        } else {
            let span = project.bar_map().bar_at_step(u64::from(step));
            (span.start_step as u32, span.length_steps)
        };
        Ok(ScoreEdit::SilenceLane {
            lane,
            start_step,
            length_steps,
            section: None,
            instance: None,
        })
    }

    /// Resolve the active [`ChainSite`] (if any) from the currently focused deck/selection.
    pub(crate) fn active_chain_site(&self, doc: &Document) -> Option<ChainSite> {
        let project = doc.project();
        if self.arrange_canvas_focused() {
            if let Some(id) = self.selection().placement() {
                if project.any_placement(id).is_some() {
                    return Some(ChainSite::Placement(id));
                }
            }
        }
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(crate::workspace::BankSlot {
                entry: Some(_),
                lane,
                slot_index,
                ..
            }) = self.bank_slot(project)
            {
                return Some(ChainSite::Launch {
                    lane,
                    slot: slot_index,
                });
            }
        }
        if let Some(node_id) = self.selection().node() {
            if let Some(pid) = self.selection().placement().filter(|&pid| {
                project
                    .any_placement(pid)
                    .is_some_and(|(_, p)| p.node == node_id)
            }) {
                return Some(ChainSite::Placement(pid));
            }
            if let Ok(site) = doc.sole_reader_site(node_id) {
                return Some(site);
            }
        }
        None
    }

    /// Resolve the active node targeted by Rhythm/Contour extraction or Vary/Detach from the current deck.
    pub(crate) fn active_node_for_extract(&self, project: &Project) -> Option<Id> {
        if self.bank_focused() && !self.bank_target_is_material() {
            if let Some(entry) = self.bank_slot(project).and_then(|slot| slot.entry) {
                return Some(entry.node);
            }
        }
        self.selection().node()
    }

    pub fn evaluated_arrange_canvas(&self) -> bool {
        self.arrange_canvas_focused() && self.arrange().view != ArrangeView::Placements
    }
    pub(crate) fn arrange_page_steps(&self, project: &Project) -> usize {
        let score = self.score_state();
        if let Some(steps) = score.page_steps {
            return steps.clamp(1, arrangement_view::MAX_VISIBLE_STEPS);
        }
        let visible_bars = score.visible_bars(project);
        let bar_map = project.bar_map();
        let cur_bar = bar_map.bar_at_step(u64::from(self.arrange().step)).bar;
        let start_bar = cur_bar.min(project.bars.get().saturating_sub(visible_bars));
        let end_bar = (start_bar + visible_bars).min(project.bars.get());
        let span = bar_map
            .bar_start(end_bar)
            .saturating_sub(bar_map.bar_start(start_bar)) as usize;
        span.clamp(1, arrangement_view::MAX_VISIBLE_STEPS)
    }
}

impl Document {
    pub(crate) fn arrangement_projection(
        &self,
        start: u32,
        count: usize,
        lane: Option<Id>,
    ) -> Result<ArrangementProjection> {
        arrangement_view::arrangement_notes(
            self.project(),
            self.compiled(),
            self.flags(),
            ArrangementRequest {
                start_step: start,
                step_count: count,
                lane,
            },
        )
    }
}

impl crate::workspace::Workspace {
    pub(crate) fn inspected_event(&self, document: &Document) -> Result<ArrangementInspection> {
        let key = self
            .arrange()
            .event
            .context("Selected event is no longer present in this revision")?;
        self.inspect_arrangement_key(document, key)
    }

    pub(in crate::controller::editor) fn scroll_sources(
        &mut self,
        document: &Document,
        delta: isize,
    ) {
        let count = self
            .inspected_event(document)
            .map_or(0, |v| v.sources.len());
        let score = self.arrange();
        const LEADING_ROWS: usize = 3;
        let current = score
            .inspect_scroll_offset
            .unwrap_or_else(|| score.source_cursor.saturating_sub(LEADING_ROWS));
        self.scroll_inspection(Some(
            current
                .saturating_add_signed(delta)
                .min(count.saturating_sub(1)),
        ));
    }
}

// ─── Arrangement, Placement, Section & Bank Pickers ──────────────────────────
mod arrangement_pickers {
    use super::*;
    use crate::controller::editor::picker::{Pick, Picker, Row, SectionConductorStart};
    use std::collections::HashSet;

    impl crate::Editor {
        /// Items for a replace picker. Nodes are listed by their relation to `current`:
        /// the current one, then what derives from it, then what it is made of, then the rest.
        fn replace_picker_items(
            project: &Project,
            what: Replacement,
            current: Id,
        ) -> Vec<(Id, String, String)> {
            match what {
                Replacement::Node => {
                    let counts = project.pointer_counts();
                    let current_name = project
                        .node(current)
                        .map_or_else(String::new, Node::display_name);
                    let mut ranked: Vec<(u8, (Id, String, String))> = project
                        .nodes
                        .iter()
                        .filter(|n| {
                            (crate::workspace::is_bank_material(n, &counts) || n.id == current)
                                && project.node_type(n.id).is_ok_and(|t| t == NodeType::Notes)
                        })
                        .map(|n| {
                            let (rank, relation) = if n.id == current {
                                (0, String::new())
                            } else if project.derives_from(n.id, current) {
                                (1, format!(" · from {current_name}"))
                            } else if project.derives_from(current, n.id) {
                                (2, " · source".to_string())
                            } else {
                                (3, String::new())
                            };
                            let detail = format!("{}{relation}", n.body.summary());
                            (rank, (n.id, n.display_name(), detail))
                        })
                        .collect();
                    ranked.sort_by_key(|(rank, _)| *rank);
                    ranked.into_iter().map(|(_, item)| item).collect()
                }
                Replacement::Rack => project
                    .racks
                    .iter()
                    .filter_map(|r| {
                        let voice = r.voice_patch()?;
                        let zones = voice.zones().len();
                        let mods: usize = voice.zones().iter().map(|z| z.modules().len()).sum();
                        Some((r.id, r.name.clone(), format!("Rack · {zones}z/{mods}m")))
                    })
                    .collect(),
            }
        }

        pub(in crate::controller) fn open_replace(
            &mut self,
            doc: &Document,
            placement: Id,
            what: Replacement,
        ) -> Result<String> {
            let project = doc.project();
            let block = self
                .workspace()
                .arrange()
                .block(project, placement)
                .context("Placement missing")?;
            let p = block
                .as_play()
                .context("Silence has no material to replace")?;
            let lane = project.lane(block.lane).context("Lane missing")?;
            let bar = project
                .bar_map()
                .bar_at_step(block.start_step().max(0) as u64)
                .bar
                + 1;
            let (verb, current) = match what {
                Replacement::Node => ("NODE", p.node),
                Replacement::Rack => ("SOUND", lane.rack),
            };
            let title = format!("REPLACE {verb} · {} · bar {bar}", lane.name);
            Ok(self.open_picker(Picker::choices(
                title,
                "Nothing replaced",
                Self::replace_picker_items(project, what, current),
                Some(&current),
                |with| match what {
                    Replacement::Node => Pick::ReplaceNode(placement, with),
                    Replacement::Rack => Pick::ReplaceRack {
                        lane: lane.id,
                        rack: with,
                        placement: Some(placement),
                    },
                },
            )))
        }

        pub(in crate::controller) fn open_replace_lane_rack(
            &mut self,
            doc: &Document,
            id: Id,
        ) -> Result<String> {
            let project = doc.project();
            let lane = project.lane(id).context("Lane missing")?;
            let items = Self::replace_picker_items(project, Replacement::Rack, lane.rack);
            Ok(self.open_picker(Picker::choices(
                format!("REBIND SOUND · {}", lane.name),
                "Nothing replaced",
                items,
                Some(&lane.rack),
                |rack| Pick::ReplaceRack {
                    lane: id,
                    rack,
                    placement: None,
                },
            )))
        }

        pub(in crate::controller) fn open_placement_context_picker(
            &mut self,
            doc: &Document,
            placement: Id,
        ) -> Result<String> {
            let project = doc.project();
            let block = self
                .workspace()
                .arrange()
                .block(project, placement)
                .context("Placement missing")?;
            let current_mode = block
                .as_play()
                .context("Select a playable placement")?
                .context;
            let lane_name = &project.lane(block.lane).context("Lane missing")?.name;
            let rows = crate::controls::context_mode_candidates(project, block.home)
                .into_iter()
                .map(|mode| {
                    let label = doc.format_context_mode(mode);
                    let detail = match mode {
                        ContextMode::Follow => {
                            "Use harmony, key and feel at the current song position".into()
                        }
                        ContextMode::Own => {
                            "Use the owning section’s harmony, key and feel, including pickups"
                                .into()
                        }
                        ContextMode::Instance(_) => {
                            "Use this visit’s harmony, key and feel wherever the phrase plays"
                                .into()
                        }
                    };
                    (mode, label, detail)
                });
            Ok(self.open_picker(Picker::choices(
                format!("PLACEMENT CONTEXT · {lane_name}"),
                "Placement context unchanged",
                rows,
                Some(&current_mode),
                |context| {
                    Pick::action(ScoreEdit::UpdatePlacement {
                        placement,
                        node: None,
                        start_step: None,
                        length_steps: None,
                        phase: None,
                        offset_steps: None,
                        context: Some(context),
                        voice: None,
                    })
                },
            )))
        }

        pub(in crate::controller) fn open_pin_value_picker(
            &mut self,
            params: Parameters<'_>,
            scope: PinScope,
        ) -> Result<String> {
            let project = params.project();
            let label = scope.label(project)?;
            let existing = scope.values(project)?;
            let all = params.all_bindable_macro_targets();
            ensure!(
                !all.is_empty(),
                "No parameters available to pin in this project yet"
            );
            let rows = all.into_iter().map(|(addr, name, cur)| {
                let detail = match existing.iter().find(|(a, _)| *a == addr) {
                    Some((_, v)) => format!("{} · [pinned]", params.format_param(addr, *v)),
                    None => cur,
                };
                (addr, name, detail)
            });
            Ok(self.open_picker(Picker::choices(
                format!("PIN VALUE ON {} · {label}", scope.kind()),
                "No value pinned",
                rows,
                None,
                |address| Pick::Pin(ScorePin { scope, address }),
            )))
        }

        pub(in crate::controller) fn open_section_conductor_slot_picker(
            &mut self,
            doc: &Document,
            slot: ConductorSlotParam,
        ) -> Result<SectionConductorStart> {
            let sections = &doc.project().sections;
            ensure!(
                !sections.is_empty(),
                "Create a section before setting section {}",
                slot.label().to_lowercase()
            );
            if sections.len() == 1 {
                return Ok(SectionConductorStart::OpenParameter(ParamRef::Section {
                    section: sections[0].id,
                    slot,
                }));
            }
            let items: Vec<(Id, String, String)> = sections
                .iter()
                .map(|sec| {
                    let cur = match slot {
                        ConductorSlotParam::Tempo => sec.conductor.tempo.map_or_else(
                            || "Inherited (song)".into(),
                            |t| slot.format_native(t as f32),
                        ),
                        ConductorSlotParam::Feel => sec
                            .conductor
                            .feel
                            .map_or_else(|| "Inherited (song)".into(), |f| slot.format_native(f)),
                    };
                    (sec.id, sec.name.clone(), cur)
                })
                .collect();
            Ok(SectionConductorStart::Picker(self.open_picker(
                Picker::choices(
                    format!("SET SECTION {}", slot.label().to_ascii_uppercase()),
                    "Section conductor unchanged",
                    items,
                    None,
                    |section| Pick::Parameter(ParamRef::Section { section, slot }),
                ),
            )))
        }

        pub(in crate::controller) fn open_bank_add_launchable_picker(
            &mut self,
            doc: &Document,
            lane: Id,
        ) -> Result<String> {
            let project = doc.project();
            let lane_obj = project.lane(lane).context("Lane missing")?;
            ensure!(
                lane_obj.launch.len() < cadence_core::material::MAX_LANE_LAUNCHABLES,
                "Lane '{}' already has {} launchable slots",
                lane_obj.name,
                cadence_core::material::MAX_LANE_LAUNCHABLES
            );
            let lane_name = lane_obj.name.clone();
            let existing: HashSet<Id> = lane_obj.launch.iter().map(|e| e.node).collect();
            let mut candidates = self
                .visible_nodes(project)
                .filter(|n| {
                    !existing.contains(&n.id)
                        && project.node_type(n.id).is_ok_and(|t| t == NodeType::Notes)
                })
                .map(|n| {
                    let in_use = !project.consumers(n.id).is_empty();
                    let detail = if in_use {
                        n.body.summary()
                    } else {
                        format!("{} · unused", n.body.summary())
                    };
                    (
                        in_use,
                        (Pick::Launch(lane, Some(n.id)), n.display_name(), detail),
                    )
                })
                .collect::<Vec<_>>();
            candidates.sort_by_key(|(in_use, _)| *in_use);
            let mut items: Vec<_> = candidates.into_iter().map(|(_, item)| item).collect();
            items.push((
                Pick::Launch(lane, None),
                "[+] New Notes Pattern".into(),
                format!("Create a fresh 1-bar Notes pattern and add it to {lane_name}"),
            ));
            Ok(self.open_picker(Picker::actions(
                format!("ADD LAUNCH SLOT · {lane_name}"),
                "No launchable added to lane",
                items,
            )))
        }

        pub(in crate::controller) fn open_place_existing_on_lane_picker(
            &mut self,
            document: &Document,
            lane: Id,
            start_step: u32,
        ) -> Result<String> {
            let lane_name = document
                .project()
                .lane(lane)
                .context("Lane missing")?
                .name
                .clone();
            let project = document.project();
            let mut items: Vec<Row<Pick>> = self
                .visible_nodes(project)
                .filter(|n| project.node_type(n.id).is_ok_and(|t| t == NodeType::Notes))
                .map(|n| {
                    (
                        Pick::Place(lane, start_step, Some(n.id)),
                        n.display_name(),
                        n.body.summary(),
                    )
                })
                .collect();
            items.insert(
                0,
                (
                    Pick::Place(lane, start_step, None),
                    "[+] New Notes Pattern".into(),
                    format!("Create a fresh Notes pattern and place on {lane_name}"),
                ),
            );
            Ok(self.open_picker(Picker::actions(
                format!("PLACE MATERIAL ON {lane_name}"),
                "Nothing placed",
                items,
            )))
        }

        pub(in crate::controller) fn open_cycle_boundary_picker(
            &mut self,
            document: &Document,
        ) -> Result<String> {
            let project = document.project();
            let items: Vec<Row<Id>> = self
                .visible_nodes(project)
                .map(|n| {
                    (
                        n.id,
                        n.display_name(),
                        format!(
                            "{} · {} steps",
                            n.body.summary(),
                            project.editor_period(n.id).unwrap_or(1)
                        ),
                    )
                })
                .collect();
            ensure!(
                !items.is_empty(),
                "Create a node before selecting a Cycle launch boundary"
            );
            let current = match project.timing.launch {
                cadence_core::material::Boundary::Cycle { node } => Some(node),
                _ => None,
            };
            Ok(self.open_picker(Picker::choices(
                "LAUNCH QUANTIZE · CYCLE NODE",
                "Launch quantize unchanged",
                items,
                current.as_ref(),
                Pick::Cycle,
            )))
        }
    }
}
