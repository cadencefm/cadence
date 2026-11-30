//! Material, arrangement, modulation, and ducking action handlers.
use crate::*;
use std::collections::HashSet;

pub(super) struct PlacedPartSpec {
    pub name: String,
    pub sound: PlacedSound,
    pub notes: Vec<Step>,
    pub start_step: u32,
    pub length_steps: Option<u32>,
    pub transpose: Option<i8>,
    pub velocity_scale: Option<f32>,
}

fn ensure_part_transpose(transpose: i16) -> Result<()> {
    let (lo, hi) = (
        *cadence_core::material::TRANSPOSE_SEMITONES.start(),
        *cadence_core::material::TRANSPOSE_SEMITONES.end(),
    );
    ensure!(
        cadence_core::material::TRANSPOSE_SEMITONES.contains(&transpose),
        "Part transpose must be {lo}..={hi} semitones"
    );
    Ok(())
}

fn validate_part_scalars(transpose: Option<i8>, velocity_scale: Option<f32>) -> Result<(i16, f32)> {
    let transpose = i16::from(transpose.unwrap_or(0));
    ensure_part_transpose(transpose)?;
    let velocity_scale = velocity_scale.unwrap_or(1.0);
    ensure!(
        velocity_scale.is_finite() && (0.0..=1.0).contains(&velocity_scale),
        "Part velocity_scale must be 0.0..=1.0"
    );
    Ok((transpose, velocity_scale))
}

impl App {
    pub(super) fn apply_inspect_arrangement_event(
        &self,
        event: Option<EventKey>,
    ) -> Result<Outcome> {
        let key = event
            .or_else(|| self.selected_arrangement_event().map(|n| n.key))
            .context("Select an evaluated note event")?;
        Ok(Outcome {
            inspection: Some(serde_json::to_value(self.inspect_arrangement_key(key)?)?),
            ..Outcome::default()
        })
    }

    pub(super) fn apply_select_lane(&mut self, lane: Id) -> Result<Outcome> {
        ensure!(self.lane(lane).is_some(), "Lane missing");
        self.suspend_follow();
        self.push_back();
        self.selected_lane = Some(lane);
        self.show_workspace(Workspace::Arrange);
        self.select_at_cursor();
        Ok(Outcome::default())
    }

    pub(super) fn apply_create_pattern(
        &mut self,
        name: String,
        kind: PatternKind,
    ) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutPattern {
                pattern: Pattern { id, name, kind },
            }],
            format!("Created pattern {id}"),
        )?;
        self.select_pattern(id)?;
        Ok(out)
    }

    pub(super) fn apply_create_lane(&mut self, name: String) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutLane {
                lane: Lane {
                    id,
                    name,
                    parts: Vec::new(),
                    placements: Vec::new(),
                },
            }],
            format!("Created lane {id}"),
        )?;
        self.selected_lane = Some(id);
        self.show_workspace(Workspace::Arrange);
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_create_part(
        &mut self,
        name: String,
        pattern: Id,
        instrument: Id,
        transpose: Option<i8>,
        velocity_scale: Option<f32>,
    ) -> Result<Outcome> {
        let (transpose, velocity_scale) = validate_part_scalars(transpose, velocity_scale)?;
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutPart {
                part: Part {
                    id,
                    name,
                    pattern,
                    instrument,
                    transpose,
                    velocity_scale,
                    parameter_links: Vec::new(),
                },
            }],
            format!("Created part {id}"),
        )?;
        self.push_back();
        self.selected_part = Some(id);
        self.selected_pattern = Some(pattern);
        self.selected_instrument = Some(instrument);
        self.show_detail(Detail::Part(id));
        Ok(out)
    }

    pub(super) fn apply_place(
        &mut self,
        part: Id,
        lane: Id,
        start_step: u32,
        length_steps: u32,
        phase: PhaseMode,
        offset_steps: i32,
    ) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::PutPlacement {
                lane,
                placement: Placement {
                    id,
                    part,
                    start_step: start_step as i32,
                    length_steps,
                    phase,
                    offset_steps,
                    exceptions: Vec::new(),
                },
            }],
            format!("Placed part at bar {}", start_step / 16 + 1),
        )?;
        self.show_workspace(Workspace::Arrange);
        self.select_placement(id)?;
        Ok(out)
    }

    pub(super) fn apply_placed_part(&mut self, spec: PlacedPartSpec) -> Result<Outcome> {
        let PlacedPartSpec {
            name,
            sound,
            notes,
            start_step,
            length_steps,
            transpose,
            velocity_scale,
        } = spec;
        let (transpose, velocity_scale) = validate_part_scalars(transpose, velocity_scale)?;
        let new_rack = match &sound {
            PlacedSound::New(choice) => Some(self.materialize_sound_choice(choice, false)?),
            PlacedSound::Instrument(id) => {
                ensure!(self.instrument(*id).is_some(), "Instrument {id} is missing");
                None
            }
        };
        let remaining = (self.doc.project().bars as u32 * 16)
            .checked_sub(start_step)
            .context("Placement starts beyond the song")?;
        let length_steps = length_steps.unwrap_or(remaining);
        let ids = self.doc.fresh_ids(6)?;
        let (pattern, lane, new_instrument, channel, part, placement) =
            (ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]);
        let instrument = match sound {
            PlacedSound::Instrument(id) => id,
            PlacedSound::New(_) => new_instrument,
        };
        let mut edits = vec![Edit::PutPattern {
            pattern: Pattern {
                id: pattern,
                name: format!("{name} motif"),
                kind: PatternKind::Notes { steps: notes },
            },
        }];
        if let Some(rack) = new_rack {
            edits.push(Edit::CreateChannel {
                channel: Channel::new(channel, ChannelKind::Audio, name.clone()),
            });
            edits.push(Edit::CreateInstrument {
                instrument: InstrumentInstance {
                    id: instrument,
                    name: format!("{name} sound"),
                    rack,
                    channel,
                },
            });
        }
        edits.extend([
            Edit::PutPart {
                part: Part {
                    id: part,
                    name: name.clone(),
                    pattern,
                    instrument,
                    transpose,
                    velocity_scale,
                    parameter_links: Vec::new(),
                },
            },
            Edit::PutLane {
                lane: Lane {
                    id: lane,
                    name: name.clone(),
                    parts: Vec::new(),
                    placements: Vec::new(),
                },
            },
            Edit::PutPlacement {
                lane,
                placement: Placement {
                    id: placement,
                    part,
                    start_step: start_step as i32,
                    length_steps,
                    phase: PhaseMode::Song,
                    offset_steps: 0,
                    exceptions: Vec::new(),
                },
            },
        ]);
        // A lane on an instrument that other lanes play goes directly below the last of them.
        let project = self.doc.project();
        if let Some(last) = project
            .lanes
            .iter()
            .rposition(|other| project.lane_plays(other, instrument))
        {
            edits.push(Edit::ReorderLane {
                lane,
                target_index: last + 1,
            });
        }
        let out = self.commit(
            edits,
            format!("Created part {name} · one transaction · Space plays"),
        )?;
        self.show_workspace(Workspace::Arrange);
        self.select_placement(placement)?;
        Ok(out)
    }

    /// The pattern `site` reads, and the name of the thing that reads it.
    fn chain_site_reads(&self, site: ChainSite) -> Result<(Id, String)> {
        match site {
            ChainSite::Part(id) => {
                let part = self.part(id).context("Part missing")?;
                Ok((part.pattern, part.name.clone()))
            }
            ChainSite::Pattern(id) => {
                let pattern = self.pattern(id).context("Pattern missing")?;
                let input = pattern.kind.main_source().with_context(|| {
                    format!("'{}' is a source pattern with no input", pattern.name)
                })?;
                Ok((input, pattern.name.clone()))
            }
        }
    }

    /// The edit that makes `site` read `pattern`.
    fn chain_site_edit(&self, site: ChainSite, pattern: Id) -> Result<Edit> {
        Ok(match site {
            ChainSite::Part(id) => {
                let mut part = self.part(id).context("Part missing")?.clone();
                part.pattern = pattern;
                Edit::PutPart { part }
            }
            ChainSite::Pattern(id) => {
                let reader = self.pattern(id).context("Pattern missing")?.clone();
                let kind = reader
                    .kind
                    .with_main_source(pattern)
                    .context("A source pattern has no input")?;
                Edit::PutPattern {
                    pattern: Pattern { kind, ..reader },
                }
            }
        })
    }

    /// Keep the Part deck's cursor on the chain row for `pattern` after the chain changed.
    fn focus_chain_row(&mut self, pattern: Id) {
        if let Some(row) = self.control_descriptors().iter().position(
            |c| matches!(c.target, ControlTarget::Chain { pattern: p, .. } if p == pattern),
        ) {
            self.control_cursor = row;
        }
    }

    /// Keep the Composition Graph's cursor on `target` after a chain change alters columns.
    fn focus_composition_target(&mut self, target: crate::view::CompositionTarget) {
        for (col, rows) in self.composition_columns().iter().enumerate() {
            if let Some(row) = rows.iter().position(|&t| t == target) {
                self.view_state.composition_col = col;
                self.view_state.composition_row = row;
                return;
            }
        }
    }

    pub(super) fn apply_wrap(
        &mut self,
        site: ChainSite,
        kind: PatternKind,
        name: Option<String>,
    ) -> Result<Outcome> {
        let (input, reader) = self.chain_site_reads(site)?;
        let kind = kind
            .with_main_source(input)
            .context("Wrap with a transform, not a source pattern")?;
        let name = match name {
            Some(name) => name,
            None => crate::derivation_name(self.doc.project(), &kind),
        };
        let id = self.doc.fresh_ids(1)?[0];
        let label = format!("{reader} now plays {name} · {}", kind.summary());
        let redirect = self.chain_site_edit(site, id)?;
        let out = self.commit(
            vec![
                Edit::PutPattern {
                    pattern: Pattern { id, name, kind },
                },
                redirect,
            ],
            label,
        )?;
        if matches!(site, ChainSite::Part(_)) {
            self.selected_pattern = Some(id);
        }
        self.sync_view();
        self.focus_chain_row(id);
        if self.graph_focused() && self.view_state.graph_mode == GraphMode::Composition {
            self.focus_composition_target(crate::view::CompositionTarget::Pattern(id));
        }
        Ok(out)
    }

    pub(super) fn apply_unwrap(&mut self, site: ChainSite) -> Result<Outcome> {
        let prev_comp_target = (self.graph_focused()
            && self.view_state.graph_mode == GraphMode::Composition)
            .then(|| self.selected_composition_target())
            .flatten();
        let (removed, reader) = self.chain_site_reads(site)?;
        let transform = self.pattern(removed).context("Pattern missing")?.clone();
        let input = transform.kind.main_source().with_context(|| {
            format!(
                "'{}' is the source, not a transform; rebind {reader} to change it",
                transform.name
            )
        })?;
        let project = self.doc.project();
        let (before, after) = (project.pattern_type(input)?, project.pattern_type(removed)?);
        ensure!(
            before == after,
            "'{}' turns {} into {}, so {reader} cannot read its input directly",
            transform.name,
            crate::pattern_type_label(before).to_lowercase(),
            crate::pattern_type_label(after).to_lowercase()
        );
        let redirect = self.chain_site_edit(site, input)?;
        let mut remaining = project.clone();
        remaining.apply(redirect.clone())?;
        let still_read = !remaining.consumers(removed).is_empty();
        let label = if still_read {
            format!(
                "{reader} no longer plays {} · {} (still used elsewhere)",
                transform.name,
                transform.kind.summary()
            )
        } else {
            format!(
                "Removed {} · {} from {reader}",
                transform.name,
                transform.kind.summary()
            )
        };
        let mut edits = vec![redirect];
        if !still_read {
            edits.push(Edit::RemovePattern { id: removed });
        }
        let out = self.commit(edits, label)?;
        if self.selected_pattern == Some(removed) {
            self.selected_pattern = Some(input);
        }
        self.sync_view();
        self.focus_chain_row(input);
        if let Some(prev) = prev_comp_target {
            let next = match prev {
                crate::view::CompositionTarget::Pattern(p) if p == removed => {
                    crate::view::CompositionTarget::Pattern(input)
                }
                other => other,
            };
            self.focus_composition_target(next);
        }
        Ok(out)
    }

    pub(super) fn apply_reorder_chain(
        &mut self,
        site: ChainSite,
        index: usize,
        delta: i8,
    ) -> Result<Outcome> {
        if delta == 0 {
            return Ok(Outcome::default());
        }
        let (top, reader_name) = self.chain_site_reads(site)?;
        let project = self.doc.project();
        let chain = project.chain(top);
        ensure!(
            chain.len() >= 3,
            "Chain for '{reader_name}' needs at least two transforms to reorder"
        );
        ensure!(
            index < chain.len(),
            "Chain index {index} is out of range (0..{})",
            chain.len()
        );
        ensure!(
            index > 0,
            "Cannot reorder the source pattern at the start of a chain"
        );
        let other_idx = if delta < 0 {
            ensure!(index >= 2, "Transform is already first in the chain");
            index - 1
        } else {
            ensure!(
                index + 1 < chain.len(),
                "Transform is already last in the chain"
            );
            index + 1
        };
        let lo = index.min(other_idx);
        let hi = lo + 1;
        let input_id = chain[lo - 1];
        let first_id = chain[lo];
        let second_id = chain[hi];
        let moved_id = chain[index];
        let consumer_site = if hi + 1 < chain.len() {
            ChainSite::Pattern(chain[hi + 1])
        } else {
            site
        };
        let first = project
            .pattern(first_id)
            .context("Pattern missing")?
            .clone();
        let second = project
            .pattern(second_id)
            .context("Pattern missing")?
            .clone();
        let first_readers = project.consumers(first_id).len();
        ensure!(
            first_readers <= 1,
            "Cannot reorder '{}': it is shared by {first_readers} readers",
            first.name
        );
        let second_readers = project.consumers(second_id).len();
        ensure!(
            second_readers <= 1,
            "Cannot reorder '{}': it is shared by {second_readers} readers",
            second.name
        );
        ensure!(
            second
                .kind
                .sources()
                .iter()
                .filter(|&&s| s == first_id)
                .count()
                == 1,
            "Cannot reorder '{}': '{}' also reads it as a side input",
            first.name,
            second.name
        );
        let second_kind = second
            .kind
            .with_main_source(input_id)
            .with_context(|| format!("'{}' is a source pattern with no input", second.name))?;
        let first_kind = first
            .kind
            .with_main_source(second_id)
            .with_context(|| format!("'{}' is a source pattern with no input", first.name))?;
        let consumer_edit = self.chain_site_edit(consumer_site, first_id)?;
        let edits = vec![
            Edit::PutPattern {
                pattern: Pattern {
                    kind: second_kind,
                    ..second.clone()
                },
            },
            Edit::PutPattern {
                pattern: Pattern {
                    kind: first_kind,
                    ..first.clone()
                },
            },
            consumer_edit,
        ];
        let mut probe = project.clone();
        if let Err(err) = probe.apply_transaction_validated(&edits) {
            bail!(
                "Cannot reorder '{}' and '{}': incompatible types ({err:#})",
                first.name,
                second.name
            );
        }
        let label = format!(
            "Reordered '{}' and '{}' in {reader_name}",
            first.name, second.name
        );
        let out = self.commit(edits, label)?;
        if matches!(consumer_site, ChainSite::Part(_)) && self.selected_pattern == Some(second_id) {
            self.selected_pattern = Some(first_id);
        }
        self.sync_view();
        self.focus_chain_row(moved_id);
        Ok(out)
    }

    fn resolve_extracted_pattern_name(
        &self,
        source_name: &str,
        suffix: &str,
        explicit: Option<String>,
    ) -> Result<String> {
        let project = self.doc.project();
        match explicit {
            Some(raw) => {
                let clean = crate::drafts::form::validate_printable_name("Pattern", &raw, 120)?;
                ensure!(
                    !project
                        .patterns
                        .iter()
                        .any(|p| p.name.eq_ignore_ascii_case(&clean)),
                    "Pattern '{clean}' already exists"
                );
                Ok(clean)
            }
            None => Ok(crate::unique_name(
                &format!("{source_name} {suffix}"),
                project.patterns.iter().map(|p| p.name.as_str()),
                None,
            )),
        }
    }

    pub(super) fn apply_extract_rhythm(
        &mut self,
        pattern: Id,
        name: Option<String>,
    ) -> Result<Outcome> {
        let source_name = self
            .pattern(pattern)
            .context("Pattern missing")?
            .name
            .clone();
        let resolved_name = self.resolve_extracted_pattern_name(&source_name, "rhythm", name)?;
        let id = self.doc.fresh_ids(1)?[0];
        let extracted = self
            .doc
            .project()
            .extract_rhythm(pattern, id, resolved_name.clone())?;
        let label = format!("Extracted rhythm '{resolved_name}' from '{source_name}' · u restores");
        let out = self.commit(vec![Edit::PutPattern { pattern: extracted }], label)?;
        self.select_pattern(id)?;
        Ok(out)
    }

    pub(super) fn apply_extract_contour(
        &mut self,
        pattern: Id,
        name: Option<String>,
    ) -> Result<Outcome> {
        let source_name = self
            .pattern(pattern)
            .context("Pattern missing")?
            .name
            .clone();
        let resolved_name = self.resolve_extracted_pattern_name(&source_name, "contour", name)?;
        let id = self.doc.fresh_ids(1)?[0];
        let extracted = self
            .doc
            .project()
            .extract_contour(pattern, id, resolved_name.clone())?;
        let label =
            format!("Extracted contour '{resolved_name}' from '{source_name}' · u restores");
        let out = self.commit(vec![Edit::PutPattern { pattern: extracted }], label)?;
        self.select_pattern(id)?;
        Ok(out)
    }

    pub(super) fn apply_fork(&mut self, source: Id, name: String) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::ForkPattern { source, id, name }],
            "Forked definition; referenced inputs remain shared".into(),
        )?;
        self.select_pattern(id)?;
        Ok(out)
    }

    pub(super) fn apply_freeze(
        &mut self,
        source: Id,
        name: String,
        start: i64,
        length: usize,
    ) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        let out = self.commit(
            vec![Edit::FreezePattern {
                source,
                id,
                name,
                start,
                length,
            }],
            "Froze finite range; generating dependencies removed".into(),
        )?;
        self.select_pattern(id)?;
        Ok(out)
    }

    /// The edit that makes the song long enough to hold `end_step`, if it is not already.
    pub(crate) fn grow_song_to(&self, end_step: u32) -> Vec<Edit> {
        let bars = end_step.div_ceil(16) as usize;
        if bars > self.doc.project().bars {
            vec![Edit::SetBars { bars }]
        } else {
            Vec::new()
        }
    }

    pub(super) fn apply_create_section(
        &mut self,
        name: String,
        start_step: u32,
        length_steps: u32,
    ) -> Result<Outcome> {
        let clean = crate::drafts::form::validate_printable_name("Section", &name, 120)?;
        ensure!(
            !self
                .doc
                .project()
                .sections
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&clean)),
            "Section '{clean}' exists"
        );
        let ids = self.doc.fresh_ids(2)?;
        let label = format!("Created section {clean} and placed it");
        let mut edits = self.grow_song_to(start_step.saturating_add(length_steps));
        edits.push(Edit::PutSection {
            section: Section::new(ids[0], clean, length_steps),
        });
        edits.push(Edit::PutInstance {
            instance: SectionInstance {
                id: ids[1],
                section: ids[0],
                start_step,
                overrides: Vec::new(),
            },
        });
        self.commit(edits, label)
    }

    pub(super) fn apply_place_section(
        &mut self,
        section_id: Id,
        start_step: u32,
    ) -> Result<Outcome> {
        let section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let id = self.doc.fresh_ids(1)?[0];
        let instance = SectionInstance::new(id, section.id, start_step);
        let label = format!("Placed {} at bar {}", section.name, start_step / 16 + 1);
        let mut edits = self.grow_song_to(start_step.saturating_add(section.length_steps));
        edits.push(Edit::PutInstance { instance });
        let out = self.commit(edits, label)?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    pub(super) fn apply_unplace_section(&mut self, instance_id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let section = project
            .section(instance.section)
            .context("Section missing")?;
        let name = section.name.clone();
        let left = project.instances_of(section.id).len().saturating_sub(1);
        let label = format!(
            "Took {name} off bar {} · {left} left{}",
            instance.start_step / 16 + 1,
            if instance.overrides.is_empty() {
                ""
            } else {
                " · what it played of its own went with it · u restores it"
            }
        );
        let out = self.commit(vec![Edit::RemoveInstance { id: instance_id }], label)?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    pub(super) fn apply_move_section_instance(
        &mut self,
        instance_id: Id,
        start_step: u32,
    ) -> Result<Outcome> {
        let project = self.doc.project();
        let instance = project
            .instances
            .iter()
            .find(|i| i.id == instance_id)
            .context("Section instance missing")?
            .clone();
        let section = project
            .section(instance.section)
            .context("Section missing")?
            .clone();
        let moved = SectionInstance {
            start_step,
            ..instance
        };
        let label = format!("Moved {} to bar {}", section.name, start_step / 16 + 1);
        let mut edits = self.grow_song_to(start_step.saturating_add(section.length_steps));
        edits.push(Edit::PutInstance { instance: moved });
        let out = self.commit(edits, label)?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    fn commit_section_update(&mut self, section: Section, label: String) -> Result<Outcome> {
        let last_end = self
            .doc
            .project()
            .instances_of(section.id)
            .last()
            .map_or(0, |instance| {
                instance.start_step.saturating_add(section.length_steps)
            });
        let mut edits = self.grow_song_to(last_end);
        edits.push(Edit::PutSection { section });
        self.commit(edits, label)
    }

    pub(super) fn apply_rename_section(&mut self, section_id: Id, name: String) -> Result<Outcome> {
        let trimmed = crate::drafts::form::validate_printable_name("Section", &name, 120)?;
        ensure!(
            !self
                .doc
                .project()
                .sections
                .iter()
                .any(|s| s.id != section_id && s.name.eq_ignore_ascii_case(&trimmed)),
            "Section '{trimmed}' exists"
        );
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        let old = section.name.clone();
        section.name = trimmed.clone();
        self.commit_section_update(section, format!("Renamed section {old} → {trimmed}"))
    }

    pub(super) fn apply_resize_section(
        &mut self,
        section_id: Id,
        length_steps: u32,
    ) -> Result<Outcome> {
        ensure!(length_steps > 0, "Section length must be at least 1 bar");
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.length_steps = length_steps;
        let label = format!(
            "Resized {} → {} bars",
            section.name,
            length_steps.div_ceil(16)
        );
        let out = self.commit_section_update(section, label)?;
        if self.arrange_canvas_focused() && self.selected_lane.is_some() {
            self.select_at_cursor();
        }
        Ok(out)
    }

    pub(super) fn apply_set_section_key(
        &mut self,
        section_id: Id,
        key: Option<cadence_core::material::Key>,
    ) -> Result<Outcome> {
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.key = key;
        let label = match &section.key {
            Some(k) => format!(
                "{} key → {} {}",
                section.name,
                cadence_core::music::note_name(k.root_midi),
                cadence_core::music::scale_label(&k.scale)
            ),
            None => format!("{} key → Song", section.name),
        };
        self.commit_section_update(section, label)
    }

    pub(super) fn apply_set_section_harmony(
        &mut self,
        section_id: Id,
        harmony: Option<Id>,
    ) -> Result<Outcome> {
        if let Some(pid) = harmony {
            ensure!(self.pattern(pid).is_some(), "Pattern missing");
        }
        let mut section = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .clone();
        section.harmony = harmony;
        let label = match harmony.and_then(|pid| self.pattern(pid)) {
            Some(pat) => format!("{} harmony → {}", section.name, pat.name),
            None => format!("{} harmony → Song", section.name),
        };
        self.commit_section_update(section, label)
    }

    pub(super) fn apply_loop_section(&mut self, section_id: Id) -> Result<Outcome> {
        let name = self
            .doc
            .project()
            .section(section_id)
            .context("Section missing")?
            .name
            .clone();
        let placed = self
            .next_instance_of(section_id)
            .with_context(|| format!("Section '{name}' is not placed on the song"))?;
        self.activate_loop(placed.region())
    }

    pub(super) fn apply_open_local_scope(&mut self, placement: Option<Id>) -> Result<Outcome> {
        let id = placement
            .or(self.selected_placement)
            .context("Select a placement")?;
        ensure!(self.placement(id).is_some(), "Placement missing");
        self.push_back();
        self.set_placement_context(id)?;
        self.show_workspace(Workspace::Pattern);
        self.scope = EditScope::Placement(id);
        self.cursor = 0;
        self.clamp_note_voice();
        self.status = "Placement-relative exceptions · shared sources remain linked".into();
        Ok(Outcome::default())
    }

    pub(super) fn apply_silence_lane(
        &mut self,
        lane: Id,
        start_step: u32,
        length_steps: u32,
        section: Option<Id>,
        instance: Option<Id>,
    ) -> Result<Outcome> {
        let lane_obj = self.lane(lane).context("Lane missing")?.clone();
        ensure!(length_steps > 0, "Silence length must be at least 1 step");
        ensure!(
            !(section.is_some() && instance.is_some()),
            "Specify either section or instance, not both"
        );
        let end_step = start_step
            .checked_add(length_steps)
            .context("Silence range overflow")?;
        ensure!(
            end_step <= (cadence_core::material::MAX_BARS * 16) as u32,
            "Silence range exceeds arrangement bounds"
        );
        let mut next_id = self.doc.fresh_ids(1)?[0];
        let project = self.doc.project();

        let toggle_or_insert =
            |items: &mut Vec<cadence_core::material::Item>, rel_start: i32, next_id: &mut Id| {
                if let Some(pos) = items.iter().position(|item| {
                    matches!(
                        item,
                        cadence_core::material::Item::Silence {
                            lane: l,
                            start_step: s,
                            length_steps: len,
                            ..
                        } if *l == lane && *s == rel_start && *len == length_steps
                    )
                }) {
                    items.remove(pos);
                    return false;
                }
                crate::sections::clear_item_range(
                    items,
                    lane,
                    rel_start,
                    rel_start + length_steps as i32,
                    next_id,
                );
                let id = *next_id;
                *next_id += 1;
                items.push(cadence_core::material::Item::Silence {
                    id,
                    lane,
                    start_step: rel_start,
                    length_steps,
                });
                true
            };

        let (edit, label) = if let Some(inst_id) = instance {
            let mut inst = project
                .instances
                .iter()
                .find(|i| i.id == inst_id)
                .context("Section instance missing")?
                .clone();
            let sec_name = project
                .section(inst.section)
                .context("Section missing")?
                .name
                .clone();
            let rel_start = start_step as i32 - inst.start_step as i32;
            let added = toggle_or_insert(&mut inst.overrides, rel_start, &mut next_id);
            let label = if added {
                format!("Silenced {} in this {sec_name} · u restores", lane_obj.name)
            } else {
                format!(
                    "Removed silence on {} in this {sec_name} · u restores",
                    lane_obj.name
                )
            };
            (Edit::PutInstance { instance: inst }, label)
        } else if let Some(sec_id) = section {
            let mut sec = project.section(sec_id).context("Section missing")?.clone();
            let origin = project
                .instances_of(sec_id)
                .into_iter()
                .find(|i| (i.start_step..i.start_step + sec.length_steps).contains(&start_step))
                .or_else(|| project.instances_of(sec_id).into_iter().next())
                .map_or(0u32, |i| i.start_step);
            let rel_start = start_step as i32 - origin as i32;
            let added = toggle_or_insert(&mut sec.items, rel_start, &mut next_id);
            let sec_name = sec.name.clone();
            let label = if added {
                format!(
                    "Silenced {} in every {sec_name} · u restores",
                    lane_obj.name
                )
            } else {
                format!(
                    "Removed silence on {} in every {sec_name} · u restores",
                    lane_obj.name
                )
            };
            (Edit::PutSection { section: sec }, label)
        } else if let Some((inst_ref, sec_ref)) = project
            .sheets()
            .at(lane, u64::from(start_step))
            .and_then(|played| played.instance)
            .and_then(|at| {
                let inst = project.instances.iter().find(|i| i.id == at.id)?;
                let sec = project.section(inst.section)?;
                Some((inst, sec))
            })
            .or_else(|| project.instance_at(u64::from(start_step)))
        {
            let rel_start = start_step as i32 - inst_ref.start_step as i32;
            let matches_silence = |item: &cadence_core::material::Item| {
                matches!(
                    item,
                    cadence_core::material::Item::Silence {
                        lane: l,
                        start_step: s,
                        length_steps: len,
                        ..
                    } if *l == lane && *s == rel_start && *len == length_steps
                )
            };
            if inst_ref.overrides.iter().any(matches_silence) {
                let mut inst = inst_ref.clone();
                inst.overrides.retain(|item| !matches_silence(item));
                let label = format!(
                    "Removed silence on {} in this {} · u restores",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutInstance { instance: inst }, label)
            } else if sec_ref.items.iter().any(matches_silence) {
                let mut sec = sec_ref.clone();
                sec.items.retain(|item| !matches_silence(item));
                let label = format!(
                    "Removed silence on {} in every {} · u restores",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutSection { section: sec }, label)
            } else {
                let mut inst = inst_ref.clone();
                toggle_or_insert(&mut inst.overrides, rel_start, &mut next_id);
                let label = format!(
                    "Silenced {} in this {} · u restores",
                    lane_obj.name, sec_ref.name
                );
                (Edit::PutInstance { instance: inst }, label)
            }
        } else {
            let mut placements = lane_obj.placements.clone();
            crate::overrides::clear_placement_range(
                &mut placements,
                start_step,
                end_step,
                &mut next_id,
            );
            ensure!(
                placements != lane_obj.placements,
                "No section or song placement covers '{}' at bar {}",
                lane_obj.name,
                start_step / 16 + 1
            );
            let label = format!(
                "Silenced {} at bar {} · u restores",
                lane_obj.name,
                start_step / 16 + 1
            );
            (
                Edit::PutLane {
                    lane: Lane {
                        placements,
                        ..lane_obj
                    },
                },
                label,
            )
        };

        let out = self.commit(vec![edit], label)?;
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_update_placement(
        &mut self,
        placement_id: Id,
        start_step: Option<i32>,
        length_steps: Option<u32>,
        part: Option<Id>,
        phase: Option<PhaseMode>,
        offset_steps: Option<i32>,
    ) -> Result<Outcome> {
        let block = self.block(placement_id).context("Placement missing")?;
        let has_geom = start_step.is_some() || length_steps.is_some() || part.is_some();
        let has_clock = phase.is_some() || offset_steps.is_some();
        if !has_geom && !has_clock {
            return Ok(Outcome::default());
        }
        let edit = match &block.kind {
            cadence_core::material::BlockKind::Silence {
                id,
                start_step: cur_start,
                length_steps: cur_len,
            } => {
                ensure!(
                    part.is_none() && !has_clock,
                    "Silence blocks only support start_step and length_steps updates"
                );
                let next_start = start_step.unwrap_or(*cur_start);
                let next_len = length_steps.unwrap_or(*cur_len);
                self.doc
                    .project()
                    .put_silence(block.home, *id, block.lane, next_start, next_len)
                    .context("The section this silence block belongs to is gone")?
            }
            cadence_core::material::BlockKind::Play {
                placement,
                phase: cur_phase,
                offset_steps: cur_offset,
            } => {
                let next_phase = phase.unwrap_or(*cur_phase);
                let next_offset = offset_steps.unwrap_or(*cur_offset);
                if !has_geom {
                    self.put_placement_clock(placement_id, next_phase, next_offset)?
                } else {
                    let mut p = placement.clone();
                    if let Some(s) = start_step {
                        p.start_step = s;
                    }
                    if let Some(len) = length_steps {
                        p.length_steps = len;
                    }
                    if let Some(pid) = part {
                        ensure!(self.part(pid).is_some(), "Part missing");
                        p.part = pid;
                    }
                    let mut edit = self.put_placement(block.lane, p)?;
                    if has_clock {
                        ensure!(
                            block.home.phases().contains(&next_phase),
                            "A placement on the song reads the song's clock or restarts · phase is song or restart"
                        );
                        match &mut edit {
                            Edit::PutPlacement { placement, .. } => {
                                placement.phase = next_phase;
                                placement.offset_steps = next_offset;
                            }
                            Edit::PutSection { section } => {
                                if let Some(item) =
                                    section.items.iter_mut().find(|i| i.id() == placement_id)
                                {
                                    if let Some(pl) = item.as_play_mut() {
                                        pl.phase = next_phase;
                                        pl.offset_steps = next_offset;
                                    }
                                }
                            }
                            Edit::PutInstance { instance } => {
                                if let Some(item) = instance
                                    .overrides
                                    .iter_mut()
                                    .find(|i| i.id() == placement_id)
                                {
                                    if let Some(pl) = item.as_play_mut() {
                                        pl.phase = next_phase;
                                        pl.offset_steps = next_offset;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    edit
                }
            }
        };
        let label = match &block.kind {
            cadence_core::material::BlockKind::Play { placement, .. } => {
                format!(
                    "Updated {}",
                    self.block_name(block.home, part.unwrap_or(placement.part))
                )
            }
            cadence_core::material::BlockKind::Silence { .. } => {
                format!("Updated {}", self.block_label(&block))
            }
        };
        self.commit(vec![edit], label)
    }

    pub(super) fn apply_create_modulation(
        &mut self,
        name: String,
        target: ModulationTarget,
        pattern: Id,
    ) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        self.commit(
            vec![Edit::PutModulation {
                modulation: Modulation {
                    id,
                    name,
                    target,
                    pattern,
                },
            }],
            "Created retained control relationship".into(),
        )
    }

    pub(super) fn apply_create_duck(
        &mut self,
        name: String,
        source_part: Id,
        target: ChannelRef,
        depth: f32,
        recovery_ms: f32,
    ) -> Result<Outcome> {
        let id = self.doc.fresh_ids(1)?[0];
        self.commit(
            vec![Edit::PutDuck {
                duck: Duck {
                    id,
                    name,
                    source_part,
                    target,
                    depth,
                    recovery_ms,
                },
            }],
            "Created duck; channel trim remains independent".into(),
        )
    }

    pub(super) fn apply_rename_pattern(&mut self, pattern: Id, name: String) -> Result<Outcome> {
        let clean = crate::drafts::form::validate_printable_name("Pattern", &name, 120)?;
        let mut pat = self.pattern(pattern).context("Pattern missing")?.clone();
        ensure!(
            !self
                .doc
                .project()
                .patterns
                .iter()
                .any(|p| p.id != pattern && p.name.eq_ignore_ascii_case(&clean)),
            "Pattern '{clean}' already exists"
        );
        pat.name = clean.clone();
        self.commit(
            vec![Edit::PutPattern { pattern: pat }],
            format!("Renamed pattern to '{clean}'"),
        )
    }

    pub(super) fn apply_rename_part(&mut self, part: Id, name: String) -> Result<Outcome> {
        let clean = crate::drafts::form::validate_printable_name("Part", &name, 120)?;
        let mut target = self.part(part).context("Part missing")?.clone();
        ensure!(
            !self
                .doc
                .project()
                .parts
                .iter()
                .any(|p| p.id != part && p.name.eq_ignore_ascii_case(&clean)),
            "Part '{clean}' already exists"
        );
        target.name = clean.clone();
        self.commit(
            vec![Edit::PutPart { part: target }],
            format!("Renamed part to '{clean}'"),
        )
    }

    pub(super) fn apply_rename_lane(&mut self, lane: Id, name: String) -> Result<Outcome> {
        let clean = crate::drafts::form::validate_printable_name("Lane", &name, 120)?;
        let mut target = self.lane(lane).context("Lane missing")?.clone();
        ensure!(
            !self
                .doc
                .project()
                .lanes
                .iter()
                .any(|l| l.id != lane && l.name.eq_ignore_ascii_case(&clean)),
            "Lane '{clean}' already exists"
        );
        target.name = clean.clone();
        self.commit(
            vec![Edit::PutLane { lane: target }],
            format!("Renamed lane to '{clean}'"),
        )
    }

    pub(super) fn apply_reorder_lane(&mut self, lane: Id, target_index: usize) -> Result<Outcome> {
        let lane_name = self.lane(lane).context("Lane missing")?.name.clone();
        let out = self.commit(
            vec![Edit::ReorderLane { lane, target_index }],
            format!("Moved lane '{lane_name}' to row {}", target_index + 1),
        )?;
        self.selected_lane = Some(lane);
        if let Some(idx) = self.doc.project().lanes.iter().position(|l| l.id == lane) {
            self.view_state.bank_lane_idx = idx;
        }
        Ok(out)
    }

    pub(crate) fn pattern_delete_summary(&self, id: Id) -> Result<String> {
        let project = self.doc.project();
        let pat = project.pattern(id).context("Pattern missing")?;
        let (to_delete, dep_parts, dep_placements, dep_mods, dep_links, dep_filters, resets_cycle) =
            collect_pattern_delete_impact(project, id);
        let derived = to_delete.len().saturating_sub(1);
        let mut notes = Vec::new();
        if derived > 0 {
            notes.push(format!("{derived} derived"));
        }
        if !dep_parts.is_empty() {
            notes.push(format!(
                "{} part{}",
                dep_parts.len(),
                if dep_parts.len() == 1 { "" } else { "s" }
            ));
        }
        if dep_placements > 0 {
            notes.push(format!(
                "{dep_placements} placement{}",
                if dep_placements == 1 { "" } else { "s" }
            ));
        }
        if dep_mods > 0 {
            notes.push(format!(
                "{dep_mods} mod{}",
                if dep_mods == 1 { "" } else { "s" }
            ));
        }
        if dep_links > 0 {
            notes.push(format!(
                "{dep_links} link{}",
                if dep_links == 1 { "" } else { "s" }
            ));
        }
        if dep_filters > 0 {
            notes.push(format!(
                "{dep_filters} filter groove{}",
                if dep_filters == 1 { "" } else { "s" }
            ));
        }
        if resets_cycle {
            notes.push("cycle timing".into());
        }
        if notes.is_empty() {
            Ok(format!("Delete pattern '{}'?", pat.name))
        } else {
            Ok(format!(
                "Delete pattern '{}' (removes/clears {})?",
                pat.name,
                notes.join(", ")
            ))
        }
    }

    pub(crate) fn request_delete_pattern(&mut self, id: Id) -> Result<Outcome> {
        let msg = self.pattern_delete_summary(id)?;
        self.input.mode = Mode::Confirm(ConfirmAction::DeletePattern(id));
        self.status = format!("{msg} y confirm · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn delete_pattern_safe(&mut self, id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let pat_name = project.pattern(id).context("Pattern missing")?.name.clone();
        let (to_delete, dep_parts, _, _, _, _, resets_cycle) =
            collect_pattern_delete_impact(project, id);
        let del_pats: HashSet<Id> = to_delete.iter().copied().collect();
        let del_parts: HashSet<Id> = dep_parts.iter().copied().collect();

        let mut edits = Vec::new();
        for duck in &project.ducks {
            if del_parts.contains(&duck.source_part) {
                edits.push(Edit::RemoveDuck { id: duck.id });
            }
        }
        for id in project.placements_playing(|part| del_parts.contains(&part)) {
            edits.push(Edit::RemovePlacement { id });
        }
        for m in &project.modulations {
            if del_pats.contains(&m.pattern) {
                edits.push(Edit::RemoveModulation { id: m.id });
            }
        }
        for dev in project
            .mixer
            .master
            .inserts
            .iter()
            .chain(project.mixer.channels.iter().flat_map(|c| c.inserts.iter()))
        {
            if let cadence_core::mixer::EffectKind::Filter(mut patch) = dev.kind {
                if patch
                    .env_pattern_id
                    .is_some_and(|env_id| del_pats.contains(&env_id))
                {
                    patch.env_pattern_id = None;
                    edits.push(Edit::UpdateEffect {
                        device: dev.id,
                        name: None,
                        bypassed: None,
                        kind: Some(cadence_core::mixer::EffectKind::Filter(patch)),
                    });
                }
            }
        }
        for part in &project.parts {
            if del_parts.contains(&part.id) {
                continue;
            }
            if part
                .parameter_links
                .iter()
                .any(|link| del_pats.contains(&link.pattern))
            {
                let mut updated = part.clone();
                updated
                    .parameter_links
                    .retain(|link| !del_pats.contains(&link.pattern));
                edits.push(Edit::PutPart { part: updated });
            }
        }
        for part_id in &dep_parts {
            edits.push(Edit::RemovePart { id: *part_id });
        }
        if resets_cycle {
            let mut timing = project.timing;
            timing.launch = cadence_core::material::Boundary::Bar;
            edits.push(Edit::SetLiveTiming { timing });
        }
        // Remove dependent derived patterns before their sources.
        for pat_id in to_delete.iter().rev() {
            edits.push(Edit::RemovePattern { id: *pat_id });
        }

        let extra = to_delete.len().saturating_sub(1) + dep_parts.len();
        let label = if extra > 0 {
            format!("Deleted pattern '{pat_name}' (+{extra} dependent items) · u restores")
        } else {
            format!("Deleted pattern '{pat_name}' · u restores")
        };
        let out = self.commit(edits, label)?;
        if self
            .selected_pattern
            .is_some_and(|sid| del_pats.contains(&sid))
        {
            self.selected_pattern = self.doc.project().patterns.first().map(|p| p.id);
        }
        self.normalize_focus();
        Ok(out)
    }

    pub(crate) fn part_delete_summary(&self, id: Id) -> Result<String> {
        let project = self.doc.project();
        let part = project.part(id).context("Part missing")?;
        let placements = project.placements_playing(|part| part == id).len();
        let ducks = project.ducks.iter().filter(|d| d.source_part == id).count();
        let bank_slots = project
            .lanes
            .iter()
            .filter(|l| l.parts.iter().any(|e| e.part == id))
            .count();
        let mut notes = Vec::new();
        if placements > 0 {
            notes.push(format!(
                "{placements} placement{}",
                if placements == 1 { "" } else { "s" }
            ));
        }
        if ducks > 0 {
            notes.push(format!("{ducks} duck{}", if ducks == 1 { "" } else { "s" }));
        }
        if bank_slots > 0 {
            notes.push(format!(
                "{bank_slots} lane bank slot{}",
                if bank_slots == 1 { "" } else { "s" }
            ));
        }
        if notes.is_empty() {
            Ok(format!("Delete part '{}'?", part.name))
        } else {
            Ok(format!(
                "Delete part '{}' (removes {})?",
                part.name,
                notes.join(", ")
            ))
        }
    }

    pub(crate) fn request_delete_part(&mut self, id: Id) -> Result<Outcome> {
        let msg = self.part_delete_summary(id)?;
        self.input.mode = Mode::Confirm(ConfirmAction::DeletePart(id));
        self.status = format!("{msg} y confirm · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn delete_part_safe(&mut self, id: Id) -> Result<Outcome> {
        let project = self.doc.project();
        let part_name = project.part(id).context("Part missing")?.name.clone();
        let mut edits = Vec::new();
        for duck in &project.ducks {
            if duck.source_part == id {
                edits.push(Edit::RemoveDuck { id: duck.id });
            }
        }
        for placement in project.placements_playing(|part| part == id) {
            edits.push(Edit::RemovePlacement { id: placement });
        }
        edits.push(Edit::RemovePart { id });
        let out = self.commit(edits, format!("Deleted part '{part_name}' · u restores"))?;
        if self.detail == Detail::Part(id) {
            self.detail = Detail::None;
        }
        self.normalize_focus();
        Ok(out)
    }

    pub(crate) fn lane_delete_summary(&self, id: Id) -> Result<String> {
        let lane = self.lane(id).context("Lane missing")?;
        let placements = self.doc.project().placements_on(lane);
        let bank_slots = lane.parts.len();
        let mut notes = Vec::new();
        if placements > 0 {
            notes.push(format!(
                "{placements} placement{}",
                if placements == 1 { "" } else { "s" }
            ));
        }
        if bank_slots > 0 {
            notes.push(format!(
                "{bank_slots} bank slot{}",
                if bank_slots == 1 { "" } else { "s" }
            ));
        }
        if notes.is_empty() {
            Ok(format!("Delete lane '{}'?", lane.name))
        } else {
            Ok(format!(
                "Delete lane '{}' (removes {})?",
                lane.name,
                notes.join(", ")
            ))
        }
    }

    pub(crate) fn request_delete_lane(&mut self, id: Id) -> Result<Outcome> {
        let msg = self.lane_delete_summary(id)?;
        self.input.mode = Mode::Confirm(ConfirmAction::DeleteLane(id));
        self.status = format!("{msg} y confirm · Esc cancel");
        Ok(Outcome::default())
    }

    pub(crate) fn delete_lane_safe(&mut self, id: Id) -> Result<Outcome> {
        let lane_name = self.lane(id).context("Lane missing")?.name.clone();
        let old_idx = self
            .doc
            .project()
            .lanes
            .iter()
            .position(|l| l.id == id)
            .unwrap_or(0);
        let out = self.commit(
            vec![Edit::RemoveLane { id }],
            format!("Deleted lane '{lane_name}' · u restores"),
        )?;
        let lanes = &self.doc.project().lanes;
        if lanes.is_empty() {
            self.selected_lane = None;
            self.view_state.bank_lane_idx = 0;
        } else {
            let next_idx = old_idx.min(lanes.len() - 1);
            self.selected_lane = Some(lanes[next_idx].id);
            self.view_state.bank_lane_idx = next_idx;
        }
        self.normalize_focus();
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_delete_placement(&mut self, id: Id) -> Result<Outcome> {
        let label = match self.block(id) {
            Some(block) => format!("Removed {} · u restores", self.block_label(&block)),
            None => "Removed placement · u restores".into(),
        };
        let out = self.commit(vec![Edit::RemovePlacement { id }], label)?;
        if self.detail == Detail::Placement(id) {
            self.detail = Detail::None;
        }
        self.normalize_focus();
        self.select_at_cursor();
        Ok(out)
    }

    pub(super) fn apply_delete_modulation(&mut self, id: Id) -> Result<Outcome> {
        let name = self
            .doc
            .project()
            .modulations
            .iter()
            .find(|m| m.id == id)
            .context("Modulation missing")?
            .name
            .clone();
        self.commit(
            vec![Edit::RemoveModulation { id }],
            format!("Deleted modulation '{name}' · u restores"),
        )
    }

    pub(super) fn apply_delete_duck(&mut self, id: Id) -> Result<Outcome> {
        let name = self
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == id)
            .context("Duck missing")?
            .name
            .clone();
        self.commit(
            vec![Edit::RemoveDuck { id }],
            format!("Deleted duck '{name}' · u restores"),
        )
    }

    pub(super) fn apply_update_part(
        &mut self,
        part_id: Id,
        pattern: Option<Id>,
        instrument: Option<Id>,
        transpose: Option<i16>,
        velocity_scale: Option<f32>,
    ) -> Result<Outcome> {
        let mut part = self.part(part_id).context("Part missing")?.clone();
        if pattern.is_none()
            && instrument.is_none()
            && transpose.is_none()
            && velocity_scale.is_none()
        {
            return Ok(Outcome::default());
        }
        if let Some(pid) = pattern {
            ensure!(self.pattern(pid).is_some(), "Pattern missing");
            part.pattern = pid;
        }
        if let Some(iid) = instrument {
            ensure!(self.instrument(iid).is_some(), "Instrument missing");
            part.instrument = iid;
        }
        if let Some(tr) = transpose {
            ensure_part_transpose(tr)?;
            part.transpose = tr;
        }
        if let Some(vel) = velocity_scale {
            ensure!(
                vel.is_finite() && (0.0..=1.0).contains(&vel),
                "Part velocity_scale must be 0.0..=1.0"
            );
            part.velocity_scale = vel;
        }
        let label = format!("Updated part '{}'", part.name);
        self.commit(vec![Edit::PutPart { part }], label)
    }

    pub(super) fn apply_update_duck(
        &mut self,
        duck_id: Id,
        name: Option<String>,
        source_part: Option<Id>,
        target: Option<ChannelRef>,
        depth: Option<f32>,
        recovery_ms: Option<f32>,
    ) -> Result<Outcome> {
        let mut duck = self
            .doc
            .project()
            .ducks
            .iter()
            .find(|d| d.id == duck_id)
            .context("Duck missing")?
            .clone();
        if name.is_none()
            && source_part.is_none()
            && target.is_none()
            && depth.is_none()
            && recovery_ms.is_none()
        {
            return Ok(Outcome::default());
        }
        if let Some(new_name) = name {
            duck.name = new_name;
        }
        if let Some(sp) = source_part {
            ensure!(self.part(sp).is_some(), "Part missing");
            duck.source_part = sp;
        }
        if let Some(ch) = target {
            ensure!(self.strip(ch).is_some(), "Channel missing");
            duck.target = ch;
        }
        if let Some(d) = depth {
            duck.depth = d;
        }
        if let Some(r) = recovery_ms {
            duck.recovery_ms = r;
        }
        let label = format!("Updated duck '{}'", duck.name);
        self.commit(vec![Edit::PutDuck { duck }], label)
    }

    fn resolve_part_param_target(
        &self,
        part: &Part,
        param: &str,
        error_label: &'static str,
    ) -> Result<InstrumentParam> {
        let instrument = self
            .instrument(part.instrument)
            .context("Instrument missing")?;
        instrument_parameter(param, &instrument.rack)
            .or_else(|| {
                self.parse_dotted_zone_param(param, true)
                    .and_then(|addr| addr.as_instrument())
                    .filter(|(inst_id, _)| *inst_id == part.instrument)
                    .map(|(_, p)| p)
            })
            .context(error_label)
    }

    pub(super) fn apply_add_part_param_link(
        &mut self,
        part_id: Id,
        param: String,
        source: Id,
    ) -> Result<Outcome> {
        let mut part = self.part(part_id).context("Part missing")?.clone();
        let target = self.resolve_part_param_target(&part, &param, "Unknown per-note parameter")?;
        let source_name = self
            .pattern(source)
            .context("Pattern missing")?
            .name
            .clone();
        part.parameter_links.retain(|l| l.target != target);
        part.parameter_links.push(material::ParameterLink {
            target,
            pattern: source,
        });
        let label = format!("Linked {} · {param} ← {source_name}", part.name);
        self.commit(vec![Edit::PutPart { part }], label)
    }

    pub(super) fn apply_remove_part_param_link(
        &mut self,
        part_id: Id,
        param: String,
    ) -> Result<Outcome> {
        let mut part = self.part(part_id).context("Part missing")?.clone();
        let target = self.resolve_part_param_target(&part, &param, "Unknown parameter")?;
        part.parameter_links.retain(|link| link.target != target);
        let label = format!("Unlinked {} · {param}", part.name);
        self.commit(vec![Edit::PutPart { part }], label)
    }

    pub(super) fn apply_set_tempo(&mut self, bpm: f64) -> Result<Outcome> {
        self.commit(vec![Edit::SetTempo { bpm }], format!("Tempo {bpm:.1} BPM"))
    }

    pub(super) fn apply_set_bars(&mut self, bars: u32) -> Result<Outcome> {
        self.commit(
            vec![Edit::SetBars {
                bars: bars as usize,
            }],
            format!("Song length {bars} bars"),
        )
    }

    pub(super) fn apply_set_key(&mut self, root_midi: u8, scale: Vec<i8>) -> Result<Outcome> {
        let label = format!(
            "Key {} {}",
            cadence_core::music::note_name(root_midi),
            cadence_core::music::scale_label(&scale)
        );
        self.commit(vec![Edit::SetKey { root_midi, scale }], label)
    }

    pub(super) fn apply_set_title(&mut self, title: String) -> Result<Outcome> {
        let label = format!("Song title {title}");
        self.commit(vec![Edit::RenameProject { title }], label)
    }

    pub(super) fn apply_set_timing(
        &mut self,
        launch: Option<cadence_core::material::Boundary>,
        edits: Option<cadence_core::material::EditTiming>,
        late_tolerance_steps: Option<u32>,
    ) -> Result<Outcome> {
        if launch.is_none() && edits.is_none() && late_tolerance_steps.is_none() {
            return Ok(Outcome::default());
        }
        let mut timing = self.doc.project().timing;
        if let Some(boundary) = launch {
            timing.launch = boundary;
        }
        if let Some(edit_timing) = edits {
            timing.edits = edit_timing;
        }
        if let Some(steps) = late_tolerance_steps {
            timing.late_tolerance_steps = steps;
        }
        let label = format!(
            "Live timing · launch {} · edits {} · late tolerance {} steps",
            timing.launch.label(self.doc.project()),
            match timing.edits {
                cadence_core::material::EditTiming::Now => "now",
                cadence_core::material::EditTiming::Launch => "follow launch",
            },
            timing.late_tolerance_steps
        );
        self.commit(vec![Edit::SetLiveTiming { timing }], label)
    }

    pub(super) fn apply_resize_pattern(&mut self, pattern: Id, length: u32) -> Result<Outcome> {
        let name = self
            .pattern(pattern)
            .context("Pattern missing")?
            .name
            .clone();
        self.commit(
            vec![Edit::ResizePattern {
                pattern,
                length: length as usize,
            }],
            format!("Resized '{name}' → {length} steps"),
        )
    }
}

/// Computes transitive deletion impact for removing pattern `root_id`:
/// returns `(ordered_patterns_to_delete, dependent_parts, placements_count, mods_count, links_count, filters_count, resets_cycle)`.
#[allow(clippy::type_complexity)]
fn collect_pattern_delete_impact(
    project: &Project,
    root_id: Id,
) -> (Vec<Id>, Vec<Id>, usize, usize, usize, usize, bool) {
    let mut ordered = vec![root_id];
    let mut visited: HashSet<Id> = HashSet::from([root_id]);
    let mut idx = 0;
    while idx < ordered.len() {
        let cur = ordered[idx];
        idx += 1;
        for pat in &project.patterns {
            if !visited.contains(&pat.id) && pat.kind.sources().contains(&cur) {
                visited.insert(pat.id);
                ordered.push(pat.id);
            }
        }
    }
    let dep_parts: Vec<Id> = project
        .parts
        .iter()
        .filter(|part| visited.contains(&part.pattern))
        .map(|part| part.id)
        .collect();
    let del_parts: HashSet<Id> = dep_parts.iter().copied().collect();
    let dep_placements = project
        .placements_playing(|part| del_parts.contains(&part))
        .len();
    let dep_mods = project
        .modulations
        .iter()
        .filter(|m| visited.contains(&m.pattern))
        .count();
    let dep_links: usize = project
        .parts
        .iter()
        .filter(|part| !del_parts.contains(&part.id))
        .map(|part| {
            part.parameter_links
                .iter()
                .filter(|link| visited.contains(&link.pattern))
                .count()
        })
        .sum();
    let dep_filters = project
        .mixer
        .master
        .inserts
        .iter()
        .chain(project.mixer.channels.iter().flat_map(|c| c.inserts.iter()))
        .filter(|dev| {
            matches!(
                dev.kind,
                cadence_core::mixer::EffectKind::Filter(patch)
                    if patch.env_pattern_id.is_some_and(|env_id| visited.contains(&env_id))
            )
        })
        .count();
    let resets_cycle = matches!(
        project.timing.launch,
        cadence_core::material::Boundary::Cycle { pattern } if visited.contains(&pattern)
    );
    (
        ordered,
        dep_parts,
        dep_placements,
        dep_mods,
        dep_links,
        dep_filters,
        resets_cycle,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::CompositionTarget;
    use cadence_core::music::{Pitch, Step};
    use cadence_core::rack::RackTemplate;
    use std::path::PathBuf;

    fn note_steps(degrees: &[Option<i16>]) -> Vec<Step> {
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

    #[test]
    fn composition_graph_add_transform_follows_cursor_onto_new_stage() {
        let mut app = App::new_in_memory(Project::empty(), PathBuf::from("/tmp/comp-wrap.json"))
            .expect("init app");
        app.apply(Action::PlacedPart {
            name: "Lead".into(),
            sound: PlacedSound::New(crate::workflow::SoundChoice::Template(RackTemplate::Synth)),
            notes: note_steps(&[Some(1), None, Some(3), None, Some(5), None, None, None]),
            start_step: 0,
            length_steps: None,
            transpose: None,
            velocity_scale: None,
        })
        .unwrap();
        let part_id = app.project().parts[0].id;
        app.apply(Action::Wrap {
            site: ChainSite::Part(part_id),
            kind: PatternKind::Swing {
                source: 0,
                amount: 0.20,
            },
            name: Some("LeadSwing".into()),
        })
        .unwrap();
        let swing_id = app
            .project()
            .patterns
            .iter()
            .find(|p| p.name == "LeadSwing")
            .unwrap()
            .id;

        app.open_deck(layout::DeckKind::Graph).unwrap();
        app.set_graph_mode(GraphMode::Composition);
        app.focus_composition_target(CompositionTarget::Pattern(swing_id));
        assert_eq!(
            app.selected_composition_target(),
            Some(CompositionTarget::Pattern(swing_id))
        );

        // Add a new transform (`d`) above `LeadSwing`: cursor follows onto the newly created stage.
        app.press_keys(["d"]).unwrap();
        app.press_keys([
            KeyStep::text("c50%"),
            KeyStep::stroke("Enter"),
            KeyStep::stroke("Enter"),
        ])
        .unwrap();
        let new_id = app.part(part_id).unwrap().pattern;
        assert_ne!(new_id, swing_id);
        assert_eq!(
            app.selected_composition_target(),
            Some(CompositionTarget::Pattern(new_id)),
            "Composition Graph cursor must follow onto the newly added transform"
        );

        // Immediately pressing `x` removes the NEW transform and leaves `LeadSwing` intact and focused.
        app.press_keys(["x"]).unwrap();
        assert!(app.pattern(new_id).is_none());
        assert!(app.pattern(swing_id).is_some());
        assert_eq!(app.part(part_id).unwrap().pattern, swing_id);
        assert_eq!(
            app.selected_composition_target(),
            Some(CompositionTarget::Pattern(swing_id)),
            "Removing a transform returns Composition Graph focus to its input stage"
        );
    }
}
